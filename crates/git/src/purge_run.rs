//! A deleted repository's purge as both Workers run it (`design/SHARED.md`, "Repository repair, tombstones, and
//! retention", Purge; `decisions/DECISIONS.md`, "`repo-purge`", "`purge-outside`" and "`feed-retired`"): the edge's
//! `POST /api/graftyard/v1/admin/repos/{id}/purge` and the site's automatic purge on the owner's `Authz` leader
//! (`workers/site/src/purge.rs`, F406). The pure half is `crate::purge`.
//!
//! - **Facts.** One probe read per chain through the lookup wakes a leaderless group (R29), then every member the retire
//!   plan names answers `/status`, and the gate (`purge::gate`) decides against the owner's `Authz` tombstone.
//! - **Feed.** The change feed must carry each chain's last entries before any member goes, for at most
//!   `export::PURGE_FEED_WAIT_MS` (`export::purge_wait`), on an install with the feed (`Feed`). A site other than the
//!   feed site binds no export bucket and reads the cursor through the feed site's `export` object.
//! - **Retire.** Each member gets `/purge_retire`, outside members first, and its site's registry row naming it is
//!   deleted; then both chains' feed reports and waits. The steps are public (`gate_chains`, `retire`, `drop_reports`)
//!   so the site's account purge runs them on an account's `Identity` and `Authz` chains, its own member last.
//! - **Buckets.** Every bound site's bucket loses the network's objects (`purge::purge_bucket`), and the owner's home
//!   bucket the repository's Actions job logs (F405). A second pass is a second call once `second_pass_at` passed.
//!
//! Every step is idempotent, so a call cut anywhere is called again. No step calls the Cloudflare API: the members and
//! registries are bindings, and the buckets `BUCKET_<n>`.

use graftyard_raft::GroupConfig;
use graftyard_types::{ChainId, Index, MemberRegistry, PlacementRecord, RepoId, SiteId, SiteLink, Timestamp};
use serde_json::{Value, json};
use worker::{Env, Method, Request, RequestInit};

use crate::bucket::Bucket as _;
use crate::export;
use crate::host::R2;
use crate::key::R2Key;
use crate::purge::{self, Facts, Refused, Status};

/// A read that answers nothing of the fold (`graftyard_lookup::ensure`).
const PROBE: &str = r#"{"q":{"probe":true}}"#;

/// Where the change feed's cursor is read, if the install runs one (`decisions/DECISIONS.md`, "`feed-retired`").
pub enum Feed {
    /// No feed: no wait, and no reports to drop.
    None,
    /// The export bucket this Worker binds: the edge, and the feed site.
    Bucket(worker::Bucket),
    /// Any other site of an install with the feed (`GRAFTYARD_EXPORT=1`): the feed site's `export` object reads it
    /// (`/export_cursor`).
    Registry,
}

impl Feed {
    /// The edge's: the export bucket, which it binds only on an install with the feed.
    pub fn of_edge(env: &Env) -> Feed {
        env.bucket("EXPORT").map_or(Feed::None, Feed::Bucket)
    }

    /// A site's: the export bucket on the feed site, the feed site's object on every other site of an install whose
    /// sites run `GRAFTYARD_EXPORT=1`, else none.
    pub fn of_site(env: &Env) -> Feed {
        match env.bucket("EXPORT") {
            Ok(b) => Feed::Bucket(b),
            Err(_) if env.var("GRAFTYARD_EXPORT").is_ok_and(|v| v.to_string() == "1") => Feed::Registry,
            Err(_) => Feed::None,
        }
    }
}

/// Where the repository lives and what its owner's `Authz` holds for it.
pub struct Target<'a> {
    pub repo: RepoId,
    pub record: &'a PlacementRecord,
    /// The `retain_until` of the owner's tombstone for it (`AuthzFold::deleted`).
    pub deleted: Option<Timestamp>,
    pub now: Timestamp,
    /// Purge before `retain_until`.
    pub early: bool,
    /// The repository's Actions job logs in the owner's home bucket (`graftyard_actions::runsvc::log_prefix`), which
    /// this crate cannot name: the Actions crate links it.
    pub logs: String,
}

