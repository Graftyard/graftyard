//! `tests/restorebed/run.sh`'s repositories (M7-WP7, piece d; `decisions/DECISIONS.md`, "`restore-packs`"): two
//! repository chains as the vault holds them, each entry 1 the bootstrap of a `Tri` record on sites 0 to 2, then `Refs`
//! rows that name stored packs, all written at `at`, before the bed's cutoff. `repo` names one pack the vault holds;
//! `held` names one it holds and one it lacks, so the restore copies two packs and holds `held` read-only. Writes the
//! rows as `entries/` pages and the held packs under `pack/` in `vault`, and the chains, packs, and their SHA-256s to
//! `out`.
//!
//! The third, `snap`, starts from a snapshot (`decisions/DECISIONS.md`, "`restore-snapshot`"): entry 1, an `IdBlock` at
//! 2, a push with an inline pack at 3, one with a stored pack at 4 and inline ones at 5 and 6, then a push with a
//! stored pack at 7. The install's GC covered entries 1 to 7 a keep ago, with a snapshot of both tiers at 5, which
//! `graftyard_fold::SnapshotJob` writes from the repository's own fold of entries 1 to 5. The vault holds its rows only
//! as `stripped/`, each inline entry stripped exactly when the install's sweeper deletes its inline key
//! (`graftyard_git::gc::GcRead::inline_deletable`): 3 and 5, not 6, which lies past the snapshot (F352). Without that
//! rule 6 is stripped too, and the plan is stuck with no snapshot past it. `out` also names its `to`,
//! each row's hex, and both tiers' fold digests after its last entry, the source's fold at the cutoff.
//!
//! F418: `snap` then promotes 1 to 7 at 8 and at 9 records two archive ranges, 1 to 2 whole and 3 to 7 stripped (inline
//! GC on), whose objects only the source's buckets held. `out`'s `archives` names both objects, entry 6's inline pack,
//! the packs GC took with entries 3 and 5, which no restore can put back, and the `to` its followers truncate below.
//!
//! `repo` also carries F385's collaborators: three rows before the cutoff and one entry a minute past it that removes
//! the first, lowers the second and raises the third; `out` names what the restored rows must read.
//!
//! F413: `kept`, an `Identity` chain as a kept leader leaves it (`decisions/DECISIONS.md`, "`log-keep`"): entry 1, a
//! `Noop`, its `Created`, a `CountsCursor` at 4, a snapshot of the fold at 4 recorded at 5, the range 1 to 4 toward it
//! at 6, which truncates, and another cursor at 7. Only the source's buckets held its two objects, so the vault has its
//! rows alone; `out`'s `kept` names the chain, its index, `to`, both keys and each row's SHA-256.
//!
//! F406: `gone`, a purged account as the vault holds it: its `Identity` and `Authz` chains, each ending in `Purged`
//! naming it, written before the cutoff. No restore takes either; `out`'s `gone` names both chains.
//!
//!     cargo run -q -p graftyard-vault --example restorebed -- <vault dir> <at ms> <repo> <held repo> <snap repo> \
//!         <gone account> <out.json>

