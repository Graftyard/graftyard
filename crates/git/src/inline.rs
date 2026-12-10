//! Inline packs out of archive objects (M7-WP15, F230; `decisions/DECISIONS.md`, "`inline-gc`"). On a chain with GC
//! on, a site whose `GRAFTYARD_INLINE_GC` a site day set archives each entry as a `StrippedRow`
//! (`graftyard_fold::ARCHIVE_FORMAT_STRIPPED`): the entry's digest, a reference to each inline pack it held, and the
//! entry with those packs' bytes taken out. Each pack goes create-only under its own `R2Key::Inline`, which the sweeper
//! deletes once a GC run replaced it (`crate::gc::GcRead::inline_deletable`), so GC reaches an inline push's objects as
//! it reaches a stored pack's.
//!
//! - **Slots.** An entry's packs in `crate::repo::packs_of` order; a slot counts the inline ones only.
//! - **Folds.** No tier writes inline bytes, so a fold applies the stripped entry with the framed digest as `last`
//!   (`graftyard_fold::apply_with`), and every `prev` and fold digest is the member's.
//! - **Rows.** A reader that needs the stored row (the entries endpoint) puts each pack back and checks the entry's
//!   digest (`restore`). One whose pack GC deleted is past retention: the entries endpoint answers 410 for it, or,
//!   to a backfill that asks `stripped=1`, its stripped row (F339).

use graftyard_raft::{EntryBody, LogEntry, codec, digest};
use graftyard_types::Digest;
use sha2::{Digest as _, Sha256};

use crate::pack::PackRef;
use crate::queue::QueueEvent;
use crate::repo::RepoEvent;

// The lifeboat's importer stops a chain on the same first byte the entries endpoint and the vault give a stripped row
// (`graftyard_raft::import::Halt::Stripped`, F347).
const _: () = assert!(crate::export::STRIPPED_ROW == graftyard_raft::import::STRIPPED_ROW);

/// One inline pack taken out of an entry: its slot, and the SHA-256 and length its bytes must have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineRef {
    pub slot: u32,
    pub sha256: Digest,
    pub bytes: u64,
}

/// An archived entry without its inline packs' bytes: the entry's digest, its packs, and the stripped entry's row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StrippedRow {
    pub digest: Digest,
    pub refs: Vec<InlineRef>,
    pub row: Vec<u8>,
}

/// Each pack of `ev` in `packs_of` order.
fn each_pack(ev: &mut RepoEvent, f: &mut dyn FnMut(&mut PackRef)) {
    match ev {
        RepoEvent::Refs { pack, .. } | RepoEvent::TestMerged { pack, .. } | RepoEvent::Merged { pack, .. } => {
            pack.iter_mut().for_each(f)
        }
        RepoEvent::Queue(QueueEvent::GroupBuilt { pack, .. }) => pack.iter_mut().for_each(f),
        RepoEvent::Imported(b) => {
            for it in &mut b.items {
                each_pack(&mut it.event, f);
            }
        }
        _ => {}
    }
}

/// Each inline pack of `e`, by slot, with `f` given its bytes to take or fill.
fn each_inline(e: &mut LogEntry<RepoEvent>, mut f: impl FnMut(u32, &mut Vec<u8>)) {
    let EntryBody::Events(evs) = &mut e.body else { return };
    let mut slot = 0u32;
    for ev in evs {
        each_pack(ev, &mut |p| {
            if let PackRef::Inline(b) = p {
                f(slot, b);
                slot += 1;
            }
        });
    }
}

fn sha(b: &[u8]) -> Digest {
    Digest(Sha256::digest(b).into())
}

/// Inline packs taken out of an entry, by slot.
pub type Taken = Vec<(u32, Vec<u8>)>;

/// A stored row as a `StrippedRow`, and the inline packs it took out, by slot. An empty inline pack stays in the row.
pub fn strip(row: &[u8]) -> Result<(StrippedRow, Taken), String> {
    let mut e: LogEntry<RepoEvent> = codec::from_bytes(row).map_err(|e| e.to_string())?;
    let d = digest(&e);
    let mut packs = Vec::new();
    each_inline(&mut e, |slot, b| {
        if !b.is_empty() {
            packs.push((slot, std::mem::take(b)));
        }
    });
    let refs = packs.iter().map(|(slot, b)| InlineRef { slot: *slot, sha256: sha(b), bytes: b.len() as u64 }).collect();
    Ok((StrippedRow { digest: d, refs, row: codec::to_bytes(&e) }, packs))
}

