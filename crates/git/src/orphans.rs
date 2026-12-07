//! `graftyard packs orphans` (F329, `FRAME.md`, "Operator decision, 2026-12-06, BF-62's full row, G12, F309's time,
//! Okta and F329"): which of a network's unmarked packs no committed entry of its chains names, read against the whole
//! log. The sweeper keeps an unmarked pack past `LOOKUP_SETTLED` and alarms it (`crate::sweep`), since past
//! `REQUEST_RETENTION` a missing `request` row proves nothing; the log does. Pure: the CLI reads the logs through the
//! export entries route and lists the buckets, and this decides.
//!
//! A pack goes only when all of these hold, and `plan` refuses the network outright when it cannot know:
//! - no bucket holds a `Committed` marker for it;
//! - no stored entry of any chain the network's packs name (`ObjectMeta::chain`, plus the root's) names it, by
//!   `crate::repo::stored_packs` or by a roll's or GC run's `consumed` list;
//! - every such chain's log was read from index 1 to the commit the read reached, with no gap and every repository row
//!   decoded (`ChainLog`); a log that is not whole refuses the network;
//! - its `PackId` time is at least `LOOKUP_SETTLED` old, so no `request` row and no later entry can name it: `decide`
//!   refuses a pack older than `PACK_COMMIT_WINDOW`;
//! - every object of its id is unmarked in every bucket listed: the `.pack` and its `.idx` go together;
//! - its `.pack` names its chain and request in its metadata, as every placed pack does: one that does not is kept, so
//!   a chain no log was read for never loses a pack.
//!
//! A read whose commit is below a marker's index is behind a marker the buckets already hold, so it is not whole either.
//! And a pack goes only once every such log's last row is at least `PACK_COMMIT_WINDOW` plus `ORPHAN_AFTER` (clock
//! skew) past its `PackId` time: any entry that names it is inside that window, so a read from a follower behind its
//! group still holds it. A log that ends inside the window keeps the pack (`Plan::open_window`).

use std::collections::{BTreeMap, BTreeSet};

use graftyard_raft::{EntryBody, LogEntry, codec};
use graftyard_types::{ChainId, Index, NetworkId, SiteId, Timestamp};

use crate::bucket::ObjectInfo;
use crate::key::R2Key;
use crate::pack::{ORPHAN_AFTER, ObjectMeta, PACK_COMMIT_WINDOW, PackId};
use crate::repo::{RepoEvent, stored_packs};
use crate::sweep::LOOKUP_SETTLED;

/// One chain's stored log as the CLI read it: `rows` from index 1, and `commit`, the index the read reached by its own
/// account (the export route's last page, which links on until its member's commit). Rows that do not reach `commit`
/// are not whole.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChainLog {
    pub commit: Index,
    pub rows: Vec<Vec<u8>>,
}

/// Why `plan` refuses a network: nothing of it is deleted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// A chain the packs name has no log read.
    NoLog(ChainId),
    /// A chain's rows do not run from 1 to the commit index the read reached.
    NotWhole { chain: ChainId, rows: u64, commit: Index },
    /// A row is not the index its place says, or a repository row does not decode: a pack it names would be unknown.
    BadRow { chain: ChainId, at: u64, why: String },
    /// A pack's or marker's key under the network's prefixes that is not one of its kinds.
    Stray { site: SiteId, key: String },
    /// A marker names an index past the commit the chain's read reached: the read came from a member behind it.
    Behind { chain: ChainId, marker: Index, commit: Index },
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::NoLog(c) => write!(f, "{c}: no log read"),
            Refusal::NotWhole { chain, rows, commit } => {
                write!(f, "{chain}: {rows} rows read, commit {}: the log is not whole", commit.0)
            }
            Refusal::BadRow { chain, at, why } => write!(f, "{chain} row {at}: {why}"),
            Refusal::Stray { site, key } => write!(f, "site {}: {key} is not a pack, index or marker", site.0),
            Refusal::Behind { chain, marker, commit } => {
                write!(f, "{chain}: a marker names index {} past the read's commit {}", marker.0, commit.0)
            }
        }
    }
}

/// One bucket's listing of a network: `pack/<n>/` and `committed/pack/<n>/`.
#[derive(Clone, Debug)]
pub struct Listing {
    pub site: SiteId,
    pub packs: Vec<ObjectInfo>,
    pub markers: Vec<ObjectInfo>,
}

/// Counts and bytes, per bucket and in all.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    pub packs: usize,
    pub objects: usize,
    pub bytes: u64,
}

impl Tally {
    fn add(&mut self, other: Tally) {
        self.packs += other.packs;
        self.objects += other.objects;
        self.bytes += other.bytes;
    }
}

