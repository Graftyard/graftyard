//! F406's purges on an account's own `Authz` leader alarm (`design/SHARED.md`, "Repository repair, tombstones, and
//! retention"; `decisions/DECISIONS.md`, "`repo-purge`" and "`feed-retired`"). The pure halves are
//! `graftyard_identity::purge` and `graftyard_git::purge`; the repository purge's I/O is
//! `graftyard_git::purge_run`, which the edge's admin route runs too.
//!
//! - **What is due** (`due`). The account's own purge once its tombstone's `retain_until` passed (`purge::due`: 90
//!   days after a site admin's delete, `OWN_DELETE_KEEP_MS` after the user's own, at once after a site admin's
//!   `{"early": true}`); else each repository the chain holds `Deleted`, by name or by F391's by-id row, whose
//!   `retain_until` passed and that this member has not purged; else a purged one's second bucket pass once
//!   `second_pass_at` passed. Otherwise every member arms its alarm for the next of those times, and a member that
//!   finds work due and no leader gets one elected (`needs_leader`, `Host::keep_led`), so a quiet chain is purged too.
//! - **A repository.** `purge_run::purge_repo` with no `early`: the gate, the feed's wait, the retire, the bucket pass
//!   and the Actions logs. A deleted name stays `Deleted` on the chain, so this member's `purge_done` row says the
//!   repository is purged and holds its second pass's time until that pass ran. A leader without the row (a reset, a
//!   new leader) purges the repository once more: its gate passes on members that answer not joined, and its bucket
//!   pass finds nothing.
//! - **The account** (`account_batch`). From this leader's own `Authz` fold, the account's `Identity` fold read under
//!   this leader's record, and its `AccountLogin` row (`purge::plan`): each live repository deleted as `DELETE /repos` does (its name,
//!   then its chain's tombstone) and purged at once, each deleted one purged at once; `ScrubMember` on each org's
//!   `Authz`; each `Tokens` and `Names` scrub; `Identity` `Purge`; `Authz` `Purge`; then the account's home `Names`
//!   shard's scrub, which drops its `Placement` and `AccountLogin` rows that `Identity` `Purge` and the plan read.
//!   Every command decides to no events once it committed, so a cut batch runs again from the top, and one cut after
//!   `Authz` `Purge` runs only the home scrub and the retire. Then both chains' archive and snapshot objects go from
//!   every site bucket and the account's Actions objects (`actions/logs|artifacts|cache/actions:<owner>.<shard>/`)
//!   from its home bucket; once the feed carried both chains' last entries, every member of both chains but this
//!   leader is retired, the feed drops both chains' reports, and this leader retires itself last.
//! - **Guard.** One batch at a time per member and leadership, under `crate::audit`'s guard, so an `Audit` batch and a
//!   purge batch never run beside each other on one member; a batch lost with its isolate costs one alarm.
//! - **Off until enabled.** `GRAFTYARD_PURGE` set to `1`, or the `Release` view enabled Authz 0x12.36, Identity
//!   0x14.17, Names 0x10.8 and Tokens 0x11.9 (`crate::release::switch`): nothing is purged before every member reads
//!   the commands, as the edge sends none before `FormatsEnable`. Never on a lifeboat, nor for the install's own
//!   account.
//!
//! Comments, issues, pull requests and reviews stay: their author is an id, which renders as `ghost` once the
//! account's `AccountLogin` row is gone, as GHES shows a deleted user.

use std::rc::Rc;

use graftyard_git::purge_run::{self, Feed, Outcome, Target};
use graftyard_identity::purge as account_purge;
use graftyard_identity::{self as id, AuthzRead, finish::Step};
use graftyard_raft::{Role, codec};
use graftyard_types::{AccountId, ChainId, PlacementRecord, RepoId, SiteId, SiteLink, Timestamp};
use serde_json::{Value, json};
use worker::wasm_bindgen_futures::spawn_local;
use worker::*;

