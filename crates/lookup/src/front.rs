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
//!   rendered and nothing else. It stores nothing, decides nothing and renders nothing (phase 1 of
//!   `tests/m7/results/f334-front-plan.md`: one call to the leader per command; batching is phase 2).
//!
//! The front marks its member calls with `CLIENT_CALL`, so the leader's `inbound-bound` still counts and sheds them.

use std::time::Duration;

use graftyard_types::{ChainId, PlacementRecord, SiteId};
use serde_json::{Value, json};
use worker::*;

use crate::{Bindings, Hooks, cached_leader, commit_hedged, within};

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

/// The front's own commit of one command (`/front/commit`): `commit_hedged` from this isolate with the client's
/// colo and the edge's first send, answered as `answer_body` gives it. A request this front cannot read answers
/// `noFront`, so the edge sends it direct.
pub async fn front_commit(b: &Bindings<'_>, req: &Value) -> Value {
    let chain = req.get("chain").cloned().and_then(|c| serde_json::from_value::<ChainId>(c).ok());
    let record = req.get("record").cloned().and_then(|r| serde_json::from_value::<PlacementRecord>(r).ok());
    let (Some(chain), Some(record), Some(body)) = (chain, record, req.get("body").and_then(Value::as_str)) else {
        return json!({ NO_FRONT: true });
    };
    let colo = req.get("colo").and_then(Value::as_u64).and_then(|c| u32::try_from(c).ok()).unwrap_or(0);
    let (first, lookup) = (req.get("first").and_then(Value::as_str), req.get("lookup").and_then(Value::as_str));
    let hooks = Hooks { first: first.map(str::as_bytes), lookup: lookup.map(str::as_bytes), ..Hooks::default() };
    answer_body(&commit_hedged(b, chain, &record, body.as_bytes(), colo, 60_000, hooks).await)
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
