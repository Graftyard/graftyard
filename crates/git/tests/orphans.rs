//! F329's operator command, its pure half (`graftyard_git::orphans::plan`): an unmarked pack goes only when no committed
//! entry of a whole log names it and it is past `LOOKUP_SETTLED`, in every bucket at once.

use std::collections::BTreeMap;

use graftyard_git::orphans::{ChainLog, Listing, Refusal, chains, plan};
use graftyard_git::pack::{Compacted, PackId, PackRef};
use graftyard_git::repo::{REPO_FORMAT_V1, RepoEvent};
use graftyard_git::sweep::LOOKUP_SETTLED;
use graftyard_git::{ObjectInfo, R2Key};
use graftyard_raft::{EntryBody, LogEntry, RAFT_FORMAT, Term, TierSet, codec};
use graftyard_types::{ChainId, DbId, Digest, Index, NetworkId, RepoId, RequestId, SiteId, SiteSet, Timestamp, Ulid};
use smallvec::SmallVec;

const NET: NetworkId = NetworkId(DbId(131394));
const ROOT: ChainId = ChainId::Repo(RepoId(DbId(131394)));
/// 2026-11-23T11:21Z, F329's first unmarked pack.
const T0: u64 = 1_795_778_460_000;
const HOUR: u64 = 3_600_000;
const DAY: u64 = 24 * HOUR;

fn pack(t: u64, r: u8) -> PackId {
    PackId(Ulid::new(Timestamp(t), [r; 10]))
}

fn stored(id: PackId) -> PackRef {
    PackRef::Stored { id, checksum: Digest([1; 32]), bytes: 10, sites: SiteSet(7) }
}

/// A repository row at `T0` plus `i` minutes.
fn row(i: u64, events: Vec<RepoEvent>) -> Vec<u8> {
    row_at(i, T0 + i * 60_000, events)
}

fn row_at(i: u64, at: u64, events: Vec<RepoEvent>) -> Vec<u8> {
    codec::to_bytes(&LogEntry {
        term: Term(1),
        index: Index(i),
        prev: Digest([0; 32]),
        format: REPO_FORMAT_V1,
        tiers: TierSet::CORE,
        at: Timestamp(at),
        requests: SmallVec::new(),
        extend: None,
        body: EntryBody::Events(events),
    })
}

/// A new term's `Noop` at `at`: the row a quiet chain's log ends with (131394's ends with them, 2026-12-07).
fn noop(i: u64, at: u64) -> Vec<u8> {
    codec::to_bytes(&LogEntry::<RepoEvent> {
        term: Term(2),
        index: Index(i),
        prev: Digest([0; 32]),
        format: RAFT_FORMAT,
        tiers: TierSet::CORE,
        at: Timestamp(at),
        requests: SmallVec::new(),
        extend: None,
        body: EntryBody::Noop,
    })
}

fn refs(id: PackId) -> RepoEvent {
    RepoEvent::Refs { push: RequestId(Ulid(7)), actor: None, updates: Vec::new(), pack: Some(stored(id)) }
}

fn obj(key: R2Key, size: u64, meta: &[(&str, &str)]) -> ObjectInfo {
    ObjectInfo {
        key: key.to_string(),
        size,
        uploaded: Timestamp(T0),
        sha256: None,
        meta: meta.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
    }
}

/// A placed pack's `.pack` (`bytes`) and `.idx` (100 B), with the metadata the edge writes.
fn held(id: PackId, bytes: u64) -> Vec<ObjectInfo> {
    let m = [("chain", "repo:131394"), ("request", "01M8426G0Z99QCSQ0T1GRG81AW")];
    vec![obj(R2Key::Pack { network: NET, id }, bytes, &m), obj(R2Key::Idx { network: NET, id }, 100, &m)]
}

fn marker(id: PackId, index: u64) -> ObjectInfo {
    let idx = index.to_string();
    let sum = "01".repeat(32);
    let m = [("chain", "repo:131394"), ("index", idx.as_str()), ("checksum", sum.as_str()), ("bytes", "10")];
    obj(R2Key::committed(R2Key::Pack { network: NET, id }).unwrap(), 168, &m)
}

