//! M7-WP14's deployments on the edge (BF-86; `tests/m7/results/m7-wp14-deployments-design.md`): GHES 3.22's
//! environment routes and a run's deployment reviews, rendered by `graftyard_api::environments`.
//!
//! - `GET /repos/{o}/{r}/environments` and `GET /environments/{name}`: read access. The list holds each `environment`
//!   row and each `env:` scope with a secret or variable and no row.
//! - `PUT` and `DELETE /environments/{name}`: admin, as `decide` checks again. A `PUT` with a branch policy is 422
//!   (`decisions/OPEN-QUESTIONS.md`). After a `DELETE` commits, `EnvDeleted` goes to the repository's Actions shard,
//!   which fails the jobs still gated on it; a lost call leaves them to the 30-day expiry.
//! - `GET` and `POST /actions/runs/{id}/pending_deployments`, `GET /actions/runs/{id}/approvals`: read access. The
//!   `POST` matches the caller to each environment's reviewers in the run's snapshot: the user, a team the owner's
//!   `Authz` lists them in, or an admin's bypass. It checks the caller's current read access first, since GHES needs
//!   reviewers to have it. `ReviewDeployments` names the match (`via`), which `decide` checks against the snapshot.
//!
//! Until `FormatsEnable` enabled both 32.61 and 0x15.16, every route falls through to the reply it had before.

use graftyard_actions::shard::{ACTIONS_FORMAT_ENVIRONMENTS, DeploymentReview, EnvGate, JobRow, WorkflowRun};
use graftyard_actions::{JobState, actions_shard, runsvc};
use graftyard_api::hosted::What;
use graftyard_git::environments::{self as envs, EnvReviewer, REPO_FORMAT_ENVIRONMENTS};
use graftyard_git::issue_ops::IssueOp;
use graftyard_identity::sealed::EnvName;
use graftyard_identity::{AuthzRead as _, Principal, RepoPermission};
use graftyard_types::{AccountId, ChainId, DbId};
use graftyard_wire::Reply;
use serde_json::{Value, json};
use worker::*;

use crate::Ctx;
use crate::api::{Read, commit_issue, unavailable};

const DOC_DELETE: &str = "rest/deployments/environments#delete-an-environment";
const DOC_REVIEW: &str = "rest/actions/workflow-runs#review-pending-deployments-for-a-workflow-run";

/// Whether this edge serves the routes: both formats enabled.
fn on(c: &Ctx<'_>) -> bool {
    c.cfg.enabled.contains(&REPO_FORMAT_ENVIRONMENTS) && c.cfg.enabled.contains(&ACTIONS_FORMAT_ENVIRONMENTS)
}

fn host(c: &Ctx<'_>) -> Result<graftyard_wire::Host> {
    graftyard_wire::Host::new(&c.cfg.host, false).map_err(|e| Error::RustError(format!("{e:?}")))
}

