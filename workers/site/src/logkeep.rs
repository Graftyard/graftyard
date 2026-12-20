//! F404: every chain whose fold is one blob (`Identity`, `Authz`, `Names`, `Tokens`, `Network`, `Actions`, `Ids`) keeps
//! `graftyard_fold::LOG_KEEP` of log, as a repository chain does (`decisions/DECISIONS.md`, "`log-keep`";
//! `design/DESIGN.md`, Shape, "Packs"). `Release` keeps its whole log: every view replays it from genesis.
//!
//! - **Snapshot first.** A leading member puts its fold as of `applied` in a snapshot object (`snapshot_bytes`), create-only
//!   in the first two content buckets of its record, and records `LogArchived::Snapshot`. It takes one when the chain
//!   has none above its last archive, or the newest is `SNAP_EVERY` older than `applied` by entry time.
//! - **Ranges after.** Once a committed snapshot at `T` is `LOG_KEEP` old by wall clock and at or below every consumer's
//!   cursor on the chain (`Kept::floor`), the leader archives entries from the last archive through `T` in pieces of at
//!   most `ARCHIVE_RANGE_MAX`, each as an archive object put the same way and a `LogArchived::Range` toward `T`. Only
//!   the piece that ends at `T` truncates: members drop their stored log below `T` once they can HEAD its key in two
//!   buckets (`Host::truncate`), so the stored log holds `LOG_KEEP` to `LOG_KEEP + SNAP_EVERY` of entries.
//! - **Install.** After truncating, a member names the snapshot at `T` as its install source (`set_source`); a member
//!   sent it reads the object, checks its digest, and installs the fold with an empty `request` table: every request
//!   row at or below `T` is `LOG_KEEP` old, far past `REQUEST_RETENTION`.
//! - **When.** Each leader's alarm checks at most once per `CHECK_EVERY_MS`; nothing runs before a site day enables the
//!   family's format (`crate::release::switch`, `GRAFTYARD_LOG_KEEP`). A lifeboat never truncates (`Host::truncate`).
//!   A chain no one writes and no one leads takes its archive at its next leadership.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use graftyard_fold::LogArchived;
use graftyard_git::{self as git, Bucket as _, PutNew};
use graftyard_raft::{
    self as raft, EntryBody, Format, GroupConfig, IdBlock, Index, InstallSource, InstallWanted, Role, codec,
};
use graftyard_types::{Digest, Tier, Timestamp};
use sha2::Digest as _;
use worker::wasm_bindgen_futures::spawn_local;
use worker::*;

use crate::family::{ArchivedRange, Family, Stmt, store_blob};
use crate::host::{Host, blob, int, rows, text};
use crate::now_ms;

/// The family's tables beside the member's: each committed snapshot, and the install source a truncated member names.
pub const SCHEMA: &[&str] = &[
    "CREATE TABLE IF NOT EXISTS log_snapshots (to_idx INTEGER PRIMARY KEY, to_at INTEGER NOT NULL, key TEXT NOT NULL)",
    "CREATE TABLE IF NOT EXISTS install_source (id INTEGER PRIMARY KEY CHECK (id = 1), row BLOB NOT NULL)",
];

/// How often a leader asks whether anything is due [guess]: each ask reads two small tables and walks no log.
const CHECK_EVERY_MS: u64 = 3_600_000;
/// A new snapshot once the newest is this much older than `applied` by entry time [guess: a few KB a week per chain].
const SNAP_EVERY_MS: u64 = 7 * 86_400_000;
/// One step's wall time at most, as `crate::archive`'s.
const STEP_FOR: std::time::Duration = std::time::Duration::from_secs(60);

/// A blob-fold family that keeps `LOG_KEEP` of log.
pub trait Kept: Family<Fold: serde::Serialize + serde::de::DeserializeOwned> {
    /// The format its `Archived` is recorded in.
    const FORMAT: Format;
    fn wrap(a: LogArchived) -> Self::Ev;
    fn unwrap(ev: &Self::Ev) -> Option<&LogArchived>;
    /// The highest index every consumer that reads this chain's stored log has passed (the `Audit`, `Counts` or
    /// `RunOwner` cursor), or `None` when none runs here: no entry above it is archived, or the consumer would find it
    /// in no stored log.
    fn floor(_env: &Env, _fold: &Self::Fold) -> Option<Index> {
        None
    }
}

