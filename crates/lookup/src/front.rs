//! The group front (`design/DESIGN.md`, Shape, the write path, `group-front`; `decisions/DECISIONS.md`,
//! "`group-front`"): one `GroupFront` object per repository group per site, named `front:<chain>`, in its own
//! `<site>-front` script, so it never shares an isolate with a member. It holds a group's client calls, so the leader
//! isolate does not.
//!
//! - **The edge's half** (`commit_via_front`). A repository command's `/commit` body goes to the front on the site
//!   where this isolate last heard the group's leader (the record's home with none), through the edge's
//!   `GROUPFRONT_<site>` binding, as one `/front/commit` call. The front's answer is the edge's commit result. Any
//!   failure of that call, or a `noFront` answer, sends the command direct through `commit_hedged` under the same
//!   request id, so a front never stands between a client and its leader. An edge with no `GROUPFRONT_<site>`
//!   bindings (lifeboat, evaluation, an install before its front scripts) always goes direct.
//! - **The front's half** (`front_commit`). The front runs `commit_hedged` for the command, from its own isolate, with
//!   the client's colo, and answers its result as `{"ok": done}` or `{"error": e}`, the `done` bytes the leader
//!   rendered and nothing else. It stores nothing, decides nothing and renders nothing.
//! - **The window** (`Batch`). Each `/commit` send `commit_hedged` makes waits FRONT_WINDOW in the front, beside every
//!   other send to the same leader member in that window, and they go as one product `/commit_many`. Each command
//!   takes its own result from the reply's `results` as its `/commit` answer (`split`), so the receipt, `NotLeader`,
//!   a shed, `admitted` and the asks by request id run per command as they do for a direct send. An answer `split`
//!   cannot read sends the batch again one `/commit` a command; a restore's re-apply and a large body never share a
//!   batch (`batchable`).
//! - **Admission.** The front counts its `/front/commit` calls under `inbound-bound`'s rule (`crate::bound`) and past
//!   the bound answers `shed_answer`, which the edge renders as a leader's shed.
//!
//! The front marks its member calls with `CLIENT_CALL`, so the leader's `inbound-bound` still counts and sheds them:
//! one `/commit_many` is one handler there, however many commands it carries.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use futures_channel::oneshot;
use graftyard_types::{ChainId, PlacementRecord, SiteId, SiteTable};
use serde_json::{Value, json};
use worker::*;

use crate::{
    Bindings, Hooks, OVERLOADED, RECEIPT_OPEN, SentBy, Target, cached_leader, commit_hedged, commit_hedged_via,
    post_by, within,
};

/// The edge's binding for site `n`'s `GroupFront` class (`GROUPFRONT_<n>`).
pub const FRONT_BINDING: &str = "GROUPFRONT";
/// How long the edge waits for a front's answer before it sends the command direct: the front's own `commit_hedged`
/// deadline plus a turn, so a front that answers in time is never raced by a direct send of the same command.
pub const FRONT_WAIT: Duration = Duration::from_millis(61_000);
/// A front's answer that says it cannot take the command; the edge sends it direct.
pub const NO_FRONT: &str = "noFront";

/// The object name of `chain`'s front on any site.
pub fn front_name(chain: ChainId) -> String {
    format!("front:{chain}")
}

/// The site whose front this isolate sends `chain`'s commands to: the leader's, as this isolate last heard it, else
/// the record's home.
pub fn front_site(chain: ChainId, record: &PlacementRecord) -> SiteId {
    cached_leader(chain).map_or(record.home, |t| t.site)
}

/// What the edge's call to a front answered.
#[derive(Debug, PartialEq)]
pub enum FrontAnswer {
    /// The front ran the commit: `commit_hedged`'s result, as the front's `commit_hedged` returned it.
    Done(std::result::Result<Value, std::result::Result<Value, String>>),
    /// The front could not take it (no binding, a failed call, an unreadable answer, `noFront`): send direct.
    Direct,
}

/// The front's answer body, decoded: `{"ok": done}`, `{"error": e}` (an `Err(Ok(e))`), `{"failed": text}` (an
/// `Err(Err(text))`), or anything else, `noFront` included, as `Direct`.
pub fn read_answer(v: &Value) -> FrontAnswer {
    if let Some(d) = v.get("ok") {
        return FrontAnswer::Done(Ok(d.clone()));
    }
    if let Some(e) = v.get("error") {
        return FrontAnswer::Done(Err(Ok(e.clone())));
    }
    if let Some(t) = v.get("failed").and_then(Value::as_str) {
        return FrontAnswer::Done(Err(Err(t.to_string())));
    }
    FrontAnswer::Direct
}

/// The front's answer body for `commit_hedged`'s result `r`, which `read_answer` decodes back to `r`.
pub fn answer_body(r: &std::result::Result<Value, std::result::Result<Value, String>>) -> Value {
    match r {
        Ok(d) => json!({ "ok": d }),
        Err(Ok(e)) => json!({ "error": e }),
        Err(Err(t)) => json!({ "failed": t }),
    }
}

/// The front's request: the chain, its record, the client's colo, the site whose front the edge called, and the
/// `/commit` body, first send and lookup body as the edge would send them (`Hooks`).
pub fn request_body(
    chain: ChainId,
    record: &PlacementRecord,
    colo: u32,
    site: SiteId,
    body: &[u8],
    hooks: &Hooks<'_>,
) -> Value {
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    json!({
        "chain": chain, "record": record, "colo": colo, "site": site.0, "body": text(body),
        "first": hooks.first.map(text), "lookup": hooks.lookup.map(text),
    })
}

/// Whether a front on `site` sends a command to `t`: only to a member on its own site. A leader on another site is
/// another site's front's to reach, so the front answers `noFront` (`moved`) before it sends anything there, and the
/// edge sends the command direct under the same request id, learns the new leader from that answer, and routes the
/// group's next commands to that site's front (`front_site`). Sending only to its own site, the front never holds a
/// cross-site call, and the one sender per request id is the front up to that answer and the edge after it.
pub fn stays(site: SiteId, t: &Target) -> bool {
    t.site == site
}

