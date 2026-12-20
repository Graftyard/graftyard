//! F406: the vault erases a purged account's chains, and compacts the feed so a chain's rows can be erased at all
//! (`decisions/DECISIONS.md`, "`vault-purge`" and "`vault-compact`").
//!
//! - **The marker.** An account purge ends its `Identity` and `Authz` chains with `IdentityEvent::Purged` and
//!   `AuthzEvent::Purged` naming the chain's own account. The feed carries no signature, so the vault trusts a marker
//!   only as it trusts a pack's deletion: by its own copy and the install's answers. It decodes every row of those two
//!   families as it absorbs them and keeps each chain's tail (`Tail`: the last index and its digest). A row follows
//!   only at the tail's next index with `prev` the tail's digest; the first row the vault takes of a chain starts it.
//!   A row that does not decode or does not follow breaks the tail for good, and a marker on a broken tail, or one
//!   naming another account, is never a purge (`VaultState::purge_unverified` counts those, alarmed).
//! - **The clock.** A trusted marker opens a `Purge`, probed as a pack is (`gc_step`): from its arrival, at most daily,
//!   `chains/{chain}/entries?from=1&limit=1`, which answers 404 once the purge retired the chain's members
//!   (`decisions/DECISIONS.md`, "`export-retired`"). The chain is erased once the install has answered 404 for
//!   `RESTORE_WINDOW` and a probe then still answers 404: so the marker and the 404 have both held 35 days. A chain
//!   served again restarts the clock; one still served `PURGE_SETTLE_MS` after its marker is no longer pending, so
//!   compaction takes it again, and a later 404 makes it pending once more.
//! - **The brake.** More purges arriving in `BRAKE_WINDOW_MS` than `brake_limit` (20 chains, or 5% of the chains the
//!   vault holds) pause every erasure and page "vault purge brake". Only the customer releases it, by writing
//!   `BRAKE_RELEASE_KEY` with the vault account's token (`graftyard vault purge --release-brake`), which no install token
//!   reaches; each paused purge then needs its own `RESTORE_WINDOW` of 404 from the release.
//! - **Erasure.** The chain's `entries/`, `snapshot/` and `stripped/entries/` objects are deleted, and its state rows
//!   dropped; compaction then leaves its rows out of the `feed/` objects that still hold them. A delete a lock or the
//!   token refuses is retried daily and counted stuck after a day (alarmed: the vault keeps the bytes past 35 days).
//! - **Compaction.** Daily, and on every pass while a backlog lasts, a batch of `feed/` and `stripped/feed/` objects
//!   past their lock (`COMPACT_AFTER_MS`, at most `COMPACT_OBJECTS` and `COMPACT_BYTES`) is rewritten as one `entries/`
//!   object per chain per contiguous run, then deleted. An object holding a chain whose purge is pending stays
//!   (`Report::held`), so that chain's rows never reach an object compaction writes after its marker; a restore reads
//!   them where they are. The batch is recorded in the state before any write and its deletes after every write, so a
//!   pass cut anywhere resumes the same batch: every write is create-only and the same bytes, so nothing is written
//!   twice and nothing is lost. An object F230's strip is under way on waits for it; inline rows that named an object
//!   follow its rows to their new key.

use std::collections::{BTreeMap, BTreeSet};

use graftyard_git::export::{self, ExportObject, FeedPosition};
use graftyard_identity::{AuthzEvent, IdentityEvent};
use graftyard_raft::{EntryBody, LogEntry, PREV_ZERO, Record, codec, digest};
use graftyard_types::{AccountId, ChainId, Digest, Index, Timestamp};
use serde::{Deserialize, Serialize};

use crate::{
    Gc, GcStep, Host, LOCK_DAYS, PROBE_EVERY_MS, Report, STRIPPED, VaultState, entries_key, gc_step, put_once, refused,
};

