//! M7-WP17's `RestoredTo` on a repository leader (`graftyard_git::repair`; `decisions/DECISIONS.md`, "`restored-to`"):
//! `/repair {"entry": n, "repos": [..], "refs": [..], "at": t, "committed": t}`, which `graft-ops` sends for each
//! committed `RepoRestore`. The leader reads what `decide` cannot, then commits `RepoCmd::Restore` under the entry's
//! request id and answers `{"done": index}`, `{"refused": err}`, or `{"failed": why}`; a follower answers `notLeader`.
//!
//! - **`to`**: the last index whose `at` is at or before t, from the first archive object whose range reaches t (as
//!   B0-30's `at` reads it), else from the stored log.
//! - **The targets**: `graftyard_git::repair::targets_at` over the fold.
//! - **The walk**: the network's shard's `/reach`, after its catch-up, with its cursor on the root chain.

use std::rc::Rc;

use graftyard_fold::{ARCHIVE_HEADER, check_archive_header, decode_archive_some};
use graftyard_git as git;
use graftyard_git::refs::ObjectId;
use graftyard_raft::{self as raft, Index, Role, codec};
use graftyard_types::{NetworkId, SiteId, Timestamp};
use serde_json::{Value, json};
use worker::*;

use crate::family::Repo;
use crate::host::{Host, err, i, int, rows, text};

type Entry = raft::LogEntry<git::repo::RepoEvent>;

/// The `/repair` route.
pub async fn route(h: &Rc<Host<Repo>>, b: Value) -> Result<Value> {
    let entry = b["entry"].as_u64().ok_or_else(|| err("entry"))?;
    let t = Timestamp(b["at"].as_u64().ok_or_else(|| err("at"))?);
    let committed = Timestamp(b["committed"].as_u64().ok_or_else(|| err("committed"))?);
    let refs: Vec<Box<str>> =
        b["refs"].as_array().ok_or_else(|| err("refs"))?.iter().filter_map(|r| r.as_str().map(Box::from)).collect();
    let names = git::repair::names(&refs).ok_or_else(|| err("refs: not ref names"))?;
    // The leader's own checks first: a follower names its leader, and a restore done here answers its index.
    let (net, record) = {
        let core = h.core.borrow();
        let c = core.as_ref().ok_or_else(|| err("not joined"))?;
        if c.m.role() != Role::Leader {
            return Ok(json!({ "error": { "notLeader": crate::host::nl_json(&c.m.not_leader()) } }));
        }
        let f = &c.m.group_fold().fold;
        if let Some(i) = git::repair::restored(&*f.core, entry) {
            return Ok(json!({ "done": i.0 }));
        }
        let graftyard_types::ChainId::Repo(repo) = c.join.chain else { return Err(err("not a repository chain")) };
        (git::tiers::network(&*f.core, repo), c.join.record.clone())
    };
    let to = match index_at(h, t).await {
        Ok(Some(to)) => to,
        Ok(None) => return Ok(json!({ "failed": "no entry at or before t" })),
        Err(e) => return Ok(json!({ "failed": e.to_string() })),
    };
    let targets = {
        let core = h.core.borrow();
        let c = core.as_ref().ok_or_else(|| err("not joined"))?;
        match git::repair::targets_at(&*c.m.group_fold().fold.core, &names, to) {
            Ok(t) => t,
            Err(e) => return Ok(json!({ "refused": e })),
        }
    };
    let oids: Vec<ObjectId> = targets.iter().filter_map(|(_, o)| *o).collect();
    let (walked, missing) = match reach(h, net, &record, &oids).await {
        Ok(r) => r,
        Err(e) => return Ok(json!({ "failed": format!("walk: {e}") })),
    };
    let cmd = git::repo::RepoCmd::Restore(git::repair::RestoreCmd { entry, to, targets, walked, missing });
    let rid = git::repair::RestoreCmd::request(entry, committed);
    let admitted = match h.input(|m, t| m.commit(t, rid, cmd)) {
        Ok(Ok(a)) => a,
        Ok(Err(e)) => return Ok(json!({ "error": crate::host::call_error_json(&e) })),
        Err(e) => return Ok(json!({ "failed": e.to_string() })),
    };
    h.served();
    Ok(match crate::host::within(std::time::Duration::from_secs(10), h.wait_ticket(admitted.ticket, None)).await {
        Some(Ok(Ok(a))) => match a.out {
            git::repo::RepoOut::Restore(Some(i)) => json!({ "done": i.0 }),
            other => json!({ "failed": format!("{other:?}") }),
        },
        Some(Ok(Err(raft::CommitError::Refused { err: git::repo::RepoErr::Restore(e), .. }))) => {
            json!({ "refused": e })
        }
        Some(Ok(Err(e))) => json!({ "failed": format!("{e:?}") }),
        Some(Err(_)) => json!({ "failed": "member reset" }),
        None => json!({ "failed": "the restore did not commit in 10 s" }),
    })
}

