//! The vault Worker (`design/DESIGN.md`, "Install operations", Vault; Shape, "Lifeboat feed"; `build/BUILD-PLAN.md`,
//! M5-WP5). It runs in the vault account, which none of the install's tokens reach, and pulls the install's export
//! endpoints with the install-scoped export token `graftyard vault init` gave it, into its own bucket `VAULT`.
//!
//! - **Layout.** Everything it keeps is under a locked prefix (`LOCKED`, 35 days by `graftyard vault init`'s bucket
//!   lock rules) and put create-only, so nothing it wrote is ever overwritten: each `ExportObject` as served under
//!   `feed/`, entries the feed never carried under `entries/`, snapshot objects under their install keys
//!   (`snapshot/`), and packs under theirs (`pack/`). Its own cursor, `VaultState`, is the one object it overwrites,
//!   under `state/`, which no rule locks; it is written compare-and-swap on its etag, so two passes that meet never
//!   move it back.
//! - **The feed.** A pass reads `export/batches` after its position, checks every object against its own cursors
//!   with the feed's rule (`export::check_object`: each chain contiguous, never a skipped index; an object that only
//!   repeats what it holds is skipped, `export::repeats`), stores it, and
//!   only then moves its cursors. A chain whose first carry starts past index 1 (entries archived before the feed
//!   existed) is filled from `chains/{chain}/entries` from 1, or, if those are past retention (410), from the newest
//!   snapshot below the carry. The fill asks `stripped=1`: an entry whose inline packs GC already deleted comes as a
//!   `STRIPPED_ROW` row, and a 410 `INLINE_GONE` keeps the fill owed, never taken for a dropped range (F339). Every `ChainId` the feed carries is kept, `Release`, `Ids`, `Names`, `Tokens`,
//!   `Identity`, and user-owned repositories included.
//! - **The chain list (F342).** At its first pass and daily after, the vault walks `export/chains`, a registry slot a
//!   page, and fills each listed chain the feed has not carried since it started from entry 1 to its commit, `Names`
//!   first: the feed names a chain only when it commits, so a chain it carried before its 7-day retention and quiet
//!   since would never reach the vault. The feed's first carry of such a chain ends its fill there (`take_object`).
//! - **Packs and snapshots.** Each repository entry is decoded (`absorb`): every stored pack it names is copied from
//!   `packs/{id}?network=` and checked against the entry's `PackRef.checksum` before the object exists
//!   (`PackCheck`); every snapshot an `Archived` names is copied object by object from `snapshots?at=` and each object
//!   folded to the digest its key names before it exists, so a bad copy is never locked in. A copy outlasting its
//!   pass's budget resumes on the next pass from the bytes it uploaded (`copy`, F242).
//! - **GC.** The vault deletes a pack no sooner than `RESTORE_WINDOW` after the install's GC deletes it. The install
//!   deletes a stored pack only after a roll consumed it (`Compacted.consumed`, after `CONSUMED_KEEP`), a GC run
//!   replaced it (a `Collect`'s or a network run's `consumed`, and the pushed packs at or below the chain's last
//!   promotion when the run committed, after the run's `consumed_keep_ms`; F232), or a purge of its deleted
//!   repository (after `retain_until`), so only those packs are probed, at most daily, and a pack is deleted only
//!   `RESTORE_WINDOW` after the install first answered 404 for it. A 410 (marked and in no bucket) is a loss at the
//!   install, never a deletion. A candidate the install still serves is never deleted, so a run the vault reads
//!   wrongly costs probes, never a copy.
//! - **Inline packs (F230).** An install whose `GRAFTYARD_INLINE_GC` is on archives a GC chain's entries without their
//!   inline packs and deletes each pack's `inline/` key once a GC run covers its entry, as it deletes a pushed stored
//!   pack. Such an entry stays whole in the `feed/` or `entries/` object that holds it until the entries endpoint has
//!   answered 410 `INLINE_GONE` for it for `RESTORE_WINDOW`, for every such entry the object holds; then the vault
//!   writes the object again under `stripped/`, those entries as `STRIPPED_ROW` rows, and deletes the original, whose
//!   own lock ran out by then, and only while it holds a `snapshot/` copy of each chain past the last entry it would
//!   strip (F345), since a restore starts such a chain from that snapshot; otherwise the object stays whole, and a
//!   chain with no snapshot copy owed either is alarmed.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use futures_util::stream::{FuturesUnordered, StreamExt};

use graftyard_git::export::{self, ExportObject, FeedPosition, FeedState};
use graftyard_git::gc::{Collect, GcEvent, REPO_FORMAT_GC_GUARD, Windows};
use graftyard_git::pack::{PackId, PackRef};
use graftyard_git::repo::{REPO_FORMAT_V1, RepoEvent, packs_of, stored_packs};
use graftyard_git::{CONSUMED_KEEP, R2Key};
use graftyard_raft::{EntryBody, Format, LogEntry, Term, codec};
use graftyard_types::{ChainId, Digest, Index, NetworkId, RepoId, Timestamp};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

pub use copy::{Checked, Copying, ShaMid};

mod copy;
pub mod purge;
pub mod restore;
#[cfg(target_arch = "wasm32")]
mod worker;

/// Days each object stays locked (`design/DESIGN.md`, "Install operations", Vault: "bucket lock rules of 35 days").
pub const LOCK_DAYS: u64 = 35;
/// The prefixes `graftyard vault init` locks for `LOCK_DAYS`. `state/` is not among them.
pub const LOCKED: [&str; 5] = ["feed/", "entries/", "snapshot/", "pack/", STRIPPED];
/// The prefix of a `feed/` or `entries/` object written again without its collected inline packs (F230).
pub const STRIPPED: &str = "stripped/";
/// The first byte of a row in a `stripped/` object whose inline packs were collected, then its
/// `graftyard_git::inline::StrippedRow`: never a stored row's, whose first byte is `codec::CODEC_VERSION`. The entries
/// endpoint serves a backfill's collected entry in the same form (`entries?stripped=1`, F339).
pub const STRIPPED_ROW: u8 = export::STRIPPED_ROW;
pub const STATE_KEY: &str = "state/vault";
/// The copy invocation's own state (`CopyState`), beside `STATE_KEY` and unlocked as it is.
pub const COPY_STATE_KEY: &str = "state/copy";
/// What each invocation last saw (`graftyard_release::status::VaultStatus`), overwritten by every invocation and read
/// by `GET /status`: unlocked, as `STATE_KEY` is.
pub const STATUS_KEY: &str = "state/status";
/// What each copy invocation last saw, beside `STATUS_KEY`, which `GET /status` answers merged with it
/// (`graftyard_release::status::merged`).
pub const COPY_STATUS_KEY: &str = "state/status-copy";
/// The vault's Cron Trigger: a pass each minute, which polls the feed for about `POLL_FOR_MS` [guess].
pub const PULL_CRON: &str = "* * * * *";
/// How long one invocation keeps polling, and how often: a feed round lands about every 15 s (`export-period`), so the
/// vault trails it by at most one poll [guess].
pub const POLL_FOR_MS: u64 = 45_000;
pub const POLL_EVERY_MS: u64 = 10_000;
/// When an invocation's last pass should have ended, inside the cron's minute so the next invocation finds no pass
/// running (`decisions/DECISIONS.md`, "`vault-lease`"): an invocation starts a pass only if one as long as its longest
/// so far would end by then (`next_pass`). vault8's invocations ran a median 94 s in their last hour against the
/// one-minute cron [measured, `tests/m7/results/bf87-vault-8.md`].
pub const INVOCATION_MS: u64 = 55_000;
/// How long a pass's lease on `state/vault` holds unless the pass frees it (`decisions/DECISIONS.md`, "`vault-lease`"):
/// 1.8 times the longest invocation vault8 measured (133 s), and under `LAG_ALARM_MS`, so a pass killed with its lease
/// held stops the vault for at most four cron minutes and alarms nothing.
pub const LEASE_MS: u64 = 240_000;
/// Bounds on one pass, so one invocation stays inside its subrequest limit [guess]: batch pages, entry pages filled
/// before the feed (each a read and at most one write), pack and snapshot copies, and GC probes.
pub const PAGES_PER_PASS: usize = 20;
pub const FILL_PAGES_PER_PASS: usize = 500;
pub const COPIES_PER_PASS: usize = 40;
/// How many fill pages a pass keeps in flight at once (`decisions/DECISIONS.md`, "`vault-fill-parallel`"): a page
/// waits on its read and its write, as a copy does (`COPY_PARALLEL`), and holds only its body in flight, at most
/// `export::ENTRIES_PAGE_BYTES` (8 MiB); the fills and the copies together hold at most `FLIGHT_BYTES` (F344).
pub const FILL_PARALLEL: usize = 6;
pub const PROBES_PER_PASS: usize = 50;
/// Pages of the install's chain list (`export/chains`) one pass reads (F342) [guess]: a walk of three sites' 192
/// registry slots takes about ten passes.
pub const WALK_PER_PASS: u64 = 20;
/// How often the vault walks the chain list again after its first walk at start (F342).
pub const WALK_EVERY_MS: u64 = 86_400_000;
/// How long one feed pass starts backfill pages for, and one feed invocation runs passes for (F242): under the cron's
/// default 30 s CPU limit, which BF-87's backlog ran into on every invocation, since CPU time never exceeds wall time
/// [measured, BF-87; guess for the margin]. The copies have an invocation of their own (`COPY_BUDGET_MS`).
pub const PASS_BUDGET_MS: u64 = 20_000;
/// The copy invocation's Cron Trigger (`decisions/DECISIONS.md`, "`vault-copy-cron`"): every minute, as `PULL_CRON`,
/// written apart so `controller.cron`, which is the configured string character for character, tells the two apart.
pub const COPY_CRON: &str = "*/1 * * * *";
/// How long a copy invocation starts copies for, and a copy still going then stops at its next part boundary and the
/// next invocation resumes it (`copy`). 30 s is the least of 20, 30 and 40 s that the fairness model passed on every
/// seed with copy round trips of 1.5 s and a 10 s feed step (`tests/m7/results/bf87-vault-budget.md`) [measured,
/// native]. A copy waits on I/O, so its CPU stays far under the cron's 30 s limit: about 54 ms a finished copy beside
/// the state's decode [inference: `vault-snapshot-bursts`' fit].
pub const COPY_BUDGET_MS: u64 = 30_000;
/// How many owed copies a pass keeps in flight at once (`decisions/DECISIONS.md`, "`vault-copy-parallel`"): a copy
/// waits on its read and its part uploads, not on CPU, so several share the copies' time. Six, the requests one
/// invocation may have waiting for response headers [doc: Workers limits], each holding at most one `PART_BYTES` part
/// [guess].
pub const COPY_PARALLEL: usize = 6;
/// How many of a pass's copies in flight may be snapshot copies while a pack waits (`decisions/DECISIONS.md`,
/// "`vault-snapshot-slots`"):
/// a snapshot reserves a whole `PART_BYTES` part of `FLIGHT_BYTES` and streams for longer than a pass's copy floor, so
/// vault9's four at once filled the flight and held every pack turn behind them for up to 12 passes.
pub const SNAPSHOT_SLOTS: usize = 2;
/// The snapshot copies that may run at once while a pack waits, counting only those that are not a resumed copy of
/// more than one part (`decisions/DECISIONS.md`, "`vault-snapshot-bursts`"): a new or one-part snapshot copy lists
/// its chain and moves an object or two, so a third leaves the packs most of the flight, and a new vault's dozens of
/// owed chains go round in fewer passes. A resumed large copy still takes one of `SNAPSHOT_SLOTS` [guess].
pub const SMALL_SNAPSHOT_SLOTS: usize = 3;
/// Of a pass's `COPIES_PER_PASS` starts, how many packs leave to the snapshot copies still queued
/// (`decisions/DECISIONS.md`, "`vault-snapshot-bursts`"): one-part packs finish in a moment, so without it packs took
/// 33 to 37 of vault11's 40 starts a pass and a snapshot slot that freed late found none left [guess].
pub const SNAPSHOT_SHARE: usize = 10;
/// The bytes a pass's fill pages and copies may hold in flight at once (F344) [guess]. A fill page counts as
/// `export::ENTRIES_PAGE_BYTES` until its read returns, then as its body; a copy as the part it fills, or a pack of at
/// most one part as its length. Each such buffer is held again by the runtime while its put or part upload is under
/// way, so the pass's flight is at most twice this, beside its state, inside a 128 MB isolate.
pub const FLIGHT_BYTES: usize = FLIGHT_PARTS * PART_BYTES;
/// `FLIGHT_BYTES` in copy parts. A pass's copies hold at most this many of the host's `part_bytes`: `PART_BYTES` on
/// the Worker, so the same bytes there, and the same number of parts in a test of small parts.
pub const FLIGHT_PARTS: usize = 4;
/// A GC candidate is probed at most this often.
pub const PROBE_EVERY_MS: u64 = 86_400_000;
/// A pass that finds the feed this far behind alarms [guess].
pub const LAG_ALARM_MS: u64 = 5 * 60_000;
/// Multipart part size for copies: R2 wants equal parts of at least 5 MiB but the last.
pub const PART_BYTES: usize = 8 << 20;

