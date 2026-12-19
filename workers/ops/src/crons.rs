//! `graft-ops`'s Cloudflare API and Analytics Engine jobs (`build/BUILD-PLAN.md`, M7-WP12; `design/DESIGN.md`, Stack,
//! Cron Triggers: "In `graft-ops`, every job that calls the Cloudflare API"). The Cron Trigger runs them; no request
//! path does (`crate::jobs` says which run when).
//!
//! - **Pager**, every minute (`decisions/DECISIONS.md`, "`pager-from-ae`"): reads the `PAGES_DATASET` Analytics Engine
//!   dataset with the read token, sends each page not yet sent to the `PAGER_DEST` destination
//!   (`graftyard_release::pager::Dest`), and writes a `sent` marker point for it through `PAGES`. Before it sends, it
//!   claims each page's id in the pager ledger (`ledger`), which every isolate shares and which reads back at once, so
//!   a page whose marker is not queryable yet is not sent again by the next run (F296). A run whose read and every send
//!   succeeded calls the destination's heartbeat, so a pager that cannot read or send goes silent and the operator's
//!   own tool alerts on the missing heartbeat. A failed send is retried next run and logs a `PAGE graft-ops pager` line
//!   without a point, so a dead destination does not feed the pager pages about itself.
//! - **Account vCPU alarm**, every minute, on the install's `graft-ops` only (`design/DESIGN.md`, Failure modes, git
//!   caches, bad-config: "alarm at 70% of account vCPU"): `GET /accounts/{id}/containers/usage` with the read token
//!   [doc: https://developers.cloudflare.com/api/resources/containers/methods/usage/, "Get current live resource usage
//!   and maximum limits for your account. Usage includes active and assigned instances"], paged when `usage.vcpus` is
//!   at or past `VCPU_ALARM_PCT` percent of `maximum.vcpus` (`crate::vcpu_alarm`). The ratio is computed from those two,
//!   not read from `utilization.vcpus`, which a live call answered as 0 with 0.25 of 15,000 vCPUs in use [measured:
//!   2026-12-03]; usage lagged a start by under a minute in one observation. The page repeats at most once an hour
//!   (`status::REPEAT_MS`), claimed in the ledger. A failed read pages every run, which is how a read token without the
//!   permission shows itself [unverified: the docs name no permission for the call].
//! - **The pager ledger** (`decisions/DECISIONS.md`, "`pager-ledger`"): `graftyard_release::pager::apply`'s rows in the
//!   registry object `pager` of the first non-spare site that answers, in id order, over the `REGISTRY_<n>` binding the
//!   executor already uses. A `graft-ops` that binds no site, the agents account's, or one no site answers, applies the
//!   call to its isolate's own copy instead, so it pages per isolate as before and never loses a page to the ledger.
//! - **Vault and `graft-runners` status**, every minute (`decisions/DECISIONS.md`, "`status-pull`"): each Worker's
//!   token-gated `GET /status` (`VAULT_STATUS_URL` with Secrets Store `VAULT_STATUS_TOKEN`, `RUNNERS_STATUS_URL` with
//!   `RUNNERS_STATUS_TOKEN`), judged by `graftyard_release::status`: a read that fails, a status gone stale, the
//!   vault's feed lag, a failed vault pass, a vCPU stop, and each new total of missed copies or undecodable rows page
//!   through `PAGES`; a lasting cause repeats once an hour, claimed in the same ledger (F393). Inert for a Worker whose
//!   URL is unset.
//! - **Bucket location check**, daily: each non-spare site's bucket's `location`, read with the read token, against its
//!   site's region (`crate::location_mismatch`). A mismatch or a failed read pages and changes nothing.
//! - **`place_learners`**, daily: each group's peak read rate per region from the edge's `TRAFFIC_DATASET` points
//!   (`graftyard_release::traffic`), and for every group at or past `LEARNER_AT` its leader's `/learners` with that
//!   load, at most `LEARNER_CALLS` groups a day, busiest first. The leader changes nothing when the learners' regions
//!   already match. Learners are not removed when a group's reads fall (OPEN-QUESTIONS R74).

use std::cell::RefCell;
use std::collections::BTreeMap;

use graftyard_lookup::{Bindings, now_ms, view, within};
use graftyard_release::pager::{self, Dest, LedgerCall, PAGES_BINDING, Page};
use graftyard_release::{SecretName, status, traffic};
use graftyard_types::{LEARNER_AT, SiteId, SiteTable};
use serde_json::{Value, json};
use worker::*;

use crate::exec::{Api, secret, slot_value, var};

/// One outbound call's limit: the SQL read, a send, the heartbeat, a bucket read [guess].
const CALL_MS: u64 = 10_000;
/// Groups the daily run asks to place learners, busiest first [guess: each is one leader lookup and a config change].
const LEARNER_CALLS: usize = 50;