/// The last index whose `at` is at or before `t`: the first archived range whose last entry is at or past `t`, read
/// from a bucket, else the stored log. `None` when the chain's first entry is after `t`.
async fn index_at(h: &Rc<Host<Repo>>, t: Timestamp) -> Result<Option<Index>> {
    let sql = h.state.storage().sql();
    let q = "SELECT from_idx, key FROM archive_keys WHERE to_at >= ? ORDER BY from_idx LIMIT 1";
    if let Some(r) = rows(&sql, q, vec![i(t.0)])?.into_iter().next() {
        let from = int(&r[0])? as u64;
        let key = text(&r[1])?.to_owned();
        let es = archived(h, &key).await?;
        return Ok(Some(match es.iter().rev().find(|e| e.at <= t) {
            Some(e) => e.index,
            None => Index(from - 1),
        })
        .filter(|i| i.0 > 0));
    }
    // Past every archived range: the stored log holds it. Its rows are in index order, and `at` never falls along it.
    let mut found = None;
    for r in rows(&sql, "SELECT idx, row FROM log ORDER BY idx", vec![])? {
        let e: Entry = codec::from_bytes(crate::host::blob(&r[1])?).map_err(|e| err(e.to_string()))?;
        if e.at > t {
            break;
        }
        found = Some(e.index);
    }
    if found.is_none() {
        // Every stored entry is after t: the last archived one is the answer, when one is.
        let q = "SELECT to_idx FROM archive_keys ORDER BY from_idx DESC LIMIT 1";
        found = rows(&sql, q, vec![])?.first().map(|r| int(&r[0])).transpose()?.map(|i| Index(i as u64));
    }
    Ok(found)
}

/// The entries of the archive object `key`, from the first content site's bucket that holds it.
async fn archived(h: &Rc<Host<Repo>>, key: &str) -> Result<Vec<Entry>> {
    let sites: Vec<SiteId> = {
        let core = h.core.borrow();
        let c = core.as_ref().ok_or_else(|| err("not joined"))?;
        c.join.record.content_sites().to_vec()
    };
    for s in sites {
        let Some(o) = h.env.bucket(&format!("BUCKET_{}", s.0))?.get(key).execute().await? else { continue };
        let b = o.body().ok_or_else(|| err("no body"))?.bytes().await?;
        return archive_entries(&b).map_err(|e| err(format!("{key}: {e}")));
    }
    Err(err(format!("{key} is in no bucket")))
}

/// The entries of an archive object's bytes, in either format: a stripped row (`ARCHIVE_FORMAT_STRIPPED`, a chain with
/// GC on at a site with `GRAFTYARD_INLINE_GC`) keeps the entry's index and `at`, which is all `index_at` reads. B0-28's
/// bed: read as stored rows, every stripped object failed "codec version 252", and no restore past one could run.
fn archive_entries(b: &[u8]) -> std::result::Result<Vec<Entry>, String> {
    let format = check_archive_header(b).map_err(|e| e.to_string())?;
    let (rs, _, _) = decode_archive_some(&b[ARCHIVE_HEADER..]);
    rs.into_iter().map(|r| git::inline::archived_entry(format, r).map(|(e, _)| e)).collect()
}