/// The repository family of `LogEntry.format`: only its entries name packs and snapshots.
pub(crate) const REPO_FAMILY: u16 = REPO_FORMAT_V1.family;

fn restore_window_ms() -> u64 {
    graftyard_fold::RESTORE_WINDOW.as_millis() as u64
}

pub fn feed_key(p: FeedPosition) -> String {
    format!("feed/{:012}/{:010}", p.minute, p.seq)
}

pub fn entries_key(chain: ChainId, from: Index, to: Index) -> String {
    format!("entries/{chain}/{:020}-{:020}", from.0, to.0)
}

pub fn pack_key(network: NetworkId, id: PackId) -> String {
    R2Key::Pack { network, id }.to_string()
}

/// A copy the vault owes: a pack an entry named, or the snapshot an `Archived` named.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Copy {
    Pack { network: NetworkId, id: PackId, checksum: Digest, bytes: u64 },
    Snapshot { chain: ChainId, at: Index },
}

/// Whose turn a copy waits in (`decisions/DECISIONS.md`, "`vault-turns`"): a pack's network, or a snapshot's chain,
/// since the state holds no chain-to-network map.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Turn {
    Network(NetworkId),
    Chain(ChainId),
}

impl Copy {
    pub fn turn(&self) -> Turn {
        match self {
            Copy::Pack { network, .. } => Turn::Network(*network),
            Copy::Snapshot { chain, .. } => Turn::Chain(*chain),
        }
    }
}

/// The owed copies one pass takes: one per turn, round and round, starting with the first turn after `after` (where
/// the last pass stopped), at most `n`. So one network's backlog delays another's copy by at most
/// ceil(turns / `COPIES_PER_PASS`) passes, not by the backlog.
fn in_turns<'a>(copies: impl IntoIterator<Item = &'a Copy>, after: Option<Turn>, n: usize) -> Vec<Copy> {
    let mut turns: BTreeMap<Turn, VecDeque<&Copy>> = BTreeMap::new();
    for c in copies {
        turns.entry(c.turn()).or_default().push_back(c);
    }
    let (later, earlier): (Vec<_>, Vec<_>) = turns.into_iter().partition(|(t, _)| after.is_some_and(|a| *t > a));
    let mut queue: VecDeque<VecDeque<&Copy>> = later.into_iter().chain(earlier).map(|(_, q)| q).collect();
    let mut out = Vec::new();
    while out.len() < n {
        let Some(mut q) = queue.pop_front() else { break };
        out.extend(q.pop_front().cloned());
        if !q.is_empty() {
            queue.push_back(q);
        }
    }
    out
}

/// A chain whose first carry in the feed started past index 1: entries `next..until` are still to fill. `until: None`
/// is a chain the feed has not carried since the vault started, which the walk of the install's chain list found
/// (F342): it fills to the chain's commit as each page reads it, and is closed at the feed's first carry of the chain.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Backfill {
    pub next: Index,
    pub until: Option<Index>,
}

/// A pack the install's GC may delete: probed from `after`, and deletable `RESTORE_WINDOW` after `gone`, the first
/// probe that found it gone. `window` is a shorter delay than `RESTORE_WINDOW`, the `ref_log_keep_ms` of its chain's
/// `GcEvent::Windows`, which only a vault built with `test-faults` honours (`honours_windows`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gc {
    pub after: Timestamp,
    pub probed: Option<Timestamp>,
    pub gone: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<u64>,
}

/// Whether this vault takes a chain's `GcEvent::Windows` (the test-faults window hook, BF-87) for its delays. A
/// product vault never does: its delay protects the copy from whoever controls the install, whose log could carry one.
pub const fn honours_windows() -> bool {
    cfg!(feature = "test-faults")
}

/// `state/vault`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultState {
    /// The newest feed object stored, and each chain's highest index stored from the feed.
    pub feed: FeedState,
    pub backfill: BTreeMap<ChainId, Backfill>,
    /// The copies owed: added here by the feed invocation, made by the copy invocation (`CopyState`), and removed here
    /// once `state/copy` names them finished (`decisions/DECISIONS.md`, "`vault-copy-cron`").
    pub copies: BTreeSet<Copy>,
    /// GC candidates by pack key (`pack_key`).
    pub gc: BTreeMap<String, Gc>,
    /// Deleted repositories and their `retain_until`, until their packs join `gc`.
    pub deleted: BTreeMap<ChainId, Timestamp>,
    /// Copies the install could no longer serve (404 or 410 before the vault reached them), and repository rows that
    /// did not decode, so no pack or snapshot they name is known. Both are alarmed.
    pub missed: u64,
    pub undecoded: u64,
    /// Each fork's network, from its chain's `Genesis` (AM3-WP2a). Only forks are kept: a root's network is its own
    /// id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub networks: BTreeMap<RepoId, NetworkId>,
    /// F232: each chain with GC on (`GcEvent::Start`), its stored pushed packs and the index of the entry that named
    /// them, until a GC run covers them (`GcRun::covered`); and each chain's last promotion's `to`, which a run covers
    /// up to. One row per stored push (over `INLINE_MAX`) since the chain's last `Collect`, so a chain without GC
    /// keeps none. A pack pushed before its chain's `Start` is never a candidate: the vault keeps it, as before.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub pushed: BTreeMap<ChainId, Vec<(Index, PackId)>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub promoted: BTreeMap<ChainId, Index>,
    /// A chain's `GcEvent::Start` time until its first guarded run, and then that run's keep (`older`). That run
    /// replaced every stored pack the chain had before `Start`, since a run promotes until no pack is left above the
    /// last promotion, so a pass lists the network's packs the vault holds whose ids are older than `Start` and adds
    /// them at the keep. Not in a network with forks, whose prefix holds other chains' packs. A pack the install
    /// still serves is only probed again, never deleted.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub started: BTreeMap<ChainId, Timestamp>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub older: BTreeMap<ChainId, (Timestamp, Timestamp)>,
    /// Each chain's `GcEvent::Windows`, kept only by a vault that `honours_windows`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub windows: BTreeMap<ChainId, Windows>,
    /// F230: each chain with GC on, the entries since its `Start` that hold a non-empty inline pack and the vault
    /// object that holds each, until a GC run covers them, as `pushed`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub inlined: BTreeMap<ChainId, Vec<(Index, String)>>,
    /// F230: each vault object holding entries a GC run covered, and each such entry's probe clock: the object is
    /// written again under `STRIPPED` once every one of them is gone at the install a window ago (`strip_object`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub strip: BTreeMap<String, Vec<(ChainId, Index, Gc)>>,
    /// The `strip` objects whose `STRIPPED` copy a pass wrote or found already there, until the original's delete
    /// goes through: a later pass only tries the delete again (`decisions/DECISIONS.md`, "`vault-strip-once`").
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub rewritten: BTreeSet<String>,
    /// F241: each repository chain that owes a backfill, the `feed/` objects holding its later rows, in feed order. They
    /// are absorbed once the backfill is done, so a chain's `GcEvent::Start` and `Windows` below its first carry are
    /// always absorbed before the entries above it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub deferred: BTreeMap<ChainId, Vec<String>>,
    /// F342: the next page of the install's chain list while a walk is under way, and when the last walk started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub walk: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub walked: Option<Timestamp>,
    /// F342: each chain an open fill (`Backfill::until` `None`) read to its commit, and the first index the vault does
    /// not hold. The feed's carries of the chain start from there, and the next walk's fill too.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub listed: BTreeMap<ChainId, Index>,
    /// The pass that holds the state (`decisions/DECISIONS.md`, "`vault-lease`"): taken before a pass's work by a write
    /// on the state's etag, freed by its final write, and taken over once `until` passes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lease: Option<Lease>,
    /// F406 (`purge`): each `Identity` and `Authz` chain's last row taken and its digest, the purges a trusted marker
    /// opened, markers the vault could not trust, the brake and its last release, each erased chain with the last feed
    /// position its rows can be in, the compaction batch under way, when compaction next lists the feed, how far it
    /// trails, and the `feed/` objects it held back for a pending purge.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tails: BTreeMap<ChainId, purge::Tail>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub purges: BTreeMap<ChainId, purge::Purge>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub purge_unverified: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brake: Option<purge::Brake>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brake_released: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub erased: BTreeMap<ChainId, FeedPosition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compaction: Option<purge::Compaction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compact_next: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compact_behind_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub purge_held: u64,
    /// The `feed/` objects compaction held back, with the pending purges that hold each.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub held_keys: BTreeMap<String, Vec<ChainId>>,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// `state/copy`: the copy invocation's own state, which only it writes, under its own lease, as only the feed
/// invocation writes `state/vault` (`decisions/DECISIONS.md`, "`vault-copy-cron`"). The copy invocation reads
/// `state/vault` without a lease, as a whole object, and copies what its `copies` owe; the feed invocation reads this
/// object and removes the copies it names finished from `copies`. An older `state/vault`'s resumed copies and turns are
/// not read: its copies start over from byte 0, and their uploads are left to R2's expiry of incomplete uploads.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CopyState {
    /// The turn of the last pack copy a copy pass tried: the next copy pass starts its packs after it (`in_turns`).
    #[serde(default)]
    pub copy_turn: Option<Turn>,
    /// The turn of the last snapshot copy a copy pass tried: the next copy pass starts its snapshots after it. Snapshots rotate
    /// apart from packs (`decisions/DECISIONS.md`, "`vault-snapshot-turns`"), so a pass whose snapshot slots are full
    /// doesn't carry the rotation past the snapshot turns it couldn't start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snap_turn: Option<Turn>,
    /// The turns whose next copy a pass passed over, for flight or a slot rule, while it started a copy behind them
    /// in the same rotation, at most `COPIES_PER_PASS`: the next copy pass offers each first, ahead of its rotation, which
    /// still moves past the furthest turn started (`decisions/DECISIONS.md`, "`vault-snapshot-bursts`"). One that still
    /// can't start is passed over again without holding back the turns behind it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<Turn>,
    /// F242: the copies a pass stopped at a part boundary, which the next pass resumes first. Several when copies ran
    /// at once (`COPY_PARALLEL`); an older state holds one object.
    #[serde(default, deserialize_with = "one_or_many", skip_serializing_if = "Vec::is_empty")]
    pub copying: Vec<Copying>,
    /// Copies stored or found already stored, and copies the install could no longer serve or served corrupt, since
    /// the feed invocation last removed them from `VaultState::copies`. Each stays until a copy pass reads a
    /// `state/vault` whose `copies` no longer holds it, and none is offered again meanwhile.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub done: BTreeSet<Copy>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub missed: BTreeSet<Copy>,
    /// The copy pass that holds `state/copy` (`decisions/DECISIONS.md`, "`vault-lease`"), as `VaultState::lease`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lease: Option<Lease>,
}

impl CopyState {
    pub fn encode(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("json")
    }
    pub fn decode(b: &[u8]) -> Result<CopyState, String> {
        serde_json::from_slice(b).map_err(|e| format!("state/copy: {e}"))
    }
}

/// A pass's hold on `state/vault`: its invocation's `holder` id, until `until`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lease {
    pub holder: u64,
    pub until: Timestamp,
}

/// One invocation's hold on its passes: its lease's `holder` id, when it `start`ed, and its longest pass so far.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hold {
    pub holder: u64,
    pub start: Timestamp,
    pub longest: u64,
}

impl Hold {
    /// A hold for one pass alone, which frees its lease when it ends (`pass`).
    pub fn once(start: Timestamp) -> Hold {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Hold { holder: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed), start, longest: u64::MAX }
    }
}

/// When an invocation's next pass starts, a pass having ended at `now` with work left (`more`) or not, or `None` when
/// the invocation ends. More work and budget left: at once. More work and no budget: the next invocation. Nothing
/// left: after `POLL_EVERY_MS`, while it still polls (`POLL_FOR_MS`). Either way only if a pass as long as the longest
/// so far ends by `INVOCATION_MS` (`decisions/DECISIONS.md`, "`vault-lease`").
pub fn next_pass(hold: &Hold, now: Timestamp, deadline: Timestamp, more: bool) -> Option<Timestamp> {
    let at = match (more, now < deadline) {
        (true, true) => now,
        (true, false) => return None,
        (false, _) => Timestamp(now.0 + POLL_EVERY_MS),
    };
    let start = hold.start.0;
    (at.0 <= start + POLL_FOR_MS && at.0.saturating_add(hold.longest) <= start + INVOCATION_MS).then_some(at)
}

