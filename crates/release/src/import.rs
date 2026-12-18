//! The signed import file (`design/DESIGN.md`, "Install operations", Import; `decisions/DECISIONS.md`,
//! "`import-route`"): what the customer signs, offline, so the edge's `POST /api/graftyard/v1/release/import` commits a
//! request file of `graftyard import ghes` as the operator. It names the install, when it was signed, the file's name,
//! and the SHA-256 of each request's JSON text in file order. The edge takes a request only at its signed position and
//! only within `IMPORT_FRESH` of the signature, and commits it under `import_rid(file digest, position)`, so a call
//! sent again, whole or in part, joins each committed row instead of committing it again.
//!
//! Stored form: `b"graftyard/import-file/1"`, the install's ULID (16 bytes, big-endian), the signing time (u64 ms),
//! the file's name (u16 length, UTF-8), a count (u32) and each request's SHA-256 (32 bytes), a count (u32) and each
//! file's repository (i64) and SHA-256, then the customer key's Ed25519 signature (64 bytes) over everything before it.
//! A file whose git steps name packs (`ImportFile::packs`) is `b"graftyard/import-file/2"`, with a count (u32) and each
//! pack's repository (i64), its step's position (u32) and its SHA-256 after the files. A file that names no pack keeps
//! the `/1` form byte for byte, so every file signed before packs still verifies.

use ed25519_dalek::{SigningKey, VerifyingKey};
use graftyard_types::{DbId, Digest, RepoId, Timestamp, Ulid};
use sha2::Digest as _;

use crate::{InstallId, KeyId};

pub const IMPORT_DOMAIN: &[u8] = b"graftyard/import-file/1";
/// The domain of a file that signs packs (`ImportFile::packs`).
pub const IMPORT_DOMAIN_PACKS: &[u8] = b"graftyard/import-file/2";
/// The domain of a file's digest and of the request ids drawn from it.
pub const IMPORT_RID_DOMAIN: &[u8] = b"graftyard/import-rid/1";
/// How long after its signing the edge takes a file: half of `graftyard_raft::REQUEST_RETENTION` (48 h), so every
/// row a call committed from the file is still in its chain's `request` table when the same file comes again, and a
/// replay joins it. A file past it is refused, and a new signature over the same requests draws the same ids
/// [inference: a row is kept 48 h from its entry's time, which is at or after the signing less `CLOCK_SKEW`].
pub const IMPORT_FRESH_MS: u64 = 24 * 3600 * 1000;
/// How far ahead of the edge's clock a signing time may be (`graftyard_identity::stateless::CLOCK_SKEW`).
pub const IMPORT_SKEW_MS: u64 = 60 * 1000;
/// The most requests one file signs [guess: an import's steps at 64 items each, with room; the statement is 32 bytes
/// a request and rides every call].
pub const IMPORT_FILE_MAX: usize = 20_000;
/// The most requests one call carries [guess: each commits in turn inside one call].
pub const IMPORT_PAGE_MAX: usize = 32;
/// The most request text one call carries [guess: well under every plan's 100 MB body limit and an isolate's memory];
/// a single request over it goes alone. A file's bytes go in a call of their own.
pub const IMPORT_PAGE_BYTES: usize = 8 << 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportFile {
    pub install: InstallId,
    /// When the customer signed it (ms since the epoch).
    pub issued: Timestamp,
    /// The request file's name, such as `requests.json`, for the operator's reading only.
    pub name: String,
    /// Each request's SHA-256 over its JSON text as sent, in file order.
    pub requests: Vec<Digest>,
    /// Each file a request names, by its repository and SHA-256.
    pub blobs: Vec<(RepoId, Digest)>,
    /// Each pack over `INLINE_MAX` a git step names (`pack_file`): its repository, the step's position, and the pack's
    /// SHA-256. The import route uploads only these, and fills only that step with one.
    pub packs: Vec<(RepoId, u32, Digest)>,
}