/// The network shard's `/reach` over `targets`: its cursor and the objects it found missing. The network's own
/// record places the shard (F320), as a promotion's does.
async fn reach(
    h: &Rc<Host<Repo>>,
    net: NetworkId,
    own: &graftyard_types::PlacementRecord,
    targets: &[ObjectId],
) -> std::result::Result<(Index, Vec<ObjectId>), String> {
    let chain = graftyard_types::ChainId::Repo(net.root());
    let record = crate::member::net_record(&h.env, chain, net, own).await?;
    let site = crate::SiteEnv::read(&h.env).map_err(|e| e.to_string())?;
    let at = git::promote_sites(&record, site.id).into_iter().next().ok_or("no content site")?;
    let region = site.sites.get(at).ok_or("site not in GRAFTYARD_SITES")?.region;
    let stub = h
        .env
        .durable_object(&format!("SHARD_{}", at.0))
        .and_then(|ns| ns.get_by_name_with_location_hint(&git::first_shard_name(net, at), region.hint()))
        .map_err(|e| e.to_string())?;
    let rec = serde_json::to_string(&record).map_err(|e| e.to_string())?;
    let url = format!(
        "https://shard/reach?wait=60&{}&record={}",
        git::shard_query(net.root(), net),
        js_sys::encode_uri_component(&rec)
    );
    let body: String = targets.iter().map(|o| format!("{}\n", o.hex())).collect();
    let mut init = RequestInit::new();
    init.with_method(Method::Post).with_body(Some(body.into()));
    let req = Request::new_with_init(&url, &init).map_err(|e| e.to_string())?;
    let mut r = stub.fetch_with_request(req).await.map_err(|e| e.to_string())?;
    if r.status_code() != 200 {
        return Err(format!("shard /reach: {} {}", r.status_code(), r.text().await.unwrap_or_default()));
    }
    let v: Value = r.json().await.map_err(|e| e.to_string())?;
    let walked = Index(v["walked"].as_u64().ok_or("no walked")?);
    let missing = v["missing"]
        .as_array()
        .ok_or("no missing")?
        .iter()
        .map(|o| o.as_str().and_then(|h| ObjectId::parse_hex(h.as_bytes())).ok_or_else(|| format!("oid {o}")))
        .collect::<std::result::Result<_, _>>()?;
    Ok((walked, missing))
}

// ---- M7-WP17's reset (`graftyard_git::repair::ResetEvent`; `decisions/DECISIONS.md`, "`reset-to`") ----
//
// - **`reset_prep`.** One row per member: the reset it prepares (`entry`, `to`), its state (`running`, `ready`, or
//   `refused:<why>`), and once ready the content digests and sums of both prepared tiers. The prepared tables are
//   named for `entry` and `to` (`crate::tier::reset_prefix`).
// - **The alarm** (`on_alarm`): a member whose fold holds a pending reset (`reset_pending`) with no row for it starts
//   `crate::load`'s reset job, after dropping any other entry's prepared tables; tables for a reset that is done,
//   gone, or lapsed (`RESET_TRY`) are dropped. A `ready` row fills the fold's prepared slot.
// - **`/reset_prep`**, any member: its row's state. **`/repo_reset`**, the leader, for each committed `RepoReset`:
//   commits the `Prepare`, then records the `To` once a majority of voters, itself among them, is ready with its own
//   digests.

/// The member's prepare table.
pub const RESET_PREP: &str = "CREATE TABLE IF NOT EXISTS reset_prep (id INTEGER PRIMARY KEY CHECK (id = 1), entry INTEGER NOT NULL, to_idx INTEGER NOT NULL, state TEXT NOT NULL, row TEXT)";

/// What a `ready` row keeps: each tier's content digest and sum (`graftyard_fold::content_digest`).
#[derive(serde::Serialize, serde::Deserialize)]
struct Ready {
    digests: [graftyard_types::Digest; 2],
    sums: [[u8; 32]; 2],
}

/// The member's prepare row: `(entry, to, state, ready)`.
type PrepRow = (u64, Index, String, Option<Ready>);

fn prep_row(sql: &SqlStorage) -> Result<Option<PrepRow>> {
    let r = rows(sql, "SELECT entry, to_idx, state, row FROM reset_prep WHERE id = 1", vec![])?;
    let Some(r) = r.first() else { return Ok(None) };
    let ready = match &r[3] {
        SqlStorageValue::String(s) => serde_json::from_str(s).ok(),
        _ => None,
    };
    Ok(Some((int(&r[0])? as u64, Index(int(&r[1])? as u64), text(&r[2])?.to_owned(), ready)))
}

fn set_prep(sql: &SqlStorage, entry: u64, to: Index, state: &str, ready: Option<&Ready>) -> Result<()> {
    let row: SqlStorageValue = match ready {
        Some(r) => serde_json::to_string(r)?.into(),
        None => SqlStorageValue::Null,
    };
    sql.exec(
        "INSERT OR REPLACE INTO reset_prep (id, entry, to_idx, state, row) VALUES (1, ?, ?, ?, ?)",
        vec![i(entry), i(to.0), state.into(), row],
    )?;
    Ok(())
}

