//! Repository repair from the chain, its first half: `RestoredTo` (`design/SHARED.md`, "Repository repair,
//! tombstones, and retention"; `decisions/DECISIONS.md`, "`restored-to`"; `build/BUILD-PLAN.md`, M7-WP17).
//!
//! - **Who asks.** The customer signs a `RepoRestore { repos, refs, at, reason }` into the `Release` group, whose fold
//!   keeps it by its signed-entry number (`graftyard_release::ReleaseFold::restores`). `graft-ops` asks each named
//!   repository's leader to restore it, and the leader reads what `decide` cannot: `to`, the last index whose `at` is at
//!   or before `at`, each ref's target there (`targets_at`), and the targets' closure on its network's shard, with the
//!   shard's cursor. It commits `RestoreCmd` under `RestoreCmd::request`, so a retry joins the first.
//! - **`decide`** is pure: it reads the `Release` row through its dep, the fold's `ref_log`, and GC's guard
//!   (`RestoreCmd::decide` lists the refusals).
//! - **The event** moves only the named refs that differ from their targets, each with its current value as `expect`,
//!   so `verify`, a shard's catch-up and the `Webhooks` consumer read it as they read a push. Its `restored` row keeps
//!   the entry number for good.

use graftyard_fold::{Read, TierStore, content_digest, reset_content};
use graftyard_identity::IdentityDep;
use graftyard_raft::{Format, Record, TierSet};
use graftyard_types::{ChainId, Digest, Index, RequestId, Tier, Timestamp, Ulid};
use serde::{Deserialize, Serialize};
use smallvec::{SmallVec, smallvec};

use crate::refs::{ObjectId, RefName, RefUpdate};
use crate::repo::{RepoEvent, RepoScratch};
use crate::tiers::{get_rec, int};

/// `RestoredTo`'s format: `RepoCmd::Restore` and `RepoEvent::RestoredTo` (tag `RESTORED_TAG`). Main's newest repository
/// format plus one when it merges (`format-order`): 32.65 over BF-63's 32.64. Only a leader of this release commits
/// one, and `graft-ops` asks only once `FormatsEnable` enabled it.
pub const REPO_FORMAT_RESTORE: Format = Format { family: 0x20, version: 65 };

/// `RepoEvent::RestoredTo`'s wire tag.
pub const RESTORED_TAG: u8 = 61;

/// What a committed restore did: the `Release` entry it carries out, the index it restored the refs to, and each named
/// ref that moved, from its value at the restore to its value at `to`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoredTo {
    pub entry: u64,
    pub to: Index,
    pub updates: Vec<RefUpdate>,
    pub reason: Box<str>,
}

/// The leader's command for one `RepoRestore` on this repository, `{"restore": ..}`: what it read before `commit`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoreCmd {
    /// The `Release` group's signed-entry number of the `RepoRestore`.
    pub entry: u64,
    /// The last index whose `at` is at or before the entry's time.
    pub to: Index,
    /// Each named ref's value at `to`, as `targets_at` read it, sorted by name.
    pub targets: Vec<(RefName, Option<ObjectId>)>,
    /// The shard's cursor on the network's root chain when its walk ran (`Push::walked`'s meaning).
    pub walked: Index,
    /// The objects the walk found missing: targets the disk lacks, and objects their closure reaches that it lacks.
    pub missing: Vec<ObjectId>,
}

/// Why a restore was refused. Wire tags: JSON by name. Add a variant only at the end.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RestoreErr {
    /// The `Release` group was not read: fail closed, and `graft-ops` asks again.
    NotRead,
    /// The `Release` fold holds no restore by this number (never committed, or past `REPAIR_KEEP`).
    NoEntry(u64),
    /// The entry does not name this repository.
    NotNamed,
    /// The command's refs are not the entry's.
    Refs,
    /// This entry's restore already committed here.
    Done(Index),
    /// The entry's time is outside the chain's `ref_log` window, or after the restore.
    Window,
    /// GC did not log ref moves at `to`: it started after it, or not at all.
    NoLog,
    /// `ref_log` pruned a move of this ref after `to`.
    Pruned(RefName),
    /// The targets are not what the fold's `ref_log` gives at `to`.
    Targets,
    /// The walk found objects missing.
    Missing(usize),
    /// The walk ran on a disk behind GC's newest expiring `Collect`: walk again once the shard caught up.
    GcBehind { walked: Index, expired: Index },
    /// `to` is not an index this chain has applied.
    Index,
    /// M7-WP17's reset: the reset numbered here is prepared and has not lapsed; it is driven first.
    Pending(u64),
}