/// Frees `holder`'s lease after a pass that failed, from the state as stored, so a failure leaves nothing else
/// written and the next invocation need not wait out `LEASE_MS`. Best effort: a lease left behind expires.
async fn release<H: Host>(h: &H, holder: u64) {
    let Ok(Some((b, etag))) = h.state(STATE_KEY).await else { return };
    let Ok(mut st) = VaultState::decode(&b) else { return };
    if st.lease.is_some_and(|l| l.holder == holder) {
        st.lease = None;
        let _ = h.put_state(STATE_KEY, &st.encode(), Some(&etag)).await;
    }
}

/// The time since `mark`, which moves to now: a pass's steps (`Report::steps`). On Workers the clock moves only at
/// I/O, so a step's time also holds the CPU spent before its first I/O, such as the state's decode before the lease's
/// write.
fn lap<H: Host>(h: &H, mark: &mut u64) -> u64 {
    let now = h.now().0;
    let d = now.saturating_sub(*mark);
    *mark = now;
    d
}

fn one_or_many<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Copying>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Held {
        One(Box<Copying>),
        Many(Vec<Copying>),
    }
    Ok(match Option::<Held>::deserialize(d)? {
        None => Vec::new(),
        Some(Held::One(c)) => vec![*c],
        Some(Held::Many(v)) => v,
    })
}

impl VaultState {
    /// The network whose prefix holds a repository chain's packs: a fork's from its `Genesis`, else the repository's
    /// own id (`NetworkId::of_root`).
    pub fn network_of(&self, chain: ChainId) -> Option<NetworkId> {
        match chain {
            ChainId::Repo(r) | ChainId::RepoMeta(r) => {
                Some(self.networks.get(&r).copied().unwrap_or(NetworkId::of_root(r)))
            }
            _ => None,
        }
    }

    /// Records that `repo` is a fork in `network` and moves what its chain already put under its own id there: a
    /// backfilled chain absorbs later rows before its `Genesis`. Only `repo`'s chains name `of_root(repo)`, since a
    /// fork's id is never a network's.
    fn fork(&mut self, repo: RepoId, network: NetworkId) {
        self.networks.insert(repo, network);
        let own = NetworkId::of_root(repo);
        let moved: Vec<Copy> =
            self.copies.iter().filter(|c| matches!(c, Copy::Pack { network: n, .. } if *n == own)).cloned().collect();
        for c in moved {
            self.copies.remove(&c);
            if let Copy::Pack { id, checksum, bytes, .. } = c {
                self.copies.insert(Copy::Pack { network, id, checksum, bytes });
            }
        }
        let keys: Vec<(String, PackId)> = self
            .gc
            .keys()
            .filter_map(|k| match k.parse::<R2Key>() {
                Ok(R2Key::Pack { network: n, id }) if n == own => Some((k.clone(), id)),
                _ => None,
            })
            .collect();
        for (k, id) in keys {
            if let Some(g) = self.gc.remove(&k) {
                self.gc.entry(pack_key(network, id)).or_insert(g);
            }
        }
    }

    /// Pack `id` of `network` joins the GC candidates, probed from `after`, with `chain`'s shortened window if it has
    /// one. A pack already a candidate keeps its row.
    fn candidate(&mut self, chain: ChainId, network: NetworkId, id: PackId, after: Timestamp) {
        let window = self.windows.get(&chain).map(|w| w.ref_log_keep_ms);
        self.gc.entry(pack_key(network, id)).or_insert(Gc { after, probed: None, gone: None, window });
    }

    /// A GC run committed at `at` on `chain` (F232): the sweeper deletes what it replaced `consumed_keep_ms` after it,
    /// its consumed packs (with a network run's `members`' packs) and every pushed stored pack whose entry is at or
    /// below the chain's last promotion, which the run's packs or the promotions it left hold
    /// (`graftyard_git::gc::GcRead::deletable`). A pushed pack above the promotion waits for a later run.
    fn collected(&mut self, chain: ChainId, network: NetworkId, c: &Collect, members: &[PackId], at: Timestamp) {
        let keep_ms = self.windows.get(&chain).copied().unwrap_or(Windows::DEFAULT).consumed_keep_ms;
        let after = Timestamp(at.0.saturating_add(keep_ms));
        if let Some(start) = self.started.remove(&chain) {
            self.older.insert(chain, (start, after));
        }
        let covered = self.promoted.get(&chain).copied().unwrap_or(Index(0));
        let pushed = std::mem::take(self.pushed.entry(chain).or_default());
        let (gone, left): (Vec<_>, Vec<_>) = pushed.into_iter().partition(|(i, _)| *i <= covered);
        self.pushed.insert(chain, left);
        // The install deletes a covered entry's `inline/` keys by the same rule (`GcRead::inline_deletable`).
        let window = self.windows.get(&chain).map(|w| w.ref_log_keep_ms);
        if let Some(rows) = self.inlined.get_mut(&chain) {
            let (due, left): (Vec<_>, Vec<_>) = std::mem::take(rows).into_iter().partition(|(i, _)| *i <= covered);
            *rows = left;
            for (i, key) in due {
                self.strip.entry(key).or_default().push((chain, i, Gc { after, probed: None, gone: None, window }));
            }
        }
        let ids: Vec<PackId> =
            c.consumed.iter().chain(members).copied().chain(gone.into_iter().map(|(_, id)| id)).collect();
        for id in ids {
            self.candidate(chain, network, id, after);
        }
    }

    /// The state's JSON in a buffer of its exact size: `to_vec` doubles as it grows, which held up to twice the
    /// encoded bytes, 50 MB for vault6's 17.7 MB state (F344).
    pub fn encode(&self) -> Vec<u8> {
        struct Len(usize);
        impl std::io::Write for Len {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                self.0 += b.len();
                Ok(b.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let mut len = Len(0);
        serde_json::to_writer(&mut len, self).expect("json");
        let mut out = Vec::with_capacity(len.0);
        serde_json::to_writer(&mut out, self).expect("json");
        out
    }
    pub fn decode(b: &[u8]) -> Result<VaultState, String> {
        serde_json::from_slice(b).map_err(|e| format!("state/vault: {e}"))
    }
}

/// An export read: the body and whether the endpoint's `Link` names a next page, or a non-2xx status.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Got {
    Ok {
        body: Vec<u8>,
        more: bool,
    },
    Status(u16),
    /// A 410 whose body names `export::INLINE_GONE`: an entry's inline pack the install's GC deleted, never a range
    /// archived and dropped (F339).
    InlineGone,
}

/// A copy's outcome: stored now, already in the vault, bytes that failed their check (never stored), or the
/// endpoint's non-2xx status.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Copied {
    Stored,
    Exists,
    Corrupt(String),
    Status(u16),
    /// Stopped at a part boundary when the pass's budget ran out; `VaultState::copying` holds where (F242).
    Suspended,
}

/// A response body as it streams.
#[allow(async_fn_in_trait)]
pub trait Chunks {
    async fn next(&mut self) -> Option<Result<Vec<u8>, String>>;
}

/// What a pass needs from its Worker: the install's export endpoints under the token, and the `VAULT` bucket.
#[allow(async_fn_in_trait)]
pub trait Host {
    fn now(&self) -> Timestamp;
    /// `GET /api/graftyard/v1/export/<path>`, `path` with its query.
    async fn get(&self, path: &str) -> Result<Got, String>;
    type Body: Chunks;
    /// The same read as `get`, streamed: the body, or a non-2xx status. A copy's reads (`copy`).
    async fn open(&self, path: &str) -> Result<Result<Self::Body, u16>, String>;
    /// A copy's part size: R2 wants equal parts of at least 5 MiB but the last (`PART_BYTES`).
    fn part_bytes(&self) -> usize;
    /// A multipart upload to `key`, its object carrying `sha256` as its `sha256` metadata: its upload id.
    async fn up_start(&self, key: &str, sha256: Option<&Digest>) -> Result<String, String>;
    /// Part `n` of an upload: its etag.
    async fn up_part(&self, key: &str, upload: &str, n: u16, body: Vec<u8>) -> Result<String, String>;
    /// Completes an upload from its parts' numbers and etags. A lock rule refuses it when the key already holds an
    /// object, as it refuses a create-only put.
    async fn up_complete(&self, key: &str, upload: &str, parts: &[(u16, String)]) -> Result<(), String>;
    /// Aborts an upload; a failure is left to R2's own expiry of incomplete uploads.
    async fn up_abort(&self, key: &str, upload: &str);
    /// Whether the install still serves a pack: the status of `packs/{id}?network=`, its body unread.
    async fn pack_status(&self, network: NetworkId, id: PackId) -> Result<u16, String>;
    /// Whether the install still serves entry `index` of `chain` whole: the status of
    /// `chains/{chain}/entries?from={index}&limit=1`, and whether a 410 names `export::INLINE_GONE` (F230).
    async fn inline_status(&self, chain: ChainId, index: Index) -> Result<(u16, bool), String>;
    /// The vault object at `key`.
    async fn read(&self, key: &str) -> Result<Option<Vec<u8>>, String>;
    /// The vault object at `key` and when it was stored, which its lock counts from (`purge::compact`).
    async fn read_dated(&self, key: &str) -> Result<Option<(Vec<u8>, Timestamp)>, String>;
    /// A create-only put (`If-None-Match: *`) carrying `sha256` as the object's `sha256` metadata: true when it
    /// created the object, false when the precondition refused it. R2 checks a bucket lock before the precondition, so
    /// a create-only put to a key a lock holds fails with `ObjectLockedByBucketPolicy` (409), not 412, and comes back
    /// as `Err`; `put_once` asks `head` either way. `body` is moved, so the pass holds no copy of it while the put
    /// waits (F344).
    async fn put_create(&self, key: &str, body: Vec<u8>, sha256: &Digest) -> Result<bool, String>;
    /// The object at `key`: its size and its `sha256` metadata, if any.
    async fn head(&self, key: &str) -> Result<Option<Held>, String>;
    /// The unlocked state object `key` (`STATE_KEY` or `COPY_STATE_KEY`) and its etag.
    async fn state(&self, key: &str) -> Result<Option<(Vec<u8>, String)>, String>;
    /// Writes state object `key` only if its etag is still `etag` (`None`: only if absent). The new etag, or `None`
    /// when another pass wrote it first.
    async fn put_state(&self, key: &str, body: &[u8], etag: Option<&str>) -> Result<Option<String>, String>;
    async fn list(&self, prefix: &str) -> Result<Vec<String>, String>;
    /// The first `n` keys under `prefix`, in key order: compaction's oldest feed objects (`purge::compact`).
    async fn list_first(&self, prefix: &str, n: usize) -> Result<Vec<String>, String> {
        let mut keys = self.list(prefix).await?;
        keys.truncate(n);
        Ok(keys)
    }
    /// False when a lock rule refused it.
    async fn delete(&self, key: &str) -> Result<bool, String>;
    /// A test-faults vault's purge window (`tests/vaultbed`): how long the install must answer 404 before a purged
    /// chain is erased, in place of `RESTORE_WINDOW`, never longer. `None` on a product vault.
    fn purge_window(&self) -> Option<u64> {
        None
    }
    /// A test-faults vault's brake limit in place of `purge::brake_limit`; `None` on a product vault.
    fn brake_limit(&self) -> Option<usize> {
        None
    }
}

/// What `head` sees at a key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Held {
    pub size: u64,
    pub sha256: Option<String>,
}

/// The object at a key against the one the vault means to write there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Taken {
    Absent,
    /// The same object: its size, and its `sha256` metadata where the vault knows the digest before writing.
    Same,
    /// Another object holds the key; the lock keeps it, so the vault must never call it stored.
    Different(String),
}

/// Judges `held` against an object of `len` bytes with SHA-256 `sha256`. A pack's, feed object's, or entries page's
/// digest is known before the write and stored as metadata, so it must match. A snapshot object's is known only after
/// its bytes have streamed, and its key names the snapshot's range and digest, so its size stands in (`None`).
pub fn taken(held: Option<Held>, len: u64, sha256: Option<&Digest>) -> Taken {
    let Some(h) = held else { return Taken::Absent };
    if h.size != len {
        return Taken::Different(format!("{} bytes where {len} were meant", h.size));
    }
    match (sha256, h.sha256.as_deref()) {
        (None, _) => Taken::Same,
        (Some(want), Some(got)) if got == want.hex() => Taken::Same,
        (Some(want), got) => {
            Taken::Different(format!("sha256 {} where {} was meant", got.unwrap_or("unknown"), want.hex()))
        }
    }
}