/// Three buckets, each holding `packs` and the markers of `marked`.
fn buckets(packs: &[(PackId, u64)], marked: &[(PackId, u64)]) -> Vec<Listing> {
    (0..3)
        .map(|s| Listing {
            site: SiteId(s),
            packs: packs.iter().flat_map(|(id, b)| held(*id, *b)).collect(),
            markers: marked.iter().map(|(id, i)| marker(*id, *i)).collect(),
        })
        .collect()
}

fn logs(rows: Vec<Vec<u8>>) -> BTreeMap<ChainId, ChainLog> {
    BTreeMap::from([(ROOT, ChainLog { commit: Index(rows.len() as u64), rows })])
}

/// The case the lead named: a marked pack, an unmarked pack an entry names (past its marker's repair, as F329's
/// were), an unnamed pack inside `LOOKUP_SETTLED`, and two unnamed settled ones, one named only as a roll's consumed
/// pack. Only the unnamed settled pack goes, from all three buckets, `.pack` and `.idx` both; the count and bytes are
/// the objects' own.
#[test]
fn only_an_unmarked_pack_no_entry_names_and_past_lookup_settled_goes_from_every_bucket() {
    let marked = pack(T0, 1);
    let named = pack(T0 + 1_000, 2);
    let orphan = pack(T0 + 2_000, 3);
    let consumed = pack(T0 + 3_000, 4);
    let young_t = T0 + 4 * HOUR;
    let young = pack(young_t, 5);
    let produced = pack(T0 + 5_000, 6);
    // A later entry names `named`: a read cut at row 2 would delete it.
    let rows = logs(vec![
        row(1, vec![refs(marked)]),
        noop(2, T0 + 120_000),
        row(3, vec![refs(named)]),
        row(
            4,
            vec![RepoEvent::Compacted(Compacted {
                consumed: vec![consumed],
                produced: stored(produced),
                from: Index(1),
                to: Index(3),
            })],
        ),
        // The log goes on past every pack's commit window: its last row is a later term's `Noop`.
        noop(5, young_t + 2 * DAY),
    ]);
    let packs = [(marked, 10), (named, 20), (orphan, 4_000), (consumed, 30), (young, 50), (produced, 60)];
    let l = buckets(&packs, &[(marked, 1), (produced, 4)]);
    // `now` sits so the young pack is 1 ms short of settled and the others are past it.
    let now = Timestamp(young_t + LOOKUP_SETTLED - 1);
    let p = plan(NET, &l, &rows, now).unwrap();

    assert_eq!(p.delete_ids().into_iter().collect::<Vec<_>>(), vec![orphan]);
    for s in 0..3 {
        let mut want = vec![
            R2Key::Idx { network: NET, id: orphan }.to_string(),
            R2Key::Pack { network: NET, id: orphan }.to_string(),
        ];
        want.sort();
        let mut got = p.delete[&SiteId(s)].clone();
        got.sort();
        assert_eq!(got, want, "site {s}");
        assert_eq!(p.by_site[&SiteId(s)].bytes, 4_100, "site {s}");
        assert_eq!(p.by_site[&SiteId(s)].objects, 2);
        assert_eq!(p.by_site[&SiteId(s)].packs, 1);
    }
    let t = p.total();
    assert_eq!((t.packs, t.objects, t.bytes), (1, 6, 12_300));
    assert_eq!(p.named_unmarked.iter().copied().collect::<std::collections::BTreeSet<_>>(), [named, consumed].into());
    assert_eq!((p.young, p.marked, p.no_meta, p.open_window), (1, 2, 0, 0));
    assert_eq!(p.rows[&ROOT], 5);

    // A millisecond later the young pack is settled too and goes.
    let p = plan(NET, &l, &rows, Timestamp(young_t + LOOKUP_SETTLED)).unwrap();
    assert_eq!(p.delete_ids(), [orphan, young].into());
}