use crate::family::Authz;
use crate::host::Host;
use crate::now_ms;

/// One batch's wall time at most: a repository's purge walks every member's status and every bucket.
const BATCH_FOR: std::time::Duration = std::time::Duration::from_secs(300);
/// After a failed or refused batch, the alarm comes back this soon [guess: a feed round is ~15 s, and a gate refusal
/// waits on a member catching up].
const RETRY_MS: i64 = 60_000;
/// The longest an alarm is armed ahead: a member's alarm is re-armed by its next served request anyway [guess].
const ARM_MAX_MS: u64 = 86_400_000;
/// The `retain_until` the account purge's `DeleteRepo` gives a live repository: the repository chain's tombstone
/// refuses one already past, and the purge is early anyway [guess: a day outlasts any clock skew].
const LIVE_DELETE_KEEP_MS: u64 = 86_400_000;
/// This member's purges: each repository it purged, with its second bucket pass's time while that is owed (`NULL`
/// once done). A deleted name stays `Deleted` on the chain after its purge, so this is what tells the alarm it is done.
/// A new leader without the rows purges each such repository once more, which finds every member not joined.
const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS purge_done (repo INTEGER PRIMARY KEY, pass_at INTEGER)";

/// Whether this site runs the purges: `GRAFTYARD_PURGE` set to `1`, or the `Release` view enabled F406's four formats.
pub fn enabled(env: &Env) -> bool {
    crate::release::switch(
        env,
        "GRAFTYARD_PURGE",
        &[id::AUTHZ_FORMAT_V36, id::IDENTITY_FORMAT_V17, id::NAMES_FORMAT_V8, id::TOKENS_FORMAT_V9],
    )
}

/// What an `Authz` leader's alarm does next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Due {
    /// The account's own purge.
    Account,
    /// A deleted repository's purge, its `retain_until` passed.
    Repo(RepoId),
    /// A purged repository's second bucket pass.
    SecondPass(RepoId),
    /// Nothing now; the alarm at this time, if any.
    Later(Option<Timestamp>),
}

/// What is due on `fold` at `now`, with `done` the repositories this member purged and each one's second pass while
/// it is owed. The account comes first: its batch purges every repository the chain holds.
pub fn due(fold: &id::AuthzFold, done: &[(RepoId, Option<Timestamp>)], now: Timestamp) -> Due {
    if account_purge::due(fold, now) {
        return Due::Account;
    }
    let owed: Vec<(RepoId, Timestamp)> =
        deleted_repos(fold).into_iter().filter(|(r, _)| !done.iter().any(|(d, _)| d == r)).collect();
    if let Some((r, _)) = owed.iter().find(|(_, until)| now >= *until) {
        return Due::Repo(*r);
    }
    let passes = done.iter().filter_map(|(r, at)| Some((*r, (*at)?)));
    if let Some((r, _)) = passes.clone().find(|(_, at)| now >= *at) {
        return Due::SecondPass(r);
    }
    let next = owed
        .iter()
        .map(|(_, t)| *t)
        .chain(passes.map(|(_, t)| t))
        .chain(fold.tombstone().map(|t| t.retain_until))
        .min();
    Due::Later(next)
}

/// Every repository `fold` holds `Deleted`, by name or by F391's by-id row, with its `retain_until`.
pub fn deleted_repos(fold: &id::AuthzFold) -> Vec<(RepoId, Timestamp)> {
    let named = fold.names.values().filter_map(|e| match e {
        id::RepoEntry::Deleted { repo, retain_until } => Some((*repo, *retain_until)),
        _ => None,
    });
    let mut v: Vec<(RepoId, Timestamp)> =
        named.chain(fold.deleted_rows().repos.iter().map(|(r, d)| (*r, d.retain_until))).collect();
    v.sort();
    v.dedup_by_key(|(r, _)| *r);
    v
}

