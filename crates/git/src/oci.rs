//! M7-WP14's container registry blobs (`design/SHARED.md`, "Container registry"): an upload's bytes streamed into
//! every placement bucket in equal multipart parts, across as many requests as the client sends, with the SHA-256
//! carried between them, so no layer is held whole and a `PATCH` of the next chunk continues where the last ended.
//!
//! An upload is three things in the buckets: its state (`UploadState`, JSON at `upload_key` in the owner's home bucket),
//! the bytes past its last whole part (`tail_key`, under one part), and one multipart upload of its data key per
//! bucket. `append` adds a request body and `save` keeps the state for the next request; `finish` checks the digest the
//! client named against the bytes' SHA-256 and completes the parts only when they agree, and only once two buckets in
//! two regions hold them (`crate::store::durable_sites`) is a `BlobRecord` written at `blob_key`. Only a blob with a
//! record is served. Generic over `Multipart`, so `mem::MemBucket` tests it natively and `host::R2` runs it on the edge.
//!
//! The import route uploads an archive file or a pack the same way (`workers/edge/src/import.rs`, F256): its state
//! names its own keys (`Keys`) and the completed object's custom metadata, and `finish` writes no registry record.

use graftyard_types::{AccountId, Digest, Region, SiteId};
use serde::{Deserialize, Serialize};
use sha2::digest::generic_array::GenericArray;

use crate::bucket::{Multipart, PartBuf, PutNew, StoreError};
use crate::store::{Copies, PutOutcome, durable_sites};

/// The blob's record: `oci/<owner>/blobs/<hex>`.
pub fn blob_key(owner: AccountId, d: &Digest) -> String {
    format!("oci/{}/blobs/{}", owner.0.0, d.hex())
}

/// The upload's state, in the owner's home bucket.
pub fn upload_key(owner: AccountId, id: &str) -> String {
    format!("oci/{}/uploads/{id}", owner.0.0)
}

fn tail_key(owner: AccountId, id: &str) -> String {
    format!("oci/{}/uploads/{id}.tail", owner.0.0)
}

fn data_key(owner: AccountId, id: &str) -> String {
    format!("oci/{}/data/{id}", owner.0.0)
}

fn journal_key(owner: AccountId, id: &str) -> String {
    format!("oci/{}/uploads/{id}.journal", owner.0.0)
}

const H0: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];

/// SHA-256 that can stop at a 64-byte boundary and go on in a later request: `h` and `len` are what an upload's state
/// keeps, taken only at a whole part's end, which is a block boundary because a part is a whole number of blocks.
#[derive(Clone)]
pub struct Sha {
    h: [u32; 8],
    len: u64,
    buf: [u8; 64],
    n: usize,
}

impl Sha {
    pub fn new() -> Sha {
        Sha::at(H0, 0)
    }

    fn at(h: [u32; 8], len: u64) -> Sha {
        Sha { h, len, buf: [0; 64], n: 0 }
    }

    pub fn update(&mut self, mut b: &[u8]) {
        self.len += b.len() as u64;
        if self.n > 0 {
            let take = (64 - self.n).min(b.len());
            self.buf[self.n..self.n + take].copy_from_slice(&b[..take]);
            self.n += take;
            b = &b[take..];
            if self.n < 64 {
                return;
            }
            sha2::compress256(&mut self.h, &[GenericArray::clone_from_slice(&self.buf)]);
            self.n = 0;
        }
        let whole = b.len() / 64 * 64;
        for block in b[..whole].chunks(64 * 1024) {
            let blocks: Vec<_> = block.as_chunks::<64>().0.iter().map(|c| GenericArray::clone_from_slice(c)).collect();
            sha2::compress256(&mut self.h, &blocks);
        }
        let rest = &b[whole..];
        self.buf[..rest.len()].copy_from_slice(rest);
        self.n = rest.len();
    }

    pub fn finish(mut self) -> Digest {
        let len = self.len;
        let mut pad = vec![0x80u8];
        pad.resize(1 + (119 - self.n) % 64, 0);
        pad.extend_from_slice(&(len * 8).to_be_bytes());
        self.update(&pad);
        debug_assert_eq!(self.n, 0);
        let mut out = [0u8; 32];
        for (o, w) in out.as_chunks_mut::<4>().0.iter_mut().zip(self.h) {
            o.copy_from_slice(&w.to_be_bytes());
        }
        Digest(out)
    }
}