thread_local! {
    /// The ledger's rows as this isolate alone keeps them, for a `graft-ops` no site's registry answers (`ledger`).
    static LOCAL: RefCell<BTreeMap<String, u64>> = const { RefCell::new(BTreeMap::new()) };
}

/// Applies `call` to the pager ledger and answers, per claim, whether it was granted: in the registry object `pager`
/// of the first non-spare site in `GRAFTYARD_SITES` that answers, or in this isolate's own copy when none does.
pub(crate) async fn ledger(env: &Env, call: &LedgerCall) -> Vec<bool> {
    if let Ok(sites) =
        var(env, "GRAFTYARD_SITES").and_then(|s| serde_json::from_str::<SiteTable>(&s).map_err(|e| e.to_string()))
    {
        let b = Bindings { env, sites: &sites };
        let mut ids: Vec<_> = sites.0.iter().filter(|s| !s.spare).map(|s| s.id).collect();
        ids.sort();
        for id in ids {
            match ledger_at(&b, id, call).await {
                Ok(granted) if granted.len() == call.claim.len() => return granted,
                Ok(_) => console_error!("graft-ops pager ledger: site {}: a short answer", id.0),
                Err(e) => console_error!("graft-ops pager ledger: site {}: {e}", id.0),
            }
        }
    }
    LOCAL.with(|l| pager::apply(&mut l.borrow_mut(), call))
}

async fn ledger_at(b: &Bindings<'_>, site: SiteId, call: &LedgerCall) -> std::result::Result<Vec<bool>, String> {
    let stub = b.registry(site, pager::LEDGER_OBJECT).map_err(|e| e.to_string())?;
    let mut init = RequestInit::new();
    init.with_method(Method::Post).with_body(Some(serde_json::to_string(call).map_err(|e| e.to_string())?.into()));
    let req = Request::new_with_init("https://registry/pager", &init).map_err(|e| e.to_string())?;
    let call = async {
        let mut r = stub.fetch_with_request(req).await.map_err(|e| e.to_string())?;
        match r.status_code() {
            200 => r.json::<Vec<bool>>().await.map_err(|e| e.to_string()),
            s => Err(format!("HTTP {s}")),
        }
    };
    within(std::time::Duration::from_millis(CALL_MS), call).await.unwrap_or_else(|| Err("no answer".into()))
}

/// Whether a cause under `key` pages now, claiming it in the ledger for `repeat_ms` (`None`: a page that goes once).
pub(crate) async fn cause_due(env: &Env, key: &str, now: u64, repeat_ms: Option<u64>) -> bool {
    ledger(env, &pager::causes([(key, repeat_ms)], now)).await == [true]
}

fn opt_var(env: &Env, name: &str) -> Option<String> {
    env.var(name).ok().map(|v| v.to_string()).filter(|v| !v.is_empty())
}

/// The read token of the slot this script's `Release` view names, or slot 0 without a view (the agents account's
/// `graft-ops`, whose `READ_TOKEN` is unslotted).
async fn read_api(env: &Env) -> std::result::Result<Api, String> {
    let slot = view::with(|r| r.fold.slot(SecretName::ReadToken));
    Ok(Api {
        account: var(env, "CF_ACCOUNT")?,
        token: slot_value(env, SecretName::ReadToken, slot).await?,
        scripts: BTreeMap::new(),
    })
}

async fn sql(api: &Api, query: String) -> std::result::Result<Value, String> {
    let call = api.call(&api.token, Method::Post, "/analytics_engine/sql", Some(query.into()), false);
    within(std::time::Duration::from_millis(CALL_MS), call)
        .await
        .unwrap_or_else(|| Err("the SQL API did not answer".into()))
}

async fn send(method: Method, url: &str, body: Option<&Value>) -> std::result::Result<(), String> {
    let h = Headers::new();
    let mut init = RequestInit::new();
    init.with_method(method);
    if let Some(b) = body {
        h.set("content-type", "application/json").map_err(|e| e.to_string())?;
        init.with_body(Some(b.to_string().into()));
    }
    init.with_headers(h);
    let req = Request::new_with_init(url, &init).map_err(|e| e.to_string())?;
    let call = async { Fetch::Request(req).send().await.map_err(|e| e.to_string()) };
    let r = within(std::time::Duration::from_millis(CALL_MS), call).await.ok_or("no answer")??;
    match r.status_code() {
        200..=299 => Ok(()),
        s => Err(format!("HTTP {s}")),
    }
}