/// `/repos/{o}/{r}/environments[/{name}]` and the run review routes, or `None` for another tail.
pub async fn repo_route(
    c: &Ctx<'_>,
    req: &mut Request,
    rd: &Read,
    who: Option<&Principal>,
    tail: &[&str],
) -> Result<Option<Reply>> {
    let method = req.method();
    let ours = matches!(
        (&method, tail),
        (Method::Get, ["environments"])
            | (Method::Get | Method::Put | Method::Delete, ["environments", _])
            | (Method::Get | Method::Post, ["actions", "runs", _, "pending_deployments"])
            | (Method::Get, ["actions", "runs", _, "approvals"])
    );
    if !ours || !on(c) {
        return Ok(None);
    }
    // `rd` exists only for a caller the read gate let read the repository.
    let perm = who.and_then(|w| crate::collab::permission(rd, w.actor.user()?.0));
    let h = host(c)?;
    let view = rd.view(&h);
    let r = match (method, tail) {
        (Method::Get, ["environments"]) => {
            let mut all: Vec<(String, Value)> = envs::environments(&rd.core)
                .iter()
                .map(|(n, rec)| {
                    (n.0.to_lowercase(), graftyard_api::environments::environment(&view, rd.dir.authz.as_ref(), n, rec))
                })
                .collect();
            for (n, at) in bare_scopes(rd) {
                if !all.iter().any(|(k, _)| *k == n.0.to_lowercase()) {
                    all.push((n.0.to_lowercase(), graftyard_api::environments::bare(&view, &n, at)));
                }
            }
            all.sort_by(|a, b| a.0.cmp(&b.0));
            let list: Vec<Value> = all.into_iter().map(|(_, v)| v).collect();
            Reply::json(200, json!({ "total_count": list.len(), "environments": list }))
        }
        (Method::Get, ["environments", n]) => {
            let name = EnvName(crate::ui::decode(n).into());
            match envs::environment(&rd.core, &name) {
                Some(rec) => Reply::json(
                    200,
                    graftyard_api::environments::environment(&view, rd.dir.authz.as_ref(), &name, &rec),
                ),
                None => match bare_scopes(rd).into_iter().find(|(x, _)| *x == name) {
                    Some((x, at)) => Reply::json(200, graftyard_api::environments::bare(&view, &x, at)),
                    None => Reply::not_found(),
                },
            }
        }
        (m @ (Method::Put | Method::Delete), ["environments", n]) => {
            let Some(who) = who else { return Ok(Some(Reply::error(401, "Requires authentication", "rest"))) };
            if perm != Some(RepoPermission::Admin) {
                return Ok(Some(Reply::not_found()));
            }
            let name = EnvName(crate::ui::decode(n).into());
            if m == Method::Delete {
                let op = IssueOp::DeleteEnvironment { name: name.clone() };
                let reply = crate::api::commit_deleted(c, rd, who, op, DOC_DELETE).await?;
                if reply.status == 204 {
                    env_deleted(c, rd, &name).await;
                }
                reply
            } else {
                let body: Value = serde_json::from_slice(&req.bytes().await?).unwrap_or(Value::Null);
                let old = envs::environment(&rd.core, &name).map(|r| r.rules);
                match graftyard_api::environments::put_rules(&body, old.as_ref()) {
                    Ok(rules) => {
                        let what = What::Environment { name: name.clone() };
                        commit_issue(c, rd, who, IssueOp::PutEnvironment { name, rules }, what).await?
                    }
                    Err(m) => Reply::error(422, m, graftyard_api::environments::DOC),
                }
            }
        }
        (method, ["actions", "runs", run, what]) => {
            let Ok(run) = run.parse::<i64>() else { return Ok(Some(Reply::not_found())) };
            let chain = ChainId::Actions(rd.repo.owner, actions_shard(rd.repo.id));
            let v = match crate::actions::shard_read(c, chain, json!({ "run": run })).await {
                Ok(v) => v,
                Err(e) => return Ok(Some(unavailable(&e))),
            };
            let Ok(row) = serde_json::from_value::<WorkflowRun>(v["run"]["run"].clone()) else {
                return Ok(Some(Reply::not_found()));
            };
            if row.repo != rd.repo.id {
                return Ok(Some(Reply::not_found()));
            }
            let jobs: Vec<JobRow> = v["jobs"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|j| serde_json::from_value(j.clone()).ok())
                .collect();
            let gates: Vec<(i64, EnvGate)> = serde_json::from_value(v["gates"].clone()).unwrap_or_default();
            let me = who.and_then(|w| w.actor.user()).map(|u| u.0);
            match (method, *what) {
                (Method::Get, "approvals") => {
                    let reviews: Vec<DeploymentReview> =
                        serde_json::from_value(v["reviews"].clone()).unwrap_or_default();
                    let dir = with_logins(c, rd, reviews.iter().map(|x| x.user)).await;
                    let view = graftyard_api::view::Repo {
                        host: &h,
                        at: rd.at.clone(),
                        core: &rd.core,
                        meta: &rd.meta,
                        dir: &dir,
                    };
                    let out: Vec<Value> = reviews
                        .iter()
                        .map(|x| {
                            let named: Vec<(EnvName, DbId)> = x
                                .envs
                                .iter()
                                .filter_map(|id| {
                                    gates.iter().find(|(_, g)| g.env_id == *id).map(|(_, g)| (g.env.clone(), *id))
                                })
                                .collect();
                            graftyard_api::environments::approval(&view, &named, x.approve, x.user, &x.comment)
                        })
                        .collect();
                    Reply::json(200, Value::Array(out))
                }
                (Method::Get, "pending_deployments") => {
                    let waiting = waiting(&jobs, &gates);
                    let users = waiting.iter().flat_map(|(g, _)| g.reviewers.iter()).filter_map(|x| match x {
                        EnvReviewer::User(u) => Some(*u),
                        EnvReviewer::Team(_) => None,
                    });
                    let dir = with_logins(c, rd, users).await;
                    let view = graftyard_api::view::Repo {
                        host: &h,
                        at: rd.at.clone(),
                        core: &rd.core,
                        meta: &rd.meta,
                        dir: &dir,
                    };
                    let out: Vec<Value> = waiting
                        .iter()
                        .map(|(g, since)| {
                            let p = graftyard_api::environments::Pending {
                                name: &g.env,
                                id: g.env_id,
                                wait_timer: g.wait_timer,
                                since: *since,
                                reviewers: &g.reviewers,
                                can_approve: me.is_some_and(|u| matched(rd, u, g).is_some()),
                            };
                            graftyard_api::environments::pending(&view, rd.dir.authz.as_ref(), &p)
                        })
                        .collect();
                    Reply::json(200, Value::Array(out))
                }
                (Method::Post, "pending_deployments") => {
                    let Some(me) = me else { return Ok(Some(Reply::error(401, "Requires authentication", "rest"))) };
                    let body: Value = serde_json::from_slice(&req.bytes().await?).unwrap_or(Value::Null);
                    review(c, rd, chain, &row, &jobs, &gates, me, &body).await
                }
                _ => Reply::not_found(),
            }
        }
        _ => return Ok(None),
    };
    Ok(Some(r))
}