/// Writes `body` at `key` once: true when this call stored it, false when the same object was already there. A
/// refused put, by its precondition or by a lock rule, is judged by `head`, so a pass that repeats an earlier one's
/// writes moves on, and another object at the key, or a refusal with nothing there, fails the pass.
pub async fn put_once<H: Host>(h: &H, key: &str, body: &[u8]) -> Result<bool, String> {
    let sha = Digest(Sha256::digest(body).into());
    let refused = match h.put_create(key, body.to_vec(), &sha).await {
        Ok(true) => return Ok(true),
        Ok(false) => None,
        Err(e) => Some(e),
    };
    match taken(h.head(key).await?, body.len() as u64, Some(&sha)) {
        Taken::Same => Ok(false),
        Taken::Different(why) => Err(format!("{key} holds another object: {why}")),
        Taken::Absent => Err(format!("{key}: {}", refused.unwrap_or_else(|| "refused, and nothing is there".into()))),
    }
}

/// One pass's counts, logged as one line: a feed pass's (`pass_until`), or a copy pass's (`copies_until`, `copy`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// A copy pass: only the lease, the copy fields and its three steps are set.
    pub copy: bool,
    /// Owed copies the feed pass removed because `state/copy` named them finished or missed.
    pub trimmed: usize,
    /// The copies the copy pass found owed and not yet finished.
    pub owed: usize,
    pub objects: usize,
    /// Feed objects skipped as repeats of what the vault holds (`export::repeats`), by position.
    pub repeated: Vec<FeedPosition>,
    pub backfilled: usize,
    pub packs: usize,
    pub snapshots: usize,
    pub existed: usize,
    pub missed: usize,
    pub probes: usize,
    pub deleted: usize,
    /// Objects written again under `STRIPPED`, their originals deleted.
    pub stripped: usize,
    /// How far the newest stored object trails `now`, by its feed minute.
    pub lag_ms: Option<u64>,
    /// The pass stopped reading the feed at `PAGES_PER_PASS` with pages left: only then does `lag_ms` say the vault
    /// trails the feed, since an install that commits nothing writes no feed object and its lag grows too.
    pub feed_left: bool,
    /// A bound stopped the pass with work left.
    pub more: bool,
    /// Another pass moved the state first; this one stopped.
    pub lost: bool,
    /// Another invocation holds the state's live lease; this pass wrote nothing (`decisions/DECISIONS.md`,
    /// "`vault-lease`").
    pub leased: bool,
    /// When the invocation's next pass may start, or `None` when it ends (`next_pass`); the pass freed its lease then.
    pub next: Option<Timestamp>,
    /// The pass's time by step, in ms, by the host's clock (`lap`). A feed pass: the state's read and the lease, the
    /// feed, the walk and fills, the trim of finished copies, GC, the strip, and the final write. A copy pass: the
    /// states' reads and the lease, the copies, and the final write.
    pub steps: [u64; 7],
    /// F339: backfilled entries the install served stripped (their inline packs collected), and backfill pages it
    /// answered 410 `INLINE_GONE` (an edge without `stripped=1`), which stay owed.
    pub stripped_in: usize,
    pub gone_pages: usize,
    /// The owed copies: the budget left when the copy pass reached them, how many it started and how many of those
    /// were packs, the packs held back for a fork's unread `Genesis`, and why it stopped starting them (`CopyStop`).
    pub copy_budget_ms: u64,
    pub tried: usize,
    pub tried_packs: usize,
    pub held: usize,
    pub copy_stop: CopyStop,
    /// Owed copies the pass took but didn't start: passed over while one behind them started, for flight or for a
    /// slot rule (`vault-snapshot-slots`, `vault-snapshot-big`, `SMALL_SNAPSHOT_SLOTS`), and never reached before the
    /// budget or `COPIES_PER_PASS` ran out. The first two are carried to the next pass (`CopyState::skipped`).
    pub skips: [usize; 3],
    /// F342: chains the chain list's walk opened a fill for, the feed having carried none of them since the vault
    /// started; and open fills that reached their chain's commit.
    pub walked: usize,
    pub backfilled_to: usize,
    /// F345: objects ready to strip that stay whole because the vault holds no snapshot of a chain past the last
    /// entry they would strip, and of those chains, how many have no snapshot copy owed either (alarmed).
    pub held_whole: usize,
    pub no_snapshot: usize,
    /// F406 (`purge`): chains erased, purges pending, purges whose erasure a delete refused for a day, `feed/` objects
    /// compacted into `entries/`, and those held back for a pending purge.
    pub erased: usize,
    pub purges: usize,
    pub stuck: usize,
    pub compacted: usize,
    pub purge_held: usize,
}

/// Why a pass stopped starting owed copies.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CopyStop {
    /// Nothing owed was ready.
    #[default]
    None,
    /// Every copy it took this pass was started.
    Done,
    /// The pass's budget ran out before the next copy.
    Budget,
    /// More were ready than `COPIES_PER_PASS`.
    Turns,
}

impl CopyStop {
    fn word(self) -> &'static str {
        match self {
            CopyStop::None => "none",
            CopyStop::Done => "done",
            CopyStop::Budget => "budget",
            CopyStop::Turns => "turns",
        }
    }
}

impl Report {
    /// The feed pass's line: `vault pass kind=feed`, which the BF-87 harness tells from a copy pass's by `kind`.
    pub fn line(&self, st: &VaultState) -> String {
        format!(
            "vault pass kind=feed objects={} backfilled={} trimmed={} probes={} deleted={} stripped={} at={} lag_ms={} \
             chains={} owed={} gc={} missed_total={} undecoded={} stripped_in={} gone_pages={} walk={} walked={} \
             listed={} held_whole={} no_snapshot={} purges={} erased={} stuck={} brake={} compacted={} purge_held={} \
             step_ms={}{}{}{}{}",
            self.objects,
            self.backfilled,
            self.trimmed,
            self.probes,
            self.deleted,
            self.stripped,
            st.feed.last.map_or("-".into(), |p| p.text()),
            self.lag_ms.map_or("-".into(), |l| l.to_string()),
            st.feed.cursors.0.len(),
            st.copies.len() + st.backfill.len(),
            st.gc.len(),
            st.missed,
            st.undecoded,
            self.stripped_in,
            self.gone_pages,
            st.walk.map_or("-".into(), |w| w.to_string()),
            self.walked,
            st.listed.len(),
            self.held_whole,
            self.no_snapshot,
            self.purges,
            self.erased,
            self.stuck,
            st.brake.is_some(),
            self.compacted,
            self.purge_held,
            self.steps.map(|s| s.to_string()).join("/"),
            if self.more { " more" } else { "" },
            if self.lost { " lost" } else { "" },
            if self.leased { " leased" } else { "" },
            if self.repeated.is_empty() {
                String::new()
            } else {
                format!(" repeated={}", self.repeated.iter().map(|p| p.text()).collect::<Vec<_>>().join(","))
            },
        )
    }

    /// The copy pass's line: `vault pass kind=copy`.
    pub fn copy_line(&self, cs: &CopyState) -> String {
        format!(
            "vault pass kind=copy packs={} snapshots={} existed={} missed={} owed={} copying={} done={} \
             copy_budget_ms={} tried={} tried_packs={} held={} copy_stop={} skips={} step_ms={}{}{}{}",
            self.packs,
            self.snapshots,
            self.existed,
            self.missed,
            self.owed,
            cs.copying.len(),
            cs.done.len() + cs.missed.len(),
            self.copy_budget_ms,
            self.tried,
            self.tried_packs,
            self.held,
            self.copy_stop.word(),
            self.skips.map(|s| s.to_string()).join("/"),
            self.steps[..3].iter().map(|s| s.to_string()).collect::<Vec<_>>().join("/"),
            if self.more { " more" } else { "" },
            if self.lost { " lost" } else { "" },
            if self.leased { " leased" } else { "" },
        )
    }
}

/// The header of a stored `LogEntry` row, decoded without its body: `codec`'s version byte, then the fields in
/// order, so a row of another family is never decoded as a repository entry.
fn row_format(row: &[u8]) -> Option<Format> {
    let (&v, rest) = row.split_first()?;
    (v == codec::CODEC_VERSION).then_some(())?;
    postcard::take_from_bytes::<(Term, Index, Digest, Format)>(rest).ok().map(|((_, _, _, f), _)| f)
}

/// Folds one chain's stored rows, held in the vault object `held`, into what the vault owes: packs and snapshots to
/// copy, packs the install's GC may delete, entries whose inline packs it may collect, and deleted repositories. Only
/// repository chains' rows of the repository family are decoded; one that does not decode is counted, since a pack it
/// names would be unknown. A fork's `Genesis` names its network, which keys its packs from then on
/// (`VaultState::fork`).
///
/// A `STRIPPED_ROW` row is an entry the install served stripped, its inline packs already collected (F339): it is
/// absorbed as its stripped entry, and its gone clock starts `now`, so the object holding it moves under `STRIPPED` a
/// window later, as one holding a whole collected entry does.
pub fn absorb(st: &mut VaultState, chain: ChainId, rows: &[impl AsRef<[u8]>], held: &str, now: Timestamp) {
    purge::track(st, chain, rows, now);
    let (ChainId::Repo(repo) | ChainId::RepoMeta(repo)) = chain else { return };
    for row in rows {
        let row = row.as_ref();
        let gone = row.first() == Some(&STRIPPED_ROW);
        if !gone && row_format(row).is_none_or(|f| f.family != REPO_FAMILY) {
            continue;
        }
        let e = if gone {
            graftyard_git::inline::StrippedRow::decode(&row[1..]).and_then(|s| s.entry()).map(|(e, _)| e)
        } else {
            codec::from_bytes::<LogEntry<RepoEvent>>(row).map_err(|e| e.to_string())
        };
        let Ok(e) = e else {
            st.undecoded += 1;
            continue;
        };
        if e.format.family != REPO_FAMILY {
            continue;
        }
        if gone {
            let window = st.windows.get(&chain).map(|w| w.ref_log_keep_ms);
            let rows = st.strip.entry(held.to_string()).or_default();
            if !rows.iter().any(|(c, i, _)| *c == chain && *i == e.index) {
                rows.push((chain, e.index, Gc { after: now, probed: Some(now), gone: Some(now), window }));
            }
        }
        let EntryBody::Events(events) = &e.body else { continue };
        for ev in events {
            if let RepoEvent::Genesis { network, .. } = ev
                && network.root() != repo
                && st.networks.get(&repo) != Some(network)
            {
                st.fork(repo, *network);
            }
        }
        let network = st.network_of(chain).expect("a repository chain");
        for (id, checksum, bytes) in stored_packs(events) {
            st.copies.insert(Copy::Pack { network, id, checksum, bytes });
        }
        for ev in events {
            if let Some(rows) = st.pushed.get_mut(&chain) {
                let pushed = packs_of(std::slice::from_ref(ev));
                rows.extend(pushed.iter().filter_map(PackRef::stored_id).map(|id| (e.index, id)));
            }
            match ev {
                RepoEvent::Gc(GcEvent::Start) => {
                    st.pushed.entry(chain).or_default();
                    st.inlined.entry(chain).or_default();
                    st.started.entry(chain).or_insert(e.at);
                }
                RepoEvent::Promoted(p) => {
                    let to = st.promoted.entry(chain).or_default();
                    *to = (*to).max(p.to);
                }
                RepoEvent::Gc(GcEvent::Windows(x)) if honours_windows() => {
                    st.windows.insert(chain, *x);
                }
                RepoEvent::Gc(GcEvent::Collect(c)) if e.format >= REPO_FORMAT_GC_GUARD => {
                    st.collected(chain, network, c, &[], e.at);
                }
                RepoEvent::Gc(GcEvent::Network(n)) if e.format >= REPO_FORMAT_GC_GUARD => {
                    let members: Vec<PackId> = n.members.iter().flat_map(|m| m.consumed.iter().copied()).collect();
                    st.collected(chain, network, &n.collect, &members, e.at);
                }
                _ => {}
            }
        }
        if let Some(held_rows) = st.inlined.get_mut(&chain)
            && packs_of(events).iter().any(|p| matches!(p, PackRef::Inline(b) if !b.is_empty()))
        {
            held_rows.push((e.index, held.to_string()));
        }
        for ev in events {
            match ev {
                RepoEvent::Archived(a) => {
                    if let R2Key::Snapshot { to, .. } = a.key {
                        st.copies.insert(Copy::Snapshot { chain, at: to });
                    }
                }
                RepoEvent::Compacted(c) => {
                    for id in &c.consumed {
                        st.candidate(chain, network, *id, Timestamp(e.at.0 + CONSUMED_KEEP));
                    }
                }
                RepoEvent::Deleted { retain_until, .. } => {
                    st.deleted.insert(chain, *retain_until);
                }
                _ => {}
            }
        }
    }
}