impl Record for RestoreCmd {
    fn encode(&self, out: &mut Vec<u8>) {
        graftyard_fold::canon::write(out, self);
    }
}

impl RestoreCmd {
    /// The request id of entry `entry`'s restore on any repository: its time is the entry's, so the `request` row
    /// expires as any other, and a retry within `REQUEST_RETENTION` joins the first.
    pub fn request(entry: u64, committed: Timestamp) -> RequestId {
        let mut rand = [0u8; 10];
        rand[2..].copy_from_slice(&entry.to_be_bytes());
        RequestId(Ulid::new(committed, rand))
    }

    pub fn tiers(&self) -> TierSet {
        TierSet::CORE
    }

    /// The `Release` group, and on a fork with GC on its root, for GC's guard (`crate::gc::fork_guard`).
    pub fn deps(&self, fold: &crate::repo::RepoFold) -> SmallVec<[ChainId; 3]> {
        let mut d: SmallVec<[ChainId; 3]> = smallvec![ChainId::Release];
        if let Some(root) = crate::repo::gc_root(&*fold.core) {
            d.push(ChainId::Repo(root));
        }
        d
    }

    /// Refuses, in order: no `Release` read or no row by this number; a row that does not name this repository or
    /// these refs; a restore of this entry already committed; an entry time after the restore or outside the
    /// `ref_log` window; a `to` this chain has not applied or below GC's `Start`; a ref whose `ref_log` pruned a move after
    /// `to`; targets other than the fold's; anything missing; a walk behind GC's newest expiring `Collect`.
    pub fn decide(
        &self,
        s: &RepoScratch<'_>,
        deps: &[(ChainId, IdentityDep)],
    ) -> Result<SmallVec<[RepoEvent; 4]>, RestoreErr> {
        let rows = deps
            .iter()
            .find_map(|(c, d)| match d {
                IdentityDep::Release(r) if *c == ChainId::Release => Some(r),
                _ => None,
            })
            .ok_or(RestoreErr::NotRead)?;
        let row = rows.restores.get(&self.entry).ok_or(RestoreErr::NoEntry(self.entry))?;
        if s.fold().repo.is_none_or(|r| !row.repos.contains(&r)) {
            return Err(RestoreErr::NotNamed);
        }
        let names = names(&row.refs).ok_or(RestoreErr::Refs)?;
        if names.len() != self.targets.len() || names.iter().zip(&self.targets).any(|(n, (t, _))| n != t) {
            return Err(RestoreErr::Refs);
        }
        let core = s.core();
        if let Some(i) = restored(core, self.entry) {
            return Err(RestoreErr::Done(i));
        }
        let keep = crate::gc::windows(core).ref_log_keep_ms;
        if row.at > s.at() || s.at().0.saturating_sub(row.at.0) >= keep {
            return Err(RestoreErr::Window);
        }
        if self.to > s.applied() || self.to == Index(0) {
            return Err(RestoreErr::Index);
        }
        if targets_at(core, &names, self.to)? != self.targets {
            return Err(RestoreErr::Targets);
        }
        if !self.missing.is_empty() {
            return Err(RestoreErr::Missing(self.missing.len()));
        }
        if let Some(expired) = crate::repo::gc_bound(core, deps)
            && self.walked < expired
        {
            return Err(RestoreErr::GcBehind { walked: self.walked, expired });
        }
        let updates = self
            .targets
            .iter()
            .filter_map(|(name, target)| {
                let now = s.get(name);
                (now != *target).then(|| RefUpdate { name: name.clone(), expect: now, new: *target })
            })
            .collect();
        let ev = RestoredTo { entry: self.entry, to: self.to, updates, reason: row.reason.clone() };
        Ok(smallvec![RepoEvent::RestoredTo(ev)])
    }