use graftyard_git::pack::{PackId, PackRef};
use graftyard_git::refs::{ObjectId, RefName, RefUpdate};
use graftyard_git::repo::{REPO_FORMAT_V1, RepoEvent, RepoFold};
use graftyard_git::{R2Key, export};
use graftyard_raft::{EntryBody, Fold as _, LogEntry, Term, TierSet, bootstrap, codec, digest};
use graftyard_types::{
    AccountId, ChainId, DbId, Digest, IdBlock, Index, NetworkId, PlacementName, PlacementRecord, ReleaseId, RepoId,
    RequestId, SiteId, SiteSet, Tier, Timestamp, Ulid,
};
use serde_json::json;
use sha2::{Digest as _, Sha256};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let [_, vault, at, repo, held, snap, gone, out] = args.as_slice() else {
        panic!("usage: restorebed <vault dir> <at ms> <repo> <held repo> <snap repo> <gone account> <out.json>")
    };
    let vault = std::path::PathBuf::from(vault);
    let at: u64 = at.parse().unwrap();
    let sum = |b: &[u8]| Digest(Sha256::digest(b).into());
    let write = |k: &str, b: &[u8]| {
        let p = vault.join(k);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, b).unwrap();
    };
    let mut chains = serde_json::Map::new();
    for (n, (id, missing)) in [(repo, false), (held, true)].into_iter().enumerate() {
        let r = RepoId(DbId(id.parse().unwrap()));
        let (chain, network) = (ChainId::Repo(r), NetworkId::of_root(r));
        let record = PlacementRecord {
            name: PlacementName::Tri,
            sites: [SiteId(0), SiteId(1), SiteId(2)].into_iter().collect(),
            home: SiteId(0),
            generation: 1,
            moving_from: None,
            at: Timestamp(at),
        };
        // Each pack's bytes, and whether the vault holds it: the held repository's second pack is never copied.
        let packs: Vec<(Vec<u8>, bool)> =
            (0..=n).map(|k| (format!("PACK {k} of repo {id}, as pushed").into_bytes(), !(missing && k == 1))).collect();
        let mut rows: Vec<LogEntry<RepoEvent>> = vec![bootstrap(chain, &record).unwrap()];
        // Term 1 holds only the bootstrap entry: the first leader's term 2 opens with `Noop`.
        let next_at = |rows: &Vec<LogEntry<RepoEvent>>, body, at: u64| {
            let prev = rows.last().unwrap();
            LogEntry {
                term: Term(2),
                index: Index(prev.index.0 + 1),
                prev: digest(prev),
                format: REPO_FORMAT_V1,
                tiers: TierSet::CORE,
                at: Timestamp(at),
                requests: Default::default(),
                extend: None,
                body,
            }
        };
        let next = |rows: &Vec<LogEntry<RepoEvent>>, body| next_at(rows, body, at);
        rows.push(next(&rows, EntryBody::Noop));
        let mut planted = Vec::new();
        for (k, (bytes, kept)) in packs.iter().enumerate() {
            let pid = PackId(Ulid((u128::from(at) << 80) | (n as u128) << 8 | k as u128));
            let pack = PackRef::Stored { id: pid, checksum: sum(bytes), bytes: bytes.len() as u64, sites: SiteSet(3) };
            let name = RefName::parse(format!("refs/heads/b{k}").as_bytes()).unwrap();
            rows.push(next(
                &rows,
                EntryBody::Events(vec![RepoEvent::Refs {
                    push: RequestId(Ulid((u128::from(at) << 80) | 0xff00 | (n * 16 + k) as u128)),
                    actor: None,
                    updates: vec![RefUpdate { name, expect: None, new: Some(ObjectId([k as u8 + 1; 20])) }],
                    pack: Some(pack),
                }]),
            ));
            let key = R2Key::Pack { network, id: pid };
            if *kept {
                write(&key.to_string(), bytes);
            }
            planted.push(json!({
                "pack": key.to_string(),
                "marker": R2Key::committed(key).unwrap().to_string(),
                "sha256": sum(bytes).hex(),
                "bytes": bytes.len(),
                "index": rows.len(),
                "inVault": kept,
            }));
        }
        // F385, on `repo` alone: three outside collaborators before the cutoff, and a minute after it the first
        // removed, the second lowered to Read and the third raised to Admin. The restore keeps the rows at the cutoff
        // and re-applies the removal and the lowering, not the raise.
        let index = rows.len();
        let mut collaborators = json!(null);
        if !missing {
            let c = |w: i64, p| RepoEvent::Collaborator { who: AccountId(DbId(w)), permission: p };
            use graftyard_identity::RepoPermission::{Admin, Read};
            rows.push(next(
                &rows,
                EntryBody::Events(vec![c(201, Some(Admin)), c(202, Some(Admin)), c(203, Some(Read))]),
            ));
            let late = EntryBody::Events(vec![c(201, None), c(202, Some(Read)), c(203, Some(Admin))]);
            rows.push(next_at(&rows, late, at + 60_000));
            collaborators = json!({ "201": null, "202": "Read", "203": "Read" });
        }
        let index = if missing { index } else { index + 1 };
        let stored: Vec<Vec<u8>> = rows.iter().map(codec::to_bytes).collect();
        let mut page = Vec::new();
        for row in &stored {
            export::frame(&mut page, row);
        }
        write(&format!("entries/{chain}/{:020}-{:020}", 1, stored.len()), &page);
        chains.insert(
            chain.to_string(),
            json!({
                "repo": r.0.0,
                "index": index,
                "held": missing,
                "rows": stored[..index].iter().map(|b| sum(b).hex()).collect::<Vec<_>>(),
                "packs": planted,
                "collaborators": collaborators,
            }),
        );
    }
    let (chain, v) = snapshot_chain(&write, RepoId(DbId(snap.parse().unwrap())), at);
    chains.insert(chain, v);
    let kept = kept_chain(&write, at);
    let gone = purged_chains(&write, AccountId(DbId(gone.parse().unwrap())), at);
    let all = json!({ "chains": chains, "kept": kept, "gone": gone });
    std::fs::write(out, serde_json::to_string_pretty(&all).unwrap()).unwrap();
}