/// The stored row of `s`, with each pack `get` answers for its slot put back: `Ok(None)` when a pack is gone, and an
/// error when one is not the bytes the reference names or the entry is not the one the digest names.
pub fn restore(s: &StrippedRow, mut get: impl FnMut(u32) -> Option<Vec<u8>>) -> Result<Option<Vec<u8>>, String> {
    let mut e: LogEntry<RepoEvent> = codec::from_bytes(&s.row).map_err(|e| e.to_string())?;
    let (mut gone, mut bad) = (false, None);
    each_inline(&mut e, |slot, b| {
        let Some(r) = s.refs.iter().find(|r| r.slot == slot) else { return };
        match get(slot) {
            None => gone = true,
            Some(got) if got.len() as u64 != r.bytes || sha(&got) != r.sha256 => {
                bad = Some(format!("inline pack {slot} is not the bytes the archive names"))
            }
            Some(got) => *b = got,
        }
    });
    if let Some(b) = bad {
        return Err(b);
    }
    if gone {
        return Ok(None);
    }
    if digest(&e) != s.digest {
        return Err(format!("entry {} does not match its archived digest", e.index.0));
    }
    Ok(Some(codec::to_bytes(&e)))
}

impl StrippedRow {
    /// The entry as the archive holds it, without its inline packs, and the digest a fold takes as `last`.
    pub fn entry(&self) -> Result<(LogEntry<RepoEvent>, Digest), String> {
        Ok((codec::from_bytes(&self.row).map_err(|e| e.to_string())?, self.digest))
    }

    /// The digest, a count, each reference (slot, SHA-256, length), then the stripped row.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(34 + 44 * self.refs.len() + self.row.len());
        out.extend_from_slice(&self.digest.0);
        out.extend_from_slice(&(self.refs.len() as u16).to_be_bytes());
        for r in &self.refs {
            out.extend_from_slice(&r.slot.to_be_bytes());
            out.extend_from_slice(&r.sha256.0);
            out.extend_from_slice(&r.bytes.to_be_bytes());
        }
        out.extend_from_slice(&self.row);
        out
    }

    pub fn decode(b: &[u8]) -> Result<StrippedRow, String> {
        let short = || "a stripped archive row is cut short".to_string();
        let digest = Digest(b.get(..32).ok_or_else(short)?.try_into().expect("32"));
        let n = u16::from_be_bytes(b.get(32..34).ok_or_else(short)?.try_into().expect("2")) as usize;
        let mut at = 34;
        let mut refs = Vec::with_capacity(n);
        for _ in 0..n {
            let r = b.get(at..at + 44).ok_or_else(short)?;
            refs.push(InlineRef {
                slot: u32::from_be_bytes(r[..4].try_into().expect("4")),
                sha256: Digest(r[4..36].try_into().expect("32")),
                bytes: u64::from_be_bytes(r[36..].try_into().expect("8")),
            });
            at += 44;
        }
        Ok(StrippedRow { digest, refs, row: b[at..].to_vec() })
    }
}

/// An archive row of `format` as a fold reads it: the entry and the digest it takes as `last` (`None` for a stored
/// row, whose own digest it is).
pub fn archived_entry(format: u16, row: &[u8]) -> Result<(LogEntry<RepoEvent>, Option<Digest>), String> {
    if format == graftyard_fold::ARCHIVE_FORMAT_STRIPPED {
        let (e, d) = StrippedRow::decode(row)?.entry()?;
        return Ok((e, Some(d)));
    }
    Ok((codec::from_bytes(row).map_err(|e| e.to_string())?, None))
}

#[cfg(test)]
mod tests {
    use graftyard_raft::{Term, TierSet};
    use graftyard_types::{Index, RequestId, Timestamp, Ulid};
    use smallvec::SmallVec;

    use super::*;

    fn refs(n: u128, pack: Option<PackRef>) -> RepoEvent {
        RepoEvent::Refs { push: RequestId(Ulid(n)), actor: None, updates: Vec::new(), pack }
    }

    fn row(events: Vec<RepoEvent>) -> Vec<u8> {
        codec::to_bytes(&LogEntry {
            term: Term(2),
            index: Index(9),
            prev: Digest([3; 32]),
            format: crate::repo::REPO_FORMAT_V1,
            tiers: TierSet::CORE,
            at: Timestamp(5),
            requests: SmallVec::new(),
            extend: None,
            body: graftyard_raft::EntryBody::<RepoEvent>::Events(events),
        })
    }