/// A purge whose chain the install still serves this long after its marker is no longer pending [guess: a real
/// purge retires its members minutes after `Purged` commits].
pub const PURGE_SETTLE_MS: u64 = 7 * DAY;
/// The brake counts the purges that arrived in this window [guess].
pub const BRAKE_WINDOW_MS: u64 = 7 * DAY;
/// The brake engages above the larger of these: chains, and a share of the chains the vault holds [guess].
pub const BRAKE_MIN: usize = 20;
pub const BRAKE_PCT: usize = 5;
/// The object the customer writes, with the vault account's token, to release the brake: its body the release time in
/// ms. Under `state/`, which no lock holds, and which no install token reaches.
pub const BRAKE_RELEASE_KEY: &str = "state/brake-release";
/// A `feed/` object is compacted once it was stored this long ago: its 35-day lock. Its feed minute, which is never
/// after its store, rules out younger objects before any read.
pub const COMPACT_AFTER_MS: u64 = LOCK_DAYS * DAY;
/// Bounds on one batch [guess]: its objects, and the bytes it holds, which the batch holds about twice while it writes.
pub const COMPACT_OBJECTS: usize = 500;
pub const COMPACT_BYTES: usize = 32 << 20;
/// Keys a batch's listing reads of each prefix, oldest first: more than a batch takes, so the objects held back for a
/// pending purge do not fill it.
pub const LIST_PAGE: usize = 1_000;
/// How often compaction lists the feed when it found nothing to do.
pub const COMPACT_EVERY_MS: u64 = DAY;
/// Compaction this far behind pages [guess]: an object past `COMPACT_AFTER_MS` by more than this is not compacted.
pub const COMPACT_BEHIND_ALARM_MS: u64 = 2 * DAY;

const DAY: u64 = 86_400_000;

/// A chain's last row the vault took, and its digest. `broken`: a row that did not decode or follow, after which no
/// marker on the chain is trusted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tail {
    pub index: Index,
    pub digest: Digest,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub broken: bool,
}

/// A trusted marker at `index`, which arrived at `arrived`, and its 404 clock. `refused`: when an erasure's delete was
/// first refused.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Purge {
    pub index: Index,
    pub arrived: Timestamp,
    pub gc: Gc,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<Timestamp>,
}

impl Purge {
    /// Pending: the install answers 404 for it, or its marker is too recent to tell a slow retire from a forged one.
    pub fn pending(&self, now: Timestamp) -> bool {
        self.gc.gone.is_some() || now.0 < self.arrived.0.saturating_add(PURGE_SETTLE_MS)
    }
}

/// The brake: when it engaged and how many purges had arrived in the window then.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Brake {
    pub at: Timestamp,
    pub purges: u64,
}

/// A compaction batch, recorded before its first write: its keys, and whether every `entries/` object it owes is
/// written, after which only its deletes are left.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Compaction {
    pub keys: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub written: bool,
}

/// The brake's limit for a vault holding `chains` chains.
pub fn brake_limit(chains: usize) -> usize {
    BRAKE_MIN.max(chains * BRAKE_PCT / 100)
}

/// Folds `chain`'s rows, in index order, into its tail, and opens a purge at a trusted marker. Only `Identity` and
/// `Authz` chains carry one; every other chain is left alone.
pub fn track(st: &mut VaultState, chain: ChainId, rows: &[impl AsRef<[u8]>], now: Timestamp) {
    match chain {
        ChainId::Identity(a) => track_as(
            st,
            chain,
            a,
            rows,
            now,
            |e: &IdentityEvent| match e {
                IdentityEvent::Purged { account } => Some(*account),
                _ => None,
            },
            |e: &IdentityEvent| matches!(e, IdentityEvent::Archived(_)),
        ),
        // A purged `Authz` chain still takes its consumers' cursors (`AuthzOp::Purge`'s rule).
        ChainId::Authz(a) => track_as(
            st,
            chain,
            a,
            rows,
            now,
            |e: &AuthzEvent| match e {
                AuthzEvent::Purged { account } => Some(*account),
                _ => None,
            },
            |e: &AuthzEvent| {
                matches!(e, AuthzEvent::AuditCursor { .. } | AuthzEvent::MembersCursor { .. } | AuthzEvent::Archived(_))
            },
        ),
        _ => {}
    }
}