/// F406's purged account: its `Identity` and `Authz` chains as a purge leaves them, entry 1, a `Noop`, then `Purged`
/// naming the account, under entries/. The chains' names.
fn purged_chains(write: &dyn Fn(&str, &[u8]), a: AccountId, at: u64) -> Vec<String> {
    use graftyard_identity::{AUTHZ_FORMAT_V36, AuthzEvent, IDENTITY_FORMAT_V17, IdentityEvent};
    let record = PlacementRecord {
        name: PlacementName::Tri,
        sites: [SiteId(0), SiteId(1), SiteId(2)].into_iter().collect(),
        home: SiteId(0),
        generation: 1,
        moving_from: None,
        at: Timestamp(at),
    };
    fn rows<E: graftyard_raft::Record + serde::Serialize>(
        chain: ChainId,
        record: &PlacementRecord,
        format: graftyard_raft::Format,
        last: E,
        at: u64,
    ) -> Vec<Vec<u8>> {
        let mut rows: Vec<LogEntry<E>> = vec![bootstrap(chain, record).unwrap()];
        for body in [EntryBody::Noop, EntryBody::Events(vec![last])] {
            let prev = rows.last().unwrap();
            let e = LogEntry {
                term: Term(2),
                index: Index(prev.index.0 + 1),
                prev: digest(prev),
                format,
                tiers: TierSet::CORE,
                at: Timestamp(at),
                requests: Default::default(),
                extend: None,
                body,
            };
            rows.push(e);
        }
        rows.iter().map(codec::to_bytes).collect()
    }
    let chains = [
        (
            ChainId::Identity(a),
            rows(ChainId::Identity(a), &record, IDENTITY_FORMAT_V17, IdentityEvent::Purged { account: a }, at),
        ),
        (ChainId::Authz(a), rows(ChainId::Authz(a), &record, AUTHZ_FORMAT_V36, AuthzEvent::Purged { account: a }, at)),
    ];
    let mut out = Vec::new();
    for (chain, stored) in chains {
        let mut page = Vec::new();
        for row in &stored {
            export::frame(&mut page, row);
        }
        write(&format!("entries/{chain}/{:020}-{:020}", 1, stored.len()), &page);
        out.push(chain.to_string());
    }
    out
}

/// The kept `Identity` chain's account (F413); no `Names` row names it, so its objects go to every site bucket.
const KEPT: i64 = 7_400_001;