/// The front's answer when the group's leader is on `leader`'s site, not its own: `noFront`, which the edge sends
/// direct, naming the site for the bed's lines.
pub fn moved(leader: SiteId) -> Value {
    json!({ NO_FRONT: { "leader": leader.0 } })
}

/// One call to `chain`'s front on `site`: `Direct` unless it answered 200 with a readable answer within FRONT_WAIT.
async fn call_front(b: &Bindings<'_>, site: SiteId, chain: ChainId, req: &Value) -> FrontAnswer {
    let Ok(ns) = b.env.durable_object(&format!("{FRONT_BINDING}_{}", site.0)) else { return FrontAnswer::Direct };
    let hint = b.sites.get(site).map(|s| s.region.hint());
    let stub = match hint {
        Some(h) => ns.get_by_name_with_location_hint(&front_name(chain), h),
        None => ns.get_by_name(&front_name(chain)),
    };
    let Ok(stub) = stub else { return FrontAnswer::Direct };
    let mut init = RequestInit::new();
    init.with_method(Method::Post).with_body(Some(req.to_string().into()));
    let Ok(r) = Request::new_with_init("https://front/front/commit", &init) else { return FrontAnswer::Direct };
    let call = async {
        let mut res = stub.fetch_with_request(r).await.map_err(|e| format!("threw: {e}"))?;
        if res.status_code() != 200 {
            return Err(format!("status {}: {}", res.status_code(), res.text().await.unwrap_or_default()));
        }
        res.json::<Value>().await.map_err(|e| format!("body: {e}"))
    };
    let r = within(FRONT_WAIT, call).await.unwrap_or_else(|| Err("no answer in FRONT_WAIT".into()));
    let a = r.as_ref().map_or(FrontAnswer::Direct, read_answer);
    // Why a front call went direct, so a bed can tell a reset front from a front that refused (`noFront`).
    #[cfg(feature = "test-faults")]
    if a == FrontAnswer::Direct {
        let why: String = r.map_or_else(|e| e, |v| v.to_string()).chars().take(300).collect();
        console_log!("{}", json!({ "frontDirect": { "site": site.0, "chain": chain, "why": why } }));
    }
    a
}

/// The edge's commit of a repository command: through the group's front when this edge binds one for the site, else
/// direct, and direct again whenever the front's call fails or it answers `noFront`, under the same request id. The
/// result is `commit_hedged`'s, so every caller renders it as it renders a direct commit.
#[allow(clippy::too_many_arguments)]
pub async fn commit_via_front(
    b: &Bindings<'_>,
    chain: ChainId,
    record: &PlacementRecord,
    body: &[u8],
    colo: u32,
    for_ms: u64,
    hooks: Hooks<'_>,
) -> std::result::Result<Value, std::result::Result<Value, String>> {
    // A test install's lean commit stays direct: the front does not carry its hold. A trace gets no rows from the front.
    #[cfg(any(test, feature = "test-faults"))]
    let local = hooks.lean;
    #[cfg(not(any(test, feature = "test-faults")))]
    let local = false;
    if !crate::lifeboat() && !local {
        let site = front_site(chain, record);
        let req = request_body(chain, record, colo, site, body, &hooks);
        if let FrontAnswer::Done(r) = call_front(b, site, chain, &req).await {
            #[cfg(feature = "test-faults")]
            audit("front", chain, body, &r);
            return r;
        }
    }
    let r = commit_hedged(b, chain, record, body, colo, for_ms, hooks).await;
    #[cfg(feature = "test-faults")]
    audit("direct", chain, body, &r);
    r
}