fn track_as<E: Record + serde::de::DeserializeOwned>(
    st: &mut VaultState,
    chain: ChainId,
    own: AccountId,
    rows: &[impl AsRef<[u8]>],
    now: Timestamp,
    marker: impl Fn(&E) -> Option<AccountId>,
    after_ok: impl Fn(&E) -> bool,
) {
    for row in rows {
        let tail = st.tails.get(&chain).cloned();
        let e = codec::from_bytes::<LogEntry<E>>(row.as_ref()).ok();
        let named: Vec<AccountId> = match e.as_ref().map(|e| &e.body) {
            Some(EntryBody::Events(evs)) => evs.iter().filter_map(&marker).collect(),
            _ => Vec::new(),
        };
        let follows = match (&e, &tail) {
            (None, _) => false,
            (Some(_), Some(t)) if t.broken => false,
            // Held already: a backfill below the feed's first carry, or a repeat.
            (Some(e), Some(t)) if e.index <= t.index => continue,
            (Some(e), Some(t)) => e.index.0 == t.index.0 + 1 && e.prev == t.digest,
            // The first row the vault takes: entry 1 must start the chain.
            (Some(e), None) => e.index != Index(1) || e.prev == PREV_ZERO,
        };
        // A marker naming any account but the chain's own says the row is not the chain's.
        let trusted = follows && named.iter().all(|a| *a == own);
        match &e {
            Some(e) if trusted => {
                st.tails.insert(chain, Tail { index: e.index, digest: digest(e), broken: false });
            }
            _ => {
                let t = tail.unwrap_or(Tail { index: Index(0), digest: PREV_ZERO, broken: true });
                st.tails.insert(chain, Tail { broken: true, ..t });
            }
        }
        // A row past the marker that a purged chain's `decide` would refuse: the marker was not the chain's last word.
        if let (Some(e), Some(p)) = (&e, st.purges.get(&chain))
            && e.index > p.index
            && named.is_empty()
            && matches!(&e.body, EntryBody::Events(evs) if !evs.iter().all(&after_ok))
        {
            st.purges.remove(&chain);
            st.purge_unverified += 1;
        }
        if named.is_empty() {
            continue;
        }
        if !trusted {
            st.purge_unverified += 1;
        } else if let Some(e) = &e
            && !st.purges.contains_key(&chain)
        {
            let gc = Gc { after: now, probed: None, gone: None, window: None };
            st.purges.insert(chain, Purge { index: e.index, arrived: now, gc, refused: None });
        }
    }
}

