//! `GroupFront` (`design/DESIGN.md`, Shape, the write path, `group-front`; `graftyard_lookup::front`): one object per
//! repository group per site, named `front:<chain>`, in the site's own `<site>-front` script, beside and never inside
//! the site script, so a group's client calls wait in this isolate and not in the leader's.
//!
//! - **`POST /front/commit`.** One command from an edge (`graftyard_lookup::front::request_body`): the front runs
//!   `commit_hedged` for it and answers the result (`front::front_commit`). It reaches members through its
//!   `MEMBER_<n>` and `REGISTRY_<n>` bindings, as the edge does, and marks each call as a client's (`CLIENT_CALL`).
//! - **`POST /front/abort`**, test installs only: the object resets (`ctx.abort()`), as a lost isolate does, and every
//!   call it held fails, so the edge sends each command again direct (P1's reset every 30 s).
//!
//! It stores nothing: a new object is the same front.

use graftyard_lookup::{Bindings, front};
use graftyard_types::SiteTable;
use serde_json::Value;
use worker::*;

#[durable_object(fetch)]
pub struct GroupFront {
    #[cfg_attr(not(feature = "test-faults"), allow(dead_code))]
    state: State,
    env: Env,
    sites: SiteTable,
}

impl DurableObject for GroupFront {
    fn new(state: State, env: Env) -> Self {
        graftyard_lookup::abort::install();
        graftyard_lookup::set_client();
        let sites = env.var("GRAFTYARD_SITES").ok().and_then(|v| serde_json::from_str(&v.to_string()).ok());
        GroupFront { state, env, sites: sites.unwrap_or_default() }
    }

    async fn fetch(&self, mut req: Request) -> Result<Response> {
        match (req.method(), req.path().as_str()) {
            (Method::Post, "/front/commit") => {
                let body: Value = req.json().await?;
                if let Some(c) = body.get("colo").and_then(Value::as_u64).and_then(|c| u32::try_from(c).ok()) {
                    graftyard_lookup::set_colo(c);
                }
                let b = Bindings { env: &self.env, sites: &self.sites };
                Response::from_json(&front::front_commit(&b, &body).await)
            }
            #[cfg(feature = "test-faults")]
            (Method::Post, "/front/abort") => {
                abort(&self.state, "graftyard group front abort");
                Response::from_json(&serde_json::json!({ "aborted": true }))
            }
            _ => Response::error("not found", 404),
        }
    }
}

/// `ctx.abort()` on the next turn, so the answer above leaves first (the site's `host::abort`).
#[cfg(feature = "test-faults")]
fn abort(state: &State, why: &str) {
    use worker::wasm_bindgen::{JsCast, JsValue};
    let raw: &JsValue = state.as_raw().as_ref();
    let global = js_sys::global();
    let get = |o: &JsValue, k: &str| {
        js_sys::Reflect::get(o, &k.into()).ok().and_then(|f| f.dyn_into::<js_sys::Function>().ok())
    };
    if let (Some(abort), Some(timer)) = (get(raw, "abort"), get(&global, "setTimeout")) {
        let _ = timer.call2(&global, &abort.bind1(raw, &why.into()), &0.into());
    }
}

/// The script's own fetch: nothing but its class is served, except on a test install `POST /front/abort?chain=C`,
/// which resets chain C's front on every site this script binds (`GROUPFRONT` and any `GROUPFRONT_<n>`), the front
/// bed's reset every 30 s (`tests/frontbed/run.sh`).
#[event(fetch)]
async fn fetch(req: Request, env: Env, _ctx: Context) -> Result<Response> {
    #[cfg(feature = "test-faults")]
    if req.method() == Method::Post && req.path() == "/front/abort" {
        let chain =
            req.url()?.query_pairs().find(|(k, _)| k == "chain").map(|(_, v)| v.into_owned()).unwrap_or_default();
        let mut reset = 0;
        let names = std::iter::once("GROUPFRONT".to_string()).chain((0..8).map(|n| format!("GROUPFRONT_{n}")));
        for ns in names.filter_map(|n| env.durable_object(&n).ok()) {
            let stub = ns.get_by_name(&format!("front:{chain}"))?;
            let r = Request::new_with_init("https://front/front/abort", RequestInit::new().with_method(Method::Post))?;
            if stub.fetch_with_request(r).await.is_ok_and(|r| r.status_code() == 200) {
                reset += 1;
            }
        }
        return Response::from_json(&serde_json::json!({ "reset": reset }));
    }
    let _ = (req, env);
    Response::error("not found", 404)
}
