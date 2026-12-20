//! The bytes of an `R2Key::Archive` object (`design/DESIGN.md`, Shape, "Packs"): a header, then each archived log entry
//! as the member stores it, its `graftyard_raft::codec` row, behind a 4-byte big-endian length. A reader streams the
//! object a range at a time and holds one entry, as `InstallSnapshot`'s loader and the fold audit do.

/// The first bytes of every archive object, then a format version.
const MAGIC: &[u8; 8] = b"gyfarch\0";
/// Each row as the member stores it.
pub const ARCHIVE_FORMAT: u16 = 1;
/// M7-WP15 (F230, the lead's ruling of 2026-12-08): each row framed with the entry's digest and stored without its
/// inline packs' bytes, which live under their own keys until GC deletes them (`graftyard_git::log_archive`,
/// `StrippedRow`). Written only on a site whose `GRAFTYARD_INLINE_GC` a site day set.
pub const ARCHIVE_FORMAT_STRIPPED: u16 = 2;
/// The header's length: where the first entry starts.
pub const ARCHIVE_HEADER: usize = 10;

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ArchiveError {
    #[error("not an archive object")]
    Magic,
    #[error("archive format {0} is not one this release reads")]
    Format(u16),
}

pub fn archive_header() -> Vec<u8> {
    archive_header_of(ARCHIVE_FORMAT)
}

/// The header of an archive object in `format`.
pub fn archive_header_of(format: u16) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    out.extend_from_slice(&format.to_be_bytes());
    out
}

/// Checks an archive object's first `ARCHIVE_HEADER` bytes: its format.
pub fn check_archive_header(b: &[u8]) -> Result<u16, ArchiveError> {
    if b.len() < ARCHIVE_HEADER || &b[..8] != MAGIC {
        return Err(ArchiveError::Magic);
    }
    match u16::from_be_bytes([b[8], b[9]]) {
        v @ (ARCHIVE_FORMAT | ARCHIVE_FORMAT_STRIPPED) => Ok(v),
        v => Err(ArchiveError::Format(v)),
    }
}

pub fn encode_archive_row(row: &[u8], out: &mut Vec<u8>) {
    out.extend_from_slice(&(row.len() as u32).to_be_bytes());
    out.extend_from_slice(row);
}

/// Splits the complete rows off the front of `buf`, which starts at a row boundary: the rows, how many bytes they
/// used, and, when not even one row is complete, the bytes the next row needs.
pub fn decode_archive_some(buf: &[u8]) -> (Vec<&[u8]>, usize, Option<usize>) {
    let mut at = 0;
    let mut out = Vec::new();
    while buf.len() >= at + 4 {
        let n = u32::from_be_bytes(buf[at..at + 4].try_into().expect("4")) as usize;
        // `at + 4 + n` can overflow a 32-bit usize for a forged length; the body's length cannot.
        let body = &buf[at + 4..];
        if body.len() < n {
            break;
        }
        out.push(&body[..n]);
        // Cannot overflow: `at + 4 + n <= buf.len()`.
        at += 4 + n;
    }
    let need = if out.is_empty() && buf.len() >= 4 {
        Some(4usize.saturating_add(u32::from_be_bytes(buf[..4].try_into().expect("4")) as usize))
    } else {
        None
    };
    (out, at, need)
}

/// F404: a non-repository chain's `Archived` (`decisions/DECISIONS.md`, "`log-keep`"), which each blob-fold family
/// carries as its own event variant. The fold keeps nothing of it, so no fold's bytes change: every member keeps the
/// committed ones in its `log_snapshots` and `archive_keys` tables instead (`workers/site/src/logkeep.rs`).
/// - `Snapshot`: the group fold as of entry `to`, in the object `R2Key::Snapshot { chain, tier: Core, from: 0, to,
///   digest }`: `codec::to_bytes` of `(to_at, config, id_block, fold bytes)`, put create-only in two buckets first.
/// - `Range`: entries `from..=to` in the archive object `R2Key::Archive { chain, from, to, digest }`, as a
///   repository's archive object holds them, likewise put first, on the way to the committed snapshot at `snapshot`.
///   Members truncate their stored log below `to` only through the range that ends at its snapshot, once they can HEAD
///   its key in two buckets, so a member whose next entry is gone installs that snapshot.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum LogArchived {
    Snapshot {
        chain: graftyard_types::ChainId,
        to: graftyard_types::Index,
        to_at: graftyard_types::Timestamp,
        digest: graftyard_types::Digest,
    },
    Range {
        chain: graftyard_types::ChainId,
        from: graftyard_types::Index,
        to: graftyard_types::Index,
        from_at: graftyard_types::Timestamp,
        to_at: graftyard_types::Timestamp,
        digest: graftyard_types::Digest,
        snapshot: graftyard_types::Index,
    },
}

