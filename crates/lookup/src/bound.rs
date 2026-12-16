//! `inbound-bound` (`decisions/DECISIONS.md`, "`inbound-bound`"): the client handlers a member, or a group's front
//! (`crate::front`), holds open, the client calls it answered a second, and the bound past which a client's new command
//! or read is shed before its handler runs. A site member counts calls with the edge's client mark around every
//! handler (`workers/site/src/member.rs`, `Member::fetch`); a front counts every `/front/commit` (`decisions/DECISIONS.md`,
//! "`group-front`"), so a viral group's backlog is shed in its front's isolate with the shapes a member sheds with.

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::rc::Rc;

/// This isolate's clock in ms; natively, where `Date` panics, the system clock, so the tests run.
fn now() -> u64 {
    #[cfg(target_arch = "wasm32")]
    return crate::now_ms();
    #[cfg(not(target_arch = "wasm32"))]
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// `inbound-bound` (`decisions/DECISIONS.md`): how long a client call may stay open at the drain the member achieves,
/// in ms: COMMIT_RECEIPT, past which the edge asks by request id anyway.
pub const INBOUND_HOLD_MS: u64 = crate::COMMIT_RECEIPT.as_millis() as u64;
/// The fewest client handlers the bound allows, for a new term with no measured drain [guess, `READS_MAX`].
pub const INBOUND_FLOOR: u32 = 256;
/// The most client handlers the bound allows: the 128 MB isolate less 64 MB, at 100 KB a handler [inference].
pub const INBOUND_MAX: u32 = 640;
/// The window over which the drain is measured, in whole seconds (`edge-refusal`'s DRAIN_WINDOW).
const DRAIN_SECS: usize = 10;
/// The routes a client call is refused on at the bound: a new command or read. Every other route, `/outcome` and
/// `/outcome_by_request` included, is only counted.
const SHED_ROUTES: [&str; 3] = ["/commit", "/commit_many", "/read"];
/// The ms between two `inbound shed` lines; the lines between are counted in the next.
const SHED_LOG_MS: u64 = 1_000;

/// The client handlers a member may hold open at `drain` client calls answered a second: `min(INBOUND_MAX,
/// max(INBOUND_FLOOR, INBOUND_HOLD × drain))`.
pub fn inbound_limit(drain: f64) -> u32 {
    limit_at(drain, INBOUND_HOLD_MS, INBOUND_FLOOR)
}

/// `inbound_limit` at another hold and floor: test installs' `/stats?hold=&floor=` (F334's `leader-drain` A/B row).
fn limit_at(drain: f64, hold_ms: u64, floor: u32) -> u32 {
    let held = (drain * hold_ms as f64 / 1_000.0).min(f64::from(INBOUND_MAX)) as u32;
    held.clamp(floor.min(INBOUND_MAX), INBOUND_MAX)
}

/// `inbound-bound`: a member's handlers open for calls with the edge's client mark (`crate::CLIENT_CALL`),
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
    /// Test installs: the hold in ms and the floor that replace INBOUND_HOLD_MS and INBOUND_FLOOR (`set_knob`). A
    /// reset object uses the constants again.
    #[cfg(feature = "test-faults")]
    knob: Cell<Option<(u64, u32)>>,
    /// A group front's bound (`ClientBound::front`): INBOUND_MAX whatever the drain.
    memory_only: bool,
}

impl ClientBound {
    /// A group front's bound (`decisions/DECISIONS.md`, "`front-bound`"): INBOUND_MAX open calls, the memory bound
    /// alone. INBOUND_HOLD × drain assumes a call ends by COMMIT_RECEIPT, as a member's does; a front call waits for
    /// its command's outcome, up to FRONT_WAIT, while the leader behind it still has room (graft-m7full12). The leader's
    /// own bound and admission still shed what it cannot take.
    pub fn front() -> ClientBound {
        ClientBound { memory_only: true, ..ClientBound::default() }
    }

    /// Test installs, F334's `leader-drain` A/B row: the bound's hold and floor from now, or the constants with `None`.
    #[cfg(feature = "test-faults")]
    pub fn set_knob(&self, knob: Option<(u64, u32)>) {
        self.knob.set(knob);
    }

    /// The bound at `now`: `inbound_limit` of the drain, at a test install's knob when one is set.
    fn limit(&self, now: u64) -> u32 {
        if self.memory_only {
            return INBOUND_MAX;
        }
        #[cfg(feature = "test-faults")]
        if let Some((hold, floor)) = self.knob.get() {
            return limit_at(self.drain(now), hold, floor);
        }
        inbound_limit(self.drain(now))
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
        self.0.answer(now());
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
    match ClientBound::enter(of, path, now()) {
        Ok(_open) => f.await,
        Err(line) => shed(line),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::FutureExt;

    /// `inbound-bound`'s limit: the floor below 128 client calls a second, two seconds of the drain above it, and the
    /// cap from 320 a second.
    #[test]
    fn the_bound_is_two_seconds_of_drain_between_the_floor_and_the_cap() {
        assert_eq!(inbound_limit(0.0), INBOUND_FLOOR, "a new term with no drain");
        assert_eq!(inbound_limit(127.0), 256);
        assert_eq!(inbound_limit(150.0), 300, "row (5)'s drain at 100/s");
        assert_eq!(inbound_limit(319.5), 639);
        assert_eq!(inbound_limit(320.0), INBOUND_MAX);
        assert_eq!(inbound_limit(5_000.0), INBOUND_MAX, "memory caps it whatever the drain");
        // The `leader-drain` A/B knob: half a second of row (6)'s drain binds only under a lower floor.
        assert_eq!(limit_at(150.0, 500, INBOUND_FLOOR), INBOUND_FLOOR);
        assert_eq!(limit_at(150.0, 500, 64), 75);
        assert_eq!(limit_at(5_000.0, 500, 2_000), INBOUND_MAX, "no knob lifts the memory cap");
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
        for path in [
            "/raft",
            "/campaign",
            "/suspect",
            "/outcome",
            "/outcomes",
            "/outcome_by_request",
            "/status",
            "/stats",
            "/entries",
        ] {
            more.push(ClientBound::enter(&b, path, now).unwrap_or_else(|_| panic!("{path} refused")));
        }
        assert_eq!(b.open.get(), INBOUND_FLOOR + 9, "exempt client calls still count");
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
        assert_eq!(b.open.get(), INBOUND_FLOOR + 9);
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
        assert!(b.drain(super::now() + 1_000) > 0.0);
    }

    /// A front's bound is INBOUND_MAX at any drain: graft-m7full12's front shed at 256 open with a drain of about 85
    /// calls a second while its leader had room, and a member's bound at that drain is still 256.
    #[test]
    fn a_fronts_bound_is_the_memory_bound_at_any_drain() {
        let f = Rc::new(ClientBound::front());
        let now = 50_000;
        for sec in 40..50u64 {
            for _ in 0..85 {
                f.answer(sec * 1_000);
            }
        }
        assert_eq!(inbound_limit(f.drain(now)), INBOUND_FLOOR, "a member at this drain");
        let held: Vec<_> = (0..INBOUND_MAX).map(|_| ClientBound::enter(&f, "/commit", now).ok().unwrap()).collect();
        assert_eq!(f.sample(now)["limit"], INBOUND_MAX);
        assert!(ClientBound::enter(&f, "/commit", now).is_err(), "past INBOUND_MAX");
        drop(held);
        assert!(ClientBound::enter(&f, "/commit", now).is_ok());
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