/// The object a snapshot names: the fold as of `to`, with entry `to`'s time and the committed config and id block
/// there, which an install needs and the log below `to` no longer gives.
pub fn snapshot_bytes(
    to_at: Timestamp,
    config: Option<&(Index, GroupConfig)>,
    id_block: Option<IdBlock>,
    fold: &[u8],
) -> Vec<u8> {
    codec::to_bytes(&(to_at, config, id_block, fold))
}

/// A snapshot object's parts, once its bytes match `digest`.
pub type Snapshot = (Timestamp, Option<(Index, GroupConfig)>, Option<IdBlock>, Vec<u8>);

pub fn read_snapshot(bytes: &[u8], digest: Digest) -> std::result::Result<Snapshot, String> {
    if Digest(sha2::Sha256::digest(bytes).into()) != digest {
        return Err("the snapshot's bytes do not match its key's digest".into());
    }
    codec::from_bytes(bytes).map_err(|e| format!("snapshot: {e}"))
}

/// The object key `a` names.
pub fn key(a: &LogArchived) -> git::R2Key {
    match *a {
        LogArchived::Snapshot { chain, to, digest, .. } => {
            git::R2Key::Snapshot { chain, tier: Tier::Core, from: Index(0), to, digest }
        }
        LogArchived::Range { chain, from, to, digest, .. } => git::R2Key::Archive { chain, from, to, digest },
    }
}

/// `Family::archived` for a kept family: each `Archived` of the entry, a snapshot as its own row.
pub fn archived<F: Kept>(e: &raft::LogEntry<F::Ev>) -> Vec<ArchivedRange> {
    let EntryBody::Events(evs) = &e.body else { return Vec::new() };
    evs.iter()
        .filter_map(F::unwrap)
        .map(|a| {
            let (from, to, to_at) = match *a {
                LogArchived::Snapshot { to, to_at, .. } => (to, to, to_at),
                LogArchived::Range { from, to, to_at, .. } => (from, to, to_at),
            };
            ArchivedRange {
                key: key(a).to_string(),
                from: from.0,
                to: to.0,
                to_at: to_at.0,
                snapshot: matches!(a, LogArchived::Snapshot { .. }),
                truncate: a.truncates(),
            }
        })
        .collect()
}

/// What a leader does next (`plan`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plan {
    Idle,
    /// Snapshot the fold at `applied`.
    Snapshot,
    /// Archive from `from` toward the committed snapshot at `to`.
    Range {
        from: u64,
        to: u64,
    },
}

/// The next step from what the member stores: `last` the last archived index (or its installed base), `snaps` each
/// committed snapshot as `(to, to_at)`, `applied` and its entry's time, `floor` from `Kept::floor`, and the wall clock.
pub fn plan(last: u64, snaps: &[(u64, u64)], applied: (u64, u64), floor: Option<u64>, now: u64) -> Plan {
    let keep = graftyard_fold::LOG_KEEP.as_millis() as u64;
    let floor = floor.unwrap_or(u64::MAX);
    if let Some(&(to, _)) =
        snaps.iter().filter(|(to, at)| *to > last && *to <= floor && at.saturating_add(keep) <= now).max()
    {
        return Plan::Range { from: last + 1, to };
    }
    let newest = snaps.iter().max();
    let due = newest.is_none_or(|&(to, at)| applied.0 > to && applied.1 >= at.saturating_add(SNAP_EVERY_MS));
    if applied.0 > last && due { Plan::Snapshot } else { Plan::Idle }
}

/// Whether the family's `Archived` is on here: once a site day enabled its format.
fn enabled<F: Kept>(env: &Env) -> bool {
    crate::release::switch(env, "GRAFTYARD_LOG_KEEP", &[F::FORMAT])
}

thread_local! {
    /// Members of this isolate with a run in flight, and when each last asked, by object name.
    static RUNNING: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
    static CHECKED: RefCell<HashMap<String, u64>> = RefCell::new(HashMap::new());
    static INSTALLING: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
}