/// `GET /_t/ui/repos/{o}/{r}/deployments/pending` (F62): every deployment of the repository whose newest status is
/// `waiting`, as GHES 3.22's `pending-deployment` of its run's environment with the `deployment` beside it, so the
/// deployments page reviews each through its run's `POST .../pending_deployments`. A run whose jobs no longer wait on
/// the environment (approved, or its shard does not answer) is left out. At most `PENDING_RUNS` runs are read.
pub async fn pending(c: &Ctx<'_>, rd: &Read, who: Option<&Principal>) -> Result<Reply> {
    if !on(c) || !c.cfg.enabled.contains(&graftyard_git::deployments::REPO_FORMAT_DEPLOYMENTS) {
        return Ok(Reply::json(200, json!([])));
    }
    let waiting_deps: Vec<_> = graftyard_git::deployments::deployments(&rd.meta)
        .into_iter()
        .filter(|d| {
            d.run.is_some()
                && graftyard_git::deployments::last(&rd.meta, d.id)
                    .is_some_and(|s| s.state == graftyard_git::deployments::DeploymentState::Waiting)
        })
        .collect();
    let mut runs: Vec<i64> = waiting_deps.iter().filter_map(|d| d.run.map(|r| r.0)).collect();
    runs.sort_unstable();
    runs.dedup();
    runs.truncate(PENDING_RUNS);
    let chain = ChainId::Actions(rd.repo.owner, actions_shard(rd.repo.id));
    let reads = runs.iter().map(|r| crate::actions::shard_read(c, chain, json!({ "run": r })));
    let got = futures_util::future::join_all(reads).await;
    let me = who.and_then(|w| w.actor.user()).map(|u| u.0);
    let mut held: Vec<(DbId, EnvGate, graftyard_types::Timestamp)> = Vec::new();
    for (run, v) in runs.iter().zip(got) {
        let Ok(v) = v else { continue };
        let jobs: Vec<JobRow> =
            v["jobs"].as_array().into_iter().flatten().filter_map(|j| serde_json::from_value(j.clone()).ok()).collect();
        let gates: Vec<(i64, EnvGate)> = serde_json::from_value(v["gates"].clone()).unwrap_or_default();
        for (g, since) in waiting(&jobs, &gates) {
            held.push((DbId(*run), g.clone(), since));
        }
    }
    let users = held.iter().flat_map(|(_, g, _)| g.reviewers.iter()).filter_map(|x| match x {
        EnvReviewer::User(u) => Some(*u),
        EnvReviewer::Team(_) => None,
    });
    let creators = waiting_deps.iter().map(|d| d.creator);
    let dir = with_logins(c, rd, users.chain(creators)).await;
    let h = host(c)?;
    let view = graftyard_api::view::Repo { host: &h, at: rd.at.clone(), core: &rd.core, meta: &rd.meta, dir: &dir };
    let out: Vec<Value> = waiting_deps
        .iter()
        .filter_map(|d| {
            let (_, g, since) = held.iter().find(|(run, g, _)| Some(*run) == d.run && g.env == d.environment)?;
            let p = graftyard_api::environments::Pending {
                name: &g.env,
                id: g.env_id,
                wait_timer: g.wait_timer,
                since: *since,
                reviewers: &g.reviewers,
                can_approve: me.is_some_and(|u| matched(rd, u, g).is_some()),
            };
            let mut row = graftyard_api::environments::pending(&view, rd.dir.authz.as_ref(), &p);
            row["deployment"] = graftyard_api::deployments::deployment(&view, d);
            row["run_id"] = json!(d.run.map(|r| r.0));
            Some(row)
        })
        .collect();
    Ok(Reply::json(200, Value::Array(out)))
}