/// What one call did.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// The gate refused before anything was retired.
    Refused(Refused),
    /// The feed has not carried a chain's last entries yet; call again.
    FeedBehind { chain: ChainId, commit: u64, left_ms: u64 },
    /// A member refused its `/purge_retire` (`{"refused": ..}`), after `retired` went.
    MemberRefused { member: Box<str>, refused: Value, retired: Vec<String> },
    /// Done: the members retired now, the objects the bucket passes found, when the second pass is due, and each
    /// chain's range the feed never carried (`feed-retired`'s cap).
    Purged { retired: Vec<String>, objects: usize, second_pass_at: Timestamp, unexported: Vec<Value> },
}

/// Every member of `chains`, each with its status, the gate's retire order, and the ranges the feed never carried.
pub struct Gated {
    pub members: Vec<(ChainId, SiteId, Box<str>, Status)>,
    pub order: Vec<purge::Retire>,
    pub unexported: Vec<Value>,
}

/// The whole purge of `t.repo`. `Err` is a transient failure the caller retries.
pub async fn purge_repo(
    env: &Env,
    b: &graftyard_lookup::Bindings<'_>,
    feed: &Feed,
    t: &Target<'_>,
) -> Result<Outcome, String> {
    let chains = purge::chains(t.repo);
    let g = match gate_chains(b, feed, t.record, &chains, t.deleted, t.now, t.early).await? {
        Ok(g) => g,
        Err(o) => return Ok(o),
    };
    let retired = match retire(b, &g, None).await? {
        Ok(r) => r,
        Err(o) => return Ok(o),
    };
    // Every member is gone, so no leader of either chain reports again: their reports go too, or every round would
    // plan them and find no source (`decisions/DECISIONS.md`, "`feed-retired`").
    drop_reports(b, feed, &chains).await?;
    let found = purge_buckets(env, b, t.repo, t.record, &t.logs).await?;
    Ok(Outcome::Purged {
        retired,
        objects: found,
        second_pass_at: purge::second_pass_at(t.now),
        unexported: g.unexported,
    })
}

/// The facts and the gate for `chains` under `record`, then the feed's wait: `Ok(Err(..))` when the gate refused or
/// the feed is behind. `deleted` and `early` are the gate's (`purge::Facts`).
pub async fn gate_chains(
    b: &graftyard_lookup::Bindings<'_>,
    feed: &Feed,
    record: &PlacementRecord,
    chains: &[ChainId],
    deleted: Option<Timestamp>,
    now: Timestamp,
    early: bool,
) -> Result<Result<Gated, Outcome>, String> {
    let mut members = Vec::new();
    for chain in chains {
        // One probe read first, through the lookup: a group that committed its last entry and lost its leader before
        // the leader's commit round left its followers one commit short, holding no tombstone, and nothing else reads
        // a deleted repository to elect one (R29; `decisions/DECISIONS.md`, "`r29-commit-heartbeat`"). The lookup
        // reports a leaderless group and starts its election; the new leader's commit round then reaches them, so a
        // refused purge passes when called again. A chain with no group answers `None` and is not created. Its answer
        // is not used: the statuses below are the gate's facts either way.
        let _ = graftyard_lookup::call_opt(b, *chain, record, "/read", PROBE.as_bytes()).await;
        for (site, name) in plan(b, record, *chain).await {
            let s = status(b, site, &name).await;
            members.push((*chain, site, name, s));
        }
    }
    let facts = Facts { deleted, now, early, members: &members };
    let order = match purge::gate(&facts) {
        Ok(o) => o,
        Err(why) => return Ok(Err(Outcome::Refused(why))),
    };
    // The feed carries each chain's last entries, its retire's included, before any member goes
    // (`decisions/DECISIONS.md`, "`feed-retired`").
    let mut unexported = Vec::new();
    for chain in chains {
        let commit = members
            .iter()
            .filter(|(c, ..)| c == chain)
            .filter_map(|(.., s)| match s {
                Status::Joined { commit, .. } => Some(*commit),
                _ => None,
            })
            .max()
            .unwrap_or(0);
        match feed_wait(b, feed, *chain, Index(commit), now).await? {
            export::PurgeWait::Go => {}
            export::PurgeWait::Wait { left_ms } => {
                return Ok(Err(Outcome::FeedBehind { chain: *chain, commit, left_ms }));
            }
            export::PurgeWait::Late { from, to } => {
                worker::console_error!("{}", export::unexported_line(*chain, from, to));
                unexported.push(json!({ "chain": chain.to_string(), "from": from.0, "to": to.0 }));
            }
        }
    }
    Ok(Ok(Gated { members, order, unexported }))
}