/// One pager run. Silent and inert while `PAGER_DEST` or `PAGES_DATASET` is unset (no `graftyard alerts init` yet).
pub async fn pager(env: &Env) {
    let Ok(text) = secret(env, "PAGER_DEST").await else { return };
    let Some(dataset) = opt_var(env, "PAGES_DATASET") else { return };
    let dest = match Dest::parse(&text) {
        Ok(d) => d,
        Err(e) => return console_error!("PAGE graft-ops pager: PAGER_DEST: {e}"),
    };
    let install = opt_var(env, "GRAFTYARD_INSTALL").unwrap_or_default();
    let now = now_ms();
    let read = async {
        let api = read_api(env).await?;
        sql(&api, pager::query(&dataset, now / 1000)?).await
    };
    let rows = match read.await {
        Ok(v) => pager::parse(&v),
        Err(e) => return console_error!("PAGE graft-ops pager: reading {dataset}: {e}"),
    };
    let due = pager::due(rows);
    let granted = if due.is_empty() { Vec::new() } else { ledger(env, &pager::sending(&due, now)).await };
    let (mut sent, mut failed) = (Vec::new(), Vec::new());
    for (p, _) in due.iter().zip(granted).filter(|(_, g)| *g) {
        let (url, body) = dest.send(&install, p);
        match send(Method::Post, &url, Some(&body)).await {
            Ok(()) => {
                mark_sent(env, p);
                sent.push(p.id.as_str());
                console_log!("graft-ops pager: sent {} ({})", p.id, p.source);
            }
            Err(e) => {
                failed.push(p.id.as_str());
                console_error!("PAGE graft-ops pager: page {} not sent, retried next run: {e}", p.id);
            }
        }
    }
    if !sent.is_empty() || !failed.is_empty() {
        ledger(env, &pager::sent(&sent, &failed, now_ms())).await;
    }
    if failed.is_empty()
        && let Some(h) = &dest.heartbeat
        && let Err(e) = send(Method::Get, h, None).await
    {
        console_error!("graft-ops pager: heartbeat: {e}");
    }
}

fn mark_sent(env: &Env, p: &Page) {
    let Ok(ds) = env.analytics_engine(PAGES_BINDING) else { return };
    let point = AnalyticsEngineDataPointBuilder::new()
        .indexes([pager::SENT])
        .blobs([p.id.as_str(), ""])
        .doubles([now_ms() as f64])
        .build();
    if let Err(e) = ds.write_data_point(&point) {
        console_error!("graft-ops pager: sent marker for {}: {e}", p.id);
    }
}

/// One account vCPU alarm run (`crate::vcpu_alarm`), on the install's `graft-ops` only.
pub async fn vcpu(env: &Env) {
    let read = async {
        let api = read_api(env).await?;
        let call = api.call(&api.token, Method::Get, "/containers/usage", None, false);
        let v =
            within(std::time::Duration::from_millis(CALL_MS), call).await.unwrap_or_else(|| Err("no answer".into()))?;
        let r = &v["result"];
        let seen = format!("{} of {}", r["usage"]["vcpus"], r["maximum"]["vcpus"]);
        crate::vcpu_alarm(r).map(|alarm| (alarm, seen))
    };
    match read.await {
        Err(e) => {
            graftyard_lookup::page(env, "graft-ops", &format!("PAGE graft-ops vcpu: reading /containers/usage: {e}"))
        }
        Ok((Some(text), _)) => {
            if cause_due(env, "vcpu", now_ms(), Some(status::REPEAT_MS)).await {
                graftyard_lookup::page(env, "graft-ops", &format!("PAGE graft-ops vcpu: {text}"));
            } else {
                console_log!("graft-ops vcpu: {text}; paged within the hour");
            }
        }
        Ok((None, seen)) => console_log!("graft-ops vcpu: {seen}"),
    }
}

/// `GET <base>/status` with the bearer token in Secrets Store `binding`, as `T`.
async fn read_status<T: serde::de::DeserializeOwned>(
    env: &Env,
    base: &str,
    binding: &str,
) -> std::result::Result<T, String> {
    let token = secret(env, binding).await?;
    let h = Headers::new();
    h.set(status::AUTHORIZATION, &format!("Bearer {token}")).map_err(|e| e.to_string())?;
    let mut init = RequestInit::new();
    init.with_headers(h);
    let url = format!("{}/status", base.trim_end_matches('/'));
    let req = Request::new_with_init(&url, &init).map_err(|e| e.to_string())?;
    let call = async {
        let mut r = Fetch::Request(req).send().await.map_err(|e| e.to_string())?;
        match r.status_code() {
            200 => r.json::<T>().await.map_err(|e| format!("not a status: {e}")),
            s => Err(format!("HTTP {s}")),
        }
    };
    within(std::time::Duration::from_millis(CALL_MS), call).await.unwrap_or_else(|| Err("no answer".into()))
}

