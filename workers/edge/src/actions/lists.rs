//! F415: the GHES 3.22 `rest:actions` lists and settings reads the Actions pages, `gh run list`, `gh workflow list`
//! and `gh workflow run` call, from rows the shard and the owner's `Authz` already keep (`decisions/DECISIONS.md`,
//! "`actions-lists`"). No new row and no format:
//!
//! - `GET workflows` and `workflows/{id}`: the files under `.github/workflows` on the default branch's tip (the git
//!   cache's `tree` and `blob`), then any file only the repository's runs name, as `deleted`. A workflow's id is
//!   `graftyard_actions::rest::workflow_id`, a hash of the repository and the path, and `{id}` may be the file name.
//! - `GET runs` and `workflows/{id}/runs`: the shard's `repoRuns` (its newest 200 runs), with GHES's filters and pages.
//! - `POST workflows/{id}/dispatches`: the admin route's dispatch (`super::dispatch`) for a writer, 204, or 200 with the
//!   run's ids when `return_run_details` is true. A second dispatch at the same repository index answers 409: the run
//!   key is (chain, index, path), and nothing else moves the index [inference: a dispatch needs no new row].
//! - `GET runners` (repository admin): the shard's runners of the repository; `GET caches`,
//!   `cache/usage` and `cache/usage-policy` (read access): its committed cache entries and `CACHE_REPO_MAX`.
//! - `GET permissions`, `permissions/selected-actions`, `/workflow`, `/fork-pr-contributor-approval` and
//!   `/artifact-and-log-retention` (repository admin): the settings Graftyard runs with, which no row changes: Actions
//!   on for every action, read-only job tokens (`graftyard_actions::token::default_permissions`), fork pull requests'
//!   runs without approval (`agent-ci` holds only agents' runs), and retention at `RETENTION_DAYS_MAX`.
//! - `GET organization-secrets` and `organization-variables` (repository admin): the owner's org rows that reach the
//!   repository (`SecretScope::reaches`), as a job of it reads them.

use graftyard_actions::actions_shard;
use graftyard_actions::rest::{self as ar, ListedRun, RunFilter};
use graftyard_identity::{Actor, Principal, RepoPermission};
use graftyard_types::{AccountId, ChainId};
use graftyard_wire::Reply;
use serde_json::{Value, json};
use worker::*;

use super::shard_read;
use crate::Ctx;
use crate::api::{Read, unavailable};

const DOC: &str = "rest/actions";

/// The tails this module serves, so `repo_route` reads nothing for another.
fn ours(method: &Method, tail: &[&str]) -> bool {
    matches!(
        (method, tail),
        (Method::Get, ["actions", "workflows"] | ["actions", "workflows", _] | ["actions", "workflows", _, "runs"])
            | (Method::Post, ["actions", "workflows", _, "dispatches"])
            | (Method::Get, ["actions", "runs"])
            | (Method::Get, ["actions", "runners"])
            | (Method::Get, ["actions", "caches"] | ["actions", "cache", "usage" | "usage-policy"])
            | (Method::Get, ["actions", "permissions"])
            | (
                Method::Get,
                [
                    "actions",
                    "permissions",
                    "selected-actions" | "workflow" | "fork-pr-contributor-approval" | "artifact-and-log-retention"
                ]
            )
            | (Method::Get, ["actions", "organization-secrets" | "organization-variables"])
    )
}

