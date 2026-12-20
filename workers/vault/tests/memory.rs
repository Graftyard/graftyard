//! F344: what one vault pass holds at once. Vault6's vault ended in an out-of-memory exception (`Response::bytes` in
//! `Live::get`) with `state/vault` at 17.7 MB, a feed of objects up to 9 MB, and fills and copies of 8 MiB bodies, all
//! in one 128 MB isolate. This counts the pass's heap with a global allocator over a host that holds nothing it is
//! handed, so the peak is the pass's own: the decoded state, the bodies it reads, and the copies it makes of them.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use futures_executor::block_on;
use graftyard_git::export::{self, ChangeBatch, ExportObject};
use graftyard_types::{ChainId, DbId, Digest, Index, NetworkId, Timestamp, TokenShard, Ulid};
use graftyard_vault::{Chunks, Copy, Got, Held, Host, PART_BYTES, VaultState, copies, pass};
use sha2::{Digest as _, Sha256};

struct Counting;
static NOW: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        PEAK.fetch_max(NOW.fetch_add(l.size(), Relaxed) + l.size(), Relaxed);
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        NOW.fetch_sub(l.size(), Relaxed);
        unsafe { System.dealloc(p, l) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

const T0: u64 = 1_800_000_000_000;
const MIB: usize = 1 << 20;

/// A row of `n` bytes: a `Tokens` chain's rows are never decoded by the vault, so any bytes do.
fn row(seed: u8, n: usize) -> Vec<u8> {
    (0..n).map(|i| seed.wrapping_add(i as u8)).collect()
}

/// The install as the vault reads it, every body built before the pass: a batches page of two feed objects of about
/// 7 MB, which the endpoint serves in one page since the first is under `BATCHES_PAGE_BYTES`; an entries page of
/// about 7 MB for each owed fill; and the bytes of each large pack.
struct Install {
    page: Vec<u8>,
    fill: Vec<u8>,
    packs: Vec<(String, Vec<u8>)>,
}

/// A response body as the runtime streams it: held outside the pass (in JS), handed over 64 KiB at a time.
struct Body<'a>(&'a [u8]);

impl Chunks for Body<'_> {
    async fn next(&mut self) -> Option<Result<Vec<u8>, String>> {
        io().await;
        let (now, rest) = self.0.split_at(self.0.len().min(64 << 10));
        self.0 = rest;
        (!now.is_empty()).then(|| Ok(now.to_vec()))
    }
}

/// Every host call waits once, as I/O does, so the pass's copies and fills in flight hold their bodies together.
async fn io() {
    let mut once = false;
    std::future::poll_fn(|cx| {
        if std::mem::replace(&mut once, true) {
            return std::task::Poll::Ready(());
        }
        cx.waker().wake_by_ref();
        std::task::Poll::Pending
    })
    .await
}

/// A host that keeps nothing it is handed, as the Workers host hands writes to R2: only the state's etag.
struct Vault<'a> {
    inst: &'a Install,
    state: RefCell<Vec<Vec<u8>>>,
    etag: Cell<u64>,
}

impl<'a> Host for Vault<'a> {
    fn now(&self) -> Timestamp {
        Timestamp(T0 + 60_000)
    }
    async fn get(&self, path: &str) -> Result<Got, String> {
        io().await;
        Ok(match path {
            "batches" => Got::Ok { body: self.inst.page.clone(), more: false },
            p if p.starts_with("batches?") => Got::Ok { body: Vec::new(), more: false },
            p if p.starts_with("chains/tokens:") => Got::Ok { body: self.inst.fill.clone(), more: false },
            _ => Got::Status(404),
        })
    }
    type Body = Body<'a>;
    async fn open(&self, path: &str) -> Result<Result<Body<'a>, u16>, String> {
        io().await;
        Ok(match self.inst.packs.iter().find(|(p, _)| path.starts_with(p.as_str())) {
            Some((_, b)) => Ok(Body(b)),
            None => Err(404),
        })
    }
    fn part_bytes(&self) -> usize {
        PART_BYTES
    }
    async fn up_start(&self, _: &str, _: Option<&Digest>) -> Result<String, String> {
        Ok("u".into())
    }
    async fn up_part(&self, _: &str, _: &str, n: u16, _: Vec<u8>) -> Result<String, String> {
        io().await;
        Ok(n.to_string())
    }
    async fn up_complete(&self, _: &str, _: &str, _: &[(u16, String)]) -> Result<(), String> {
        Ok(())
    }
    async fn up_abort(&self, _: &str, _: &str) {}
    async fn pack_status(&self, _: NetworkId, _: graftyard_git::pack::PackId) -> Result<u16, String> {
        Ok(200)
    }
    async fn inline_status(&self, _: ChainId, _: Index) -> Result<(u16, bool), String> {
        Ok((200, false))
    }
    async fn read(&self, _: &str) -> Result<Option<Vec<u8>>, String> {
        Ok(None)
    }
    async fn put_create(&self, _: &str, body: Vec<u8>, _: &Digest) -> Result<bool, String> {
        // The Workers host hands the bytes to R2 before it waits, so they are not held across the put.
        drop(body);
        io().await;
        Ok(true)
    }
    async fn head(&self, _: &str) -> Result<Option<Held>, String> {
        Ok(None)
    }
    /// `state/vault` as given, once to each pass that reads it (the feed pass, then the copy pass), each its own
    /// copy as R2 hands each read its own body; no `state/copy`, so the copy pass starts one.
    async fn state(&self, key: &str) -> Result<Option<(Vec<u8>, String)>, String> {
        if key == graftyard_vault::COPY_STATE_KEY {
            return Ok(None);
        }
        Ok(self.state.borrow_mut().pop().map(|b| (b, self.etag.get().to_string())))
    }
    async fn put_state(&self, key: &str, _: &[u8], etag: Option<&str>) -> Result<Option<String>, String> {
        io().await;
        if key == graftyard_vault::COPY_STATE_KEY {
            return Ok(Some("c".into()));
        }
        if etag != Some(self.etag.get().to_string().as_str()) {
            return Ok(None);
        }
        self.etag.set(self.etag.get() + 1);
        Ok(Some(self.etag.get().to_string()))
    }
    async fn list(&self, _: &str) -> Result<Vec<String>, String> {
        Ok(Vec::new())
    }
    async fn read_dated(&self, _: &str) -> Result<Option<(Vec<u8>, Timestamp)>, String> {
        Ok(None)
    }
    async fn delete(&self, _: &str) -> Result<bool, String> {
        Ok(true)
    }
}