/// The SHA-256 of one request's JSON text.
pub fn request_digest(text: &[u8]) -> Digest {
    Digest(sha2::Sha256::digest(text).into())
}

impl ImportFile {
    /// The bytes the signature covers.
    pub fn signed_bytes(&self) -> Vec<u8> {
        let mut out = if self.packs.is_empty() { IMPORT_DOMAIN } else { IMPORT_DOMAIN_PACKS }.to_vec();
        out.extend_from_slice(&self.install.0.0.to_be_bytes());
        out.extend_from_slice(&self.issued.0.to_be_bytes());
        out.extend_from_slice(&(self.name.len() as u16).to_be_bytes());
        out.extend_from_slice(self.name.as_bytes());
        out.extend_from_slice(&(self.requests.len() as u32).to_be_bytes());
        for d in &self.requests {
            out.extend_from_slice(&d.0);
        }
        out.extend_from_slice(&(self.blobs.len() as u32).to_be_bytes());
        for (r, d) in &self.blobs {
            out.extend_from_slice(&r.0.0.to_be_bytes());
            out.extend_from_slice(&d.0);
        }
        if !self.packs.is_empty() {
            out.extend_from_slice(&(self.packs.len() as u32).to_be_bytes());
            for (r, k, d) in &self.packs {
                out.extend_from_slice(&r.0.0.to_be_bytes());
                out.extend_from_slice(&k.to_be_bytes());
                out.extend_from_slice(&d.0);
            }
        }
        out
    }

    /// The stored form, signed with the customer key's seed.
    pub fn sign(&self, seed: &[u8; 32]) -> Vec<u8> {
        let mut out = self.signed_bytes();
        let sig = ed25519_dalek::Signer::sign(&SigningKey::from_bytes(seed), &out);
        out.extend_from_slice(&sig.to_bytes());
        out
    }

    /// Decodes a stored file and checks its signature under `customer`. Strict: trailing bytes are refused.
    pub fn verify(bytes: &[u8], customer: &KeyId) -> Result<ImportFile, String> {
        let body = bytes.len().checked_sub(64).map(|n| &bytes[..n]).ok_or("shorter than a signature")?;
        let sig = ed25519_dalek::Signature::from_bytes(bytes[body.len()..].try_into().expect("64 bytes"));
        let vk = VerifyingKey::from_bytes(&customer.0).map_err(|_| "not an Ed25519 key")?;
        vk.verify_strict(body, &sig).map_err(|_| "the customer key's signature does not verify")?;
        let (rest, packed) = match (body.strip_prefix(IMPORT_DOMAIN), body.strip_prefix(IMPORT_DOMAIN_PACKS)) {
            (Some(r), _) => (r, false),
            (_, Some(r)) => (r, true),
            _ => return Err("not a graftyard/import-file/1 or /2".into()),
        };
        let take = |r: &mut &[u8], n: usize| -> Result<Vec<u8>, String> {
            let (a, b) = r.split_at_checked(n).ok_or("truncated")?;
            *r = b;
            Ok(a.to_vec())
        };
        let mut r = rest;
        let install = InstallId(Ulid(u128::from_be_bytes(take(&mut r, 16)?.try_into().expect("16"))));
        let issued = Timestamp(u64::from_be_bytes(take(&mut r, 8)?.try_into().expect("8")));
        let len = u16::from_be_bytes(take(&mut r, 2)?.try_into().expect("2")) as usize;
        let name = String::from_utf8(take(&mut r, len)?).map_err(|_| "a name that is not UTF-8")?;
        let n = u32::from_be_bytes(take(&mut r, 4)?.try_into().expect("4")) as usize;
        if n > IMPORT_FILE_MAX {
            return Err(format!("{n} requests, over {IMPORT_FILE_MAX}"));
        }
        let requests = take(&mut r, n * 32)?.as_chunks::<32>().0.iter().map(|c| Digest(*c)).collect();
        let b = u32::from_be_bytes(take(&mut r, 4)?.try_into().expect("4")) as usize;
        let files =
            take(&mut r, b.checked_mul(40).ok_or("too many files")?).map_err(|_| format!("{b} files, truncated"))?;
        let repo = |c: &[u8]| RepoId(DbId(i64::from_be_bytes(c[..8].try_into().expect("8"))));
        let blobs =
            files.as_chunks::<40>().0.iter().map(|c| (repo(c), Digest(c[8..].try_into().expect("32")))).collect();
        let mut packs = Vec::new();
        if packed {
            let n = u32::from_be_bytes(take(&mut r, 4)?.try_into().expect("4")) as usize;
            let all = take(&mut r, n.checked_mul(44).ok_or("too many packs")?)
                .map_err(|_| format!("{n} packs, truncated"))?;
            packs = all
                .as_chunks::<44>()
                .0
                .iter()
                .map(|c| {
                    (
                        repo(c),
                        u32::from_be_bytes(c[8..12].try_into().expect("4")),
                        Digest(c[12..].try_into().expect("32")),
                    )
                })
                .collect();
            if packs.is_empty() {
                return Err("a graftyard/import-file/2 that names no pack".into());
            }
        }
        if !r.is_empty() {
            return Err(format!("{} bytes past the file's end", r.len()));
        }
        Ok(ImportFile { install, issued, name, requests, blobs, packs })
    }

