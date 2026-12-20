//! The vault Worker's pass (`graftyard_vault::pass`) against a model install served by the export endpoints' own rules
//! (`graftyard_git::export::serve`), with a vault bucket that enforces 35-day bucket locks: every chain's every entry is
//! kept exactly once, `Release` and `Ids` included, every stored pack and snapshot an entry names is copied and
//! checked, chains first carried past index 1 are filled, and a pack is deleted only `RESTORE_WINDOW` after the
//! install's GC deleted it.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};

use futures_executor::block_on;
use graftyard_fold::{
    Meta, Row, SnapshotFrame, SnapshotTrailer, Stored as Rowed, Val, add_row, digest_with, encode_frames,
};
use graftyard_git::export::{
    self, ChangeBatch, ExportError, ExportObject, ExportSource, FeedPosition, FeedState, Route, StoredLog,
};
use graftyard_git::gc::{Collect, GcEvent, REPO_FORMAT_GC_GUARD};
use graftyard_git::pack::{Archived, Compacted, PackId, PackRef, Promoted};
use graftyard_git::repo::{REPO_FORMAT_V1, RepoEvent};
use graftyard_git::{CONSUMED_KEEP, R2Key};
use graftyard_raft::{EntryBody, Format, LogEntry, Term, TierSet, codec};
use graftyard_types::{
    AccountId, ChainId, DbId, Digest, Index, NetworkId, ReleaseId, RepoId, RequestId, SiteSet, Tier, Timestamp,
    TokenShard, Ulid,
};
use graftyard_vault::{
    COPY_STATE_KEY, Chunks, CopyState, Got, Held, Hold, Host, LEASE_MS, LOCK_DAYS, Lease, PASS_BUDGET_MS, Report,
    STATE_KEY, Taken, VaultState, copies, copies_until, pass, pass_until, taken,
};
use sha2::{Digest as _, Sha256};
use smallvec::SmallVec;

const DAY: u64 = 86_400_000;
const T0: u64 = 1_800_000_000_000;

fn repo(n: i64) -> ChainId {
    ChainId::Repo(RepoId(DbId(n)))
}

fn sum(b: &[u8]) -> Digest {
    Digest(Sha256::digest(b).into())
}

fn entry(i: u64, at: u64, events: Vec<RepoEvent>) -> Vec<u8> {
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

fn stored(id: PackId, bytes: &[u8]) -> PackRef {
    PackRef::Stored { id, checksum: sum(bytes), bytes: bytes.len() as u64, sites: SiteSet(7) }
}

fn push(i: u64, pack: Option<PackRef>) -> RepoEvent {
    RepoEvent::Refs { push: RequestId(Ulid(u128::from(i))), actor: None, updates: Vec::new(), pack }
}

/// A snapshot object as a member writes it: a frame stream of `rows` rows of `chain`'s core tier at `to`, ten to a
/// frame, whose trailer folds to the digest its key names. `rows` 0 is an empty tier.
fn snapshot_object(chain: ChainId, to: u64, rows: u64) -> (R2Key, Vec<u8>) {
    tier_object(chain, Tier::Core, to, rows)
}

/// `snapshot_object` of either tier.
fn tier_object(chain: ChainId, tier: Tier, to: u64, rows: u64) -> (R2Key, Vec<u8>) {
    let schema = if tier == Tier::Core { graftyard_git::tiers::CORE } else { graftyard_git::tiers::METADATA };
    let table = schema.tables.iter().find(|t| !t.key.is_empty()).unwrap().name;
    let all: Vec<Row> = (0..rows)
        .map(|n| Row {
            key: vec![Val::Int(n as i64)],
            written: Index(1),
            cols: vec![Val::Text(format!("{chain} {n}").into())],
        })
        .collect();
    let mut sum = [0u8; 32];
    for r in &all {
        add_row(&mut sum, table, &r.key, &Rowed { written: r.written, cols: r.cols.clone() });
    }
    let meta = Meta {
        applied: Index(to),
        term: Term(1),
        at: Timestamp(T0),
        last: Digest([9; 32]),
        sum,
        snap: None,
        snap_sum: [0; 32],
    };
    let digest = digest_with(&schema, &meta, &sum);
    let mut frames: Vec<SnapshotFrame> =
        all.chunks(10).map(|c| SnapshotFrame::Rows { table: table.into(), rows: c.to_vec() }).collect();
    frames.push(SnapshotFrame::End(SnapshotTrailer {
        chain,
        tier,
        to: Index(to),
        term: Term(1),
        entry: Digest([9; 32]),
        at: Timestamp(T0),
        fold_digest: digest,
        release: ReleaseId([1; 32]),
        format: Format { family: 0x20, version: 1 },
        rows,
    }));
    (R2Key::Snapshot { chain, tier, from: Index(0), to: Index(to), digest }, encode_frames(&frames))
}

/// The install, as its followers, buckets, and feed hold it. `first` is a chain's first stored index (archived and
/// dropped below it unless `archived`).
#[derive(Default)]
struct Install {
    logs: BTreeMap<ChainId, Vec<Vec<u8>>>,
    first: BTreeMap<ChainId, (u64, bool)>,
    objects: BTreeMap<FeedPosition, Vec<u8>>,
    state: FeedState,
    snapshots: BTreeMap<R2Key, Vec<u8>>,
    /// Pack bytes by id, its network, and the bytes it serves (another value: a corrupt copy).
    packs: BTreeMap<PackId, (NetworkId, Vec<u8>)>,
    /// Packs marked committed whose bytes are in no bucket: 410.
    lost: BTreeSet<PackId>,
    /// Entries whose inline packs the install's GC deleted: the entries endpoint answers 410 `INLINE_GONE` (F230).
    inline_gone: BTreeSet<(ChainId, u64)>,
    /// An edge from before F339: `stripped=1` is ignored, so a page crossing an `inline_gone` entry is 410.
    no_stripped: bool,
    /// F406: chains whose members a purge retired, which the entries endpoint answers 404.
    retired: BTreeSet<ChainId>,
}

impl Install {
    /// Writes `snapshot_object` and answers its key.
    fn snapshot(&mut self, chain: ChainId, to: u64, rows: u64) -> R2Key {
        let (key, body) = snapshot_object(chain, to, rows);
        self.snapshots.insert(key.clone(), body);
        key
    }

    /// Writes `tier_object` of the metadata tier and answers its key.
    fn snapshot_meta(&mut self, chain: ChainId, to: u64, rows: u64) -> R2Key {
        let (key, body) = tier_object(chain, Tier::Metadata, to, rows);
        self.snapshots.insert(key.clone(), body);
        key
    }

    fn add(&mut self, chain: ChainId, row: Vec<u8>) {
        self.logs.entry(chain).or_default().push(row);
    }

    fn fill(&mut self, chain: ChainId, n: usize) {
        for _ in 0..n {
            let i = self.logs.get(&chain).map_or(0, Vec::len) + 1;
            self.add(chain, format!("{chain}#{i}").into_bytes());
        }
    }

    /// One feed round, as the consumer runs it: plan from every chain's commit, read entries from each chain's first
    /// stored index after its cursor, check, write.
    fn feed(&mut self, now_ms: u64) {
        let commits: Vec<(ChainId, Index)> = self.logs.iter().map(|(c, l)| (*c, Index(l.len() as u64))).collect();
        let Some(batch) = export::plan(&self.state, &commits, now_ms) else { return };
        let entries = batch
            .chains
            .iter()
            .map(|(c, to)| {
                let first = self.first.get(c).map_or(1, |f| f.0);
                let from = (self.state.cursors.get(*c).0 + 1).max(first);
                (*c, Index(from), self.logs[c][from as usize - 1..to.0 as usize].to_vec())
            })
            .collect();
        let o = ExportObject { batch: batch.clone(), entries };
        export::check_object(&o, &self.state.cursors).unwrap();
        self.objects.insert(batch.position(), export::encode_object(&o));
        self.state.advance(&batch);
    }
}

impl ExportSource for Install {
    fn objects_after(&self, after: FeedPosition, n: usize) -> Vec<Vec<u8>> {
        use std::ops::Bound::{Excluded, Unbounded};
        self.objects.range((Excluded(after), Unbounded)).take(n).map(|(_, o)| o.clone()).collect()
    }
    /// An archived entry in `inline_gone` is served as the edge serves it (`export::ArchiveRows::restore_rows`): 410
    /// `INLINE_GONE` for its page, or with `stripped` its `STRIPPED_ROW`.
    fn log(&self, chain: ChainId, from: Index, limit: u64, stripped: bool) -> Result<Option<StoredLog>, ExportError> {
        let Some(l) = self.logs.get(&chain).filter(|_| !self.retired.contains(&chain)) else { return Ok(None) };
        let (first, archived) = self.first.get(&chain).copied().unwrap_or((1, false));
        let start = if archived { from.0 } else { from.0.max(first) };
        let mut rows = Vec::new();
        for i in (start..=l.len() as u64).take(limit as usize + 1) {
            let row = l[i as usize - 1].clone();
            if i < first && self.inline_gone.contains(&(chain, i)) {
                if !stripped || self.no_stripped {
                    return Err(ExportError::Gone(format!("entry {i} {}", export::INLINE_GONE)));
                }
                let (s, _) = graftyard_git::inline::strip(&row).unwrap();
                rows.push((Index(i), [&[graftyard_vault::STRIPPED_ROW][..], &s.encode()].concat()));
                continue;
            }
            rows.push((Index(i), row));
        }
        Ok(Some(StoredLog { first: Index(first), archived, to: Index(l.len() as u64), rows }))
    }
    fn snapshots(&self, chain: ChainId) -> Vec<R2Key> {
        self.snapshots
            .keys()
            .filter(|k| matches!(k, R2Key::Snapshot { chain: c, .. } if *c == chain))
            .cloned()
            .collect()
    }
    fn object(&self, key: &R2Key) -> Option<Vec<u8>> {
        self.snapshots.get(key).cloned()
    }
    fn pack(&self, network: NetworkId, id: PackId) -> Option<(Digest, Vec<u8>)> {
        // The marker's checksum is the entry's; the served bytes may differ (a corrupt copy).
        self.packs.get(&id).filter(|p| p.0 == network).map(|p| (Digest([0; 32]), p.1.clone()))
    }
    /// Every chain with a group, over `LIST_SLOTS` slots by position, as registry shards spread them.
    fn chains(&self, slot: u64) -> Result<(Vec<ChainId>, u64), ExportError> {
        let page = self.logs.keys().enumerate().filter(|(n, _)| *n as u64 % LIST_SLOTS == slot).map(|(_, c)| *c);
        Ok((page.collect(), LIST_SLOTS))
    }
}

/// The model install's chain-list slots (`ExportSource::chains`).
const LIST_SLOTS: u64 = 3;

/// An object in the vault's bucket: its bytes, its write time, and its `sha256` metadata.
type Stored = (Vec<u8>, u64, Option<String>);

/// The vault account: its bucket with 35-day lock rules on every prefix but `state/`, and the install it reaches over
/// HTTPS under an install-scoped token (`revoked` answers 401).
struct Vault<'a> {
    inst: &'a RefCell<Install>,
    now: Cell<u64>,
    /// Each object's bytes, its write time, and its `sha256` metadata.
    bucket: RefCell<BTreeMap<String, Stored>>,
    /// Create-only puts refused, by a lock (409) or by the precondition.
    refused_puts: Cell<u32>,
    etag: Cell<u64>,
    copy_etag: Cell<u64>,
    revoked: Cell<bool>,
    /// Revoked after the pass's batches page, before its copies: pack reads answer 401.
    revoked_packs: Cell<bool>,
    /// A pass that meets another: the next state write finds the etag moved.
    race: Cell<bool>,
    refused_deletes: Cell<u32>,
    /// How long the bucket's lock rules hold an object: `LOCK_DAYS`, or longer for a test of a lock past the window.
    lock_ms: Cell<u64>,
    /// Every key the vault read (`read`), in order.
    reads: RefCell<Vec<String>>,
    probes: RefCell<Vec<String>>,
    /// The network of each pack copy read, in order.
    copied: RefCell<Vec<NetworkId>>,
    /// Every copy read's path and query, in order.
    opened: RefCell<Vec<String>>,
    /// Every export read's (`get`) path and query, in the order the reads started.
    gets: RefCell<Vec<String>>,
    /// Multipart uploads by id: the key, the `sha256` metadata, and each part by number with its etag.
    uploads: RefCell<BTreeMap<String, Upload>>,
    aborted: Cell<u32>,
    /// Write requests to the bucket other than the state's: create-only puts and each multipart step.
    writes: Cell<u32>,
    /// A copy's part size, and how far each uploaded part moves the clock, so a test runs a pass out of budget.
    part: Cell<usize>,
    tick: Cell<u64>,
    /// How long each export read (`get`) waits on the model clock, so a test runs the backfill out of budget.
    get_tick: Cell<u64>,
    /// How long the feed's own reads (`batches`) wait on the model clock, so a test runs the feed past the budget
    /// while the copies' reads stay quick.
    feed_tick: Cell<u64>,
    /// How long each copy's own round trips wait on the model clock: a copy read's open, a create-only put, and a
    /// snapshot listing. vault12's edge reads put a small pack copy at about 1.5 s and a small snapshot copy at 2 to 5 s
    /// on the Worker, where the model's took no time.
    io_tick: Cell<u64>,
    /// The wake times of part uploads and reads waiting out `tick` or `get_tick` (`Sleep`), so those in flight
    /// together overlap.
    sleepers: RefCell<Vec<u64>>,
    /// Bytes a copy read serves before it breaks off.
    cut: Cell<Option<usize>>,
    /// F406: how many more `entries/` puts succeed before one fails, as a pass cut mid-compaction.
    entries_puts: Cell<Option<u32>>,
}

/// A part upload or a read waiting out `Vault::tick` or `Vault::get_tick` on the model clock, as I/O does: every one
/// in flight registers its wake time, and the clock moves to the earliest when that one is polled again, so those in
/// flight together overlap and a lone one moves the clock by the whole tick.
struct Sleep<'a, 'b> {
    v: &'a Vault<'b>,
    wake: u64,
    registered: bool,
}