/// The brake, the purges' probes, and their erasures, for one pass. Returns whether it moved the state.
pub(crate) async fn step<H: Host>(h: &H, st: &mut VaultState, r: &mut Report, now: Timestamp) -> Result<bool, String> {
    let mut moved = false;
    // The customer's release: every paused purge's clock starts again from it.
    if let Some(b) = st.brake {
        let release = h.read(BRAKE_RELEASE_KEY).await?;
        let at = release.and_then(|b| std::str::from_utf8(&b).ok()?.trim().parse::<u64>().ok());
        if at.is_some_and(|t| t >= b.at.0) {
            st.brake = None;
            st.brake_released = Some(now);
            for p in st.purges.values_mut() {
                p.gc = Gc { after: now, probed: None, gone: None, window: None };
            }
            moved = true;
        }
    }
    let since = now.0.saturating_sub(BRAKE_WINDOW_MS);
    let recent =
        st.purges.values().filter(|p| p.arrived.0 >= since && st.brake_released.is_none_or(|t| p.arrived > t)).count();
    if st.brake.is_none() && recent > h.brake_limit().unwrap_or_else(|| brake_limit(st.feed.cursors.0.len())) {
        st.brake = Some(Brake { at: now, purges: recent as u64 });
        moved = true;
    }
    let chains: Vec<ChainId> = st.purges.keys().copied().collect();
    for chain in chains {
        let p = st.purges[&chain].clone();
        // A test-faults vault's shorter window (`Host::purge_window`); `gc_step` never takes one past `RESTORE_WINDOW`.
        let step = gc_step(&Gc { window: h.purge_window(), ..p.gc.clone() }, now);
        if step == GcStep::Wait || p.refused.is_some_and(|t| now.0.saturating_sub(t.0) < PROBE_EVERY_MS) {
            continue;
        }
        if r.probes == crate::PROBES_PER_PASS {
            r.more = true;
            break;
        }
        r.probes += 1;
        moved = true;
        let (status, _) = h.inline_status(chain, Index(1)).await?;
        let mut p = p;
        match status {
            401 => return Err(refused(&format!("{chain} entry 1"), 401)),
            404 if step == GcStep::Delete && st.brake.is_none() => {
                if erase(h, st, chain).await? {
                    r.erased += 1;
                    continue;
                }
                p.refused.get_or_insert(now);
            }
            404 => p.gc = Gc { probed: Some(now), gone: p.gc.gone.or(Some(now)), ..p.gc },
            // Served again, or another miss: the clock starts over at the next 404.
            _ => p.gc = Gc { probed: Some(now), gone: None, ..p.gc },
        }
        st.purges.insert(chain, p);
    }
    r.purges = st.purges.values().filter(|p| p.pending(now)).count();
    r.stuck = st.purges.values().filter(|p| p.refused.is_some_and(|t| now.0.saturating_sub(t.0) >= DAY)).count();
    Ok(moved)
}

/// Deletes every object holding only `chain`'s rows and drops the chain from the state; compaction leaves its rows out
/// of the `feed/` objects that still hold them (`VaultState::erased`). False when a delete was refused: tried again
/// at the next probe.
async fn erase<H: Host>(h: &H, st: &mut VaultState, chain: ChainId) -> Result<bool, String> {
    let mut all = true;
    for prefix in [format!("entries/{chain}/"), format!("snapshot/{chain}/"), format!("{STRIPPED}entries/{chain}/")] {
        for key in h.list(&prefix).await? {
            all &= h.delete(&key).await?;
        }
    }
    if !all {
        return Ok(false);
    }
    st.purges.remove(&chain);
    st.tails.remove(&chain);
    st.feed.cursors.0.remove(&chain);
    st.backfill.remove(&chain);
    st.listed.remove(&chain);
    st.deferred.remove(&chain);
    st.copies.retain(|c| !matches!(c, crate::Copy::Snapshot { chain: c, .. } if *c == chain));
    st.strip.retain(|k, _| !k.starts_with(&format!("entries/{chain}/")));
    st.erased.insert(chain, st.feed.last.unwrap_or_default());
    Ok(true)
}

/// A `feed/` or `stripped/feed/` key's feed position.
fn position(key: &str) -> Option<FeedPosition> {
    let (m, s) = key.strip_prefix(STRIPPED).unwrap_or(key).strip_prefix("feed/")?.split_once('/')?;
    Some(FeedPosition { minute: m.parse().ok()?, seq: s.parse().ok()? })
}