    /// The `RestoredTo` this command committed, if any.
    pub fn replay(&self, events: &[RepoEvent]) -> Option<Index> {
        events.iter().find_map(|e| match e {
            RepoEvent::RestoredTo(r) if r.entry == self.entry => Some(r.to),
            _ => None,
        })
    }
}

/// The entry's ref names, parsed, sorted and without repeats; `None` when one is not a ref name.
pub fn names(refs: &[Box<str>]) -> Option<Vec<RefName>> {
    let mut v: Vec<RefName> = refs.iter().map(|r| RefName::parse(r.as_bytes()).ok()).collect::<Option<_>>()?;
    v.sort();
    v.dedup();
    Some(v)
}

/// The index of the entry that committed `entry`'s restore here, if one did.
pub fn restored(core: &(impl Read + ?Sized), entry: u64) -> Option<Index> {
    get_rec(core, "restored", &[int(entry as i64)])
}

/// Each ref's value just after index `to`, from the fold's `ref` and `ref_log` tables: the value the first logged move
/// after `to` replaced, or the ref's value now when nothing moved it since. Refuses when GC's `Start` came after `to`
/// (moves before it were not logged) or `ref_log` pruned a move of the ref after `to`.
pub fn targets_at(
    core: &(impl Read + ?Sized),
    names: &[RefName],
    to: Index,
) -> Result<Vec<(RefName, Option<ObjectId>)>, RestoreErr> {
    match crate::gc::start(core) {
        Some(st) if st.index <= to => {}
        _ => return Err(RestoreErr::NoLog),
    }
    names
        .iter()
        .map(|n| {
            let pruned = crate::gc::ref_log_pruned(core, n);
            // The row a move at index i keeps is the value before i, which `to` needs only when i > to.
            if to < pruned {
                return Err(RestoreErr::Pruned(n.clone()));
            }
            // `ref_log` is newest first; the oldest move after `to` replaced the value at `to`.
            let value = match crate::gc::ref_log(core, n).into_iter().rev().find(|(i, _)| *i > to) {
                Some((_, old)) => old,
                None => get_rec(core, "ref", &[crate::tiers::ref_key(n)]),
            };
            Ok((n.clone(), value))
        })
        .collect()
}

/// `apply`'s core rows: the moves, through the same ref write a push takes, then the entry's `restored` row.
pub(crate) fn write(w: &mut dyn graftyard_fold::Rows, r: &RestoredTo, at: Timestamp, tiers: &crate::tiers::RepoTiers) {
    for u in &r.updates {
        tiers.write_ref(w, at, u);
    }
    crate::tiers::put_rec(w, "restored", vec![int(r.entry as i64)], &r.to);
}

/// `verify`'s rule beyond each update's `expect`: the event needs `REPO_FORMAT_RESTORE`, and an entry restores once.
pub(crate) fn check(core: &(impl Read + ?Sized), r: &RestoredTo, format: Option<Format>) -> Result<(), Box<str>> {
    if format.is_some_and(|f| f < REPO_FORMAT_RESTORE) {
        return Err(format!("a RestoredTo needs {REPO_FORMAT_RESTORE:?}, the entry is {format:?}").into());
    }
    if let Some(i) = restored(core, r.entry) {
        return Err(format!("Release entry {} was restored at {i:?}", r.entry).into());
    }
    Ok(())
}

// ---- M7-WP17's second half: `ResetTo` (`decisions/DECISIONS.md`, "`reset-to`") ----

/// `ResetEvent`'s format: `RepoCmd::Reset` and `RepoEvent::Reset` (tag `RESET_TAG`). Main's newest repository format
/// plus one when it merges (`format-order`): 32.66 over `REPO_FORMAT_RESTORE`. Only a leader of this release commits
/// one, and `graft-ops` asks only once `FormatsEnable` enabled it.
pub const REPO_FORMAT_RESET: Format = Format { family: 0x20, version: 66 };

/// `RepoEvent::Reset`'s wire tag.
pub const RESET_TAG: u8 = 62;

/// How long a prepared reset waits for its `To` [guess]: `graftyard_release::ops::REPAIR_TRY`'s day. Past it the
/// `reset` row lapses, no `To` commits for it, and members drop the tables they prepared.
pub const RESET_TRY: u64 = 24 * 3_600_000;

