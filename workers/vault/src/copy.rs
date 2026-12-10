//! F242: copies that resume. A pass copies a pack or a snapshot object into a multipart upload a part at a time and
//! checks it as it streams; when the pass's budget runs out at a part boundary, the upload's id, its parts, and the
//! check's state go into `VaultState::copying`, and the next pass reads on from there (`?from=`) instead of from byte
//! 0. So an object of any size is copied over as many passes as it takes, and no pass outlives its CPU limit.
//!
//! - **Packs** are checked against the entry's `PackRef` checksum and length (`PackCheck`); the SHA-256 state at a
//!   part boundary is kept (`ShaMid`), so the next pass hashes only what it reads.
//! - **Snapshots** are listed (`?list=1`) and each object copied raw (`?key=&from=`). Each object must be a frame
//!   stream of its key's tier whose rows fold to its trailer (`graftyard_fold::FrameCheck`), whose trailer names the
//!   key's chain, tier, index, and digest, which also refuses one cut short or run long. The check's state is kept at
//!   the last whole frame (`Checked::Snapshot`), at or below the uploaded bytes: the next pass reads from that frame,
//!   checks again up to the uploaded bytes, and uploads only what follows.
//! - An upload completes only once its check passed. A failed check, or a 404 or 410, aborts it, so a bad or partial
//!   copy never becomes an object the lock would keep. An upload error or a 5xx aborts it too, and the copy starts
//!   over at its next turn, so one failing object never holds the others; a read error mid-body keeps it, to resume.

use graftyard_fold::{FrameCheck, FrameCheckCursor, decode_some, frames_header};
use graftyard_git::R2Key;
use graftyard_git::export;
use graftyard_types::{ChainId, Digest, Index, Tier, Timestamp};
use serde::{Deserialize, Serialize};
use sha2::digest::generic_array::GenericArray;

use crate::{Chunks, Copied, Copy, Got, Host, PackCheck, Taken, pack_key, snapshot_of, taken};

/// A copy a pass stopped at a part boundary, for the next pass to read on from (`VaultState::copying`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Copying {
    pub copy: Copy,
    /// The object being written: the pack's key, or one of the snapshot's objects.
    pub key: String,
    pub len: u64,
    /// The multipart upload, once its first part went up.
    pub upload: Option<String>,
    /// Each uploaded part's number and etag: part n holds bytes `(n - 1) * part ..n * part` (`Host::part_bytes`).
    pub parts: Vec<(u16, String)>,
    pub check: Checked,
}

/// A copy's check at its uploaded bytes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Checked {
    Pack(ShaMid),
    /// The frame check up to `at`, the end of the last whole frame read, at or below the uploaded bytes.
    Snapshot {
        at: u64,
        frames: FrameCheckCursor,
    },
}

/// A SHA-256 between passes: its state after `len` bytes, and the bytes past the last whole block.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShaMid {
    pub state: [u32; 8],
    pub len: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tail: Vec<u8>,
}

const H0: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];

/// SHA-256 whose state a pass stores and the next one resumes (`ShaMid`), which `sha2::Sha256` cannot export.
#[derive(Clone, Debug)]
pub struct Sha(ShaMid);

impl Default for Sha {
    fn default() -> Self {
        Sha(ShaMid { state: H0, len: 0, tail: Vec::with_capacity(64) })
    }
}

impl Sha {
    pub fn resume(m: &ShaMid) -> Sha {
        Sha(m.clone())
    }

    pub fn mid(&self) -> ShaMid {
        self.0.clone()
    }

    fn blocks(state: &mut [u32; 8], b: &[u8]) {
        for block in b.as_chunks::<64>().0 {
            sha2::compress256(state, std::slice::from_ref(GenericArray::from_slice(block)));
        }
    }

    pub fn update(&mut self, mut b: &[u8]) {
        let m = &mut self.0;
        m.len += b.len() as u64;
        if !m.tail.is_empty() {
            let n = (64 - m.tail.len()).min(b.len());
            m.tail.extend_from_slice(&b[..n]);
            b = &b[n..];
            if m.tail.len() < 64 {
                return;
            }
            Sha::blocks(&mut m.state, &m.tail);
            m.tail.clear();
        }
        let whole = b.len() / 64 * 64;
        Sha::blocks(&mut m.state, &b[..whole]);
        m.tail.extend_from_slice(&b[whole..]);
    }