impl Default for Sha {
    fn default() -> Sha {
        Sha::new()
    }
}

/// One bucket's multipart upload of the data: no id until the first whole part, and `failed` once a put to it failed,
/// after which it takes no more of the upload.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Up {
    pub site: SiteId,
    pub id: Option<String>,
    pub etags: Vec<String>,
    pub failed: bool,
}

/// An upload's own keys, for one that is not the registry's: the state at `state` and its tail at `state` plus
/// `.tail` in the home bucket, the bytes completing at `data` (an import's `R2Key::Blob` or `R2Key::Pack`), and the
/// multipart upload id journaled at `journal` in each bucket (an `R2Key::Upload` for a pack, which the sweeper aborts).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Keys {
    pub state: String,
    pub data: String,
    pub journal: String,
}

/// An upload between requests.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UploadState {
    pub owner: AccountId,
    /// The package, so a request under another name cannot continue it.
    pub name: String,
    pub id: String,
    /// The size of every whole part; a multiple of 64.
    pub part: u64,
    /// Bytes in whole parts, put to every bucket still taking the upload.
    pub bytes: u64,
    /// The SHA-256 state after `bytes`.
    pub h: [u32; 8],
    /// Bytes in the tail object, past `bytes`.
    pub tail: u64,
    pub ups: Vec<Up>,
    /// `None` for the registry's keys under `oci/<owner>/`, which `finish` records as a `BlobRecord`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keys: Option<Keys>,
    /// The completed object's custom metadata.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub meta: Vec<(String, String)>,
}

impl UploadState {
    pub fn new(owner: AccountId, name: &str, id: &str, part: usize, sites: &[SiteId]) -> UploadState {
        assert!(part > 0 && part.is_multiple_of(64), "a part is a whole number of SHA-256 blocks");
        let ups = sites.iter().map(|s| Up { site: *s, id: None, etags: Vec::new(), failed: false }).collect();
        UploadState {
            owner,
            name: name.to_owned(),
            id: id.to_owned(),
            part: part as u64,
            bytes: 0,
            h: H0,
            tail: 0,
            ups,
            keys: None,
            meta: Vec::new(),
        }
    }

    fn state_key(&self) -> String {
        self.keys.as_ref().map_or_else(|| upload_key(self.owner, &self.id), |k| k.state.clone())
    }

    fn tail_key(&self) -> String {
        self.keys.as_ref().map_or_else(|| tail_key(self.owner, &self.id), |k| format!("{}.tail", k.state))
    }

    fn data_key(&self) -> String {
        self.keys.as_ref().map_or_else(|| data_key(self.owner, &self.id), |k| k.data.clone())
    }

    fn journal_key(&self) -> String {
        self.keys.as_ref().map_or_else(|| journal_key(self.owner, &self.id), |k| k.journal.clone())
    }

    /// Every byte the upload holds: the client's next chunk starts here.
    pub fn offset(&self) -> u64 {
        self.bytes + self.tail
    }
}

/// A blob's record: where its bytes are and how long they are.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlobRecord {
    pub key: String,
    pub bytes: u64,
    pub sites: Vec<SiteId>,
}

/// Why an upload ended without a blob. Each one aborts the upload, so nothing of it is kept.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    /// 413 `SIZE_INVALID`: one request's body over the cap.
    #[error("over the {0}-byte limit for one request")]
    TooLarge(u64),
    /// 400 `DIGEST_INVALID`: the bytes' SHA-256 is not the digest the client named.
    #[error("the content's digest is not the one named")]
    Digest { got: Digest },
    /// 503: fewer buckets than the two-region rule took the bytes.
    #[error("the blob store could not keep two copies: {0}")]
    Store(String),
}

/// An upload after `append`: the hash at its last whole part and the bytes past it.
pub struct Appended {
    parts: Sha,
    tail: Vec<u8>,
}

impl Appended {
    /// The bytes past the last whole part, which `save` keeps as the tail.
    pub fn tail(&self) -> u64 {
        self.tail.len() as u64
    }
}

/// The buckets an upload is teed to, with their regions, home first.
pub struct Tee<'a, B> {
    pub buckets: &'a [(SiteId, Region, &'a B)],
    pub copies: Copies,
}