/// One compaction step for a pass that still has budget: resume the recorded batch, or, when due, plan the next and
/// write and delete it. Writes the state after recording a batch and after its writes, so a pass cut at any point
/// resumes the same batch. Returns whether it moved the state.
///
/// A batch is the oldest due objects after `held`, the objects a pending purge holds back, which are not read again
/// until that purge ends (`VaultState::held_keys`). Due means past `COMPACT_AFTER_MS` by the object's feed minute.
pub(crate) async fn compact<H: Host>(
    h: &H,
    st: &mut VaultState,
    etag: &mut Option<String>,
    r: &mut Report,
    now: Timestamp,
) -> Result<bool, String> {
    // A held object goes back to the batch once no pending purge holds it.
    let held_before = st.held_keys.len();
    st.held_keys.retain(|_, chains| chains.iter().any(|c| st.purges.get(c).is_some_and(|p| p.pending(now))));
    let released = st.held_keys.len() != held_before;
    if released {
        st.compact_next = None;
    }
    if st.compaction.is_none() && st.compact_next.is_some_and(|t| now < t) {
        st.purge_held = st.held_keys.len() as u64;
        return Ok(released);
    }
    let mut objects: Vec<(String, ExportObject)> = Vec::new();
    if st.compaction.is_none() {
        // The oldest keys first, a page of each prefix: a key sorts by its feed position. Objects other state still
        // names stay where they are: rows a backfill deferred, and one F230's strip is under way on, which is
        // written again under `stripped/` once its clocks end and is taken then.
        let deferred: BTreeSet<&String> = st.deferred.values().flatten().collect();
        let mut keys: Vec<String> = h.list_first("feed/", LIST_PAGE + st.held_keys.len()).await?;
        keys.extend(h.list_first(&format!("{STRIPPED}feed/"), LIST_PAGE + st.held_keys.len()).await?);
        keys.sort_by_key(|k| position(k));
        let due = |k: &String| {
            position(k).is_some_and(|p| p.minute.saturating_mul(60_000).saturating_add(COMPACT_AFTER_MS) <= now.0)
        };
        let (mut bytes, mut oldest_left) = (0usize, None);
        for key in keys.into_iter().filter(due) {
            if st.held_keys.contains_key(&key)
                || st.strip.contains_key(&key)
                || deferred.contains(&key)
                || st.rewritten.contains(key.strip_prefix(STRIPPED).unwrap_or(&key))
            {
                continue;
            }
            if objects.len() == COMPACT_OBJECTS || bytes >= COMPACT_BYTES {
                oldest_left = oldest_left.or(position(&key));
                break;
            }
            let Some((body, stored)) = h.read_dated(&key).await? else { continue };
            // Stored after its minute (a vault catching up): still locked, so taken on a later day.
            if stored.0.saturating_add(COMPACT_AFTER_MS) > now.0 {
                continue;
            }
            let o = export::decode_object(&body).map_err(|e| format!("{key}: {e}"))?;
            let pending: Vec<ChainId> = o
                .entries
                .iter()
                .map(|(c, ..)| *c)
                .filter(|c| st.purges.get(c).is_some_and(|p| p.pending(now)))
                .collect();
            if !pending.is_empty() {
                st.held_keys.insert(key, pending);
                continue;
            }
            bytes += body.len();
            objects.push((key, o));
        }
        st.purge_held = st.held_keys.len() as u64;
        r.purge_held = st.held_keys.len();
        st.compact_behind_ms = oldest_left.map(|p| now.0.saturating_sub(p.minute * 60_000 + COMPACT_AFTER_MS));
        // Nothing more due: the next listing in a day. More left: the next pass.
        st.compact_next = oldest_left.is_none().then_some(Timestamp(now.0 + COMPACT_EVERY_MS));
        if objects.is_empty() {
            return Ok(true);
        }
        st.compaction = Some(Compaction { keys: objects.iter().map(|(k, _)| k.clone()).collect(), written: false });
        save(h, st, etag).await?;
    }
    let mut c = st.compaction.clone().expect("a batch");
    if !c.written {
        if objects.is_empty() {
            for key in &c.keys {
                let body = h.read(key).await?.ok_or_else(|| format!("{key}, in the compaction batch, is gone"))?;
                objects.push((key.clone(), export::decode_object(&body).map_err(|e| format!("{key}: {e}"))?));
            }
        }
        write_runs(h, st, objects).await?;
        c.written = true;
        st.compaction = Some(c.clone());
        save(h, st, etag).await?;
    }
    // Deletes: one a lock still refuses stays in the batch, tried again the next day.
    let mut left = Vec::new();
    for key in c.keys {
        if h.delete(&key).await? {
            r.compacted += 1;
        } else {
            left.push(key);
        }
    }
    if !left.is_empty() {
        st.compact_next = Some(Timestamp(now.0 + COMPACT_EVERY_MS));
    }
    st.compaction = (!left.is_empty()).then_some(Compaction { keys: left, written: true });
    if st.compaction.is_none() && !st.erased.is_empty() {
        // An erased chain leaves the state once no feed object at or before its last feed position remains.
        let oldest = h.list_first("feed/", 1).await?.first().and_then(|k| position(k));
        let oldest_stripped = h.list_first(&format!("{STRIPPED}feed/"), 1).await?.first().and_then(|k| position(k));
        let oldest = [oldest, oldest_stripped].into_iter().flatten().min();
        st.erased.retain(|_, at| oldest.is_some_and(|o| o <= *at));
    }
    r.more |= st.compact_next.is_none();
    Ok(true)
}