/// What this member's fold owes now, or `None` when the purges are off here or the chain is the install's own.
fn owed(h: &Host<Authz>, now: Timestamp) -> Option<Due> {
    if crate::lifeboat::mode(&h.env) || !enabled(&h.env) {
        return None;
    }
    let done = done_rows(h);
    let core = h.core.borrow();
    let c = core.as_ref()?;
    let ChainId::Authz(owner) = c.join.chain else { return None };
    let fold = &c.m.group_fold().fold;
    (fold.owner == Some(owner) && owner != id::install_account()).then(|| due(fold, &done, now))
}

/// `Family::needs_leader` for an `Authz` member: a purge is due now, so `Host::keep_led` elects a leader for it.
pub fn needs_leader(h: &Host<Authz>) -> bool {
    owed(h, Timestamp(now_ms())).is_some_and(|d| !matches!(d, Due::Later(_)))
}

/// On every member's alarm: arm the alarm for the next purge, and on the leader run the one due now.
pub async fn on_alarm(h: &Rc<Host<Authz>>) {
    let now = Timestamp(now_ms());
    let Some(due) = owed(h, now) else { return };
    if let Due::Later(at) = due {
        if let Some(at) = at {
            h.arm_in((at.0.saturating_sub(now.0).min(ARM_MAX_MS) as i64).max(1_000));
        }
        return;
    }
    let found = {
        let core = h.core.borrow();
        let Some(c) = core.as_ref().filter(|c| c.m.role() == Role::Leader) else { return };
        let ChainId::Authz(owner) = c.join.chain else { return };
        let me = (c.join.me.site, c.join.me.do_name.to_string());
        (me, (c.m.term().0, c.m.boot()), owner, c.join.record.clone(), c.m.group_fold().fold.purged())
    };
    let (me, leadership, owner, record, purged) = found;
    // The `Audit` consumer's guard (`crate::audit`): one batch per member and leadership, of either kind.
    let key = me.1.clone();
    if !crate::audit::take_guard(&key, leadership) {
        return;
    }
    let w = Rc::downgrade(h);
    spawn_local(async move {
        let Some(h) = w.upgrade() else { return crate::audit::drop_guard(&key, leadership) };
        let t0 = now_ms();
        let run = async {
            match due {
                Due::Account => account_batch(&h, owner, &record, me, purged, now).await,
                Due::Repo(r) => repo_batch(&h, owner, &record, r, now).await,
                Due::SecondPass(r) => second_pass(&h, owner, &record, r).await,
                Due::Later(_) => unreachable!("returned above"),
            }
        };
        let r = crate::host::within(BATCH_FOR, run)
            .await
            .unwrap_or_else(|| Err(format!("no answer in {} s", BATCH_FOR.as_secs())));
        match &r {
            Ok(v) => console_log!("purge {} {due:?} {}ms {v}", ChainId::Authz(owner), now_ms() - t0),
            Err(e) => console_error!("purge {} {due:?}: {e}", ChainId::Authz(owner)),
        }
        crate::audit::drop_guard(&key, leadership);
        h.arm_in(if r.is_ok() { 1_000 } else { RETRY_MS });
    });
}

/// This member's `purge_done` rows.
fn done_rows(h: &Host<Authz>) -> Vec<(RepoId, Option<Timestamp>)> {
    let sql = h.state.storage().sql();
    if sql.exec(SCHEMA, None).is_err() {
        return Vec::new();
    }
    let Ok(rows) = crate::host::rows(&sql, "SELECT repo, pass_at FROM purge_done", vec![]) else { return Vec::new() };
    rows.iter()
        .filter_map(|r| {
            let repo = RepoId(graftyard_types::DbId(crate::host::int(&r[0]).ok()?));
            Some((repo, crate::host::int(&r[1]).ok().map(|t| Timestamp(t as u64))))
        })
        .collect()
}

