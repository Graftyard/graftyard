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

use graftyard_fold::Read;
use graftyard_identity::IdentityDep;
use graftyard_raft::{Format, Record, TierSet};
use graftyard_types::{ChainId, Index, RequestId, Timestamp, Ulid};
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