/// Each member of `g` in the gate's order gets `/purge_retire`, and its site's registry row naming it goes. Outside
/// members first, then the newest committed config's own (`purge::gate`; `decisions/DECISIONS.md`,
/// "`purge-outside`"), so a purge cut between them still finds that config when it is called again. `skip` is a member
/// left for the caller: the member that runs the purge, which retires itself last. The members retired now, or
/// `Ok(Err(MemberRefused))`.
pub async fn retire(
    b: &graftyard_lookup::Bindings<'_>,
    g: &Gated,
    skip: Option<&str>,
) -> Result<Result<Vec<String>, Outcome>, String> {
    let mut retired = Vec::new();
    for purge::Retire { at, outside } in &g.order {
        let (chain, site, name, s) = &g.members[*at];
        if Some(&**name) == skip {
            continue;
        }
        if let Some(refused) = retire_member(b, *site, name, s, *outside).await? {
            return Ok(Err(Outcome::MemberRefused { member: name.clone(), refused, retired }));
        }
        unregister(b, *site, *chain, name).await?;
        if *s != Status::NotJoined {
            retired.push(name.to_string());
        }
    }
    Ok(Ok(retired))
}

/// The feed's reports and purge waits of `chains`, dropped once no member of theirs reports again.
pub async fn drop_reports(b: &graftyard_lookup::Bindings<'_>, feed: &Feed, chains: &[ChainId]) -> Result<(), String> {
    if !matches!(feed, Feed::None) {
        for chain in chains {
            feed_call(b, Method::Delete, &format!("export_report?chain={chain}")).await?;
        }
    }
    Ok(())
}

/// The bucket passes alone: the network's objects in every bound site's bucket, then the repository's Actions job logs
/// in the owner's home bucket (F405, which the delete's finisher drops too; a purge of a repository deleted before that
/// drop shipped still finds them). The objects found.
pub async fn purge_buckets(
    env: &Env,
    b: &graftyard_lookup::Bindings<'_>,
    repo: RepoId,
    record: &PlacementRecord,
    logs: &str,
) -> Result<usize, String> {
    let network = purge::network(repo);
    let mut found = 0;
    for s in b.sites.0.iter().filter(|s| matches!(s.link, SiteLink::Binding { .. })) {
        let bucket = R2(env.bucket(&format!("BUCKET_{}", s.id.0)).map_err(|e| e.to_string())?);
        let (n, left) = purge::purge_bucket(&bucket, network).await.map_err(|e| format!("site {}: {e}", s.id.0))?;
        if left > 0 {
            return Err(format!("site {}: {left} of the network's objects are still listed; retry", s.id.0));
        }
        found += n;
    }
    let home = R2(env.bucket(&format!("BUCKET_{}", record.home.0)).map_err(|e| e.to_string())?);
    found += delete_prefix(&home, logs).await?;
    Ok(found)
}

/// Every key under `prefix` in `bucket` deleted, 1,000 at a time. The keys found.
pub async fn delete_prefix(bucket: &R2, prefix: &str) -> Result<usize, String> {
    let keys: Vec<String> =
        bucket.list(prefix).await.map_err(|e| format!("{prefix}: {}", e.0))?.into_iter().map(|o| o.key).collect();
    for chunk in keys.chunks(1_000) {
        bucket.delete(chunk).await.map_err(|e| format!("{prefix}: {}", e.0))?;
    }
    Ok(keys.len())
}