    pub fn finalize(self) -> [u8; 32] {
        let ShaMid { mut state, len, mut tail } = self.0;
        tail.push(0x80);
        while tail.len() % 64 != 56 {
            tail.push(0);
        }
        tail.extend_from_slice(&(len * 8).to_be_bytes());
        Sha::blocks(&mut state, &tail);
        let mut out = [0u8; 32];
        for (o, w) in out.as_chunks_mut::<4>().0.iter_mut().zip(state) {
            *o = w.to_be_bytes();
        }
        out
    }
}

fn schema(t: Tier) -> graftyard_fold::Schema {
    match t {
        Tier::Core => graftyard_git::tiers::CORE,
        Tier::Metadata => graftyard_git::tiers::METADATA,
    }
}

/// A snapshot object's check as it streams: the frame header, then whole frames into `FrameCheck`. `at` is the
/// object offset of `buf`'s first byte, the end of the last whole frame.
struct SnapCheck {
    key: (ChainId, Tier, Index, Digest),
    fc: FrameCheck,
    at: u64,
    buf: Vec<u8>,
}

impl SnapCheck {
    fn push(&mut self, mut b: &[u8]) -> Result<(), String> {
        let head = frames_header();
        while (self.at as usize) < head.len() {
            let Some((&x, rest)) = b.split_first() else { return Ok(()) };
            if x != head[self.at as usize] {
                return Err("not a frame stream of this format".into());
            }
            (self.at, b) = (self.at + 1, rest);
        }
        self.buf.extend_from_slice(b);
        let (frames, used) = decode_some(&self.buf).map_err(|e| e.to_string())?;
        for f in &frames {
            self.fc.frame(f).map_err(|e| e.to_string())?;
        }
        self.buf.drain(..used);
        self.at += used as u64;
        Ok(())
    }

    fn finish(self) -> Result<(), String> {
        if !self.buf.is_empty() {
            return Err(format!("{} bytes after the last whole frame", self.buf.len()));
        }
        let tr = self.fc.finish().map_err(|e| e.to_string())?;
        let (chain, tier, to, digest) = self.key;
        if (tr.chain, tr.tier, tr.to, tr.fold_digest) != (chain, tier, to, digest) {
            return Err(format!(
                "the trailer names {} {:?} at {} digest {}, the key {chain} {tier:?} at {} digest {}",
                tr.chain,
                tr.tier,
                tr.to.0,
                tr.fold_digest.hex(),
                to.0,
                digest.hex()
            ));
        }
        Ok(())
    }
}

enum Check {
    Pack(PackCheck),
    Snap(Box<SnapCheck>),
}

impl Check {
    fn of(c: &Copying) -> Result<Check, String> {
        match (&c.copy, &c.check) {
            (Copy::Pack { checksum, bytes, .. }, Checked::Pack(mid)) => {
                Ok(Check::Pack(PackCheck::resume(*checksum, *bytes, mid)))
            }
            (Copy::Snapshot { .. }, Checked::Snapshot { at, frames }) => {
                let Ok(R2Key::Snapshot { chain, tier, to, digest, .. }) = c.key.parse::<R2Key>() else {
                    return Err(format!("{} is not a snapshot key", c.key));
                };
                let fc = FrameCheck::resume(schema(tier), frames.clone());
                Ok(Check::Snap(Box::new(SnapCheck { key: (chain, tier, to, digest), fc, at: *at, buf: Vec::new() })))
            }
            _ => Err(format!("state/vault: the copy of {} has another kind's check", c.key)),
        }
    }

    /// The first byte to read: past the uploaded bytes for a pack, the last whole frame for a snapshot.
    fn from(&self) -> u64 {
        match self {
            Check::Pack(p) => p.seen(),
            Check::Snap(s) => s.at,
        }
    }

    fn push(&mut self, b: &[u8]) -> Result<(), String> {
        match self {
            Check::Pack(p) => match p.push(b) {
                true => Ok(()),
                false => Err(format!("more than the entry's {} bytes", p.bytes())),
            },
            Check::Snap(s) => s.push(b),
        }
    }