/// The core tables a reset keeps as they stand (`decisions/DECISIONS.md`, "`reset-keeps-bookkeeping`"): the id and
/// number counters, the archive, snapshot and GC records already carried out in R2, `ref_log` and its indexes, the
/// consumer and hook cursors, the repair rows, and the repository's lifecycle. Every other core table is content.
pub const KEEP_CORE: &[&str] = &[
    "counter",
    "ids",
    "lease_seq",
    "archived",
    "snapshot",
    "promoted",
    "promoted_log",
    "compacted",
    "consumer_cursor",
    "hook_cursor",
    "gc_start",
    "gc_moves",
    "gc_cruft",
    "gc_gone",
    "gc_live",
    "gc_last",
    "gc_expired",
    "gc_index",
    "gc_windows",
    "gc_runs",
    "gc_network",
    "gc_confirmed",
    "gc_root_seen",
    "gc_net_expired",
    "ref_log",
    "ref_log_at",
    "ref_log_pruned",
    "restored",
    "reset",
    "site_admin_log",
    "created",
    "deleted",
    "fork",
    "detached",
    "importing",
];

/// The metadata tables a reset keeps: the tier's id cursor and the milestone and deployment numbers. A metadata split's
/// rows (`split` in both tiers) are content: they describe the rows the tier holds, so a reset below `MetaSplit`
/// leaves the parent unsplit and its next split reseeds the child (`decisions/DECISIONS.md`, "`child-reseed`").
pub const KEEP_META: &[&str] = &["ids", "milestone_last", "deployment_count"];

/// The tables a reset keeps in `tier`.
pub fn keep(tier: Tier) -> &'static [&'static str] {
    match tier {
        Tier::Core => KEEP_CORE,
        Tier::Metadata => KEEP_META,
    }
}

/// Wire tags: postcard stores the variants by position (`crates/git/tests/wire_tags.golden`). Add only at the end.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResetEvent {
    /// A committed `RepoReset` numbered `entry` resets this repository to index `to`: each member prepares the content
    /// at `to` (`decide`d on the `Release` dep).
    Prepare { entry: u64, to: Index, reason: Box<str> },
    /// The swap, which the leader records once a quorum prepared content with `digests` (core, metadata). `updates` is
    /// each ref whose value differs from its value at `to`, with its value now as `expect`, sorted by name.
    To { entry: u64, to: Index, digests: [Digest; 2], updates: Vec<RefUpdate> },
}

/// A reset this repository committed, kept for good under its entry number in the core `reset` table.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResetRow {
    pub to: Index,
    /// The `Prepare` entry's time: the reset lapses `RESET_TRY` after it.
    pub asked: Timestamp,
    /// The `To` entry's index, once it applied.
    pub done: Option<Index>,
}

/// The reset a repository holds by its entry number.
pub fn reset_row(core: &(impl Read + ?Sized), entry: u64) -> Option<ResetRow> {
    get_rec(core, "reset", &[int(entry as i64)])
}

/// The prepared, not done and unlapsed reset at `at`, if any: the one a member prepares and the leader drives.
pub fn reset_pending(core: &(impl Read + ?Sized), at: Timestamp) -> Option<(u64, ResetRow)> {
    core.scan("reset", &[], usize::MAX).into_iter().find_map(|(k, v)| {
        let r: ResetRow = crate::tiers::rec(&v)?;
        let Some(graftyard_fold::Val::Int(e)) = k.first() else { return None };
        (r.done.is_none() && at.0.saturating_sub(r.asked.0) < RESET_TRY).then_some((*e as u64, r))
    })
}

/// One member's content prepared for a reset: both tiers refolded to `to` (each tier's `applied` is `to`), and their
/// content digests and sums (`graftyard_fold::content_digest`).
#[derive(Clone, Debug)]
pub struct Prepared {
    pub entry: u64,
    pub to: Index,
    pub tiers: [Box<dyn TierStore>; 2],
    pub digests: [Digest; 2],
    pub sums: [[u8; 32]; 2],
}

