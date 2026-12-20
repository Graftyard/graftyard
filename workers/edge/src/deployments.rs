//! M7-WP14's deployments, piece 2, on the edge (`tests/m7/results/m7-wp14-deployments-design.md`, "Piece 2"): GHES
//! 3.22's deployment and deployment status routes, rendered by `graftyard_api::deployments`.
//!
//! - `GET /repos/{o}/{r}/deployments` (filters `sha`, `ref`, `task`, `environment`; newest first, paged with `link`),
//!   `GET .../deployments/{id}`, `GET .../deployments/{id}/statuses` (newest first, paged) and
//!   `GET .../statuses/{status_id}`: read access, from the read's metadata tier.
//! - `POST .../deployments`, `POST .../deployments/{id}/statuses` and `DELETE .../deployments/{id}`: push access, which
//!   `decide` checks; the edge only parses the body. `auto_merge` is not built and is ignored (F328): a client that
//!   relies on GHES's default merge gets 201 where GHES would merge the default branch in or answer 409.
//!
//! Until `FormatsEnable` enabled 32.63, every route falls through to the reply it had before.

use graftyard_api::hosted::What;
use graftyard_git::deployments::{self as deps, DeploymentState, NewDeployment, NewStatus, REPO_FORMAT_DEPLOYMENTS};
use graftyard_git::issue_ops::IssueOp;
use graftyard_identity::Principal;
use graftyard_identity::sealed::EnvName;
use graftyard_types::DbId;
use graftyard_wire::{Page, Reply};
use serde_json::Value;
use worker::*;

use crate::Ctx;
use crate::api::{Read, commit_issue};

fn invalid(m: &str, doc: &str) -> Reply {
    Reply::json(422, graftyard_wire::validation_error(m, doc, &[]))
}

fn param(query: &str, k: &str) -> Option<String> {
    query.split('&').filter_map(|kv| kv.split_once('=')).find(|(a, _)| *a == k).map(|(_, v)| crate::ui::decode(v))
}

/// The routes under `/repos/{o}/{r}/deployments`, or `None` for another tail or before 32.63.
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
    let ours = matches!(
        (&method, tail),
        (Method::Get | Method::Post, ["deployments"])
            | (Method::Get | Method::Delete, ["deployments", _])
            | (Method::Get | Method::Post, ["deployments", _, "statuses"])
            | (Method::Get, ["deployments", _, "statuses", _])
    );
    if !ours || !c.cfg.enabled.contains(&REPO_FORMAT_DEPLOYMENTS) {
        return Ok(None);
    }
    let id = match tail.get(1).map(|s| s.parse::<i64>()) {
        Some(Ok(i)) => Some(DbId(i)),
        Some(Err(_)) => return Ok(Some(Reply::not_found())),
        None => None,
    };
    // Every account a page names: creators, which the repository's own rows may not hold.
    let mut dir = rd.dir.clone();
    let creators: std::collections::BTreeSet<_> = match (&method, id) {
        (Method::Get, None) => deps::deployments(&rd.meta).iter().map(|d| d.creator).collect(),
        (Method::Get, Some(i)) => deps::deployment(&rd.meta, i)
            .map(|d| d.creator)
            .into_iter()
            .chain(deps::statuses(&rd.meta, i).iter().map(|s| s.creator))
            .collect(),
        _ => Default::default(),
    };
    let named: std::collections::BTreeSet<_> =
        creators.into_iter().filter(|a| !dir.logins.contains_key(&a.0.0)).take(100).collect();
    if !named.is_empty() {
        dir.logins.extend(crate::api::account_logins(c, &named, usize::MAX).await);
        crate::api::with_purged(c, &mut dir);
    }
    let view = graftyard_api::view::Repo { host, at: rd.at.clone(), core: &rd.core, meta: &rd.meta, dir: &dir };
    let api = host.api();
    let r = match (method, tail, id) {
        (Method::Get, ["deployments"], _) => {
            let page = Page::parse(query);
            let f = |k| param(query, k);
            let (sha, r#ref, task, env) = (f("sha"), f("ref"), f("task"), f("environment"));
            let all: Vec<_> = deps::deployments(&rd.meta)
                .into_iter()
                .filter(|d| sha.as_ref().is_none_or(|s| d.sha.hex() == *s))
                .filter(|d| r#ref.as_ref().is_none_or(|s| *d.r#ref == **s))
                .filter(|d| task.as_ref().is_none_or(|s| *d.task == **s))
                .filter(|d| env.as_ref().is_none_or(|s| *d.environment.0 == **s))
                .collect();
            let more = all.len() > page.end();
            let items: Vec<Value> = all
                .iter()
                .skip(page.skip())
                .take(page.per_page)
                .map(|d| graftyard_api::deployments::deployment(&view, d))
                .collect();
            let q: Vec<(&str, &str)> =
                query.split('&').filter_map(|kv| kv.split_once('=')).filter(|(_, v)| !v.is_empty()).collect();
            let link = graftyard_wire::link(&api, rd.at.id.0.0, "/deployments", &q, page, more, None);
            let reply = Reply::json(200, Value::Array(items));
            match link {
                Some(l) => reply.with("link", l),
                None => reply,
            }
        }
        (Method::Get, ["deployments", _], Some(i)) => match deps::deployment(&rd.meta, i) {
            Some(d) => Reply::json(200, graftyard_api::deployments::deployment(&view, &d)),
            None => Reply::not_found(),
        },
        (Method::Get, ["deployments", _, "statuses"], Some(i)) => {
            if deps::deployment(&rd.meta, i).is_none() {
                return Ok(Some(Reply::not_found()));
            }
            let page = Page::parse(query);
            let all = deps::statuses(&rd.meta, i);
            let more = all.len() > page.end();
            let items: Vec<Value> = all
                .iter()
                .skip(page.skip())
                .take(page.per_page)
                .map(|s| graftyard_api::deployments::status(&view, s))
                .collect();
            let path = format!("/deployments/{}/statuses", i.0);
            let link = graftyard_wire::link(&api, rd.at.id.0.0, &path, &[], page, more, None);
            let reply = Reply::json(200, Value::Array(items));
            match link {
                Some(l) => reply.with("link", l),
                None => reply,
            }
        }
        (Method::Get, ["deployments", _, "statuses", s], Some(i)) => {
            match s.parse::<i64>().ok().and_then(|s| deps::status(&rd.meta, i, DbId(s))) {
                Some(st) => Reply::json(200, graftyard_api::deployments::status(&view, &st)),
                None => Reply::not_found(),
            }
        }
        (m, _, id) => {
            let Some(who) = who else { return Ok(Some(Reply::error(401, "Requires authentication", "rest"))) };
            let body: Value = if m == Method::Delete {
                Value::Null
            } else {
                serde_json::from_slice(&req.bytes().await?).unwrap_or(Value::Null)
            };
            match (m, id) {
                (Method::Post, None) => match new_deployment(&body) {
                    Ok(d) => {
                        commit_issue(c, rd, who, IssueOp::CreateDeployment(Box::new(d)), What::DeploymentCreated)
                            .await?
                    }
                    Err(m) => invalid(m, graftyard_api::deployments::DOC),
                },
                (Method::Post, Some(i)) => match new_status(&body, i) {
                    Ok(s) => {
                        let what = What::DeploymentStatusCreated { deployment: i.0 };
                        commit_issue(c, rd, who, IssueOp::CreateDeploymentStatus(Box::new(s)), what).await?
                    }
                    Err(m) => invalid(m, graftyard_api::deployments::STATUS_DOC),
                },
                (Method::Delete, Some(i)) => {
                    commit_issue(c, rd, who, IssueOp::DeleteDeployment { id: i }, What::DeploymentDeleted).await?
                }
                _ => Reply::not_found(),
            }
        }
    };
    Ok(Some(r))
}

fn text<'a>(body: &'a Value, k: &str) -> Result<Option<&'a str>, &'static str> {
    match body.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(_) => Err("Invalid request.\n\nA string field has another type."),
    }
}