/// One status run: the vault's and `graft-runners`' pages, each Worker only while its URL is set.
pub async fn status(env: &Env) {
    let now = now_ms();
    let mut alarms = Vec::new();
    if let Some(base) = opt_var(env, "VAULT_STATUS_URL") {
        alarms.extend(status::vault_alarms(read_status(env, &base, "VAULT_STATUS_TOKEN").await, now));
    }
    if let Some(base) = opt_var(env, "RUNNERS_STATUS_URL") {
        alarms.extend(status::runners_alarms(read_status(env, &base, "RUNNERS_STATUS_TOKEN").await, now));
    }
    for a in alarms {
        if cause_due(env, &a.key, now, a.repeat_ms()).await {
            graftyard_lookup::page(env, "graft-ops", &a.line);
        } else {
            console_log!("graft-ops status: {}; paged before", a.line);
        }
    }
}

/// The daily jobs, on the install's `graft-ops` only (it binds the members and the read token).
pub async fn daily(env: &Env) {
    let sites: SiteTable = match var(env, "GRAFTYARD_SITES")
        .and_then(|s| serde_json::from_str(&s).map_err(|e| e.to_string()))
    {
        Ok(s) => s,
        Err(e) => {
            return graftyard_lookup::page(env, "graft-ops", &format!("PAGE graft-ops daily: GRAFTYARD_SITES: {e}"));
        }
    };
    let api = match read_api(env).await {
        Ok(a) => a,
        Err(e) => return graftyard_lookup::page(env, "graft-ops", &format!("PAGE graft-ops daily: read token: {e}")),
    };
    locations(env, &api, &sites).await;
    learners(env, &api, &sites).await;
}

async fn locations(env: &Env, api: &Api, sites: &SiteTable) {
    let mut wrong = Vec::new();
    for s in sites.0.iter().filter(|s| !s.spare) {
        let path = format!("/r2/buckets/{}", s.bucket);
        let call = api.call(&api.token, Method::Get, &path, None, false);
        let got =
            within(std::time::Duration::from_millis(CALL_MS), call).await.unwrap_or_else(|| Err("no answer".into()));
        match got.map(|v| v["result"]["location"].as_str().map(str::to_owned)) {
            Ok(Some(at)) => match crate::location_mismatch(s.id.0, &s.bucket, s.region, &at) {
                Some(m) => wrong.push(m),
                None => console_log!("graft-ops bucket location: site {} {} in {at}", s.id.0, s.bucket),
            },
            Ok(None) => wrong.push(format!("site {}'s bucket {} answered no location", s.id.0, s.bucket)),
            Err(e) => wrong.push(format!("site {}'s bucket {} not read: {e}", s.id.0, s.bucket)),
        }
    }
    if !wrong.is_empty() {
        graftyard_lookup::page(env, "graft-ops", &format!("PAGE graft-ops bucket location: {}", wrong.join("; ")));
    }
}

async fn learners(env: &Env, api: &Api, sites: &SiteTable) {
    let Some(dataset) = opt_var(env, "TRAFFIC_DATASET") else {
        return console_log!("graft-ops place_learners: no TRAFFIC_DATASET");
    };
    let loads = match traffic::learners_query(&dataset, now_ms() / 1000) {
        Ok(q) => match sql(api, q).await {
            Ok(v) => traffic::loads(&v),
            Err(e) => {
                return graftyard_lookup::page(
                    env,
                    "graft-ops",
                    &format!("PAGE graft-ops place_learners: reading {dataset}: {e}"),
                );
            }
        },
        Err(e) => return console_error!("graft-ops place_learners: {e}"),
    };
    let total = |l: &graftyard_types::GroupLoad| l.reads.iter().map(|(_, r)| u64::from(*r)).sum::<u64>();
    let mut over: Vec<_> = loads.into_iter().filter(|(_, l)| total(l) >= u64::from(LEARNER_AT)).collect();
    over.sort_by_key(|(_, l)| std::cmp::Reverse(total(l)));
    let b = Bindings { env, sites };
    let mut failed = Vec::new();
    for (chain, load) in over.into_iter().take(LEARNER_CALLS) {
        let Some(record) = graftyard_lookup::registry_record(&b, chain).await else {
            failed.push(format!("{chain}: no registry row"));
            continue;
        };
        let body = json!({ "load": load }).to_string();
        match graftyard_lookup::call_opt(&b, chain, &record, "/learners", body.as_bytes()).await {
            Ok(Some((v, ..))) if v.get("error").is_none() => {
                console_log!("graft-ops place_learners: {chain} {} req/s: {}", total(&load), v["regions"]);
            }
            Ok(Some((v, ..))) => failed.push(format!("{chain}: {}", v["error"])),
            Ok(None) => failed.push(format!("{chain}: no member answered")),
            Err(e) => failed.push(format!("{chain}: {e}")),
        }
    }
    if !failed.is_empty() {
        let line = format!("PAGE graft-ops place_learners: {} groups not placed: {}", failed.len(), failed.join("; "));
        graftyard_lookup::page(env, "graft-ops", &line);
    }
}