    fn save(&self) -> Checked {
        match self {
            Check::Pack(p) => Checked::Pack(p.mid()),
            Check::Snap(s) => Checked::Snapshot { at: s.at, frames: s.fc.cursor() },
        }
    }

    fn finish(self) -> Result<(), String> {
        match self {
            Check::Pack(p) => p.done(),
            Check::Snap(s) => s.finish(),
        }
    }
}

/// What `object` did: the copy's outcome, or stopped at a part boundary with its state kept.
enum Flow {
    Done(Copied),
    Suspended,
}

async fn abort<H: Host>(h: &H, c: &Copying) {
    if let Some(u) = &c.upload {
        h.up_abort(&c.key, u).await;
    }
}

/// Uploads `buf` as the copy's next part, starting the upload with its first part.
async fn part<H: Host>(h: &H, c: &mut Copying, buf: Vec<u8>) -> Result<(), String> {
    let sha = match &c.copy {
        Copy::Pack { checksum, .. } => Some(*checksum),
        Copy::Snapshot { .. } => None,
    };
    let upload = match &c.upload {
        Some(u) => u.clone(),
        None => {
            let u = h.up_start(&c.key, sha.as_ref()).await?;
            c.upload = Some(u.clone());
            u
        }
    };
    let n = c.parts.len() as u16 + 1;
    let etag = h.up_part(&c.key, &upload, n, buf).await?;
    c.parts.push((n, etag));
    Ok(())
}

/// Copies one object from `path` (its query without `from`) into its key, from where `slot`'s copy stopped, until it
/// is done or `deadline` passes at a part boundary. `slot` keeps the copy only to resume it.
async fn object<H: Host>(h: &H, slot: &mut Option<Copying>, path: &str, deadline: Timestamp) -> Result<Flow, String> {
    let mut c = slot.take().expect("a copy to run");
    let size = h.part_bytes() as u64;
    let done = c.parts.len() as u64 * size;
    let mut check = Check::of(&c)?;
    let mut pos = check.from();
    let mut body = match h.open(&format!("{path}&from={pos}")).await? {
        Ok(b) => b,
        // Gone, or a 5xx: the copy starts over at its next turn, so one failing object never holds the others.
        Err(s) => {
            abort(h, &c).await;
            return Ok(Flow::Done(Copied::Status(s)));
        }
    };
    // One part at a time, allocated at its size: a buffer grown by doubling held half again more (F344).
    let mut buf = Vec::with_capacity(size as usize);
    while let Some(chunk) = body.next().await {
        let chunk = match chunk {
            Ok(b) => b,
            Err(e) => {
                *slot = Some(c);
                return Err(e);
            }
        };
        let mut chunk = &chunk[..];
        while !chunk.is_empty() {
            // Up to the uploaded bytes (checked again, not uploaded), then a part at a time.
            let edge = if pos < done { done } else { (pos / size + 1) * size };
            let (now, rest) = chunk.split_at(((edge - pos) as usize).min(chunk.len()));
            if let Err(e) = check.push(now) {
                abort(h, &c).await;
                return Ok(Flow::Done(Copied::Corrupt(format!("{}: {e}", c.key))));
            }
            if pos >= done {
                buf.extend_from_slice(now);
            }
            (pos, chunk) = (pos + now.len() as u64, rest);
            if buf.len() as u64 == size {
                let full = std::mem::replace(&mut buf, Vec::with_capacity(size as usize));
                if let Err(e) = part(h, &mut c, full).await {
                    abort(h, &c).await;
                    return Err(format!("{}: {e}", c.key));
                }
                c.check = check.save();
                if h.now() >= deadline {
                    *slot = Some(c);
                    return Ok(Flow::Suspended);
                }
            }
        }
    }
    if let Err(e) = check.finish() {
        abort(h, &c).await;
        return Ok(Flow::Done(Copied::Corrupt(format!("{}: {e}", c.key))));
    }
    if (!buf.is_empty() || c.parts.is_empty())
        && let Err(e) = part(h, &mut c, buf).await
    {
        abort(h, &c).await;
        return Err(format!("{}: {e}", c.key));
    }
    let upload = c.upload.clone().expect("a part went up");
    let Err(e) = h.up_complete(&c.key, &upload, &c.parts).await else { return Ok(Flow::Done(Copied::Stored)) };
    // A lock rule refuses completing an upload whose key an earlier pass already wrote, which is the same object only
    // if `taken` says so.
    let sha = match &c.copy {
        Copy::Pack { checksum, .. } => Some(*checksum),
        Copy::Snapshot { .. } => None,
    };
    match taken(h.head(&c.key).await?, c.len, sha.as_ref()) {
        Taken::Same => Ok(Flow::Done(Copied::Exists)),
        Taken::Different(why) => Ok(Flow::Done(Copied::Corrupt(format!("{} holds another object: {why}", c.key)))),
        Taken::Absent => {
            abort(h, &c).await;
            Err(format!("{}: {e}", c.key))
        }
    }
}