impl Prepared {
    /// Content prepared from two tiers a host refolded to `to`.
    pub fn new(entry: u64, to: Index, core: Box<dyn TierStore>, meta: Box<dyn TierStore>) -> Prepared {
        let (dc, sc) = content_digest(&*core, &crate::tiers::CORE, KEEP_CORE);
        let (dm, sm) = content_digest(&*meta, &crate::tiers::METADATA, KEEP_META);
        Prepared { entry, to, tiers: [core, meta], digests: [dc, dm], sums: [sc, sm] }
    }

    /// Each ref whose value in `live` differs from its prepared value, as the `To` carries them.
    pub fn updates(&self, live: &dyn Read) -> Vec<RefUpdate> {
        let all = |r: &dyn Read| -> std::collections::BTreeMap<Vec<u8>, Option<ObjectId>> {
            Read::prefix(r, "ref", &[])
                .into_iter()
                .filter_map(|(k, v)| match k.first() {
                    Some(graftyard_fold::Val::Blob(n)) => Some((n.to_vec(), crate::tiers::rec(&v))),
                    _ => None,
                })
                .collect()
        };
        let then: &dyn Read = &self.tiers[0];
        let (now, then) = (all(live), all(then));
        let names: std::collections::BTreeSet<&Vec<u8>> = now.keys().chain(then.keys()).collect();
        names
            .into_iter()
            .filter_map(|n| {
                let (a, b) = (now.get(n).copied().flatten(), then.get(n).copied().flatten());
                (a != b).then(|| Some(RefUpdate { name: RefName::parse(n).ok()?, expect: a, new: b })).flatten()
            })
            .collect()
    }
}

/// A member's prepared content (`RepoFold::prepared`). A host fills it through the member's own fold when its prepare
/// finishes, and `apply` of the matching `To` takes it. A clone of the fold copies it: each replica applies on its own.
pub type PreparedSlot = std::cell::RefCell<Option<Prepared>>;

/// The leader's command for one `RepoReset` on this repository, `{"reset": ..}`: every ref's value at `to`, walked on
/// the shard as a restore's named refs are.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResetCmd {
    pub entry: u64,
    pub to: Index,
    /// Every ref's value at `to` (`reset_targets`), sorted by name.
    pub targets: Vec<(RefName, Option<ObjectId>)>,
    pub walked: Index,
    pub missing: Vec<ObjectId>,
}

impl Record for ResetCmd {
    fn encode(&self, out: &mut Vec<u8>) {
        graftyard_fold::canon::write(out, self);
    }
}

/// Every ref's value at `to`: each ref the fold holds now and each ref a move after `to` touched, by `targets_at`.
pub fn reset_targets(core: &(impl Read + ?Sized), to: Index) -> Result<Vec<(RefName, Option<ObjectId>)>, RestoreErr> {
    let mut names: Vec<RefName> = core
        .prefix("ref", &[])
        .into_iter()
        .chain(core.prefix("ref_log", &[]))
        .filter_map(|(k, _)| match k.first() {
            Some(graftyard_fold::Val::Blob(n)) => RefName::parse(n).ok(),
            _ => None,
        })
        .collect();
    names.sort();
    names.dedup();
    targets_at(core, &names, to)
}

impl ResetCmd {
    /// A reset's request id: `RestoreCmd::request`'s, with its first random byte 1, so a reset and a restore of
    /// different entries never share one.
    pub fn request(entry: u64, committed: Timestamp) -> RequestId {
        let mut rand = [0u8; 10];
        rand[0] = 1;
        rand[2..].copy_from_slice(&entry.to_be_bytes());
        RequestId(Ulid::new(committed, rand))
    }

    /// The `Release` group, and GC's root on a fork, as `RestoreCmd::deps`.
    pub fn deps(&self, fold: &crate::repo::RepoFold) -> SmallVec<[ChainId; 3]> {
        let mut d: SmallVec<[ChainId; 3]> = smallvec![ChainId::Release];
        if let Some(root) = crate::repo::gc_root(&*fold.core) {
            d.push(ChainId::Repo(root));
        }
        d
    }

