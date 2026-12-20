//! `tests/vaultbed/run.sh`'s fixture: one `ExportObject` of a repository chain whose two entries name stored packs,
//! with the packs the bed plants in site 0's bucket under their `Committed` markers. The first pack's bytes are the
//! entry's; the second's are not, so the vault must refuse to store it. The first spans two of the vault's upload
//! parts. Entries 3 and 4 promote 1 to 2 into the first pack and archive 1 whole and 2 stripped (F418). Entries 5 to 8
//! are a month-old GC run (F232): `Start`, a push of a third pack, a promotion over it, and a `Collect` that consumed a
//! pack no bucket holds. The object
//! sits at feed minute `minute`, before the bed's feed rounds. Writes `object.bin`, `good.pack`,
//! `bad.pack`, `pushed.pack`, and `plant.json` (keys and marker metadata) into `dir`.
//!
//!     cargo run -q -p graftyard-vault --example vaultbed -- <dir> <minute>

use graftyard_git::export::{self, ChangeBatch, ExportObject};
use graftyard_git::gc::{Collect, GcEvent, REPO_FORMAT_GC, REPO_FORMAT_GC_GUARD};
use graftyard_git::log_archive::archive_object_in;
use graftyard_git::pack::{PackId, PackRef, Promoted};
use graftyard_git::repo::{REPO_FORMAT_V1, RepoEvent};
use graftyard_git::store::marker_meta;
use graftyard_git::{Marker, R2Key};
use graftyard_raft::{EntryBody, LogEntry, Term, TierSet, codec};
use graftyard_types::{ChainId, DbId, Digest, Index, NetworkId, RepoId, RequestId, SiteSet, Timestamp, Ulid};
use serde_json::json;
use sha2::{Digest as _, Sha256};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let [_, dir, minute] = args.as_slice() else { panic!("usage: vaultbed <dir> <minute>") };
    let dir = std::path::PathBuf::from(dir);
    let minute: u64 = minute.parse().unwrap();
    let chain = ChainId::Repo(RepoId(DbId(900_500)));
    let network = NetworkId(DbId(900_500));
    let at = 1_800_000_000_000u64;
    let good: Vec<u8> = (0..graftyard_vault::PART_BYTES + (1 << 20)).map(|i| (i * 7 % 251) as u8).collect();
    let named_bad = b"PACK the bytes the entry names".to_vec();
    let served_bad = b"PACK other bytes, same length!".to_vec();
    let sum = |b: &[u8]| Digest(Sha256::digest(b).into());
    let pushed = b"PACK pushed after GC started, which a later run replaced".to_vec();
    let id = |n: u128| PackId(Ulid((u128::from(at) << 80) | n));
    let ids = [id(1), id(2), id(3)];
    let named = [&good, &named_bad, &pushed];
    // F232's GC run is a month old, so its `CONSUMED_KEEP` is past and the vault probes what it replaced at once.
    let gc_at = (minute * 60_000).saturating_sub(30 * 86_400_000);
    let entry_at = |k: usize, format, at: u64, events| {
        codec::to_bytes(&LogEntry {
            term: Term(1),
            index: Index(k as u64 + 1),
            prev: Digest([0; 32]),
            format,
            tiers: TierSet::CORE,
            at: Timestamp(at),
            requests: Default::default(),
            extend: None,
            body: EntryBody::Events(events),
        })
    };
    let entry = |k: usize, events| entry_at(k, REPO_FORMAT_V1, at, events);
    let stored = |k: usize| PackRef::Stored {
        id: ids[k],
        checksum: sum(named[k]),
        bytes: named[k].len() as u64,
        sites: SiteSet(1),
    };
    let mut rows: Vec<Vec<u8>> = (0..2)
        .map(|k| {
            let refs = RepoEvent::Refs {
                push: RequestId(Ulid(k as u128 + 1)),
                actor: None,
                updates: Vec::new(),
                pack: Some(stored(k)),
            };
            entry(k, vec![refs])
        })
        .collect();
    // F418: entry 3 promotes 1 to 2 into the good pack, and entry 4 archives 1 whole and 2 stripped (inline GC on), as a
    // repository leader does on every install; `plant.json` names both keys, which a restore rebuilds from these rows.
    rows.push(entry(2, vec![RepoEvent::Promoted(Promoted { from: Index(1), to: Index(2), pack: stored(0) })]));
    let range = |k: usize| vec![(Index(k as u64 + 1), Timestamp(at), rows[k].clone())];
    let ((_, whole), _) = archive_object_in(chain, &range(0), false).unwrap();
    let ((_, cut), _) = archive_object_in(chain, &range(1), true).unwrap();
    let archives = [whole.key.to_string(), cut.key.to_string()];
    rows.push(entry(3, vec![RepoEvent::Archived(whole), RepoEvent::Archived(cut)]));
    // F232: GC starts at 5; a push at 6 names the third pack, a promotion covers it at 7, and the run at 8 consumed a
    // pack the install no longer holds. Both are the run's replaced packs, which the vault probes and the install
    // deletes: the consumed one answers 404, the pushed one, still in site 0's bucket, 200.
    let gone = id(9);
    rows.push(entry_at(4, REPO_FORMAT_GC, gc_at, vec![RepoEvent::Gc(GcEvent::Start)]));
    let push = RepoEvent::Refs { push: RequestId(Ulid(3)), actor: None, updates: Vec::new(), pack: Some(stored(2)) };
    rows.push(entry_at(5, REPO_FORMAT_GC, gc_at, vec![push]));
    let promoted = Promoted { from: Index(3), to: Index(6), pack: stored(0) };
    rows.push(entry_at(6, REPO_FORMAT_GC, gc_at, vec![RepoEvent::Promoted(promoted)]));
    let collect =
        Collect { read_at: Index(7), moves: 1, consumed: vec![gone], live: stored(0), cruft: None, expire: vec![] };
    rows.push(entry_at(7, REPO_FORMAT_GC_GUARD, gc_at, vec![RepoEvent::Gc(GcEvent::Collect(Box::new(collect)))]));
    let rows_len = rows.len();
    let o = ExportObject {
        batch: ChangeBatch { minute, seq: 0, chains: vec![(chain, Index(rows.len() as u64))] },
        entries: vec![(chain, Index(1), rows)],
    };
    let w = |name: &str, b: &[u8]| std::fs::write(dir.join(name), b).unwrap();
    w("object.bin", &export::encode_object(&o));
    w("good.pack", &good);
    w("bad.pack", &served_bad);
    w("pushed.pack", &pushed);
    // Each pack's `Committed` marker names the entry that pushed it.
    let plant = |k: usize, bytes: &[u8]| {
        let index = Index([1, 2, 6][k]);
        let m = Marker { chain, index, checksum: sum(named[k]), bytes: named[k].len() as u64 };
        json!({
            "pack": R2Key::Pack { network, id: ids[k] }.to_string(),
            "marker": R2Key::committed(R2Key::Pack { network, id: ids[k] }).unwrap().to_string(),
            "meta": marker_meta(&m).into_iter().collect::<std::collections::BTreeMap<_, _>>(),
            "sha256": sum(bytes).hex(),
        })
    };
    let out = json!({
        "object": o.batch.key().to_string(),
        "chain": chain.to_string(),
        "good": plant(0, &good),
        "bad": plant(1, &served_bad),
        "pushed": plant(2, &pushed),
        "gone": R2Key::Pack { network, id: gone }.to_string(),
        "index": rows_len,
        "archives": archives,
    });
    w("plant.json", serde_json::to_string_pretty(&out).unwrap().as_bytes());
}