impl LogArchived {
    /// A follower's check, the only refusal the event adds: a snapshot of an entry, or a range of at least one entry
    /// whose times do not run backwards and that ends at or below its snapshot. Which range comes next is the leader's
    /// choice from the rows every member keeps alike, and a member truncates only through the range that ends at its
    /// snapshot, so a range out of order truncates nothing it should not.
    pub fn check(&self) -> Result<(), Box<str>> {
        match self {
            LogArchived::Snapshot { to, .. } if to.0 == 0 => Err("a snapshot of no entry".into()),
            LogArchived::Range { from, to, from_at, to_at, snapshot, .. }
                if from.0 == 0 || to < from || to_at < from_at || to > snapshot =>
            {
                Err(format!("archived {from:?}..={to:?} toward {snapshot:?} is not a range of entries").into())
            }
            _ => Ok(()),
        }
    }

    /// Whether members truncate their stored log below this range's `to`: only a range that ends at its snapshot.
    pub fn truncates(&self) -> bool {
        matches!(self, LogArchived::Range { to, snapshot, .. } if to == snapshot)
    }

    /// The canonical bytes a family's `Record::encode` writes after the variant's tag.
    pub fn encode(&self, out: &mut Vec<u8>) {
        crate::canon::write(out, self);
    }
}

/// The object a `LogArchived::Snapshot` names: the fold's bytes as of `to`, with entry `to`'s time and the committed
/// config and id block there, which an install needs and the log below `to` no longer gives. A leader writes it
/// (`workers/site/src/logkeep.rs`), and `graftyard restore apply` writes it again from the restored rows (F413).
pub fn kept_snapshot_bytes(
    to_at: graftyard_types::Timestamp,
    config: Option<&(graftyard_types::Index, graftyard_raft::GroupConfig)>,
    id_block: Option<graftyard_raft::IdBlock>,
    fold: &[u8],
) -> Vec<u8> {
    graftyard_raft::codec::to_bytes(&(to_at, config, id_block, fold))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_split_at_any_cut_and_a_short_buffer_names_what_it_needs() {
        let mut b = archive_header();
        for r in [&b"one"[..], b"", b"three!"] {
            encode_archive_row(r, &mut b);
        }
        assert_eq!(check_archive_header(&b), Ok(ARCHIVE_FORMAT));
        assert_eq!(check_archive_header(&archive_header_of(ARCHIVE_FORMAT_STRIPPED)), Ok(ARCHIVE_FORMAT_STRIPPED));
        assert_eq!(check_archive_header(&archive_header_of(3)), Err(ArchiveError::Format(3)));
        assert_eq!(check_archive_header(b"gyfsnap\0\0\x01"), Err(ArchiveError::Magic));
        let body = &b[ARCHIVE_HEADER..];
        let (rows, used, need) = decode_archive_some(body);
        assert_eq!(rows, [&b"one"[..], b"", b"three!"]);
        assert_eq!((used, need), (body.len(), None));
        let (rows, used, need) = decode_archive_some(&body[..5]);
        assert_eq!((rows.len(), used, need), (0, 0, Some(7)));
        let (rows, used, _) = decode_archive_some(&body[..12]);
        assert_eq!((rows, used), (vec![&b"one"[..], b""], 11));
    }

    /// A corrupted R2 object's length prefix near `u32::MAX` once overflowed `at + 4 + n` on wasm32 and panicked.
    #[test]
    fn a_forged_length_reads_as_incomplete() {
        let mut b = vec![0xFF; 4];
        b.extend_from_slice(b"abc");
        let (rows, used, need) = decode_archive_some(&b);
        assert_eq!((rows.len(), used), (0, 0));
        assert_eq!(need, Some(4usize.saturating_add(0xFFFF_FFFF)));
    }
}