/// On a leader's alarm: at most one check an hour, and a run of steps while one is due.
pub fn on_alarm<F: Kept>(h: &Rc<Host<F>>) {
    let key = {
        let core = h.core.borrow();
        let Some(c) = core.as_ref().filter(|c| c.m.role() == Role::Leader) else { return };
        c.join.me.do_name.to_string()
    };
    let now = now_ms();
    if RUNNING.with(|r| r.borrow().contains(&key))
        || CHECKED.with(|c| c.borrow().get(&key).is_some_and(|at| now < at + CHECK_EVERY_MS))
        || crate::lifeboat::mode(&h.env)
        || !enabled::<F>(&h.env)
    {
        return;
    }
    CHECKED.with(|c| c.borrow_mut().insert(key.clone(), now));
    RUNNING.with(|r| r.borrow_mut().insert(key.clone()));
    let w = Rc::downgrade(h);
    spawn_local(async move {
        // At most a few steps: the pieces of one range, after its snapshot.
        for _ in 0..32 {
            let Some(h) = w.upgrade() else { break };
            match crate::host::within(STEP_FOR, step(&h)).await.unwrap_or_else(|| Err("a step timed out".into())) {
                Ok(true) => continue,
                Ok(false) => break,
                Err(e) => {
                    note(&h, format!("logkeep: {e}"));
                    break;
                }
            }
        }
        RUNNING.with(|r| r.borrow_mut().remove(&key));
    });
}

fn note<F: Family>(h: &Rc<Host<F>>, m: String) {
    console_error!("{m}");
    let mut s = h.stats.borrow_mut();
    if s.alarms.len() < 50 {
        s.alarms.push(format!("{} {m}", now_ms()));
    }
}

fn int_of(r: &[SqlStorageValue], n: usize) -> u64 {
    r.get(n).and_then(|v| int(v).ok()).unwrap_or(0) as u64
}

/// The last archived index: the newest range's end, or the base an install left.
fn last_archived(sql: &SqlStorage) -> Result<u64> {
    let a = rows(sql, "SELECT max(to_idx) FROM archive_keys", vec![])?.first().map_or(0, |r| int_of(r, 0));
    let b = rows(sql, "SELECT idx FROM log_base WHERE id = 1", vec![])?.first().map_or(0, |r| int_of(r, 0));
    Ok(a.max(b))
}

fn snapshots(sql: &SqlStorage) -> Result<Vec<(u64, u64)>> {
    Ok(rows(sql, "SELECT to_idx, to_at FROM log_snapshots", vec![])?
        .iter()
        .map(|r| (int_of(r, 0), int_of(r, 1)))
        .collect())
}

/// One step: `Ok(true)` when it recorded something and another may be due.
async fn step<F: Kept>(h: &Rc<Host<F>>) -> std::result::Result<bool, String> {
    h.settled().await;
    let sql = h.state.storage().sql();
    let (last, snaps) = (last_archived(&sql).map_err(|e| e.to_string())?, snapshots(&sql).map_err(|e| e.to_string())?);
    let (chain, record, applied, floor) = {
        let core = h.core.borrow();
        let c = core.as_ref().filter(|c| c.m.role() == Role::Leader).ok_or("not leading")?;
        let gf = c.m.group_fold();
        let at = entry_at::<F>(h, &sql, gf.applied()).map_or(0, |e| e.at.0);
        (c.join.chain, c.join.record.clone(), (gf.applied().0, at), F::floor(&h.env, &gf.fold).map(|i| i.0))
    };
    match plan(last, &snaps, applied, floor, now_ms()) {
        Plan::Idle => Ok(false),
        Plan::Snapshot => {
            let (a, bytes) = {
                let core = h.core.borrow();
                let c = core.as_ref().ok_or("not joined")?;
                let gf = c.m.group_fold();
                let to = gf.applied();
                let to_at = Timestamp(entry_at::<F>(h, &sql, to).ok_or("no entry at applied")?.at.0);
                let bytes = snapshot_bytes(to_at, gf.config(), gf.id_block(), &F::fold_bytes(&gf.fold));
                let digest = Digest(sha2::Sha256::digest(&bytes).into());
                (LogArchived::Snapshot { chain, to, to_at, digest }, bytes)
            };
            put::<F>(h, &record, &key(&a).to_string(), &bytes).await?;
            record_one(h, a).await
        }
        Plan::Range { from, to } => {
            let mut piece: Vec<(Index, Timestamp, Vec<u8>)> = Vec::new();
            let mut bytes = 0u64;
            for r in crate::logread::log_after(&sql, "row", from - 1) {
                let r = r.map_err(|e| e.to_string())?;
                let (idx, row) = (int_of(&r, 0), blob(&r[1]).map_err(|e| e.to_string())?.to_vec());
                if idx > to || (!piece.is_empty() && bytes + row.len() as u64 > git::log_archive::ARCHIVE_RANGE_MAX) {
                    break;
                }
                let e: raft::LogEntry<F::Ev> = codec::from_bytes(&row).map_err(|e| format!("log row {idx}: {e}"))?;
                bytes += row.len() as u64;
                piece.push((Index(idx), e.at, row));
            }
            if piece.first().map(|p| p.0.0) != Some(from) {
                return Err(format!("entry {from} is not in the stored log"));
            }
            let (object, a) = git::log_archive::archive_object(chain, &piece)?;
            let a = LogArchived::Range {
                chain,
                from: a.from,
                to: a.to,
                from_at: a.from_at,
                to_at: a.to_at,
                digest: a.digest,
                snapshot: Index(to),
            };
            put::<F>(h, &record, &key(&a).to_string(), &object).await?;
            record_one(h, a).await
        }
    }
}