/// Takes one checked feed object into the state: a chain first carried past index 1 owes its earlier entries, then
/// its rows are absorbed and the cursors move. A repository chain that owes a backfill absorbs its rows only once the
/// backfill is done (`absorb_deferred`), since `absorb` reads a chain's GC state from its entries in order (F241).
///
/// A chain the walk's open fill already read from (F342) owes only what that fill has not read: the fill is closed at
/// the carry's first index, or, when it already read past it, ends, and the carry's rows it read are not absorbed
/// again, nor a later carry's while the fill read past them too (`listed`). So the vault fills no range twice and
/// leaves none unfilled.
fn take_object(st: &mut VaultState, o: &ExportObject, now: Timestamp) {
    let held = feed_key(o.batch.position());
    for (chain, first, rows) in &o.entries {
        let open = match st.backfill.get(chain) {
            Some(Backfill { next, until: None }) => Some(*next),
            Some(_) => None,
            None if st.feed.cursors.get(*chain) == Index(0) => Some(st.listed.get(chain).copied().unwrap_or(Index(1))),
            None => st.listed.get(chain).copied(),
        };
        let mut skip = 0;
        if let Some(next) = open {
            st.listed.remove(chain);
            if next < *first {
                st.backfill.insert(*chain, Backfill { next, until: Some(*first) });
            } else {
                st.backfill.remove(chain);
                skip = (next.0 - first.0).min(rows.len() as u64) as usize;
                if next.0 > first.0 + rows.len() as u64 {
                    st.listed.insert(*chain, next);
                }
            }
        }
        if st.backfill.contains_key(chain) && matches!(chain, ChainId::Repo(_) | ChainId::RepoMeta(_)) {
            st.deferred.entry(*chain).or_default().push(held.clone());
        } else {
            absorb(st, *chain, &rows[skip..], &held, now);
        }
    }
    st.feed.advance(&o.batch);
}

/// The order the backfill fills chains in (F342): `Names` first, which a restore needs to keep a repository at all
/// (`RepoOwner`), then `Tokens` and `Identity`, then the rest.
fn fill_rank(c: ChainId) -> u8 {
    match c {
        ChainId::Names(_) => 0,
        ChainId::Tokens(_) | ChainId::Identity(_) => 1,
        _ => 2,
    }
}

/// A fill page: its body as served, stored under `key` when it holds any entry, and whether the endpoint links a next
/// page; or the read's status.
enum Page {
    Rows { body: Vec<u8>, key: String, more: bool },
    Status(Got),
}

/// How many entries `b`'s next page may hold: to its end, at most `export::ENTRIES_PAGE`.
fn fill_limit(b: &Backfill) -> u64 {
    b.until.map_or(export::ENTRIES_PAGE, |u| (u.0 - b.next.0).min(export::ENTRIES_PAGE))
}

fn fill_path(chain: ChainId, b: &Backfill) -> String {
    // `stripped=1`: an entry whose inline packs the install's GC deleted comes stripped, not as a 410 (F339).
    format!("chains/{chain}/entries?from={}&limit={}&stripped=1", b.next.0, fill_limit(b))
}

/// Reads `chain`'s fill page from `b.next` and stores it create-only, as served, touching no state, so several run at
/// once. Its frames are the rows' (`export::frame`), checked here and cut to the page's limit. The page's
/// `ENTRIES_PAGE_BYTES` in `flight` becomes its body's once read, which the pass gives back once it absorbed the page,
/// or nothing when the read answered no page (F344).
async fn fill_page<H: Host>(
    h: &H,
    chain: ChainId,
    b: &Backfill,
    flight: &std::cell::Cell<usize>,
) -> Result<Page, String> {
    let got = h.get(&fill_path(chain, b)).await;
    let held = match &got {
        Ok(Got::Ok { body, .. }) => body.capacity(),
        _ => 0,
    };
    flight.set(flight.get() - export::ENTRIES_PAGE_BYTES + held);
    let (mut body, more) = match got? {
        Got::Ok { body, more } => (body, more),
        got => return Ok(Page::Status(got)),
    };
    // The frames are checked in place, so the page is held once (F344).
    let mut n = 0;
    let mut len = 0;
    for row in export::frames(&body).take(fill_limit(b) as usize) {
        len += 4 + row?.len() + 32;
        n += 1;
    }
    body.truncate(len);
    if n == 0 {
        return Ok(Page::Rows { body, key: String::new(), more });
    }
    let key = entries_key(chain, b.next, Index(b.next.0 + n as u64 - 1));
    put_once(h, &key, &body).await?;
    Ok(Page::Rows { body, key, more })
}

/// Absorbs the rows `take_object` deferred for `chain` while its backfill was owed, from the vault's own `feed/`
/// objects (or their `STRIPPED` copies, whose rows of a chain not yet tracked are whole). Returns the bytes read.
async fn absorb_deferred<H: Host>(h: &H, st: &mut VaultState, chain: ChainId) -> Result<u64, String> {
    let mut read = 0;
    for key in st.deferred.remove(&chain).unwrap_or_default() {
        let body = match h.read(&key).await? {
            Some(b) => b,
            None => h
                .read(&format!("{STRIPPED}{key}"))
                .await?
                .ok_or_else(|| format!("{key}, deferred for {chain}, is gone"))?,
        };
        read += body.len() as u64;
        let o = export::decode_object(&body).map_err(|e| format!("{key}: {e}"))?;
        for (_, _, rows) in o.entries.iter().filter(|(c, ..)| *c == chain) {
            absorb(st, chain, rows, &key, h.now());
        }
    }
    Ok(read)
}

/// A GC candidate's next step at `now`: probe it, delete it, or nothing yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GcStep {
    Wait,
    Probe,
    Delete,
}

/// A candidate's delay past the install's deletion is `RESTORE_WINDOW`, or its chain's shortened window, never longer;
/// its probes come `PROBE_EVERY_MS` apart, or as much shorter as its window is (a day in 35).
pub fn gc_step(g: &Gc, now: Timestamp) -> GcStep {
    let window = window_of(g);
    let every = PROBE_EVERY_MS.saturating_mul(window) / restore_window_ms();
    match g.gone {
        Some(gone) if now.0 >= gone.0.saturating_add(window) => GcStep::Delete,
        Some(_) => GcStep::Wait,
        None if now < g.after => GcStep::Wait,
        None if g.probed.is_some_and(|p| now.0.saturating_sub(p.0) < every) => GcStep::Wait,
        None => GcStep::Probe,
    }
}

fn window_of(g: &Gc) -> u64 {
    g.window.map_or(restore_window_ms(), |w| w.min(restore_window_ms()))
}

/// Whether a probe after a candidate's window found it still gone: what a delete, which cannot be undone, waits for.
fn confirmed(g: &Gc) -> bool {
    g.gone.zip(g.probed).is_some_and(|(gone, p)| p.0 >= gone.0.saturating_add(window_of(g)))
}

/// The vault object `key` (a `feed/` object or an `entries/` page) with each entry of `rows` as a `STRIPPED_ROW` row:
/// its inline packs out, its digest and its references kept (`graftyard_git::inline::strip`). The same bytes every
/// time, so a pass that repeats an earlier one's write moves on (`put_once`).
pub fn strip_object(key: &str, body: &[u8], rows: &BTreeSet<(ChainId, Index)>) -> Result<Vec<u8>, String> {
    let cut = |chain: ChainId, index: Index, row: &mut Vec<u8>| -> Result<(), String> {
        if rows.contains(&(chain, index)) && row.first() != Some(&STRIPPED_ROW) {
            let (s, _) =
                graftyard_git::inline::strip(row).map_err(|e| format!("{key}: {chain} entry {}: {e}", index.0))?;
            *row = [&[STRIPPED_ROW][..], &s.encode()].concat();
        }
        Ok(())
    };
    if key.starts_with("feed/") {
        let mut o = export::decode_object(body)?;
        for (chain, first, rows) in &mut o.entries {
            for (n, row) in rows.iter_mut().enumerate() {
                cut(*chain, Index(first.0 + n as u64), row)?;
            }
        }
        return Ok(export::encode_object(&o));
    }
    let (chain, from) = entries_range(key).ok_or_else(|| format!("{key}: not a feed or entries key"))?;
    let mut out = Vec::new();
    for (n, mut row) in export::unframe(body)?.into_iter().enumerate() {
        cut(chain, Index(from.0 + n as u64), &mut row)?;
        export::frame(&mut out, &row);
    }
    Ok(out)
}

/// The chain and first index of an `entries/` key (`entries_key`).
pub fn entries_range(key: &str) -> Option<(ChainId, Index)> {
    let (c, range) = key.strip_prefix("entries/")?.split_once('/')?;
    Some((c.parse().ok()?, Index(range.split_once('-')?.0.parse().ok()?)))
}

/// Checks a pack's bytes as they stream: the vault puts the object (or completes its upload) only if `done` holds.
/// Its hash state is kept between passes (`copy::ShaMid`), so a resumed copy hashes only what it reads.
pub struct PackCheck {
    want: Digest,
    bytes: u64,
    seen: u64,
    sha: copy::Sha,
}

impl PackCheck {
    pub fn new(want: Digest, bytes: u64) -> PackCheck {
        PackCheck { want, bytes, seen: 0, sha: copy::Sha::default() }
    }
    pub fn resume(want: Digest, bytes: u64, mid: &copy::ShaMid) -> PackCheck {
        PackCheck { want, bytes, seen: mid.len, sha: copy::Sha::resume(mid) }
    }
    pub fn mid(&self) -> copy::ShaMid {
        self.sha.mid()
    }
    pub fn seen(&self) -> u64 {
        self.seen
    }
    pub fn bytes(&self) -> u64 {
        self.bytes
    }
    /// False once more bytes came than the entry names, so the copy can stop early.
    pub fn push(&mut self, chunk: &[u8]) -> bool {
        self.seen += chunk.len() as u64;
        self.sha.update(chunk);
        self.seen <= self.bytes
    }
    pub fn done(self) -> Result<(), String> {
        let got = Digest(self.sha.finalize());
        if self.seen != self.bytes {
            return Err(format!("{} bytes where the entry names {}", self.seen, self.bytes));
        }
        if got != self.want {
            return Err(format!("SHA-256 {} where the entry names {}", got.hex(), self.want.hex()));
        }
        Ok(())
    }
}

/// Whether `key` is a snapshot of `chain`, as the vault stores only those from a snapshot copy.
pub fn snapshot_of(key: &str, chain: ChainId) -> bool {
    matches!(key.parse::<R2Key>(), Ok(R2Key::Snapshot { chain: c, .. }) if c == chain)
}

fn refused(what: &str, status: u16) -> String {
    match status {
        401 => format!("{what}: 401, the export token is refused (revoked, expired, or not this install's)"),
        s => format!("{what}: {s}"),
    }
}

/// One pass: the feed, then entries the feed never carried, then owed copies, then GC. The state is written after
/// each feed page and at the end, compare-and-swap; a pass that loses the swap stops. A pass alone, which takes the
/// state's lease and frees it at its end (`pass_until`).
pub async fn pass<H: Host>(h: &H) -> Result<(Report, VaultState), String> {
    let now = h.now();
    pass_until(h, &Hold::once(now), Timestamp(now.0 + PASS_BUDGET_MS)).await
}

/// `pass`, for the invocation `hold`, starting no copy or backfill page at or after `deadline`, and stopping a copy at
/// its first part boundary after it (F242). The pass first takes `state/vault`'s lease for the invocation unless it
/// holds it already; a live lease another invocation holds ends the pass at once with nothing written
/// (`Report::leased`). Its final write keeps the lease while the invocation has another pass to start
/// (`Report::next`) and frees it otherwise; a pass that fails frees it (`decisions/DECISIONS.md`, "`vault-lease`").
pub async fn pass_until<H: Host>(h: &H, hold: &Hold, deadline: Timestamp) -> Result<(Report, VaultState), String> {
    let out = held_pass(h, hold, deadline).await;
    if out.is_err() {
        release(h, hold.holder).await;
    }
    out
}