/// Drops the tables prepared for `entry` and `to`, and the member's row if it names them.
pub(crate) fn drop_prepared(sql: &SqlStorage, entry: u64, to: Index) -> Result<()> {
    let pre = crate::tier::reset_prefix(entry, to);
    for s in [git::tiers::CORE, git::tiers::METADATA] {
        for q in crate::tier::drop_in(&s, pre) {
            sql.exec(&q, None)?;
        }
    }
    sql.exec("DELETE FROM reset_prep WHERE entry = ? AND to_idx = ?", vec![i(entry), i(to.0)])?;
    Ok(())
}

/// A reset's prepare refused, by `crate::load`'s room check: the row says why, and the leader's `/repo_reset` answers
/// it to `graft-ops`, which pages.
pub(crate) fn prepare_refused(sql: &SqlStorage, entry: u64, to: Index, why: &str) -> Result<()> {
    set_prep(sql, entry, to, &format!("refused:{why}"), None)
}

/// A load job that failed: if it was a reset's prepare, its row goes, so the alarm starts it again.
pub(crate) fn prepare_failed(sql: &SqlStorage, job: &crate::load::Job, why: &str) {
    if let Some((entry, to)) = job.reset() {
        console_error!("reset {entry} prepare at {to:?} failed: {why}");
        let _ = sql.exec("DELETE FROM reset_prep WHERE entry = ? AND to_idx = ?", vec![i(entry), i(to.0)]);
    }
}

/// `crate::load`'s reset job finished: both tiers stand at `to`. Their digests go in the row, and the fold's slot is
/// filled.
pub(crate) fn prepared(
    h: &Rc<Host<Repo>>,
    sql: &SqlStorage,
    entry: u64,
    to: Index,
    core: &crate::tier::TierSql,
    meta: &crate::tier::TierSql,
) -> Result<()> {
    for (t, s) in [("core", core), ("metadata", meta)] {
        let applied = graftyard_fold::meta(s).applied;
        if applied != to {
            return Err(err(format!("the prepared {t} tier stands at {applied:?}, not {to:?}")));
        }
    }
    let p = git::repair::Prepared::new(entry, to, Box::new(core.clone()), Box::new(meta.clone()));
    set_prep(sql, entry, to, "ready", Some(&Ready { digests: p.digests, sums: p.sums }))?;
    if let Some(c) = h.core.borrow().as_ref() {
        *c.m.group_fold().fold.prepared.borrow_mut() = Some(p);
    }
    Ok(())
}

/// Fills the fold's slot from a `ready` row, when it holds nothing for it: after a restore, or once the job ended.
fn fill_slot(h: &Rc<Host<Repo>>, sql: &SqlStorage) -> Result<()> {
    let Some((entry, to, state, Some(r))) = prep_row(sql)? else { return Ok(()) };
    if state != "ready" {
        return Ok(());
    }
    let core = h.core.borrow();
    let Some(c) = core.as_ref() else { return Ok(()) };
    let slot = &c.m.group_fold().fold.prepared;
    if slot.borrow().as_ref().is_some_and(|p| p.entry == entry && p.to == to) {
        return Ok(());
    }
    let (pc, pm) = crate::tier::tiers_in(sql, crate::tier::reset_prefix(entry, to), true)?;
    *slot.borrow_mut() = Some(git::repair::Prepared {
        entry,
        to,
        tiers: [Box::new(pc), Box::new(pm)],
        digests: r.digests,
        sums: r.sums,
    });
    Ok(())
}

/// The member's alarm step: start, keep, or drop prepared content as its fold's `reset` rows say.
pub async fn on_alarm(h: &Rc<Host<Repo>>) {
    if let Err(e) = step(h) {
        console_error!("reset prepare: {e}");
    }
}