    /// Refuses, in order: no `Release` read or no reset by this number; one that names another repository; this
    /// entry's reset done here; a reset (this one or another) prepared and not lapsed; an entry time after the reset or
    /// outside the `ref_log` window; a `to` this chain has not applied or below GC's `Start`; a pruned `ref_log`;
    /// targets other than the fold's; anything missing; a walk behind GC's newest expiring `Collect`.
    pub fn decide(
        &self,
        s: &RepoScratch<'_>,
        deps: &[(ChainId, IdentityDep)],
    ) -> Result<SmallVec<[RepoEvent; 4]>, RestoreErr> {
        let rows = deps
            .iter()
            .find_map(|(c, d)| match d {
                IdentityDep::Release(r) if *c == ChainId::Release => Some(r),
                _ => None,
            })
            .ok_or(RestoreErr::NotRead)?;
        let row = rows.resets.get(&self.entry).ok_or(RestoreErr::NoEntry(self.entry))?;
        if s.fold().repo != Some(row.repo) {
            return Err(RestoreErr::NotNamed);
        }
        let core = s.core();
        if let Some(i) = reset_row(core, self.entry).and_then(|r| r.done) {
            return Err(RestoreErr::Done(i));
        }
        if let Some((n, _)) = reset_pending(core, s.at()) {
            return Err(RestoreErr::Pending(n));
        }
        let keep = crate::gc::windows(core).ref_log_keep_ms;
        if row.at > s.at() || s.at().0.saturating_sub(row.at.0) >= keep {
            return Err(RestoreErr::Window);
        }
        if self.to > s.applied() || self.to == Index(0) {
            return Err(RestoreErr::Index);
        }
        if reset_targets(core, self.to)? != self.targets {
            return Err(RestoreErr::Targets);
        }
        if !self.missing.is_empty() {
            return Err(RestoreErr::Missing(self.missing.len()));
        }
        if let Some(expired) = crate::repo::gc_bound(core, deps)
            && self.walked < expired
        {
            return Err(RestoreErr::GcBehind { walked: self.walked, expired });
        }
        let ev = ResetEvent::Prepare { entry: self.entry, to: self.to, reason: row.reason.clone() };
        Ok(smallvec![RepoEvent::Reset(ev)])
    }

    /// The `to` this command's `Prepare` committed, if any.
    pub fn replay(&self, events: &[RepoEvent]) -> Option<Index> {
        events.iter().find_map(|e| match e {
            RepoEvent::Reset(ResetEvent::Prepare { entry, to, .. }) if *entry == self.entry => Some(*to),
            _ => None,
        })
    }
}

/// `apply`'s core rows for a `ResetEvent`: a `Prepare`'s `reset` row, or a `To`'s moves, through the push's ref write,
/// and its row marked done. The content swap runs after the entry's writes (`swap_after`).
pub(crate) fn write_reset(
    w: &mut dyn graftyard_fold::Rows,
    r: &ResetEvent,
    at: Timestamp,
    tiers: &crate::tiers::RepoTiers,
) {
    match r {
        ResetEvent::Prepare { entry, to, .. } => {
            crate::tiers::put_rec(w, "reset", vec![int(*entry as i64)], &ResetRow { to: *to, asked: at, done: None });
        }
        ResetEvent::To { entry, updates, .. } => {
            for u in updates {
                tiers.write_ref(w, at, u);
            }
            if let Some(mut row) = reset_row(w, *entry) {
                // The `reset` table is kept by the swap, so this row's `written` is the `To`'s index.
                w.put("reset", vec![int(*entry as i64)], Vec::new());
                row.done = w.written("reset", &[int(*entry as i64)]);
                crate::tiers::put_rec(w, "reset", vec![int(*entry as i64)], &row);
            }
        }
    }
}