/// Writes the batch's rows as `entries/` objects, one per chain per contiguous run, leaving erased chains out, and
/// moves F230's inline rows that named a batch object to the object that now holds the row.
async fn write_runs<H: Host>(h: &H, st: &mut VaultState, objects: Vec<(String, ExportObject)>) -> Result<(), String> {
    let batch: BTreeSet<String> = objects.iter().map(|(k, _)| k.clone()).collect();
    let mut runs: Runs = BTreeMap::new();
    for (key, o) in objects {
        let at = position(&key);
        for (chain, first, rows) in o.entries {
            // An erased chain's rows go; a later carry of the chain, after its erasure, stays.
            if st.erased.get(&chain).is_some_and(|e| at.is_some_and(|p| p <= *e)) {
                continue;
            }
            let v = runs.entry(chain).or_default();
            match v.last_mut() {
                Some((f, rs)) if f.0 + rs.len() as u64 == first.0 => rs.extend(rows),
                _ => v.push((first, rows)),
            }
        }
    }
    let key_of = |runs: &Runs, chain: ChainId, i: Index| {
        runs.get(&chain)?
            .iter()
            .find(|(f, rs)| f.0 <= i.0 && i.0 < f.0 + rs.len() as u64)
            .map(|(f, rs)| entries_key(chain, *f, Index(f.0 + rs.len() as u64 - 1)))
    };
    // The inline rows first, from the runs as planned.
    for (chain, rows) in st.inlined.iter_mut() {
        for (i, key) in rows.iter_mut() {
            if batch.contains(key) {
                *key = key_of(&runs, *chain, *i).ok_or_else(|| format!("{chain} entry {}: in no run", i.0))?;
            }
        }
    }
    for (chain, v) in runs {
        for (first, rows) in v {
            let mut body = Vec::new();
            for row in &rows {
                export::frame(&mut body, row);
            }
            put_once(h, &entries_key(chain, first, Index(first.0 + rows.len() as u64 - 1)), &body).await?;
        }
    }
    Ok(())
}

/// Each chain's contiguous runs of rows: the first index, then the rows.
type Runs = BTreeMap<ChainId, Vec<(Index, Vec<Vec<u8>>)>>;

async fn save<H: Host>(h: &H, st: &VaultState, etag: &mut Option<String>) -> Result<(), String> {
    match h.put_state(crate::STATE_KEY, &st.encode(), etag.as_deref()).await? {
        Some(e) => {
            *etag = Some(e);
            Ok(())
        }
        None => Err("another pass moved state/vault during compaction".into()),
    }
}
