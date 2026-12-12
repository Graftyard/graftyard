//! Refolds a repository chain from genesis, natively, over its archive objects alone, and prints each tier's
//! `fold_digest` at the asked indexes: BF-87's "every fold still rebuilds from genesis with the same digests"
//! (`build/BUILD-PLAN.md`, M7-WP15), read against the leader's own digests (`/fold {"tiers": true, "at": to}`).
//!
//!   cargo run --release -p graftyard-git --example refold -- <repo id> <owner account id> <dir> <index>...
//!
//! `dir` holds the chain's `archive/` objects as files named by their keys' last segment
//! (`{from}-{to}-{digest}`), each starting with the archive header, in format 1 or 2 (`ARCHIVE_FORMAT_STRIPPED`: the
//! row without its inline packs' bytes, framed with the entry's own digest). Their ranges must run from entry 1 with
//! no gap. Prints one JSON line per asked index: `{"index", "core", "metadata"}`, the digests hex, and exits 1 on any
//! entry the fold refuses.

use graftyard_fold::{ARCHIVE_HEADER, MemStore, apply_with, check_archive_header, decode_archive_some, fold_digest};
use graftyard_git::tiers::{CORE, METADATA, RepoTiers};
use graftyard_types::{AccountId, DbId, RepoId, Tier};

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a.len() < 4 {
        eprintln!("usage: refold <repo id> <owner account id> <dir> <index>...");
        std::process::exit(2);
    }
    let tiers = RepoTiers {
        repo: RepoId(DbId(a[0].parse().expect("repo id"))),
        owner: AccountId(DbId(a[1].parse().expect("owner"))),
    };
    let mut want: Vec<u64> = a[3..].iter().map(|s| s.parse().expect("index")).collect();
    want.sort_unstable();
    let mut files: Vec<(u64, u64, std::path::PathBuf)> = std::fs::read_dir(&a[2])
        .expect("dir")
        .map(|e| e.expect("entry").path())
        .map(|p| {
            let n = p.file_name().unwrap().to_string_lossy().into_owned();
            let mut it = n.split('-');
            let from = it.next().unwrap().parse().expect("from");
            let to = it.next().unwrap().parse().expect("to");
            (from, to, p)
        })
        .collect();
    files.sort();
    let (mut core, mut meta) = (MemStore::of(CORE), MemStore::of(METADATA));
    let mut next = 1u64;
    let mut formats = [0u32; 3];
    for (from, to, p) in &files {
        if *from != next {
            eprintln!("{}: starts at {from} where {next} was next", p.display());
            std::process::exit(1);
        }
        let b = std::fs::read(p).expect("read");
        let format = check_archive_header(&b).unwrap_or_else(|e| {
            eprintln!("{}: {e}", p.display());
            std::process::exit(1)
        });
        formats[format as usize] += 1;
        let (rows, _, _) = decode_archive_some(&b[ARCHIVE_HEADER..]);
        for r in rows {
            let (e, d) = graftyard_git::inline::archived_entry(format, r).unwrap_or_else(|e| {
                eprintln!("{}: {e}", p.display());
                std::process::exit(1)
            });
            if e.index.0 != next {
                eprintln!("{}: entry {} where {next} was next", p.display(), e.index.0);
                std::process::exit(1);
            }
            let d = d.unwrap_or_else(|| graftyard_raft::digest(&e));
            for (tier, store) in [(Tier::Core, &mut core), (Tier::Metadata, &mut meta)] {
                if let Err(err) = apply_with(&tiers, store, tier, &e, d) {
                    eprintln!("entry {next}, {tier:?}: {err}");
                    std::process::exit(1);
                }
            }
            if want.first() == Some(&next) {
                want.remove(0);
                println!(
                    "{{\"index\": {next}, \"core\": \"{}\", \"metadata\": \"{}\"}}",
                    hex(&fold_digest(&core, Tier::Core).0),
                    hex(&fold_digest(&meta, Tier::Metadata).0)
                );
            }
            next += 1;
        }
        if next != to + 1 {
            eprintln!("{}: ends at {} where its key says {to}", p.display(), next - 1);
            std::process::exit(1);
        }
    }
    eprintln!(
        "refolded entries 1 to {} from {} objects (format 1: {}, format 2: {})",
        next - 1,
        files.len(),
        formats[1],
        formats[2]
    );
    if !want.is_empty() {
        eprintln!("never reached: {want:?}");
        std::process::exit(1);
    }
}
