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

/// The front's request: the chain, its record, the client's colo, and the `/commit` body, first send and lookup body as
/// the edge would send them (`Hooks`).
pub fn request_body(chain: ChainId, record: &PlacementRecord, colo: u32, body: &[u8], hooks: &Hooks<'_>) -> Value {
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    json!({
        "chain": chain, "record": record, "colo": colo, "body": text(body),
        "first": hooks.first.map(text), "lookup": hooks.lookup.map(text),
    })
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
        let req = request_body(chain, record, colo, body, &hooks);
        if let FrontAnswer::Done(r) = call_front(b, front_site(chain, record), chain, &req).await {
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
    static AUDIT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Test installs: log every repository commit's body and result with the path it took (`frontCommit` lines), so the
/// front bed can ask the leader for each request's outcome afterwards and compare the client's bytes. An edge turns it
/// on with `FRONT_AUDIT=1`.
#[cfg(feature = "test-faults")]
pub fn set_audit(on: bool) {
    AUDIT.with(|a| a.set(on));
}

#[cfg(feature = "test-faults")]
fn audit(via: &str, chain: ChainId, body: &[u8], r: &std::result::Result<Value, std::result::Result<Value, String>>) {
    if AUDIT.with(|a| a.get()) {
        let line = json!({ "frontCommit": { "via": via, "chain": chain, "body": String::from_utf8_lossy(body), "r": answer_body(r) } });
        console_log!("{line}");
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
}

impl Batch {
    pub fn new(env: Env, sites: SiteTable, window: Duration) -> Rc<Batch> {
        Rc::new(Batch { env, sites, window, open: RefCell::default() })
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
/// this front cannot read answers `noFront`, so the edge sends it direct.
pub async fn front_commit(b: &Bindings<'_>, req: &Value, batch: &Rc<Batch>) -> Value {
    let chain = req.get("chain").cloned().and_then(|c| serde_json::from_value::<ChainId>(c).ok());
    let record = req.get("record").cloned().and_then(|r| serde_json::from_value::<PlacementRecord>(r).ok());
    let (Some(chain), Some(record), Some(body)) = (chain, record, req.get("body").and_then(Value::as_str)) else {
        return json!({ NO_FRONT: true });
    };
    let colo = req.get("colo").and_then(Value::as_u64).and_then(|c| u32::try_from(c).ok()).unwrap_or(0);
    let (first, lookup) = (req.get("first").and_then(Value::as_str), req.get("lookup").and_then(Value::as_str));
    let hooks = Hooks { first: first.map(str::as_bytes), lookup: lookup.map(str::as_bytes), ..Hooks::default() };
    let r = commit_hedged_via(b, chain, &record, body.as_bytes(), colo, 60_000, hooks, Some(batch)).await;
    answer_body(&r)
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
        let v = request_body(chain, &record, 5, body, &hooks);
        assert_eq!(v["body"].as_str().map(str::as_bytes), Some(&body[..]));
        assert_eq!(v["first"], json!("{\"rid\":\"01J\"}"));
        assert_eq!(serde_json::from_value::<ChainId>(v["chain"].clone()).ok(), Some(chain));
        assert_eq!(serde_json::from_value::<PlacementRecord>(v["record"].clone()).ok(), Some(record));
    }
}
