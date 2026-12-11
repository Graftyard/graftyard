//! The request and answer body bytes a member holds open, and their peak beside the peak of requests open at once
//! (`/stats` `memSplit` `open`). memSplit counted what a member keeps (log, fold caches, held messages, calls out,
//! streamed answers) but not what each request holds while its handler runs: its body and the answer it builds. On
//! B0-33 lpB the leader's wasm memory followed the running peak of open requests (r 0.90 over 391 samples, 16 to 753
//! open) while every counted part stayed flat (`tests/am1/results/archive-memory.md`, "The per-invocation read").
//!
//! An answer that streams after its handler returns (a read's `held_body`) is not counted here: `inFlight.answers`
//! counts it. wasm memory only grows, so it is a high-water mark; the peaks here are too, from the last
//! `/stats?reset=1`, so a row's samples compare them. A plain sample never resets them.

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::rc::Rc;

#[derive(Default)]
pub struct OpenBytes {
    bytes: Cell<usize>,
    high: Cell<usize>,
    open: Cell<u32>,
    open_high: Cell<u32>,
}

/// One sample: bytes held now and at most since the last reset, and requests open now and at most.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sample {
    pub bytes: usize,
    pub high: usize,
    pub open: u32,
    pub open_high: u32,
}

impl OpenBytes {
    /// Counts one request holding `body` bytes until the returned hold drops, by any path: the handler's answer, an
    /// error, or its future dropped when the caller goes away.
    pub fn enter(this: &Rc<OpenBytes>, body: usize) -> Open {
        this.open.set(this.open.get() + 1);
        this.open_high.set(this.open_high.get().max(this.open.get()));
        this.bytes.set(this.bytes.get() + body);
        this.mark();
        Open { of: this.clone(), bytes: body }
    }

    fn mark(&self) {
        self.high.set(self.high.get().max(self.bytes.get()));
    }

    pub fn sample(&self) -> Sample {
        Sample {
            bytes: self.bytes.get(),
            high: self.high.get(),
            open: self.open.get(),
            open_high: self.open_high.get(),
        }
    }

    /// `/stats?reset=1`: the peaks start again from what is held now.
    pub fn reset(&self) {
        self.high.set(self.bytes.get());
        self.open_high.set(self.open.get());
    }
}

/// A request's hold on its counted bytes.
pub struct Open {
    of: Rc<OpenBytes>,
    bytes: usize,
}

impl Open {
    /// Adds the handler's answer body, held until this hold drops.
    pub fn answer(&mut self, n: usize) {
        self.bytes += n;
        self.of.bytes.set(self.of.bytes.get() + n);
        self.of.mark();
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        self.of.bytes.set(self.of.bytes.get().saturating_sub(self.bytes));
        self.of.open.set(self.of.open.get().saturating_sub(1));
    }
}

/// Runs a request's handler `f` counted: `body` bytes from the start, and its answer (`answer_len` of an `Ok`) until
/// it returns. An `Err` or a dropped future releases the count as an answer does.
pub async fn held<T, E>(
    of: &Rc<OpenBytes>,
    body: usize,
    answer_len: impl FnOnce(&T) -> usize,
    f: impl Future<Output = Result<T, E>>,
) -> Result<T, E> {
    let mut open = OpenBytes::enter(of, body);
    let r = f.await;
    if let Ok(v) = &r {
        open.answer(answer_len(v));
    }
    r
}