pub async fn repo_route(
    c: &Ctx<'_>,
    req: &mut Request,
    rd: &Read,
    who: Option<&Principal>,
    tail: &[&str],
    query: &str,
    host: &graftyard_wire::Host,
) -> Result<Option<Reply>> {
    let method = req.method();
    if !ours(&method, tail) {
        return Ok(None);
    }
    let access = graftyard_git::issue_ops::Access { repo: rd.repo.id, owner: rd.repo.owner, core: &rd.core };
    let folds: Vec<&dyn graftyard_identity::AuthzRead> =
        rd.dir.authz.iter().map(|a| a as &dyn graftyard_identity::AuthzRead).collect();
    let perm = who.and_then(|w| graftyard_identity::permission(w, &folds, &access));
    // Repository admin for runners, the settings and the org rows, as GHES's settings pages; write for a dispatch.
    let admin_only = matches!(tail, ["actions", "runners", ..] | ["actions", "permissions", ..])
        || matches!(tail, ["actions", "organization-secrets" | "organization-variables"]);
    if admin_only && perm != Some(RepoPermission::Admin) {
        return Ok(Some(match who {
            None => Reply::error(401, "Requires authentication", DOC),
            Some(_) => Reply::not_found(),
        }));
    }
    let view = rd.view(host);
    let repository = graftyard_api::activity::minimal_repository(&view);
    let full_name = format!("{}/{}", rd.at.owner, rd.at.name);
    let (web, api) = (host.web(), host.api());
    let x = ar::Ctx { web: &web, api: &api, full_name: &full_name, repository: &repository };
    let chain = ChainId::Actions(rd.repo.owner, actions_shard(rd.repo.id));
    let page = graftyard_wire::Page::parse(query);
    let now = graftyard_wire::time::iso(crate::now());
    Ok(Some(match (&method, tail) {
        (Method::Get, ["actions", "workflows"]) => match workflows(c, rd, &x, chain, &now).await {
            Ok(all) => paged(&api, rd, "/actions/workflows", &[], page, all, "workflows"),
            Err(r) => r,
        },
        (Method::Get, ["actions", "workflows", w]) => match workflows(c, rd, &x, chain, &now).await {
            Ok(all) => match find(rd, &all, w) {
                Some(v) => Reply::json(200, v.clone()),
                None => Reply::not_found(),
            },
            Err(r) => r,
        },
        (Method::Get, ["actions", "runs"]) => runs(c, rd, &x, chain, query, None, "/actions/runs", &now, host).await,
        (Method::Get, ["actions", "workflows", w, "runs"]) => {
            let id = match w.parse::<i64>() {
                Ok(id) => id,
                Err(_) => ar::workflow_id(rd.repo.id, &path_of(w)),
            };
            let path = format!("/actions/workflows/{w}/runs");
            runs(c, rd, &x, chain, query, Some(id), &path, &now, host).await
        }
        (Method::Post, ["actions", "workflows", w, "dispatches"]) => {
            let b: Value = serde_json::from_slice(&req.bytes().await?).unwrap_or(Value::Null);
            dispatch(c, rd, &x, chain, who, perm, w, b, &now).await?
        }
        (Method::Get, ["actions", "runners"]) => match runners(c, rd, chain).await {
            Ok(all) => paged(&api, rd, "/actions/runners", &[], page, all, "runners"),
            Err(r) => r,
        },
        (Method::Get, ["actions", "caches" | "cache", ..]) => caches(c, rd, chain, tail, query, &api).await,
        (Method::Get, ["actions", "permissions"]) => Reply::json(
            200,
            json!({ "enabled": true, "allowed_actions": "all", "sha_pinning_required": false,
                "selected_actions_url": format!("{api}/repos/{full_name}/actions/permissions/selected-actions") }),
        ),
        (Method::Get, ["actions", "permissions", "selected-actions"]) => {
            Reply::json(200, json!({ "github_owned_allowed": true, "verified_allowed": true, "patterns_allowed": [] }))
        }
        (Method::Get, ["actions", "permissions", "workflow"]) => Reply::json(
            200,
            json!({ "default_workflow_permissions": "read", "can_approve_pull_request_reviews": false }),
        ),
        (Method::Get, ["actions", "permissions", "fork-pr-contributor-approval"]) => {
            Reply::json(200, json!({ "approval_policy": "first_time_contributors_new_to_github" }))
        }
        (Method::Get, ["actions", "permissions", "artifact-and-log-retention"]) => {
            let days = graftyard_actions::artifacts::RETENTION_DAYS_MAX;
            Reply::json(200, json!({ "days": days, "maximum_allowed_days": days }))
        }
        (Method::Get, ["actions", kind @ ("organization-secrets" | "organization-variables")]) => {
            org_rows(rd, &api, page, kind == &"organization-secrets")
        }
        _ => Reply::not_found(),
    }))
}

/// A bare file name is under `.github/workflows/`, as GHES takes `{workflow_id}`.
fn path_of(w: &str) -> String {
    let w = crate::ui::decode(w);
    if w.contains('/') { w } else { format!(".github/workflows/{w}") }
}

fn find<'a>(rd: &Read, all: &'a [Value], w: &str) -> Option<&'a Value> {
    let id = w.parse::<i64>().unwrap_or_else(|_| ar::workflow_id(rd.repo.id, &path_of(w)));
    all.iter().find(|v| v["id"].as_i64() == Some(id))
}