/// Copies `c`, resuming `copying` when it is `c`'s, until it is done or `deadline` passes; `copying` then holds what
/// is left (`Copied::Suspended`), or the copy whose read broke off (`Err`), to resume. After any other outcome it is
/// `None`.
pub(crate) async fn copy<H: Host>(
    h: &H,
    copying: &mut Option<Copying>,
    c: &Copy,
    deadline: Timestamp,
) -> Result<Copied, String> {
    let mut slot = copying.take().filter(|p| p.copy == *c);
    let out = match c {
        Copy::Pack { network, id, checksum, bytes } => {
            if slot.is_none() {
                let key = pack_key(*network, *id);
                match taken(h.head(&key).await?, *bytes, Some(checksum)) {
                    Taken::Same => return Ok(Copied::Exists),
                    Taken::Different(why) => return Ok(Copied::Corrupt(format!("{key} holds another object: {why}"))),
                    Taken::Absent => {}
                }
                // A pack of at most one part goes up in one put (`decisions/DECISIONS.md`, "`vault-copy-put`").
                if *bytes <= h.part_bytes() as u64 {
                    let path = format!("packs/{id}?network={}&from=0", network.0.0);
                    return whole(h, &key, &path, *checksum, *bytes).await;
                }
                let check = Checked::Pack(Sha::default().mid());
                slot = Some(Copying { copy: c.clone(), key, len: *bytes, upload: None, parts: Vec::new(), check });
            }
            let path = format!("packs/{id}?network={}", network.0.0);
            match object(h, &mut slot, &path, deadline).await {
                Ok(Flow::Done(o)) => Ok(o),
                Ok(Flow::Suspended) => Ok(Copied::Suspended),
                Err(e) => Err(e),
            }
        }
        Copy::Snapshot { chain, at } => snapshot(h, &mut slot, *chain, *at, deadline).await,
    };
    *copying = slot;
    out
}

/// Reads a pack of at most one part whole from `path`, checks it against the entry's checksum and length, and puts
/// it create-only in one request: three subrequests where a multipart upload takes five. A read that breaks off is
/// an error, as a multipart copy's is, and the copy starts again at its next turn; nothing was uploaded.
async fn whole<H: Host>(h: &H, key: &str, path: &str, checksum: Digest, bytes: u64) -> Result<Copied, String> {
    let mut body = match h.open(path).await? {
        Ok(b) => b,
        Err(s) => return Ok(Copied::Status(s)),
    };
    let mut check = PackCheck::new(checksum, bytes);
    let mut buf = Vec::with_capacity(bytes as usize);
    while let Some(chunk) = body.next().await {
        let chunk = chunk.map_err(|e| format!("{key}: {e}"))?;
        if !check.push(&chunk) {
            return Ok(Copied::Corrupt(format!("{key}: more than the entry's {bytes} bytes")));
        }
        buf.extend_from_slice(&chunk);
    }
    if let Err(e) = check.done() {
        return Ok(Copied::Corrupt(format!("{key}: {e}")));
    }
    let refused = match h.put_create(key, buf, &checksum).await {
        Ok(true) => return Ok(Copied::Stored),
        Ok(false) => None,
        Err(e) => Some(e),
    };
    // A lock or the precondition refused it: the same object only if `taken` says so.
    match taken(h.head(key).await?, bytes, Some(&checksum)) {
        Taken::Same => Ok(Copied::Exists),
        Taken::Different(why) => Ok(Copied::Corrupt(format!("{key} holds another object: {why}"))),
        Taken::Absent => Err(format!("{key}: {}", refused.unwrap_or_else(|| "refused, and nothing is there".into()))),
    }
}