impl std::future::Future for Sleep<'_, '_> {
    type Output = ();
    fn poll(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<()> {
        let v = self.v;
        if !self.registered {
            self.registered = true;
            v.sleepers.borrow_mut().push(self.wake);
            cx.waker().wake_by_ref();
            return std::task::Poll::Pending;
        }
        let mut sl = v.sleepers.borrow_mut();
        if v.now.get() < self.wake && sl.iter().min() != Some(&self.wake) {
            cx.waker().wake_by_ref();
            return std::task::Poll::Pending;
        }
        v.now.set(v.now.get().max(self.wake));
        let at = sl.iter().position(|w| *w == self.wake).expect("registered");
        sl.swap_remove(at);
        std::task::Poll::Ready(())
    }
}

/// An upload under way in the model bucket.
#[derive(Clone, Debug, Default)]
struct Upload {
    key: String,
    sha: Option<String>,
    parts: BTreeMap<u16, (String, Vec<u8>)>,
}

/// A copy read's body, in chunks of 5 bytes; an `Err` after `cut` bytes.
struct Body(std::vec::IntoIter<Result<Vec<u8>, String>>);

impl Chunks for Body {
    async fn next(&mut self) -> Option<Result<Vec<u8>, String>> {
        self.0.next()
    }
}

impl<'a> Vault<'a> {
    fn new(inst: &'a RefCell<Install>) -> Vault<'a> {
        Vault {
            inst,
            now: Cell::new(T0),
            bucket: RefCell::default(),
            refused_puts: Cell::new(0),
            etag: Cell::new(0),
            copy_etag: Cell::new(0),
            revoked: Cell::new(false),
            revoked_packs: Cell::new(false),
            race: Cell::new(false),
            refused_deletes: Cell::new(0),
            lock_ms: Cell::new(LOCK_DAYS * DAY),
            reads: RefCell::default(),
            probes: RefCell::default(),
            copied: RefCell::default(),
            opened: RefCell::default(),
            gets: RefCell::default(),
            uploads: RefCell::default(),
            aborted: Cell::new(0),
            writes: Cell::new(0),
            part: Cell::new(64),
            tick: Cell::new(0),
            get_tick: Cell::new(0),
            feed_tick: Cell::new(0),
            io_tick: Cell::new(0),
            sleepers: RefCell::default(),
            cut: Cell::new(None),
            entries_puts: Cell::new(None),
        }
    }

    fn serve(&self, path_and_query: &str) -> Result<export::ExportReply, u16> {
        self.serve_msg(path_and_query).map_err(|(s, _)| s)
    }

    /// `serve`, with an error's message, which a 410 `INLINE_GONE` is told apart by.
    fn serve_msg(&self, path_and_query: &str) -> Result<export::ExportReply, (u16, String)> {
        if self.revoked.get() {
            return Err((401, String::new()));
        }
        let (path, q) = path_and_query.split_once('?').unwrap_or((path_and_query, ""));
        let q: Vec<(String, String)> = q
            .split('&')
            .filter(|s| !s.is_empty())
            .map(|kv| kv.split_once('=').unwrap())
            .map(|(k, v)| (k.into(), v.into()))
            .collect();
        let err = |e: ExportError| (e.status(), e.message());
        let route = Route::parse("GET", &format!("{}/{path}", export::EXPORT_PREFIX), &q).map_err(err)?;
        export::serve(&route, &|_| true, &*self.inst.borrow(), self.now.get(), "https://git.acme.example").map_err(err)
    }

    fn etag_of(&self, key: &str) -> &Cell<u64> {
        match key {
            STATE_KEY => &self.etag,
            COPY_STATE_KEY => &self.copy_etag,
            k => panic!("{k} is not a state object"),
        }
    }

    fn keys(&self, prefix: &str) -> Vec<String> {
        self.bucket.borrow().keys().filter(|k| k.starts_with(prefix)).cloned().collect()
    }

    fn state(&self) -> VaultState {
        VaultState::decode(&self.bucket.borrow()[STATE_KEY].0).unwrap()
    }

    fn copy_state(&self) -> CopyState {
        self.bucket.borrow().get(COPY_STATE_KEY).map_or_else(CopyState::default, |b| CopyState::decode(&b.0).unwrap())
    }

    /// One cron minute (`decisions/DECISIONS.md`, "`vault-copy-cron`"): the feed invocation's pass and the copy
    /// invocation's pass, both started now and run together on the model clock, the feed's polled first, so with no
    /// I/O ticks the feed pass ends before the copy pass reads `state/vault`. The feed pass removes only what
    /// `state/copy` named finished when it read it, so a copy made this minute leaves `copies` next minute. Returns the
    /// feed pass's report with the copy pass's counts (`merge`).
    fn run(&self) -> Report {
        let (f, c) = block_on(futures_util::future::join(pass(self), copies(self)));
        merge(f.unwrap().0, c.unwrap().0)
    }

    /// The copy pass alone, as its invocation runs it.
    fn copy(&self) -> Report {
        block_on(copies(self)).unwrap().0
    }

    /// Minutes until one has nothing left, and one more, whose feed pass removes the last copies made.
    fn drain(&self) {
        for _ in 0..50 {
            if !self.run().more {
                self.run();
                return;
            }
        }
        panic!("the vault never caught up");
    }
}

impl Host for Vault<'_> {
    fn now(&self) -> Timestamp {
        Timestamp(self.now.get())
    }
    async fn get(&self, path: &str) -> Result<Got, String> {
        self.gets.borrow_mut().push(path.to_string());
        if self.get_tick.get() > 0 {
            Sleep { v: self, wake: self.now.get() + self.get_tick.get(), registered: false }.await;
        }
        if self.feed_tick.get() > 0 && path.starts_with("batches") {
            Sleep { v: self, wake: self.now.get() + self.feed_tick.get(), registered: false }.await;
        }
        if self.io_tick.get() > 0 && path.contains("/snapshots?") {
            Sleep { v: self, wake: self.now.get() + self.io_tick.get(), registered: false }.await;
        }
        Ok(match self.serve_msg(path) {
            Ok(r) => Got::Ok { body: r.body, more: r.next.is_some() },
            Err((410, m)) if m.contains(export::INLINE_GONE) => Got::InlineGone,
            Err((s, _)) => Got::Status(s),
        })
    }
    type Body = Body;
    async fn open(&self, path: &str) -> Result<Result<Body, u16>, String> {
        self.opened.borrow_mut().push(path.to_string());
        if self.io_tick.get() > 0 {
            Sleep { v: self, wake: self.now.get() + self.io_tick.get(), registered: false }.await;
        }
        if let Some(rest) = path.strip_prefix("packs/") {
            let (id, q) = rest.split_once("?network=").unwrap();
            let net: i64 = q.split('&').next().unwrap().parse().unwrap();
            self.copied.borrow_mut().push(NetworkId(DbId(net)));
            if self.revoked_packs.get() {
                return Ok(Err(401));
            }
            if self.inst.borrow().lost.contains(&id.parse().unwrap()) {
                return Ok(Err(410));
            }
        }
        let body = match self.serve(path) {
            Ok(r) => r.body,
            Err(s) => return Ok(Err(s)),
        };
        let mut chunks: Vec<Result<Vec<u8>, String>> = match self.cut.take() {
            Some(n) if n < body.len() => {
                let mut c: Vec<_> = body[..n].chunks(5).map(|c| Ok(c.to_vec())).collect();
                c.push(Err("the connection broke".into()));
                c
            }
            _ => body.chunks(5).map(|c| Ok(c.to_vec())).collect(),
        };
        chunks.shrink_to_fit();
        Ok(Ok(Body(chunks.into_iter())))
    }
    fn part_bytes(&self) -> usize {
        self.part.get()
    }
    async fn up_start(&self, key: &str, sha256: Option<&Digest>) -> Result<String, String> {
        self.writes.set(self.writes.get() + 1);
        // Unique for the bucket's life: `writes` only grows, where the open uploads' count reused a live id once one
        // completed.
        let id = format!("u{}", self.writes.get());
        let up = Upload { key: key.into(), sha: sha256.map(Digest::hex), parts: BTreeMap::new() };
        self.uploads.borrow_mut().insert(id.clone(), up);
        Ok(id)
    }
    async fn up_part(&self, key: &str, upload: &str, n: u16, body: Vec<u8>) -> Result<String, String> {
        self.writes.set(self.writes.get() + 1);
        if self.tick.get() > 0 {
            Sleep { v: self, wake: self.now.get() + self.tick.get(), registered: false }.await;
        }
        let mut ups = self.uploads.borrow_mut();
        let up = ups.get_mut(upload).filter(|u| u.key == key).ok_or("NoSuchUpload")?;
        let etag = sum(&body).hex();
        up.parts.insert(n, (etag.clone(), body));
        Ok(etag)
    }
    async fn up_complete(&self, key: &str, upload: &str, parts: &[(u16, String)]) -> Result<(), String> {
        self.writes.set(self.writes.get() + 1);
        let up = self.uploads.borrow().get(upload).filter(|u| u.key == key).cloned().ok_or("NoSuchUpload")?;
        let mut body = Vec::new();
        for (n, etag) in parts {
            let (e, b) = up.parts.get(n).ok_or("InvalidPart")?;
            assert_eq!(e, etag, "part {n}'s etag");
            body.extend_from_slice(b);
        }
        let mut b = self.bucket.borrow_mut();
        if b.contains_key(key) {
            self.refused_puts.set(self.refused_puts.get() + 1);
            return Err("409 ObjectLockedByBucketPolicy".into());
        }
        b.insert(key.into(), (body, self.now.get(), up.sha));
        self.uploads.borrow_mut().remove(upload);
        Ok(())
    }
    async fn up_abort(&self, _key: &str, upload: &str) {
        if self.uploads.borrow_mut().remove(upload).is_some() {
            self.aborted.set(self.aborted.get() + 1);
        }
    }
    async fn pack_status(&self, network: NetworkId, id: PackId) -> Result<u16, String> {
        self.probes.borrow_mut().push(id.to_string());
        if self.inst.borrow().lost.contains(&id) {
            return Ok(410);
        }
        Ok(self.serve(&format!("packs/{id}?network={}", network.0.0)).map_or_else(|s| s, |_| 200))
    }
    async fn inline_status(&self, chain: ChainId, index: Index) -> Result<(u16, bool), String> {
        self.probes.borrow_mut().push(format!("{chain}#{}", index.0));
        match self.inst.borrow().inline_gone.contains(&(chain, index.0)) {
            true => Ok((410, true)),
            false => Ok((
                self.serve(&format!("chains/{chain}/entries?from={}&limit=1", index.0)).map_or_else(|s| s, |_| 200),
                false,
            )),
        }
    }
    async fn read(&self, key: &str) -> Result<Option<Vec<u8>>, String> {
        self.reads.borrow_mut().push(key.to_string());
        Ok(self.bucket.borrow().get(key).map(|(b, ..)| b.clone()))
    }
    async fn read_dated(&self, key: &str) -> Result<Option<(Vec<u8>, Timestamp)>, String> {
        self.reads.borrow_mut().push(key.to_string());
        Ok(self.bucket.borrow().get(key).map(|(b, at, _)| (b.clone(), Timestamp(*at))))
    }
    async fn put_create(&self, key: &str, body: Vec<u8>, sha256: &Digest) -> Result<bool, String> {
        self.writes.set(self.writes.get() + 1);
        if key.starts_with("entries/") {
            match self.entries_puts.get() {
                Some(0) => return Err("the pass was cut".into()),
                Some(n) => self.entries_puts.set(Some(n - 1)),
                None => {}
            }
        }
        if self.io_tick.get() > 0 {
            Sleep { v: self, wake: self.now.get() + self.io_tick.get(), registered: false }.await;
        }
        let mut b = self.bucket.borrow_mut();
        if let Some((_, at, _)) = b.get(key) {
            self.refused_puts.set(self.refused_puts.get() + 1);
            // R2 checks the lock before the precondition: a locked key answers 409, not 412.
            if self.now.get() < at + self.lock_ms.get() && !key.starts_with("state/") {
                return Err("409 ObjectLockedByBucketPolicy".into());
            }
            return Ok(false);
        }
        b.insert(key.into(), (body, self.now.get(), Some(sha256.hex())));
        Ok(true)
    }
    async fn head(&self, key: &str) -> Result<Option<Held>, String> {
        Ok(self.bucket.borrow().get(key).map(|(b, _, s)| Held { size: b.len() as u64, sha256: s.clone() }))
    }
    /// Each state object's etag is its own counter: `etag` for `state/vault`, `copy_etag` for `state/copy`.
    async fn state(&self, key: &str) -> Result<Option<(Vec<u8>, String)>, String> {
        let e = self.etag_of(key);
        Ok(self.bucket.borrow().get(key).map(|(b, ..)| (b.clone(), e.get().to_string())))
    }
    async fn put_state(&self, key: &str, body: &[u8], etag: Option<&str>) -> Result<Option<String>, String> {
        let e = self.etag_of(key);
        if key == STATE_KEY && self.race.replace(false) {
            e.set(e.get() + 1);
        }
        let held = self.bucket.borrow().get(key).map(|_| e.get().to_string());
        if held.as_deref() != etag {
            return Ok(None);
        }
        e.set(e.get() + 1);
        self.bucket.borrow_mut().insert(key.into(), (body.to_vec(), self.now.get(), None));
        Ok(Some(e.get().to_string()))
    }
    async fn list(&self, prefix: &str) -> Result<Vec<String>, String> {
        Ok(self.keys(prefix))
    }
    async fn delete(&self, key: &str) -> Result<bool, String> {
        let mut b = self.bucket.borrow_mut();
        let Some((_, at, _)) = b.get(key) else { return Ok(true) };
        // The bucket lock: a delete before the object is LOCK_DAYS old is refused.
        if self.now.get() < at + self.lock_ms.get() && !key.starts_with("state/") {
            self.refused_deletes.set(self.refused_deletes.get() + 1);
            return Ok(false);
        }
        b.remove(key);
        Ok(true)
    }
}

/// A minute's feed report with its copy pass's counts.
fn merge(f: Report, c: Report) -> Report {
    Report {
        packs: c.packs,
        snapshots: c.snapshots,
        existed: c.existed,
        missed: c.missed,
        copy_budget_ms: c.copy_budget_ms,
        tried: c.tried,
        tried_packs: c.tried_packs,
        held: c.held,
        copy_stop: c.copy_stop,
        skips: c.skips,
        owed: c.owed,
        more: f.more || c.more,
        lost: f.lost || c.lost,
        leased: f.leased || c.leased,
        ..f
    }
}

/// Every entry the vault holds, per chain and index, from its feed objects and its filled pages; an index kept twice
/// fails.
fn kept(v: &Vault) -> BTreeMap<ChainId, BTreeMap<u64, Vec<u8>>> {
    kept_but(v, &[])
}

/// `kept`, where `twice` may hold an index twice if both rows are the same: rows a fill read to its chain's commit
/// that a feed object written before the fill also carries (F342).
fn kept_but(v: &Vault, twice: &[ChainId]) -> BTreeMap<ChainId, BTreeMap<u64, Vec<u8>>> {
    let mut at: BTreeMap<ChainId, BTreeMap<u64, Vec<u8>>> = BTreeMap::new();
    let mut put = |c: ChainId, i: u64, row: Vec<u8>| {
        if let Some(old) = at.entry(c).or_default().insert(i, row.clone()) {
            assert!(twice.contains(&c) && old == row, "{c} entry {i} kept twice");
        }
    };
    for k in v.keys("feed/") {
        let o = export::decode_object(&v.bucket.borrow()[&k].0).unwrap();
        for (c, first, rows) in o.entries {
            for (n, r) in rows.into_iter().enumerate() {
                put(c, first.0 + n as u64, r);
            }
        }
    }
    for k in v.keys("entries/") {
        let (c, range) = k.strip_prefix("entries/").unwrap().split_once('/').unwrap();
        let from: u64 = range.split_once('-').unwrap().0.parse().unwrap();
        for (n, r) in export::unframe(&v.bucket.borrow()[&k].0).unwrap().into_iter().enumerate() {
            put(c.parse().unwrap(), from + n as u64, r);
        }
    }
    at
}

/// `kept` as each chain's rows from 1, which fails on a gap.
fn kept_from_1(v: &Vault, skip: &[ChainId]) -> BTreeMap<ChainId, Vec<Vec<u8>>> {
    kept(v)
        .into_iter()
        .filter(|(c, _)| !skip.contains(c))
        .map(|(c, m)| {
            assert_eq!(
                m.keys().copied().collect::<Vec<_>>(),
                (1..=m.len() as u64).collect::<Vec<_>>(),
                "{c} has a gap"
            );
            (c, m.into_values().collect())
        })
        .collect()
}

#[test]
fn the_vault_keeps_every_chain_s_every_entry_once_with_its_packs_and_snapshots() {
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    let r1 = repo(1);
    let net1 = NetworkId(DbId(1));
    let pack = |n: u128| PackId(Ulid((u128::from(T0) << 80) | n));
    let bytes = |n: u128| format!("PACK pack {n} of repo 1").into_bytes();
    let snap1 = inst.borrow_mut().snapshot(r1, 3, 25);
    // repo:6 was archived below 21 and dropped before the feed carried it, with a snapshot at 15 standing in.
    let snap6 = inst.borrow_mut().snapshot(repo(6), 15, 3);
    let system =
        [ChainId::Release, ChainId::Ids, ChainId::Tokens(TokenShard(9)), ChainId::Identity(AccountId(DbId(7100002)))];
    {
        let mut i = inst.borrow_mut();
        for n in 1..=7 {
            i.packs.insert(pack(n), (net1, bytes(n)));
        }
        // Pack 5's served bytes are not the entry's: a corrupt copy at the install.
        i.packs.insert(pack(5), (net1, b"PACK not these bytes".to_vec()));
        i.lost.insert(pack(6));
        // repo:5 was archived below 11 before the feed carried it, its archive objects still served.
        i.first.insert(repo(5), (11, true));
        i.first.insert(repo(6), (21, false));
        i.fill(repo(5), 25);
        i.fill(repo(6), 30);
    }
    let mut now = T0;
    let mut round = |k: usize, v: &Vault| {
        let mut i = inst.borrow_mut();
        for (n, c) in system.iter().enumerate() {
            if (k + n).is_multiple_of(2) {
                i.fill(*c, 1 + (k + n) % 3);
            }
        }
        let next = i.logs.get(&r1).map_or(1, Vec::len) as u64 + 1;
        let ev = match k {
            0 => vec![push(next, Some(stored(pack(1), &bytes(1)))), push(next + 100, Some(stored(pack(2), &bytes(2))))],
            1 => vec![push(next, None)],
            2 => vec![RepoEvent::Archived(Archived {
                key: snap1.clone(),
                from: Index(0),
                to: Index(3),
                from_at: Timestamp(now),
                to_at: Timestamp(now),
                digest: Digest([4; 32]),
            })],
            3 => vec![push(next, Some(stored(pack(3), &bytes(3))))],
            4 => vec![push(next, Some(stored(pack(5), &bytes(5)))), push(next + 100, Some(stored(pack(6), &bytes(6))))],
            5 => vec![push(next, Some(PackRef::Inline(b"PACK inline".to_vec())))],
            6 => vec![RepoEvent::Promoted(Promoted { from: Index(1), to: Index(2), pack: stored(pack(7), &bytes(7)) })],
            _ => vec![push(next, None)],
        };
        i.add(r1, entry(next, now, ev));
        i.feed(now);
        now += 15_000;
        v.now.set(now);
    };
    for k in 0..12 {
        round(k, &v);
        // A pass every other round; the third meets another pass and stops at its first state write.
        if k % 2 == 1 {
            v.race.set(k == 5);
            let r = v.run();
            assert_eq!(r.lost, k == 5);
        }
    }
    v.drain();
    let st = v.state();
    let mut held = inst.borrow().logs.clone();
    let six = held.remove(&repo(6)).unwrap();
    assert_eq!(kept_from_1(&v, &[repo(6)]), held, "every chain's every entry, once, Release and Ids included");
    // repo:6's entries below 21 were dropped at the install before the feed carried it: its snapshot at 15 stands in.
    let kept6 = kept(&v).remove(&repo(6)).unwrap();
    assert_eq!(kept6.keys().copied().collect::<Vec<_>>(), (21..=30).collect::<Vec<_>>());
    assert_eq!(kept6.into_values().collect::<Vec<_>>(), six[20..].to_vec());
    // The feed's objects, byte for byte.
    let objects: Vec<Vec<u8>> = inst.borrow().objects.values().cloned().collect();
    let feed: Vec<Vec<u8>> = v.keys("feed/").iter().map(|k| v.bucket.borrow()[k].0.clone()).collect();
    assert_eq!(feed, objects);
    // Stored packs as the entries named them; the corrupt and the lost one counted and never stored.
    let packs: Vec<String> = v.keys("pack/");
    let want: Vec<String> = [1, 2, 3, 7].iter().map(|n| graftyard_vault::pack_key(net1, pack(*n))).collect();
    assert_eq!(packs, want);
    for n in [1, 2, 3, 7] {
        assert_eq!(v.bucket.borrow()[&graftyard_vault::pack_key(net1, pack(n))].0, bytes(n));
    }
    assert_eq!(st.missed, 2, "pack 5 (bad bytes) and pack 6 (410)");
    // Snapshots: repo:1's, and repo:6's stand-in for its dropped entries 1..=20.
    assert_eq!(v.keys("snapshot/"), vec![snap1.to_string(), snap6.to_string()]);
    for k in [&snap1, &snap6] {
        assert_eq!(v.bucket.borrow()[&k.to_string()].0, inst.borrow().snapshots[k], "{k} byte for byte");
    }
    assert!(st.copies.is_empty() && st.backfill.is_empty(), "nothing owed: {:?} {:?}", st.copies, st.backfill);
    assert_eq!(st.undecoded, 0);
    assert_eq!(v.keys("entries/repo:5/").len(), 1, "repo:5's 1..=10 filled by the entries endpoint, in one page");
    // Nothing the vault wrote under a locked prefix was ever overwritten or deleted.
    assert_eq!(v.refused_deletes.get(), 0);
}

/// Packs a roll consumed: probed only once the roll is `CONSUMED_KEEP` old, at most daily, and deleted from the vault
/// only `RESTORE_WINDOW` after the install's GC deleted them, which the bucket lock would refuse any earlier. A pack
/// whose bytes the install lost (410) is never deleted; nor is a pack no roll consumed.
#[test]
fn a_consumed_pack_leaves_the_vault_only_a_restore_window_after_the_install_s_gc() {
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    let net = NetworkId(DbId(1));
    let pack = |n: u128| PackId(Ulid((u128::from(T0) << 80) | n));
    let bytes = |n: u128| format!("PACK {n}").into_bytes();
    {
        let mut i = inst.borrow_mut();
        for n in 1..=4 {
            i.packs.insert(pack(n), (net, bytes(n)));
        }
        let rolled = stored(pack(4), &bytes(4));
        i.add(repo(1), entry(1, T0, vec![push(1, Some(stored(pack(1), &bytes(1))))]));
        i.add(repo(1), entry(2, T0, vec![push(2, Some(stored(pack(2), &bytes(2))))]));
        i.add(repo(1), entry(3, T0, vec![push(3, Some(stored(pack(3), &bytes(3))))]));
        let c = Compacted { consumed: vec![pack(1), pack(2)], produced: rolled, from: Index(1), to: Index(2) };
        i.add(repo(1), entry(4, T0 + DAY, vec![RepoEvent::Compacted(c)]));
        i.feed(T0 + DAY);
    }
    v.now.set(T0 + DAY + 60_000);
    v.drain();
    assert_eq!(v.keys("pack/").len(), 4);
    assert!(v.probes.borrow().is_empty(), "no probe before CONSUMED_KEEP");
    // The install's GC: pack 1 deleted on day 9 (8 days after the roll), pack 2's bytes lost (410), pack 3 kept.
    let gc_day = T0 + DAY + CONSUMED_KEEP + DAY;
    let one = graftyard_vault::pack_key(net, pack(1));
    let mut gone_at = None;
    for day in 0..(CONSUMED_KEEP / DAY + 3 + LOCK_DAYS + 2) {
        let t = T0 + DAY + 60_000 + day * DAY;
        if t >= gc_day {
            inst.borrow_mut().packs.remove(&pack(1));
            inst.borrow_mut().lost.insert(pack(2));
        }
        for at in [t, t + 3_600_000] {
            // Twice the same day probes nothing again.
            v.now.set(at);
            v.run();
            gone_at = gone_at.or(v.state().gc.get(&one).and_then(|g| g.gone).map(|g| g.0));
            let held = v.keys("pack/").contains(&one);
            match gone_at {
                Some(g) => {
                    assert!(g >= gc_day, "gone before the install deleted it");
                    assert_eq!(held, at < g + LOCK_DAYS * DAY, "day {day}");
                }
                None => assert!(held, "day {day}"),
            }
        }
    }
    assert!(gone_at.is_some_and(|g| g < gc_day + DAY), "probed within a day of the install's GC");
    let held = v.keys("pack/");
    assert!(!held.contains(&graftyard_vault::pack_key(net, pack(1))), "pack 1 leaves a restore window after its GC");
    for n in [2, 3, 4] {
        assert!(held.contains(&graftyard_vault::pack_key(net, pack(n))), "pack {n} stays");
    }
    let probes = v.probes.borrow();
    for n in [3u128, 4] {
        assert!(!probes.contains(&pack(n).to_string()), "pack {n} was never consumed, so never probed");
    }
    let days = CONSUMED_KEEP / DAY + 3 + LOCK_DAYS + 2;
    assert!(probes.len() as u64 <= 2 * days, "at most daily per candidate: {}", probes.len());
    assert_eq!(v.refused_deletes.get(), 0, "no delete the bucket lock had to refuse");
}

/// A revoked token stops the pass with the 401 named and moves nothing; a pass after it resumes where it was.
#[test]
fn a_refused_token_stops_the_pass_and_moves_nothing() {
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    inst.borrow_mut().fill(ChainId::Release, 5);
    inst.borrow_mut().feed(T0);
    v.now.set(T0 + 30_000);
    v.drain();
    let before = v.state();
    inst.borrow_mut().fill(ChainId::Release, 2);
    inst.borrow_mut().feed(T0 + 15_000);
    v.revoked.set(true);
    let e = block_on(pass(&v)).unwrap_err();
    assert!(e.contains("401"), "{e}");
    assert_eq!(v.state(), before);
    v.revoked.set(false);
    v.drain();
    assert_eq!(kept_from_1(&v, &[])[&ChainId::Release].len(), 7);
}

/// One network's backlog does not hold back another's copies (`vault-turns`): owed copies go a network at a time, and
/// each pass starts after the network where the last one stopped. Network 1 owes 100 packs and networks 2 to 60 one
/// each: all of 2 to 60 are copied in 2 passes, where taking copies in key order would need 4.
#[test]
fn one_network_s_backlog_waits_its_turn_and_the_next_pass_starts_after_the_last() {
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    let pack = |net: i64, n: u128| PackId(Ulid((u128::from(T0) << 80) | (net as u128) << 16 | n));
    let bytes = |net: i64, n: u128| format!("PACK {n} of network {net}").into_bytes();
    {
        let mut i = inst.borrow_mut();
        for net in 1..=60 {
            let owed = if net == 1 { 100 } else { 1 };
            let events = (1..=owed)
                .map(|n| {
                    i.packs.insert(pack(net, n), (NetworkId(DbId(net)), bytes(net, n)));
                    push(n as u64, Some(stored(pack(net, n), &bytes(net, n))))
                })
                .collect();
            i.add(repo(net), entry(1, T0, events));
        }
        i.feed(T0);
    }
    v.now.set(T0 + 30_000);
    let held = |net: i64| v.keys(&format!("pack/{net}/")).len();
    let nets = |from: usize| v.copied.borrow()[from..].iter().map(|n| n.0.0).collect::<Vec<i64>>();

    let one = v.run();
    assert!(one.more);
    assert_eq!(nets(0), (1..=40).collect::<Vec<_>>(), "one copy per network, network 1 once");
    // The pass line says what the copies did: 40 packs started, stopped by the turns, not the budget.
    assert_eq!((one.tried, one.tried_packs, one.held), (40, 40, 0), "{one:?}");
    assert_eq!(one.copy_stop, graftyard_vault::CopyStop::Turns);
    assert!(one.copy_line(&v.copy_state()).contains(" tried=40 tried_packs=40 held=0 copy_stop=turns"));
    assert_eq!(v.copy_state().copy_turn, Some(graftyard_vault::Turn::Network(NetworkId(DbId(40)))));

    let two = v.run();
    assert!(two.more);
    let mut want: Vec<i64> = (41..=60).collect();
    want.extend([1; 20]);
    assert_eq!(nets(40), want, "pass 2 starts after network 40, then network 1 takes the rest of the pass");
    for net in 2..=60 {
        assert_eq!(held(net), 1, "network {net} copied within 2 passes");
    }
    assert_eq!(held(1), 21);

    v.drain();
    assert_eq!(held(1), 100);
    assert!(v.state().copies.is_empty());
}

/// A pack the install deleted and then served again (a restore put it back) stays: the vault probes it again before
/// it deletes, and its clock starts over at the next 404.
#[test]
fn a_pack_served_again_after_its_gc_keeps_its_vault_copy_until_a_window_after_the_next() {
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    let net = NetworkId(DbId(1));
    let pack = |n: u128| PackId(Ulid((u128::from(T0) << 80) | n));
    let bytes = |n: u128| format!("PACK {n}").into_bytes();
    {
        let mut i = inst.borrow_mut();
        for n in 1..=2 {
            i.packs.insert(pack(n), (net, bytes(n)));
        }
        i.add(repo(1), entry(1, T0, vec![push(1, Some(stored(pack(1), &bytes(1))))]));
        let c =
            Compacted { consumed: vec![pack(1)], produced: stored(pack(2), &bytes(2)), from: Index(1), to: Index(1) };
        i.add(repo(1), entry(2, T0, vec![RepoEvent::Compacted(c)]));
        i.feed(T0);
    }
    let one = graftyard_vault::pack_key(net, pack(1));
    let day = |d: u64| T0 + CONSUMED_KEEP + d * DAY + 60_000;
    let at = |d: u64| {
        v.now.set(day(d));
        v.drain();
        v.keys("pack/").contains(&one)
    };
    assert!(at(0));
    // Gone on day 1, served again from day 30 to day 40 (inside the first window), gone again from day 41.
    inst.borrow_mut().packs.remove(&pack(1));
    for d in 1..30 {
        assert!(at(d), "day {d}");
    }
    inst.borrow_mut().packs.insert(pack(1), (net, bytes(1)));
    for d in 30..=40 {
        assert!(at(d), "day {d}: served again");
    }
    inst.borrow_mut().packs.remove(&pack(1));
    for d in 41..41 + LOCK_DAYS {
        assert!(at(d), "day {d}: inside the window after the second 404");
    }
    assert!(!at(41 + LOCK_DAYS + 1), "deleted a window after the second 404");
    assert_eq!(v.refused_deletes.get(), 0);
}

/// A feed object that skips an index against the vault's cursor is refused: the pass fails and stores nothing from it.
#[test]
fn a_feed_object_that_skips_an_index_is_refused_and_not_stored() {
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    inst.borrow_mut().fill(ChainId::Ids, 3);
    inst.borrow_mut().feed(T0);
    v.now.set(T0 + 30_000);
    v.drain();
    let before = (v.keys(""), v.state());
    // The next object carries ids from 5: entry 4 is missing.
    let bad = ExportObject {
        batch: ChangeBatch { minute: T0 / 60_000 + 1, seq: 0, chains: vec![(ChainId::Ids, Index(5))] },
        entries: vec![(ChainId::Ids, Index(5), vec![b"ids#5".to_vec()])],
    };
    inst.borrow_mut().objects.insert(bad.batch.position(), export::encode_object(&bad));
    v.now.set(T0 + 90_000);
    let e = block_on(pass(&v)).unwrap_err();
    assert!(e.contains("feed"), "{e}");
    assert_eq!((v.keys(""), v.state()), before);
}

/// F341, graft-m2b: two overlapping feed rounds wrote the same batch twice, `000029946915/0000000002` and
/// `000029946916/0000000000`, and the vault refused the second as a repeat and stopped for good. Now it skips an object
/// whose every range is at or below its cursors, names it in the pass's line, and applies the next one; an object that
/// overlaps a cursor and reaches past it is still refused.
#[test]
fn a_repeated_feed_object_is_skipped_and_the_next_is_applied() {
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    let (r, ids) = (repo(131296), ChainId::Ids);
    inst.borrow_mut().fill(r, 24);
    inst.borrow_mut().fill(ids, 3);
    inst.borrow_mut().feed(T0);
    // The second round's object: the first's batch again, under the next minute.
    let first = inst.borrow().objects.values().next().unwrap().clone();
    let mut again = export::decode_object(&first).unwrap();
    again.batch.minute += 1;
    again.batch.seq = 0;
    inst.borrow_mut().objects.insert(again.batch.position(), export::encode_object(&again));
    inst.borrow_mut().state.advance(&again.batch);
    v.now.set(T0 + 90_000);
    let rep = v.run();
    assert_eq!(rep.repeated, [again.batch.position()], "the repeat is named");
    assert_eq!(rep.objects, 1, "the first is stored");
    assert!(!v.keys("").contains(&graftyard_vault::feed_key(again.batch.position())), "the repeat is not stored");
    assert_eq!(v.state().feed.last, Some(again.batch.position()), "the position moves past the repeat");
    // Then the feed goes on: r from 25, as 916.1 started at 5099. The repeat is not named again.
    inst.borrow_mut().fill(r, 2);
    inst.borrow_mut().feed(T0 + 60_000);
    v.now.set(T0 + 150_000);
    let rep = v.run();
    assert_eq!((rep.objects, rep.repeated.len()), (1, 0), "the next object is applied");
    let st = v.state();
    assert_eq!((st.feed.cursors.get(r), st.feed.cursors.get(ids)), (Index(26), Index(3)));
    assert!(st.feed.last >= Some(again.batch.position()));
    assert_eq!(kept_from_1(&v, &[])[&r].len(), 26, "every entry once");
    // A later object that repeats ids but overlaps r's cursor and reaches past it is not a repeat: refused, nothing
    // moves.
    let before = (v.keys(""), v.state());
    let overlap = ExportObject {
        batch: ChangeBatch { minute: T0 / 60_000 + 5, seq: 0, chains: vec![(ids, Index(3)), (r, Index(27))] },
        entries: vec![(ids, Index(3), vec![b"ids#3".to_vec()]), (r, Index(26), vec![b"x".to_vec(), b"y".to_vec()])],
    };
    inst.borrow_mut().objects.insert(overlap.batch.position(), export::encode_object(&overlap));
    v.now.set(T0 + 400_000);
    let e = block_on(pass(&v)).unwrap_err();
    assert!(e.contains("feed"), "{e}");
    assert_eq!((v.keys(""), v.state()), before);
}

/// A vault that fell past the feed's 7-day lifecycle lists again from the oldest object and fills the gap from the
/// entries endpoint: every entry once, no gap.
#[test]
fn a_vault_past_the_feed_s_retention_resyncs_and_fills_the_gap() {
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    let c = ChainId::Release;
    inst.borrow_mut().fill(c, 4);
    inst.borrow_mut().feed(T0);
    v.now.set(T0 + 30_000);
    v.drain();
    // Rounds the vault never pulled, then 8 days on; the lifecycle drops all but the newest object.
    for k in 1..=3 {
        inst.borrow_mut().fill(c, 2);
        inst.borrow_mut().feed(T0 + k * 60_000);
    }
    let late = T0 + 8 * DAY;
    inst.borrow_mut().fill(c, 3);
    inst.borrow_mut().feed(late);
    inst.borrow_mut().objects.retain(|p, _| p.minute * 60_000 >= late - 60_000);
    v.now.set(late + 30_000);
    v.drain();
    assert_eq!(kept_from_1(&v, &[])[&c], inst.borrow().logs[&c], "every entry once, the gap filled");
    assert!(!v.keys("entries/release/").is_empty());
}

/// vault8's loss (`tests/m7/results/bf87-vault-8.md`): two invocations whose passes overlap, the second starting while
/// the first copies. Before the lease the second's feed write moved the state's etag under the first, whose final write
/// then failed, so the first's copies were in the bucket but owed again in the state and the next pass copied them
/// again. With the lease the second finds the first's lease live and ends with nothing written, and every copy the
/// first owes is recorded once (`decisions/DECISIONS.md`, "`vault-lease`"). The copies now run in their own invocation
/// (`vault-copy-cron`), so the first feed pass here is overlapped while it reads the feed, and the copy pass of the
/// next minute makes each copy once.
#[test]
fn an_overlapped_pass_writes_nothing_and_the_first_pass_keeps_its_copies() {
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    let net = NetworkId(DbId(1));
    let pack = |n: u128| PackId(Ulid((u128::from(T0) << 80) | n));
    let bytes = |n: u128| format!("PACK {n} of the first round").into_bytes();
    {
        let mut i = inst.borrow_mut();
        for n in 1..=6 {
            i.packs.insert(pack(n), (net, bytes(n)));
            i.add(repo(1), entry(n as u64, T0, vec![push(n as u64, Some(stored(pack(n), &bytes(n))))]));
        }
        i.feed(T0);
    }
    v.now.set(T0 + 30_000);
    // The first pass's feed read waits; a second feed round lands meanwhile, which the second pass reads.
    v.feed_tick.set(1_000);
    // Each invocation's last pass (`longest` past `INVOCATION_MS`), so the first frees the lease at its end.
    let (first, second) = (
        Hold { holder: 1, start: Timestamp(T0 + 30_000), longest: u64::MAX },
        Hold { holder: 2, start: Timestamp(T0 + 31_000), longest: u64::MAX },
    );
    let deadline = Timestamp(T0 + 30_000 + PASS_BUDGET_MS);
    let (a, b) = block_on(async {
        let a = Box::pin(pass_until(&v, &first, deadline));
        let b = Box::pin(async {
            // Once the first pass has taken the lease and started reading the feed.
            while v.gets.borrow().is_empty() {
                Sleep { v: &v, wake: v.now.get() + 100, registered: false }.await;
            }
            inst.borrow_mut().add(repo(2), entry(1, T0, vec![push(1, None)]));
            inst.borrow_mut().feed(T0 + 60_000);
            pass_until(&v, &second, Timestamp(v.now.get() + PASS_BUDGET_MS)).await
        });
        futures_util::future::join(a, b).await
    });
    let (a, b) = (a.unwrap().0, b.unwrap().0);
    assert!(b.leased && !b.lost, "the second pass finds the first's lease: {b:?}");
    assert_eq!((b.objects, b.packs), (0, 0), "and does nothing");
    assert!(!a.lost, "the first pass keeps its final write: {a:?}");
    assert!(a.objects >= 1, "{a:?}");
    let st = v.state();
    assert_eq!(st.copies.len(), 6, "the first pass's owed copies are recorded");
    assert_eq!(st.lease, None, "the first pass frees the lease at its end");
    // The next minutes read what the first left, and their copy passes copy the six once.
    v.feed_tick.set(0);
    v.drain();
    assert_eq!(v.keys("pack/").len(), 6);
    assert_eq!(v.opened.borrow().len(), 6, "each pack read once");
}

/// A feed pass killed with its lease held, as the runtime ends an invocation past its limits: the next invocation
/// ends with nothing written while the lease is live, then takes it over once `LEASE_MS` from the dead invocation's
/// start passes, reads the feed, and the copy invocation copies the pack whole.
#[test]
fn a_dead_pass_s_lease_is_taken_over_once_it_expires() {
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    let net = NetworkId(DbId(1));
    let id = PackId(Ulid((u128::from(T0) << 80) | 1));
    let body = b"PACK one, long enough for several parts".to_vec();
    inst.borrow_mut().packs.insert(id, (net, body.clone()));
    inst.borrow_mut().add(repo(1), entry(1, T0, vec![push(1, Some(stored(id, &body)))]));
    inst.borrow_mut().feed(T0);
    v.now.set(T0 + 30_000);
    v.feed_tick.set(1_000);
    // Killed while it reads the feed: the future is dropped mid-pass, its final write never made.
    let dead = Hold { holder: 7, start: Timestamp(T0 + 30_000), longest: 0 };
    let killed = block_on(async {
        let pass = Box::pin(pass_until(&v, &dead, Timestamp(T0 + 30_000 + PASS_BUDGET_MS)));
        let kill = Box::pin(async {
            while v.gets.borrow().is_empty() {
                Sleep { v: &v, wake: v.now.get() + 100, registered: false }.await;
            }
        });
        matches!(futures_util::future::select(pass, kill).await, futures_util::future::Either::Right(_))
    });
    assert!(killed, "the pass was still reading");
    let held = v.state().lease.expect("the dead pass's lease");
    assert_eq!(held, Lease { holder: 7, until: Timestamp(T0 + 30_000 + LEASE_MS) });
    assert!(v.keys("pack/").is_empty());
    v.feed_tick.set(0);
    // The next minute's invocation, before the lease runs out.
    v.now.set(held.until.0 - 1);
    let early = Hold { holder: 8, start: Timestamp(held.until.0 - 1), longest: 0 };
    let before = v.etag.get();
    let (r, _) = block_on(pass_until(&v, &early, Timestamp(held.until.0 - 1 + PASS_BUDGET_MS))).unwrap();
    assert!(r.leased && r.objects == 0, "{r:?}");
    assert_eq!(v.etag.get(), before, "a pass that finds a live lease writes nothing");
    // Once it has run out.
    v.now.set(held.until.0);
    let late = Hold { holder: 9, start: Timestamp(held.until.0), longest: u64::MAX };
    let (r, st) = block_on(pass_until(&v, &late, Timestamp(held.until.0 + PASS_BUDGET_MS))).unwrap();
    assert!(!r.leased && !r.lost && r.objects == 1, "taken over, the feed read: {r:?}");
    assert_eq!(st.copies.len(), 1);
    assert_eq!(v.state().lease, None);
    v.drain();
    assert_eq!(v.bucket.borrow()[&graftyard_vault::pack_key(net, id)].0, body, "whole");
}

/// `vault-copy-cron`, `state/copy`'s lease: two copy invocations that overlap (a copy pass of a minute still copying
/// when the next minute's starts) never both copy. The second finds the first's live lease, ends with `state/copy`
/// unwritten, and copies nothing; the first records its copies and frees the lease. A copy pass killed mid-copy leaves
/// its lease, which the next copy invocation waits out, writing nothing until `LEASE_MS` from the dead one's start,
/// then takes over and resumes the copy from the part it uploaded. Neither ever writes `state/vault`.
#[test]
fn a_copy_invocation_holds_state_copy_s_lease_and_a_dead_one_s_is_taken_over() {
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    let net = NetworkId(DbId(1));
    let pack = |n: u128| PackId(Ulid((u128::from(T0) << 80) | n));
    let bytes = |n: u128| format!("PACK {n}, long enough for several of the model's parts").into_bytes();
    {
        let mut i = inst.borrow_mut();
        for n in 1..=6 {
            i.packs.insert(pack(n), (net, bytes(n)));
            i.add(repo(1), entry(n as u64, T0, vec![push(n as u64, Some(stored(pack(n), &bytes(n))))]));
        }
        i.feed(T0);
    }
    v.now.set(T0 + 30_000);
    block_on(pass(&v)).unwrap();
    let feed_etag = v.etag.get();
    v.part.set(16);
    v.tick.set(1_000);
    let (first, second) = (
        Hold { holder: 1, start: Timestamp(T0 + 30_000), longest: u64::MAX },
        Hold { holder: 2, start: Timestamp(T0 + 31_000), longest: u64::MAX },
    );
    let (a, b) = block_on(async {
        let a = Box::pin(copies_until(&v, &first, Timestamp(T0 + 30_000 + graftyard_vault::COPY_BUDGET_MS)));
        let b = Box::pin(async {
            while v.opened.borrow().is_empty() {
                Sleep { v: &v, wake: v.now.get() + 100, registered: false }.await;
            }
            let before = v.copy_etag.get();
            let r = copies_until(&v, &second, Timestamp(v.now.get() + graftyard_vault::COPY_BUDGET_MS)).await;
            (r, before, v.copy_etag.get())
        });
        futures_util::future::join(a, b).await
    });
    let (a, (b, before, after)) = (a.unwrap().0, b);
    let b = b.unwrap().0;
    assert!(b.leased && !b.lost && b.tried == 0, "the second finds the first's lease: {b:?}");
    assert_eq!(before, after, "and writes nothing");
    assert!(!a.lost && a.packs == 6, "{a:?}");
    let cs = v.copy_state();
    assert_eq!((cs.done.len(), cs.lease), (6, None), "the first records its copies and frees the lease");
    assert_eq!(v.etag.get(), feed_etag, "no copy pass writes state/vault");
    assert_eq!(v.opened.borrow().len(), 6, "each pack read once");

    // A copy pass killed after its first part, with the lease held.
    let id = pack(7);
    let big = (0..200u8).collect::<Vec<u8>>();
    inst.borrow_mut().packs.insert(id, (net, big.clone()));
    inst.borrow_mut().add(repo(1), entry(7, T0, vec![push(7, Some(stored(id, &big)))]));
    inst.borrow_mut().feed(T0 + 60_000);
    v.tick.set(0);
    v.now.set(T0 + 90_000);
    let f = block_on(pass(&v)).unwrap().0;
    assert_eq!((f.trimmed, v.state().copies.len()), (6, 1), "the feed pass removed the six: {f:?}");
    v.tick.set(1_000);
    let dead = Hold { holder: 7, start: Timestamp(T0 + 90_000), longest: u64::MAX };
    let killed = block_on(async {
        let c = Box::pin(copies_until(&v, &dead, Timestamp(T0 + 90_000 + graftyard_vault::COPY_BUDGET_MS)));
        let kill = Box::pin(async {
            while v.uploads.borrow().values().all(|u| u.parts.is_empty()) {
                Sleep { v: &v, wake: v.now.get() + 100, registered: false }.await;
            }
        });
        matches!(futures_util::future::select(c, kill).await, futures_util::future::Either::Right(_))
    });
    assert!(killed, "the copy pass was still copying");
    let held = v.copy_state().lease.expect("the dead copy pass's lease");
    assert_eq!(held, Lease { holder: 7, until: Timestamp(T0 + 90_000 + LEASE_MS) });
    v.tick.set(0);
    v.now.set(held.until.0 - 1);
    let before = v.copy_etag.get();
    let early = Hold { holder: 8, start: v.now(), longest: u64::MAX };
    let (r, _) = block_on(copies_until(&v, &early, Timestamp(v.now.get() + 30_000))).unwrap();
    assert!(r.leased && r.tried == 0, "{r:?}");
    assert_eq!(v.copy_etag.get(), before, "a copy pass that finds a live lease writes nothing");
    // The feed side is not held by state/copy's lease: a feed pass runs meanwhile.
    assert!(!block_on(pass(&v)).unwrap().0.leased);
    v.now.set(held.until.0);
    let late = Hold { holder: 9, start: v.now(), longest: u64::MAX };
    let (r, cs) = block_on(copies_until(&v, &late, Timestamp(v.now.get() + 30_000))).unwrap();
    assert!(!r.leased && !r.lost && r.packs == 1, "taken over, the copy finished: {r:?}");
    assert_eq!(cs.lease, None);
    assert_eq!(v.bucket.borrow()[&graftyard_vault::pack_key(net, id)].0, big, "whole");
    assert!(v.copy_state().copying.is_empty());
}

/// `vault-copy-cron`'s hand-off, with a fork between feed and copy. A fork whose chain was backfilled owes a pack
/// under its own id until the backfill reads its `Genesis`, which moves it to network 3 (`VaultState::fork`). The copy
/// invocation reads `state/vault` without a lease, so it reads a state from before the fork or after it:
/// - before, the copy waits on the unread `Genesis` and asks the install for nothing under the fork's own id;
/// - after, each pack is copied once, under network 3.
///
/// Then a feed round lands between the copies and the feed's trim, owing a new pack: the trim takes each finished copy
/// out of `copies` exactly once, no finished copy is offered again while still owed, the new pack is copied the minute
/// after, and the copy side forgets what the feed side removed.
#[test]
fn a_fork_between_the_feed_and_the_copies_moves_nothing_twice_and_the_trim_takes_each_copy_once() {
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    let id = |n: u128| PackId(Ulid((u128::from(T0) << 80) | n));
    let body = |n: u128| format!("PACK {n} of the fork").into_bytes();
    let own = NetworkId::of_root(RepoId(DbId(FORK)));
    let pk = |network, n| graftyard_vault::Copy::Pack {
        network,
        id: id(n),
        checksum: sum(&body(n)),
        bytes: body(n).len() as u64,
    };
    {
        let mut i = inst.borrow_mut();
        for n in 2..=3 {
            i.packs.insert(id(n), (NET3, body(n)));
        }
        i.add(repo(FORK), genesis(T0));
        i.add(repo(FORK), entry(2, T0, vec![push(2, Some(stored(id(2), &body(2))))]));
        i.add(repo(FORK), entry(3, T0, vec![push(3, Some(stored(id(3), &body(3))))]));
        // The feed carried the chain to 3 before this vault started.
        i.state.cursors.0.insert(repo(FORK), Index(3));
    }
    // As `a_backfilled_fork_s_genesis_moves_what_it_owed_to_its_network`: entry 3 absorbed under the fork's own id from
    // the feed, entries 1 and 2 still to fill.
    let mut st = VaultState { walked: Some(Timestamp(T0)), ..VaultState::default() };
    st.feed.cursors.0.insert(repo(FORK), Index(3));
    graftyard_vault::absorb(
        &mut st,
        repo(FORK),
        &[inst.borrow().logs[&repo(FORK)][2].clone()],
        "feed/x",
        Timestamp(T0),
    );
    st.backfill.insert(repo(FORK), graftyard_vault::Backfill { next: Index(1), until: Some(Index(3)) });
    assert_eq!(st.copies.iter().cloned().collect::<Vec<_>>(), vec![pk(own, 3)]);
    v.bucket.borrow_mut().insert(STATE_KEY.into(), (st.encode(), T0, None));

    // Before the fork: the copy pass holds the pack back.
    v.now.set(T0 + 30_000);
    let c = v.copy();
    assert_eq!((c.tried, c.held), (0, 1), "the copy waits on the unread Genesis: {c:?}");
    assert!(v.copied.borrow().is_empty(), "nothing asked under the fork's own id");
    // The feed pass fills entries 1 and 2: the Genesis moves the pack to network 3, and entry 2 owes another there.
    let f = block_on(pass(&v)).unwrap().0;
    assert_eq!(f.backfilled, 2, "{f:?}");
    assert_eq!(v.state().copies.iter().cloned().collect::<Vec<_>>(), vec![pk(NET3, 2), pk(NET3, 3)]);
    // After the fork: both are copied under network 3, and stay owed in `state/vault` until the feed's trim.
    v.now.set(T0 + 90_000);
    let c = v.copy();
    assert_eq!((c.packs, c.held), (2, 0), "{c:?}");
    assert_eq!(v.state().copies.len(), 2);
    // A feed round lands between the copies and the trim, with a third pack; a copy pass before the trim offers
    // neither finished copy again.
    {
        let mut i = inst.borrow_mut();
        i.packs.insert(id(4), (NET3, body(4)));
        i.add(repo(FORK), entry(4, T0, vec![push(4, Some(stored(id(4), &body(4))))]));
        i.feed(T0 + 60_000);
    }
    assert_eq!(v.copy().tried, 0, "a finished copy still owed is not offered again");
    let f = block_on(pass(&v)).unwrap().0;
    assert_eq!((f.objects, f.trimmed), (1, 2), "{f:?}");
    assert_eq!(v.state().copies.iter().cloned().collect::<Vec<_>>(), vec![pk(NET3, 4)]);
    v.now.set(T0 + 150_000);
    let r = v.run();
    assert_eq!((r.packs, r.trimmed), (1, 0), "the new pack is copied; the feed pass read state/copy before: {r:?}");
    v.now.set(T0 + 210_000);
    let r = v.run();
    assert_eq!((r.trimmed, r.tried), (1, 0), "{r:?}");
    v.now.set(T0 + 270_000);
    v.run();
    let cs = v.copy_state();
    assert!(v.state().copies.is_empty() && cs.done.is_empty() && cs.missed.is_empty(), "{cs:?}");
    let want: Vec<String> = (2..=4).map(|n| graftyard_vault::pack_key(NET3, id(n))).collect();
    assert_eq!(v.keys("pack/"), want);
    assert_eq!(*v.copied.borrow(), vec![NET3; 3], "each copied once, never under the fork's own id");
    assert_eq!(v.state().missed, 0);
}

/// A token revoked between the pass's feed page and its copies: the 401 stops the pass, the pack stays owed and is not
/// counted missed, and a pass after the token is back stores it.
#[test]
fn a_401_on_a_copy_stops_the_pass_and_keeps_the_copy_owed() {
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    let net = NetworkId(DbId(1));
    let id = PackId(Ulid((u128::from(T0) << 80) | 1));
    let body = b"PACK one".to_vec();
    inst.borrow_mut().packs.insert(id, (net, body.clone()));
    inst.borrow_mut().add(repo(1), entry(1, T0, vec![push(1, Some(stored(id, &body)))]));
    inst.borrow_mut().feed(T0);
    v.now.set(T0 + 30_000);
    v.revoked_packs.set(true);
    block_on(pass(&v)).unwrap();
    let e = block_on(copies(&v)).unwrap_err();
    assert!(e.contains("401"), "{e}");
    assert!(v.keys("pack/").is_empty());
    assert_eq!(v.copy_state().lease, None, "a failed copy pass frees its lease");
    v.revoked_packs.set(false);
    v.drain();
    assert_eq!(v.keys("pack/"), vec![graftyard_vault::pack_key(net, id)]);
    assert_eq!(v.state().missed, 0);
    // A copy pass that fails before its final write, here on a `state/vault` it can't decode, frees the lease too, so
    // the next minute's copy pass isn't held off for `LEASE_MS`.
    v.bucket.borrow_mut().insert(STATE_KEY.into(), (b"not a state".to_vec(), v.now.get(), None));
    assert!(block_on(copies(&v)).is_err());
    assert_eq!(v.copy_state().lease, None, "a copy pass that fails after taking its lease frees it");
}

/// A pass rerun from an older `state/vault` repeats writes an earlier pass made under the lock. R2 checks the lock
/// before `If-None-Match`, so each repeated create-only put fails with 409 rather than 412; the pass must take the
/// same object as already stored, finish, and store nothing new.
#[test]
fn a_pass_rerun_from_an_older_state_moves_on_over_locked_objects_and_stores_nothing_new() {
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    let net = NetworkId(DbId(1));
    let id = PackId(Ulid((u128::from(T0) << 80) | 1));
    let body = b"PACK one".to_vec();
    let snap = inst.borrow_mut().snapshot(repo(1), 2, 4);
    {
        let mut i = inst.borrow_mut();
        i.packs.insert(id, (net, body.clone()));
        // repo:5 first carried past index 1, so the pass fills entries/ too.
        i.first.insert(repo(5), (4, true));
        i.fill(repo(5), 6);
        i.fill(ChainId::Release, 3);
        i.add(repo(1), entry(1, T0, vec![push(1, Some(stored(id, &body)))]));
        i.add(
            repo(1),
            entry(
                2,
                T0,
                vec![RepoEvent::Archived(Archived {
                    key: snap.clone(),
                    from: Index(0),
                    to: Index(2),
                    from_at: Timestamp(T0),
                    to_at: Timestamp(T0),
                    digest: Digest([4; 32]),
                })],
            ),
        );
        i.feed(T0);
    }
    v.now.set(T0 + 30_000);
    let older = v.bucket.borrow().get("state/vault").cloned();
    assert!(older.is_none(), "the first pass starts from no state");
    v.drain();
    let held: Vec<(String, Vec<u8>)> = v
        .keys("")
        .into_iter()
        .filter(|k| !k.starts_with("state/"))
        .map(|k| {
            let b = v.bucket.borrow()[&k].0.clone();
            (k, b)
        })
        .collect();
    assert!(held.iter().any(|(k, _)| k.starts_with("feed/")));
    assert!(held.iter().any(|(k, _)| k.starts_with("entries/")));
    assert!(held.iter().any(|(k, _)| k.starts_with("pack/")));
    assert!(held.iter().any(|(k, _)| k.starts_with("snapshot/")));
    let after = v.state();
    // Back to no state: the next pass writes every object again, inside the lock.
    v.bucket.borrow_mut().remove("state/vault");
    v.now.set(T0 + 60_000);
    let refused = v.refused_puts.get();
    let (r, _) = block_on(pass(&v)).expect("a repeated pass over locked objects must not fail");
    assert!(v.refused_puts.get() > refused, "the rerun hit the lock's 409");
    let again: Vec<(String, Vec<u8>)> = v
        .keys("")
        .into_iter()
        .filter(|k| !k.starts_with("state/"))
        .map(|k| {
            let b = v.bucket.borrow()[&k].0.clone();
            (k, b)
        })
        .collect();
    assert_eq!(again, held, "nothing new stored, nothing changed");
    assert_eq!((r.packs, r.snapshots), (0, 0));
    assert_eq!(v.state().feed, after.feed);
    assert_eq!(v.state().missed, 0);
}

/// Another object at a key the vault means to write is never called stored: a feed object fails the pass, and a pack
/// whose key holds other bytes counts missed and is left alone.
#[test]
fn another_object_at_the_key_is_never_taken_for_the_one_meant() {
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    inst.borrow_mut().fill(ChainId::Ids, 2);
    inst.borrow_mut().feed(T0);
    let pos = *inst.borrow().objects.keys().next().unwrap();
    let key = graftyard_vault::feed_key(pos);
    v.bucket.borrow_mut().insert(key.clone(), (b"not the object".to_vec(), T0, Some("00".repeat(32))));
    v.now.set(T0 + 30_000);
    let e = block_on(pass(&v)).unwrap_err();
    assert!(e.contains("holds another object"), "{e}");
    assert_eq!(v.bucket.borrow()[&key].0, b"not the object");
    // The same length and no digest metadata is not the same object either.
    let held = Held { size: 8, sha256: None };
    assert!(matches!(taken(Some(held), 8, Some(&Digest([1; 32]))), Taken::Different(_)));
    assert_eq!(taken(Some(Held { size: 8, sha256: None }), 8, None), Taken::Same);
    // A snapshot object has no digest to check, so its size alone tells another object apart.
    assert!(matches!(taken(Some(Held { size: 9, sha256: None }), 8, None), Taken::Different(_)));

    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    let net = NetworkId(DbId(1));
    let id = PackId(Ulid((u128::from(T0) << 80) | 1));
    let body = b"PACK one".to_vec();
    inst.borrow_mut().packs.insert(id, (net, body.clone()));
    inst.borrow_mut().add(repo(1), entry(1, T0, vec![push(1, Some(stored(id, &body)))]));
    inst.borrow_mut().feed(T0);
    let pk = graftyard_vault::pack_key(net, id);
    v.bucket.borrow_mut().insert(pk.clone(), (b"PACK two".to_vec(), T0, Some(Digest([2; 32]).hex())));
    v.now.set(T0 + 30_000);
    v.drain();
    assert_eq!(v.state().missed, 1);
    assert_eq!(v.bucket.borrow()[&pk].0, b"PACK two");
}

const FORK: i64 = 7;
const NET3: NetworkId = NetworkId(DbId(3));

/// A fork's first entry (AM3-WP2a): its `Genesis` names network 3, whose prefix holds its packs.
fn genesis(at: u64) -> Vec<u8> {
    entry(
        1,
        at,
        vec![RepoEvent::Genesis {
            owner: AccountId(DbId(1)),
            network: NET3,
            name: serde_json::from_str("\"fork\"").unwrap(),
            fork_of: Some((RepoId(DbId(3)), Index(9))),
        }],
    )
}

/// A fork's packs are its network's (`pack/3/`), never under its own id, which is no network's: the vault copies
/// them from `packs/{id}?network=3` into `pack_key(3, id)`.
#[test]
fn a_fork_s_packs_are_copied_under_its_network_from_its_genesis() {
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    let id = PackId(Ulid((u128::from(T0) << 80) | 1));
    let body = b"PACK a fork's push".to_vec();
    inst.borrow_mut().packs.insert(id, (NET3, body.clone()));
    inst.borrow_mut().add(repo(FORK), genesis(T0));
    inst.borrow_mut().add(repo(FORK), entry(2, T0, vec![push(2, Some(stored(id, &body)))]));
    inst.borrow_mut().feed(T0);
    v.now.set(T0 + 30_000);
    v.drain();
    assert_eq!(v.keys("pack/"), vec![graftyard_vault::pack_key(NET3, id)]);
    assert_eq!(v.bucket.borrow()[&graftyard_vault::pack_key(NET3, id)].0, body);
    assert_eq!(*v.copied.borrow(), vec![NET3], "never tried under the fork's own id");
    let st = v.state();
    assert_eq!(st.networks, BTreeMap::from([(RepoId(DbId(FORK)), NET3)]));
    assert_eq!((st.missed, st.copies.len()), (0, 0));
    assert_eq!(VaultState::decode(&st.encode()).unwrap(), st);
}

/// A backfilled fork absorbs a later row before its index-1 `Genesis`: what it owed under its own id moves to its
/// network once the `Genesis` arrives, and until then the copy loop leaves it owed rather than ask the install for
/// `pack/7/`.
#[test]
fn a_backfilled_fork_s_genesis_moves_what_it_owed_to_its_network() {
    let a = PackId(Ulid((u128::from(T0) << 80) | 1));
    let b = PackId(Ulid((u128::from(T0) << 80) | 2));
    let (ba, bb) = (b"PACK a".to_vec(), b"PACK b".to_vec());
    let own = NetworkId::of_root(RepoId(DbId(FORK)));
    let mut st = VaultState::default();
    graftyard_vault::absorb(
        &mut st,
        repo(FORK),
        &[entry(3, T0, vec![push(3, Some(stored(b, &bb)))])],
        "feed/x",
        Timestamp(T0),
    );
    let owed = |st: &VaultState| st.copies.iter().cloned().collect::<Vec<_>>();
    let pack = |network, id, bytes: &[u8]| graftyard_vault::Copy::Pack {
        network,
        id,
        checksum: sum(bytes),
        bytes: bytes.len() as u64,
    };
    assert_eq!(owed(&st), vec![pack(own, b, &bb)], "a root, as far as the vault knows");
    st.gc.insert(
        graftyard_vault::pack_key(own, b),
        graftyard_vault::Gc { after: Timestamp(T0), probed: None, gone: None, window: None },
    );
    graftyard_vault::absorb(
        &mut st,
        repo(FORK),
        &[genesis(T0), entry(2, T0, vec![push(2, Some(stored(a, &ba)))])],
        "feed/x",
        Timestamp(T0),
    );
    assert_eq!(owed(&st), vec![pack(NET3, a, &ba), pack(NET3, b, &bb)]);
    assert_eq!(st.gc.keys().cloned().collect::<Vec<_>>(), vec![graftyard_vault::pack_key(NET3, b)]);
    assert_eq!(st.networks, BTreeMap::from([(RepoId(DbId(FORK)), NET3)]));

    // In a pass: the fork's index 1 is not read yet (its entries page fails), so its copy under its own id waits.
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    let mut st = VaultState::default();
    graftyard_vault::absorb(
        &mut st,
        repo(FORK),
        &[entry(3, T0, vec![push(3, Some(stored(b, &bb)))])],
        "feed/x",
        Timestamp(T0),
    );
    st.backfill.insert(repo(FORK), graftyard_vault::Backfill { next: Index(1), until: Some(Index(3)) });
    v.bucket.borrow_mut().insert("state/vault".into(), (st.encode(), T0, None));
    v.now.set(T0 + 30_000);
    let r = v.run();
    assert!(r.more, "{r:?}");
    assert!(v.copied.borrow().is_empty(), "nothing asked of pack/{FORK}/");
    assert_eq!(owed(&v.state()), vec![pack(own, b, &bb)], "still owed");
}

/// A root chain's state is written as before forks: no `networks` key, and its packs under its own id.
#[test]
fn a_root_chain_s_state_is_written_as_before_forks() {
    let id = PackId(Ulid(1));
    let mut st = VaultState::default();
    graftyard_vault::absorb(
        &mut st,
        repo(1),
        &[entry(1, T0, vec![push(1, Some(stored(id, b"PACK")))])],
        "feed/x",
        Timestamp(T0),
    );
    assert!(st.networks.is_empty());
    let json = String::from_utf8(st.encode()).unwrap();
    assert_eq!(
        json,
        format!(
            "{{\"feed\":{{\"last\":null,\"cursors\":{{}}}},\"backfill\":{{}},\"copies\":[{{\"pack\":{{\"network\":1,\
             \"id\":\"{id}\",\"checksum\":{},\"bytes\":4}}}}],\"gc\":{{}},\"deleted\":{{}},\
             \"missed\":0,\"undecoded\":0}}",
            serde_json::to_string(&sum(b"PACK")).unwrap()
        )
    );
    assert_eq!(VaultState::decode(json.as_bytes()).unwrap(), st);
    // A state written before `vault-copy-cron` still decodes: its copy turns and resumed copies are ignored, and its
    // copies stay owed.
    let old = json.replace(r#""gc":"#, r#""copy_turn":null,"snap_turn":{"chain":"repo:1"},"copying":[],"gc":"#);
    assert_eq!(VaultState::decode(old.as_bytes()).unwrap(), st);
}

/// M7-WP7, the restore planner (`graftyard_vault::restore::plan`): from the vault's own bucket, each chain's rows to the
/// cutoff by `at`, from entry 1 or from the newest snapshot at or below it when the rows below were archived and
/// dropped, every stored pack those rows name and none after, the source's `Release` group left out, a chain created
/// after the cutoff left out, and a chain with a gap below the cutoff stuck, not opened.
#[test]
fn a_restore_takes_each_chain_to_the_cutoff_from_what_the_vault_holds() {
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    let (r1, r6) = (repo(1), repo(6));
    let net1 = NetworkId(DbId(1));
    let pack = |n: u128| PackId(Ulid((u128::from(T0) << 80) | n));
    let bytes = |n: u128| format!("PACK pack {n} of repo 1").into_bytes();
    // repo:6 was archived below 21 and dropped, with a snapshot of both tiers at 15 standing in.
    let snap = inst.borrow_mut().snapshot(r6, 15, 2);
    let snap_meta = inst.borrow_mut().snapshot_meta(r6, 15, 2);
    let ids = ChainId::Identity(AccountId(DbId(7100002)));
    {
        let mut i = inst.borrow_mut();
        for n in 1..=3 {
            i.packs.insert(pack(n), (net1, bytes(n)));
        }
        i.first.insert(r6, (21, false));
    }
    // Minute by minute: entry k of each chain is written at minute k.
    let minute = |k: u64| T0 + k * 60_000;
    for k in 1..=6u64 {
        {
            let mut i = inst.borrow_mut();
            let p = match k {
                2 => Some(stored(pack(1), &bytes(1))),
                4 => Some(stored(pack(2), &bytes(2))),
                6 => Some(stored(pack(3), &bytes(3))),
                _ => None,
            };
            i.add(r1, entry(k, minute(k), vec![push(k, p)]));
            i.add(ids, entry(k, minute(k), Vec::new()));
            i.add(ChainId::Release, entry(k, minute(k), Vec::new()));
            if k == 1 {
                for j in 1..=26u64 {
                    i.add(r6, entry(j, minute(1), Vec::new()));
                }
            }
            if k == 5 {
                i.add(repo(9), entry(1, minute(5), Vec::new()));
            }
        }
        inst.borrow_mut().feed(minute(k));
        v.now.set(minute(k) + 1_000);
        v.drain();
    }
    let objects: BTreeMap<String, Vec<u8>> =
        v.bucket.borrow().iter().map(|(k, (b, ..))| (k.clone(), b.clone())).collect();

    // The cutoff is entry 4's minute exactly: entry 4 is taken, entry 5 is not.
    let cutoff = Timestamp(minute(4));
    let p = graftyard_vault::restore::plan(&objects, &v.state().networks, cutoff).unwrap();
    assert!(!p.chains.contains_key(&ChainId::Release), "the source's Release group is never restored");
    assert!(!p.chains.contains_key(&repo(9)), "a chain created after the cutoff is not restored");
    assert_eq!(p.newest, Some(Timestamp(minute(4))));

    let one = &p.chains[&r1];
    assert_eq!((one.first, one.index(), one.stuck.as_deref()), (Index(1), Index(4), None));
    assert_eq!(one.rows, inst.borrow().logs[&r1][..4].to_vec());
    assert_eq!(one.after, inst.borrow().logs[&r1][4..].to_vec(), "rows 5 and 6, past the cutoff, for step 4");
    let want = |n: u128| graftyard_vault::restore::PackNeed {
        network: net1,
        id: pack(n),
        checksum: sum(&bytes(n)),
        bytes: bytes(n).len() as u64,
        index: Index(2 * n as u64),
    };
    assert_eq!(one.packs, vec![want(1), want(2)], "pack 3 is named after the cutoff");
    assert_eq!(p.chains[&ids].index(), Index(4));

    // repo:6 starts from its snapshot: the vault holds its rows from 21, and 16..20 nowhere.
    let six = &p.chains[&r6];
    assert_eq!((six.snapshot.clone(), six.first), (vec![snap, snap_meta], Index(16)));
    assert_eq!(six.stuck.as_deref(), Some("entry 16 is not in the vault"));
}

/// What `graft-ops` pages the vault's lag on (`status-pull`, `behind_ms`): a pass that stops at `PAGES_PER_PASS` with
/// feed pages left says so; one that reads the feed to its end does not, however old its newest object is, as on an
/// install that committed nothing for 30 minutes.
#[test]
fn only_a_pass_that_left_feed_pages_unread_says_it_trails_the_feed() {
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    inst.borrow_mut().fill(ChainId::Release, 1);
    inst.borrow_mut().feed(T0);
    v.now.set(T0 + 30 * 60_000);
    let idle = v.run();
    assert_eq!((idle.lag_ms, idle.feed_left), (Some(30 * 60_000), false), "{idle:?}");

    let objects = graftyard_vault::PAGES_PER_PASS * export::BATCHES_PAGE + 5;
    for n in 0..objects as u64 {
        inst.borrow_mut().fill(ChainId::Release, 1);
        inst.borrow_mut().feed(T0 + 31 * 60_000 + n);
    }
    let behind = v.run();
    assert!(behind.feed_left && behind.more, "{behind:?}");
    let caught_up = v.run();
    assert!(!caught_up.feed_left, "{caught_up:?}");
    assert_eq!(kept_from_1(&v, &[])[&ChainId::Release].len(), objects + 1);
}

fn entry_in(format: graftyard_raft::Format, i: u64, at: u64, events: Vec<RepoEvent>) -> Vec<u8> {
    let row = entry(i, at, events);
    let mut e: LogEntry<RepoEvent> = codec::from_bytes(&row).unwrap();
    e.format = format;
    codec::to_bytes(&e)
}

fn collect(consumed: Vec<PackId>, live: PackRef) -> RepoEvent {
    RepoEvent::Gc(GcEvent::Collect(Box::new(Collect {
        read_at: Index(1),
        moves: 0,
        consumed,
        live,
        cruft: None,
        expire: Vec::new(),
    })))
}

/// F232: a GC run's replaced packs join the candidates at its time plus `CONSUMED_KEEP`, as the sweeper deletes them:
/// its consumed packs, and the pushed stored packs at or below the chain's last promotion when it committed. A pushed
/// pack above that promotion waits for the run after the next promotion; the run's own live pack never joins, nor does
/// anything of a 32.45 `Collect`, which writes no `gc_runs` row for the sweeper to delete by.
#[test]
fn a_gc_run_s_replaced_packs_join_the_candidates_at_its_keep() {
    let p = |n: u128| PackId(Ulid((u128::from(T0) << 80) | n));
    let s = |n: u128| stored(p(n), format!("PACK {n}").as_bytes());
    let key = |n: u128| graftyard_vault::pack_key(NetworkId(DbId(1)), p(n));
    let promoted = |from, to, n| RepoEvent::Promoted(Promoted { from: Index(from), to: Index(to), pack: s(n) });
    let run_at = T0 + DAY;
    let mut st = VaultState::default();
    let start = RepoEvent::Gc(GcEvent::Start);
    let old = PackId(Ulid((u128::from(T0 - DAY) << 80) | 1));
    let rows = vec![
        entry(1, T0, vec![push(1, Some(stored(old, b"PACK 0")))]),
        entry_in(graftyard_git::gc::REPO_FORMAT_GC, 2, T0, vec![start]),
        entry(3, T0, vec![push(2, Some(s(2))), push(3, Some(PackRef::Inline(b"PACK".to_vec())))]),
        entry(4, T0, vec![promoted(1, 3, 10)]),
        entry(5, T0, vec![push(4, Some(s(3)))]),
        entry_in(graftyard_git::gc::REPO_FORMAT_GC, 6, run_at, vec![collect(vec![p(10)], s(20))]),
    ];
    graftyard_vault::absorb(&mut st, repo(1), &rows, "feed/x", Timestamp(T0));
    assert!(st.gc.is_empty(), "a 32.45 run deletes nothing at the install: {:?}", st.gc);
    graftyard_vault::absorb(
        &mut st,
        repo(1),
        &[entry_in(REPO_FORMAT_GC_GUARD, 7, run_at, vec![collect(vec![p(10)], s(20))])],
        "feed/x",
        Timestamp(T0),
    );
    let after = Timestamp(run_at + CONSUMED_KEEP);
    let candidates: BTreeMap<String, Timestamp> = st.gc.iter().map(|(k, g)| (k.clone(), g.after)).collect();
    // Pack 1 was pushed before the chain's `Start`, so `absorb` did not track it: a pass lists it (`older`).
    assert_eq!(candidates, BTreeMap::from([(key(2), after), (key(10), after)]));
    assert_eq!(st.older, BTreeMap::from([(repo(1), (Timestamp(T0), after))]));
    // A pass lists the vault's own copies of the network's packs and adds those older than `Start`.
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    // Pack 3, pushed after `Start` above the promotion, is not the first run's: it waits for the next.
    for (id, b) in [(old, &b"PACK 0"[..]), (p(2), b"PACK 2"), (p(3), b"PACK 3")] {
        v.bucket.borrow_mut().insert(graftyard_vault::pack_key(NetworkId(DbId(1)), id), (b.to_vec(), T0, None));
    }
    v.bucket.borrow_mut().insert("state/vault".into(), (st.encode(), T0, None));
    v.now.set(run_at + 60_000);
    v.run();
    st = v.state();
    let older = graftyard_vault::pack_key(NetworkId(DbId(1)), old);
    assert_eq!(st.gc.get(&older).map(|g| g.after), Some(after), "the pre-Start push joins at the first run's keep");
    assert!(st.older.is_empty());

    // The next promotion covers pack 3's entry; the run after it replaces pack 3 and the first run's live pack.
    let later = run_at + 2 * DAY;
    graftyard_vault::absorb(
        &mut st,
        repo(1),
        &[
            entry(8, later, vec![promoted(4, 7, 11)]),
            entry_in(REPO_FORMAT_GC_GUARD, 9, later, vec![collect(vec![p(11), p(20)], s(21))]),
        ],
        "feed/x",
        Timestamp(T0),
    );
    let after2 = Timestamp(later + CONSUMED_KEEP);
    let candidates: BTreeMap<String, Timestamp> = st.gc.iter().map(|(k, g)| (k.clone(), g.after)).collect();
    let want = BTreeMap::from([
        (graftyard_vault::pack_key(NetworkId(DbId(1)), old), after),
        (key(2), after),
        (key(10), after),
        (key(3), after2),
        (key(11), after2),
        (key(20), after2),
    ]);
    assert_eq!(candidates, want);
    assert_eq!(st.pushed, BTreeMap::from([(repo(1), Vec::new())]), "every pushed pack was covered");
    assert_eq!(VaultState::decode(&st.encode()).unwrap(), st);
}

/// A chain's `GcEvent::Windows` shortens the vault's own delays only in a test-faults vault (BF-87): the candidate's
/// keep, its probe interval and its delay past the install's deletion. A product vault keeps `RESTORE_WINDOW` and
/// `CONSUMED_KEEP` whatever the install's log says.
#[test]
fn only_a_test_faults_vault_takes_a_chain_s_shortened_windows() {
    let p = |n: u128| PackId(Ulid((u128::from(T0) << 80) | n));
    let s = |n: u128| stored(p(n), format!("PACK {n}").as_bytes());
    let w = graftyard_git::gc::Windows {
        cruft_keep_ms: 600_000,
        ref_log_keep_ms: 1_200_000,
        consumed_keep_ms: 300_000,
        every_ms: 120_000,
    };
    let mut st = VaultState::default();
    graftyard_vault::absorb(
        &mut st,
        repo(1),
        &[
            entry_in(REPO_FORMAT_GC_GUARD, 1, T0, vec![RepoEvent::Gc(GcEvent::Windows(w))]),
            entry_in(REPO_FORMAT_GC_GUARD, 2, T0, vec![collect(vec![p(10)], s(20))]),
        ],
        "feed/x",
        Timestamp(T0),
    );
    let g = &st.gc[&graftyard_vault::pack_key(NetworkId(DbId(1)), p(10))];
    let gone = |t: u64| graftyard_vault::Gc { gone: Some(Timestamp(t)), probed: Some(Timestamp(t)), ..g.clone() };
    use graftyard_vault::{GcStep, gc_step};
    if cfg!(feature = "test-faults") {
        assert_eq!((g.after, g.window), (Timestamp(T0 + 300_000), Some(1_200_000)));
        assert_eq!(gc_step(&gone(T0), Timestamp(T0 + 1_199_999)), GcStep::Wait);
        assert_eq!(gc_step(&gone(T0), Timestamp(T0 + 1_200_000)), GcStep::Delete);
        let probed = graftyard_vault::Gc { probed: Some(Timestamp(T0 + 300_000)), ..g.clone() };
        // A day's probe interval in 35 days, scaled to 20 minutes: 34,285 ms.
        assert_eq!(gc_step(&probed, Timestamp(T0 + 300_000 + 34_284)), GcStep::Wait);
        assert_eq!(gc_step(&probed, Timestamp(T0 + 300_000 + 34_285)), GcStep::Probe);
    } else {
        assert_eq!((g.after, g.window), (Timestamp(T0 + CONSUMED_KEEP), None));
        assert_eq!(gc_step(&gone(T0), Timestamp(T0 + LOCK_DAYS * DAY - 1)), GcStep::Wait);
        assert!(st.windows.is_empty());
    }
}

/// F230: an entry whose inline pack a guarded GC run covered stays whole in the vault object that holds it until the
/// entries endpoint has answered 410 `INLINE_GONE` for it for a restore window; then the object is written again under
/// `stripped/` with only that entry stripped, and the original deleted. A restore takes the chain from a snapshot past
/// the stripped entry, and is stuck without one; while the original is still held, it takes the whole rows.
#[test]
fn a_collected_inline_entry_leaves_its_vault_object_a_restore_window_after_the_install_s_gc() {
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    let (r1, ids) = (repo(1), ChainId::Identity(AccountId(DbId(7100002))));
    let p = |n: u128| PackId(Ulid((u128::from(T0) << 80) | n));
    let s = |n: u128| stored(p(n), format!("PACK {n}").as_bytes());
    let inline = |b: &[u8]| Some(PackRef::Inline(b.to_vec()));
    let run_at = T0 + 60_000;
    {
        let mut i = inst.borrow_mut();
        for n in [10, 20] {
            i.packs.insert(p(n), (NetworkId(DbId(1)), format!("PACK {n}").into_bytes()));
        }
        i.add(r1, entry_in(graftyard_git::gc::REPO_FORMAT_GC, 1, T0, vec![RepoEvent::Gc(GcEvent::Start)]));
        i.add(r1, entry(2, T0, vec![push(2, inline(b"PACK collected"))]));
        i.add(r1, entry(3, T0, vec![RepoEvent::Promoted(Promoted { from: Index(1), to: Index(2), pack: s(10) })]));
        // Entry 4's inline pack is above the promotion: the run does not cover it, so the install keeps it.
        i.add(r1, entry(4, T0, vec![push(4, inline(b"PACK kept"))]));
        i.add(r1, entry_in(REPO_FORMAT_GC_GUARD, 5, run_at, vec![collect(vec![p(10)], s(20))]));
        i.add(ids, entry(1, T0, Vec::new()));
        i.feed(run_at);
    }
    v.now.set(run_at + 1_000);
    v.drain();
    let feed = v.keys("feed/");
    assert_eq!(feed.len(), 1);
    let original = v.bucket.borrow()[&feed[0]].0.clone();
    let st = v.state();
    assert_eq!(st.strip.keys().collect::<Vec<_>>(), vec![&feed[0]], "{:?}", st.strip);
    assert_eq!(st.inlined[&r1], vec![(Index(4), feed[0].clone())], "entry 4 waits for a later run");

    // The install archives and drops entries below 6, so the entries endpoint answers a plain 410 for them, which is
    // no GC; it deletes entry 2's inline key a day after the run's keep, and the vault probes daily from the keep.
    inst.borrow_mut().first.insert(r1, (6, false));
    let gc_day = run_at + CONSUMED_KEEP + DAY;
    let (mut gone_at, mut stripped_at) = (None, None);
    let keep_waits = || v.state().strip.contains_key(&feed[0]);
    // Entry 4 holds the object back until a later run covers it, so the original stays.
    for day in 0..(CONSUMED_KEEP / DAY + 2 + LOCK_DAYS + 2) {
        let t = run_at + 60_000 + day * DAY;
        if t >= gc_day {
            inst.borrow_mut().inline_gone.insert((r1, 2));
        }
        v.now.set(t);
        v.run();
        gone_at = gone_at.or(v.state().strip.get(&feed[0]).and_then(|e| e[0].2.gone));
    }
    assert!(gone_at.is_some_and(|g| g.0 >= gc_day && g.0 < gc_day + DAY), "{gone_at:?}");
    assert!(keep_waits() && v.keys("stripped/").is_empty(), "an object with an uncovered inline entry stays whole");
    assert_eq!(v.bucket.borrow()[&feed[0]].0, original);

    // A later run covers entry 4; the install deletes its key a day after that run's keep.
    let later = v.now.get() + DAY;
    {
        let mut i = inst.borrow_mut();
        i.packs.insert(p(11), (NetworkId(DbId(1)), b"PACK 11".to_vec()));
        i.packs.insert(p(21), (NetworkId(DbId(1)), b"PACK 21".to_vec()));
        let s11 = stored(p(11), b"PACK 11");
        i.add(r1, entry(6, later, vec![RepoEvent::Promoted(Promoted { from: Index(3), to: Index(5), pack: s11 })]));
        i.add(r1, entry_in(REPO_FORMAT_GC_GUARD, 7, later, vec![collect(vec![p(11)], stored(p(21), b"PACK 21"))]));
        // The chain's next snapshot, past both entries the vault strips (F345), committed after the cutoff below.
        let snap = i.snapshot(r1, 7, 2);
        i.add(r1, entry(8, later + 1_000, vec![archived(&snap)]));
        i.feed(later);
    }
    v.now.set(later + 1_000);
    v.drain();
    assert!(v.state().inlined[&r1].is_empty());
    // Entry 4 is gone from a day after the keep, served again on the day its window ends (a restore at the install put
    // it back), and gone for good from the day after: the probe after the window finds it served, and the clock starts
    // over at the next 410.
    let gc4 = later + CONSUMED_KEEP + DAY;
    let back = gc4 + LOCK_DAYS * DAY;
    for day in 0..(CONSUMED_KEEP / DAY + 2 + 2 * LOCK_DAYS + 4) {
        let t = later + 60_000 + day * DAY;
        if t >= gc4 && !(back..back + DAY).contains(&t) {
            inst.borrow_mut().inline_gone.insert((r1, 4));
        } else {
            inst.borrow_mut().inline_gone.remove(&(r1, 4));
        }
        v.now.set(t);
        v.run();
        if stripped_at.is_none() && !v.keys("stripped/").is_empty() {
            stripped_at = Some(t);
        }
    }
    let stripped_at = stripped_at.expect("the object was written again");
    let again = back + DAY;
    assert!(stripped_at >= again + LOCK_DAYS * DAY, "a window after the 410 that held, not the first: {stripped_at}");
    assert!(stripped_at < again + (LOCK_DAYS + 2) * DAY, "{stripped_at}");
    // F406: the later run's feed object, past its own lock by then, was compacted into `entries/`.
    assert!(!v.keys("feed/").contains(&feed[0]), "the original is deleted");
    assert!(!keep_waits());

    // Only entries 2 and 4 are stripped, each to its digest and references; every other row is byte for byte.
    let cut = export::decode_object(&v.bucket.borrow()[&format!("stripped/{}", feed[0])].0).unwrap();
    let whole = export::decode_object(&original).unwrap();
    assert_eq!(cut.batch, whole.batch);
    for ((c, first, rows), (_, _, was)) in cut.entries.iter().zip(&whole.entries) {
        for (n, (row, was)) in rows.iter().zip(was).enumerate() {
            let i = first.0 + n as u64;
            if *c == r1 && (i == 2 || i == 4) {
                assert_eq!(row[0], graftyard_vault::STRIPPED_ROW);
                let sr = graftyard_git::inline::StrippedRow::decode(&row[1..]).unwrap();
                assert_eq!(sr.refs.len(), 1);
                let back = graftyard_git::inline::restore(&sr, |_| {
                    Some(if i == 2 { b"PACK collected".to_vec() } else { b"PACK kept".to_vec() })
                });
                assert_eq!(back.unwrap().as_deref(), Some(&was[..]), "the reference names the bytes it held");
            } else {
                assert_eq!(row, was, "{c} entry {i}");
            }
        }
    }

    // A restore: stuck without a snapshot past entry 4, from one at entry 5 with one, and the same while the vault
    // still holds the original beside its stripped copy.
    // Without the vault's own snapshot, so each case below names the snapshots it has.
    let mut objects: BTreeMap<String, Vec<u8>> = v
        .bucket
        .borrow()
        .iter()
        .filter(|(k, _)| !k.starts_with("snapshot/"))
        .map(|(k, (b, ..))| (k.clone(), b.clone()))
        .collect();
    let cutoff = Timestamp(later);
    let plan = |o: &BTreeMap<String, Vec<u8>>| graftyard_vault::restore::plan(o, &BTreeMap::new(), cutoff).unwrap();
    let stuck = plan(&objects).chains[&r1].stuck.clone().unwrap_or_default();
    assert!(stuck.contains("entry 4 lost its inline packs"), "{stuck}");
    assert_eq!(plan(&objects).chains[&ids].stuck, None, "another chain in the object restores as before");
    let snap =
        |to| R2Key::Snapshot { chain: r1, tier: Tier::Core, from: Index(0), to: Index(to), digest: Digest([4; 32]) };
    let meta = |to| R2Key::Snapshot {
        chain: r1,
        tier: Tier::Metadata,
        from: Index(0),
        to: Index(to),
        digest: Digest([5; 32]),
    };
    objects.insert(snap(3).to_string(), Vec::new());
    objects.insert(meta(3).to_string(), Vec::new());
    assert!(plan(&objects).chains[&r1].stuck.is_some(), "a snapshot below a stripped entry does not do");
    // `restore-snapshot`: a start needs both tiers at one `to`, which the install loads; a core snapshot alone does not
    // do, and the newest `to` with both is taken.
    objects.insert(snap(5).to_string(), Vec::new());
    let stuck = plan(&objects).chains[&r1].stuck.clone().unwrap_or_default();
    assert!(stuck.contains("past entry 4 has both tiers at one index (the newest, at 5, lacks one)"), "{stuck}");
    objects.insert(meta(5).to_string(), Vec::new());
    objects.insert(snap(6).to_string(), Vec::new());
    let one = plan(&objects).chains[&r1].clone();
    assert_eq!((one.first, one.index(), one.stuck.as_deref()), (Index(6), Index(7), None));
    assert_eq!(one.snapshot, vec![snap(5), meta(5)], "core first, at the newest `to` with both tiers, not 6");
    assert_eq!(one.rows, inst.borrow().logs[&r1][5..7].to_vec());
    // The vault holds rows 1 to 5, entries 2 and 4 stripped, from which the restore's base is read.
    assert_eq!(one.below.len(), 5);
    let cut: Vec<usize> = (0..5).filter(|n| one.below[*n][0] == graftyard_vault::STRIPPED_ROW).collect();
    assert_eq!(cut, vec![1, 3], "entries 2 and 4 are held stripped");
    assert_eq!(one.below[4], inst.borrow().logs[&r1][4], "entry 5 is whole");
    // A snapshot at the chain's own index leaves no row to post: it is no start.
    let mut top = objects.clone();
    top.retain(|k, _| !k.starts_with("snapshot/"));
    top.insert(snap(7).to_string(), Vec::new());
    top.insert(meta(7).to_string(), Vec::new());
    let stuck = plan(&top).chains[&r1].stuck.clone().unwrap_or_default();
    assert!(stuck.contains("at the chain's index 7"), "{stuck}");
    // While the original is still beside its stripped copy, its whole rows win: the chain restores from entry 1.
    objects.insert(feed[0].clone(), original);
    let whole = plan(&objects).chains[&r1].clone();
    assert_eq!((whole.first, whole.index(), whole.stuck.as_deref()), (Index(1), Index(7), None));
    assert_eq!(whole.rows, inst.borrow().logs[&r1][..7].to_vec());
    assert_eq!(v.refused_deletes.get(), 0, "the original was deleted only once its lock ran out");
}

/// F241, BF-87's own case: the feed first carries a chain from entry 17, above its `GcEvent::Windows` (12) and `Start`
/// (13), so the vault owes entries 1 to 16 and the feed hands it 17 to 31 first. The chain's inline entries 20 to 29,
/// which a run covered, are still tracked and stripped a window after the install's 410 for them, and a test-faults
/// vault still takes the chain's windows.
#[test]
fn a_chain_first_carried_past_its_gc_start_still_strips_its_inline_entries() {
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    let r1 = repo(1);
    let p = |n: u128| PackId(Ulid((u128::from(T0) << 80) | n));
    let s = |n: u128| stored(p(n), format!("PACK {n}").as_bytes());
    let w = graftyard_git::gc::Windows {
        cruft_keep_ms: 600_000,
        ref_log_keep_ms: 1_200_000,
        consumed_keep_ms: 300_000,
        every_ms: 120_000,
    };
    let run_at = T0 + 60_000;
    {
        let mut i = inst.borrow_mut();
        for n in [10, 20] {
            i.packs.insert(p(n), (NetworkId(DbId(1)), format!("PACK {n}").into_bytes()));
        }
        for n in 1..=31u64 {
            let row = match n {
                12 => entry_in(REPO_FORMAT_GC_GUARD, n, T0, vec![RepoEvent::Gc(GcEvent::Windows(w))]),
                13 => entry_in(graftyard_git::gc::REPO_FORMAT_GC, n, T0, vec![RepoEvent::Gc(GcEvent::Start)]),
                20..=29 => entry(n, T0, vec![push(n, Some(PackRef::Inline(format!("PACK inline {n}").into_bytes())))]),
                30 => entry(n, T0, vec![RepoEvent::Promoted(Promoted { from: Index(1), to: Index(29), pack: s(10) })]),
                31 => entry_in(REPO_FORMAT_GC_GUARD, n, run_at, vec![collect(vec![p(10)], s(20))]),
                _ => entry(n, T0, vec![push(n, None)]),
            };
            i.add(r1, row);
        }
        // A snapshot past every entry the vault strips (F345).
        let snap = i.snapshot(r1, 31, 2);
        i.add(r1, entry(32, run_at, vec![archived(&snap)]));
        // Entries below 17 were archived before the feed carried the chain; the entries endpoint still serves them.
        i.first.insert(r1, (17, true));
        i.feed(run_at);
    }
    v.now.set(run_at + 1_000);
    v.drain();
    let feed = v.keys("feed/");
    assert_eq!((feed.len(), v.keys("entries/").len()), (1, 1));
    let st = v.state();
    assert!(st.backfill.is_empty() && st.deferred.is_empty(), "{:?} {:?}", st.backfill, st.deferred);
    let tracked: Vec<u64> = st.strip.get(&feed[0]).map_or(Vec::new(), |e| e.iter().map(|(_, i, _)| i.0).collect());
    assert_eq!(tracked, (20..=29).collect::<Vec<_>>(), "the covered inline entries are tracked in the feed object");
    assert_eq!(st.windows.contains_key(&r1), cfg!(feature = "test-faults"));

    // The install deletes the inline keys a day after the run's keep; the vault strips them a window after that.
    let gc_day = run_at + CONSUMED_KEEP + DAY;
    let mut stripped_at = None;
    for day in 0..(CONSUMED_KEEP / DAY + LOCK_DAYS + 4) {
        let t = run_at + 60_000 + day * DAY;
        if t >= gc_day {
            inst.borrow_mut().inline_gone.extend((20..=29).map(|n| (r1, n)));
        }
        v.now.set(t);
        v.run();
        if stripped_at.is_none() && !v.keys("stripped/").is_empty() {
            stripped_at = Some(t);
        }
    }
    assert!(stripped_at.is_some(), "the feed object was written again without the collected inline packs");
    let cut = export::decode_object(&v.bucket.borrow()[&format!("stripped/{}", feed[0])].0).unwrap();
    let (_, first, rows) = cut.entries.iter().find(|(c, ..)| *c == r1).unwrap();
    let stripped: Vec<u64> = (0..rows.len() as u64)
        .filter(|n| rows[*n as usize][0] == graftyard_vault::STRIPPED_ROW)
        .map(|n| first.0 + n)
        .collect();
    assert_eq!(stripped, (20..=29).collect::<Vec<_>>());
}

/// F339, BF-87's rerun's case: the vault owes `repo:1` a backfill of 1 to 16, and the install's GC already collected the
/// inline packs of entries 14 and 15, which lie below the chain's first stored index. An edge from before the fix
/// answers the whole page 410 `INLINE_GONE`: the backfill stays owed, never taken for an archived range, so the chain's
/// GC state is not dropped. With `stripped=1` served, the page comes with 14 and 15 as `STRIPPED_ROW` rows; the
/// chain's windows and its covered inline entries 20 to 29 are tracked, and 14 and 15's gone clocks start at first
/// sight, so their `entries/` object moves under `stripped/` a window later. On the code before F339 the backfill took
/// the 410 as an archived range and the chain kept no GC state.
#[test]
fn a_backfill_page_past_a_collected_inline_entry_keeps_the_chain_s_gc_state() {
    let inst = RefCell::new(Install { no_stripped: true, ..Install::default() });
    let v = Vault::new(&inst);
    let r1 = repo(1);
    let p = |n: u128| PackId(Ulid((u128::from(T0) << 80) | n));
    let s = |n: u128| stored(p(n), format!("PACK {n}").as_bytes());
    let w = graftyard_git::gc::Windows {
        cruft_keep_ms: 600_000,
        ref_log_keep_ms: 1_200_000,
        consumed_keep_ms: 300_000,
        every_ms: 120_000,
    };
    let run_at = T0 + 60_000;
    let inline = |n: u64| entry(n, T0, vec![push(n, Some(PackRef::Inline(format!("PACK inline {n}").into_bytes())))]);
    {
        let mut i = inst.borrow_mut();
        for n in [10, 20] {
            i.packs.insert(p(n), (NetworkId(DbId(1)), format!("PACK {n}").into_bytes()));
        }
        for n in 1..=31u64 {
            let row = match n {
                12 => entry_in(REPO_FORMAT_GC_GUARD, n, T0, vec![RepoEvent::Gc(GcEvent::Windows(w))]),
                13 => entry_in(graftyard_git::gc::REPO_FORMAT_GC, n, T0, vec![RepoEvent::Gc(GcEvent::Start)]),
                14 | 15 | 20..=29 => inline(n),
                30 => entry(n, T0, vec![RepoEvent::Promoted(Promoted { from: Index(1), to: Index(29), pack: s(10) })]),
                31 => entry_in(REPO_FORMAT_GC_GUARD, n, run_at, vec![collect(vec![p(10)], s(20))]),
                _ => entry(n, T0, vec![push(n, None)]),
            };
            i.add(r1, row);
        }
        // A snapshot past every entry the vault strips (F345).
        let snap = i.snapshot(r1, 31, 2);
        i.add(r1, entry(32, run_at, vec![archived(&snap)]));
        i.first.insert(r1, (17, true));
        i.inline_gone.extend([(r1, 14), (r1, 15)]);
        i.feed(run_at);
    }
    v.now.set(run_at + 1_000);
    let mut gone_pages = 0;
    for _ in 0..3 {
        gone_pages += v.run().gone_pages;
    }
    let st = v.state();
    assert!(gone_pages > 0, "the old edge's page was a 410 INLINE_GONE");
    assert!(st.backfill.contains_key(&r1) && st.deferred.contains_key(&r1), "still owed: {:?}", st.backfill);
    assert!(!st.copies.iter().any(|c| matches!(c, graftyard_vault::Copy::Snapshot { chain, .. } if *chain == r1)));

    inst.borrow_mut().no_stripped = false;
    let seen = run_at + 2_000;
    v.now.set(seen);
    v.drain();
    let st = v.state();
    assert!(st.backfill.is_empty() && st.deferred.is_empty(), "{:?} {:?}", st.backfill, st.deferred);
    assert_eq!(st.windows.contains_key(&r1), cfg!(feature = "test-faults"));
    let feed = v.keys("feed/");
    let tracked: Vec<u64> = st.strip.get(&feed[0]).map_or(Vec::new(), |e| e.iter().map(|(_, i, _)| i.0).collect());
    assert_eq!(tracked, (20..=29).collect::<Vec<_>>(), "the covered inline entries are tracked in the feed object");
    let pages = v.keys("entries/");
    assert_eq!(pages.len(), 1, "{pages:?}");
    let held = export::unframe(&v.bucket.borrow()[&pages[0]].0).unwrap();
    let cut: Vec<usize> = (0..held.len()).filter(|n| held[*n][0] == graftyard_vault::STRIPPED_ROW).collect();
    assert_eq!(cut, vec![13, 14], "entries 14 and 15 are held stripped, the rest whole");
    let clocks: Vec<(u64, Option<Timestamp>)> = st.strip[&pages[0]].iter().map(|(_, i, g)| (i.0, g.gone)).collect();
    assert_eq!(clocks, vec![(14, Some(Timestamp(seen))), (15, Some(Timestamp(seen)))], "gone from first sight");

    let window = if cfg!(feature = "test-faults") { w.ref_log_keep_ms } else { LOCK_DAYS * DAY };
    let mut stripped_at = None;
    for day in 1..(LOCK_DAYS + 3) {
        let t = seen + day * DAY;
        v.now.set(t);
        v.run();
        if stripped_at.is_none() && v.keys("stripped/entries/").len() == 1 {
            stripped_at = Some(t);
        }
    }
    let stripped_at = stripped_at.expect("the entries object was written again under stripped/");
    assert!(stripped_at >= seen + window, "{stripped_at}");
    let mut whole = Vec::new();
    for row in &held {
        export::frame(&mut whole, row);
    }
    assert_eq!(v.bucket.borrow()[&format!("stripped/{}", pages[0])].0, whole, "the rows as the install served them");
}

/// F340, BF-87's second rerun's case, under `vault-copy-cron`: a new vault on an old install owes many backfills, each
/// page of which names more copies, and each read takes 2 s against the feed pass's 20 s budget. The backfill keeps
/// the whole budget, since the copies have an invocation of their own: in the same minutes the copy invocation
/// starts the copies the feed pass named the minute before (bf87w: 74 of 121 passes with no copy budget before F340).
#[test]
fn a_pass_with_a_large_backfill_still_starts_its_owed_copies() {
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    let p = |net: i64, n: u128| PackId(Ulid((u128::from(T0) << 80) | (net as u128) << 16 | n));
    {
        let mut i = inst.borrow_mut();
        for net in 1..=30 {
            let bytes = format!("PACK {net}").into_bytes();
            i.packs.insert(p(net, 1), (NetworkId(DbId(net)), bytes.clone()));
            i.add(repo(net), entry(1, T0, vec![push(1, Some(stored(p(net, 1), &bytes)))]));
            i.add(repo(net), entry(2, T0, vec![push(2, None)]));
            // Entry 1 was archived before the feed carried the chain: the vault owes it a backfill page.
            i.first.insert(repo(net), (2, true));
        }
        i.feed(T0);
    }
    v.now.set(T0 + 30_000);
    v.get_tick.set(2_000);
    let one = v.run();
    // 20 s: the feed's page and the chain list's three (F342) take 8 s, and the backfill's pages the other 12; with
    // F340's copy share it stopped at 10 s left, after one.
    assert!(one.backfilled >= 6, "the backfill used the whole budget: {one:?}");
    assert!(!v.state().backfill.is_empty(), "backfill pages are still left for the next pass");
    assert!(!v.state().copies.is_empty());
    v.now.set(T0 + 90_000);
    let two = v.run();
    assert!(two.tried > 0 && two.packs > 0, "the copy invocation starts the owed copies: {two:?}");
    assert!(two.backfilled > 0, "while the backfill goes on: {two:?}");
}

/// vault9's try rule, under `vault-copy-cron`: the feed is never held back for the copies, and on vault9 a pass's feed
/// ran up to 106 s against its 20 s budget, so the copies started none. Here every feed page takes 25 s: the copy
/// invocation still copies with its whole `COPY_BUDGET_MS`, a minute after the feed pass named the copies.
#[test]
fn a_pass_whose_feed_ran_past_its_budget_still_tries_owed_copies() {
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    let p = |net: i64| PackId(Ulid((u128::from(T0) << 80) | (net as u128) << 16 | 1));
    {
        let mut i = inst.borrow_mut();
        for net in 1..=5 {
            let bytes = format!("PACK {net}").into_bytes();
            i.packs.insert(p(net), (NetworkId(DbId(net)), bytes.clone()));
            i.add(repo(net), entry(1, T0, vec![push(1, Some(stored(p(net), &bytes)))]));
        }
        i.feed(T0);
    }
    v.feed_tick.set(25_000);
    v.now.set(T0 + 30_000);
    let one = v.run();
    assert_eq!((one.objects, one.tried), (1, 0), "the copy invocation read the state before the feed wrote: {one:?}");
    v.now.set(T0 + 90_000);
    let two = v.run();
    assert_eq!((two.tried, two.packs), (5, 5), "copies tried while the feed runs past its budget: {two:?}");
    assert_eq!(two.copy_budget_ms, graftyard_vault::COPY_BUDGET_MS, "{two:?}");
    v.now.set(T0 + 150_000);
    let three = v.run();
    assert_eq!(three.tried, 0, "none copied again: {three:?}");
    assert_eq!(two.trimmed + three.trimmed, 5, "the feed pass removes the five once: {two:?} {three:?}");
    assert!(v.state().copies.is_empty());
}

/// `vault-snapshot-slots`, vault9's try rule: 20 chains each owe a snapshot copy that takes many passes, 30 networks
/// each owe 40 small packs, and every pass's feed runs past the budget, so the copies get `COPY_FLOOR_MS`. On the code
/// before it the stopped snapshots resumed first, took every copy slot for the whole pass, and no pack started behind
/// them for as long as they ran; vault9's networks went 10 to 12 passes untried that way. Now at most
/// `SNAPSHOT_SLOTS` snapshots run at once and packs start past the rest, so every owed network gets a copy tried within
/// each 10 passes, and the snapshots still move.
#[test]
fn a_snapshot_backlog_leaves_every_owed_network_its_turn() {
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    let p = |net: i64, k: u64| PackId(Ulid((u128::from(T0) << 80) | (net as u128) << 16 | u128::from(k)));
    {
        let mut i = inst.borrow_mut();
        for n in 1..=20 {
            let key = i.snapshot(repo(n), 2, 2_000);
            i.add(repo(n), entry(1, T0, vec![push(1, None)]));
            i.add(repo(n), entry(2, T0, vec![archived(&key)]));
        }
        for net in 101..=130 {
            for k in 1..=40 {
                let bytes = format!("PACK {net} {k}").into_bytes();
                i.packs.insert(p(net, k), (NetworkId(DbId(net)), bytes.clone()));
                i.add(repo(net), entry(k, T0, vec![push(k, Some(stored(p(net, k), &bytes)))]));
            }
        }
        i.feed(T0);
    }
    assert!(inst.borrow().snapshots.values().all(|b| b.len() > 200 * 64), "each snapshot takes many passes");
    v.feed_tick.set(25_000);
    v.tick.set(1_000);
    let owed_nets = |v: &Vault| -> BTreeSet<NetworkId> {
        v.state()
            .copies
            .iter()
            .filter_map(|c| match c {
                graftyard_vault::Copy::Pack { network, .. } => Some(*network),
                graftyard_vault::Copy::Snapshot { .. } => None,
            })
            .collect()
    };
    let mut last: BTreeMap<NetworkId, usize> = BTreeMap::new();
    let mut worst = 0;
    let mut snapshot_parts = Vec::new();
    for n in 0..14 {
        v.now.set(T0 + 60_000 * (n as u64 + 1));
        let owed = if n == 0 { (101..=130).map(|net| NetworkId(DbId(net))).collect() } else { owed_nets(&v) };
        v.copied.borrow_mut().clear();
        let r = v.run();
        assert_eq!(r.copy_budget_ms, graftyard_vault::COPY_BUDGET_MS, "the feed past its budget cuts no copy time");
        let tried: BTreeSet<NetworkId> = v.copied.borrow().iter().copied().collect();
        for net in owed {
            let since = last.get(&net).map_or(n + 1, |l| n - l);
            if tried.contains(&net) {
                last.insert(net, n);
            } else {
                worst = worst.max(since);
            }
        }
        snapshot_parts.push(v.copy_state().copying.iter().map(|c| c.parts.len()).sum::<usize>() + r.snapshots);
    }
    assert!(worst < 10, "an owed network went {worst} passes untried");
    assert!(
        snapshot_parts.windows(2).all(|w| w[1] > w[0] || w[1] == 0),
        "the snapshots move every pass: {snapshot_parts:?}"
    );
}

/// `vault-snapshot-slots`, the other way round: 30 networks each owe a pack of many parts and one chain owes a snapshot
/// of many parts, so the packs alone could fill every copy slot for the whole pass. While a snapshot is owed and none
/// runs, the packs leave it a slot and a part of the flight, so it starts in the first pass and moves every pass. Owed
/// from the start, the snapshot heads the queue (`vault-snapshot-turns`); owed once six packs longer than a pass are
/// part-way, it queues behind their resumed copies, and only the slot the packs leave it lets it start.
#[test]
fn a_snapshot_moves_every_pass_while_packs_are_plentiful() {
    for late in [false, true] {
        let inst = RefCell::new(Install::default());
        let v = Vault::new(&inst);
        let p = |net: i64| PackId(Ulid((u128::from(T0) << 80) | (net as u128) << 16 | 1));
        let snap = inst.borrow_mut().snapshot(repo(1), 2, 2_000);
        let owe_snap = |i: &mut Install| {
            i.add(repo(1), entry(1, T0, vec![push(1, None)]));
            i.add(repo(1), entry(2, T0, vec![archived(&snap)]));
        };
        {
            let mut i = inst.borrow_mut();
            if !late {
                owe_snap(&mut i);
            }
            // Late, each pack is longer than a pass copies, so its resumed copy would hold its slot the whole pass.
            let len = if late { 6_400 } else { 640 };
            for net in 101..=130 {
                let bytes: Vec<u8> = (0..len).map(|b| (b * 7 + net as u32) as u8).collect();
                i.packs.insert(p(net), (NetworkId(DbId(net)), bytes.clone()));
                i.add(repo(net), entry(1, T0, vec![push(1, Some(stored(p(net), &bytes)))]));
            }
            i.feed(T0);
        }
        v.tick.set(1_000);
        if late {
            v.now.set(T0 + 60_000);
            v.run();
            let packs = v.copy_state().copying.iter().filter(|c| c.key.starts_with("pack/")).count();
            assert!(packs >= graftyard_vault::FLIGHT_PARTS, "packs part-way: {packs}");
            let mut i = inst.borrow_mut();
            owe_snap(&mut i);
            i.feed(T0 + 60_000);
        }
        let mut parts = Vec::new();
        for n in 0..6 {
            v.now.set(T0 + 60_000 * (n + 1 + u64::from(late)));
            v.run();
            let at = v.copy_state().copying.iter().find(|c| c.key == snap.to_string()).map(|c| c.parts.len());
            parts.push(at.unwrap_or(0));
        }
        assert!(parts[0] > 0, "late={late}: the snapshot started in the first pass it was owed: {parts:?}");
        assert!(parts.windows(2).all(|w| w[1] > w[0]), "late={late}: its offset moved every pass: {parts:?}");
    }
}

/// `vault-snapshot-big`, vault10's case: one repository's three snapshots of 290 parts each are copying, two or more
/// of them already part-way, when 15 networks come to owe 8 packs of 10 parts each, so every pass ends on its budget
/// with packs still queued and the two snapshot slots are the snapshots' only room, and another chain comes to owe a
/// single-part snapshot. It must be stored within 2 passes. Before this, the resumed large copies went first and took
/// both slots every pass, and the small one waited until one of them finished; vault10's chains waited 10 passes and
/// more that way (02:52 to 03:20Z).
#[test]
fn a_newly_owed_small_snapshot_starts_beside_two_large_ones() {
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    v.part.set(256);
    v.tick.set(1_000);
    let big: Vec<R2Key>;
    {
        let mut i = inst.borrow_mut();
        i.add(repo(1), entry(1, T0, vec![push(1, None)]));
        big = (2..=4).map(|to| i.snapshot(repo(1), to, 3_700)).collect();
        for (n, k) in big.iter().enumerate() {
            i.add(repo(1), entry(n as u64 + 2, T0, vec![archived(k)]));
        }
        i.feed(T0);
    }
    let parts = |k: &R2Key| inst.borrow().snapshots[k].len().div_ceil(256);
    assert!(big.iter().all(|k| (285..=295).contains(&parts(k))), "290-part snapshots");
    let n = Cell::new(0);
    let at = |v: &Vault| {
        n.set(n.get() + 1);
        v.now.set(T0 + 60_000 * n.get());
        v.run()
    };
    at(&v);
    let large = v.copy_state().copying.iter().filter(|c| c.len > 256).count();
    assert!(large >= 2, "two large copies part-way: {large}");
    let p = |net: i64, k: u64| PackId(Ulid((u128::from(T0) << 80) | (net as u128) << 16 | u128::from(k)));
    let small;
    {
        let mut i = inst.borrow_mut();
        for net in 101..=115 {
            for k in 1..=8 {
                let bytes: Vec<u8> = (0..2_560u32).map(|b| (b * 7 + net as u32 + k as u32) as u8).collect();
                i.packs.insert(p(net, k), (NetworkId(DbId(net)), bytes.clone()));
                i.add(repo(net), entry(k, T0, vec![push(k, Some(stored(p(net, k), &bytes)))]));
            }
        }
        i.add(repo(2), entry(1, T0, vec![push(1, None)]));
        small = i.snapshot(repo(2), 2, 5);
        i.add(repo(2), entry(2, T0, vec![archived(&small)]));
        i.feed(T0 + 60_000 * (n.get() + 1));
    }
    assert_eq!(parts(&small), 1, "a single-part snapshot");
    let mut stored = Vec::new();
    for _ in 0..3 {
        let r = at(&v);
        assert_eq!(r.copy_stop, graftyard_vault::CopyStop::Budget, "packs queued past the budget: {r:?}");
        assert!(r.tried_packs > 0, "packs still move: {r:?}");
        stored.push(v.bucket.borrow().contains_key(&small.to_string()));
    }
    assert!(stored[1], "the small snapshot is stored within 2 passes: {stored:?}");
    let moved = v.copy_state().copying.iter().filter(|c| c.len > 256).map(|c| c.parts.len()).max();
    assert!(moved.is_some_and(|m| m > 30), "a large copy still moves: {moved:?}");
}

/// `vault-copy-parallel`, BF-87's third rerun's case: with F340's share, each pass still finished only 2 or 3 copies,
/// each one waiting about 3 s on its reads and uploads, while the backfill named about 1,500 more a minute. Here 60
/// chains each owe one snapshot whose one part takes 4 s to upload, and the pass has its 20 s budget. One at a time it
/// finishes 5; with `COPY_PARALLEL` in flight it finishes that many times as many (under `COPIES_PER_PASS`, the
/// subrequest bound), every copy checked and stored byte for byte, and the next passes finish the rest.
#[test]
fn a_pass_keeps_several_copies_in_flight() {
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    let mut snaps = Vec::new();
    {
        let mut i = inst.borrow_mut();
        for n in 1..=60 {
            let key = i.snapshot(repo(n), 2, 2);
            i.add(repo(n), entry(1, T0, vec![push(1, None)]));
            i.add(repo(n), entry(2, T0, vec![archived(&key)]));
            snaps.push(key);
        }
        i.feed(T0);
    }
    v.now.set(T0 + 30_000);
    v.part.set(graftyard_vault::PART_BYTES);
    v.tick.set(4_000);
    let one = v.run();
    // One at a time: a copy starts every 4 s until `COPY_BUDGET_MS` (30 s), 8. In flight together, each slot finishes as
    // many. Each snapshot copy holds a whole part of the flight, so `FLIGHT_PARTS` (4) run at once of `COPY_PARALLEL`'s
    // 6, as on the Worker.
    let serial = graftyard_vault::COPY_BUDGET_MS.div_ceil(4_000) as usize;
    assert!(one.snapshots >= 4 * serial, "copies in flight together: {one:?}");
    assert_eq!(one.snapshots, serial * graftyard_vault::FLIGHT_PARTS.min(graftyard_vault::COPY_PARALLEL), "{one:?}");
    assert_eq!((one.copy_stop, one.missed), (graftyard_vault::CopyStop::Budget, 0), "{one:?}");
    assert!(v.copy_state().copying.is_empty(), "each copy is one part, so none stops partway");
    v.drain();
    for key in &snaps {
        assert_eq!(v.bucket.borrow()[&key.to_string()].0, inst.borrow().snapshots[key], "{key}");
    }
    assert!(v.state().copies.is_empty() && v.uploads.borrow().is_empty());
}

/// The `from=` of each copy read of `what` (a path prefix), in order.
fn reads_from(v: &Vault, what: &str) -> Vec<u64> {
    v.opened
        .borrow()
        .iter()
        .filter(|p| p.starts_with(what))
        .map(|p| p.rsplit_once("from=").unwrap().1.parse().unwrap())
        .collect()
}

/// F242: a pack and a snapshot too large for one pass's budget are copied over many bounded passes, each resuming at
/// the bytes the last one uploaded (a pack) or its last whole frame (a snapshot) rather than byte 0, through a read
/// that broke off mid-body, and the objects stored are the install's byte for byte. BF-87's vault restarted every
/// copy from 0 in an invocation its CPU limit ended.
#[test]
fn a_copy_larger_than_a_pass_resumes_where_the_last_pass_stopped() {
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    let net = NetworkId(DbId(1));
    let id = PackId(Ulid((u128::from(T0) << 80) | 1));
    let body: Vec<u8> = (0..1000u32).map(|i| (i * 31 % 251) as u8).collect();
    let snap = inst.borrow_mut().snapshot(repo(1), 2, 200);
    {
        let mut i = inst.borrow_mut();
        i.packs.insert(id, (net, body.clone()));
        i.add(repo(1), entry(1, T0, vec![push(1, Some(stored(id, &body)))]));
        i.add(repo(1), entry(2, T0, vec![archived(&snap)]));
        i.feed(T0);
    }
    v.now.set(T0 + 30_000);
    // 64-byte parts, each taking 7 s: a copy pass uploads 5 parts of each copy, the two in flight together, then stops
    // both at the first part boundary past its 30 s budget.
    v.tick.set(7_000);
    let one = v.run();
    assert!(one.more);
    let held: BTreeSet<(String, usize)> =
        v.copy_state().copying.iter().map(|c| (c.key.clone(), c.parts.len())).collect();
    let want = BTreeSet::from([(graftyard_vault::pack_key(net, id), 5), (snap.to_string(), 5)]);
    assert_eq!(held, want, "both are kept to resume");
    // A state written before `vault-copy-parallel` holds its one stopped copy as an object, not a list.
    let mut old: serde_json::Value = serde_json::from_slice(&v.copy_state().encode()).unwrap();
    old["copying"] = old["copying"][0].clone();
    let one_held = CopyState::decode(old.to_string().as_bytes()).unwrap().copying;
    assert_eq!(one_held, v.copy_state().copying[..1], "an older state's stopped copy still resumes");
    // A read that breaks off fails the pass and keeps the copy where it stood.
    v.cut.set(Some(100));
    assert!(block_on(copies(&v)).unwrap_err().contains("broke"));
    assert!(v.copy_state().copying.iter().any(|c| c.parts.len() >= 5));
    let mut passes = 2;
    while v.run().more {
        passes += 1;
        assert!(passes < 60, "the copies never finished");
    }
    // The feed pass of the minute after the last copy removes it from `copies`.
    v.run();
    assert_eq!(v.bucket.borrow()[&graftyard_vault::pack_key(net, id)].0, body);
    assert_eq!(v.bucket.borrow()[&snap.to_string()].0, inst.borrow().snapshots[&snap]);
    let st = v.state();
    assert!(st.copies.is_empty() && v.copy_state().copying.is_empty() && st.missed == 0);
    // Pack reads start at 0, then each at the uploaded bytes, a part boundary, never again at 0. The read that broke
    // off is read again from the same place, once, on whichever copy it hit.
    let packs = reads_from(&v, "packs/");
    let snaps = reads_from(&v, "chains/repo:1/snapshots");
    let repeats = |r: &[u64]| r.windows(2).filter(|w| w[0] == w[1]).count();
    assert_eq!(repeats(&packs) + repeats(&snaps), 1, "one read again: {packs:?} {snaps:?}");
    assert_eq!(packs[0], 0);
    assert!(packs.windows(2).all(|w| w[0] <= w[1]), "{packs:?}");
    assert!(packs[1..].iter().all(|f| *f > 0 && f % 64 == 0), "{packs:?}");
    assert!(packs.len() >= 4, "the pack took several passes: {packs:?}");
    // Snapshot reads resume at the last whole frame at or below the uploaded bytes, never at 0: a resume from the
    // part boundary itself would start mid-frame and fail the check.
    assert!(snaps.len() >= 10 && snaps[0] == 0 && snaps.windows(2).all(|w| w[0] <= w[1]), "{snaps:?}");
    assert!(snaps[1..].iter().any(|f| f % 64 != 0), "frame boundaries, not part boundaries: {snaps:?}");
    assert!(v.uploads.borrow().is_empty(), "no upload left open");
}

/// F242: a resumed copy still checks every byte. A pack whose later bytes the install now serves differently, a
/// snapshot with a changed byte in a later frame, and a snapshot whose trailer does not fold to the digest its key
/// names are each counted missed with nothing stored and their uploads aborted.
#[test]
fn a_resumed_copy_refuses_bad_later_bytes_and_a_wrong_trailer() {
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    let net = NetworkId(DbId(1));
    let id = PackId(Ulid((u128::from(T0) << 80) | 1));
    let body: Vec<u8> = (0..1000u32).map(|i| (i * 31 % 251) as u8).collect();
    // repo:2's snapshot has a byte changed in its last row frame; repo:3's is filed under another digest.
    let bad = inst.borrow_mut().snapshot(repo(2), 2, 200);
    let (good3, bytes3) = snapshot_object(repo(3), 2, 20);
    let R2Key::Snapshot { chain, tier, from, to, .. } = good3 else { unreachable!() };
    let wrong = R2Key::Snapshot { chain, tier, from, to, digest: Digest([4; 32]) };
    {
        let mut i = inst.borrow_mut();
        let b = i.snapshots.get_mut(&bad).unwrap();
        let at = b.len() - 200;
        b[at] ^= 1;
        i.snapshots.insert(wrong.clone(), bytes3);
        i.packs.insert(id, (net, body.clone()));
        i.add(repo(1), entry(1, T0, vec![push(1, Some(stored(id, &body)))]));
        i.add(repo(2), entry(1, T0, vec![archived(&bad)]));
        i.add(repo(3), entry(1, T0, vec![archived(&wrong)]));
        i.feed(T0);
    }
    v.now.set(T0 + 30_000);
    v.tick.set(7_000);
    assert!(v.run().more);
    assert!(v.copy_state().copying.iter().any(|c| c.key == graftyard_vault::pack_key(net, id)));
    inst.borrow_mut().packs.get_mut(&id).unwrap().1[900] ^= 1;
    v.tick.set(0);
    v.drain();
    let st = v.state();
    assert_eq!((st.missed, st.copies.len(), v.copy_state().copying.is_empty()), (3, 0, true));
    assert!(v.keys("pack/").is_empty() && v.keys("snapshot/").is_empty(), "nothing stored");
    assert!(v.aborted.get() >= 2 && v.uploads.borrow().is_empty(), "the uploads were aborted");
}

fn archived(key: &R2Key) -> RepoEvent {
    let R2Key::Snapshot { to, digest, .. } = key else { unreachable!() };
    RepoEvent::Archived(Archived {
        key: key.clone(),
        from: Index(0),
        to: *to,
        from_at: Timestamp(T0),
        to_at: Timestamp(T0),
        digest: *digest,
    })
}

/// F342, BF-87's third rerun's case: chains the feed carried only before the vault started, whose objects are past the
/// feed's retention, and which commit nothing since. The walk of the install's chain list finds them, the vault fills
/// each from entry 1 to its commit, `Names` first, and the restore plan restores them; the next carry of one starts
/// where the fill stopped. Before F342 no feed object ever named them again, so the vault never held them.
#[test]
fn a_quiet_chain_the_feed_carried_before_the_vault_started_still_reaches_it() {
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    let names = ChainId::Names(graftyard_types::NameShard(105));
    let quiet = [repo(1), ChainId::Identity(AccountId(DbId(7100002))), names];
    let minute = |k: u64| T0 + k * 60_000;
    {
        let mut i = inst.borrow_mut();
        for c in quiet {
            for k in 1..=3 {
                i.add(c, entry(k, minute(k), Vec::new()));
            }
        }
        i.add(repo(2), entry(1, minute(1), Vec::new()));
        i.feed(minute(3));
        // Eight days on, the feed's objects that carried them are gone; only another chain's later carry is left.
        i.objects.clear();
        i.add(repo(2), entry(2, T0 + 8 * DAY, Vec::new()));
        i.feed(T0 + 8 * DAY);
    }
    v.now.set(T0 + 8 * DAY + 30_000);
    v.drain();
    // repo:2's fill, closed at the feed's carry from 2, goes first (its rows wait for it); then the walk's, Names first.
    let fills: Vec<String> = v.gets.borrow().iter().filter(|p| p.contains("/entries?")).cloned().collect();
    assert!(fills[0].starts_with(&format!("chains/{}/", repo(2))), "the deferred fill first: {fills:?}");
    assert!(fills[1].starts_with(&format!("chains/{names}/")), "Names first of the walk's: {fills:?}");
    assert_eq!(kept_from_1(&v, &[]), inst.borrow().logs, "every chain from entry 1, once");
    let objects: BTreeMap<String, Vec<u8>> =
        v.bucket.borrow().iter().map(|(k, (b, ..))| (k.clone(), b.clone())).collect();
    let p = graftyard_vault::restore::plan(&objects, &v.state().networks, Timestamp(T0 + 9 * DAY)).unwrap();
    for c in quiet {
        assert_eq!((p.chains[&c].index(), p.chains[&c].stuck.as_deref()), (Index(3), None), "{c}");
        assert_eq!(p.chains[&c].rows, inst.borrow().logs[&c], "{c}");
    }
    // Names commits again: the feed carries it from 4, where the fill stopped.
    inst.borrow_mut().add(names, entry(4, T0 + 9 * DAY, Vec::new()));
    inst.borrow_mut().feed(T0 + 9 * DAY);
    v.now.set(T0 + 9 * DAY + 30_000);
    v.drain();
    assert_eq!(kept_from_1(&v, &[]), inst.borrow().logs);
    let st = v.state();
    assert!(st.backfill.is_empty(), "{:?}", st.backfill);
    assert_eq!(st.listed.keys().copied().collect::<Vec<_>>(), vec![repo(1), quiet[1]], "the still quiet ones");
}

/// F342: the feed's first carry of a chain whose open fill is half way closes the fill at the carry's first index, so
/// the vault fills each entry once with no gap (`a`); and a carry that starts below where a finished fill stopped
/// starts no fill, the rows both hold being the same bytes, which the restore plan takes once (`b`). Before F342 the
/// carry opened a fill from entry 1 for each, which read `a`'s first 1,000 again.
#[test]
fn a_chain_the_feed_carries_mid_fill_is_filled_once_with_no_gap() {
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    let (a, b) = (repo(1), repo(2));
    {
        let mut i = inst.borrow_mut();
        // The feed carried b to 900, eight days ago; those objects are gone. a it never carried.
        for n in 1..=900 {
            i.add(b, entry(n, T0, Vec::new()));
        }
        i.feed(T0);
        i.objects.clear();
        for n in 901..=1_000 {
            i.add(b, entry(n, T0, Vec::new()));
        }
        for n in 1..=2_500 {
            i.add(a, entry(n, T0, Vec::new()));
        }
        // a's members archived below 2301, their archive objects still served: the feed's first carry starts there.
        i.first.insert(a, (2_301, true));
    }
    v.now.set(T0 + 8 * DAY);
    // Each read takes 4 s of the pass's 20 s: the feed's page and the chain list's three leave one round of fill
    // pages, one page of each chain.
    v.get_tick.set(4_000);
    let mut read = v.run().backfilled;
    v.get_tick.set(0);
    let key = |c, f, t| graftyard_vault::entries_key(c, Index(f), Index(t));
    assert_eq!(v.keys("entries/"), vec![key(a, 1, 1_000), key(b, 1, 1_000)], "one page each, from the walk");
    {
        let mut i = inst.borrow_mut();
        for n in 2_501..=2_510 {
            i.add(a, entry(n, T0 + 8 * DAY, Vec::new()));
        }
        for n in 1_001..=1_010 {
            i.add(b, entry(n, T0 + 8 * DAY, Vec::new()));
        }
        i.feed(T0 + 8 * DAY);
    }
    v.now.set(T0 + 8 * DAY + 30_000);
    for _ in 0..50 {
        let r = v.run();
        read += r.backfilled;
        if !r.more {
            break;
        }
    }
    assert_eq!(read, 2_300 + 1_000, "each entry below the carries read once");
    let held = kept_but(&v, &[b]);
    for c in [a, b] {
        let n = inst.borrow().logs[&c].len() as u64;
        assert!(held[&c].keys().copied().eq(1..=n), "{c}: a gap");
        assert!(held[&c].values().eq(inst.borrow().logs[&c].iter()), "{c}: other rows");
    }
    assert_eq!(
        v.keys("entries/"),
        vec![key(a, 1, 1_000), key(a, 1_001, 2_000), key(a, 2_001, 2_300), key(b, 1, 1_000)],
        "a's fill closed at the carry's 2301; b filled nothing more"
    );
    let objects: BTreeMap<String, Vec<u8>> =
        v.bucket.borrow().iter().map(|(k, (b, ..))| (k.clone(), b.clone())).collect();
    let p = graftyard_vault::restore::plan(&objects, &v.state().networks, Timestamp(T0 + 9 * DAY)).unwrap();
    for c in [a, b] {
        assert_eq!(p.chains[&c].rows, inst.borrow().logs[&c], "{c}");
    }
    assert!(v.state().backfill.is_empty() && v.state().listed.is_empty());
}

/// `vault-fill-parallel`, BF-87's fifth rerun's case: the walk opened about 4,000 fills, most of them `Tokens` shards
/// of a few entries, and a pass started at most 20 fills one at a time, so `repo:65563`'s backfill, ranked behind them,
/// never started in 2.5 hours. Here 1,000 quiet `Tokens` shards each owe a one-page fill, and a repository the feed
/// first carries at 101 owes 1 to 100 behind them; each read waits 500 ms. A pass now keeps `FILL_PARALLEL` pages in
/// flight, counted by page, so one pass finishes far more than 20 fills and the repository's backfill starts within a
/// few passes, where before it waited 50; the restore plan then holds it from entry 1. The order holds across pages:
/// a `Names` shard of three pages reads all three before the `Tokens` shards' pages run out.
#[test]
fn a_repository_backfill_behind_many_small_fills_starts_within_a_few_passes() {
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    let r = repo(9);
    let names = ChainId::Names(graftyard_types::NameShard(3));
    {
        let mut i = inst.borrow_mut();
        for n in 0..1_000 {
            i.add(ChainId::Tokens(TokenShard(n)), entry(1, T0, Vec::new()));
        }
        for n in 1..=2_500 {
            i.add(names, entry(n, T0, Vec::new()));
        }
        // The feed carried every shard, a batch of at most `BATCH_CHAINS_MAX` at a time, eight days ago.
        for _ in 0..=1_000 / export::BATCH_CHAINS_MAX {
            i.feed(T0);
        }
        i.objects.clear();
        for n in 1..=105 {
            i.add(r, entry(n, T0 + 8 * DAY, Vec::new()));
        }
        i.first.insert(r, (101, true));
        i.feed(T0 + 8 * DAY);
    }
    v.now.set(T0 + 8 * DAY + 30_000);
    v.get_tick.set(500);
    let first = v.run();
    assert!(first.backfilled_to >= 100, "one pass finishes far more than 20 one-page fills: {first:?}");
    let fills: Vec<String> = v.gets.borrow().iter().filter(|p| p.contains("/entries?")).cloned().collect();
    let last = fills.iter().position(|p| p.starts_with(&format!("chains/{names}/entries?from=2001&"))).unwrap();
    assert!(last < 3 * graftyard_vault::FILL_PARALLEL, "Names' third page waited behind Tokens: read {last}");
    let mut passes = 1;
    while !v.gets.borrow().iter().any(|p| p.starts_with(&format!("chains/{r}/entries?from=1&"))) {
        assert!(passes < 8, "the repository's backfill waited {passes} passes: {:?}", v.run());
        v.run();
        passes += 1;
    }
    v.drain();
    assert!(v.state().backfill.is_empty(), "{:?}", v.state().backfill);
    let objects: BTreeMap<String, Vec<u8>> =
        v.bucket.borrow().iter().map(|(k, (b, ..))| (k.clone(), b.clone())).collect();
    let p = graftyard_vault::restore::plan(&objects, &v.state().networks, Timestamp(T0 + 9 * DAY)).unwrap();
    assert_eq!((p.chains[&r].index(), p.chains[&r].stuck.as_deref()), (Index(105), None));
    assert_eq!(p.chains[&r].rows, inst.borrow().logs[&r]);
}

/// vault9's case: the walk opened fills for thousands of quiet shards, and the row repository, which the feed first
/// carried past its first stored index, ranked behind every `Names` and `Tokens` one while its feed rows waited
/// (`deferred`), about 17 hours at vault9's rate. A fill closed at a feed carry now goes first: the first pass's first
/// fill page is the repository's, and its deferred rows are absorbed in that pass.
#[test]
fn a_fill_holding_back_feed_rows_goes_ahead_of_the_walk_s_fills() {
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    let r = repo(9);
    let names = ChainId::Names(graftyard_types::NameShard(3));
    {
        let mut i = inst.borrow_mut();
        for n in 0..500 {
            i.add(ChainId::Tokens(TokenShard(n)), entry(1, T0, Vec::new()));
        }
        for n in 1..=2_500 {
            i.add(names, entry(n, T0, Vec::new()));
        }
        for _ in 0..=500 / export::BATCH_CHAINS_MAX {
            i.feed(T0);
        }
        i.objects.clear();
        for n in 1..=105 {
            i.add(r, entry(n, T0 + 8 * DAY, Vec::new()));
        }
        i.first.insert(r, (101, true));
        i.feed(T0 + 8 * DAY);
    }
    v.now.set(T0 + 8 * DAY + 30_000);
    v.get_tick.set(500);
    v.run();
    let fills: Vec<String> = v.gets.borrow().iter().filter(|p| p.contains("/entries?")).cloned().collect();
    assert!(fills[0].starts_with(&format!("chains/{r}/entries?from=1&")), "the deferred fill first: {:?}", &fills[..3]);
    let st = v.state();
    assert!(!st.backfill.contains_key(&r) && !st.deferred.contains_key(&r), "{:?}", st.backfill.get(&r));
    v.get_tick.set(0);
    v.drain();
    let objects: BTreeMap<String, Vec<u8>> =
        v.bucket.borrow().iter().map(|(k, (b, ..))| (k.clone(), b.clone())).collect();
    let p = graftyard_vault::restore::plan(&objects, &v.state().networks, Timestamp(T0 + 9 * DAY)).unwrap();
    assert_eq!(p.chains[&r].rows, inst.borrow().logs[&r]);
}

/// `vault-copy-put`, BF-87's fifth rerun's case: the median owed pack was 46 KB and only 143 of 85,026 were over one
/// part, yet each went up as a multipart upload, three writes after its read. A pack of at most one part now goes up in
/// one create-only put, checked whole first: 40 owed packs take 40 writes, each stored byte for byte with its SHA-256,
/// and a pack whose served bytes fail the entry's checksum is never stored. A pack one byte over a part still goes up
/// in parts. On the code before this change the 40 took 120 writes.
#[test]
fn a_pack_of_at_most_one_part_goes_up_in_one_put() {
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    let net = NetworkId(DbId(1));
    let p = |n: u128| PackId(Ulid((u128::from(T0) << 80) | n));
    let part = v.part.get();
    // Pack 1 is exactly one part, pack 2 one byte over, packs 3 to 40 small; pack 41 is served corrupt.
    let body = |n: u128| -> Vec<u8> {
        let len = match n {
            1 => part,
            2 => part + 1,
            _ => 10 + n as usize,
        };
        (0..len).map(|i| (i as u128 * 13 + n) as u8).collect()
    };
    {
        let mut i = inst.borrow_mut();
        for n in 1..=41 {
            i.packs.insert(p(n), (net, body(n)));
            i.add(repo(1), entry(n as u64, T0, vec![push(n as u64, Some(stored(p(n), &body(n))))]));
        }
        i.packs.insert(p(41), (net, vec![0; body(41).len()]));
        i.feed(T0);
    }
    v.now.set(T0 + 30_000);
    v.drain();
    let feed_writes = v.keys("feed/").len() as u32;
    // 39 packs in one put each, pack 2 in four multipart steps (a start, two parts, a complete).
    assert_eq!(v.writes.get() - feed_writes, 39 + 4, "one put per pack of at most one part");
    for n in 1..=40 {
        let key = graftyard_vault::pack_key(net, p(n));
        let held = &v.bucket.borrow()[&key];
        assert_eq!(held.0, body(n), "pack {n}");
        assert_eq!(held.2.as_deref(), Some(sum(&body(n)).hex().as_str()), "pack {n}'s sha256");
    }
    assert!(!v.bucket.borrow().contains_key(&graftyard_vault::pack_key(net, p(41))), "the corrupt pack");
    assert_eq!(v.state().missed, 1);
    assert!(v.state().copies.is_empty() && v.uploads.borrow().is_empty());
}

/// F345: the vault strips a chain's entries only while it holds a snapshot of the chain past the last one it strips,
/// since a restore starts the chain there (`restore::plan`). Here the chain's only snapshot past its collected inline
/// entries 20 to 29 is one the install no longer serves, so its copy is counted missed: a window after the install's
/// 410 the feed object stays whole, the pass says so and alarms, and the restore plan still takes the chain from its
/// first entry. Once a later snapshot past them is copied, the object is stripped. Before F345 the vault stripped on
/// time alone, and the chain could no longer be restored.
#[test]
fn an_object_stays_whole_until_the_vault_holds_a_snapshot_past_what_it_strips() {
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    let r1 = repo(1);
    let p = |n: u128| PackId(Ulid((u128::from(T0) << 80) | n));
    let s = |n: u128| stored(p(n), format!("PACK {n}").as_bytes());
    let run_at = T0 + 60_000;
    {
        let mut i = inst.borrow_mut();
        for n in [10, 20] {
            i.packs.insert(p(n), (NetworkId(DbId(1)), format!("PACK {n}").into_bytes()));
        }
        for n in 1..=31u64 {
            let row = match n {
                1 => entry_in(graftyard_git::gc::REPO_FORMAT_GC, n, T0, vec![RepoEvent::Gc(GcEvent::Start)]),
                20..=29 => entry(n, T0, vec![push(n, Some(PackRef::Inline(format!("PACK inline {n}").into_bytes())))]),
                30 => entry(n, T0, vec![RepoEvent::Promoted(Promoted { from: Index(1), to: Index(29), pack: s(10) })]),
                31 => entry_in(REPO_FORMAT_GC_GUARD, n, run_at, vec![collect(vec![p(10)], s(20))]),
                _ => entry(n, T0, vec![push(n, None)]),
            };
            i.add(r1, row);
        }
        // Snapshot 31's `Archived` commits, but the install no longer serves its object.
        let (gone, _) = snapshot_object(r1, 31, 2);
        i.add(r1, entry(32, run_at, vec![archived(&gone)]));
        i.feed(run_at);
    }
    v.now.set(run_at + 1_000);
    v.drain();
    assert_eq!(v.state().missed, 1, "the snapshot copy past the entries was missed");
    assert!(v.keys("snapshot/").is_empty());
    let feed = v.keys("feed/");
    let original = v.bucket.borrow()[&feed[0]].0.clone();

    let gc_day = run_at + CONSUMED_KEEP + DAY;
    let mut alarmed = 0;
    for day in 0..(CONSUMED_KEEP / DAY + LOCK_DAYS + 4) {
        let t = run_at + 60_000 + day * DAY;
        if t >= gc_day {
            inst.borrow_mut().inline_gone.extend((20..=29).map(|n| (r1, n)));
        }
        v.now.set(t);
        alarmed += v.run().no_snapshot;
    }
    assert!(v.keys("stripped/").is_empty(), "no snapshot past entry 29: the object stays whole");
    assert_eq!(v.bucket.borrow()[&feed[0]].0, original);
    assert!(alarmed > 0, "the pass alarms on a chain with no snapshot past what it would strip");
    let objects = |v: &Vault| -> BTreeMap<String, Vec<u8>> {
        v.bucket.borrow().iter().map(|(k, (b, ..))| (k.clone(), b.clone())).collect()
    };
    let plan = graftyard_vault::restore::plan(&objects(&v), &BTreeMap::new(), Timestamp(run_at)).unwrap();
    assert_eq!((plan.chains[&r1].first, plan.chains[&r1].stuck.as_deref()), (Index(1), None));

    // The next snapshot past them, of both tiers (a restore installs both, `restore-snapshot`), is copied; the next
    // pass strips the object.
    let later = v.now.get() + DAY;
    {
        let mut i = inst.borrow_mut();
        let snap = i.snapshot(r1, 33, 2);
        let meta = i.snapshot_meta(r1, 33, 2);
        i.add(r1, entry(33, later, vec![push(33, None)]));
        i.add(r1, entry(34, later, vec![archived(&snap), archived(&meta)]));
        i.feed(later);
    }
    v.now.set(later + 1_000);
    v.drain();
    assert_eq!(v.keys("snapshot/").len(), 2);
    assert_eq!(v.keys("stripped/"), vec![format!("stripped/{}", feed[0])]);
    let plan = graftyard_vault::restore::plan(&objects(&v), &BTreeMap::new(), Timestamp(later + 1_000)).unwrap();
    assert_eq!((plan.chains[&r1].first, plan.chains[&r1].stuck.as_deref()), (Index(34), None));
}

/// `vault-strip-once`: while the bucket's lock still refuses the original's delete (a lock longer than the window, or
/// vault9's test-faults windows), a pass that already wrote or found the stripped copy only tries the delete again. On
/// the code before it, every pass read, stripped and hashed the whole object again and put it once more: vault9's 73
/// such objects, 585 MB, took 12 s of native CPU a pass and its invocations up to 28 s of their 30 s.
#[test]
fn a_stripped_object_whose_delete_a_lock_refuses_is_not_read_again() {
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    v.lock_ms.set(3 * LOCK_DAYS * DAY);
    let r1 = repo(1);
    let p = |n: u128| PackId(Ulid((u128::from(T0) << 80) | n));
    let s = |n: u128| stored(p(n), format!("PACK {n}").as_bytes());
    let run_at = T0 + 60_000;
    {
        let mut i = inst.borrow_mut();
        for n in [10, 20] {
            i.packs.insert(p(n), (NetworkId(DbId(1)), format!("PACK {n}").into_bytes()));
        }
        for n in 1..=31u64 {
            let row = match n {
                1 => entry_in(graftyard_git::gc::REPO_FORMAT_GC, n, T0, vec![RepoEvent::Gc(GcEvent::Start)]),
                20..=29 => entry(n, T0, vec![push(n, Some(PackRef::Inline(format!("PACK inline {n}").into_bytes())))]),
                30 => entry(n, T0, vec![RepoEvent::Promoted(Promoted { from: Index(1), to: Index(29), pack: s(10) })]),
                31 => entry_in(REPO_FORMAT_GC_GUARD, n, run_at, vec![collect(vec![p(10)], s(20))]),
                _ => entry(n, T0, vec![push(n, None)]),
            };
            i.add(r1, row);
        }
        let snap = i.snapshot(r1, 31, 2);
        i.add(r1, entry(32, run_at, vec![archived(&snap)]));
        i.feed(run_at);
    }
    v.now.set(run_at + 1_000);
    v.drain();
    let feed = v.keys("feed/");
    assert_eq!(feed.len(), 1);

    // A window after the install's 410 the stripped copy is written, and the lock refuses the original's delete.
    let gc_day = run_at + CONSUMED_KEEP + DAY;
    let mut t = run_at + 60_000;
    while v.keys("stripped/").is_empty() {
        assert!(t < run_at + (CONSUMED_KEEP / DAY + LOCK_DAYS + 4) * DAY, "the object was never stripped");
        if t >= gc_day {
            inst.borrow_mut().inline_gone.extend((20..=29).map(|n| (r1, n)));
        }
        v.now.set(t);
        v.run();
        t += DAY;
    }
    assert!(v.refused_deletes.get() > 0 && v.keys("feed/") == feed, "the lock kept the original");
    let st = v.state();
    assert!(st.strip.contains_key(&feed[0]) && st.rewritten.contains(&feed[0]), "{:?}", st.rewritten);
    // `state/vault` as an older vault wrote it, without `rewritten`, still decodes: the live state upgrades in place.
    let mut old: serde_json::Value = serde_json::from_slice(&st.encode()).unwrap();
    old.as_object_mut().unwrap().remove("rewritten");
    let older = VaultState::decode(old.to_string().as_bytes()).unwrap();
    assert_eq!(older, VaultState { rewritten: BTreeSet::new(), ..st.clone() });

    // The next pass only tries the delete again: no read of the original, no put.
    v.reads.borrow_mut().clear();
    let (writes, puts, refused) = (v.writes.get(), v.refused_puts.get(), v.refused_deletes.get());
    v.now.set(t);
    let r = v.run();
    assert_eq!(r.stripped, 0);
    assert!(!v.reads.borrow().contains(&feed[0]), "the original was read again: {:?}", v.reads.borrow());
    assert_eq!((v.writes.get(), v.refused_puts.get()), (writes, puts), "the stripped copy was put again");
    assert_eq!(v.refused_deletes.get(), refused + 1, "the delete was tried again");

    // Once the lock runs out the delete goes through, and the key leaves both sets.
    let stripped = v.bucket.borrow()[&format!("stripped/{}", feed[0])].clone();
    v.now.set(v.bucket.borrow()[&feed[0]].1 + v.lock_ms.get());
    assert_eq!(v.run().stripped, 1);
    let st = v.state();
    assert!(v.keys("feed/").is_empty() && !st.strip.contains_key(&feed[0]) && !st.rewritten.contains(&feed[0]));
    assert_eq!(v.bucket.borrow()[&format!("stripped/{}", feed[0])], stripped, "the stripped copy is the one written");
}

/// `vault-snapshot-turns`, vault10's second case: one large snapshot holds a slot, 50 networks owe packs past every
/// pass's budget, 10 low chains owe 8 small snapshots each and 5 high chains owe one. Before it, the one rotation took
/// every network before every chain, a pass started a snapshot or two at the front of the chain turns and the packs past
/// them, and the next pass began after those packs, so every lap started snapshots of the lowest chain ids only: the
/// high chains' snapshots were stored in none of 40 passes. vault10's highest chain ids went 29 to 39 passes untried.
#[test]
fn a_high_chain_s_snapshot_is_reached_while_packs_and_low_chains_owe_more() {
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    v.part.set(256);
    v.tick.set(1_000);
    let p = |net: i64, k: u64| PackId(Ulid((u128::from(T0) << 80) | (net as u128) << 16 | u128::from(k)));
    let mut high = Vec::new();
    {
        let mut i = inst.borrow_mut();
        i.add(repo(1), entry(1, T0, vec![push(1, None)]));
        let big = i.snapshot(repo(1), 2, 40_000);
        i.add(repo(1), entry(2, T0, vec![archived(&big)]));
        for net in 101..=150 {
            for k in 1..=20 {
                let bytes: Vec<u8> = (0..2_560u32).map(|b| (b * 7 + net as u32 + k as u32) as u8).collect();
                i.packs.insert(p(net, k), (NetworkId(DbId(net)), bytes.clone()));
                i.add(repo(net), entry(k, T0, vec![push(k, Some(stored(p(net, k), &bytes)))]));
            }
        }
        for c in 200..=209 {
            i.add(repo(c), entry(1, T0, vec![push(1, None)]));
            for to in 2..=9 {
                let k = i.snapshot(repo(c), to, 5);
                i.add(repo(c), entry(to, T0, vec![archived(&k)]));
            }
        }
        for c in 900_000..=900_004 {
            i.add(repo(c), entry(1, T0, vec![push(1, None)]));
            let k = i.snapshot(repo(c), 2, 5);
            i.add(repo(c), entry(2, T0, vec![archived(&k)]));
            high.push(k);
        }
        i.feed(T0);
    }
    let mut first = BTreeMap::new();
    for n in 1..=12u64 {
        v.now.set(T0 + 60_000 * n);
        v.run();
        for k in &high {
            if v.bucket.borrow().contains_key(&k.to_string()) {
                first.entry(k.to_string()).or_insert(n);
            }
        }
    }
    let stored: Vec<_> = high.iter().map(|k| first.get(&k.to_string()).copied()).collect();
    assert!(
        stored.iter().all(|n| n.is_some_and(|n| n <= 10)),
        "each high chain's snapshot within 10 passes: {stored:?}"
    );
}

/// `vault-snapshot-bursts`, vault11's shape (`tests/m7/results/bf87-vault-11.md`), every owed turn checked each pass:
/// - **First lap.** A new vault starts with 30 chains owing small snapshots beside a large one of 290 parts, and 44
///   networks owing small packs, every other pass at the copy floor (vault11: `repo:65537`, `65539` and `65540` went
///   10 passes untried, 07:24 to 07:31Z).
/// - **Later burst.** Once the large copy is part-way, 30 more chains come to owe small snapshots at once and 40 more
///   networks small packs, and network 100, which sorts first, owes a pack of two parts behind a resumed pack of 40
///   (vault11: 23 chains at 10 to 16 from 08:31Z, and `net:131296` at 10 from 09:09Z, its 17 MB pack a whole part of
///   the flight while resumed copies held the rest).
///
/// Every turn owed at a pass's start must be tried within 9 passes.
#[test]
fn a_burst_of_owed_snapshot_chains_and_networks_goes_round_within_10_passes() {
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    v.part.set(256);
    v.tick.set(1_000);
    v.io_tick.set(io_tick());
    let p = |net: i64, k: u64| PackId(Ulid((u128::from(T0) << 80) | (net as u128) << 16 | u128::from(k)));
    let packs = |i: &mut Install, net: i64, from: u64, n: u64, len: u32| {
        for k in from..from + n {
            let bytes: Vec<u8> = (0..len).map(|b| (b * 7 + net as u32 + k as u32) as u8).collect();
            i.packs.insert(p(net, k), (NetworkId(DbId(net)), bytes.clone()));
            i.add(repo(net), entry(k, T0, vec![push(k, Some(stored(p(net, k), &bytes)))]));
        }
    };
    let chains = |i: &mut Install, from: i64| {
        for k in 0..30 {
            let c = if k % 2 == 0 { from + k } else { 900_000 + from + k };
            i.add(repo(c), entry(1, T0, vec![push(1, None)]));
            for to in 2..=3 {
                let key = i.snapshot(repo(c), to, 2);
                i.add(repo(c), entry(to, T0, vec![archived(&key)]));
            }
        }
    };
    {
        let mut i = inst.borrow_mut();
        i.add(repo(1), entry(1, T0, vec![push(1, None)]));
        let big = i.snapshot(repo(1), 2, 3_700);
        i.add(repo(1), entry(2, T0, vec![archived(&big)]));
        for net in 200..244 {
            packs(&mut i, net, 1, 12, 20);
        }
        chains(&mut i, 300);
        i.feed(T0);
    }
    let tried = |v: &Vault| {
        let mut t: BTreeSet<graftyard_vault::Turn> = BTreeSet::new();
        for o in v.opened.borrow().iter() {
            if let Some((_, q)) = o.strip_prefix("packs/").and_then(|r| r.split_once("?network=")) {
                t.insert(graftyard_vault::Turn::Network(NetworkId(DbId(
                    q.split('&').next().unwrap().parse().unwrap(),
                ))));
            }
        }
        for g in v.gets.borrow().iter() {
            if let Some((c, _)) = g.strip_prefix("chains/").and_then(|r| r.split_once("/snapshots?")) {
                t.insert(graftyard_vault::Turn::Chain(c.parse().unwrap()));
            }
        }
        t
    };
    let mut run: BTreeMap<graftyard_vault::Turn, u64> = BTreeMap::new();
    let mut worst = (0, None);
    for n in 1..=30u64 {
        if n == 8 {
            let mut i = inst.borrow_mut();
            chains(&mut i, 600);
            for net in 300..340 {
                packs(&mut i, net, 1, 12, 20);
            }
            packs(&mut i, 100, 1, 1, 256 * 40);
            packs(&mut i, 100, 2, 3, 400);
            i.feed(T0 + 60_000 * n);
        }
        let owed: BTreeSet<graftyard_vault::Turn> = if n == 1 { BTreeSet::new() } else { owed_turns(&v) };
        v.feed_tick.set(if n % 2 == 0 { 25_000 } else { 0 });
        v.now.set(v.now.get().max(T0 + 60_000 * n));
        v.opened.borrow_mut().clear();
        v.gets.borrow_mut().clear();
        v.run();
        let t = tried(&v);
        for o in &owed {
            let r = run.entry(*o).or_insert(0);
            *r = if t.contains(o) { 0 } else { *r + 1 };
            if *r > worst.0 {
                worst = (*r, Some((*o, n)));
            }
        }
        run.retain(|o, _| owed.contains(o));
    }
    assert!(worst.0 < 10, "a turn owed and untried for {} passes: {:?}", worst.0, worst.1);
    let left = v.state().copies.iter().filter(|c| c.turn() != graftyard_vault::Turn::Chain(repo(1))).count();
    assert_eq!(left, 0, "the burst drains in 30 passes");
}

/// `vault-snapshot-bursts`, vault11's `net:131296` (09:09 to 09:20Z): a resumed large snapshot and two resumed packs of
/// many parts hold 3 of the flight's `FLIGHT_PARTS` parts every pass, and 40 chains owe small snapshots, each of which
/// takes the fourth part as it frees, since snapshots queue first. Network 150, in the middle of 120 owed networks of
/// small packs, owes a pack of a whole part: the rotation reaches it with no part free, starts the small packs behind
/// it, and moves on. It must be tried within 9 passes.
#[test]
fn a_pack_of_a_whole_part_is_tried_while_resumed_copies_hold_the_flight() {
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    v.part.set(256);
    v.tick.set(1_000);
    let p = |net: i64, k: u64| PackId(Ulid((u128::from(T0) << 80) | (net as u128) << 16 | u128::from(k)));
    let packs = |i: &mut Install, net: i64, n: u64, len: u32| {
        for k in 1..=n {
            let bytes: Vec<u8> = (0..len).map(|b| (b * 7 + net as u32 + k as u32) as u8).collect();
            i.packs.insert(p(net, k), (NetworkId(DbId(net)), bytes.clone()));
            i.add(repo(net), entry(k, T0, vec![push(k, Some(stored(p(net, k), &bytes)))]));
        }
    };
    {
        let mut i = inst.borrow_mut();
        i.add(repo(1), entry(1, T0, vec![push(1, None)]));
        let big = i.snapshot(repo(1), 2, 3_700);
        i.add(repo(1), entry(2, T0, vec![archived(&big)]));
        packs(&mut i, 50, 1, 256 * 300);
        packs(&mut i, 51, 1, 256 * 300);
        i.feed(T0);
    }
    v.now.set(T0 + 60_000);
    v.run();
    let resumed = v.copy_state().copying.iter().filter(|c| c.len > 256).count();
    assert_eq!(resumed, 3, "a large snapshot and two packs part-way");
    {
        let mut i = inst.borrow_mut();
        for k in 0..12 {
            let c = 300 + k;
            i.add(repo(c), entry(1, T0, vec![push(1, None)]));
            for to in 2..=3 {
                let key = i.snapshot(repo(c), to, 2);
                i.add(repo(c), entry(to, T0, vec![archived(&key)]));
            }
        }
        for net in (100..150).chain(151..171) {
            packs(&mut i, net, 8, 20);
        }
        packs(&mut i, 150, 2, 400);
        i.feed(T0 + 60_000);
    }
    let net = graftyard_vault::Turn::Network(NetworkId(DbId(150)));
    let mut untried = 0;
    let mut worst = 0;
    for n in 2..=14u64 {
        v.feed_tick.set(if n % 2 == 0 { 25_000 } else { 0 });
        let owed = v.state().copies.iter().any(|c| c.turn() == net);
        v.now.set(T0 + 60_000 * n);
        v.opened.borrow_mut().clear();
        v.run();
        let tried = v.opened.borrow().iter().any(|o| o.contains("?network=150&") || o.ends_with("?network=150"));
        untried = if owed && !tried { untried + 1 } else { 0 };
        worst = worst.max(untried);
    }
    assert!(worst < 10, "network 150 owed and untried for {worst} passes");
}

/// `FLIGHT_PARTS`: at the Worker's `PART_BYTES` the copies' flight is the same 32 MiB as before the bound was counted
/// in parts, so a pass starts the same copies in the same order and moves the same parts. Twelve networks each owe a
/// pack of two parts (each holds a whole part of the flight) or of half a part, and a chain owes a snapshot, so the
/// flight, not `COPY_PARALLEL`, decides what runs at once. The expected values are main `d0e620c1`'s.
#[test]
fn the_copies_flight_holds_the_same_bytes_at_the_workers_part_size() {
    assert_eq!(graftyard_vault::FLIGHT_BYTES, 32 << 20);
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    let part = graftyard_vault::PART_BYTES;
    v.part.set(part);
    v.tick.set(3_000);
    let p = |net: i64| PackId(Ulid((u128::from(T0) << 80) | (net as u128) << 16 | 1));
    {
        let mut i = inst.borrow_mut();
        for net in 101..=112 {
            let len = if net % 3 == 0 { part / 2 } else { part + part / 2 } as u32;
            let bytes: Vec<u8> = (0..len).map(|b| (b.wrapping_mul(7) ^ net as u32) as u8).collect();
            i.packs.insert(p(net), (NetworkId(DbId(net)), bytes.clone()));
            i.add(repo(net), entry(1, T0, vec![push(1, Some(stored(p(net), &bytes)))]));
        }
        i.add(repo(1), entry(1, T0, vec![push(1, None)]));
        let key = i.snapshot(repo(1), 2, 2);
        i.add(repo(1), entry(2, T0, vec![archived(&key)]));
        i.feed(T0);
    }
    v.now.set(T0 + 60_000);
    let r = v.run();
    let order: Vec<i64> = v.copied.borrow().iter().map(|n| n.0.0).collect();
    let mut parts: Vec<(String, usize)> =
        v.copy_state().copying.iter().map(|c| (c.key.clone(), c.parts.len())).collect();
    parts.sort();
    let parts: Vec<usize> = parts.into_iter().map(|(_, n)| n).collect();
    assert_eq!(order, [101, 102, 103, 105, 108, 111, 104, 106, 107, 109, 110, 112], "{r:?}");
    assert_eq!((r.packs, r.snapshots, r.tried, parts), (12, 1, 13, vec![]), "{r:?}");
}

/// Each copy round trip's time on the model clock: `VAULT_IO_TICK`, or vault12's 1.5 s (`Vault::io_tick`).
fn io_tick() -> u64 {
    std::env::var("VAULT_IO_TICK").ok().map_or(1_500, |t| t.parse().unwrap())
}

/// The turns of the copies owed and not yet made: `state/vault`'s `copies` less those `state/copy` names finished,
/// which the next feed pass removes (`decisions/DECISIONS.md`, "`vault-copy-cron`").
fn owed_turns(v: &Vault) -> BTreeSet<graftyard_vault::Turn> {
    let cs = v.copy_state();
    v.state().copies.iter().filter(|c| !cs.done.contains(*c) && !cs.missed.contains(*c)).map(|c| c.turn()).collect()
}

/// One seed of `the_copy_scheduler_tries_every_owed_turn_within_10_passes`: a workload drawn from `seed`, run for 24
/// passes. Returns the first breach, if any.
fn fairness_seed(seed: u64) -> Option<String> {
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03;
    let mut rnd = move |n: u64| {
        x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = x;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        (z ^ (z >> 31)) % n.max(1)
    };
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    v.part.set(256);
    v.tick.set(1_000);
    v.io_tick.set(io_tick());
    let feed_ms: u64 = std::env::var("VAULT_FEED_MS").ok().map_or(10_000, |t| t.parse().unwrap());
    let pack = |net: i64, k: u64| PackId(Ulid((u128::from(T0) << 80) | (net as u128) << 16 | u128::from(k)));
    // Each chain's next entry index.
    let mut next: BTreeMap<i64, u64> = BTreeMap::new();
    let add_packs =
        |i: &mut Install, next: &mut BTreeMap<i64, u64>, net: i64, n: u64, rnd: &mut dyn FnMut(u64) -> u64| {
            for _ in 0..n {
                let k = next.entry(net).or_insert(1);
                // As vault11's owed packs: most a small fraction of a part (one put), one in ten of one to four parts
                // (a multipart upload, a second a part), which holds a whole part of the flight.
                let len = if rnd(10) < 9 { 8 + rnd(24) as usize } else { 32 + rnd(4 * 256 - 32) as usize };
                let bytes: Vec<u8> = (0..len).map(|b| (b as u64 * 7 + net as u64 + *k) as u8).collect();
                i.packs.insert(pack(net, *k), (NetworkId(DbId(net)), bytes.clone()));
                i.add(repo(net), entry(*k, T0, vec![push(*k, Some(stored(pack(net, *k), &bytes)))]));
                *k += 1;
            }
        };
    let add_snaps = |i: &mut Install, next: &mut BTreeMap<i64, u64>, c: i64, n: u64, rows: u64| {
        for _ in 0..n {
            let k = next.entry(c).or_insert(1);
            if *k == 1 {
                i.add(repo(c), entry(1, T0, vec![push(1, None)]));
                *k = 2;
            }
            let key = i.snapshot(repo(c), *k, rows);
            i.add(repo(c), entry(*k, T0, vec![archived(&key)]));
            *k += 1;
        }
    };
    // A large snapshot is about 290 parts (3,700 rows at 256-byte parts); a small one is one part.
    let (large_rows, small_rows) = (3_700, 2);
    let low_or_high =
        |r: u64| if r.is_multiple_of(2) { 200 + (r / 2 % 60) as i64 } else { 900_000 + (r / 2 % 60) as i64 };
    let nets = 10 + rnd(71) as i64;
    let mut floor_share = [0, 30, 60][rnd(3) as usize];
    // vault11's bursts: one seed in four starts with 26 to 34 more chains owing small snapshots and half its passes
    // at the floor. Drawn from its own sequence, so the other seeds' workloads are those of `vault-snapshot-turns`.
    let mut burst_rnd = {
        let mut y = seed.wrapping_mul(0xD6E8_FEB8_6659_FD93) ^ 0x2545_F491_4F6C_DD1D;
        move |n: u64| {
            y ^= y << 13;
            y ^= y >> 7;
            y ^= y << 17;
            y % n.max(1)
        }
    };
    let burst = burst_rnd(4) == 0;
    {
        let mut i = inst.borrow_mut();
        for net in 0..nets {
            add_packs(&mut i, &mut next, 101 + net, 1 + rnd(12), &mut rnd);
        }
        for _ in 0..rnd(4) {
            let c = if rnd(2) == 0 { 1 + rnd(2) as i64 } else { low_or_high(rnd(1 << 20)) };
            add_snaps(&mut i, &mut next, c, 1, large_rows);
        }
        for _ in 0..rnd(21) {
            add_snaps(&mut i, &mut next, low_or_high(rnd(1 << 20)), 1 + rnd(6), small_rows);
        }
        if burst {
            floor_share = 50;
            for k in 0..26 + burst_rnd(9) as i64 {
                let c = if k % 2 == 0 { 400 + k } else { 950_000 + k };
                add_snaps(&mut i, &mut next, c, 1 + burst_rnd(4), small_rows);
            }
        }
        i.feed(T0);
    }
    let mut run: BTreeMap<graftyard_vault::Turn, u32> = BTreeMap::new();
    let mut large: BTreeMap<String, (usize, u32)> = BTreeMap::new();
    let mut extra_net = 1000i64;
    for n in 1..=24u64 {
        if (3..=14).contains(&n) && rnd(3) == 0 {
            let mut i = inst.borrow_mut();
            match rnd(4) {
                0 => {
                    add_packs(&mut i, &mut next, extra_net, 1 + rnd(12), &mut rnd);
                    extra_net += 1;
                }
                1 => add_snaps(&mut i, &mut next, 1 + rnd(2) as i64, 1, large_rows),
                _ => add_snaps(&mut i, &mut next, low_or_high(rnd(1 << 20)), 1 + rnd(3), small_rows),
            }
            i.feed(T0 + 60_000 * n);
        }
        let owed: BTreeSet<graftyard_vault::Turn> = if n == 1 { BTreeSet::new() } else { owed_turns(&v) };
        v.feed_tick.set(if rnd(100) < floor_share { 25_000 } else { feed_ms });
        v.now.set(v.now.get().max(T0 + 60_000 * n));
        v.opened.borrow_mut().clear();
        v.gets.borrow_mut().clear();
        let r = v.run();
        if r.tried > graftyard_vault::COPIES_PER_PASS {
            return Some(format!("seed {seed}: {} copies started, past COPIES_PER_PASS (pass {n})", r.tried));
        }
        let mut tried: BTreeSet<graftyard_vault::Turn> = BTreeSet::new();
        for p in v.opened.borrow().iter() {
            if let Some(q) = p.strip_prefix("packs/").and_then(|r| r.split_once("?network=")) {
                let net: i64 = q.1.split('&').next().unwrap().parse().unwrap();
                tried.insert(graftyard_vault::Turn::Network(NetworkId(DbId(net))));
            }
        }
        for g in v.gets.borrow().iter() {
            if let Some(c) = g.strip_prefix("chains/").and_then(|r| r.split_once("/snapshots?")) {
                tried.insert(graftyard_vault::Turn::Chain(c.0.parse().unwrap()));
            }
        }
        for t in &owed {
            let r = run.entry(*t).or_insert(0);
            *r = if tried.contains(t) { 0 } else { *r + 1 };
            if *r >= 10 {
                return Some(format!("seed {seed}: {t:?} owed and untried for 10 passes (pass {n})"));
            }
        }
        run.retain(|t, _| owed.contains(t));
        // Every large snapshot copying moves: each one's uploaded parts rise within 6 passes.
        let after = v.copy_state();
        for c in after.copying.iter().filter(|c| c.len > 256 * 8 && c.key.starts_with("snapshot/")) {
            let (parts, since) = large.entry(c.key.clone()).or_insert((0, 0));
            if c.parts.len() > *parts {
                (*parts, *since) = (c.parts.len(), 0);
            } else {
                *since += 1;
                if *since >= 6 {
                    return Some(format!(
                        "seed {seed}: {} at {} parts did not move for 6 passes (pass {n})",
                        c.key, parts
                    ));
                }
            }
        }
        large.retain(|k, _| after.copying.iter().any(|c| c.key == *k));
    }
    None
}

/// The copy scheduler's fairness over random workloads (the lead's gate for `vault-snapshot-turns`, after three
/// starvation paths in two rows): 0 to 3 large snapshots on one or more chains, small snapshots of low and high chain
/// ids, 10 to 80 networks owing packs of one to four parts, feed passes of `VAULT_FEED_MS` or of 25 s, and new
/// networks, snapshot chains and large snapshots coming owed mid-run. Each minute runs the feed invocation and the copy
/// invocation together (`decisions/DECISIONS.md`, "`vault-copy-cron`"). Every turn owed at a minute's start is tried
/// within 10 copy passes of it, every large snapshot copying moves at least every 6, and no copy pass starts more than
/// `COPIES_PER_PASS` copies. Each copy round trip (open, put, listing) takes `VAULT_IO_TICK` (default 1.5 s, vault12's)
/// and each feed pass not at 25 s a feed step of `VAULT_FEED_MS` (default 10 s); before the split, the one pass's
/// copies failed 1,811 of 10k seeds at those (`tests/m7/results/bf87-vault-budget.md`). `VAULT_FAIR_SEEDS=a..b` runs
/// another range (`cargo test --release`; 10k seeds locally). The default run adds the seeds past 200 that the 10k
/// found failing without a rule of `vault-snapshot-bursts` or `vault-snapshot-big`: 436 without the large-pair rule,
/// 578 and 1692 with the 5 s floor, 3189, 3543 and 3623 with two small slots on an earlier build, 212 without the
/// snapshot share, and 821 both without the share and with two small slots.
#[test]
fn the_copy_scheduler_tries_every_owed_turn_within_10_passes() {
    let seeds: Vec<u64> = match std::env::var("VAULT_FAIR_SEEDS")
        .ok()
        .and_then(|r| r.split_once("..").map(|(a, b)| (a.parse::<u64>().unwrap(), b.parse::<u64>().unwrap())))
    {
        Some((a, b)) => (a..b).collect(),
        None => (0..200).chain([212, 436, 578, 821, 1692, 3189, 3543, 3623]).collect(),
    };
    let bad: Vec<String> = seeds.iter().copied().filter_map(fairness_seed).collect();
    assert!(bad.is_empty(), "{} of {} seeds: {:?}", bad.len(), seeds.len(), &bad[..bad.len().min(5)]);
}

// ---- F406: account purges in the vault (`graftyard_vault::purge`) ----

/// An account chain's row `i` after `prev`, with `events`, written at `at`, as a member stores it.
fn acct_row<E: Clone + serde::Serialize>(i: u64, at: u64, prev: Digest, format: Format, events: Vec<E>) -> LogEntry<E> {
    LogEntry {
        term: Term(1),
        index: Index(i),
        prev,
        format,
        tiers: TierSet::NONE,
        at: Timestamp(at),
        requests: SmallVec::new(),
        extend: None,
        body: EntryBody::Events(events),
    }
}

/// `n` chained `Identity` rows of `account`, the last one its `Purged` when `purged`, each written at `at`.
fn identity_log(account: AccountId, n: u64, at: u64, purged: Option<AccountId>) -> Vec<Vec<u8>> {
    use graftyard_identity::{IDENTITY_FORMAT_V17, IdentityEvent};
    let mut prev = graftyard_raft::PREV_ZERO;
    let mut out = Vec::new();
    for i in 1..=n {
        let evs = match purged {
            Some(a) if i == n => vec![IdentityEvent::Purged { account: a }],
            _ => Vec::new(),
        };
        let e = acct_row(i, at, prev, IDENTITY_FORMAT_V17, evs);
        prev = graftyard_raft::digest(&e);
        out.push(codec::to_bytes(&e));
    }
    let _ = account;
    out
}

fn ident(n: i64) -> ChainId {
    ChainId::Identity(AccountId(DbId(n)))
}

/// Runs the feed for `k` minutes of model time from `from`, a round and a vault minute each.
fn minutes(inst: &RefCell<Install>, v: &Vault, from: u64, k: u64) {
    for m in 0..k {
        let t = from + m * 60_000;
        inst.borrow_mut().feed(t);
        v.now.set(t + 1_000);
        v.drain();
    }
}

/// The lead's forged-marker cases: a marker naming another account, one out of its chain's digest sequence, a row that
/// does not decode, and a real marker on a chain the install still serves. None deletes anything, however long the
/// vault waits; the untrusted ones are counted.
#[test]
fn a_forged_or_malformed_purge_marker_deletes_nothing() {
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    let (other, skipped, garbled, served) = (ident(11), ident(12), ident(13), ident(14));
    {
        let mut i = inst.borrow_mut();
        // Another account's marker on chain 11.
        for r in identity_log(AccountId(DbId(11)), 3, T0, Some(AccountId(DbId(99)))) {
            i.add(other, r);
        }
        // Chain 12's marker row does not follow its chain: its `prev` is not row 2's digest.
        let mut rows = identity_log(AccountId(DbId(12)), 2, T0, None);
        let bad = acct_row(
            3,
            T0,
            Digest([7; 32]),
            graftyard_identity::IDENTITY_FORMAT_V17,
            vec![graftyard_identity::IdentityEvent::Purged { account: AccountId(DbId(12)) }],
        );
        rows.push(codec::to_bytes(&bad));
        for r in rows {
            i.add(skipped, r);
        }
        // Chain 13: row 2 does not decode, then a well-formed marker.
        let good = identity_log(AccountId(DbId(13)), 3, T0, Some(AccountId(DbId(13))));
        i.add(garbled, good[0].clone());
        i.add(garbled, b"not a log row".to_vec());
        i.add(garbled, good[2].clone());
        // Chain 14: a real marker, but the install still serves the chain.
        for r in identity_log(AccountId(DbId(14)), 3, T0, Some(AccountId(DbId(14)))) {
            i.add(served, r);
        }
    }
    minutes(&inst, &v, T0, 1);
    let held_before = v.keys("feed/");
    let st = v.state();
    assert_eq!(st.purge_unverified, 3, "three markers untrusted: {:?}", st.purges);
    assert_eq!(st.purges.keys().copied().collect::<Vec<_>>(), [served], "only the real marker opens a purge");
    // Every day for 80 days: chain 14 is served, so its clock never starts; past `PURGE_SETTLE_MS` it is not pending.
    for d in 1..=80 {
        v.now.set(T0 + d * DAY);
        v.run();
    }
    let st = v.state();
    assert!(st.purges[&served].gc.gone.is_none(), "a served chain never starts the 404 clock");
    assert!(!st.purges[&served].pending(Timestamp(T0 + 80 * DAY)));
    assert!(st.feed.cursors.get(other) == Index(3) && st.feed.cursors.get(served) == Index(3));
    // Compaction took the feed object past its lock into one `entries/` object per chain, every row kept.
    assert!(v.keys("feed/").iter().all(|k| !held_before.contains(k)), "the old feed objects were compacted");
    let k = kept(&v);
    for c in [other, skipped, garbled, served] {
        assert_eq!(k[&c].len(), 3, "{c}: every row kept");
        assert_eq!(k[&c].values().cloned().collect::<Vec<_>>(), inst.borrow().logs[&c], "{c}: byte for byte");
    }
}

/// A real purge: the marker follows its chain, the install answers 404 from then on, and 35 days of 404 later the
/// chain's every object is gone, while another chain sharing its feed object keeps every row. Before then a restore
/// still reads the pending chain whole from the held `feed/` object; compaction took the other chain past day 35.
#[test]
fn a_real_purge_erases_its_chain_35_days_after_the_install_retired_it() {
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    let (gone, kept_chain) = (ident(21), ident(22));
    {
        let mut i = inst.borrow_mut();
        for r in identity_log(AccountId(DbId(21)), 4, T0, Some(AccountId(DbId(21)))) {
            i.add(gone, r);
        }
        for r in identity_log(AccountId(DbId(22)), 2, T0, None) {
            i.add(kept_chain, r);
        }
        i.snapshot(gone, 2, 1);
    }
    minutes(&inst, &v, T0, 1);
    inst.borrow_mut().retired.insert(gone);
    let objects = |v: &Vault| -> BTreeMap<String, Vec<u8>> {
        v.bucket.borrow().iter().map(|(k, (b, ..))| (k.clone(), b.clone())).collect()
    };
    // The first probe, on day 1, starts the 404 clock. To day 35 the purge is pending, compaction holds back the feed
    // object (past its lock on day 36) that holds it, and a restore reads the chain whole from it.
    for d in 1..=36 {
        v.now.set(T0 + d * DAY);
        v.run();
        let st = v.state();
        assert!(st.purges.get(&gone).is_some_and(|p| p.pending(v.now())), "day {d}: still pending");
    }
    let st = v.state();
    // The marker's own pass found the chain served; the next daily probe, on day 2, found it gone.
    assert_eq!(st.purges[&gone].gc.gone, Some(Timestamp(T0 + 2 * DAY)));
    assert_eq!(st.purge_held, 1, "the feed object holding it is held back past its lock");
    // The vault still holds every row of it, but a restore leaves a purged account out (F406), and its neighbour in.
    let p = graftyard_vault::restore::plan(&objects(&v), &BTreeMap::new(), Timestamp(T0 + DAY)).unwrap();
    assert!(kept(&v)[&gone].len() == 4 && !p.chains.contains_key(&gone), "the pending chain is held, not restored");
    assert_eq!(p.purged, [AccountId(DbId(21))].into_iter().collect());
    assert_eq!(p.chains[&kept_chain].rows, inst.borrow().logs[&kept_chain]);
    // Day 37, 35 days after its first 404: the probe still finds 404, and the chain is erased; the next compaction
    // drops its rows from the feed object and keeps its neighbour's.
    for d in 37..=38 {
        v.now.set(T0 + d * DAY);
        v.run();
    }
    let st = v.state();
    assert!(!st.purges.contains_key(&gone) && !st.tails.contains_key(&gone), "erased from the state");
    assert_eq!(st.feed.cursors.get(gone), Index(0));
    let named: Vec<String> = v.keys("").into_iter().filter(|k| k.contains(&gone.to_string())).collect();
    assert!(named.is_empty(), "no object names the chain: {named:?}");
    let rows: Vec<Vec<u8>> = kept(&v).get(&gone).map(|m| m.values().cloned().collect()).unwrap_or_default();
    assert!(rows.is_empty(), "no object holds a row of the chain");
    assert_eq!(kept(&v)[&kept_chain].len(), 2, "the chain beside it keeps every row");
    let p = graftyard_vault::restore::plan(&objects(&v), &BTreeMap::new(), Timestamp(T0 + DAY)).unwrap();
    assert!(!p.chains.contains_key(&gone), "a restore finds nothing of it");
    assert_eq!(p.chains[&kept_chain].rows, inst.borrow().logs[&kept_chain]);
}

/// The lead's refinement: a chain pending past day 35 restores whole; then the install serves it again (a forged
/// purge), its pending state clears, and the next compaction takes it, with every row kept.
#[test]
fn a_purge_the_install_serves_again_clears_and_compaction_takes_its_chain() {
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    let c = ident(31);
    for r in identity_log(AccountId(DbId(31)), 3, T0, Some(AccountId(DbId(31)))) {
        inst.borrow_mut().add(c, r);
    }
    minutes(&inst, &v, T0, 1);
    inst.borrow_mut().retired.insert(c);
    for d in 1..=30 {
        v.now.set(T0 + d * DAY);
        v.run();
    }
    // Served again on day 31, before its 35 days: the clock stops, and past `PURGE_SETTLE_MS` it is not pending.
    inst.borrow_mut().retired.remove(&c);
    for d in 31..=45 {
        v.now.set(T0 + d * DAY);
        v.run();
    }
    let st = v.state();
    assert!(st.purges[&c].gc.gone.is_none() && st.purge_held == 0);
    assert!(v.keys("feed/").is_empty(), "the feed object was compacted once nothing held it");
    assert_eq!(kept(&v)[&c].values().cloned().collect::<Vec<_>>(), inst.borrow().logs[&c]);
    assert_eq!(v.keys(&format!("entries/{c}/")).len(), 1);
}

/// The brake: a burst of real purges over `brake_limit` erases nothing, however long it lasts, until the customer
/// writes the release; each paused purge then needs its own 35 days of 404 from the release.
#[test]
fn a_burst_of_purges_erases_nothing_until_the_brake_is_released() {
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    let n = graftyard_vault::purge::BRAKE_MIN as i64 + 1;
    let chains: Vec<ChainId> = (0..n).map(|k| ident(100 + k)).collect();
    for (k, c) in chains.iter().enumerate() {
        for r in identity_log(AccountId(DbId(100 + k as i64)), 2, T0, Some(AccountId(DbId(100 + k as i64)))) {
            inst.borrow_mut().add(*c, r);
        }
    }
    minutes(&inst, &v, T0, 1);
    inst.borrow_mut().retired.extend(chains.iter().copied());
    for d in 1..=80 {
        v.now.set(T0 + d * DAY);
        v.run();
    }
    let st = v.state();
    assert!(st.brake.is_some_and(|b| b.purges == n as u64), "the brake engaged: {:?}", st.brake);
    assert_eq!(st.purges.len(), n as usize, "nothing erased under the brake");
    assert!(chains.iter().all(|c| !v.keys(&format!("entries/{c}/")).is_empty() || !v.keys("feed/").is_empty()));
    // The release, as `graftyard vault purge --release-brake` writes it; a release older than the brake does nothing.
    let write = |at: u64| {
        v.bucket
            .borrow_mut()
            .insert(graftyard_vault::purge::BRAKE_RELEASE_KEY.into(), (at.to_string().into_bytes(), v.now.get(), None));
    };
    write(T0);
    v.now.set(T0 + 81 * DAY);
    v.run();
    assert!(v.state().brake.is_some(), "a release from before the brake does not lift it");
    write(T0 + 81 * DAY);
    v.now.set(T0 + 82 * DAY);
    v.run();
    let st = v.state();
    assert!(st.brake.is_none() && st.purges.len() == n as usize, "released, nothing erased yet");
    for d in 83..=116 {
        v.now.set(T0 + d * DAY);
        v.run();
    }
    assert_eq!(v.state().purges.len(), n as usize, "34 days after the release: still nothing erased");
    for d in 117..=119 {
        v.now.set(T0 + d * DAY);
        v.run();
    }
    let st = v.state();
    assert!(st.purges.is_empty() && st.brake.is_none(), "35 days after the release every chain is erased");
    assert!(kept(&v).keys().all(|c| !chains.contains(c)));
}

/// A compaction cut after its second `entries/` write resumes the same batch: nothing is lost, nothing written twice,
/// and the batch's `feed/` objects are deleted only after every write.
#[test]
fn a_compaction_cut_mid_batch_resumes_with_no_gap_and_no_duplicate() {
    let inst = RefCell::new(Install::default());
    let v = Vault::new(&inst);
    let chains: Vec<ChainId> = (1..=4).map(repo).collect();
    for m in 0..3u64 {
        for c in &chains {
            let i = inst.borrow().logs.get(c).map_or(0, Vec::len) as u64 + 1;
            inst.borrow_mut().add(*c, entry(i, T0 + m * 60_000, Vec::new()));
        }
        minutes(&inst, &v, T0 + m * 60_000, 1);
    }
    let before = kept(&v);
    assert_eq!(v.keys("feed/").len(), 3);
    v.entries_puts.set(Some(2));
    v.now.set(T0 + 37 * DAY);
    let cut = block_on(pass(&v)).unwrap_err();
    assert!(cut.contains("the pass was cut"), "{cut}");
    let st = v.state();
    let batch = st.compaction.clone().expect("the batch is recorded before its first write");
    assert!(!batch.written && batch.keys.len() == 3);
    assert_eq!(v.keys("feed/").len(), 3, "no feed object deleted before every write");
    assert_eq!(v.keys("entries/").len(), 2, "two of four runs written");
    v.entries_puts.set(None);
    let refused = v.refused_puts.get();
    v.now.set(T0 + 37 * DAY + 60_000);
    v.run();
    let st = v.state();
    assert!(st.compaction.is_none() && v.keys("feed/").is_empty());
    assert_eq!(v.keys("entries/").len(), 4, "one object per chain, the two written before taken as they were");
    assert_eq!(v.refused_puts.get() - refused, 2, "the resumed batch found its two writes there");
    assert_eq!(kept(&v), before, "every row, once");
    // Restore reads each chain from `entries/` alone past day 35.
    let objects: BTreeMap<String, Vec<u8>> =
        v.bucket.borrow().iter().map(|(k, (b, ..))| (k.clone(), b.clone())).collect();
    let p = graftyard_vault::restore::plan(&objects, &BTreeMap::new(), Timestamp(T0 + DAY)).unwrap();
    for c in &chains {
        assert_eq!(p.chains[c].rows, inst.borrow().logs[c], "{c}");
    }
}

/// F406 at plan time: an account is left out of a restore when its `Purged` is in any row the vault holds, even past
/// the cutoff, or when its home `Names` shard holds its `Scrubbed`; its `Identity`, `Authz` and `Actions` chains go,
/// another account's stay, and the `Names` shard itself restores with the scrub in its rows.
#[test]
fn a_restore_leaves_out_a_purged_account_by_its_marker_or_its_home_scrub() {
    use graftyard_identity::{AuthzEvent, NamesEvent, account_shard};
    let entries = |chain: ChainId, rows: &[Vec<u8>]| {
        let mut page = Vec::new();
        for r in rows {
            export::frame(&mut page, r);
        }
        (format!("entries/{chain}/{:020}-{:020}", 1, rows.len()), page)
    };
    let chained = |n: u64, last: Option<Vec<u8>>, at: &dyn Fn(u64) -> u64| -> Vec<Vec<u8>> {
        let mut prev = graftyard_raft::PREV_ZERO;
        let mut out = Vec::new();
        for i in 1..=n {
            let e: LogEntry<AuthzEvent> = acct_row(i, at(i), prev, graftyard_identity::AUTHZ_FORMAT_V36, Vec::new());
            prev = graftyard_raft::digest(&e);
            out.push(codec::to_bytes(&e));
        }
        if let Some(r) = last {
            out.push(r);
        }
        out
    };
    let (late, scrubbed, kept) = (AccountId(DbId(41)), AccountId(DbId(42)), AccountId(DbId(43)));
    let cutoff = Timestamp(T0 + 10 * 60_000);
    // `late`'s `Authz` holds `Purged` at entry 3, an hour past the cutoff.
    let mut late_rows = chained(2, None, &|_| T0);
    let prev = graftyard_raft::digest(&codec::from_bytes::<LogEntry<AuthzEvent>>(&late_rows[1]).unwrap());
    let purged: LogEntry<AuthzEvent> = acct_row(
        3,
        T0 + 70 * 60_000,
        prev,
        graftyard_identity::AUTHZ_FORMAT_V36,
        vec![AuthzEvent::Purged { account: late }],
    );
    late_rows.push(codec::to_bytes(&purged));
    // `scrubbed`'s home shard scrubs it before the cutoff; its own chains hold no marker the vault kept.
    let home = ChainId::Names(account_shard(scrubbed));
    let scrub: LogEntry<NamesEvent> = acct_row(
        1,
        T0,
        graftyard_raft::PREV_ZERO,
        graftyard_identity::NAMES_FORMAT_V8,
        vec![NamesEvent::Scrubbed { account: scrubbed, logins: Vec::new(), emails: Vec::new() }],
    );
    let objects: BTreeMap<String, Vec<u8>> = [
        entries(ChainId::Authz(late), &late_rows),
        entries(ChainId::Identity(late), &chained(2, None, &|_| T0)),
        entries(ChainId::Authz(scrubbed), &chained(2, None, &|_| T0)),
        entries(ChainId::Actions(scrubbed, 0), &chained(2, None, &|_| T0)),
        entries(home, &[codec::to_bytes(&scrub)]),
        entries(ChainId::Authz(kept), &chained(2, None, &|_| T0)),
    ]
    .into_iter()
    .collect();
    let p = graftyard_vault::restore::plan(&objects, &BTreeMap::new(), cutoff).unwrap();
    assert_eq!(p.purged, [late, scrubbed].into_iter().collect());
    let chains: Vec<ChainId> = p.chains.keys().copied().collect();
    assert_eq!(chains.len(), 2, "{chains:?}");
    assert_eq!(p.chains[&ChainId::Authz(kept)].index(), Index(2), "another account restores as before");
    assert_eq!(p.chains[&home].index(), Index(1), "the home shard restores, its scrub with it");
}