/// What `plan` found for one network.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// The keys to delete, by site: each unnamed, settled pack's `.pack` and `.idx`.
    pub delete: BTreeMap<SiteId, Vec<String>>,
    /// The same, counted per site (`packs` counts pack ids).
    pub by_site: BTreeMap<SiteId, Tally>,
    /// Pack ids with a marker in some bucket.
    pub marked: usize,
    /// Unmarked pack ids an entry names: kept. The marker is missing, which the sweeper repairs from its row only
    /// within `REQUEST_RETENTION`; listed for the operator.
    pub named_unmarked: Vec<PackId>,
    /// Unmarked, unnamed pack ids younger than `LOOKUP_SETTLED`: kept, since a later entry may still name one.
    pub young: usize,
    /// Unmarked, unnamed pack ids whose `.pack` names no chain and request in its metadata, or that no bucket holds a
    /// `.pack` of: kept.
    pub no_meta: usize,
    /// Unmarked, unnamed, settled pack ids a log's last row is not yet `PACK_COMMIT_WINDOW` plus `ORPHAN_AFTER` past:
    /// kept.
    pub open_window: usize,
    /// Every stored pack id the logs name, and how many rows each chain's log had.
    pub named: usize,
    pub rows: BTreeMap<ChainId, u64>,
}

impl Plan {
    pub fn total(&self) -> Tally {
        let mut t = Tally::default();
        for s in self.by_site.values() {
            t.add(*s);
        }
        t.packs = self.delete_ids().len();
        t
    }

    /// The distinct pack ids `delete` names.
    pub fn delete_ids(&self) -> BTreeSet<PackId> {
        self.delete
            .values()
            .flatten()
            .filter_map(|k| match k.parse::<R2Key>() {
                Ok(R2Key::Pack { id, .. } | R2Key::Idx { id, .. }) => Some(id),
                _ => None,
            })
            .collect()
    }
}

/// The chains whose logs `plan` needs for `network`: the root's, and every chain an object's metadata names.
pub fn chains(network: NetworkId, listings: &[Listing]) -> BTreeSet<ChainId> {
    let mut out = BTreeSet::from([ChainId::Repo(network.root())]);
    for l in listings {
        for o in l.packs.iter().chain(&l.markers) {
            if let Some(m) = ObjectMeta::from_pairs(o.meta.iter().map(|(k, v)| (k.as_str(), v.as_str()))) {
                out.insert(m.chain);
            }
        }
    }
    out
}

/// Every stored pack id `log`'s rows name, and its last row's time (0 for an empty log), checking the log is whole first.
fn named_in(chain: ChainId, log: &ChainLog) -> Result<(BTreeSet<PackId>, u64), Refusal> {
    if log.rows.len() as u64 != log.commit.0 {
        return Err(Refusal::NotWhole { chain, rows: log.rows.len() as u64, commit: log.commit });
    }
    let mut out = BTreeSet::new();
    let mut last_at = 0;
    for (n, row) in log.rows.iter().enumerate() {
        let at = n as u64 + 1;
        let bad = |why: String| Refusal::BadRow { chain, at, why };
        let e = codec::from_bytes::<LogEntry<RepoEvent>>(row);
        // A row of another family (a `Noop`'s or `Config`'s raft format, or one whose events are not a repository's)
        // names no pack; its index is still checked from its header.
        let (index, time) = match &e {
            Ok(e) => (e.index, e.at),
            Err(_) => header_index(row).ok_or_else(|| bad("no header".into()))?,
        };
        last_at = time.0;
        if index.0 != at {
            return Err(bad(format!("holds index {}", index.0)));
        }
        let e = match e {
            Ok(e) => e,
            Err(err) if header_family(row) == Some(crate::repo::REPO_FORMAT_V1.family) => {
                return Err(bad(format!("a repository row that does not decode: {err}")));
            }
            Err(_) => continue,
        };
        let EntryBody::Events(evs) = &e.body else { continue };
        out.extend(stored_packs(evs).into_iter().map(|(id, ..)| id));
        for ev in evs {
            match ev {
                RepoEvent::Compacted(c) => out.extend(c.consumed.iter().copied()),
                RepoEvent::Gc(crate::gc::GcEvent::Collect(c)) => out.extend(c.consumed.iter().copied()),
                RepoEvent::Gc(crate::gc::GcEvent::Network(n)) => {
                    out.extend(n.collect.consumed.iter().copied());
                    out.extend(n.collect.live.stored_id());
                    out.extend(n.collect.cruft.as_ref().and_then(|p| p.stored_id()));
                    out.extend(n.members.iter().flat_map(|m| m.consumed.iter().copied()));
                }
                _ => {}
            }
        }
    }
    Ok((out, last_at))
}