/// F413's kept chain: its rows under `entries/`, as the vault holds them, and what `drive.py` checks. The snapshot
/// object is the leader's (`graftyard_fold::kept_snapshot_bytes` over the `GroupFold` at 4) and the range object
/// `archive_object`'s, and neither is written to the vault.
fn kept_chain(write: &dyn Fn(&str, &[u8]), at: u64) -> serde_json::Value {
    use graftyard_fold::LogArchived;
    use graftyard_identity::{AccountCapture, AccountKind, IDENTITY_FORMAT_V16, IdentityEvent, IdentityFold, Login};
    let sum = |b: &[u8]| Digest(Sha256::digest(b).into());
    let a = AccountId(DbId(KEPT));
    let chain = ChainId::Identity(a);
    let record = PlacementRecord {
        name: PlacementName::Tri,
        sites: [SiteId(0), SiteId(1), SiteId(2)].into_iter().collect(),
        home: SiteId(0),
        generation: 1,
        moving_from: None,
        at: Timestamp(at),
    };
    let mut rows: Vec<LogEntry<IdentityEvent>> = vec![bootstrap(chain, &record).unwrap()];
    let next = |rows: &mut Vec<LogEntry<IdentityEvent>>, body| {
        let prev = rows.last().unwrap();
        let e = LogEntry {
            term: Term(2),
            index: Index(prev.index.0 + 1),
            prev: digest(prev),
            format: IDENTITY_FORMAT_V16,
            tiers: TierSet::CORE,
            at: Timestamp(at),
            requests: Default::default(),
            extend: None,
            body,
        };
        rows.push(e);
    };
    next(&mut rows, EntryBody::Noop);
    let created =
        AccountCapture { login: Login::parse("kept").unwrap(), kind: AccountKind::User, created: Timestamp(at) };
    next(&mut rows, EntryBody::Events(vec![IdentityEvent::Created(created)]));
    next(&mut rows, EntryBody::Events(vec![IdentityEvent::CountsCursor(Index(4))]));
    let to = Index(4);
    let mut gf = graftyard_raft::GroupFold::new(IdentityFold::new(a));
    for e in &rows {
        gf.apply(e);
    }
    let snap =
        graftyard_fold::kept_snapshot_bytes(Timestamp(at), gf.config(), gf.id_block(), &codec::to_bytes(&gf.fold));
    let stored: Vec<Vec<u8>> = rows.iter().map(codec::to_bytes).collect();
    let range: Vec<(Index, Timestamp, Vec<u8>)> =
        rows.iter().zip(&stored).map(|(e, b)| (e.index, e.at, b.clone())).collect();
    let (arch, made) = graftyard_git::log_archive::archive_object(chain, &range).unwrap();
    let snapshot = LogArchived::Snapshot { chain, to, to_at: Timestamp(at), digest: sum(&snap) };
    next(&mut rows, EntryBody::Events(vec![IdentityEvent::Archived(snapshot)]));
    let archived = LogArchived::Range {
        chain,
        from: Index(1),
        to,
        from_at: Timestamp(at),
        to_at: Timestamp(at),
        digest: made.digest,
        snapshot: to,
    };
    next(&mut rows, EntryBody::Events(vec![IdentityEvent::Archived(archived)]));
    next(&mut rows, EntryBody::Events(vec![IdentityEvent::CountsCursor(Index(6))]));
    let stored: Vec<Vec<u8>> = rows.iter().map(codec::to_bytes).collect();
    let mut page = Vec::new();
    for row in &stored {
        export::frame(&mut page, row);
    }
    write(&format!("entries/{chain}/{:020}-{:020}", 1, stored.len()), &page);
    let snapshot_key = R2Key::Snapshot { chain, tier: Tier::Core, from: Index(0), to, digest: sum(&snap) };
    json!({
        "chain": chain.to_string(),
        "index": stored.len(),
        "to": to.0,
        "snapshot": { "key": snapshot_key.to_string(), "sha256": sum(&snap).hex(), "bytes": snap.len() },
        "archive": { "key": made.key.to_string(), "sha256": sum(&arch).hex(), "bytes": arch.len() },
        "rows": stored.iter().map(|b| sum(b).hex()).collect::<Vec<_>>(),
    })
}

/// The owner `tests/restorebed/drive.py` commits every vault repository's `RepoOwner` row for (`OWNER`).
const OWNER: i64 = 4242;
/// The snapshot chain's snapshot index: entry 5, itself a stripped row.
const TO: u64 = 5;