fn entry_at<F: Family>(h: &Rc<Host<F>>, sql: &SqlStorage, i: Index) -> Option<raft::LogEntry<F::Ev>> {
    let core = h.core.borrow();
    core.as_ref().and_then(|c| c.m.entry_at(i).cloned()).or_else(|| crate::host::stored_entry::<F>(sql, i))
}

/// Puts `bytes` create-only in the first two content buckets of `record`, and fails unless as many as the record's
/// copies hold these bytes.
async fn put<F: Family>(
    h: &Rc<Host<F>>,
    record: &graftyard_types::PlacementRecord,
    key: &str,
    bytes: &[u8],
) -> std::result::Result<(), String> {
    let digest = Digest(sha2::Sha256::digest(bytes).into());
    let mut held = 0;
    for s in record.content_sites().iter().take(2) {
        let b = git::host::R2(h.env.bucket(&format!("BUCKET_{}", s.0)).map_err(|e| e.to_string())?);
        match b.put_new(key, bytes, digest, &[]).await.map_err(|e| e.0)? {
            PutNew::Created => held += 1,
            PutNew::Exists(Some(d)) if d == digest => held += 1,
            PutNew::Exists(_) => {}
        }
    }
    let need = git::Copies::of(record).count();
    if held < need { Err(format!("{key} is in {held} of {need} buckets")) } else { Ok(()) }
}

/// Records `a` under a request id of its object, so a step sent again records it once.
async fn record_one<F: Kept>(h: &Rc<Host<F>>, a: LogArchived) -> std::result::Result<bool, String> {
    let request = crate::activity::rid(&format!("logkeep/{}", key(&a)));
    let rx = h.wait_recorded(request);
    let r = h.input(|m, t| m.record(t, request, F::FORMAT, vec![F::wrap(a)])).map_err(|e| e.to_string())?;
    r.map_err(|e| crate::host::call_error_json(&e).to_string())?;
    h.served();
    match crate::host::within(std::time::Duration::from_secs(10), rx).await {
        Some(Ok(Ok(_))) => Ok(true),
        Some(Ok(Err(e))) => Err(format!("not recorded: {}", crate::host::record_error_json(&e))),
        Some(Err(_)) => Err("member reset".into()),
        None => Err("the record did not commit in 10 s".into()),
    }
}

async fn get(env: &Env, key: &str) -> std::result::Result<Vec<u8>, String> {
    let (site, _) = crate::load::find(env, key).await.map_err(|e| e.to_string())?;
    let b = env.bucket(&format!("BUCKET_{site}")).map_err(|e| e.to_string())?;
    let o = b.get(key).execute().await.map_err(|e| e.to_string())?.ok_or_else(|| format!("{key} is gone"))?;
    o.body().ok_or("no body")?.bytes().await.map_err(|e| e.to_string())
}

fn snapshot_digest(key: &str) -> std::result::Result<Digest, String> {
    match key.parse::<git::R2Key>() {
        Ok(git::R2Key::Snapshot { digest, .. }) => Ok(digest),
        _ => Err(format!("{key} is not a snapshot key")),
    }
}

/// After the stored log was truncated below `to`: the snapshot at `to` is the source a leader sends a member whose
/// next entry is at or below it. Kept in `install_source`, since it names the config as of `to`.
pub async fn set_source<F: Family>(h: &Rc<Host<F>>, to: Index) {
    match source(h, to).await {
        Ok(src) => store_source(h, src),
        Err(e) => note(h, format!("logkeep: no install source at {to:?}: {e}")),
    }
}