/// One member's `/purge_retire` (`{"outside": I}` for one outside the newest config). `Some(refused)` when it refused;
/// a member already not joined still counts, as a purge cut between the two left it.
pub async fn retire_member(
    b: &graftyard_lookup::Bindings<'_>,
    site: SiteId,
    name: &str,
    s: &Status,
    outside: Option<u64>,
) -> Result<Option<Value>, String> {
    let body = match outside {
        Some(i) => json!({ "outside": i }).to_string(),
        None => "{}".to_owned(),
    };
    let sent = match s {
        Status::NotJoined => Some((200, Value::Null)),
        _ => graftyard_lookup::post(b, site, name, "/purge_retire", body.as_bytes()).await,
    };
    match sent {
        Some((200, _)) => Ok(None),
        // The member aborts as it answers, so the reply may be lost: its status after is the check.
        None if status(b, site, name).await == Status::NotJoined => Ok(None),
        Some((409, v)) => Ok(Some(v["refused"].clone())),
        other => Err(format!("{name}: purge_retire answered {other:?}; retry")),
    }
}

/// One call to the feed site's `export` registry object, which holds the reports and the purge waits.
pub async fn feed_call(b: &graftyard_lookup::Bindings<'_>, method: Method, path: &str) -> Result<Value, String> {
    let feed = b.sites.0.iter().map(|s| s.id).min().ok_or("no site")?;
    let stub = b.registry(feed, "export").map_err(|e| e.to_string())?;
    let mut init = RequestInit::new();
    init.with_method(method);
    let req = Request::new_with_init(&format!("https://registry/{path}"), &init).map_err(|e| e.to_string())?;
    let mut res = stub.fetch_with_request(req).await.map_err(|e| format!("the feed's registry: {e}"))?;
    if res.status_code() != 200 {
        return Err(format!("the feed's registry answered {} to {path}; retry", res.status_code()));
    }
    res.json().await.map_err(|e| e.to_string())
}

/// `export::purge_wait` for one chain: the feed's cursor from `export-state`, and the wait's start, which the feed's
/// registry keeps from this chain's first call. No feed, no wait.
pub async fn feed_wait(
    b: &graftyard_lookup::Bindings<'_>,
    feed: &Feed,
    chain: ChainId,
    commit: Index,
    now: Timestamp,
) -> Result<export::PurgeWait, String> {
    let cursor = match feed {
        Feed::None => return Ok(export::PurgeWait::Go),
        Feed::Bucket(bucket) => match R2(bucket.clone()).get(&R2Key::ExportState.to_string()).await.map_err(|e| e.0)? {
            Some(b) => export::FeedState::decode(&b)?.cursors.get(chain),
            None => Index(0),
        },
        // `{"cursor": null}`: the feed site binds no export bucket, so there is no feed.
        Feed::Registry => {
            match feed_call(b, Method::Get, &format!("export_cursor?chain={chain}")).await?["cursor"].as_u64() {
                Some(c) => Index(c),
                None => return Ok(export::PurgeWait::Go),
            }
        }
    };
    if cursor >= commit {
        return Ok(export::PurgeWait::Go);
    }
    let v = feed_call(b, Method::Post, &format!("export_purge_wait?chain={chain}&now={}", now.0)).await?;
    let since = v["since"].as_u64().unwrap_or(now.0);
    Ok(export::purge_wait(Some(cursor), commit, since, now.0))
}