async fn held_pass<H: Host>(h: &H, hold: &Hold, deadline: Timestamp) -> Result<(Report, VaultState), String> {
    let now = h.now();
    let mut mark = now.0;
    let (mut st, mut etag) = match h.state(STATE_KEY).await? {
        Some((b, e)) => (VaultState::decode(&b)?, Some(e)),
        None => (VaultState::default(), None),
    };
    let mut r = Report::default();
    // The lease: a live one another invocation holds ends the pass before it writes anything.
    if st.lease.is_none_or(|l| l.holder != hold.holder) {
        if st.lease.is_some_and(|l| now < l.until) {
            r.leased = true;
            return Ok((r, st));
        }
        st.lease = Some(Lease { holder: hold.holder, until: Timestamp(hold.start.0.saturating_add(LEASE_MS)) });
        match h.put_state(STATE_KEY, &st.encode(), etag.as_deref()).await? {
            Some(e) => etag = Some(e),
            None => {
                r.lost = true;
                return Ok((r, st));
            }
        }
    }
    r.steps[0] = lap(h, &mut mark);

    // The feed, page by page from the stored position. A 410 means the position is past the feed's retention (the
    // export bucket's lifecycle), which an idle install reaches with nothing lost: the pass lists the feed again from
    // its oldest object, skips what it holds, and fills a chain whose next object skips past its cursor from the
    // entries endpoint.
    let (mut after, mut resync) = (st.feed.last, false);
    for page in 0.. {
        if page == PAGES_PER_PASS {
            r.more = true;
            r.feed_left = true;
            break;
        }
        let path = match after {
            Some(p) => format!("batches?after={}", p.text()),
            None => "batches".into(),
        };
        let (body, more) = match h.get(&path).await? {
            Got::Ok { body, more } => (body, more),
            Got::Status(410) if after.is_some() && !resync => {
                (after, resync) = (None, true);
                continue;
            }
            Got::Status(s) => return Err(refused(&path, s)),
            Got::InlineGone => return Err(refused(&path, 410)),
        };
        // F344: each object is read from the page's own bytes and dropped before the next; the page is not copied.
        if body.is_empty() {
            break;
        }
        let mut took = 0;
        for raw in export::frames(&body) {
            let raw = raw?;
            let o = export::decode_object(raw)?;
            let pos = o.batch.position();
            after = Some(pos);
            if st.feed.last.is_some_and(|l| pos <= l) {
                if resync {
                    continue;
                }
                return Err(format!("batch {} is not after {}", pos.text(), path));
            }
            // An object a second, overlapping feed round wrote again (F341): skipped, stored nowhere, and named once in
            // the pass's line; the position moves past it.
            if export::repeats(&o, &st.feed.cursors) {
                st.feed.advance(&o.batch);
                r.repeated.push(pos);
                took += 1;
                continue;
            }
            let mut cursors = st.feed.cursors.clone();
            if resync {
                for (c, first, _) in &o.entries {
                    let at = cursors.get(*c);
                    if at.0 > 0 && first.0 > at.0 + 1 {
                        st.backfill.insert(*c, Backfill { next: Index(at.0 + 1), until: Some(*first) });
                        cursors.0.insert(*c, Index(first.0 - 1));
                    }
                }
            }
            export::check_object(&o, &cursors).map_err(|e| format!("feed {}: {e}", pos.text()))?;
            put_once(h, &feed_key(pos), raw).await?;
            take_object(&mut st, &o, now);
            r.objects += 1;
            took += 1;
        }
        if took > 0 {
            match h.put_state(STATE_KEY, &st.encode(), etag.as_deref()).await? {
                Some(e) => etag = Some(e),
                None => {
                    r.lost = true;
                    return Ok((r, st));
                }
            }
        }
        if !more {
            break;
        }
    }
    r.lag_ms = st.feed.last.map(|p| now.0.saturating_sub(p.minute * 60_000));
    r.steps[1] = lap(h, &mut mark);

    // F342: the install's chain list, at start and daily after, a slot a page, once the pass read the feed to its end;
    // a walk that runs out of pages or budget goes on at the next pass. Each listed chain the feed has not carried
    // since the vault started owes an open fill: from entry 1, or from where its last one stopped, so a chain the feed
    // carried before the vault started, or never, still reaches the vault, and a fill a lagging member stopped short
    // reads on the next day.
    let (walk_before, walked_before) = (st.walk, st.walked);
    if !r.feed_left && st.walk.is_none() && st.walked.is_none_or(|w| now.0.saturating_sub(w.0) >= WALK_EVERY_MS) {
        (st.walk, st.walked) = (Some(0), Some(now));
    }
    let mut pages = 0;
    while let Some(slot) = st.walk.filter(|_| !r.feed_left) {
        if pages == WALK_PER_PASS || h.now() >= deadline {
            r.more = true;
            break;
        }
        pages += 1;
        let path = format!("chains?slot={slot}");
        let more = match h.get(&path).await? {
            Got::Ok { body, more } => {
                for raw in export::unframe(&body)? {
                    let c = std::str::from_utf8(&raw).ok().and_then(|c| c.parse::<ChainId>().ok());
                    let c = c.ok_or_else(|| format!("{path}: a chain that does not parse"))?;
                    if st.feed.cursors.get(c) == Index(0) && !st.backfill.contains_key(&c) {
                        let next = st.listed.remove(&c).unwrap_or(Index(1));
                        st.backfill.insert(c, Backfill { next, until: None });
                        r.walked += 1;
                    }
                }
                more
            }
            Got::Status(401) => return Err(refused(&path, 401)),
            // An edge from before F342 serves no chain list: walked again the next day.
            Got::Status(404) => false,
            // Read again on the next pass.
            Got::Status(_) | Got::InlineGone => {
                r.more = true;
                break;
            }
        };
        st.walk = more.then_some(slot + 1);
    }

    // Entries archived before the feed carried their chain, up to `FILL_PARALLEL` pages in flight, a chain's next page
    // ahead of other chains, until `FILL_PAGES_PER_PASS` pages or the budget. The copies run in their own invocation,
    // so the backfill keeps the whole budget (`decisions/DECISIONS.md`, "`vault-copy-cron`", which ends F340's share).
    // A fill closed at a feed carry (`until: Some`) goes first: the chain's feed rows wait for it (`deferred`), where an
    // open walk fill holds nothing back. vault9's row chain waited behind about 3,600 walk fills, about 17 hours.
    let mut fills: Vec<(ChainId, Backfill)> = st.backfill.iter().map(|(c, b)| (*c, b.clone())).collect();
    fills.sort_by_key(|(c, b)| (b.until.is_none(), fill_rank(*c)));
    let mut queue = VecDeque::from(fills);
    let flight = std::cell::Cell::new(0usize);
    let mut running = FuturesUnordered::new();
    let mut pages = 0;
    loop {
        while running.len() < FILL_PARALLEL
            && !queue.is_empty()
            && flight.get() + export::ENTRIES_PAGE_BYTES <= FLIGHT_BYTES
        {
            if pages == FILL_PAGES_PER_PASS || h.now() >= deadline {
                r.more = true;
                queue.clear();
                break;
            }
            pages += 1;
            let (chain, b) = queue.pop_front().expect("not empty");
            flight.set(flight.get() + export::ENTRIES_PAGE_BYTES);
            let flight = &flight;
            running.push(async move {
                let got = fill_page(h, chain, &b, flight).await;
                (chain, b, got)
            });
        }
        let Some((chain, b, got)) = running.next().await else { break };
        let got = got?;
        if let Page::Rows { body, .. } = &got {
            flight.set(flight.get() - body.capacity());
        }
        match got {
            Page::Rows { body, .. } if body.is_empty() => {
                // An open fill at its chain's commit: done until the feed carries the chain.
                if b.until.is_none() {
                    st.backfill.remove(&chain);
                    st.listed.insert(chain, b.next);
                    r.backfilled_to += 1;
                }
            }
            Page::Rows { body, key, more } => {
                let rows = export::frames(&body).collect::<Result<Vec<&[u8]>, String>>()?;
                absorb(&mut st, chain, &rows, &key, now);
                r.backfilled += rows.len();
                r.stripped_in += rows.iter().filter(|r| r.first() == Some(&STRIPPED_ROW)).count();
                let next = Index(b.next.0 + rows.len() as u64);
                match b.until {
                    Some(u) if next >= u => {
                        st.backfill.remove(&chain);
                        absorb_deferred(h, &mut st, chain).await?;
                    }
                    // An open fill read to the commit its member served: the rest is the feed's.
                    None if !more => {
                        st.backfill.remove(&chain);
                        st.listed.insert(chain, next);
                        r.backfilled_to += 1;
                    }
                    until => {
                        let b = Backfill { next, until };
                        st.backfill.insert(chain, b.clone());
                        queue.push_front((chain, b));
                        r.more = true;
                    }
                }
            }
            // An entry whose inline packs GC deleted, from an edge that serves no `stripped=1`: never an archived range,
            // so the backfill stays owed and the chain's GC state below the carry is never dropped (F339).
            Page::Status(Got::InlineGone) => {
                r.gone_pages += 1;
                r.more = true;
            }
            // Archived and dropped before the vault reached them: the newest snapshot below the carry stands in.
            // Its GC state below the carry is then unknown: its later rows are absorbed without it, so its inline
            // entries are kept whole.
            Page::Status(Got::Status(410)) => {
                st.backfill.remove(&chain);
                st.copies.insert(Copy::Snapshot { chain, at: b.until.map_or(Index(u64::MAX), |u| Index(u.0 - 1)) });
                absorb_deferred(h, &mut st, chain).await?;
                // An open fill's chain: its newest snapshot stands in, and the feed's first carry fills from here.
                if b.until.is_none() {
                    st.listed.insert(chain, b.next);
                }
            }
            Page::Status(Got::Status(401)) => return Err(refused(&fill_path(chain, &b), 401)),
            // An open fill's chain with no group any more (a purged repository): nothing is owed.
            Page::Status(Got::Status(404)) if b.until.is_none() => {
                st.backfill.remove(&chain);
            }
            // Retried on the next pass.
            Page::Status(_) => r.more = true,
        }
    }

    r.steps[2] = lap(h, &mut mark);

    // Copies the copy invocation finished, as `state/copy` names them, leave the owed set; those it found gone or
    // corrupt count as missed (`decisions/DECISIONS.md`, "`vault-copy-cron`"). Read without its lease: a whole object.
    let cs = match h.state(COPY_STATE_KEY).await? {
        Some((b, _)) => CopyState::decode(&b)?,
        None => CopyState::default(),
    };
    for c in &cs.done {
        r.trimmed += usize::from(st.copies.remove(c));
    }
    for c in &cs.missed {
        if st.copies.remove(c) {
            r.trimmed += 1;
            st.missed += 1;
        }
    }
    r.steps[3] = lap(h, &mut mark);

    // GC: deleted repositories past retention join the candidates; each is probed, then deleted RESTORE_WINDOW after
    // the install first answered 404.
    let due: Vec<(ChainId, Timestamp)> = st.deleted.iter().filter(|(_, t)| now >= **t).map(|(c, t)| (*c, *t)).collect();
    for (chain, until) in due {
        let (ChainId::Repo(repo) | ChainId::RepoMeta(repo)) = chain else { continue };
        // A deleted fork's packs are its network's, which other members may still use: left for now (AM3-WP2a slice
        // 2 settles a network's purge).
        if !st.networks.contains_key(&repo) {
            for key in h.list(&R2Key::pack_prefix(NetworkId::of_root(repo))).await? {
                if key.ends_with(".pack") {
                    st.gc.entry(key).or_insert(Gc { after: until, probed: None, gone: None, window: None });
                }
            }
        }
        st.deleted.remove(&chain);
    }
    // F232: the packs a chain's first guarded GC run replaced from before its `Start`, by their ids' time.
    let older: Vec<(ChainId, (Timestamp, Timestamp))> = st.older.iter().map(|(c, t)| (*c, *t)).collect();
    for (chain, (start, after)) in older {
        let network = st.network_of(chain).expect("a repository chain");
        // A network with forks holds other chains' packs, which this run did not replace: left, as before F232.
        let forked = st.networks.values().any(|n| *n == network);
        for key in if forked { Vec::new() } else { h.list(&R2Key::pack_prefix(network)).await? } {
            if let Ok(R2Key::Pack { id, .. }) = key.parse::<R2Key>()
                && id.time() < start
            {
                st.candidate(chain, network, id, after);
            }
        }
        st.older.remove(&chain);
    }
    let candidates: Vec<(String, Gc)> = st.gc.iter().map(|(k, g)| (k.clone(), g.clone())).collect();
    for (key, g) in candidates {
        let step = gc_step(&g, now);
        if step == GcStep::Wait {
            continue;
        }
        if r.probes == PROBES_PER_PASS {
            r.more = true;
            continue;
        }
        let Ok(R2Key::Pack { network, id }) = key.parse::<R2Key>() else {
            st.gc.remove(&key);
            continue;
        };
        // A delete is probed again first: it cannot be undone, so the install must still answer 404 for the pack.
        r.probes += 1;
        match (h.pack_status(network, id).await?, step) {
            (401, _) => return Err(refused(&key, 401)),
            (404, GcStep::Delete) => {
                if h.delete(&key).await? {
                    st.gc.remove(&key);
                    r.deleted += 1;
                }
            }
            (404, _) => {
                st.gc.insert(key, Gc { probed: Some(now), gone: Some(now), ..g });
            }
            // Served again, or a 410 (marked and in no bucket: a loss at the install, not a GC) or a 5xx: the clock
            // starts over at the next 404.
            _ => {
                st.gc.insert(key, Gc { probed: Some(now), gone: None, ..g });
            }
        }
    }

    r.steps[4] = lap(h, &mut mark);

    // F230: an object whose collected inline entries are all gone at the install a window ago is written again under
    // `STRIPPED`, then deleted. Each entry is probed as a pack is, and once more before the object is written.
    let tracked: BTreeSet<&String> = st.inlined.values().flatten().map(|(_, k)| k).collect();
    let ready: Vec<String> = st
        .strip
        .iter()
        .filter(|(k, es)| !tracked.contains(k) && es.iter().all(|(.., g)| gc_step(g, now) == GcStep::Delete))
        .map(|(k, _)| k.clone())
        .collect();
    let probing: Vec<(String, usize)> =
        st.strip.iter().flat_map(|(k, es)| es.iter().enumerate().map(move |(n, _)| (k.clone(), n))).collect();
    for (key, n) in probing {
        let (chain, index, g) = st.strip[&key][n].clone();
        let step = gc_step(&g, now);
        if step == GcStep::Wait || (step == GcStep::Delete && (!ready.contains(&key) || confirmed(&g))) {
            continue;
        }
        if r.probes == PROBES_PER_PASS {
            r.more = true;
            break;
        }
        r.probes += 1;
        let g = match h.inline_status(chain, index).await? {
            (401, _) => return Err(refused(&format!("{chain} entry {}", index.0), 401)),
            (410, true) => Gc { probed: Some(now), gone: g.gone.or(Some(now)), ..g },
            // Served whole again, another 410 (a loss at the install, not a GC) or a 5xx: the clock starts over.
            _ => Gc { probed: Some(now), gone: None, ..g },
        };
        st.strip.get_mut(&key).expect("listed")[n].2 = g;
    }
    // F345: and only while the vault holds a snapshot of each chain past the last entry it strips, from which a restore
    // starts the chain (`restore::plan`). Without one the object stays whole: a snapshot copy still owed is waited for,
    // and a chain with none owed (every copy past the entry missed) is alarmed.
    let mut held: BTreeMap<ChainId, Option<Index>> = BTreeMap::new();
    let mut rewrote = false;
    for key in ready {
        if !st.strip[&key].iter().all(|(.., g)| confirmed(g)) {
            continue;
        }
        let rows: BTreeSet<(ChainId, Index)> = st.strip[&key].iter().map(|(c, i, _)| (*c, *i)).collect();
        let mut last: BTreeMap<ChainId, Index> = BTreeMap::new();
        for (c, i) in &rows {
            last.insert(*c, (*i).max(last.get(c).copied().unwrap_or(Index(0))));
        }
        let mut short = Vec::new();
        for (chain, k) in last {
            if let std::collections::btree_map::Entry::Vacant(e) = held.entry(chain) {
                let keys: Vec<R2Key> =
                    h.list(&format!("snapshot/{chain}/")).await?.iter().filter_map(|k| k.parse().ok()).collect();
                let top = export::snapshot_at(&keys, chain, Index(u64::MAX)).map(|ks| match ks[0] {
                    R2Key::Snapshot { to, .. } => to,
                    _ => unreachable!("snapshot_at returns snapshots"),
                });
                e.insert(top);
            }
            if held[&chain].is_none_or(|to| to < k) {
                short.push(chain);
            }
        }
        if !short.is_empty() {
            r.held_whole += 1;
            let owed = |c: ChainId| st.copies.iter().any(|x| matches!(x, Copy::Snapshot { chain, .. } if *chain == c));
            r.no_snapshot += short.into_iter().filter(|c| !owed(*c)).count();
            continue;
        }
        // A stripped copy is written once: while a lock refuses the original's delete, a later pass only tries the
        // delete again, where it read, stripped and hashed the whole object each time (vault9: 73 objects, 585 MB).
        if !st.rewritten.contains(&key) {
            if let Some(body) = h.read(&key).await? {
                put_once(h, &format!("{STRIPPED}{key}"), &strip_object(&key, &body, &rows)?).await?;
            }
            st.rewritten.insert(key.clone());
            rewrote = true;
        }
        if h.delete(&key).await? {
            st.strip.remove(&key);
            st.rewritten.remove(&key);
            r.stripped += 1;
        }
    }

    // F406: the purges' brake, probes and erasures, then compaction while the pass has budget and read the feed to its
    // end (`purge`).
    let purged = purge::step(h, &mut st, &mut r, now).await?;
    let compacted = !r.feed_left && h.now() < deadline && purge::compact(h, &mut st, &mut etag, &mut r, now).await?;

    r.steps[5] = lap(h, &mut mark);

    // The invocation's next pass, timed by the longest pass so far, this one's included; with none, the final write
    // frees the lease, so it writes even when nothing else moved.
    let longest = hold.longest.max(h.now().0.saturating_sub(now.0));
    r.next = next_pass(&Hold { longest, ..*hold }, h.now(), deadline, r.more);
    st.lease = r.next.map(|_| Lease { holder: hold.holder, until: Timestamp(h.now().0.saturating_add(LEASE_MS)) });
    if (r.backfilled + r.trimmed + r.probes + r.deleted + r.stripped > 0
        || r.walked + r.backfilled_to > 0
        || (st.walk, st.walked) != (walk_before, walked_before)
        || rewrote
        || purged
        || compacted
        || r.next.is_none())
        && h.put_state(STATE_KEY, &st.encode(), etag.as_deref()).await?.is_none()
    {
        r.lost = true;
    }
    r.steps[6] = lap(h, &mut mark);
    Ok((r, st))
}