/// A log read that is not whole refuses the network, so nothing is deleted: a read cut short of its commit (F329's
/// own 4 MiB `/_bed/log` cut), a read that begins past 1, a row out of place, a repository row that does not decode, a
/// chain with no read, and a read behind a marker the buckets hold. The cut read is the one that would delete `named`.
#[test]
fn a_log_read_that_is_not_whole_deletes_nothing() {
    let orphan = pack(T0, 3);
    let named = pack(T0 + 1_000, 2);
    let full = vec![row(1, vec![]), row(2, vec![refs(named)]), noop(3, T0 + 2 * DAY)];
    let l = buckets(&[(orphan, 10), (named, 10)], &[]);
    let now = Timestamp(T0 + LOOKUP_SETTLED + HOUR);
    assert_eq!(plan(NET, &l, &logs(full.clone()), now).unwrap().delete_ids(), [orphan].into());

    let cut = BTreeMap::from([(ROOT, ChainLog { commit: Index(3), rows: full[..1].to_vec() })]);
    assert_eq!(plan(NET, &l, &cut, now), Err(Refusal::NotWhole { chain: ROOT, rows: 1, commit: Index(3) }));

    let from_two = BTreeMap::from([(ROOT, ChainLog { commit: Index(2), rows: full[1..].to_vec() })]);
    assert!(matches!(plan(NET, &l, &from_two, now), Err(Refusal::BadRow { at: 1, .. })));

    let mut garbled = full.clone();
    let n = garbled[1].len();
    garbled[1].truncate(n - 3);
    assert!(matches!(plan(NET, &l, &logs(garbled), now), Err(Refusal::BadRow { at: 2, .. })));

    assert_eq!(plan(NET, &l, &BTreeMap::new(), now), Err(Refusal::NoLog(ROOT)));

    // A fork's pack names its own chain: its log is needed too.
    let fork = ChainId::Repo(RepoId(DbId(131395)));
    let mut forked = l.clone();
    forked[0].packs[0].meta =
        vec![("chain".into(), fork.to_string()), ("request".into(), "01M8426G0Z99QCSQ0T1GRG81AW".into())];
    assert_eq!(chains(NET, &forked), [ROOT, fork].into());
    assert_eq!(plan(NET, &forked, &logs(full.clone()), now), Err(Refusal::NoLog(fork)));

    let behind = buckets(&[(orphan, 10), (named, 10)], &[(named, 4)]);
    assert_eq!(
        plan(NET, &behind, &logs(full), now),
        Err(Refusal::Behind { chain: ROOT, marker: Index(4), commit: Index(3) })
    );

    // A whole read from a member that is behind its group, with no marker past it: it ends at row 2, an hour and a
    // minute after the pack, where an entry naming it could still follow. The pack stays until a read ends past its
    // window (`PACK_COMMIT_WINDOW` plus `ORPHAN_AFTER`).
    let short = vec![row(1, vec![]), row_at(2, T0 + HOUR + 60_000, vec![refs(named)])];
    let p = plan(NET, &l, &logs(short), now).unwrap();
    assert!(p.delete.is_empty());
    assert_eq!(p.open_window, 1);
    let edge = vec![row(1, vec![]), row_at(2, T0 + HOUR + DAY, vec![refs(named)])];
    assert_eq!(plan(NET, &l, &logs(edge), now).unwrap().delete_ids(), [orphan].into());
}

/// An unmarked pack whose `.pack` names no chain and request is kept: no log was read for whatever chain placed it.
#[test]
fn a_pack_without_its_metadata_is_kept() {
    let orphan = pack(T0, 3);
    let mut l = buckets(&[(orphan, 10)], &[]);
    l[1].packs[0].meta.clear();
    let p = plan(NET, &l, &logs(vec![row(1, vec![]), noop(2, T0 + 2 * DAY)]), Timestamp(T0 + LOOKUP_SETTLED)).unwrap();
    assert!(p.delete.is_empty());
    assert_eq!(p.no_meta, 1);
}