fn step(h: &Rc<Host<Repo>>) -> Result<()> {
    let sql = h.state.storage().sql();
    let (pending, row_of) = {
        let core = h.core.borrow();
        let Some(c) = core.as_ref() else { return Ok(()) };
        let f = &c.m.group_fold().fold;
        let now = Timestamp(crate::now_ms());
        let pending = git::repair::reset_pending(&*f.core, now);
        let have = prep_row(&sql)?;
        let row = have.as_ref().map(|(e, _, _, _)| git::repair::reset_row(&*f.core, *e));
        (pending, have.map(|h| (h, row.flatten())))
    };
    // Tables for another reset, or for one done, gone or lapsed, are dropped.
    if let Some(((entry, to, _, _), row)) = &row_of {
        let live = pending.as_ref().is_some_and(|(e, r)| e == entry && r.to == *to);
        if !live {
            drop_prepared(&sql, *entry, *to)?;
            if let Some(c) = h.core.borrow().as_ref() {
                let slot = &c.m.group_fold().fold.prepared;
                if slot.borrow().as_ref().is_some_and(|p| p.entry == *entry)
                    && row.as_ref().is_none_or(|r| r.done.is_some())
                {
                    *slot.borrow_mut() = None;
                }
            }
        }
    }
    let Some((entry, r)) = pending else { return Ok(()) };
    match prep_row(&sql)? {
        Some((e, to, state, _)) if e == entry && to == r.to => {
            if state == "ready" {
                fill_slot(h, &sql)?;
            }
            // A running row whose job is gone (an install's source replaced it, `crate::load::want`) starts again.
            let job = crate::load::running(&sql);
            if state == "running" && job.is_none_or(|j| j.reset() != Some((e, to))) {
                begin(h, &sql, e, to)?;
            }
            Ok(())
        }
        _ => begin(h, &sql, entry, r.to),
    }
}

/// Starts a prepare unless another load job runs: one load job at a time.
fn begin(h: &Rc<Host<Repo>>, sql: &SqlStorage, entry: u64, to: Index) -> Result<()> {
    if crate::load::running(sql).is_some() {
        return Ok(());
    }
    let job = crate::load::reset_job(h, entry, to)?;
    set_prep(sql, entry, to, "running", None)?;
    crate::load::start(h, &job)
}

/// After restore: tables for a reset no longer pending go, and the slot is filled again from a `ready` row.
pub fn restored(h: &Rc<Host<Repo>>) {
    if let Err(e) = step(h) {
        console_error!("reset prepare not restored: {e}");
    }
}

/// `/reset_prep {"entry", "to"}`: this member's readiness for that reset, starting its prepare if the alarm has not.
pub fn prep_route(h: &Rc<Host<Repo>>, b: &Value) -> Result<Value> {
    let entry = b["entry"].as_u64().ok_or_else(|| err("entry"))?;
    let to = Index(b["to"].as_u64().ok_or_else(|| err("to"))?);
    let sql = h.state.storage().sql();
    step(h)?;
    Ok(match prep_row(&sql)? {
        Some((e, t, state, Some(r))) if e == entry && t == to && state == "ready" => {
            json!({ "ready": { "digests": [r.digests[0].hex(), r.digests[1].hex()] } })
        }
        Some((e, t, state, _)) if e == entry && t == to => match state.strip_prefix("refused:") {
            Some(why) => json!({ "refused": why }),
            None => json!({ "preparing": state }),
        },
        _ => json!({ "preparing": "not started" }),
    })
}