#[cfg(feature = "test-faults")]
thread_local! {
    /// 0 off, 1 every commit whole (`frontCommit`), 2 each commit's path and the member that answered (`frontAck`).
    static AUDIT: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

/// Test installs: log every repository commit's body and result with the path it took (`frontCommit` lines), so the
/// front bed can ask the leader for each request's outcome afterwards and compare the client's bytes. An edge turns it
/// on with `FRONT_AUDIT=1`. `FRONT_AUDIT=ack` logs only the path, the request id and the answering member's `ack`
/// site, index and clock (`frontAck` lines, about 200 bytes against a whole commit's 3 to 4 KB), for a hosted row's
/// transfer line at 50/s (`tests/frontbed/transfers.py`).
#[cfg(feature = "test-faults")]
pub fn set_audit(mode: &str) {
    AUDIT.with(|a| {
        a.set(match mode {
            "1" => 1,
            "ack" => 2,
            _ => 0,
        })
    });
}

#[cfg(feature = "test-faults")]
fn audit(via: &str, chain: ChainId, body: &[u8], r: &std::result::Result<Value, std::result::Result<Value, String>>) {
    match AUDIT.with(|a| a.get()) {
        1 => {
            let line = json!({ "frontCommit": { "via": via, "chain": chain, "body": String::from_utf8_lossy(body), "r": answer_body(r) } });
            console_log!("{line}");
        }
        2 => {
            let rid = serde_json::from_slice::<Value>(body).ok().and_then(|b| b.get("rid").cloned());
            let ack = r.as_ref().ok().and_then(|d| d.pointer("/ok/ack"));
            let at = |k: &str| ack.and_then(|a| a.get(k)).cloned();
            let line = json!({ "frontAck": {
                "via": via, "chain": chain, "rid": rid, "site": at("site"), "index": at("index"), "sentAt": at("sentAt"),
            } });
            console_log!("{line}");
        }
        _ => {}
    }
}

/// How long a front collects commands for one leader before it sends them as one `/commit_many` (`design/DESIGN.md`,
/// Shape, FRONT_WINDOW) [guess]: 50 to 100 ms, set by the front bed. A test install's front script may set
/// `FRONT_WINDOW_MS`.
pub const FRONT_WINDOW: Duration = Duration::from_millis(50);
/// The most commands, and of their body bytes, one `/commit_many` carries; a window that reaches either starts the
/// next one [guess]: the bytes at about one held handler's worth on the leader (INBOUND_MAX's 100 KB a handler).
pub const BATCH_MAX: usize = 64;
pub const BATCH_BYTES: usize = 100_000;
/// How many older tickets a front's held-outcome loop reads at once at `wait_ms: 0` after a held answer when the
/// leader has no `/outcomes` (`outcomes`' fallback) [guess]. One at a time, the calibration row's runs of 142 and 188
/// held their commands 11 to 14 s and filled the front's bound (`tests/m7/results/f334-front-plan.md`, "Where the 477
/// ms goes"); every read is an open handler on the leader while it runs, so all at once would put its
/// `clientBound.open` back over 20.
pub const OLDER_READS: usize = 8;
/// The most tickets one `/outcomes` carries (`decisions/DECISIONS.md`, "`front-outcomes`"): the leader renders every
/// reply of one call in one invocation, holding its isolate's one thread, so the cap bounds that hold. At 64,
/// graft-m7full16's leader rendered 3 to 5 ms a ticket and its largest calls held the thread 0.6 to 1.5 s, which held
/// its storage confirms and commits behind them until its followers chose another leader [measured,
/// `tests/m7/results/bf62-m7full16.md`]. At 8 a call holds it about 40 ms at that cost; the calls still go at once,
/// so a held answer's reads stay one round trip and the leader runs its own work between them.
pub const OUTCOMES_MAX: usize = 32;
/// How long a front waits for a `/outcomes` answer before it reads that call's tickets one `/outcome` each
/// [guess]: RECEIPT_OPEN, past the longest leader handler seen, since one call renders up to OUTCOMES_MAX replies.
pub const OUTCOMES_WAIT: Duration = RECEIPT_OPEN;

/// One `/outcomes` body: `{"tickets": [t, ..]}`, oldest first.
pub fn outcomes_body(tickets: &[Ticket]) -> Value {
    json!({ "tickets": tickets.iter().map(Ticket::json).collect::<Vec<_>>() })
}

/// Each of `n` tickets' `/outcome` answer from the leader's answer `r` to their `/outcomes`, or `None` when they must
/// be read one `/outcome` a ticket: no answer, a 404 from a leader built before the route, any other status, or
/// `results` that do not number `n`.
pub fn outcomes_split(r: Option<(u16, Value)>, n: usize) -> Option<Vec<Option<(u16, Value)>>> {
    let (200, v) = r? else { return None };
    let rs = v.get("results")?.as_array()?;
    (rs.len() == n).then(|| rs.iter().map(|r| Some((200, r.clone()))).collect())
}

/// Whether a `/commit` body may share a `/commit_many`: a restore's re-apply never does, since a gated voter takes it
/// only as its own `/commit` (`decisions/DECISIONS.md`, "`group-front`"), and neither does a body past
/// INLINE_MAX_HOT, such as a push's inline pack, so one large command never holds a batch's whole body.
pub fn batchable(body: &[u8]) -> bool {
    body.len() <= graftyard_raft::admit::INLINE_MAX_HOT && !body.windows(10).any(|w| w == br#""restore":"#)
}

/// One `/commit_many` body of `/commit` bodies, byte for byte: `{"cmds":[b0,b1,..]}`, the product route's
/// `CommitMany`.
pub fn many_body(bodies: &[Vec<u8>]) -> Vec<u8> {
    let mut v = br#"{"cmds":["#.to_vec();
    for (i, b) in bodies.iter().enumerate() {
        if i > 0 {
            v.push(b',');
        }
        v.extend_from_slice(b);
    }
    v.extend_from_slice(b"]}");
    v
}

/// What each of `n` commands takes as its `/commit` answer from the leader's answer `r` to their `/commit_many`, or
/// `None` when the batch must be sent again one `/commit` a command:
/// - a 200 with `n` `results`: each its own result, with the reply's `meta`, which a `/commit` answer carries;
/// - a 200 with no `results` (a shed `{"busy": true, "overloaded": ..}`, a stale, held or gated `{"error": ..}`): that
///   answer for each, as each `/commit` would have got it;
/// - no answer in time: none for each, a missed receipt the command's own asks then settle;
/// - anything else (an error status, a body that is not JSON, results that do not match): `None`.
pub fn split(r: Option<(u16, Value)>, n: usize) -> Option<Vec<Option<(u16, Value)>>> {
    let Some((status, v)) = r else { return Some(vec![None; n]) };
    if status != 200 || !v.is_object() {
        return None;
    }
    match v.get("results").and_then(Value::as_array) {
        Some(rs) if rs.len() == n => Some(
            rs.iter()
                .map(|r| {
                    let mut r = r.clone();
                    if let (Some(o), Some(m)) = (r.as_object_mut(), v.get("meta")) {
                        o.insert("meta".into(), m.clone());
                    }
                    Some((200, r))
                })
                .collect(),
        ),
        Some(_) => None,
        None if v.get("overloaded").is_some() || v.get("error").is_some() => Some(vec![Some((200, v)); n]),
        None => None,
    }
}

type Waiting = Rc<RefCell<Vec<(Vec<u8>, oneshot::Sender<Option<(u16, Value)>>)>>>;

/// A front's windows: per leader member, the `/commit` sends waiting for the window's `/commit_many`.
pub struct Batch {
    env: Env,
    sites: SiteTable,
    window: Duration,
    open: RefCell<HashMap<(SiteId, String), Waiting>>,
    outcomes: Rc<Outcomes>,
}

impl Batch {
    pub fn new(env: Env, sites: SiteTable, window: Duration) -> Rc<Batch> {
        Rc::new(Batch { env, sites, window, open: RefCell::default(), outcomes: Rc::default() })
    }

    /// An `admitted` command's ticket answer from `target`, through this front's single held `/outcome` for that
    /// leader (`Outcomes`): `Read::Done` with the answer `/outcome` gives, or `Read::Own` when the command must ask
    /// for itself.
    pub(crate) async fn outcome(self: &Rc<Self>, target: &Target, ticket: &Value) -> Read {
        match Ticket::read(ticket) {
            Some(t) => self.outcomes.wait(self, target, t).await,
            None => Read::Own,
        }
    }

    /// One command's `/commit` send to `t`, as part of the window open for `t` (opening one when none is): answered
    /// what `split` gives it, or what its own `/commit` answers when the batch goes one by one.
    async fn send(self: &Rc<Self>, t: &Target, body: &[u8]) -> Option<(u16, Value)> {
        let (tx, rx) = oneshot::channel();
        let key = (t.site, t.do_name.clone());
        let (waiting, new) = {
            let mut open = self.open.borrow_mut();
            match open.get(&key) {
                Some(w) => (w.clone(), false),
                None => {
                    let w = Waiting::default();
                    open.insert(key.clone(), w.clone());
                    (w, true)
                }
            }
        };
        waiting.borrow_mut().push((body.to_vec(), tx));
        let full = {
            let w = waiting.borrow();
            w.len() >= BATCH_MAX || w.iter().map(|(b, _)| b.len()).sum::<usize>() >= BATCH_BYTES
        };
        if full {
            self.close(&key, &waiting);
        }
        if new {
            worker::wasm_bindgen_futures::spawn_local(self.clone().flush(t.clone(), waiting));
        }
        rx.await.ok().flatten()
    }

    /// Ends `waiting` as `key`'s open window, so the next send opens another.
    fn close(&self, key: &(SiteId, String), waiting: &Waiting) {
        let mut open = self.open.borrow_mut();
        if open.get(key).is_some_and(|w| Rc::ptr_eq(w, waiting)) {
            open.remove(key);
        }
    }

    /// After the window: the commands waiting as one `/commit_many` to `t`, or one `/commit` when alone, and each
    /// command's answer to its send; one by one again when `split` cannot read the batch's answer.
    async fn flush(self: Rc<Self>, t: Target, waiting: Waiting) {
        Delay::from(self.window).await;
        let key = (t.site, t.do_name.clone());
        self.close(&key, &waiting);
        let (bodies, txs): (Vec<_>, Vec<_>) = std::mem::take(&mut *waiting.borrow_mut()).into_iter().unzip();
        let b = Bindings { env: &self.env, sites: &self.sites };
        let (b, t) = (&b, &t);
        let one = |body| post_by(b, t.site, &t.do_name, "/commit", body, RECEIPT_OPEN, SentBy::Send);
        #[cfg(feature = "test-faults")]
        let start = crate::now_ms();
        let (rs, how) = if let [body] = &bodies[..] {
            (vec![one(body).await], "one")
        } else {
            let many = many_body(&bodies);
            let r = post_by(b, t.site, &t.do_name, "/commit_many", &many, RECEIPT_OPEN, SentBy::Send).await;
            match split(r, bodies.len()) {
                Some(rs) => (rs, "many"),
                None => (futures_util::future::join_all(bodies.iter().map(|body| one(body))).await, "each"),
            }
        };
        #[cfg(feature = "test-faults")]
        console_log!(
            "{}",
            json!({ "frontBatch": { "site": t.site.0, "n": bodies.len(), "how": how, "ms": crate::now_ms() - start } })
        );
        #[cfg(not(feature = "test-faults"))]
        let _ = how;
        for (tx, r) in txs.into_iter().zip(rs) {
            let _ = tx.send(r);
        }
    }
}

/// A leader ticket as its `admitted` answer and `/outcome` body carry it: `{"term", "boot", "seq"}`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Ticket {
    pub term: u64,
    pub boot: String,
    pub seq: u64,
}

impl Ticket {
    pub fn read(v: &Value) -> Option<Ticket> {
        Some(Ticket {
            term: v.get("term")?.as_u64()?,
            boot: v.get("boot")?.as_str()?.to_string(),
            seq: v.get("seq")?.as_u64()?,
        })
    }

    fn json(&self) -> Value {
        json!({ "term": self.term, "boot": self.boot, "seq": self.seq })
    }
}

/// One leader's waiting tickets in a front (`Outcomes`): which one the single held `/outcome` waits on, and what
/// each read did to them. Pure, so the rule is tested natively; `Outcomes::run` does the calls.
///
/// The held wait is always on the newest ticket still unresolved. When it answers, every older ticket is read once
/// with `wait_ms: 0`, a call the leader answers from its resolved tickets without holding a handler. A leader
/// resolves its tickets in seq order nearly always, because it cuts each entry from its admission lanes in the order
/// it took the commands, appends one entry at a time and resolves an entry's tickets when it applies it
/// (`decisions/DECISIONS.md`, "`group-front`"). That order is only used for speed: a ticket still pending after its
/// read stays waiting, and the next held wait goes on the newest unresolved one, so no ticket is dropped or taken as
/// done unread. `early` counts reads that found an older ticket still pending, the rate that measures the order.
#[derive(Debug, Default)]
pub struct Waits {
    /// Unresolved tickets of this leader's leadership (term, boot), by seq.
    pending: std::collections::BTreeMap<u64, Ticket>,
    /// The (term, boot) every waiting ticket shares: a ticket of another leadership is not this waiter's.
    lead: Option<(u64, String)>,
    pub early: u64,
    pub read: u64,
}

/// What a front's outcome read answered for one ticket.
#[derive(Debug, PartialEq)]
pub enum Read {
    /// `{"done": ..}` or `{"error": ..}`: the ticket's answer, given to its command as `/outcome` would have.
    Done(Value),
    /// `{"pending": ..}`: still in the leader's queue.
    Pending,
    /// No usable answer (no answer, an error status, an unreadable body) or `NotLeader`: the command goes back to its
    /// own per-command path, which asks `/outcome` itself under the same request id.
    Own,
}

impl Read {
    /// A `/outcome` answer for a ticket of `term`: `done` naming `notLeader`, an `error`, or a `pending` ticket of
    /// another term is `Own`, so a term change never resolves a command here.
    pub fn of(r: Option<(u16, Value)>, term: u64) -> Read {
        let Some((200, v)) = r else { return Read::Own };
        if let Some(p) = v.get("pending") {
            return if p.get("term").and_then(Value::as_u64) == Some(term) { Read::Pending } else { Read::Own };
        }
        if v.pointer("/done/notLeader").is_some() || v.pointer("/error/notLeader").is_some() {
            return Read::Own;
        }
        if v.get("done").is_some_and(|d| !d.is_null()) || v.get("error").is_some() {
            return Read::Done(v);
        }
        Read::Own
    }
}

impl Waits {
    /// Takes `t` to wait on; false when it belongs to another leadership than the tickets already waiting, which
    /// then goes its own per-command path.
    pub fn add(&mut self, t: Ticket) -> bool {
        let lead = (t.term, t.boot.clone());
        if self.pending.is_empty() {
            self.lead = Some(lead);
        } else if self.lead.as_ref() != Some(&lead) {
            return false;
        }
        self.pending.insert(t.seq, t);
        true
    }

    /// The ticket the single held wait goes on: the newest unresolved one.
    pub fn newest(&self) -> Option<&Ticket> {
        self.pending.values().next_back()
    }

    /// The tickets older than `seq`, oldest first: what a held wait's answer has each read once with `wait_ms: 0`.
    pub fn older(&self, seq: u64) -> Vec<Ticket> {
        self.pending.range(..seq).map(|(_, t)| t.clone()).collect()
    }

    /// Records one ticket's read: resolved (`Done` or `Own`) leaves the waiter; `Pending` stays, and counts as early
    /// when it was read because a newer ticket answered.
    pub fn record(&mut self, seq: u64, r: &Read, after_newer: bool) {
        self.read += u64::from(after_newer);
        match r {
            Read::Pending => self.early += u64::from(after_newer),
            Read::Done(_) | Read::Own => {
                self.pending.remove(&seq);
            }
        }
    }

    /// Every waiting ticket: on a held wait that found no leader, each goes its own path.
    pub fn drain(&mut self) -> Vec<Ticket> {
        std::mem::take(&mut self.pending).into_values().collect()
    }
}

type Answers = Rc<RefCell<HashMap<u64, oneshot::Sender<Read>>>>;
/// One leader member's waiting tickets, their commands' answer channels, and whether its loop runs.
type Leader = (Rc<RefCell<Waits>>, Answers, bool);

/// A front's single held `/outcome` per leader member (`Waits`): every `admitted` command of that leader waits here
/// for its ticket instead of holding its own `/outcome` on the leader.
#[derive(Default)]
pub struct Outcomes {
    /// Per leader member: its waiting tickets and their commands' answer channels, and whether the loop runs.
    by: RefCell<HashMap<(SiteId, String), Leader>>,
}

impl Outcomes {
    /// `t`'s answer from `target`, read through the leader's single held wait; `Read::Own` when this waiter cannot
    /// hold it (another leadership's ticket) or the leader stopped answering for it.
    async fn wait(self: &Rc<Self>, b: &Rc<Batch>, target: &Target, t: Ticket) -> Read {
        let key = (target.site, target.do_name.clone());
        let (tx, rx) = oneshot::channel();
        let start = {
            let mut by = self.by.borrow_mut();
            let (waits, answers, running) = by.entry(key.clone()).or_default();
            if !waits.borrow_mut().add(t.clone()) {
                return Read::Own;
            }
            answers.borrow_mut().insert(t.seq, tx);
            !std::mem::replace(running, true)
        };
        if start {
            worker::wasm_bindgen_futures::spawn_local(self.clone().run(b.clone(), target.clone()));
        }
        rx.await.unwrap_or(Read::Own)
    }

    /// The loop for one leader member: hold `/outcome` on the newest waiting ticket; on its answer read each older
    /// one at `wait_ms: 0`, answer every ticket that resolved, and go again while any wait.
    async fn run(self: Rc<Self>, b: Rc<Batch>, target: Target) {
        let key = (target.site, target.do_name.clone());
        let Some((waits, answers)) = self.by.borrow().get(&key).map(|(w, a, _)| (w.clone(), a.clone())) else {
            return;
        };
        let bind = Bindings { env: &b.env, sites: &b.sites };
        let ask = |t: &Ticket, wait_ms: u64| {
            let body = json!({ "ticket": t.json(), "wait_ms": wait_ms }).to_string();
            let deadline = Duration::from_millis(wait_ms + 1_000);
            let (bind, target) = (&bind, &target);
            async move {
                post_by(bind, target.site, &target.do_name, "/outcome", body.as_bytes(), deadline, SentBy::Ask).await
            }
        };
        let answer = |seq: u64, r: Read| {
            if let Some(tx) = answers.borrow_mut().remove(&seq) {
                let _ = tx.send(r);
            }
        };
        loop {
            let Some(newest) = waits.borrow().newest().cloned() else { break };
            let r = Read::of(ask(&newest, 10_000).await, newest.term);
            if r == Read::Own {
                // No leader answer for its newest ticket: every waiting command goes its own path.
                let all = waits.borrow_mut().drain();
                for t in all {
                    answer(t.seq, Read::Own);
                }
                break;
            }
            let resolved = r != Read::Pending;
            waits.borrow_mut().record(newest.seq, &r, false);
            if resolved {
                answer(newest.seq, r);
                let older = waits.borrow().older(newest.seq);
                #[cfg(feature = "test-faults")]
                let early = waits.borrow().early;
                #[cfg(feature = "test-faults")]
                let n = older.len();
                // `front-outcomes`: every older ticket in one `/outcomes` call a OUTCOMES_MAX, the calls at once, so one held
                // answer costs one round trip whatever the backlog. A leader built before the route (404) or any
                // answer `outcomes_split` cannot read is read one `/outcome` a ticket, OLDER_READS at a time.
                let parts = older.chunks(OUTCOMES_MAX).collect::<Vec<_>>();
                #[cfg(feature = "test-faults")]
                let sent = js_sys::Date::now();
                let many = futures_util::future::join_all(parts.iter().map(|part| {
                    let body = outcomes_body(part).to_string();
                    let (bind, target) = (&bind, &target);
                    async move {
                        let r = post_by(
                            bind,
                            target.site,
                            &target.do_name,
                            "/outcomes",
                            body.as_bytes(),
                            OUTCOMES_WAIT,
                            SentBy::Ask,
                        )
                        .await;
                        #[cfg(feature = "test-faults")]
                        let r = (r, js_sys::Date::now() - sent);
                        r
                    }
                }))
                .await;
                // Test installs: how long each `/outcomes` call of this held answer took, send to answer, in the
                // front's clock: calls queued behind the isolate's open-connection limit answer in steps.
                #[cfg(feature = "test-faults")]
                let (many, ms) = many.into_iter().unzip::<_, _, Vec<_>, Vec<_>>();
                #[cfg(feature = "test-faults")]
                let total = js_sys::Date::now() - sent;
                for (part, r) in parts.iter().zip(many) {
                    let rs = match outcomes_split(r, part.len()) {
                        Some(rs) => rs,
                        None => {
                            let mut rs = Vec::with_capacity(part.len());
                            for few in part.chunks(OLDER_READS) {
                                rs.extend(futures_util::future::join_all(few.iter().map(|t| ask(t, 0))).await);
                            }
                            rs
                        }
                    };
                    for (t, r) in part.iter().zip(rs) {
                        let r = Read::of(r, t.term);
                        waits.borrow_mut().record(t.seq, &r, true);
                        if r != Read::Pending {
                            answer(t.seq, r);
                        }
                    }
                }
                // Test installs: each held answer's older reads and how many were still pending (`Waits::early`).
                #[cfg(feature = "test-faults")]
                if n > 0 {
                    let e = waits.borrow().early - early;
                    console_log!("{}", json!({ "frontOutcomes": { "site": target.site.0, "older": n, "early": e, "callMs": ms, "readMs": total } }));
                }
            }
        }
        if let Some((_, _, running)) = self.by.borrow_mut().get_mut(&key) {
            *running = false;
        }
    }
}

/// `commit_hedged`'s `/commit` send to `t`: through the front's window when `batch` is given and the body is
/// `batchable`, else as its own `/commit`.
pub(crate) async fn send_commit(
    b: &Bindings<'_>,
    t: &Target,
    body: &[u8],
    batch: Option<&Rc<Batch>>,
) -> Option<(u16, Value)> {
    match batch {
        Some(q) if batchable(body) => q.send(t, body).await,
        _ => post_by(b, t.site, &t.do_name, "/commit", body, RECEIPT_OPEN, SentBy::Send).await,
    }
}

/// The front's answer when its own client calls are at `inbound-bound`'s bound (`crate::bound`): no outcome, naming
/// OVERLOADED, which the edge answers as it answers a leader's shed (503 `Retry-After: 1`, or 429 for an Agent
/// write). It never goes direct: that would send the backlog the front shed to the leader.
pub fn shed_answer() -> Value {
    json!({ "failed": format!("group front: {OVERLOADED}") })
}

/// The front's commit of one command (`/front/commit`): `commit_hedged` from this isolate with the client's colo and
/// the edge's first send, each `/commit` send through `batch`'s window, answered as `answer_body` gives it. A request
/// this front cannot read, one from an edge that names no site (built before the front followed the leader), and a
/// command whose leader is on another site (`stays`) answer `noFront`, so the edge sends it direct.
pub async fn front_commit(b: &Bindings<'_>, req: &Value, batch: &Rc<Batch>) -> Value {
    let chain = req.get("chain").cloned().and_then(|c| serde_json::from_value::<ChainId>(c).ok());
    let record = req.get("record").cloned().and_then(|r| serde_json::from_value::<PlacementRecord>(r).ok());
    let (Some(chain), Some(record), Some(body)) = (chain, record, req.get("body").and_then(Value::as_str)) else {
        return json!({ NO_FRONT: true });
    };
    let colo = req.get("colo").and_then(Value::as_u64).and_then(|c| u32::try_from(c).ok()).unwrap_or(0);
    let (first, lookup) = (req.get("first").and_then(Value::as_str), req.get("lookup").and_then(Value::as_str));
    let hooks = Hooks { first: first.map(str::as_bytes), lookup: lookup.map(str::as_bytes), ..Hooks::default() };
    let site = req.get("site").and_then(Value::as_u64).and_then(|s| u8::try_from(s).ok()).map(SiteId);
    let Some(site) = site else { return json!({ NO_FRONT: true }) };
    #[cfg(feature = "test-faults")]
    let admit = crate::now_ms();
    let r = commit_hedged_via(b, chain, &record, body.as_bytes(), colo, 60_000, hooks, Some((batch, site))).await;
    #[cfg(feature = "test-faults")]
    if let Some(line) = residence(site, admit, crate::now_ms(), &r) {
        console_log!("{line}");
    }
    front_answer(&r)
}

/// Test installs, F362 (b): one acknowledged command's time in a front (`frontResidence`), split at the leader's turn
/// that built its entry. `admitAt` and `doneAt` are on the front's clock, when it took the call and when its commit
/// ended; `entryAt`, `commitAt` and `sentAt` are on the leader's (`Host::ack_json`). So front admit to the turn is
/// `entryAt - admitAt` and the turn to the reply `doneAt - entryAt`, each across the two clocks, and `sentAt -
/// entryAt` is the leader's own share on one clock. `None` for a command with no ack (refused, failed, moved).
#[cfg(feature = "test-faults")]
fn residence(
    site: SiteId,
    admit: u64,
    done: u64,
    r: &std::result::Result<Value, std::result::Result<Value, String>>,
) -> Option<Value> {
    let ack = r.as_ref().ok()?.pointer("/ok/ack")?;
    let at = |k: &str| ack.get(k).cloned().unwrap_or(Value::Null);
    Some(json!({ "frontResidence": {
        "site": site.0, "admitAt": admit, "doneAt": done, "leader": at("site"), "index": at("index"),
        "entryAt": at("entryAt"), "commitAt": at("commitAt"), "sentAt": at("sentAt"),
    } }))
}

/// The front's answer for its `commit_hedged`'s result: `moved`'s `noFront` as it is, so the edge sends the command
/// direct, and every other result as `answer_body` gives it.
pub fn front_answer(r: &std::result::Result<Value, std::result::Result<Value, String>>) -> Value {
    match r {
        Err(Ok(e)) if e.get(NO_FRONT).is_some() => e.clone(),
        r => answer_body(r),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A front's answer decodes back to exactly the result the front's `commit_hedged` returned, so an edge renders a
    /// commit through the front as it renders a direct one, and an unreadable or `noFront` answer sends it direct.
    #[test]
    fn a_front_answer_round_trips_and_anything_else_goes_direct() {
        let results = [
            Ok(json!({ "ok": { "out": { "issue": { "reply": { "status": 201 } } } }, "index": 7 })),
            Ok(json!({ "refused": { "issue": { "status": 422 } } })),
            Err(Ok(json!({ "unsupported": { "family": 32, "version": 9 } }))),
            Err(Err("repo:65536: no outcome: missed".to_string())),
        ];
        for r in results {
            assert_eq!(read_answer(&answer_body(&r)), FrontAnswer::Done(r));
        }
        for v in [json!({ NO_FRONT: true }), json!({}), json!(null), json!({ "done": {} })] {
            assert_eq!(read_answer(&v), FrontAnswer::Direct, "{v}");
        }
    }

    /// A front sends only to a member on its own site. A leader found on another site ends the front's commit as
    /// `noFront`, which the edge sends direct, never as a member's error, which the client would get; every other
    /// result keeps its answer.
    #[test]
    fn a_leader_on_another_site_sends_the_command_direct() {
        let t = |s: u8| Target { site: SiteId(s), do_name: format!("repo:65536#1#f{s}") };
        assert!(stays(SiteId(1), &t(1)));
        assert!(!stays(SiteId(1), &t(0)) && !stays(SiteId(1), &t(2)));
        assert_eq!(read_answer(&front_answer(&Err(Ok(moved(SiteId(2)))))), FrontAnswer::Direct);
        let refused = Err(Ok(json!({ "unsupported": { "family": 32, "version": 9 } })));
        assert_eq!(read_answer(&front_answer(&refused)), FrontAnswer::Done(refused));
        let done = Ok(json!({ "ok": { "index": 7 } }));
        assert_eq!(read_answer(&front_answer(&done)), FrontAnswer::Done(done));
    }

    /// A batch carries each `/commit` body byte for byte, in order, as the `cmds` of one product `/commit_many`, and each
    /// command takes its own result, with the reply's `meta`, as the answer its `/commit` would have got.
    #[test]
    fn a_batch_carries_each_body_unchanged_and_answers_each_its_own_result() {
        let bodies =
            [br#"{"rid":"01A","cmd":{"issue":{"t":"\u00e9"}}}"#.to_vec(), br#"{"rid":"01B","cmd":{}}"#.to_vec()];
        let many = many_body(&bodies);
        assert_eq!(many, br#"{"cmds":[{"rid":"01A","cmd":{"issue":{"t":"\u00e9"}}},{"rid":"01B","cmd":{}}]}"#);
        let v: Value = serde_json::from_slice(&many).unwrap();
        for (i, b) in bodies.iter().enumerate() {
            assert_eq!(v["cmds"][i], serde_json::from_slice::<Value>(b).unwrap());
        }
        let meta = json!({ "term": 7, "leader": 2 });
        let reply = json!({ "results": [{ "done": { "ok": 1 } }, { "admitted": { "seq": 9 } }], "meta": meta });
        let rs = split(Some((200, reply)), 2).unwrap();
        assert_eq!(rs[0], Some((200, json!({ "done": { "ok": 1 }, "meta": meta }))));
        assert_eq!(rs[1], Some((200, json!({ "admitted": { "seq": 9 }, "meta": meta }))));
    }

    /// A batch-wide answer goes to every command as its `/commit` would have got it (a shed, a stale or gated error),
    /// no answer leaves each to its own receipt, and anything `split` cannot read goes one `/commit` a command, never a
    /// result to the wrong command.
    #[test]
    fn a_batch_answer_is_shared_left_to_each_receipt_or_sent_again_one_by_one() {
        let shed = json!({ "busy": true, "overloaded": { "retryAfterMs": 250 }, "meta": {} });
        assert_eq!(split(Some((200, shed.clone())), 3), Some(vec![Some((200, shed)); 3]));
        let gated = json!({ "error": { "gated": { "restore": "closed" } } });
        assert_eq!(split(Some((200, gated.clone())), 2), Some(vec![Some((200, gated)); 2]));
        assert_eq!(split(None, 2), Some(vec![None, None]));
        let two = json!({ "results": [{ "done": {} }, { "done": {} }] });
        assert_eq!(split(Some((503, two)), 2), None, "an error status, whatever its body");
        assert_eq!(split(Some((200, Value::Null)), 2), None, "a body that is not JSON");
        assert_eq!(split(Some((200, json!({ "results": [{ "done": {} }] }))), 2), None, "fewer results than commands");
        assert_eq!(split(Some((200, json!({ "other": 1 }))), 2), None);
    }

    /// A restore's re-apply and a large body each go as their own `/commit`; a plain command, even one whose text
    /// names `restore`, shares a batch.
    #[test]
    fn a_restore_or_a_large_body_never_shares_a_batch() {
        assert!(batchable(br#"{"rid":"01A","cmd":{"issue":{"body":"\"restore\": later"}}}"#));
        assert!(!batchable(br#"{"rid":"01A","cmd":{},"restore":{"k":0}}"#));
        let big =
            format!(r#"{{"rid":"01A","cmd":{{"push":"{}"}}}}"#, "a".repeat(graftyard_raft::admit::INLINE_MAX_HOT));
        assert!(!batchable(big.as_bytes()));
    }

    /// `/outcomes` carries the tickets oldest first, and its answer gives each ticket the `/outcome` answer at its
    /// own position, never another's. Anything else, including a leader built before the route (404), a short list
    /// or no answer, sends those tickets one `/outcome` each.
    #[test]
    fn an_outcomes_answer_is_each_tickets_own_or_read_one_by_one() {
        let ts = [ticket(9, 3), ticket(9, 4), ticket(9, 6)];
        assert_eq!(
            outcomes_body(&ts),
            json!({ "tickets": [
                { "term": 9, "boot": "7", "seq": 3 }, { "term": 9, "boot": "7", "seq": 4 }, { "term": 9, "boot": "7", "seq": 6 }
            ] })
        );
        let pending = json!({ "pending": { "term": 9, "boot": "7", "seq": 4 } });
        let r = json!({ "results": [{ "done": { "ok": 3 } }, pending.clone(), { "done": { "ok": 6 } }] });
        let rs = outcomes_split(Some((200, r)), 3).unwrap();
        let reads = ts.iter().zip(rs).map(|(t, r)| Read::of(r, t.term)).collect::<Vec<_>>();
        assert_eq!(
            reads,
            [Read::Done(json!({ "done": { "ok": 3 } })), Read::Pending, Read::Done(json!({ "done": { "ok": 6 } }))]
        );
        assert_eq!(outcomes_split(Some((404, json!("not found"))), 3), None, "a leader built before the route");
        assert_eq!(outcomes_split(None, 3), None);
        assert_eq!(outcomes_split(Some((200, json!({ "results": [pending] }))), 3), None, "fewer results than tickets");
        assert_eq!(outcomes_split(Some((200, json!({ "busy": true }))), 3), None);
    }

    fn ticket(term: u64, seq: u64) -> Ticket {
        Ticket { term, boot: "7".into(), seq }
    }

    /// The held wait is always on the newest unresolved ticket. An older ticket still pending after the newer answered
    /// stays waiting and counts as early; it is never answered unread, and the next held wait covers it.
    #[test]
    fn an_older_ticket_still_pending_stays_waiting_and_is_counted() {
        let mut w = Waits::default();
        for seq in [3, 5, 4] {
            assert!(w.add(ticket(9, seq)));
        }
        assert_eq!(w.newest().map(|t| t.seq), Some(5));
        assert_eq!(w.older(5).iter().map(|t| t.seq).collect::<Vec<_>>(), [3, 4]);
        let done = |seq: u64| Read::Done(json!({ "done": { "ok": seq } }));
        w.record(5, &done(5), false);
        w.record(3, &done(3), true);
        w.record(4, &Read::Pending, true);
        assert_eq!((w.read, w.early), (2, 1));
        assert_eq!(w.newest().map(|t| t.seq), Some(4), "the pending older ticket is the next held wait");
        assert!(w.add(ticket(9, 8)));
        assert_eq!(w.newest().map(|t| t.seq), Some(8));
        w.record(8, &done(8), false);
        w.record(4, &done(4), true);
        assert_eq!(w.newest(), None);
        assert_eq!(w.early, 1);
    }

    /// A ticket of another leadership is never held with this one's, and a read that names another term or
    /// `NotLeader` resolves nothing here: the command goes back to its own path under its request id.
    #[test]
    fn a_term_change_never_resolves_a_command_through_the_shared_wait() {
        let mut w = Waits::default();
        assert!(w.add(ticket(9, 3)));
        assert!(!w.add(ticket(10, 1)), "a later term's ticket");
        assert!(!w.add(Ticket { term: 9, boot: "8".into(), seq: 4 }), "a restarted leader's ticket");
        let pending = |term: u64| Some((200, json!({ "pending": { "term": term, "boot": "7", "seq": 3 } })));
        assert_eq!(Read::of(pending(9), 9), Read::Pending);
        assert_eq!(Read::of(pending(10), 9), Read::Own);
        let nl = json!({ "done": { "notLeader": { "leader": 2 } } });
        assert_eq!(Read::of(Some((200, nl)), 9), Read::Own);
        let nl = json!({ "error": { "notLeader": { "leader": null } } });
        assert_eq!(Read::of(Some((200, nl)), 9), Read::Own);
        assert_eq!(Read::of(None, 9), Read::Own);
        assert_eq!(Read::of(Some((503, json!({ "done": {} }))), 9), Read::Own);
        let done = json!({ "done": { "ok": { "index": 4 } }, "meta": { "term": 9 } });
        assert_eq!(Read::of(Some((200, done.clone())), 9), Read::Done(done));
        let err = json!({ "error": { "stale": { "until": 1 } } });
        assert_eq!(Read::of(Some((200, err.clone())), 9), Read::Done(err));
        w.record(3, &Read::Own, false);
        assert!(w.add(ticket(10, 1)), "an empty waiter takes the next leadership");
    }

    /// The request carries the edge's body and first send as they were, so the front sends the leader the same bytes.
    #[test]
    fn a_front_request_carries_the_bodies_unchanged() {
        let chain = ChainId::Repo(graftyard_types::RepoId(graftyard_types::DbId(65536)));
        let record = PlacementRecord {
            name: graftyard_types::PlacementName::Tri,
            home: SiteId(0),
            sites: [SiteId(0), SiteId(1), SiteId(2)].into_iter().collect(),
            generation: 1,
            moving_from: None,
            at: graftyard_types::Timestamp(0),
        };
        let body = br#"{"rid":"01J","cmd":{"issue":{"x":"\u00e9 \"q\""}}}"#;
        let hooks = Hooks { first: Some(b"{\"rid\":\"01J\"}"), ..Hooks::default() };
        let v = request_body(chain, &record, 5, SiteId(2), body, &hooks);
        assert_eq!(v["body"].as_str().map(str::as_bytes), Some(&body[..]));
        assert_eq!(v["first"], json!("{\"rid\":\"01J\"}"));
        assert_eq!(v["site"], json!(2));
        assert_eq!(serde_json::from_value::<ChainId>(v["chain"].clone()).ok(), Some(chain));
        assert_eq!(serde_json::from_value::<PlacementRecord>(v["record"].clone()).ok(), Some(record));
    }
}