/// The most runs `pending` reads from the Actions shard in one request [guess: a page of waiting deployments, well
/// under the subrequest limit].
const PENDING_RUNS: usize = 25;

/// The directory with the logins of `users` it lacks, read from their `Names` shards, so each renders as itself.
async fn with_logins(
    c: &Ctx<'_>,
    rd: &Read,
    users: impl Iterator<Item = AccountId>,
) -> graftyard_api::hosted::HostedDir {
    let mut dir = rd.dir.clone();
    for u in users {
        if let std::collections::btree_map::Entry::Vacant(e) = dir.logins.entry(u.0.0) {
            e.insert(crate::ident::login(c, u).await.unwrap_or_else(|| "ghost".into()));
        }
    }
    crate::api::with_purged(c, &mut dir);
    dir
}

/// Each `env:` scope with a secret or variable, and the newest time among its rows, for environments with no row.
fn bare_scopes(rd: &Read) -> Vec<(EnvName, graftyard_types::Timestamp)> {
    use graftyard_identity::sealed::SecretScope;
    let mut out: Vec<(EnvName, graftyard_types::Timestamp)> = Vec::new();
    let mut add = |s: SecretScope, at: graftyard_types::Timestamp| {
        if let SecretScope::Env(n) = s {
            match out.iter_mut().find(|(x, _)| *x == n) {
                Some((_, t)) => *t = (*t).max(at),
                None => out.push((n, at)),
            }
        }
    };
    for (s, _, r) in graftyard_git::secrets::all_secrets(&rd.core) {
        add(s, r.updated);
    }
    for (s, _, r) in graftyard_git::secrets::all_variables(&rd.core) {
        add(s, r.updated);
    }
    out
}

/// Each environment a job of the run waits on (`JobState::EnvWait`, not yet approved), once, with the earliest wait.
fn waiting<'a>(jobs: &[JobRow], gates: &'a [(i64, EnvGate)]) -> Vec<(&'a EnvGate, graftyard_types::Timestamp)> {
    let mut out: Vec<(&EnvGate, graftyard_types::Timestamp)> = Vec::new();
    for j in jobs {
        let JobState::EnvWait { since, approved: false, .. } = j.state else { continue };
        let Some((_, g)) = gates.iter().find(|(id, _)| *id == j.spec.id.0.0) else { continue };
        match out.iter_mut().find(|(x, _)| x.env_id == g.env_id) {
            Some((_, t)) => *t = (*t).min(since),
            None => out.push((g, since)),
        }
    }
    out
}