/// `/repo_reset {"entry", "repo", "at", "committed"}`: `graft-ops`' ask for a committed `RepoReset`. The leader commits
/// the `Prepare` once, then answers `{"preparing": ..}` until a majority of voters, itself among them, reports the
/// same digests, records the `To`, and answers `{"done": index}`. A refusal is `{"refused": ..}`.
pub async fn reset_route(h: &Rc<Host<Repo>>, b: Value) -> Result<Value> {
    let entry = b["entry"].as_u64().ok_or_else(|| err("entry"))?;
    let t = Timestamp(b["at"].as_u64().ok_or_else(|| err("at"))?);
    let committed = Timestamp(b["committed"].as_u64().ok_or_else(|| err("committed"))?);
    let (net, record, row) = {
        let core = h.core.borrow();
        let c = core.as_ref().ok_or_else(|| err("not joined"))?;
        if c.m.role() != Role::Leader {
            return Ok(json!({ "error": { "notLeader": crate::host::nl_json(&c.m.not_leader()) } }));
        }
        let f = &c.m.group_fold().fold;
        let row = git::repair::reset_row(&*f.core, entry);
        if let Some(i) = row.as_ref().and_then(|r| r.done) {
            return Ok(json!({ "done": i.0 }));
        }
        let graftyard_types::ChainId::Repo(repo) = c.join.chain else { return Err(err("not a repository chain")) };
        (git::tiers::network(&*f.core, repo), c.join.record.clone(), row)
    };
    if let Some(row) = row {
        return drive(h, entry, row.to).await;
    }
    let to = match index_at(h, t).await {
        Ok(Some(to)) => to,
        Ok(None) => return Ok(json!({ "failed": "no entry at or before t" })),
        Err(e) => return Ok(json!({ "failed": e.to_string() })),
    };
    let targets = {
        let core = h.core.borrow();
        let c = core.as_ref().ok_or_else(|| err("not joined"))?;
        match git::repair::reset_targets(&*c.m.group_fold().fold.core, to) {
            Ok(t) => t,
            Err(e) => return Ok(json!({ "refused": e })),
        }
    };
    let oids: Vec<ObjectId> = targets.iter().filter_map(|(_, o)| *o).collect();
    let (walked, missing) = match reach(h, net, &record, &oids).await {
        Ok(r) => r,
        Err(e) => return Ok(json!({ "failed": format!("walk: {e}") })),
    };
    let cmd = git::repo::RepoCmd::Reset(git::repair::ResetCmd { entry, to, targets, walked, missing });
    let rid = git::repair::ResetCmd::request(entry, committed);
    let admitted = match h.input(|m, t| m.commit(t, rid, cmd)) {
        Ok(Ok(a)) => a,
        Ok(Err(e)) => return Ok(json!({ "error": crate::host::call_error_json(&e) })),
        Err(e) => return Ok(json!({ "failed": e.to_string() })),
    };
    h.served();
    Ok(match crate::host::within(std::time::Duration::from_secs(10), h.wait_ticket(admitted.ticket, None)).await {
        Some(Ok(Ok(a))) => match a.out {
            git::repo::RepoOut::Reset(Some(to)) => {
                h.arm_in(0);
                json!({ "preparing": to.0 })
            }
            other => json!({ "failed": format!("{other:?}") }),
        },
        Some(Ok(Err(raft::CommitError::Refused { err: git::repo::RepoErr::Restore(e), .. }))) => {
            json!({ "refused": e })
        }
        Some(Ok(Err(e))) => json!({ "failed": format!("{e:?}") }),
        Some(Err(_)) => json!({ "failed": "member reset" }),
        None => json!({ "failed": "the reset did not commit in 10 s" }),
    })
}

/// A prepared reset on the leader: each voter's readiness, and the `To` once a majority, the leader among them, is
/// ready with the leader's digests.
async fn drive(h: &Rc<Host<Repo>>, entry: u64, to: Index) -> Result<Value> {
    let (me, voters) = {
        let core = h.core.borrow();
        let c = core.as_ref().ok_or_else(|| err("not joined"))?;
        let voters: Vec<(SiteId, String)> = match c.m.latest_config() {
            raft::GroupConfig::Normal(p) | raft::GroupConfig::Degraded { placement: p, .. } => {
                p.voters().iter().map(|m| (m.site, m.do_name.to_string())).collect()
            }
            raft::GroupConfig::Joint { .. } => return Ok(json!({ "preparing": "a config change runs" })),
        };
        (c.m.me(), voters)
    };
    let mine = prep_route(h, &json!({ "entry": entry, "to": to.0 }))?;
    let Some(want) = mine["ready"]["digests"].as_array().cloned() else {
        return Ok(match mine.get("refused") {
            Some(why) => json!({ "refused": { "Room": me.0, "why": why } }),
            None => json!({ "preparing": mine }),
        });
    };
    let site = crate::SiteEnv::read(&h.env)?;
    let body = json!({ "entry": entry, "to": to.0 }).to_string();
    let mut ready = 1;
    let mut answers = vec![json!({ "site": me.0, "ready": true })];
    for (s, name) in voters.iter().filter(|(s, _)| *s != me) {
        let mut init = RequestInit::new();
        init.with_method(Method::Post).with_body(Some(body.clone().into()));
        let v = match site.member(&h.env, *s, name) {
            Ok(stub) => {
                match stub.fetch_with_request(Request::new_with_init("https://member/reset_prep", &init)?).await {
                    Ok(mut r) => r.json::<Value>().await.unwrap_or(Value::Null),
                    Err(e) => json!({ "error": e.to_string() }),
                }
            }
            Err(e) => json!({ "error": e.to_string() }),
        };
        if let Some(why) = v.get("refused") {
            return Ok(json!({ "refused": { "Room": s.0, "why": why } }));
        }
        if v["ready"]["digests"].as_array() == Some(&want) {
            ready += 1;
        }
        answers.push(json!({ "site": s.0, "answer": v }));
    }
    if ready * 2 <= voters.len() {
        return Ok(json!({ "preparing": answers }));
    }
    record_to(h, entry, to).await
}