async fn source<F: Family>(h: &Rc<Host<F>>, to: Index) -> std::result::Result<InstallSource, String> {
    let sql = h.state.storage().sql();
    let r = rows(&sql, "SELECT key FROM log_snapshots WHERE to_idx = ?", vec![crate::host::i(to.0)])
        .map_err(|e| e.to_string())?;
    let key =
        text(&r.first().ok_or("no committed snapshot at the truncation")?[0]).map_err(|e| e.to_string())?.to_owned();
    let e = crate::host::stored_entry::<F>(&sql, to).ok_or("no stored entry at the truncation")?;
    let (_, config, id_block, _) = read_snapshot(&get(&h.env, &key).await?, snapshot_digest(&key)?)?;
    Ok(InstallSource {
        core: key.into(),
        metadata: None,
        archives: Default::default(),
        through: to,
        through_term: e.term,
        through_digest: raft::digest(&e),
        config: config.ok_or("the snapshot holds no config")?,
        id_block,
    })
}

fn store_source<F: Family>(h: &Rc<Host<F>>, src: InstallSource) {
    let _ = h
        .state
        .storage()
        .sql()
        .exec("INSERT OR REPLACE INTO install_source (id, row) VALUES (1, ?)", vec![codec::to_bytes(&src).into()]);
    if let Some(c) = h.core.borrow_mut().as_mut() {
        c.m.set_install(Some(src));
    }
}

/// After restore: the stored install source goes back to the member.
pub fn restored<F: Family>(h: &Rc<Host<F>>) {
    let sql = h.state.storage().sql();
    if let Ok(r) = rows(&sql, "SELECT row FROM install_source WHERE id = 1", vec![])
        && let Some(r) = r.first()
        && let Ok(b) = blob(&r[0])
        && let Ok(src) = codec::from_bytes::<InstallSource>(b)
        && let Some(c) = h.core.borrow_mut().as_mut()
    {
        c.m.set_install(Some(src));
    }
}

/// `Write::Install`'s statements: the installed fold is the member's, and the old request rows go.
pub fn install_stmts<F: Kept>(fold: &F::Fold, stmts: &mut Vec<Stmt>) {
    store_blob(fold, stmts);
    stmts.push(("DELETE FROM request", vec![]));
}

/// The member must install the leader's snapshot (`Out::install`): read it and install it, one at a time. A failure
/// is noted; the leader sends the install again every `CALL_DEADLINE`.
pub fn install<F: Kept>(h: &Rc<Host<F>>, w: InstallWanted) {
    let Some(name) = h.core.borrow().as_ref().map(|c| c.join.me.do_name.to_string()) else { return };
    if !INSTALLING.with(|s| s.borrow_mut().insert(name.clone())) {
        return;
    }
    let weak = Rc::downgrade(h);
    spawn_local(async move {
        if let Some(h) = weak.upgrade()
            && let Err(e) = install_one(&h, w).await
        {
            note(&h, format!("logkeep: install: {e}"));
        }
        INSTALLING.with(|s| s.borrow_mut().remove(&name));
    });
}

async fn install_one<F: Kept>(h: &Rc<Host<F>>, w: InstallWanted) -> std::result::Result<(), String> {
    let src = w.install.source.clone();
    let key = src.core.to_string();
    let (to_at, config, id_block, fold) = read_snapshot(&get(&h.env, &key).await?, snapshot_digest(&key)?)?;
    let fold: F::Fold = codec::from_bytes(&fold).map_err(|e| format!("snapshot fold: {e}"))?;
    h.settled().await;
    let reqs = h.request_store().ok_or("no request table")?;
    let mut gf = raft::GroupFold::from_parts(fold, src.through, config, id_block, Box::new(reqs));
    gf.set_retention(crate::host::request_retention(&h.env, false));
    let (r, mut out) = h.step(|m, t| m.install(t, w, gf)).map_err(|e| e.to_string())?;
    out.messages.retain(|e| e.to != raft::import::IMPORTER);
    out.early.retain(|e| e.to != raft::import::IMPORTER);
    let _ = h.dispatch(out, None);
    match r {
        Ok(()) => {
            let _ = h.state.storage().sql().exec(
                "INSERT OR REPLACE INTO log_snapshots (to_idx, to_at, key) VALUES (?, ?, ?)",
                vec![crate::host::i(src.through.0), crate::host::i(to_at.0), key.into()],
            );
            store_source(h, src);
            Ok(())
        }
        Err(raft::InstallError::NotNeeded) => Ok(()),
        Err(raft::InstallError::Mismatch { what }) => Err(format!("install refused: {what}")),
    }
}