/// `inbound-bound` (`decisions/DECISIONS.md`): how long a client call may stay open at the drain the member achieves,
/// in ms: COMMIT_RECEIPT, past which the edge asks by request id anyway.
pub const INBOUND_HOLD_MS: u64 = graftyard_lookup::COMMIT_RECEIPT.as_millis() as u64;
/// The fewest client handlers the bound allows, for a new term with no measured drain [guess, `READS_MAX`].
pub const INBOUND_FLOOR: u32 = 256;
/// The most client handlers the bound allows: the 128 MB isolate less 64 MB, at 100 KB a handler [inference].
pub const INBOUND_MAX: u32 = 640;
/// F354 (`decisions/DECISIONS.md`, "`leader-inbound`"): a leader holds its client calls open for at most this much of
/// its drain, under CALL_DEADLINE, so a follower never waits a full CALL_DEADLINE behind the transactions those
/// calls run before an append reaches it.
pub const LEADER_HOLD_MS: u64 = 800;
/// The fewest client handlers a leader allows, for a new term with no measured drain: about LEADER_HOLD of BF-62's
/// 7 GB leader's drain, 113 client calls a second [inference, `tests/m7/results/m7-wp4-bf62.md`, "F354 in the bed"].
pub const LEADER_FLOOR: u32 = 64;
/// The window over which the drain is measured, in whole seconds (`edge-refusal`'s DRAIN_WINDOW).
const DRAIN_SECS: usize = 10;
/// The routes a client call is refused on at the bound: a new command or read. Every other route, `/outcome` and
/// `/outcome_by_request` included, is only counted.
const SHED_ROUTES: [&str; 3] = ["/commit", "/commit_many", "/read"];
/// The ms between two `inbound shed` lines; the lines between are counted in the next.
const SHED_LOG_MS: u64 = 1_000;

/// The client handlers a member may hold open at `drain` client calls answered a second: `min(INBOUND_MAX,
/// max(floor, hold × drain))`, at LEADER_HOLD and LEADER_FLOOR while it leads, else INBOUND_HOLD and INBOUND_FLOOR.
pub fn inbound_limit(drain: f64, leading: bool) -> u32 {
    if leading {
        limit_at(drain, LEADER_HOLD_MS, LEADER_FLOOR)
    } else {
        limit_at(drain, INBOUND_HOLD_MS, INBOUND_FLOOR)
    }
}

/// `inbound_limit` at another hold and floor: test installs' `/stats?hold=&floor=` (F334's `leader-drain` A/B row).
fn limit_at(drain: f64, hold_ms: u64, floor: u32) -> u32 {
    let held = (drain * hold_ms as f64 / 1_000.0).min(f64::from(INBOUND_MAX)) as u32;
    held.clamp(floor.min(INBOUND_MAX), INBOUND_MAX)
}

/// `inbound-bound`: a member's handlers open for calls with the edge's client mark (`graftyard_lookup::CLIENT_CALL`),
/// the client calls it answered in each of the last DRAIN_SECS seconds, and the calls it shed.
#[derive(Default)]
pub struct ClientBound {
    open: Cell<u32>,
    high: Cell<u32>,
    /// `(second, answered)` per second slot, by `second % (DRAIN_SECS + 1)`: the window and the current second.
    answered: RefCell<[(u64, u32); DRAIN_SECS + 1]>,
    shed: Cell<u32>,
    /// When the last `inbound shed` line went out, and the sheds since it.
    logged: Cell<(u64, u32)>,
    /// Whether the member led after its last step: the bound is then the leader's (`inbound_limit`).
    leading: Cell<bool>,
    /// Test installs: the hold in ms and the floor that replace INBOUND_HOLD_MS and INBOUND_FLOOR (`set_knob`). A
    /// reset object uses the constants again.
    #[cfg(feature = "test-faults")]
    knob: Cell<Option<(u64, u32)>>,
}

impl ClientBound {
    /// Test installs, F334's `leader-drain` A/B row: the bound's hold and floor from now, or the constants with `None`.
    #[cfg(feature = "test-faults")]
    pub fn set_knob(&self, knob: Option<(u64, u32)>) {
        self.knob.set(knob);
    }

    /// The bound at `now`: `inbound_limit` of the drain, at a test install's knob when one is set.
    fn limit(&self, now: u64) -> u32 {
        #[cfg(feature = "test-faults")]
        if let Some((hold, floor)) = self.knob.get() {
            return limit_at(self.drain(now), hold, floor);
        }
        inbound_limit(self.drain(now), self.leading.get())
    }

    pub fn set_leading(&self, leading: bool) {
        self.leading.set(leading);
    }