/// Records the `To`: the leader's prepared digests, and every ref its prepared core moves, checked as every follower
/// checks it.
async fn record_to(h: &Rc<Host<Repo>>, entry: u64, to: Index) -> Result<Value> {
    use graftyard_raft::{Fold as _, Scratch as _};
    let format = git::repair::REPO_FORMAT_RESET;
    let ev = {
        let core = h.core.borrow();
        let c = core.as_ref().ok_or_else(|| err("not joined"))?;
        let f = &c.m.group_fold().fold;
        let slot = f.prepared.borrow();
        let Some(p) = slot.as_ref().filter(|p| p.entry == entry && p.to == to) else {
            return Ok(json!({ "preparing": "the leader's slot is empty" }));
        };
        let ev = git::repo::RepoEvent::Reset(git::repair::ResetEvent::To {
            entry,
            to,
            digests: p.digests,
            updates: p.updates(&f.core),
        });
        drop(slot);
        let mut s = f.scratch();
        s.set_format(format);
        if let Err(e) = s.check(&ev) {
            return Ok(json!({ "failed": format!("the leader refuses its own To: {e}") }));
        }
        ev
    };
    let rid = graftyard_lookup::request_id();
    let rx = h.wait_recorded(rid);
    match h.input(|m, t| m.record(t, rid, format, vec![ev]))? {
        Ok(()) => {}
        Err(e) => return Ok(json!({ "error": crate::host::call_error_json(&e) })),
    }
    h.served();
    Ok(match crate::host::within(std::time::Duration::from_secs(10), rx).await {
        Some(Ok(Ok(i))) => json!({ "done": i.0 }),
        Some(Ok(Err(e))) => json!({ "failed": format!("{e:?}") }),
        Some(Err(_)) => json!({ "failed": "member reset" }),
        None => json!({ "failed": "the To did not commit in 10 s" }),
    })
}

#[cfg(test)]
mod tests {
    use graftyard_git::log_archive::archive_object_in;
    use graftyard_raft::{EntryBody, LogEntry, Term, TierSet};
    use graftyard_types::{ChainId, DbId, Digest, RepoId, RequestId, Ulid};

    use super::*;

    /// Both archive formats read back to the same indexes and times: the stored one, and the stripped one whose rows
    /// begin with the entry's digest and an inline pack's reference.
    #[test]
    fn index_at_reads_a_stripped_archive_as_a_stored_one() {
        let chain = ChainId::Repo(RepoId(DbId(65536)));
        let rows: Vec<_> = (5..8u64)
            .map(|i| {
                let e: Entry = LogEntry {
                    term: Term(2),
                    index: Index(i),
                    prev: Digest([i as u8; 32]),
                    format: git::repo::REPO_FORMAT_V1,
                    tiers: TierSet::CORE,
                    at: Timestamp(1_000 * i),
                    requests: Default::default(),
                    extend: None,
                    body: EntryBody::Events(vec![git::repo::RepoEvent::Refs {
                        push: RequestId(Ulid(i as u128)),
                        actor: None,
                        updates: Vec::new(),
                        pack: Some(git::PackRef::Inline(format!("PACK {i}").into_bytes())),
                    }]),
                };
                (Index(i), e.at, codec::to_bytes(&e))
            })
            .collect();
        let want: Vec<(u64, u64)> = rows.iter().map(|(i, at, _)| (i.0, at.0)).collect();
        for stripped in [false, true] {
            let ((obj, _), inline) = archive_object_in(chain, &rows, stripped).unwrap();
            assert_eq!(inline.len(), if stripped { 3 } else { 0 });
            let got: Vec<(u64, u64)> = archive_entries(&obj).unwrap().iter().map(|e| (e.index.0, e.at.0)).collect();
            assert_eq!(got, want, "stripped: {stripped}");
        }
    }
}