/// `verify`'s rule for a `ResetEvent`, beyond a `To`'s updates' `expect`: the format; a `Prepare`'s entry not reset
/// here before; and a `To` naming a prepared, unlapsed reset with the same `to`, which this member has prepared with
/// the same digests and the same moves. A member that has not prepared refuses, so it falls behind until its own
/// prepare is ready, and never swaps another reset's content (`decisions/DECISIONS.md`, "`reset-to`").
pub(crate) fn check_reset(
    fold: &crate::repo::RepoFold,
    core: &dyn Read,
    r: &ResetEvent,
    at: Timestamp,
    format: Option<Format>,
) -> Result<(), Box<str>> {
    if format.is_some_and(|f| f < REPO_FORMAT_RESET) {
        return Err(format!("a reset needs {REPO_FORMAT_RESET:?}, the entry is {format:?}").into());
    }
    match r {
        ResetEvent::Prepare { entry, .. } => match reset_row(core, *entry) {
            Some(_) => Err(format!("Release entry {entry} was reset here").into()),
            None => Ok(()),
        },
        ResetEvent::To { entry, to, digests, updates } => {
            let row = reset_row(core, *entry).ok_or_else(|| format!("no reset {entry} was prepared"))?;
            if row.done.is_some() || row.to != *to || at.0.saturating_sub(row.asked.0) >= RESET_TRY {
                return Err(format!("reset {entry} to {to:?} is not pending: {row:?}").into());
            }
            if !fold.child && !fold.meta.loaded() {
                return Err(PREPARE_MISSING.into());
            }
            let slot = fold.prepared.borrow();
            let p = slot.as_ref().filter(|p| p.entry == *entry && p.to == *to).ok_or(PREPARE_MISSING)?;
            if p.digests != *digests {
                return Err(format!("{PREPARE_MISSING}: its digests differ ({:?})", p.digests).into());
            }
            if p.updates(core) != *updates {
                return Err("the reset's moves are not this member's".into());
            }
            Ok(())
        }
    }
}

/// The reason `verify` gives for a `To` this member has not prepared for: behind, not broken. The host does not page
/// it (`decisions/DECISIONS.md`, "`reset-to`").
pub const PREPARE_MISSING: &str = "not prepared for this reset";

/// After an entry's writes: a `To` swaps the prepared content of each tier in, and empties the slot.
pub(crate) fn swap_after(fold: &mut crate::repo::RepoFold, e: &graftyard_raft::LogEntry<RepoEvent>) {
    let graftyard_raft::EntryBody::Events(evs) = &e.body else { return };
    for ev in evs {
        let RepoEvent::Reset(ResetEvent::To { entry, to, .. }) = ev else { continue };
        let Some(p) = fold.prepared.get_mut().take().filter(|p| p.entry == *entry && p.to == *to) else {
            panic!("a committed reset {entry} with no prepared content: verify refused it");
        };
        reset_content(&mut *fold.core, &crate::tiers::CORE, KEEP_CORE, &*p.tiers[0], p.sums[0]);
        if fold.meta.loaded() && !fold.child {
            reset_content(&mut *fold.meta, &crate::tiers::METADATA, KEEP_META, &*p.tiers[1], p.sums[1]);
        }
    }
}

/// Whether `e` holds a `To`: a refold that replays it cannot swap, so it waits for a snapshot taken after it.
pub fn crosses_reset(e: &graftyard_raft::LogEntry<RepoEvent>) -> bool {
    matches!(&e.body, graftyard_raft::EntryBody::Events(evs)
        if evs.iter().any(|v| matches!(v, RepoEvent::Reset(ResetEvent::To { .. }))))
}

/// The index of the newest `To` this repository applied: no refold may start below it.
pub fn last_reset(core: &(impl Read + ?Sized)) -> Option<Index> {
    core.scan("reset", &[], usize::MAX).into_iter().filter_map(|(_, v)| crate::tiers::rec::<ResetRow>(&v)?.done).max()
}

/// Whether a done reset sits above a tier's newest committed snapshot (`newest`): a snapshot of both tiers is due.
pub fn reset_snapshot_due(core: &(impl Read + ?Sized), newest: Index) -> bool {
    last_reset(core).is_some_and(|d| d > newest)
}

/// Whether either tier still owes the snapshot a done reset makes due. The writer is named by the leader, so this is
/// leader-only work: a group whose members all restored after the `To` elects a leader for it (`workers/site`,
/// `Repo::needs_leader`), else no refold can start until a client writes.
pub fn reset_snapshot_owed(core: &(impl Read + ?Sized)) -> bool {
    [Tier::Core, Tier::Metadata]
        .into_iter()
        .any(|t| reset_snapshot_due(core, crate::tiers::snapshots(core, t).last().map_or(Index(0), |(to, _, _)| *to)))
}