fn flag(body: &Value, k: &str) -> Result<Option<bool>, &'static str> {
    match body.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err("Invalid request.\n\nA boolean field has another type."),
    }
}

/// `POST .../deployments`'s body: `ref` is required; `task` defaults to `deploy`, `environment` to `production`,
/// `payload` to `{}`; `required_contexts` absent checks every context, `[]` none [doc: GHES 3.22, "Create a
/// deployment"]. `auto_merge` is read for its type only (F328).
fn new_deployment(body: &Value) -> Result<NewDeployment, &'static str> {
    if !body.is_object() {
        return Err("Invalid request.\n\nFor 'links/0/schema', nil is not an object.");
    }
    let r#ref = text(body, "ref")?.filter(|r| !r.is_empty()).ok_or("Invalid request.\n\n\"ref\" wasn't supplied.")?;
    flag(body, "auto_merge")?;
    let required_contexts = match body.get("required_contexts") {
        None | Some(Value::Null) => None,
        Some(Value::Array(a)) => Some(
            a.iter()
                .map(|v| v.as_str().map(Box::from).ok_or("Invalid request.\n\nrequired_contexts holds strings."))
                .collect::<Result<Vec<_>, _>>()?,
        ),
        Some(_) => return Err("Invalid request.\n\nrequired_contexts is an array."),
    };
    let payload = match body.get("payload") {
        None | Some(Value::Null) => "{}".to_owned(),
        Some(Value::String(s)) => serde_json::to_string(s).unwrap_or_default(),
        Some(v @ Value::Object(_)) => v.to_string(),
        Some(_) => return Err("Invalid request.\n\npayload is an object or a string."),
    };
    Ok(NewDeployment {
        r#ref: r#ref.into(),
        task: text(body, "task")?.unwrap_or("deploy").into(),
        environment: EnvName(text(body, "environment")?.unwrap_or("production").into()),
        description: text(body, "description")?.map(Box::from),
        payload: payload.into(),
        transient: flag(body, "transient_environment")?.unwrap_or(false),
        production: flag(body, "production_environment")?,
        required_contexts,
    })
}

/// `POST .../deployments/{id}/statuses`'s body: `state` is required; `log_url` falls back to `target_url`;
/// `auto_inactive` defaults to true [doc: GHES 3.22, "Create a deployment status"].
fn new_status(body: &Value, deployment: DbId) -> Result<NewStatus, &'static str> {
    if !body.is_object() {
        return Err("Invalid request.\n\nFor 'links/0/schema', nil is not an object.");
    }
    let state = text(body, "state")?
        .and_then(DeploymentState::parse)
        .ok_or("Invalid request.\n\n\"state\" wasn't supplied or is not a deployment state.")?;
    let log_url = text(body, "log_url")?.or(text(body, "target_url")?).unwrap_or("");
    Ok(NewStatus {
        deployment,
        state,
        log_url: log_url.into(),
        environment_url: text(body, "environment_url")?.unwrap_or("").into(),
        description: text(body, "description")?.unwrap_or("").into(),
        environment: text(body, "environment")?.map(|e| EnvName(e.into())),
        auto_inactive: flag(body, "auto_inactive")?.unwrap_or(true),
    })
}