/// One copy pass alone, which takes `state/copy`'s lease and frees it at its end (`copies_until`).
pub async fn copies<H: Host>(h: &H) -> Result<(Report, CopyState), String> {
    let now = h.now();
    copies_until(h, &Hold::once(now), Timestamp(now.0 + COPY_BUDGET_MS)).await
}

/// The copy invocation's pass (`decisions/DECISIONS.md`, "`vault-copy-cron`"): it takes `state/copy`'s lease for
/// `hold` (a live lease another invocation holds ends it with nothing written, `Report::leased`), reads `state/vault`
/// whole and without its lease, and starts the copies it owes and this invocation has not finished until `deadline`,
/// stopping a copy at its first part boundary after it (F242). Its one write to `state/copy` records what it finished
/// and frees the lease; a pass that fails frees it too. It never writes `state/vault`.
pub async fn copies_until<H: Host>(h: &H, hold: &Hold, deadline: Timestamp) -> Result<(Report, CopyState), String> {
    let out = held_copies(h, hold, deadline).await;
    if out.is_err() {
        release_copies(h, hold.holder).await;
    }
    out
}

/// `release` for `state/copy`.
async fn release_copies<H: Host>(h: &H, holder: u64) {
    let Ok(Some((b, etag))) = h.state(COPY_STATE_KEY).await else { return };
    let Ok(mut cs) = CopyState::decode(&b) else { return };
    if cs.lease.is_some_and(|l| l.holder == holder) {
        cs.lease = None;
        let _ = h.put_state(COPY_STATE_KEY, &cs.encode(), Some(&etag)).await;
    }
}