    /// Client calls answered a second over the last DRAIN_SECS whole seconds before `now`'s.
    pub fn drain(&self, now: u64) -> f64 {
        let sec = now / 1_000;
        let n: u32 = (self.answered.borrow().iter())
            .filter(|(s, _)| *s < sec && sec - *s <= DRAIN_SECS as u64)
            .map(|(_, n)| n)
            .sum();
        f64::from(n) / DRAIN_SECS as f64
    }

    fn answer(&self, now: u64) {
        let sec = now / 1_000;
        let mut a = self.answered.borrow_mut();
        let slot = &mut a[sec as usize % (DRAIN_SECS + 1)];
        *slot = if slot.0 == sec { (sec, slot.1 + 1) } else { (sec, 1) };
    }

    /// One sample: client handlers open now and at most, the bound at `now`, and the calls shed so far.
    pub fn sample(&self, now: u64) -> serde_json::Value {
        #[allow(unused_mut)]
        let mut v = serde_json::json!({ "open": self.open.get(), "high": self.high.get(), "limit": self.limit(now),
            "drain": self.drain(now), "shed": self.shed.get() });
        #[cfg(feature = "test-faults")]
        if let Some((hold, floor)) = self.knob.get() {
            v["knob"] = serde_json::json!({ "holdMs": hold, "floor": floor });
        }
        v
    }

    /// `/stats?reset=1`: the peak starts again from what is open now.
    pub fn reset(&self) {
        self.high.set(self.open.get());
    }

    /// A client call to `path` at `now`: counted until the returned hold drops, or `Err` with the line to log, if any,
    /// when it is a new command or read and the member holds the bound's worth of client handlers already.
    fn enter(this: &Rc<ClientBound>, path: &str, now: u64) -> Result<ClientOpen, Option<String>> {
        let limit = this.limit(now);
        if this.open.get() >= limit && SHED_ROUTES.contains(&path) {
            this.shed.set(this.shed.get() + 1);
            let (at, since) = this.logged.get();
            if at != 0 && now.saturating_sub(at) < SHED_LOG_MS {
                this.logged.set((at, since + 1));
                return Err(None);
            }
            this.logged.set((now, 0));
            let line = format!(
                "inbound shed {path}: {} client handlers open at limit {limit}; {since} more since last",
                this.open.get()
            );
            return Err(Some(line));
        }
        this.open.set(this.open.get() + 1);
        this.high.set(this.high.get().max(this.open.get()));
        Ok(ClientOpen(this.clone()))
    }
}

/// A client call's hold on its count; dropped by any path, it counts one call answered.
pub struct ClientOpen(Rc<ClientBound>);

impl Drop for ClientOpen {
    fn drop(&mut self) {
        self.0.open.set(self.0.open.get().saturating_sub(1));
        self.0.answer(crate::now_ms());
    }
}