/// A stored row's index, format and time, from its header alone (`LogEntry`'s fields in order).
fn header(row: &[u8]) -> Option<(Index, graftyard_raft::Format, Timestamp)> {
    use graftyard_raft::{Format, TierSet};
    let (&v, rest) = row.split_first()?;
    (v == codec::CODEC_VERSION).then_some(())?;
    type Head = (graftyard_raft::Term, Index, graftyard_types::Digest, Format, TierSet, Timestamp);
    let ((_, index, _, format, _, at), _) = postcard::take_from_bytes::<Head>(rest).ok()?;
    Some((index, format, at))
}

fn header_index(row: &[u8]) -> Option<(Index, Timestamp)> {
    header(row).map(|h| (h.0, h.2))
}

fn header_family(row: &[u8]) -> Option<u16> {
    header(row).map(|h| h.1.family)
}

/// Decides one network at `now` from every bucket's listing and the logs of `chains(network, listings)`.
pub fn plan(
    network: NetworkId,
    listings: &[Listing],
    logs: &BTreeMap<ChainId, ChainLog>,
    now: Timestamp,
) -> Result<Plan, Refusal> {
    let mut p = Plan::default();
    let mut named = BTreeSet::new();
    // The earliest last-row time of the logs read: a pack whose window it does not pass stays.
    let mut last_at = u64::MAX;
    for c in chains(network, listings) {
        let log = logs.get(&c).ok_or(Refusal::NoLog(c))?;
        let (ids, at) = named_in(c, log)?;
        named.extend(ids);
        last_at = last_at.min(at);
        p.rows.insert(c, log.rows.len() as u64);
    }
    let window = (PACK_COMMIT_WINDOW.as_millis() + ORPHAN_AFTER.as_millis()) as u64;
    p.named = named.len();
    // Every pack id's objects in each bucket, and the ids with a marker anywhere.
    let mut held: BTreeMap<PackId, Vec<(SiteId, &ObjectInfo)>> = BTreeMap::new();
    let mut marked: BTreeSet<PackId> = BTreeSet::new();
    for l in listings {
        for o in &l.packs {
            match o.key.parse::<R2Key>() {
                Ok(R2Key::Pack { network: n, id } | R2Key::Idx { network: n, id }) if n == network => {
                    held.entry(id).or_default().push((l.site, o))
                }
                _ => return Err(Refusal::Stray { site: l.site, key: o.key.clone() }),
            }
        }
        for o in &l.markers {
            match o.key.parse::<R2Key>() {
                Ok(R2Key::Committed { of }) => match *of {
                    R2Key::Pack { network: n, id } if n == network => {
                        marked.insert(id);
                    }
                    _ => return Err(Refusal::Stray { site: l.site, key: o.key.clone() }),
                },
                _ => return Err(Refusal::Stray { site: l.site, key: o.key.clone() }),
            }
        }
    }
    // A marker past a chain's read: that read is behind the group.
    for l in listings {
        for o in &l.markers {
            if let Some(m) = crate::store::marker_from_meta(&o.meta)
                && let Some(log) = logs.get(&m.chain)
                && m.index > log.commit
            {
                return Err(Refusal::Behind { chain: m.chain, marker: m.index, commit: log.commit });
            }
        }
    }
    p.marked = held.keys().filter(|id| marked.contains(id)).count();
    for (id, objects) in &held {
        if marked.contains(id) {
            continue;
        }
        if named.contains(id) {
            p.named_unmarked.push(*id);
            continue;
        }
        if now.0.saturating_sub(id.time().0) < LOOKUP_SETTLED {
            p.young += 1;
            continue;
        }
        if last_at < id.time().0.saturating_add(window) {
            p.open_window += 1;
            continue;
        }
        let meta = |o: &ObjectInfo| ObjectMeta::from_pairs(o.meta.iter().map(|(k, v)| (k.as_str(), v.as_str())));
        let pack_named = objects.iter().any(|(_, o)| o.key.ends_with(".pack") && meta(o).is_some());
        if !pack_named || objects.iter().any(|(_, o)| o.key.ends_with(".pack") && meta(o).is_none()) {
            p.no_meta += 1;
            continue;
        }
        let mut sites = BTreeSet::new();
        for (site, o) in objects {
            p.delete.entry(*site).or_default().push(o.key.clone());
            let t = p.by_site.entry(*site).or_default();
            t.objects += 1;
            t.bytes += o.size;
            sites.insert(*site);
        }
        for s in sites {
            p.by_site.entry(s).or_default().packs += 1;
        }
    }
    Ok(p)
}