/// `repo` purged, with its second pass at `pass_at`, or done (`None`).
fn set_done(h: &Host<Authz>, repo: RepoId, pass_at: Option<Timestamp>) -> std::result::Result<(), String> {
    let sql = h.state.storage().sql();
    sql.exec(SCHEMA, None).map_err(|e| e.to_string())?;
    let at = pass_at.map_or(worker::SqlStorageValue::Null, |t| (t.0 as i64).into());
    sql.exec("INSERT OR REPLACE INTO purge_done (repo, pass_at) VALUES (?, ?)", vec![repo.0.0.into(), at])
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// The owner's record from its `Placement` row, as the edge and the `Audit` finisher find a repository's members, or
/// the one this member joined with when the row cannot be read (an account purge's home scrub drops it).
async fn current_record(env: &Env, owner: AccountId, joined: &PlacementRecord) -> PlacementRecord {
    crate::member::owner_record(env, owner).await.unwrap_or_else(|_| joined.clone())
}

/// The repository's Actions job logs in its owner's home bucket.
fn actions_logs(owner: AccountId, repo: RepoId) -> String {
    let chain = ChainId::Actions(owner, graftyard_actions::actions_shard(repo));
    graftyard_actions::runsvc::log_prefix(chain, repo)
}

/// One deleted repository's purge, past its `retain_until`. Refused or behind the feed: `Err`, and the alarm comes
/// back in `RETRY_MS`.
async fn repo_batch(
    h: &Rc<Host<Authz>>,
    owner: AccountId,
    record: &PlacementRecord,
    repo: RepoId,
    now: Timestamp,
) -> std::result::Result<Value, String> {
    let deleted = h.core.borrow().as_ref().ok_or("not joined")?.m.group_fold().fold.deleted(repo);
    let record = current_record(&h.env, owner, record).await;
    let second = purge_repo(h, owner, &record, repo, deleted, now, false).await?;
    Ok(json!({ "repo": repo.0.0, "secondPassAt": second.0 }))
}

/// A purged repository's second bucket pass (`graftyard_git::purge::second_pass_at`).
async fn second_pass(
    h: &Rc<Host<Authz>>,
    owner: AccountId,
    record: &PlacementRecord,
    repo: RepoId,
) -> std::result::Result<Value, String> {
    let site = crate::SiteEnv::read(&h.env).map_err(|e| e.to_string())?;
    let b = graftyard_lookup::Bindings { env: &h.env, sites: &site.sites };
    let record = current_record(&h.env, owner, record).await;
    let n = purge_run::purge_buckets(&h.env, &b, repo, &record, &actions_logs(owner, repo)).await?;
    set_done(h, repo, None)?;
    Ok(json!({ "repo": repo.0.0, "secondPass": n }))
}

/// `purge_run::purge_repo` under the owner's record, and its row in `purge_done`. The second pass's time.
async fn purge_repo(
    h: &Rc<Host<Authz>>,
    owner: AccountId,
    record: &PlacementRecord,
    repo: RepoId,
    deleted: Option<Timestamp>,
    now: Timestamp,
    early: bool,
) -> std::result::Result<Timestamp, String> {
    let site = crate::SiteEnv::read(&h.env).map_err(|e| e.to_string())?;
    let b = graftyard_lookup::Bindings { env: &h.env, sites: &site.sites };
    let t = Target { repo, record, deleted, now, early, logs: actions_logs(owner, repo) };
    match purge_run::purge_repo(&h.env, &b, &Feed::of_site(&h.env), &t).await? {
        Outcome::Purged { second_pass_at, unexported, .. } => {
            if !unexported.is_empty() {
                console_error!("purge {repo:?}: retired with entries the feed never carried: {unexported:?}");
            }
            set_done(h, repo, Some(second_pass_at))?;
            Ok(second_pass_at)
        }
        o => Err(format!("{repo:?}: {o:?}")),
    }
}

/// The account's whole purge: every command of `purge::plan`, then the two chains' members and objects. `purged`: this
/// leader's fold already holds `Purged`, so only the home shard's scrub and the retire are left, and nothing more is
/// committed on the account's own chains, whose followers may be retired already.
///
/// The order holds two reads the commands make: `Identity` `Purge` reads the account's `Authz` through its `Placement`
/// row, and the plan reads the login from its `AccountLogin` row, so the account's home `Names` shard, which holds
/// both, is scrubbed after the two `Purge`s, and a batch run again finds them until then.
async fn account_batch(
    h: &Rc<Host<Authz>>,
    owner: AccountId,
    record: &PlacementRecord,
    me: (SiteId, String),
    purged: bool,
    now: Timestamp,
) -> std::result::Result<Value, String> {
    let env = &h.env;
    // This leader's own fold: once the purge retired its followers a `fresh` read through the group cannot answer.
    let authz: id::AuthzFold = h.core.borrow().as_ref().ok_or("not joined")?.m.group_fold().fold.clone();
    // A purged account's `Identity` chain may be retired already; its scrubs committed before its `Purge`.
    let identity: Option<id::IdentityFold> = match fold_of(env, ChainId::Identity(owner), record).await {
        Ok(f) => f,
        Err(_) if purged => None,
        Err(e) => return Err(e),
    };
    let login = account_login(env, owner).await?;
    let none = id::IdentityFold::new(owner);
    let plan = account_purge::plan(owner, &authz, identity.as_ref().unwrap_or(&none), login.as_ref());
    let home = ChainId::Names(id::account_shard(owner));
    let (names, home_scrub): (Vec<_>, Vec<_>) = plan.names.into_iter().partition(|(c, _)| *c != home);
    let mut steps = 0;
    let mut repos = 0;
    if !purged {
        // Live repositories: deleted first, as `DELETE /repos` does (the name, the commit point, then the chain's
        // tombstone), then purged at once.
        let until = Timestamp(now.0 + LIVE_DELETE_KEEP_MS);
        for (key, repo) in &plan.live_repos {
            let op = id::AuthzOp::DeleteRepo { key: key.clone(), retain_until: until };
            own_commit(env, ChainId::Authz(owner), record, &operator(op)).await?;
            tombstone(h, record, *repo, until).await?;
            steps += 1;
        }
        let all: Vec<(RepoId, Option<Timestamp>)> = plan
            .live_repos
            .iter()
            .map(|(_, r)| (*r, Some(until)))
            .chain(plan.deleted_repos.iter().map(|r| (*r, authz.deleted(*r))))
            .collect();
        for (repo, deleted) in &all {
            purge_repo(h, owner, record, *repo, *deleted, now, true).await?;
            repos += 1;
        }
        for org in &plan.orgs {
            let op = id::AuthzOp::ScrubMember { user: id::UserId(owner) };
            commit(env, Step::Authz(ChainId::Authz(*org), Box::new(operator(op)))).await?;
            steps += 1;
        }
        for (chain, cmd) in plan.tokens {
            commit(env, Step::Tokens(chain, Box::new(cmd))).await?;
            steps += 1;
        }
        for (chain, cmd) in names {
            commit(env, Step::Names(chain, cmd)).await?;
            steps += 1;
        }
        if identity.is_some() {
            own_commit(env, ChainId::Identity(owner), record, &plan.identity).await?;
            steps += 1;
        }
        own_commit(env, ChainId::Authz(owner), record, &plan.authz).await?;
        steps += 1;
    }
    for (chain, cmd) in home_scrub {
        commit(env, Step::Names(chain, cmd)).await?;
        steps += 1;
    }
    let retired = retire_account(h, owner, record, me, now).await?;
    Ok(json!({ "account": owner.0.0, "steps": steps, "repos": repos, "retired": retired }))
}

/// A command as the operator, which every F406 command and the account purge's `DeleteRepo` take.
fn operator(op: id::AuthzOp) -> id::AuthzCmd {
    id::AuthzCmd { cred: graftyard_types::CredentialShard::NONE, op }
}

/// `audit::submit` for a command that must commit: a refusal is the batch's failure.
async fn commit(env: &Env, step: Step) -> std::result::Result<(), String> {
    let what = format!("{step:?}");
    if crate::audit::submit(env, step).await? {
        return Err(format!("refused: {what}"));
    }
    Ok(())
}

/// A command on the account's own `Identity` or `Authz` chain under `record`, under `audit::request_id`, as
/// `audit::submit` commits one: it reads no `Placement` row, which the `Names` scrub drops, and creates no group.
async fn own_commit<C: serde::Serialize>(
    env: &Env,
    chain: ChainId,
    record: &PlacementRecord,
    cmd: &C,
) -> std::result::Result<(), String> {
    let cmd = serde_json::to_value(cmd).map_err(|e| e.to_string())?;
    let site = crate::SiteEnv::read(env).map_err(|e| e.to_string())?;
    let b = graftyard_lookup::Bindings { env, sites: &site.sites };
    let done = graftyard_lookup::commit_as(&b, chain, record, crate::audit::request_id(chain, &cmd), cmd).await?;
    if done.get("ok").is_some() { Ok(()) } else { Err(format!("{chain}: {done}")) }
}

/// A repository chain's `Deleted` tombstone, as the `Audit` finisher's `Owed::Delete` commits it; none for a chain
/// with no group.
async fn tombstone(
    h: &Rc<Host<Authz>>,
    record: &PlacementRecord,
    repo: RepoId,
    until: Timestamp,
) -> std::result::Result<(), String> {
    let site = crate::SiteEnv::read(&h.env).map_err(|e| e.to_string())?;
    let b = graftyard_lookup::Bindings { env: &h.env, sites: &site.sites };
    let chain = ChainId::Repo(repo);
    let probe = json!({ "q": { "probe": true } }).to_string();
    if graftyard_lookup::call_opt(&b, chain, record, "/read", probe.as_bytes()).await?.is_none() {
        return Ok(());
    }
    let op = graftyard_git::lifecycle::LifecycleOp::Delete { retain_until: until };
    let request = crate::audit::request_id(chain, &serde_json::to_value(&op).map_err(|e| e.to_string())?);
    let cmd =
        graftyard_git::repo::RepoCmd::Lifecycle(graftyard_git::lifecycle::Lifecycle { op, request, first: false });
    let cmd = serde_json::to_value(&cmd).map_err(|e| e.to_string())?;
    let done = graftyard_lookup::commit_as(&b, chain, record, request, cmd).await?;
    if done.get("ok").is_some() { Ok(()) } else { Err(format!("{chain}: {done}")) }
}

/// A chain's fold under `record`, or `None` when no group answers for it.
async fn fold_of<T: serde::de::DeserializeOwned>(
    env: &Env,
    chain: ChainId,
    record: &PlacementRecord,
) -> std::result::Result<Option<T>, String> {
    match crate::audit::read_bytes(env, chain, record).await? {
        Some(b) => codec::from_bytes(&b).map(Some).map_err(|e| format!("{chain}: {e}")),
        None => Ok(None),
    }
}

/// The account's login from its `AccountLogin` row on `Names(account_shard)`, `None` once scrubbed.
async fn account_login(env: &Env, owner: AccountId) -> std::result::Result<Option<id::LoginKey>, String> {
    let chain = ChainId::Names(id::account_shard(owner));
    let record = crate::release::system_record(env, chain).await?;
    let q = json!({ "q": { "accountLogins": [owner.0.0] } });
    let (v, _) = crate::lookup::call(env, chain, &record, "/read", &q).await?;
    let l = v.pointer(&format!("/value/accountLogins/{}", owner.0.0)).and_then(Value::as_str);
    Ok(l.and_then(|l| id::Login::parse(l).ok()).map(|l| l.key()))
}

/// The account's `Identity` and `Authz` chains retired, once the feed carried their last entries (`purge_run`): first
/// both chains' objects in every site bucket and the account's Actions objects in its home bucket, which need no
/// member; then every member but this leader, `Identity`'s first; then the feed's reports; then this leader, at once,
/// since a leader whose followers are gone may lose its leadership. The members retired.
async fn retire_account(
    h: &Rc<Host<Authz>>,
    owner: AccountId,
    record: &PlacementRecord,
    me: (SiteId, String),
    now: Timestamp,
) -> std::result::Result<Vec<String>, String> {
    let env = &h.env;
    let site = crate::SiteEnv::read(env).map_err(|e| e.to_string())?;
    let b = graftyard_lookup::Bindings { env, sites: &site.sites };
    let feed = Feed::of_site(env);
    let chains = [ChainId::Identity(owner), ChainId::Authz(owner)];
    let prefixes: Vec<String> = chains.iter().flat_map(|c| graftyard_git::purge::chain_prefixes(*c)).collect();
    for s in site.sites.0.iter().filter(|s| matches!(s.link, SiteLink::Binding { .. })) {
        let bucket = graftyard_git::host::R2(env.bucket(&format!("BUCKET_{}", s.id.0)).map_err(|e| e.to_string())?);
        for p in &prefixes {
            purge_run::delete_prefix(&bucket, p).await?;
        }
    }
    let home = graftyard_git::host::R2(env.bucket(&format!("BUCKET_{}", record.home.0)).map_err(|e| e.to_string())?);
    for p in actions_prefixes(owner) {
        purge_run::delete_prefix(&home, &p).await?;
    }
    // Each chain's members are purgeable once they hold `Purged` (`Family::purgeable`): the gate's tombstone is the
    // account's, already due, so `deleted` is `now`.
    let mut retired = Vec::new();
    for chain in chains {
        let gated = match purge_run::gate_chains(&b, &feed, record, &[chain], Some(now), now, false).await? {
            Ok(g) => g,
            Err(o) => return Err(format!("{chain}: {o:?}")),
        };
        match purge_run::retire(&b, &gated, Some(&me.1)).await? {
            Ok(r) => retired.extend(r),
            Err(o) => return Err(format!("{chain}: {o:?}")),
        }
    }
    purge_run::drop_reports(&b, &feed, &chains).await?;
    // Last, this leader: its site's registry row, as `purge_run::retire` drops each other member's, then its storage.
    purge_run::unregister(&b, me.0, ChainId::Authz(owner), &me.1).await?;
    h.dying.set(true);
    crate::retire::wipe(&h.state, now_ms(), false).await.map_err(|e| e.to_string())?;
    crate::host::abort(&h.state, "graftyard account purged");
    retired.push(me.1);
    Ok(retired)
}

/// Every prefix the account's Actions objects live under in its home bucket: each of its 16 Actions shards' logs,
/// artifacts and cache chunks.
pub fn actions_prefixes(owner: AccountId) -> Vec<String> {
    let roots = [
        graftyard_actions::runsvc::LOGS_ROOT,
        graftyard_actions::artifacts::ARTIFACTS_ROOT,
        graftyard_actions::cache::CACHE_ROOT,
    ];
    (0..graftyard_actions::ACTIONS_SHARDS)
        .flat_map(|s| roots.map(|r| format!("{r}{}/", ChainId::Actions(owner, s))))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use graftyard_identity::{AccountKind, AuthzEvent, AuthzFold, NameEpoch, RepoEntry, RepoName};
    use graftyard_raft::Fold as _;
    use graftyard_types::DbId;

    const DAY: u64 = 86_400_000;

    fn fold() -> AuthzFold {
        let owner = AccountId(DbId(12 << 20 | 2));
        let mut f = AuthzFold::new(owner);
        f.apply(&AuthzEvent::Opened { kind: AccountKind::User, enterprise: None });
        f
    }

    fn name(f: &mut AuthzFold, n: &str, entry: RepoEntry) {
        f.apply(&AuthzEvent::RepoName { key: RepoName::parse(n).unwrap().key(), entry: Some(entry) });
    }

    /// A deleted repository is purged once its `retain_until` passes, not before, and the alarm is armed for it; a
    /// live one never is.
    #[test]
    fn a_deleted_repository_is_due_at_its_retain_until() {
        let mut f = fold();
        let (live, dead) = (RepoId(DbId(41)), RepoId(DbId(42)));
        name(&mut f, "x", RepoEntry::Live { repo: live, epoch: NameEpoch(1) });
        name(&mut f, "y", RepoEntry::Deleted { repo: dead, retain_until: Timestamp(90 * DAY) });
        assert_eq!(due(&f, &[], Timestamp(DAY)), Due::Later(Some(Timestamp(90 * DAY))));
        assert_eq!(due(&f, &[], Timestamp(90 * DAY)), Due::Repo(dead));
        // Purged here, its second pass done: the name stays `Deleted`, and nothing is due for it again.
        assert_eq!(due(&f, &[(dead, None)], Timestamp(91 * DAY)), Due::Later(None));
    }

    /// A purged repository's second bucket pass is due at its own time; before it, the alarm waits for it.
    #[test]
    fn a_second_pass_is_due_once_its_time_passed() {
        let f = fold();
        let r = RepoId(DbId(42));
        assert_eq!(due(&f, &[(r, Some(Timestamp(500)))], Timestamp(499)), Due::Later(Some(Timestamp(500))));
        assert_eq!(due(&f, &[(r, Some(Timestamp(500)))], Timestamp(500)), Due::SecondPass(r));
        assert_eq!(due(&f, &[], Timestamp(500)), Due::Later(None), "nothing deleted, nothing owed");
    }

    /// The account's own purge goes first once its tombstone is due, whatever its repositories owe; before that its
    /// `retain_until` arms the alarm.
    #[test]
    fn the_account_goes_first_once_its_tombstone_is_due() {
        let mut f = fold();
        let owner = f.owner.unwrap();
        name(&mut f, "y", RepoEntry::Deleted { repo: RepoId(DbId(42)), retain_until: Timestamp(10) });
        let keep = account_purge::OWN_DELETE_KEEP_MS;
        f.apply(&AuthzEvent::Deleted {
            retain_until: Timestamp(keep),
            actor: owner,
            suspended: false,
            reason: "r".into(),
        });
        assert_eq!(due(&f, &[], Timestamp(10)), Due::Repo(RepoId(DbId(42))), "the repository's own, first");
        assert_eq!(due(&f, &[], Timestamp(5)), Due::Later(Some(Timestamp(10))));
        assert_eq!(due(&f, &[], Timestamp(keep)), Due::Account);
        f.apply(&AuthzEvent::Purged { account: owner });
        assert_eq!(due(&f, &[], Timestamp(keep + 1)), Due::Account, "purged, still due for its retire");
    }

    /// The account's Actions prefixes cover all 16 shards' logs, artifacts and cache chunks, and name only its chain.
    #[test]
    fn the_accounts_actions_prefixes_cover_every_shard() {
        let owner = AccountId(DbId(7));
        let p = actions_prefixes(owner);
        assert_eq!(p.len(), 48);
        let chain = ChainId::Actions(owner, 3);
        let repo = RepoId(DbId(9));
        let logs = graftyard_actions::runsvc::log_prefix(chain, repo);
        let arts = graftyard_actions::artifacts::repo_prefix(chain, repo);
        let cache = graftyard_actions::cache::chunk_prefix(chain, graftyard_actions::cache::CacheId(5));
        for k in [logs, arts, cache] {
            assert_eq!(p.iter().filter(|x| k.starts_with(x.as_str())).count(), 1, "{k}");
        }
        assert!(!p.iter().any(|x| x.contains("actions:70.")), "no other account's");
    }
}