/// `inbound-bound`: runs a request's handler `f`, unless it is a client call (`client`) to a new command or read and
/// the member's client handlers are at the bound: then `shed(line)` answers it, before `f` reads its body or reaches
/// any input, so nothing is queued, decided or recorded for it. `line` is the `inbound shed` line to log, at most one
/// a SHED_LOG_MS. A call without the client mark is never counted or refused.
pub async fn gated<T>(
    of: &Rc<ClientBound>,
    path: &str,
    client: bool,
    shed: impl FnOnce(Option<String>) -> T,
    f: impl Future<Output = T>,
) -> T {
    if !client {
        return f.await;
    }
    match ClientBound::enter(of, path, crate::now_ms()) {
        Ok(_open) => f.await,
        Err(line) => shed(line),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::FutureExt;

    async fn ok(n: usize) -> Result<Vec<u8>, String> {
        Ok(vec![0; n])
    }

    /// Every way a handler ends releases its bytes and its open count: an answer, an error, and a future dropped
    /// mid-await (the caller went away). The answer is counted while the handler still holds it.
    #[test]
    fn a_request_releases_its_bytes_however_it_ends() {
        let ob = Rc::new(OpenBytes::default());
        let r = held(&ob, 1_000, |v: &Vec<u8>| v.len(), ok(5_000)).now_or_never().unwrap();
        assert_eq!(r.unwrap().len(), 5_000);
        assert_eq!((ob.sample().bytes, ob.sample().open), (0, 0), "released after an answer");
        assert_eq!(ob.sample().high, 6_000, "the body and the answer were held together");

        let r = held(&ob, 700, |v: &Vec<u8>| v.len(), async { Err::<Vec<u8>, _>("refused".to_owned()) })
            .now_or_never()
            .unwrap();
        assert!(r.is_err());
        assert_eq!((ob.sample().bytes, ob.sample().open), (0, 0), "released after an error");

        let mut pending = Box::pin(held(
            &ob,
            3_000,
            |v: &Vec<u8>| v.len(),
            futures_util::future::pending::<Result<Vec<u8>, String>>(),
        ));
        assert!(pending.as_mut().now_or_never().is_none());
        assert_eq!((ob.sample().bytes, ob.sample().open), (3_000, 1), "held while the handler waits");
        drop(pending);
        assert_eq!((ob.sample().bytes, ob.sample().open), (0, 0), "released when the caller goes away");
    }

    /// Requests open together add up, and the peaks hold across plain samples once they end; only a reset moves them,
    /// and then to what is held at the reset, never below it. A later, larger moment raises them again.
    #[test]
    fn the_peaks_hold_until_a_reset_and_restart_from_what_is_held() {
        let ob = Rc::new(OpenBytes::default());
        let a = OpenBytes::enter(&ob, 4_000);
        let mut b = OpenBytes::enter(&ob, 2_000);
        b.answer(10_000);
        assert_eq!(ob.sample(), Sample { bytes: 16_000, high: 16_000, open: 2, open_high: 2 });
        drop(b);
        for _ in 0..3 {
            assert_eq!(
                ob.sample(),
                Sample { bytes: 4_000, high: 16_000, open: 1, open_high: 2 },
                "a sample resets nothing"
            );
        }
        ob.reset();
        assert_eq!(ob.sample(), Sample { bytes: 4_000, high: 4_000, open: 1, open_high: 1 }, "a reset starts from now");
        drop(a);
        assert_eq!(ob.sample().high, 4_000, "the peak outlives the request that set it");
        let c = OpenBytes::enter(&ob, 9_000);
        assert_eq!(ob.sample(), Sample { bytes: 9_000, high: 9_000, open: 1, open_high: 1 });
        drop(c);
    }

    /// `inbound-bound`'s limit: the floor below 128 client calls a second, two seconds of the drain above it, and the
    /// cap from 320 a second; a leader's at LEADER_HOLD and LEADER_FLOOR.
    #[test]
    fn the_bound_is_two_seconds_of_drain_between_the_floor_and_the_cap() {
        assert_eq!(inbound_limit(0.0, false), INBOUND_FLOOR, "a new term with no drain");
        assert_eq!(inbound_limit(127.0, false), 256);
        assert_eq!(inbound_limit(150.0, false), 300, "row (5)'s drain at 100/s");
        assert_eq!(inbound_limit(319.5, false), 639);
        assert_eq!(inbound_limit(320.0, false), INBOUND_MAX);
        assert_eq!(inbound_limit(5_000.0, false), INBOUND_MAX, "memory caps it whatever the drain");
        // The `leader-drain` A/B knob: half a second of row (6)'s drain binds only under a lower floor.
        assert_eq!(limit_at(150.0, 500, INBOUND_FLOOR), INBOUND_FLOOR);
        assert_eq!(limit_at(150.0, 500, 64), 75);
        assert_eq!(limit_at(5_000.0, 500, 2_000), INBOUND_MAX, "no knob lifts the memory cap");
        // F354's `leader-inbound`: a leader holds 0.8 s of its drain, from 64 up, so at BF-62's 7 GB drain (113 a
        // second) its follower appends wait behind about 90 calls, not 256; a follower keeps the two-second bound.
        assert_eq!(inbound_limit(0.0, true), LEADER_FLOOR, "a new leader with no drain");
        assert_eq!(inbound_limit(113.5, true), 90);
        assert_eq!(inbound_limit(113.5, false), INBOUND_FLOOR);
        assert_eq!(inbound_limit(400.0, true), 320);
        assert_eq!(inbound_limit(5_000.0, true), INBOUND_MAX);
        let b = ClientBound::default();
        b.set_leading(true);
        assert_eq!(b.limit(1_000), LEADER_FLOOR);
        b.set_leading(false);
        assert_eq!(b.limit(1_000), INBOUND_FLOOR, "a leader that stepped down takes the follower's bound");
        // The drain is the client calls answered over the ten whole seconds before this one: not the current second's,
        // not older ones.
        let b = ClientBound::default();
        for sec in 99..=110u64 {
            for _ in 0..150 {
                b.answer(sec * 1_000 + 500);
            }
        }
        assert_eq!(b.drain(110_999), 150.0, "seconds 100 to 109");
        assert_eq!(b.drain(125_000), 0.0, "all aged out");
    }

    /// At the bound a client's new `/commit`, `/commit_many` or `/read` is shed before its handler runs, so its body
    /// is never read and no input, ticket or `request` row exists for it. The group's own calls, the outcome asks that
    /// finish admitted commands, and every call without the client mark go through, and the client ones still count.
    #[test]
    fn at_the_bound_only_a_clients_new_command_or_read_is_shed() {
        let b = Rc::new(ClientBound::default());
        let now = 50_000;
        // 256 open `/outcome` asks fill the floor: none refused, all counted.
        let held: Vec<_> = (0..INBOUND_FLOOR).map(|_| ClientBound::enter(&b, "/outcome", now).ok().unwrap()).collect();
        assert_eq!(b.open.get(), INBOUND_FLOOR);
        for path in ["/commit", "/commit_many", "/read"] {
            assert!(ClientBound::enter(&b, path, now).is_err(), "{path} at the bound");
        }
        assert_eq!(b.shed.get(), 3);
        let mut more = Vec::new();
        for path in
            ["/raft", "/campaign", "/suspect", "/outcome", "/outcome_by_request", "/status", "/stats", "/entries"]
        {
            more.push(ClientBound::enter(&b, path, now).unwrap_or_else(|_| panic!("{path} refused")));
        }
        assert_eq!(b.open.get(), INBOUND_FLOOR + 8, "exempt client calls still count");
        // The handler of a shed call is never polled: it would read the body and step the command.
        let ran = Cell::new(false);
        let handler = async {
            ran.set(true);
            "handled"
        };
        let r = gated(&b, "/commit", true, |_| "shed", handler).now_or_never().unwrap();
        assert_eq!((r, ran.get()), ("shed", false));
        // A member's or consumer's `/commit` (no client mark) is neither refused nor counted.
        let r = gated(&b, "/commit", false, |_| "shed", async { "handled" }).now_or_never().unwrap();
        assert_eq!(r, "handled");
        assert_eq!(b.open.get(), INBOUND_FLOOR + 8);
        // Under the bound again, a new command goes through and is counted while its handler runs.
        drop(more);
        drop(held);
        assert_eq!(b.open.get(), 0);
        let mut pending = Box::pin(gated(&b, "/commit", true, |_| "shed", futures_util::future::pending::<&str>()));
        assert!(pending.as_mut().now_or_never().is_none());
        assert_eq!(b.open.get(), 1);
        drop(pending);
        assert_eq!(b.open.get(), 0, "released when the caller goes away");
        // The calls just answered are the next seconds' drain.
        assert!(b.drain(crate::now_ms() + 1_000) > 0.0);
    }

    /// A shed names itself once a second, with the sheds the lines between left unnamed.
    #[test]
    fn shed_lines_are_one_a_second() {
        let b = Rc::new(ClientBound::default());
        let _held: Vec<_> = (0..INBOUND_FLOOR).map(|_| ClientBound::enter(&b, "/raft", 1_000).ok().unwrap()).collect();
        let line = |at| ClientBound::enter(&b, "/read", at).err().unwrap();
        assert_eq!(
            line(1_000).as_deref(),
            Some("inbound shed /read: 256 client handlers open at limit 256; 0 more since last")
        );
        assert_eq!(line(1_400), None);
        assert_eq!(line(1_900), None);
        assert_eq!(
            line(2_000).unwrap(),
            "inbound shed /read: 256 client handlers open at limit 256; 2 more since last"
        );
    }
}