/// Vault6's case at its scale: 86,000 owed copies (the state about 13 MB decoded and 17 MB encoded), a feed page of
/// two 7 MB objects, six fills of a 7 MB page each, and six owed packs of a whole part each. On the code before F344
/// the pass peaked at 55 MiB: the feed page copied whole by `unframe`, the state encoded by doubling while the page was
/// still held, and fills and copies six at once each holding its body; with `FLIGHT_BYTES` unbounded, 44 MiB.
#[test]
fn one_pass_holds_at_most_its_state_and_its_flight_bytes() {
    let tokens = |n| ChainId::Tokens(TokenShard(n));
    let object = |minute, chain, rows: usize| {
        let rows: Vec<Vec<u8>> = (0..rows).map(|n| row(n as u8, 1_400_000)).collect();
        let o = ExportObject {
            batch: ChangeBatch { minute, seq: 0, chains: vec![(chain, Index(rows.len() as u64))] },
            entries: vec![(chain, Index(1), rows)],
        };
        export::encode_object(&o)
    };
    let mut page = Vec::new();
    export::frame(&mut page, &object(T0 / 60_000 - 2, tokens(900), 5));
    export::frame(&mut page, &object(T0 / 60_000 - 1, tokens(901), 5));
    let mut fill = Vec::new();
    for n in 0..5 {
        export::frame(&mut fill, &row(n, 1_400_000));
    }
    let mut st = VaultState { walked: Some(Timestamp(T0)), ..VaultState::default() };
    let pack = |net: i64, n: u128, bytes: &[u8]| Copy::Pack {
        network: NetworkId(DbId(net)),
        id: graftyard_git::pack::PackId(Ulid((u128::from(T0) << 80) | n)),
        checksum: Digest(Sha256::digest(bytes).into()),
        bytes: bytes.len() as u64,
    };
    let mut packs = Vec::new();
    for net in 1..=6 {
        let b = row(net as u8, PART_BYTES);
        let c = pack(net, 1, &b);
        let Copy::Pack { id, .. } = &c else { unreachable!() };
        packs.push((format!("packs/{id}?network={net}"), b));
        st.copies.insert(c);
    }
    for n in 0..86_000u128 {
        st.copies.insert(pack(99, n + 2, &n.to_be_bytes()));
    }
    for n in 0..6 {
        st.backfill.insert(tokens(n), graftyard_vault::Backfill { next: Index(1), until: Some(Index(6)) });
    }
    let inst = Install { page, fill, packs };
    let enc = st.encode();
    let v = Vault { inst: &inst, state: RefCell::new(vec![enc.clone(), enc]), etag: Cell::new(0) };
    drop(st);

    let base = NOW.load(Relaxed);
    PEAK.store(base, Relaxed);
    let (r, st) = block_on(pass(&v)).unwrap();
    let peak = (PEAK.load(Relaxed) - base) / MIB;
    assert_eq!((r.objects, r.backfilled), (2, 30), "the feed pass did the work: {r:?}");
    assert!(st.backfill.is_empty());
    assert!(peak <= 36, "the feed pass held {peak} MiB");
    drop(st);

    // `vault-copy-cron`: the copy invocation alone, and both at once, as two crons of one minute may share an isolate.
    let base = NOW.load(Relaxed);
    PEAK.store(base, Relaxed);
    let (c, _) = block_on(copies(&v)).unwrap();
    let alone = (PEAK.load(Relaxed) - base) / MIB;
    assert_eq!(c.packs, 6, "the copy pass did the work: {c:?}");
    assert!(alone <= 36, "the copy pass held {alone} MiB");
    let enc = {
        let mut st = VaultState::default();
        for n in 0..86_000u128 {
            st.copies.insert(pack(99, n + 2, &n.to_be_bytes()));
        }
        st.encode()
    };
    *v.state.borrow_mut() = vec![enc.clone(), enc];
    let base = NOW.load(Relaxed);
    PEAK.store(base, Relaxed);
    let (f, c) = block_on(futures_util::future::join(pass(&v), copies(&v)));
    let both = (PEAK.load(Relaxed) - base) / MIB;
    assert!(f.is_ok() && c.is_ok());
    assert!(both <= 72, "a feed pass and a copy pass at once held {both} MiB");
}