async fn snapshot<H: Host>(
    h: &H,
    slot: &mut Option<Copying>,
    chain: ChainId,
    at: Index,
    deadline: Timestamp,
) -> Result<Copied, String> {
    let listing = format!("chains/{chain}/snapshots?at={}&list=1", at.0);
    let body = match h.get(&listing).await? {
        Got::Ok { body, .. } => body,
        // As an object's read: the copy starts over at its next turn.
        got @ (Got::Status(_) | Got::InlineGone) => {
            if let Some(c) = slot.take() {
                abort(h, &c).await;
            }
            return Ok(Copied::Status(if let Got::Status(s) = got { s } else { 410 }));
        }
    };
    let mut listed = Vec::new();
    for line in export::unframe(&body)? {
        let (key, len) = export::parse_listing(&line).ok_or("a snapshot listing line that does not parse")?;
        listed.push((key.to_string(), len));
    }
    // An object the listing no longer names: its upload is dropped, as the snapshot it belonged to.
    if let Some(c) = slot.as_ref()
        && !listed.iter().any(|(k, len)| *k == c.key && *len == c.len)
    {
        abort(h, c).await;
        *slot = None;
    }
    let mut out = Copied::Exists;
    for (key, len) in listed {
        if !snapshot_of(&key, chain) {
            if let Some(c) = slot.take() {
                abort(h, &c).await;
            }
            return Ok(Copied::Corrupt(format!("{key} is not a snapshot of {chain}")));
        }
        if slot.as_ref().is_none_or(|c| c.key != key) {
            // A snapshot key names its range and digest, so an object of the listed length there is it.
            match taken(h.head(&key).await?, len, None) {
                Taken::Same => continue,
                Taken::Different(why) => return Ok(Copied::Corrupt(format!("{key} holds another object: {why}"))),
                Taken::Absent => {}
            }
            let tier = match key.parse::<R2Key>() {
                Ok(R2Key::Snapshot { tier, .. }) => tier,
                _ => unreachable!("snapshot_of parsed it"),
            };
            let check = Checked::Snapshot { at: 0, frames: FrameCheck::new(schema(tier)).cursor() };
            if let Some(old) = slot.take() {
                abort(h, &old).await;
            }
            *slot =
                Some(Copying { copy: Copy::Snapshot { chain, at }, key, len, upload: None, parts: Vec::new(), check });
        }
        let key = &slot.as_ref().expect("set").key;
        let path = format!("chains/{chain}/snapshots?at={}&key={key}", at.0);
        match object(h, slot, &path, deadline).await? {
            Flow::Suspended => return Ok(Copied::Suspended),
            Flow::Done(Copied::Stored) => out = Copied::Stored,
            Flow::Done(Copied::Exists) => {}
            Flow::Done(other) => return Ok(other),
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest as _, Sha256};

    /// The resumable SHA-256 matches `sha2` on any split, across a stored state taken at any point.
    #[test]
    fn a_resumed_sha_matches_the_whole_digest() {
        let body: Vec<u8> = (0..1000u32).map(|i| (i * 7 + i / 13) as u8).collect();
        for len in [0, 1, 55, 56, 63, 64, 65, 128, 1000] {
            let want: [u8; 32] = Sha256::digest(&body[..len]).into();
            for step in [1, 7, 64, 100, 1000] {
                for cut in [0, len / 3, len] {
                    let mut a = Sha::default();
                    for c in body[..cut].chunks(step) {
                        a.update(c);
                    }
                    let stored = serde_json::to_vec(&a.mid()).unwrap();
                    let mut b = Sha::resume(&serde_json::from_slice(&stored).unwrap());
                    for c in body[cut..len].chunks(step) {
                        b.update(c);
                    }
                    assert_eq!(b.finalize(), want, "len {len} step {step} cut {cut}");
                }
            }
        }
    }
}