/// The snapshot chain: its rows under `stripped/` with entries 3 and 5 stripped, its packs, a snapshot of both tiers at
/// `TO` built from its own fold, and two archive ranges (F418). Answers its chain and what `drive.py` checks.
fn snapshot_chain(write: &dyn Fn(&str, &[u8]), r: RepoId, at: u64) -> (String, serde_json::Value) {
    let sum = |b: &[u8]| Digest(Sha256::digest(b).into());
    let (chain, network) = (ChainId::Repo(r), NetworkId::of_root(r));
    let record = PlacementRecord {
        name: PlacementName::Tri,
        sites: [SiteId(0), SiteId(1), SiteId(2)].into_iter().collect(),
        home: SiteId(0),
        generation: 1,
        moving_from: None,
        at: Timestamp(at),
    };
    let mut rows: Vec<LogEntry<RepoEvent>> = vec![bootstrap(chain, &record).unwrap()];
    let next = |rows: &Vec<LogEntry<RepoEvent>>, body| {
        let prev = rows.last().unwrap();
        LogEntry {
            term: Term(2),
            index: Index(prev.index.0 + 1),
            prev: digest(prev),
            format: REPO_FORMAT_V1,
            tiers: TierSet::CORE,
            at: Timestamp(at),
            requests: Default::default(),
            extend: None,
            body,
        }
    };
    let refs = |k: usize, pack| {
        EntryBody::Events(vec![RepoEvent::Refs {
            push: RequestId(Ulid((u128::from(at) << 80) | 0xee00 | k as u128)),
            actor: None,
            updates: vec![RefUpdate {
                name: RefName::parse(format!("refs/heads/s{k}").as_bytes()).unwrap(),
                expect: None,
                new: Some(ObjectId([k as u8 + 1; 20])),
            }],
            pack,
        }])
    };
    let mut planted = Vec::new();
    let mut stored_pack = |k: usize, index: usize| {
        let bytes = format!("PACK {k} of snapshot repo {}, as pushed", r.0.0).into_bytes();
        let pid = PackId(Ulid((u128::from(at) << 80) | 0xdd00 | k as u128));
        let key = R2Key::Pack { network, id: pid };
        write(&key.to_string(), &bytes);
        planted.push(json!({
            "pack": key.to_string(),
            "marker": R2Key::committed(key).unwrap().to_string(),
            "sha256": sum(&bytes).hex(),
            "bytes": bytes.len(),
            "index": index,
            "inVault": true,
        }));
        Some(PackRef::Stored { id: pid, checksum: sum(&bytes), bytes: bytes.len() as u64, sites: SiteSet(3) })
    };
    let inline = |k: usize| Some(PackRef::Inline(format!("PACK inline {k}, collected by GC").into_bytes()));
    rows.push(next(&rows, EntryBody::IdBlock(IdBlock::whole(0, 4242).unwrap())));
    rows.push(next(&rows, refs(3, inline(3))));
    rows.push(next(&rows, refs(4, stored_pack(4, 4))));
    rows.push(next(&rows, refs(5, inline(5))));
    rows.push(next(&rows, refs(6, inline(6))));
    rows.push(next(&rows, refs(7, stored_pack(7, 7))));
    // F418: the leader promoted 1 to 7, then archived 1 to 2 whole (`ARCHIVE_FORMAT`) and, once a site day turned
    // inline GC on, 3 to 7 stripped, entry 6's inline pack first under its `Inline` key. Only the source's buckets held
    // the objects; the restore rebuilds them from the vault's rows, entries 3 and 5 among them held stripped.
    let promoted = graftyard_git::pack::Promoted { from: Index(1), to: Index(7), pack: stored_pack(8, 8).unwrap() };
    rows.push(next(&rows, EntryBody::Events(vec![RepoEvent::Promoted(promoted)])));
    let range = |lo: usize, hi: usize| -> Vec<(Index, Timestamp, Vec<u8>)> {
        rows[lo - 1..hi].iter().map(|e| (e.index, e.at, codec::to_bytes(e))).collect()
    };
    let ((whole, wa), _) = graftyard_git::log_archive::archive_object_in(chain, &range(1, 2), false).unwrap();
    let ((cut, ca), inline) = graftyard_git::log_archive::archive_object_in(chain, &range(3, 7), true).unwrap();
    let object = |k: &R2Key, b: &[u8]| json!({ "key": k.to_string(), "sha256": sum(b).hex(), "bytes": b.len() });
    let (archived_to, objects) = (ca.to.0, [object(&wa.key, &whole), object(&ca.key, &cut)]);
    rows.push(next(&rows, EntryBody::Events(vec![RepoEvent::Archived(wa), RepoEvent::Archived(ca)])));
    // The source's fold through `TO`, both tiers snapshotted there as a member's writer does, then on to the last row.
    let mut fold = RepoFold::new(r, AccountId(DbId(OWNER)));
    for e in &rows[..TO as usize] {
        fold.apply_entry(e);
    }
    let mut keys = Vec::new();
    for tier in [Tier::Core, Tier::Metadata] {
        let (store, schema) = match tier {
            Tier::Core => (&mut *fold.core, graftyard_git::tiers::CORE),
            Tier::Metadata => (&mut *fold.meta, graftyard_git::tiers::METADATA),
        };
        let mut job =
            graftyard_fold::SnapshotJob::begin(store, schema, chain, ReleaseId([0; 32]), REPO_FORMAT_V1).unwrap();
        let fold_digest = job.want(store);
        let mut frames = Vec::new();
        while let Some(f) = job.next(store, 500) {
            frames.push(f);
        }
        graftyard_fold::end_snapshot(store, &schema);
        let key = R2Key::Snapshot { chain, tier, from: Index(0), to: Index(TO), digest: fold_digest };
        write(&key.to_string(), &graftyard_fold::encode_frames(&frames));
        keys.push(key.to_string());
    }
    for e in &rows[TO as usize..] {
        fold.apply_entry(e);
    }
    let stored: Vec<Vec<u8>> = rows.iter().map(codec::to_bytes).collect();
    // The install's GC as its sweeper read it a keep after a run that covered every entry (F352): an inline entry goes
    // stripped only once its key is deletable. The vault's copy: those entries as `STRIPPED_ROW` rows, the rest whole,
    // under `stripped/` (the original gone).
    let gc = graftyard_git::gc::GcRead {
        runs: vec![graftyard_git::gc::GcRun {
            index: Index(stored.len() as u64),
            at: Timestamp(at),
            read_at: Index(stored.len() as u64),
            moves: 0,
            pruned: Index(0),
            covered: Index(stored.len() as u64),
            keep: Vec::new(),
            consumed: Vec::new(),
        }],
        archived: Index(stored.len() as u64),
        snapshotted: Index(TO),
        ..Default::default()
    };
    let gone = Timestamp(at + gc.windows.consumed_keep_ms);
    let inline_at = [3u64, 5, 6];
    let stripped = |i: u64| inline_at.contains(&i) && gc.inline_deletable(Index(i), gone);
    // The leader's inline packs the vault's rows still hold (entry 6's); GC took the stripped entries' (3 and 5).
    let (kept, lost): (Vec<_>, Vec<_>) = inline.iter().partition(|(k, _)| match k {
        R2Key::Inline { index, .. } => !stripped(index.0),
        _ => unreachable!("an inline put"),
    });
    let archives = json!({
        "to": archived_to,
        "objects": objects,
        "inline": kept.iter().map(|(k, b)| object(k, b)).collect::<Vec<_>>(),
        "gone": lost.iter().map(|(k, _)| k.to_string()).collect::<Vec<_>>(),
    });
    let mut page = Vec::new();
    for (n, row) in stored.iter().enumerate() {
        let i = n as u64 + 1;
        if stripped(i) {
            let (cut, _) = graftyard_git::inline::strip(row).unwrap();
            export::frame(&mut page, &[&[graftyard_vault::STRIPPED_ROW][..], &cut.encode()].concat());
        } else {
            export::frame(&mut page, row);
        }
    }
    write(&format!("{}entries/{chain}/{:020}-{:020}", graftyard_vault::STRIPPED, 1, stored.len()), &page);
    let tiers = |t: Tier| match t {
        Tier::Core => graftyard_fold::fold_digest(&*fold.core, t).hex(),
        Tier::Metadata => graftyard_fold::fold_digest(&*fold.meta, t).hex(),
    };
    let v = json!({
        "repo": r.0.0,
        "index": stored.len(),
        "held": false,
        "rows": stored.iter().map(|b| sum(b).hex()).collect::<Vec<_>>(),
        "packs": planted,
        "snapshot": { "to": TO, "keys": keys },
        "archives": archives,
        "hex": stored.iter().map(|b| b.iter().map(|x| format!("{x:02x}")).collect::<String>()).collect::<Vec<_>>(),
        "fold": { "core": tiers(Tier::Core), "metadata": tiers(Tier::Metadata) },
    });
    (chain.to_string(), v)
}