/// Every member to retire for `chain`: each record's bootstrap members, each site's registry row, and the newest
/// committed config's voters and learners that any of them answers.
pub async fn plan(
    b: &graftyard_lookup::Bindings<'_>,
    record: &PlacementRecord,
    chain: ChainId,
) -> Vec<(SiteId, Box<str>)> {
    let bootstrap: Vec<(SiteId, Box<str>)> =
        record.lookup_order().flat_map(|r| r.bootstrap_members(chain)).map(|m| (m.site, m.do_name)).collect();
    let mut rows = Vec::new();
    for s in &b.sites.0 {
        if let Some(row) = registry_row(b, s.id, chain).await {
            rows.push((s.id, row));
        }
    }
    let mut newest: Option<(u64, GroupConfig)> = None;
    for (site, name) in bootstrap.iter().chain(&rows) {
        let Some(v) = member_status(b, *site, name).await else { continue };
        let index = v.pointer("/config/index").and_then(Value::as_u64).unwrap_or(0);
        if let Ok(cfg) = serde_json::from_value::<GroupConfig>(v.pointer("/config/config").cloned().unwrap_or_default())
            && newest.as_ref().is_none_or(|(i, _)| index > *i)
        {
            newest = Some((index, cfg));
        }
    }
    let config: Vec<(SiteId, Box<str>)> = match &newest {
        Some((_, GroupConfig::Normal(p) | GroupConfig::Degraded { placement: p, .. })) => members_of(&[p]),
        Some((_, GroupConfig::Joint { old, new })) => members_of(&[old, new]),
        None => Vec::new(),
    };
    purge::retire_plan(&bootstrap, &rows, &config)
}

fn members_of(ps: &[&graftyard_types::Placement]) -> Vec<(SiteId, Box<str>)> {
    ps.iter().flat_map(|p| p.voters().iter().chain(p.learners())).map(|m| (m.site, m.do_name.clone())).collect()
}

async fn registry_row(b: &graftyard_lookup::Bindings<'_>, site: SiteId, chain: ChainId) -> Option<Box<str>> {
    let reg = MemberRegistry::for_chain(site, chain);
    let mut res = b
        .registry(site, &reg.do_name())
        .ok()?
        .fetch_with_str(&format!("https://registry/row?chain={chain}"))
        .await
        .ok()?;
    if res.status_code() != 200 {
        return None;
    }
    res.json::<graftyard_types::RegistryRow>().await.ok().map(|r| r.do_name)
}

/// The site's registry row for `chain`, deleted if it still names `name`.
pub async fn unregister(
    b: &graftyard_lookup::Bindings<'_>,
    site: SiteId,
    chain: ChainId,
    name: &str,
) -> Result<(), String> {
    let reg = MemberRegistry::for_chain(site, chain);
    let stub = b.registry(site, &reg.do_name()).map_err(|e| e.to_string())?;
    let url = format!("https://registry/row?chain={chain}&do_name={}", js_sys::encode_uri_component(name));
    let mut init = RequestInit::new();
    init.with_method(Method::Delete);
    let res = stub.fetch_with_request(Request::new_with_init(&url, &init).map_err(|e| e.to_string())?).await;
    match res.map(|r| r.status_code()) {
        Ok(200) => Ok(()),
        other => Err(format!("site {}: the registry row of {name} was not deleted ({other:?}); retry", site.0)),
    }
}

/// A member's `/status`, within the lookup's `CALL`.
pub async fn member_status(b: &graftyard_lookup::Bindings<'_>, site: SiteId, name: &str) -> Option<Value> {
    let stub = b.member(site, name).ok()?;
    let call = async move {
        let mut r = stub.fetch_with_str("https://member/status").await.ok()?;
        if r.status_code() != 200 {
            return None;
        }
        r.json::<Value>().await.ok()
    };
    graftyard_lookup::within(graftyard_lookup::CALL, call).await.flatten()
}

/// A member's `/status` as the gate reads it.
pub async fn status(b: &graftyard_lookup::Bindings<'_>, site: SiteId, name: &str) -> Status {
    match member_status(b, site, name).await {
        Some(v) if v["joined"] == json!(false) => Status::NotJoined,
        Some(v) if v["joined"] == json!(true) => Status::Joined {
            commit: v["commit"].as_u64().unwrap_or(0),
            purgeable: v["purgeable"].as_bool() == Some(true),
            changing: v["changing"].as_bool() != Some(false),
            config: v.pointer("/config/index").and_then(Value::as_u64).zip(
                serde_json::from_value::<GroupConfig>(v.pointer("/config/config").cloned().unwrap_or_default()).ok(),
            ),
        },
        _ => Status::Unanswered,
    }
}