    /// Strip takes every non-empty inline pack out by slot, and restore puts back the stored row byte for byte, checks
    /// the entry against its digest, and answers gone for a pack GC deleted. A stored pack and an empty one stay.
    #[test]
    fn a_stripped_row_restores_byte_for_byte_and_names_each_pack() {
        let stored = PackRef::Stored {
            id: crate::PackId(Ulid(7)),
            checksum: Digest([1; 32]),
            bytes: 3,
            sites: Default::default(),
        };
        let r = row(vec![
            refs(1, Some(PackRef::Inline(b"PACK one".to_vec()))),
            refs(2, Some(stored)),
            refs(3, Some(PackRef::Inline(Vec::new()))),
            refs(4, Some(PackRef::Inline(b"PACK two!".to_vec()))),
        ]);
        let want: LogEntry<RepoEvent> = codec::from_bytes(&r).unwrap();
        let (s, packs) = strip(&r).unwrap();
        assert_eq!(s.digest, digest(&want));
        assert_eq!(packs, vec![(0, b"PACK one".to_vec()), (2, b"PACK two!".to_vec())]);
        assert_eq!(s.refs.iter().map(|r| (r.slot, r.bytes)).collect::<Vec<_>>(), vec![(0, 8), (2, 9)]);
        assert!(s.row.len() + 17 <= r.len(), "the bytes left the row");
        let back = StrippedRow::decode(&s.encode()).unwrap();
        assert_eq!(back, s);
        let get = |slot: u32| packs.iter().find(|p| p.0 == slot).map(|p| p.1.clone());
        assert_eq!(restore(&back, get).unwrap(), Some(r.clone()));
        assert_eq!(restore(&back, |slot| (slot == 0).then(|| b"PACK one".to_vec())).unwrap(), None, "slot 2 gone");
        assert!(restore(&back, |_| Some(b"PACK two!".to_vec())).is_err(), "slot 0's bytes are not slot 2's");
        let (e, d) = archived_entry(graftyard_fold::ARCHIVE_FORMAT_STRIPPED, &s.encode()).unwrap();
        assert_eq!((d, e.index, e.prev), (Some(digest(&want)), Index(9), want.prev));
        assert_ne!(digest(&e), digest(&want), "the stripped entry is not the stored one");
        let (e1, d1) = archived_entry(graftyard_fold::ARCHIVE_FORMAT, &r).unwrap();
        assert_eq!((e1, d1), (want, None));

        // The entries endpoint's read of the same entry from a version 1 object and a version 2 one: both serve the
        // stored row; v2 answers 410 `INLINE_GONE` once a pack is gone, and fails on bytes that are not the pack's.
        let chain = graftyard_types::ChainId::Repo(graftyard_types::RepoId(graftyard_types::DbId(1)));
        let read = |format: u16, body: &[u8], keys: &dyn Fn(&crate::R2Key) -> Option<Vec<u8>>| {
            let mut obj = graftyard_fold::archive_header_of(format);
            graftyard_fold::encode_archive_row(body, &mut obj);
            let mut a = crate::export::ArchiveRows::new(Index(9), Index(9), Index(9), 1);
            a.push(&obj).unwrap();
            a.restore_rows(chain, keys, false)
        };
        let key = |k: &crate::R2Key| match k {
            crate::R2Key::Inline { index: Index(9), slot, .. } => get(*slot),
            _ => None,
        };
        assert_eq!(read(graftyard_fold::ARCHIVE_FORMAT, &r, &|_| None), Ok(vec![(Index(9), r.clone())]));
        assert_eq!(read(graftyard_fold::ARCHIVE_FORMAT_STRIPPED, &s.encode(), &key), Ok(vec![(Index(9), r.clone())]));
        match read(graftyard_fold::ARCHIVE_FORMAT_STRIPPED, &s.encode(), &|_| None) {
            Err(Ok(e)) => assert!(e.status() == 410 && e.message().contains(crate::export::INLINE_GONE), "{e:?}"),
            other => panic!("{other:?}"),
        }
        // F339: a backfill's read (`stripped=1`) takes the gone entry as `STRIPPED_ROW` and its `StrippedRow`, and a
        // whole one as stored; bad bytes are still an error.
        let read_stripped = |keys: &dyn Fn(&crate::R2Key) -> Option<Vec<u8>>| {
            let mut obj = graftyard_fold::archive_header_of(graftyard_fold::ARCHIVE_FORMAT_STRIPPED);
            graftyard_fold::encode_archive_row(&s.encode(), &mut obj);
            let mut a = crate::export::ArchiveRows::new(Index(9), Index(9), Index(9), 1);
            a.push(&obj).unwrap();
            a.restore_rows(chain, keys, true)
        };
        let cut = [&[crate::export::STRIPPED_ROW][..], &s.encode()].concat();
        assert_eq!(read_stripped(&|_| None), Ok(vec![(Index(9), cut)]));
        assert_eq!(read_stripped(&key), Ok(vec![(Index(9), r.clone())]));
        let wrong = |_: &crate::R2Key| Some(b"PACK one".to_vec());
        assert!(matches!(read(graftyard_fold::ARCHIVE_FORMAT_STRIPPED, &s.encode(), &wrong), Err(Err(_))));
    }
}