/// The reviewer of `g` that user `u` approves as, checked now: `u` itself, a team of the owner org that lists `u`, or
/// `None` inside `Some` for an admin's bypass where the snapshot allows it. `None` when `u` may not review: it lost
/// read access, or matches nothing.
fn matched(rd: &Read, u: AccountId, g: &EnvGate) -> Option<Option<EnvReviewer>> {
    let perm = crate::collab::permission(rd, u)?;
    if g.reviewers.contains(&EnvReviewer::User(u)) {
        return Some(Some(EnvReviewer::User(u)));
    }
    let org = rd.dir.authz.as_ref().map(|a| a.org());
    for x in &g.reviewers {
        if let EnvReviewer::Team(t) = x
            && org.and_then(|o| o.teams.get(t)).is_some_and(|row| row.members.contains(&graftyard_identity::UserId(u)))
        {
            return Some(Some(*x));
        }
    }
    (g.admins_bypass && perm == RepoPermission::Admin).then_some(None)
}

/// `POST .../pending_deployments`: `{environment_ids, state, comment}`. 200 with an empty list (no deployment objects
/// yet, piece 2) once `ReviewDeployments` committed; 422 when an environment has no waiting job of the run or the caller
/// may not review it, as GitHub answers.
#[allow(clippy::too_many_arguments)]
async fn review(
    c: &Ctx<'_>,
    rd: &Read,
    chain: ChainId,
    run: &WorkflowRun,
    jobs: &[JobRow],
    gates: &[(i64, EnvGate)],
    me: AccountId,
    body: &Value,
) -> Reply {
    let invalid = |m: &str| Reply::error(422, m, DOC_REVIEW);
    let approve = match body["state"].as_str() {
        Some("approved") => true,
        Some("rejected") => false,
        _ => return invalid("state must be approved or rejected"),
    };
    let Some(comment) = body["comment"].as_str() else { return invalid("comment is required") };
    let ids: Vec<DbId> =
        body["environment_ids"].as_array().into_iter().flatten().filter_map(Value::as_i64).map(DbId).collect();
    if ids.is_empty() {
        return invalid("environment_ids is required");
    }
    let waiting = waiting(jobs, gates);
    let mut picked: Vec<(DbId, Option<EnvReviewer>)> = Vec::new();
    for id in ids {
        let Some((g, _)) = waiting.iter().find(|(g, _)| g.env_id == id) else {
            return invalid("No pending deployment requests to approve or reject");
        };
        match matched(rd, me, g) {
            Some(via) => picked.push((id, via)),
            None => return invalid("You are not a required reviewer of one of these environments"),
        }
    }
    let call = runsvc::review_deployments_call(run.id, me, &picked, approve, comment);
    match crate::actions::runsvc_call(c, chain, &call).await {
        Ok((200, _)) => Reply::json(200, json!([])),
        Ok((404, _)) => Reply::not_found(),
        Ok((s, v)) if s == 422 || s == 409 => {
            invalid(v["body"]["message"].as_str().unwrap_or("This review cannot be applied"))
        }
        Ok((_, v)) => unavailable(&v.to_string()),
        Err(e) => unavailable(&e),
    }
}

/// After `DeleteEnvironment` committed: `EnvDeleted` on the repository's Actions shard. Best effort; a lost call
/// leaves the gated jobs to fail at the 30-day expiry.
async fn env_deleted(c: &Ctx<'_>, rd: &Read, name: &EnvName) {
    let chain = ChainId::Actions(rd.repo.owner, actions_shard(rd.repo.id));
    let call = json!({ "op": "env_deleted", "repo": rd.repo.id, "env": name });
    if let Err(e) = crate::actions::runsvc_call(c, chain, &call).await {
        console_error!("env_deleted {} {}: {e}", rd.repo.id.0.0, name.0);
    }
}