async fn held_copies<H: Host>(h: &H, hold: &Hold, deadline: Timestamp) -> Result<(Report, CopyState), String> {
    let now = h.now();
    let mut mark = now.0;
    let (mut cs, mut etag) = match h.state(COPY_STATE_KEY).await? {
        Some((b, e)) => (CopyState::decode(&b)?, Some(e)),
        None => (CopyState::default(), None),
    };
    let mut r = Report { copy: true, ..Report::default() };
    if cs.lease.is_none_or(|l| l.holder != hold.holder) {
        if cs.lease.is_some_and(|l| now < l.until) {
            r.leased = true;
            return Ok((r, cs));
        }
        cs.lease = Some(Lease { holder: hold.holder, until: Timestamp(hold.start.0.saturating_add(LEASE_MS)) });
        match h.put_state(COPY_STATE_KEY, &cs.encode(), etag.as_deref()).await? {
            Some(e) => etag = Some(e),
            None => {
                r.lost = true;
                return Ok((r, cs));
            }
        }
    }
    // The feed invocation's state as last written: a whole object, never torn. What it no longer owes, its feed pass
    // removed after reading `done` and `missed`, so those leave them; a copy it still owes stays finished here until
    // then and is not offered again.
    let st = match h.state(STATE_KEY).await? {
        Some((b, _)) => VaultState::decode(&b)?,
        None => VaultState::default(),
    };
    cs.done.retain(|c| st.copies.contains(c));
    cs.missed.retain(|c| st.copies.contains(c));
    r.steps[0] = lap(h, &mut mark);

    // Owed copies, a turn at a time: those `state/vault` owes and this invocation has not finished. A backfilled
    // repository chain whose index 1 is not read yet may be a fork whose `Genesis` moves the packs it put under its own
    // id to its network: those wait for it, as they wait in the feed's state this pass read.
    let skipped_before = std::mem::take(&mut cs.skipped);
    let unread: BTreeSet<NetworkId> = st
        .backfill
        .iter()
        .filter_map(|(c, b)| match c {
            ChainId::Repo(r) if b.next == Index(1) => Some(NetworkId::of_root(*r)),
            _ => None,
        })
        .collect();
    let owed: BTreeSet<&Copy> = st.copies.iter().filter(|c| !cs.done.contains(*c) && !cs.missed.contains(*c)).collect();
    let ready =
        || owed.iter().copied().filter(|c| !matches!(c, Copy::Pack { network, .. } if unread.contains(network)));
    // `vault-snapshot-turns`: snapshots and packs each go round their own turns, snapshots first in the queue.
    let snap = |c: &Copy| matches!(c, Copy::Snapshot { .. });
    let mut owed_snaps = in_turns(ready().filter(|c| snap(c)), cs.snap_turn, COPIES_PER_PASS);
    let mut owed_packs = in_turns(ready().filter(|c| !snap(c)), cs.copy_turn, COPIES_PER_PASS);
    let ready_n = ready().count();
    let taken = owed_snaps.len() + owed_packs.len();
    r.more |= taken < ready_n;
    r.held = owed.len() - ready_n;
    // The invocation's own budget: no feed or fill shares it (`decisions/DECISIONS.md`, "`vault-copy-cron`").
    let copy_until = deadline;
    r.copy_budget_ms = copy_until.0.saturating_sub(h.now().0);
    r.copy_stop = match (taken == 0, taken < ready_n) {
        (true, _) => CopyStop::None,
        (false, true) => CopyStop::Turns,
        (false, false) => CopyStop::Done,
    };
    // The copies a pass stopped go first, ahead of the turns; one no longer owed is dropped with its upload.
    // Each new copy carries its place in its own turns (`in_turns`), a resumed one none.
    let mut queue: VecDeque<(Option<usize>, Copy, Option<Copying>)> = VecDeque::new();
    for p in std::mem::take(&mut cs.copying) {
        if owed.contains(&p.copy) {
            owed_snaps.retain(|c| *c != p.copy);
            owed_packs.retain(|c| *c != p.copy);
            queue.push_back((None, p.copy.clone(), Some(p)));
        } else if let Some(u) = &p.upload {
            h.up_abort(&p.key, u).await;
        }
    }
    // `vault-snapshot-bursts`: then the next copy of each turn the last pass passed over, in its order and out of the
    // rotation, so it doesn't move the rotation; one that still can't start is passed over again. One scan of the
    // owed copies finds them all: the same copy `in_turns` takes for its turn.
    let carried: BTreeSet<Turn> =
        skipped_before.iter().filter(|t| !queue.iter().any(|(_, c, _)| c.turn() == **t)).copied().collect();
    let mut next_of: BTreeMap<Turn, &Copy> = BTreeMap::new();
    if !carried.is_empty() {
        for c in ready().filter(|c| carried.contains(&c.turn())) {
            next_of.entry(c.turn()).or_insert(c);
        }
    }
    for t in &skipped_before {
        if let Some(c) = next_of.remove(t).cloned() {
            owed_snaps.retain(|o| *o != c);
            owed_packs.retain(|o| *o != c);
            queue.push_back((None, c, None));
        }
    }
    queue.extend(owed_snaps.into_iter().enumerate().map(|(n, c)| (Some(n), c, None)));
    queue.extend(owed_packs.into_iter().enumerate().map(|(n, c)| (Some(n), c, None)));
    // Up to `COPY_PARALLEL` at once, a new one started as each ends, until the deadline. A copy still going then
    // stops at its next part boundary, and every one that stopped is kept to resume. After a failure none starts and
    // those in flight end first, so what they did is kept with the failure.
    // `vault-snapshot-slots`: the next to start is the first in the queue that may start now. While a pack waits, at
    // most `SNAPSHOT_SLOTS` snapshots run at once, and a pack starts past a snapshot that may not, so a snapshot backlog
    // never holds the pack turns behind it; with no pack left, snapshots take every slot the flight allows. While a
    // snapshot waits and none runs, packs leave it one slot and one part of the flight, so a pass's packs never hold
    // the snapshots back either. `vault-snapshot-big`: while a snapshot waits that is not a resumed copy of more than
    // one part (`big`), a second such copy doesn't start, so two large snapshots never hold both slots against it.
    // `vault-snapshot-bursts`: a snapshot copy that is not `big` may start as a third, `SMALL_SNAPSHOT_SLOTS`.
    let mut running = FuturesUnordered::new();
    let mut failed: Option<String> = None;
    let held = |c: &Copy| match c {
        Copy::Pack { bytes, .. } => (*bytes).min(h.part_bytes() as u64) as usize,
        Copy::Snapshot { .. } => h.part_bytes(),
    };
    let big = |slot: &Option<Copying>| slot.as_ref().is_some_and(|p| p.len > h.part_bytes() as u64);
    let (mut flight, mut snaps, mut bigs, mut furthest) = (0, 0, 0, [None; 2]);
    let flight_cap = FLIGHT_PARTS * h.part_bytes();
    // Each new copy a started one passed over, and why: 0 for flight, 1 for a slot rule.
    let mut passed: BTreeMap<Turn, usize> = BTreeMap::new();
    loop {
        while running.len() < COPY_PARALLEL && failed.is_none() && !queue.is_empty() {
            let waiting = snaps == 0 && queue.iter().any(|(_, c, _)| snap(c));
            let packs = queue.iter().any(|(_, c, _)| !snap(c));
            let small = queue.iter().any(|(_, c, s)| snap(c) && !big(s));
            // `SNAPSHOT_SHARE`: packs leave that many of the pass's starts to the snapshots still queued.
            let snaps_queued = queue.iter().filter(|(_, c, _)| snap(c)).count();
            let may = |c: &Copy, slot: &Option<Copying>| match c {
                // A third small snapshot leaves the packs a part of the flight.
                Copy::Snapshot { .. } => {
                    (snaps < if big(slot) { SNAPSHOT_SLOTS } else { SMALL_SNAPSHOT_SLOTS } || !packs)
                        && !(big(slot) && bigs > 0 && small)
                        && flight + held(c) + if packs && snaps >= SNAPSHOT_SLOTS { h.part_bytes() } else { 0 }
                            <= flight_cap
                }
                Copy::Pack { .. } if waiting => {
                    running.len() + 1 < COPY_PARALLEL && flight + held(c) + h.part_bytes() <= flight_cap
                }
                Copy::Pack { .. } => flight + held(c) <= flight_cap,
            } && (snap(c) || r.tried_packs + SNAPSHOT_SHARE.min(snaps_queued) < COPIES_PER_PASS);
            let Some(next) = queue.iter().position(|(_, c, s)| may(c, s)) else { break };
            // A copy of its own rotation starting behind a new one moves the rotation past it: why that one can't
            // start, the flight or else a slot rule (`SNAPSHOT_SHARE` included).
            let (at_next, c_next, _) = &queue[next];
            if at_next.is_some() {
                for (_, c, _) in queue.iter().take(next).filter(|(_, c, s)| s.is_none() && snap(c) == snap(c_next)) {
                    passed.insert(c.turn(), usize::from(flight + held(c) <= flight_cap));
                }
            }
            if h.now() >= copy_until {
                r.more = true;
                r.copy_stop = CopyStop::Budget;
                break;
            }
            // The subrequest bound counts what a pass starts, resumed copies too.
            if r.tried >= COPIES_PER_PASS {
                r.more = true;
                r.copy_stop = CopyStop::Turns;
                break;
            }
            let (at, c, mut slot) = queue.remove(next).expect("a position in the queue");
            let large = big(&slot);
            flight += held(&c);
            snaps += usize::from(snap(&c));
            bigs += usize::from(large);
            r.tried += 1;
            r.tried_packs += usize::from(matches!(c, Copy::Pack { .. }));
            // The next pass starts each rotation after the furthest new turn of it started: a resumed copy, or one that
            // started behind another the pass skipped, never moves it back.
            let kind = usize::from(snap(&c));
            if at > furthest[kind] {
                furthest[kind] = at;
                *[&mut cs.copy_turn, &mut cs.snap_turn][kind] = Some(c.turn());
            }
            running.push(async move {
                let got = copy::copy(h, &mut slot, &c, copy_until).await;
                (c, slot, got, large)
            });
        }
        let Some((c, slot, got, large)) = running.next().await else { break };
        flight -= held(&c);
        snaps -= usize::from(snap(&c));
        bigs -= usize::from(large);
        // A failed copy still moves `copying`: an upload it aborted must not be resumed, and one it read on must
        // resume from its new parts.
        cs.copying.extend(slot);
        match got {
            Err(e) => {
                failed.get_or_insert(e);
            }
            Ok(Copied::Stored) if matches!(c, Copy::Pack { .. }) => {
                r.packs += 1;
                cs.done.insert(c);
            }
            Ok(Copied::Stored) => {
                r.snapshots += 1;
                cs.done.insert(c);
            }
            Ok(Copied::Exists) => {
                r.existed += 1;
                cs.done.insert(c);
            }
            // The install no longer serves it, or served bytes that fail the entry's checksum: alarmed once the feed
            // invocation removes it (`VaultState::missed`), not retried.
            Ok(Copied::Status(404 | 410) | Copied::Corrupt(_)) => {
                r.missed += 1;
                cs.missed.insert(c);
            }
            Ok(Copied::Status(401)) => {
                failed.get_or_insert(refused(&format!("{c:?}"), 401));
            }
            // A 5xx: kept owed for the next pass. Or stopped at a part boundary, for the next pass to resume.
            Ok(Copied::Status(_) | Copied::Suspended) => r.more = true,
        }
    }
    // A stopped copy the deadline or a slot rule left unstarted stays stopped, ahead of those that ran, so the next
    // pass resumes it first (`vault-snapshot-turns`): otherwise the copy that ran first runs first again.
    // `vault-snapshot-bursts`: a new copy left unstarted that a started one passed over is carried to the next pass,
    // and so is one carried here that still didn't start.
    let mut waited = Vec::new();
    for (at, c, slot) in queue {
        match (slot, passed.get(&c.turn())) {
            (Some(p), _) => waited.push(p),
            (None, why) => {
                r.skips[why.copied().unwrap_or(2)] += 1;
                if (why.is_some() || at.is_none())
                    && cs.skipped.len() < COPIES_PER_PASS
                    && !cs.skipped.contains(&c.turn())
                {
                    cs.skipped.push(c.turn());
                }
            }
        }
    }
    cs.copying.splice(0..0, waited);
    r.steps[1] = lap(h, &mut mark);
    // The final write frees the lease, so it is made whatever moved; a failed pass's too, best effort, since an upload
    // it aborted must not be resumed and one it read on must resume from its new parts.
    cs.lease = None;
    let wrote = h.put_state(COPY_STATE_KEY, &cs.encode(), etag.as_deref()).await;
    if let Some(e) = failed {
        return Err(e);
    }
    r.lost = wrote?.is_none();
    r.steps[2] = lap(h, &mut mark);
    r.owed = owed.len();
    Ok((r, cs))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// vault8 ran passes until 133 s into an invocation; a pass now starts only if one as long as the longest so far
    /// ends by `INVOCATION_MS`, so the invocation ends inside the cron's minute.
    #[test]
    fn an_invocation_starts_no_pass_that_would_end_past_its_minute() {
        let start = Timestamp(1_000_000);
        let at = |ms: u64| Timestamp(start.0 + ms);
        let hold = |longest| Hold { holder: 1, start, longest };
        let deadline = at(PASS_BUDGET_MS);
        // More work inside the budget: at once, whatever the last pass took, while one as long still fits.
        assert_eq!(next_pass(&hold(1_000), at(10_000), deadline, true), Some(at(10_000)));
        assert_eq!(next_pass(&hold(36_000), at(19_000), deadline, true), Some(at(19_000)));
        assert_eq!(next_pass(&hold(37_000), at(19_000), deadline, true), None, "19 + 37 s is past 55 s");
        // More work past the budget: the next invocation.
        assert_eq!(next_pass(&hold(1_000), at(20_000), deadline, true), None);
        // Nothing left: a poll after `POLL_EVERY_MS` while it still polls and a pass as long fits.
        assert_eq!(next_pass(&hold(1_000), at(30_000), deadline, false), Some(at(40_000)));
        assert_eq!(next_pass(&hold(15_000), at(30_000), deadline, false), Some(at(40_000)));
        assert_eq!(next_pass(&hold(16_000), at(30_000), deadline, false), None, "40 + 16 s is past 55 s");
        assert_eq!(next_pass(&hold(1_000), at(35_000), deadline, false), Some(at(45_000)));
        assert_eq!(next_pass(&hold(1_000), at(36_000), deadline, false), None, "46 s is past `POLL_FOR_MS`");
    }

    #[test]
    fn pack_check_needs_the_entry_s_length_and_digest() {
        let body = b"PACK some bytes".to_vec();
        let sum = Digest(Sha256::digest(&body).into());
        let mut ok = PackCheck::new(sum, body.len() as u64);
        for c in body.chunks(4) {
            assert!(ok.push(c));
        }
        ok.done().unwrap();
        let mut short = PackCheck::new(sum, body.len() as u64 + 1);
        short.push(&body);
        assert!(short.done().unwrap_err().contains("bytes"));
        let mut long = PackCheck::new(sum, body.len() as u64 - 1);
        assert!(!long.push(&body));
        let mut other = PackCheck::new(Digest([1; 32]), body.len() as u64);
        other.push(&body);
        assert!(other.done().unwrap_err().contains("SHA-256"));
    }

    /// Probed from `after`, at most daily; deleted only `RESTORE_WINDOW` after the first 404, never before.
    #[test]
    fn gc_deletes_only_a_restore_window_after_the_install_did() {
        let day = 86_400_000;
        let g = Gc { after: Timestamp(10 * day), probed: None, gone: None, window: None };
        assert_eq!(gc_step(&g, Timestamp(10 * day - 1)), GcStep::Wait);
        assert_eq!(gc_step(&g, Timestamp(10 * day)), GcStep::Probe);
        let probed = Gc { probed: Some(Timestamp(10 * day)), ..g.clone() };
        assert_eq!(gc_step(&probed, Timestamp(11 * day - 1)), GcStep::Wait);
        assert_eq!(gc_step(&probed, Timestamp(11 * day)), GcStep::Probe);
        let gone = Gc { gone: Some(Timestamp(12 * day)), ..probed };
        assert_eq!(gc_step(&gone, Timestamp(12 * day + restore_window_ms() - 1)), GcStep::Wait);
        assert_eq!(gc_step(&gone, Timestamp(12 * day + restore_window_ms())), GcStep::Delete);
    }

    #[test]
    fn every_kept_key_is_under_a_locked_prefix_and_the_state_is_not() {
        let p = FeedPosition { minute: 29_891_520, seq: 3 };
        let keys = [
            feed_key(p),
            entries_key(ChainId::Release, Index(1), Index(9)),
            pack_key(NetworkId(graftyard_types::DbId(7)), PackId(graftyard_types::Ulid(5))),
            R2Key::Snapshot {
                chain: ChainId::Ids,
                tier: graftyard_types::Tier::Core,
                from: Index(0),
                to: Index(4),
                digest: Digest([2; 32]),
            }
            .to_string(),
        ];
        for k in &keys {
            assert_eq!(LOCKED.iter().filter(|l| k.starts_with(*l)).count(), 1, "{k}");
        }
        assert!(!LOCKED.iter().any(|l| STATE_KEY.starts_with(l) || STATUS_KEY.starts_with(l)));
        assert_eq!(LOCK_DAYS * 86_400_000, restore_window_ms(), "the lock is the restore window");
    }
}