    /// Whether the edge takes the file now: signed for this install, and no older than `IMPORT_FRESH_MS` nor newer
    /// than `IMPORT_SKEW_MS` ahead of `now`.
    pub fn check(&self, install: InstallId, now: Timestamp) -> Result<(), String> {
        if self.install != install {
            return Err(format!("the file is signed for install {}, not this one", self.install));
        }
        if self.issued.0 > now.0 + IMPORT_SKEW_MS {
            return Err("the file is signed in the future".into());
        }
        if now.0.saturating_sub(self.issued.0) > IMPORT_FRESH_MS {
            return Err(format!(
                "the file was signed more than {} h ago: sign it again, which draws the same request ids",
                IMPORT_FRESH_MS / 3_600_000
            ));
        }
        Ok(())
    }

    /// The file's digest, over its requests alone: a new signature over the same requests has the same one.
    pub fn digest(&self) -> Digest {
        let mut h = sha2::Sha256::new();
        h.update(IMPORT_RID_DOMAIN);
        h.update((self.requests.len() as u32).to_be_bytes());
        for d in &self.requests {
            h.update(d.0);
        }
        Digest(h.finalize().into())
    }

    /// The request id of the file's `k`th request: 80 bits of the file's digest and `k`, at time 0, so the same
    /// request of the same file draws the same id under every signature and on every call.
    pub fn rid(&self, k: usize) -> Ulid {
        let h = sha2::Sha256::new()
            .chain_update(IMPORT_RID_DOMAIN)
            .chain_update(self.digest().0)
            .chain_update((k as u64).to_be_bytes());
        Ulid::new(Timestamp(0), h.finalize()[..10].try_into().expect("10 bytes"))
    }

    /// The pack the file signed for the step at position `k`: its repository and SHA-256.
    pub fn pack_at(&self, k: usize) -> Option<(RepoId, Digest)> {
        self.packs.iter().find(|(_, at, _)| *at as usize == k).map(|(r, _, d)| (*r, *d))
    }

    /// The position of the step whose pack the file signed as (`repo`, `sha256`).
    pub fn pack_step(&self, repo: RepoId, sha256: Digest) -> Option<usize> {
        self.packs.iter().find(|(r, _, d)| (*r, *d) == (repo, sha256)).map(|(_, k, _)| *k as usize)
    }

