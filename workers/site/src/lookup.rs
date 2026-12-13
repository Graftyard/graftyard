//! The group lookup rule on the site side: a member that calls another group (a dependency read, an id-block lease,
//! the bootstrap check of an owner's record) finds it the way an edge does, with `graftyard_lookup` over this
//! script's `MEMBER_<n>` and `REGISTRY_<n>` bindings.

use graftyard_lookup::Bindings;
pub use graftyard_lookup::Step;
use graftyard_lookup::Target;
use graftyard_types::{ChainId, PlacementRecord};
use serde_json::Value;
use worker::Env;

use crate::SiteEnv;

pub async fn call(
    env: &Env,
    chain: ChainId,
    record: &PlacementRecord,
    path: &str,
    body: &Value,
) -> Result<(Value, Step), String> {
    let site = SiteEnv::read(env).map_err(|e| e.to_string())?;
    graftyard_lookup::call(&Bindings { env, sites: &site.sites }, chain, record, path, body).await
}

/// A dependency read, hedged after its chain's delay (`graftyard_lookup::call_hedged`, `dep-hedge-adaptive`).
pub async fn call_hedged(
    env: &Env,
    chain: ChainId,
    record: &PlacementRecord,
    path: &str,
    body: &Value,
) -> (Result<(Value, Step), String>, graftyard_lookup::Hedged) {
    match SiteEnv::read(env) {
        Ok(site) => {
            graftyard_lookup::call_hedged(&Bindings { env, sites: &site.sites }, chain, record, path, body).await
        }
        Err(e) => (Err(e.to_string()), graftyard_lookup::Hedged::First),
    }
}

/// `read-many`: one `/read_many` of `group`'s chains to its first chain's leader, which reads its own and relays the
/// rest on its site; each chain's answer if the coordinator relayed one this isolate keeps
/// (`graftyard_lookup::read_many_split`), else `None`, and the caller reads that chain itself.
pub async fn read_many(env: &Env, group: &[(ChainId, Target)], q: &Value) -> Vec<Option<Value>> {
    let Ok(site) = SiteEnv::read(env) else { return vec![None; group.len()] };
    let b = Bindings { env, sites: &site.sites };
    let body = graftyard_lookup::read_many_body(q, group).to_string();
    let to = &group[0].1;
    let r = graftyard_lookup::post_within(
        &b,
        to.site,
        &to.do_name,
        "/read_many",
        body.as_bytes(),
        graftyard_lookup::READ_MANY_WAIT,
    )
    .await;
    graftyard_lookup::read_many_split(group, r, crate::now_ms())
}

/// `read-many`'s coordinator half: `/read` of `q` relayed to `do_name` on this site, waited RELAY_WAIT, as
/// `{"status", "body"}`, or `null` with no answer.
pub async fn relay_read(env: &Env, do_name: &str, q: &Value) -> Value {
    let Ok(site) = SiteEnv::read(env) else { return Value::Null };
    let b = Bindings { env, sites: &site.sites };
    let body = serde_json::json!({ "q": q }).to_string();
    match graftyard_lookup::post_within(&b, site.id, do_name, "/read", body.as_bytes(), graftyard_lookup::RELAY_WAIT)
        .await
    {
        Some((status, body)) => serde_json::json!({ "status": status, "body": body }),
        None => Value::Null,
    }
}

pub async fn commit(env: &Env, chain: ChainId, record: &PlacementRecord, cmd: Value) -> Result<Value, String> {
    let site = SiteEnv::read(env).map_err(|e| e.to_string())?;
    graftyard_lookup::commit(&Bindings { env, sites: &site.sites }, chain, record, cmd).await
}