impl<B: Multipart> Tee<'_, B> {
    fn bucket(&self, site: SiteId) -> Option<&B> {
        self.buckets.iter().find(|(s, _, _)| *s == site).map(|(_, _, b)| *b)
    }

    fn held(&self, outcomes: impl Iterator<Item = (SiteId, PutOutcome)>) -> Result<Vec<SiteId>, Refused> {
        let r: Vec<_> = outcomes
            .filter_map(|(s, o)| self.buckets.iter().find(|(x, _, _)| *x == s).map(|(_, region, _)| (s, *region, o)))
            .collect();
        let set = durable_sites(&r, self.copies).map_err(|e| Refused::Store(e.to_string()))?;
        Ok(r.iter().map(|(s, _, _)| *s).filter(|s| set.contains(*s)).collect())
    }

    /// Puts one whole part to every bucket still taking the upload, starting its multipart upload at the first part,
    /// then refuses once those left cannot make the two-region rule.
    async fn put_part(&self, st: &mut UploadState, part: &B::Part) -> Result<(), Refused> {
        let n = st.bytes / st.part + 1;
        let n = u16::try_from(n).map_err(|_| Refused::Store("over 65,535 parts".into()))?;
        let (data, journal, meta) = (st.data_key(), st.journal_key(), &st.meta);
        let puts = st.ups.iter().map(|u| async {
            let b = self.bucket(u.site).filter(|_| !u.failed)?;
            let id = match &u.id {
                Some(id) => id.clone(),
                None => b.start_upload(&data, &journal, meta).await.ok()?.ok()?,
            };
            let etag = b.put_part(&data, &id, n, part).await.ok();
            Some((id, etag))
        });
        let results = futures_util::future::join_all(puts).await;
        for (u, r) in st.ups.iter_mut().zip(results) {
            match r {
                Some((id, Some(etag))) if !u.failed => {
                    u.id = Some(id);
                    u.etags.push(etag);
                }
                Some((id, None)) => {
                    u.id = Some(id);
                    u.failed = true;
                }
                _ => u.failed = true,
            }
        }
        let live = st
            .ups
            .iter()
            .map(|u| (u.site, if u.failed { PutOutcome::Failed(String::new()) } else { PutOutcome::Created }));
        self.held(live).map(|_| ())
    }

    /// Aborts every bucket's multipart upload and deletes the state, the tail and the journals: the end of an upload
    /// that left no blob.
    pub async fn abort(&self, home: &B, st: &UploadState) {
        let data = st.data_key();
        for u in &st.ups {
            if let (Some(id), Some(b)) = (&u.id, self.bucket(u.site)) {
                let _ = b.abort_upload(&data, id).await;
                let _ = b.delete(&[st.journal_key()]).await;
            }
        }
        let _ = home.delete(&[st.state_key(), st.tail_key()]).await;
    }

    /// Adds one request body: whole parts go to the buckets as they fill, and what is left past the last one is the
    /// new tail. A body over `cap` bytes is refused, and the caller aborts the upload. The outer `Err` is the body
    /// breaking off; the state is unchanged in the buckets then, as no `save` ran.
    pub async fn append<S, X>(
        &self,
        home: &B,
        st: &mut UploadState,
        body: S,
        cap: u64,
    ) -> Result<Result<Appended, Refused>, X>
    where
        S: futures_util::Stream<Item = Result<Vec<u8>, X>>,
    {
        use futures_util::StreamExt as _;
        let part = st.part as usize;
        let mut tail = match self.tail(home, st).await {
            Ok(t) => t,
            Err(e) => return Ok(Err(Refused::Store(e.0))),
        };
        tail.reserve(part.saturating_sub(tail.len()));
        let mut parts = Sha::at(st.h, st.bytes);
        let mut body = std::pin::pin!(body);
        let mut n = 0u64;
        while let Some(c) = body.next().await {
            let c = c?;
            n += c.len() as u64;
            if n > cap {
                return Ok(Err(Refused::TooLarge(cap)));
            }
            let mut rest = &c[..];
            while !rest.is_empty() {
                let take = (part - tail.len()).min(rest.len());
                tail.extend_from_slice(&rest[..take]);
                rest = &rest[take..];
                if tail.len() == part {
                    let mut p = B::Part::with_capacity(part);
                    p.push(&tail);
                    if let Err(r) = self.put_part(st, &p).await {
                        return Ok(Err(r));
                    }
                    parts.update(&tail);
                    st.bytes += part as u64;
                    st.h = parts.h;
                    tail.clear();
                }
            }
        }
        Ok(Ok(Appended { parts, tail }))
    }

    /// Keeps the upload for its next request: the tail object, then the state.
    pub async fn save(&self, home: &B, st: &mut UploadState, a: &Appended) -> Result<(), StoreError> {
        st.tail = a.tail.len() as u64;
        if !a.tail.is_empty() {
            home.put(&st.tail_key(), &a.tail).await?;
        }
        home.put(&st.state_key(), &serde_json::to_vec(st).expect("state")).await
    }

    /// The bytes past the last whole part, from the tail object.
    async fn tail(&self, home: &B, st: &UploadState) -> Result<Vec<u8>, StoreError> {
        if st.tail == 0 {
            return Ok(Vec::new());
        }
        let t = home.get(&st.tail_key()).await?.ok_or_else(|| StoreError("the tail is gone".into()))?;
        if t.len() as u64 != st.tail {
            return Err(StoreError("the tail is not the state's length".into()));
        }
        Ok(t)
    }

    /// Ends the upload: the SHA-256 of every byte must be `want`; then the tail completes every bucket's upload (or,
    /// for a blob under one part, one whole put that R2 checks against the SHA-256), and the record goes to each bucket
    /// that holds the bytes once two in two regions do. Any refusal aborts the upload.
    pub async fn finish(
        &self,
        home: &B,
        st: &mut UploadState,
        a: Appended,
        want: Digest,
    ) -> Result<BlobRecord, Refused> {
        let total = st.bytes + a.tail.len() as u64;
        let mut all = a.parts.clone();
        all.update(&a.tail);
        let got = all.finish();
        if got != want {
            self.abort(home, st).await;
            return Err(Refused::Digest { got });
        }
        let (data, journal) = (st.data_key(), st.journal_key());
        let mut p = B::Part::with_capacity(a.tail.len());
        p.push(&a.tail);
        let whole = st.bytes == 0;
        let ends = st.ups.iter().map(|u| async {
            let Some(b) = self.bucket(u.site).filter(|_| !u.failed) else {
                return (u.site, PutOutcome::Failed(String::new()));
            };
            let r = if whole {
                match b.put_whole(&data, &p, want, &st.meta).await {
                    Ok(PutNew::Created) => Ok(()),
                    Ok(PutNew::Exists(_)) => Err(StoreError("the data key exists".into())),
                    Err(e) => Err(e),
                }
            } else {
                let id = u.id.as_deref().unwrap_or_default();
                let mut parts: Vec<(u16, String)> =
                    u.etags.iter().enumerate().map(|(i, e)| (i as u16 + 1, e.clone())).collect();
                async {
                    if !a.tail.is_empty() {
                        let n = parts.len() as u16 + 1;
                        parts.push((n, b.put_part(&data, id, n, &p).await?));
                    }
                    b.complete_upload(&data, id, &journal, &parts).await
                }
                .await
            };
            (u.site, r.map_or_else(|e| PutOutcome::Failed(e.0), |()| PutOutcome::Created))
        });
        let ended = futures_util::future::join_all(ends).await;
        let sites = match self.held(ended.into_iter()) {
            Ok(s) => s,
            Err(r) => {
                self.abort(home, st).await;
                return Err(r);
            }
        };
        let record = BlobRecord { key: data, bytes: total, sites: sites.clone() };
        if st.keys.is_some() {
            let _ = home.delete(&[st.state_key(), st.tail_key()]).await;
            return Ok(record);
        }
        let bytes = serde_json::to_vec(&record).expect("record");
        let mut kept = Vec::new();
        for s in &sites {
            let ok = match self.bucket(*s) {
                Some(b) => b.put(&blob_key(st.owner, &want), &bytes).await.is_ok(),
                None => false,
            };
            kept.push((*s, if ok { PutOutcome::Created } else { PutOutcome::Failed(String::new()) }));
        }
        self.held(kept.into_iter())?;
        let _ = home.delete(&[st.state_key(), st.tail_key()]).await;
        Ok(record)
    }

    /// The blob's record from the first bucket that holds one, in placement order. `Err` only when no bucket answered.
    pub async fn record(&self, owner: AccountId, d: &Digest) -> Result<Option<BlobRecord>, StoreError> {
        let mut err = None;
        let mut answered = false;
        for (_, _, b) in self.buckets {
            match b.get(&blob_key(owner, d)).await {
                Ok(Some(v)) => return Ok(serde_json::from_slice(&v).ok()),
                Ok(None) => answered = true,
                Err(e) => err = Some(e),
            }
        }
        match err {
            Some(e) if !answered => Err(e),
            _ => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bucket::Bucket as _;
    use crate::mem::MemBucket;
    use futures_executor::block_on;
    use graftyard_types::DbId;
    use sha2::{Digest as _, Sha256};

    const OWNER: AccountId = AccountId(DbId(77));
    const PART: usize = 128;

    fn sha(b: &[u8]) -> Digest {
        Digest(Sha256::digest(b).into())
    }

    fn bytes(n: usize, seed: u8) -> Vec<u8> {
        (0..n).map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed)).collect()
    }

    struct Bed {
        b: [MemBucket; 3],
    }

    impl Bed {
        fn new() -> Bed {
            Bed { b: [MemBucket::default(), MemBucket::default(), MemBucket::default()] }
        }
        fn tee(&self) -> Vec<(SiteId, Region, &MemBucket)> {
            vec![
                (SiteId(0), Region::Enam, &self.b[0]),
                (SiteId(1), Region::Weur, &self.b[1]),
                (SiteId(2), Region::Apac, &self.b[2]),
            ]
        }
    }

    fn chunks(b: &[u8], n: usize) -> impl futures_util::Stream<Item = Result<Vec<u8>, ()>> {
        futures_util::stream::iter(b.chunks(n.max(1)).map(|c| Ok(c.to_vec())).collect::<Vec<_>>())
    }

    /// Uploads `body` as the requests `split` cuts it into, each streamed in `chunk`-byte reads, saving and reloading
    /// the state between requests as the edge does, then finishes with `want`.
    fn upload(bed: &Bed, body: &[u8], split: &[usize], chunk: usize, want: Digest) -> Result<BlobRecord, Refused> {
        let bs = bed.tee();
        let tee = Tee { buckets: &bs, copies: Copies::TwoRegions };
        let home = &bed.b[0];
        let mut st = UploadState::new(OWNER, "app", "u1", PART, &[SiteId(0), SiteId(1), SiteId(2)]);
        let mut at = 0;
        let mut cuts: Vec<usize> = split.to_vec();
        cuts.push(body.len());
        let mut last = None;
        for end in cuts {
            assert_eq!(st.offset(), at as u64, "each request starts where the last ended");
            let a = block_on(tee.append(home, &mut st, chunks(&body[at..end], chunk), u64::MAX)).unwrap()?;
            block_on(tee.save(home, &mut st, &a)).unwrap();
            let raw = block_on(home.get(&upload_key(OWNER, "u1"))).unwrap().unwrap();
            st = serde_json::from_slice(&raw).unwrap();
            at = end;
            last = Some(a);
        }
        block_on(tee.finish(home, &mut st, last.unwrap(), want))
    }

    fn stored(bed: &Bed, r: &BlobRecord) -> Vec<Vec<u8>> {
        r.sites.iter().map(|s| block_on(bed.b[s.0 as usize].get(&r.key)).unwrap().unwrap()).collect()
    }

    /// The hash carried between requests at part boundaries equals one SHA-256 over every byte, for every length
    /// around a block and a part, and every way of cutting the body into requests and reads.
    #[test]
    fn a_blob_cut_any_way_is_its_bytes_and_their_digest() {
        for len in [0, 1, 63, 64, 65, PART - 1, PART, PART + 1, 3 * PART + 17, 5 * PART] {
            let body = bytes(len, len as u8);
            for (split, chunk) in [(vec![], 7), (vec![len / 3, len / 2], 1000), (vec![len.min(PART + 3)], 64)] {
                let bed = Bed::new();
                let r =
                    upload(&bed, &body, &split, chunk, sha(&body)).unwrap_or_else(|e| panic!("{len} {split:?}: {e}"));
                assert_eq!(r.bytes, len as u64);
                assert_eq!(r.sites.len(), 3);
                for b in stored(&bed, &r) {
                    assert!(b == body, "{len} {split:?}: the stored bytes are the uploaded ones");
                }
                let bs = bed.tee();
                let tee = Tee { buckets: &bs, copies: Copies::TwoRegions };
                assert_eq!(block_on(tee.record(OWNER, &sha(&body))).unwrap(), Some(r));
                // Nothing of the upload is left beside the blob.
                let left = block_on(bed.b[0].list(&format!("oci/{}/uploads/", OWNER.0.0))).unwrap();
                assert!(left.is_empty(), "{len}: {left:?}");
            }
        }
    }

    /// A digest that is not the bytes' is refused with the bytes' own, and nothing is kept: no record, no data, no
    /// open upload.
    #[test]
    fn a_wrong_digest_keeps_nothing() {
        let body = bytes(3 * PART + 5, 1);
        let bed = Bed::new();
        let r = upload(&bed, &body, &[PART + 1], 50, sha(b"other"));
        assert_eq!(r, Err(Refused::Digest { got: sha(&body) }));
        for b in &bed.b {
            let all = block_on(b.list("oci/")).unwrap();
            assert!(all.is_empty(), "{all:?}");
        }
    }

    /// A request over the cap is refused before the bytes past it are put.
    #[test]
    fn a_body_over_the_cap_is_refused() {
        let bed = Bed::new();
        let bs = bed.tee();
        let tee = Tee { buckets: &bs, copies: Copies::TwoRegions };
        let mut st = UploadState::new(OWNER, "app", "u1", PART, &[SiteId(0), SiteId(1), SiteId(2)]);
        let body = bytes(10 * PART, 2);
        let r = block_on(tee.append(&bed.b[0], &mut st, chunks(&body, 100), 2 * PART as u64)).unwrap();
        assert!(matches!(r, Err(Refused::TooLarge(n)) if n == 2 * PART as u64));
        assert!(st.bytes <= 2 * PART as u64, "no part past the cap was put");
    }

    /// An upload with its own keys (an import's) completes at its data key with its metadata, in parts or whole,
    /// keeps its state between requests at its state key, and leaves no registry record and nothing of the upload.
    #[test]
    fn an_upload_with_its_own_keys_completes_at_its_data_key_with_no_record() {
        for len in [PART / 2, 3 * PART + 9] {
            let body = bytes(len, 4);
            let bed = Bed::new();
            let bs = bed.tee();
            let tee = Tee { buckets: &bs, copies: Copies::TwoRegions };
            let home = &bed.b[0];
            let mut st = UploadState::new(OWNER, "import", "f1", PART, &[SiteId(0), SiteId(1), SiteId(2)]);
            let keys =
                Keys { state: "import/7/f1".into(), data: "blob/7/f1".into(), journal: "import/7/f1.journal".into() };
            st.keys = Some(keys);
            st.meta = vec![("chain".into(), "repo:7".into())];
            let half = len / 2;
            let a = block_on(tee.append(home, &mut st, chunks(&body[..half], 100), u64::MAX)).unwrap().unwrap();
            block_on(tee.save(home, &mut st, &a)).unwrap();
            let mut st: UploadState =
                serde_json::from_slice(&block_on(home.get("import/7/f1")).unwrap().unwrap()).unwrap();
            let a = block_on(tee.append(home, &mut st, chunks(&body[half..], 100), u64::MAX)).unwrap().unwrap();
            let r = block_on(tee.finish(home, &mut st, a, sha(&body))).unwrap();
            assert_eq!((r.key.as_str(), r.bytes, r.sites.len()), ("blob/7/f1", len as u64, 3));
            for b in &bed.b {
                assert_eq!(block_on(b.get("blob/7/f1")).unwrap().as_deref(), Some(&body[..]));
                let info = block_on(b.head("blob/7/f1")).unwrap().unwrap();
                assert_eq!(info.meta("chain"), Some("repo:7"), "{len}: the state's metadata");
                assert_eq!(block_on(b.list("oci/")).unwrap(), Vec::new(), "{len}: no registry record");
                assert_eq!(block_on(b.list("import/")).unwrap(), Vec::new(), "{len}: no state, tail or journal");
            }
        }
    }

    /// One bucket failing its parts leaves two in two regions, which is a blob; two failing is a refusal.
    #[test]
    fn two_regions_must_hold_the_bytes() {
        let body = bytes(4 * PART, 3);
        let bed = Bed::new();
        bed.b[2].fail_parts_from(2);
        let r = upload(&bed, &body, &[], 1000, sha(&body)).unwrap();
        assert_eq!(r.sites, [SiteId(0), SiteId(1)]);
        let bed = Bed::new();
        bed.b[1].fail_parts_from(2);
        bed.b[2].fail_parts_from(2);
        assert!(matches!(upload(&bed, &body, &[], 1000, sha(&body)), Err(Refused::Store(_))));
    }
}