    /// Checks one call's page: `texts` are the requests at `from`, `from + 1`, ..., each the text the file signed
    /// there, at most `IMPORT_PAGE_MAX` of them and `IMPORT_PAGE_BYTES` in all unless there is only one.
    pub fn page(&self, from: usize, texts: &[&[u8]]) -> Result<(), String> {
        if texts.is_empty() || texts.len() > IMPORT_PAGE_MAX {
            return Err(format!("{} requests in one call: 1 to {IMPORT_PAGE_MAX}", texts.len()));
        }
        let bytes: usize = texts.iter().map(|t| t.len()).sum();
        if texts.len() > 1 && bytes > IMPORT_PAGE_BYTES {
            return Err(format!("{bytes} bytes of requests in one call, over {IMPORT_PAGE_BYTES}"));
        }
        if from.checked_add(texts.len()).is_none_or(|e| e > self.requests.len()) {
            return Err(format!("{} requests from {from} run past the file's {}", texts.len(), self.requests.len()));
        }
        for (i, t) in texts.iter().enumerate() {
            if request_digest(t) != self.requests[from + i] {
                return Err(format!("request {} is not the one the file signed there", from + i));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::public_key;

    fn file(texts: &[&str]) -> ImportFile {
        ImportFile {
            install: InstallId(Ulid(7 << 80)),
            issued: Timestamp(1_800_000_000_000),
            name: "owner.json".into(),
            requests: texts.iter().map(|t| request_digest(t.as_bytes())).collect(),
            blobs: vec![(RepoId(DbId(42)), Digest([3; 32])), (RepoId(DbId(-1)), Digest([4; 32]))],
            packs: Vec::new(),
        }
    }

    #[test]
    fn a_file_verifies_only_under_its_key_and_unaltered() {
        let f = file(&["a", "bc", "def"]);
        let b = f.sign(&[9; 32]);
        assert_eq!(ImportFile::verify(&b, &public_key(&[9; 32])), Ok(f.clone()));
        assert!(ImportFile::verify(&b, &public_key(&[8; 32])).is_err(), "another customer key");
        for at in [IMPORT_DOMAIN.len() + 3, IMPORT_DOMAIN.len() + 17, b.len() - 70, b.len() - 64 - 33] {
            let mut t = b.clone();
            t[at] ^= 1;
            assert!(ImportFile::verify(&t, &public_key(&[9; 32])).is_err(), "byte {at} altered");
        }
        let mut long = b.clone();
        long.insert(b.len() - 64, 0);
        assert!(ImportFile::verify(&long, &public_key(&[9; 32])).is_err(), "trailing bytes");
    }

    /// A file that names no pack is the `/1` form byte for byte as signed before packs existed, so an earlier file still
    /// verifies; one that names packs is `/2` and signs each pack's repository, step and SHA-256.
    #[test]
    fn a_file_signs_its_packs_and_one_without_keeps_the_first_form() {
        let one = file(&["a", "b"]);
        let mut first = IMPORT_DOMAIN.to_vec();
        first.extend_from_slice(&one.install.0.0.to_be_bytes());
        first.extend_from_slice(&one.issued.0.to_be_bytes());
        first.extend_from_slice(&10u16.to_be_bytes());
        first.extend_from_slice(b"owner.json");
        first.extend_from_slice(&2u32.to_be_bytes());
        one.requests.iter().for_each(|d| first.extend_from_slice(&d.0));
        first.extend_from_slice(&2u32.to_be_bytes());
        for (r, d) in &one.blobs {
            first.extend_from_slice(&r.0.0.to_be_bytes());
            first.extend_from_slice(&d.0);
        }
        assert_eq!(one.signed_bytes(), first, "the /1 form as signed before packs");
        let two = ImportFile { packs: vec![(RepoId(DbId(42)), 1, Digest([5; 32]))], ..one.clone() };
        let b = two.sign(&[9; 32]);
        assert!(b.starts_with(IMPORT_DOMAIN_PACKS));
        assert_eq!(ImportFile::verify(&b, &public_key(&[9; 32])), Ok(two.clone()));
        assert_eq!((two.pack_at(1), two.pack_at(0)), (Some((RepoId(DbId(42)), Digest([5; 32]))), None));
        assert_eq!(two.pack_step(RepoId(DbId(42)), Digest([5; 32])), Some(1));
        assert_eq!(two.pack_step(RepoId(DbId(43)), Digest([5; 32])), None, "another repository's");
        assert_eq!(two.pack_step(RepoId(DbId(42)), Digest([6; 32])), None, "other bytes");
        assert_eq!(two.rid(1), one.rid(1), "a pack changes no request id");
        for at in [b.len() - 64 - 1, b.len() - 64 - 33] {
            let mut t = b.clone();
            t[at] ^= 1;
            assert!(ImportFile::verify(&t, &public_key(&[9; 32])).is_err(), "byte {at} of the pack altered");
        }
    }

    #[test]
    fn the_edge_takes_a_file_only_for_its_install_and_while_fresh() {
        let f = file(&["a"]);
        let at = f.issued;
        assert_eq!(f.check(f.install, at), Ok(()));
        assert!(f.check(InstallId(Ulid(8 << 80)), at).unwrap_err().contains("not this one"));
        assert_eq!(f.check(f.install, Timestamp(at.0 + IMPORT_FRESH_MS)), Ok(()), "at the window's end");
        assert!(f.check(f.install, Timestamp(at.0 + IMPORT_FRESH_MS + 1)).is_err(), "one ms past it");
        assert_eq!(f.check(f.install, Timestamp(at.0 - IMPORT_SKEW_MS)), Ok(()), "a clock behind by the skew");
        assert!(f.check(f.install, Timestamp(at.0 - IMPORT_SKEW_MS - 1)).is_err(), "signed in the future");
    }

    #[test]
    fn a_page_is_taken_only_at_its_signed_position() {
        let f = file(&["a", "bc", "def"]);
        assert_eq!(f.page(1, &[b"bc", b"def"]), Ok(()));
        assert!(f.page(0, &[b"bc", b"a"]).is_err(), "reordered");
        assert!(f.page(1, &[b"bc", b"dex"]).is_err(), "altered");
        assert!(f.page(2, &[b"def", b"g"]).is_err(), "past the file");
        assert!(f.page(usize::MAX, &[b"a"]).is_err(), "an overflowing position");
        assert!(f.page(0, &[]).is_err(), "an empty page");
        let many = file(&vec!["x"; IMPORT_PAGE_MAX + 1]);
        assert_eq!(many.page(0, &vec![b"x".as_slice(); IMPORT_PAGE_MAX]), Ok(()));
        assert!(many.page(0, &vec![b"x".as_slice(); IMPORT_PAGE_MAX + 1]).is_err(), "one request too many");
        let big = vec![b'x'; IMPORT_PAGE_BYTES];
        let two = ImportFile { requests: vec![request_digest(&big), request_digest(b"y")], ..file(&[]) };
        assert_eq!(two.page(0, &[&big]), Ok(()), "one request over the bytes goes alone");
        assert!(two.page(0, &[&big, b"y"]).is_err(), "two over the bytes");
    }

    #[test]
    fn a_request_id_is_drawn_from_the_requests_and_position_alone() {
        let f = file(&["a", "bc"]);
        let again = ImportFile { issued: Timestamp(f.issued.0 + 5_000), name: "renamed.json".into(), ..f.clone() };
        assert_eq!((f.rid(0), f.rid(1)), (again.rid(0), again.rid(1)), "a new signature draws the same ids");
        assert_ne!(f.rid(0), f.rid(1));
        assert_ne!(f.rid(0), file(&["a", "bd"]).rid(0), "another file's first request");
        assert_eq!(f.rid(0).time(), Timestamp(0));
    }
}