/// The `Family` methods a kept family shares, inside its `impl Family`.
macro_rules! kept_family {
    () => {
        fn schema() -> &'static [&'static str] {
            crate::logkeep::SCHEMA
        }
        fn archived(e: &graftyard_raft::LogEntry<Self::Ev>) -> Vec<crate::family::ArchivedRange> {
            crate::logkeep::archived::<Self>(e)
        }
        async fn truncated(host: &std::rc::Rc<crate::host::Host<Self>>, to: graftyard_raft::Index) {
            crate::logkeep::set_source(host, to).await;
        }
        fn install_wanted(
            host: &std::rc::Rc<crate::host::Host<Self>>,
            w: graftyard_raft::InstallWanted,
            _at: Option<u64>,
        ) {
            crate::logkeep::install(host, w);
        }
        fn restored(host: &std::rc::Rc<crate::host::Host<Self>>) {
            crate::logkeep::restored(host);
        }
        fn install_stmts(fold: &Self::Fold, stmts: &mut Vec<crate::family::Stmt>) {
            crate::logkeep::install_stmts::<Self>(fold, stmts);
        }
    };
}
pub(crate) use kept_family;

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = 86_400_000;
    const KEEP: u64 = 30 * DAY;

    /// The leader snapshots first, archives only toward a committed snapshot that is `LOG_KEEP` old and at or below
    /// the consumer's cursor, and takes the newest such, so one truncation covers it.
    #[test]
    fn ranges_wait_for_an_old_snapshot_below_the_consumer() {
        // No snapshot yet: take one; nothing applied past the base: idle.
        assert_eq!(plan(0, &[], (5, DAY), None, DAY), Plan::Snapshot);
        assert_eq!(plan(40, &[], (40, DAY), None, DAY), Plan::Idle);
        // A snapshot at 100 a day ago: too young for a range, too young for another snapshot.
        let snaps = [(100, 10 * DAY)];
        assert_eq!(plan(0, &snaps, (150, 11 * DAY), None, 11 * DAY), Plan::Idle);
        // Seven days of entries on: a second snapshot.
        assert_eq!(plan(0, &snaps, (300, 17 * DAY), None, 17 * DAY), Plan::Snapshot);
        // LOG_KEEP on: the range toward it, from the last archive.
        assert_eq!(plan(0, &snaps, (300, 17 * DAY), None, 10 * DAY + KEEP), Plan::Range { from: 1, to: 100 });
        // One millisecond short: not yet.
        assert_eq!(plan(0, &snaps, (300, 17 * DAY), None, 10 * DAY + KEEP - 1), Plan::Snapshot);
        // A cursor below the snapshot holds its range, whatever its age; entries a day past it owe no new snapshot.
        assert_eq!(plan(0, &snaps, (300, 11 * DAY), Some(99), 90 * DAY), Plan::Idle);
        assert_eq!(plan(0, &snaps, (300, 11 * DAY), Some(100), 90 * DAY), Plan::Range { from: 1, to: 100 });
        // Two old snapshots: the newest at or below the cursor; one at or below the last archive is done.
        let two = [(100, 10 * DAY), (200, 17 * DAY), (300, 24 * DAY)];
        assert_eq!(plan(0, &two, (400, 30 * DAY), Some(250), 60 * DAY), Plan::Range { from: 1, to: 200 });
        assert_eq!(plan(200, &two, (400, 30 * DAY), Some(250), 60 * DAY), Plan::Idle);
        assert_eq!(plan(200, &two, (400, 31 * DAY), Some(250), 60 * DAY), Plan::Snapshot);
        assert_eq!(plan(100, &two, (400, 31 * DAY), None, 60 * DAY), Plan::Range { from: 101, to: 300 });
    }

    /// A snapshot object reads back only with its own digest.
    #[test]
    fn a_snapshot_reads_back_only_under_its_digest() {
        let bytes = snapshot_bytes(Timestamp(7), None, None, b"fold");
        let d = Digest(sha2::Sha256::digest(&bytes).into());
        let (at, config, block, fold) = read_snapshot(&bytes, d).unwrap();
        assert_eq!((at, config, block, fold), (Timestamp(7), None, None, b"fold".to_vec()));
        let mut other = bytes.clone();
        *other.last_mut().unwrap() ^= 1;
        assert!(read_snapshot(&other, d).is_err());
    }
}