/// One page of `all` under `key`, with `total_count` and GHES's `link`.
fn paged(
    api: &str,
    rd: &Read,
    path: &str,
    q: &[(&str, &str)],
    page: graftyard_wire::Page,
    all: Vec<Value>,
    key: &str,
) -> Reply {
    let total = all.len();
    let more = total > page.end();
    let items: Vec<Value> = all.into_iter().skip(page.skip()).take(page.per_page).collect();
    let last = total.div_ceil(page.per_page).max(1);
    let reply = Reply::json(200, json!({ "total_count": total, key: items }));
    match graftyard_wire::link(api, rd.repo.id.0.0, path, q, page, more, Some(last)) {
        Some(l) => reply.with("link", l),
        None => reply,
    }
}

/// The repository's runs, newest first, as the shard's `repoRuns` lists them, or the 503 a failed read answers. A member
/// built before F415 lists no `run`, so its runs are left out.
async fn listed(c: &Ctx<'_>, rd: &Read, chain: ChainId) -> std::result::Result<Vec<ListedRun>, Reply> {
    let v = shard_read(c, chain, json!({ "repoRuns": rd.repo.id.0.0 })).await.map_err(|e| unavailable(&e))?;
    Ok(v["runs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| serde_json::from_value::<ListedRun>(r.clone()).ok())
        .filter(|r| r.run.repo == rd.repo.id)
        .collect())
}

/// Every workflow: the files on the default branch's tip, then the files only runs name, by path.
async fn workflows(
    c: &Ctx<'_>,
    rd: &Read,
    x: &ar::Ctx<'_>,
    chain: ChainId,
    now: &str,
) -> std::result::Result<Vec<Value>, Reply> {
    let host = graftyard_wire::Host::new(&c.cfg.host, false).map_err(|e| unavailable(&format!("{e:?}")))?;
    let view = rd.view(&host);
    let mut out = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    if let Some((_, sha)) = graftyard_api::contents::at(&view, "") {
        let q = [("commit", sha.hex()), ("path", ".github/workflows".to_owned())];
        let entries = match crate::ui::shard_json(c, rd, "tree", &q).await {
            Ok(t) => t["entries"].as_array().cloned().unwrap_or_default(),
            Err(r) if r.status == 404 => Vec::new(),
            Err(r) => return Err(r),
        };
        let files: Vec<(String, String)> = entries
            .iter()
            .filter(|e| e["type"] == "file")
            .filter_map(|e| {
                Some((e["path"].as_str()?.to_owned(), e["commit"]["date"].as_str().unwrap_or(now).to_owned()))
            })
            .filter(|(p, _)| p.ends_with(".yml") || p.ends_with(".yaml"))
            .collect();
        let blobs = files.iter().map(|(p, _)| {
            let q = [("commit", sha.hex()), ("path", p.clone())];
            async move { crate::ui::shard_json(c, rd, "blob", &q).await.ok() }
        });
        let texts = futures_util::future::join_all(blobs).await;
        for ((path, at), text) in files.iter().zip(texts) {
            let src = text.and_then(|t| t["text"].as_str().map(str::to_owned)).unwrap_or_default();
            let name = ar::workflow_name(path, &src);
            out.push(ar::workflow(x, rd.repo.id, path, &name, true, &at_second(at)));
            seen.insert(path.clone());
        }
    }
    for r in listed(c, rd, chain).await? {
        let path = r.run.workflow.to_string();
        // A `dynamic` run (Pages, Dependabot) names no file under `.github/workflows`; GHES lists those too.
        if seen.insert(path.clone()) {
            let at = r.created().map_or_else(|| now.to_owned(), graftyard_wire::time::iso);
            out.push(ar::workflow(x, rd.repo.id, &path, &path, false, &at));
        }
    }
    Ok(out)
}

/// The git cache's ISO date with its offset, as GHES's UTC `Z` to the second.
fn at_second(s: &str) -> String {
    graftyard_wire::time::parse_iso(s).map_or_else(|| s.to_owned(), graftyard_wire::time::iso)
}

#[allow(clippy::too_many_arguments)]
async fn runs(
    c: &Ctx<'_>,
    rd: &Read,
    x: &ar::Ctx<'_>,
    chain: ChainId,
    query: &str,
    workflow: Option<i64>,
    path: &str,
    now: &str,
    host: &graftyard_wire::Host,
) -> Reply {
    let all = match listed(c, rd, chain).await {
        Ok(r) => r,
        Err(r) => return r,
    };
    let f = RunFilter { workflow, ..RunFilter::parse(query) };
    let kept: Vec<&ListedRun> = all.iter().filter(|r| f.keeps(r)).collect();
    let page = graftyard_wire::Page::parse(query);
    let total = kept.len();
    let more = total > page.end();
    let shown: Vec<&ListedRun> = kept.into_iter().skip(page.skip()).take(page.per_page).collect();
    let runs: Vec<Value> = shown
        .iter()
        .map(|r| {
            let actor =
                r.actor.as_ref().map(|(id, login)| graftyard_api::wire::account_json(host, *id, login, false, false));
            ar::listed_run(x, r, actor.as_ref(), now)
        })
        .collect();
    let q: Vec<(&str, &str)> = query
        .split('&')
        .filter_map(|kv| kv.split_once('='))
        .filter(|(k, _)| matches!(*k, "actor" | "branch" | "event" | "status" | "head_sha" | "created"))
        .collect();
    let last = total.div_ceil(page.per_page).max(1);
    let reply = Reply::json(200, json!({ "total_count": total, "workflow_runs": runs }));
    match graftyard_wire::link(&host.api(), rd.repo.id.0.0, path, &q, page, more, Some(last)) {
        Some(l) => reply.with("link", l),
        None => reply,
    }
}

/// GHES's dispatch for a writer: the workflow by id or file on the default branch, then `super::dispatch` at `ref`.
#[allow(clippy::too_many_arguments)]
async fn dispatch(
    c: &Ctx<'_>,
    rd: &Read,
    x: &ar::Ctx<'_>,
    chain: ChainId,
    who: Option<&Principal>,
    perm: Option<RepoPermission>,
    w: &str,
    b: Value,
    now: &str,
) -> Result<Reply> {
    let Some(who) = who else { return Ok(Reply::error(401, "Requires authentication", DOC)) };
    let Actor::User(user) = who.actor else {
        return Ok(Reply::error(403, "Resource not accessible by integration", DOC));
    };
    if perm < Some(RepoPermission::Write) {
        return Ok(Reply::not_found());
    }
    let Some(r) = b["ref"].as_str().map(|r| r.strip_prefix("refs/heads/").unwrap_or(r).to_owned()) else {
        return Ok(Reply::error(422, "Invalid request.\n\n\"ref\" wasn't supplied.", DOC));
    };
    let all = match workflows(c, rd, x, chain, now).await {
        Ok(a) => a,
        Err(r) => return Ok(r),
    };
    let Some(path) = find(rd, &all, w).filter(|v| v["state"] == "active").and_then(|v| v["path"].as_str()) else {
        return Ok(Reply::not_found());
    };
    let mut body = json!({ "workflow": path, "ref": r, "ghes": true });
    let a: AccountId = user.0;
    if let Some(l) = crate::api::account_logins(c, &std::iter::once(a).collect(), 1).await.remove(&a.0.0) {
        body["actor"] = json!([a.0.0, l]);
    }
    let reply = super::dispatch(c, rd, chain, &body).await?;
    if reply.status == 409 {
        return Ok(Reply::error(
            409,
            "This workflow was already dispatched at this repository state; push or retry after the next write.",
            DOC,
        ));
    }
    if !(200..300).contains(&reply.status) {
        return Ok(reply);
    }
    if b["return_run_details"].as_bool() != Some(true) {
        return Ok(Reply::empty(204));
    }
    let graftyard_wire::Body::Json(v) = &reply.body else { return Ok(Reply::empty(204)) };
    let Some(id) = v["run"].as_i64() else { return Ok(Reply::empty(204)) };
    Ok(Reply::json(
        200,
        json!({ "workflow_run_id": id, "run_url": format!("{}/repos/{}/actions/runs/{id}", x.api, x.full_name),
            "html_url": format!("{}/{}/actions/runs/{id}", x.web, x.full_name) }),
    ))
}

/// The repository's runners as GHES's `runner`: each label `read-only`, as a JIT runner's labels are fixed at
/// registration [inference: no route edits labels], and `os` from its labels.
async fn runners(c: &Ctx<'_>, rd: &Read, chain: ChainId) -> std::result::Result<Vec<Value>, Reply> {
    let v = shard_read(c, chain, json!({ "repoRunners": rd.repo.id.0.0 })).await.map_err(|e| unavailable(&e))?;
    let Some(rows) = v["repoRunners"].as_array() else {
        return Err(unavailable("the shard's members do not list runners yet (F415)"));
    };
    Ok(rows
        .iter()
        .map(|r| {
            let labels: Vec<&str> = r["labels"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            let os = ["linux", "macos", "windows"]
                .into_iter()
                .find(|o| labels.iter().any(|l| l.eq_ignore_ascii_case(o)))
                .unwrap_or("linux");
            let id = r["id"].as_i64().unwrap_or_default();
            json!({
                "id": id,
                "runner_group_id": 1,
                "name": r["name"],
                "os": os,
                "status": if r["online"] == true { "online" } else { "offline" },
                "busy": r["busy"] == true,
                "ephemeral": r["ephemeral"],
                "version": r["version"],
                "labels": labels.iter().enumerate().map(|(i, l)| json!({ "id": i + 1, "name": l, "type": "read-only" }))
                    .collect::<Vec<_>>(),
            })
        })
        .collect())
}

async fn caches(c: &Ctx<'_>, rd: &Read, chain: ChainId, tail: &[&str], query: &str, api: &str) -> Reply {
    if tail == ["actions", "cache", "usage-policy"] {
        return Reply::json(
            200,
            json!({ "repo_cache_size_limit_in_gb": graftyard_actions::cache::CACHE_REPO_MAX >> 30 }),
        );
    }
    let v = match shard_read(c, chain, json!({ "repoCacheList": rd.repo.id.0.0 })).await {
        Ok(v) => v,
        Err(e) => return unavailable(&e),
    };
    let Some(rows) = v["repoCacheList"].as_array() else {
        return unavailable("the shard's members do not list caches yet (F415)");
    };
    let ts = |k: &str, r: &Value| graftyard_wire::time::iso(graftyard_types::Timestamp(r[k].as_u64().unwrap_or(0)));
    let mut all: Vec<&Value> = rows.iter().collect();
    if tail == ["actions", "cache", "usage"] {
        let size: u64 = all.iter().filter_map(|r| r["size"].as_u64()).sum();
        return Reply::json(
            200,
            json!({ "full_name": format!("{}/{}", rd.at.owner, rd.at.name), "active_caches_size_in_bytes": size,
                "active_caches_count": all.len() }),
        );
    }
    let param = |k: &str| {
        query.split('&').filter_map(|kv| kv.split_once('=')).find(|(a, _)| *a == k).map(|(_, v)| crate::ui::decode(v))
    };
    if let Some(r) = param("ref") {
        all.retain(|e| e["ref"].as_str() == Some(r.as_str()));
    }
    if let Some(k) = param("key") {
        all.retain(|e| e["key"].as_str().is_some_and(|x| x.starts_with(k.as_str())));
    }
    let sort = param("sort").unwrap_or_else(|| "last_accessed_at".into());
    let field = match sort.as_str() {
        "created_at" => "created",
        "size_in_bytes" => "size",
        _ => "last_used",
    };
    all.sort_by_key(|e| e[field].as_u64().unwrap_or(0));
    if param("direction").as_deref() != Some("asc") {
        all.reverse();
    }
    let items: Vec<Value> = all
        .iter()
        .map(|e| {
            json!({ "id": e["id"], "ref": e["ref"], "key": e["key"], "version": e["version"],
                "last_accessed_at": ts("last_used", e), "created_at": ts("created", e), "size_in_bytes": e["size"] })
        })
        .collect();
    paged(api, rd, "/actions/caches", &[], graftyard_wire::Page::parse(query), items, "actions_caches")
}

/// The owner's org secrets or variables that reach this repository (`SecretScope::reaches`), as its jobs read them.
fn org_rows(rd: &Read, api: &str, page: graftyard_wire::Page, secrets: bool) -> Reply {
    let Some(a) = rd.dir.authz.as_ref() else {
        return unavailable("the owner's Authz chain did not answer; retry");
    };
    let private = graftyard_git::tiers::get_rec::<graftyard_git::issues::RepoSettings>(&rd.core, "settings", &[])
        .is_none_or(|s| s.visibility != graftyard_identity::Visibility::Public);
    let iso = graftyard_wire::time::iso;
    let rows = a.actions();
    let all: Vec<Value> = if secrets {
        rows.secrets
            .iter()
            .filter(|(_, (s, _))| s.reaches(None, rd.repo.id, private, None))
            .map(
                |(n, (_, r))| json!({ "name": n.as_str(), "created_at": iso(r.updated), "updated_at": iso(r.updated) }),
            )
            .collect()
    } else {
        rows.variables
            .iter()
            .filter(|(_, (s, _))| s.reaches(None, rd.repo.id, private, None))
            .map(|(n, (_, r))| {
                json!({ "name": n.as_str(), "value": &*r.value, "created_at": iso(r.updated), "updated_at": iso(r.updated) })
            })
            .collect()
    };
    let (path, key) = if secrets {
        ("/actions/organization-secrets", "secrets")
    } else {
        ("/actions/organization-variables", "variables")
    };
    paged(api, rd, path, &[], page, all, key)
}
