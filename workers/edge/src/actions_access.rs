//! F90's Actions access level on the edge (`decisions/DECISIONS.md`, "`actions-access`"): GHES 3.22's `GET` and `PUT
//! /repos/{o}/{r}/actions/permissions/access`, admin only, rendered by `graftyard_api::actions_access`; and what the
//! launch service and the dispatch's reusable-workflow reads need to share a private or internal repository: the job's
//! repository as `graftyard_actions::access::may_use` reads it, and a download token for the source. Until
//! `FormatsEnable` enabled 32.70 every route falls through to the reply it had and nothing here is called.

use graftyard_actions::access::Side;
use graftyard_api::hosted::What;
use graftyard_git::actions_access::{REPO_FORMAT_ACTIONS_ACCESS, level};
use graftyard_git::issue_ops::IssueOp;
use graftyard_identity::{AuthzRead, Principal, RepoPermission, Visibility};
use graftyard_types::ChainId;
use graftyard_wire::Reply;
use serde_json::{Value, json};
use worker::*;

use crate::Ctx;
use crate::api::Read;

/// Whether this edge shares non-public actions: 32.70 enabled.
pub fn on(c: &Ctx<'_>) -> bool {
    c.cfg.enabled.contains(&REPO_FORMAT_ACTIONS_ACCESS)
}

/// `/repos/{o}/{r}/actions/permissions/access`, or `None` for another tail or before 32.70 is enabled.
pub async fn repo_route(
    c: &Ctx<'_>,
    req: &mut Request,
    rd: &Read,
    who: Option<&Principal>,
    tail: &[&str],
) -> Result<Option<Reply>> {
    let method = req.method();
    let ours = matches!((&method, tail), (Method::Get | Method::Put, ["actions", "permissions", "access"]));
    if !ours || !on(c) {
        return Ok(None);
    }
    let Some(who) = who else { return Ok(Some(Reply::error(401, "Requires authentication", "rest"))) };
    // GHES: the repository's admins, or an App with `administration`; `rd` exists only for a caller the read gate let
    // read it, and everyone else who reads it sees 404. Each `PUT`'s leader checks again in `decide`.
    let access = graftyard_git::issue_ops::Access { repo: rd.repo.id, owner: rd.repo.owner, core: &rd.core };
    let folds: Vec<&dyn AuthzRead> = rd.dir.authz.iter().map(|a| a as &dyn AuthzRead).collect();
    if graftyard_identity::permission(who, &folds, &access) != Some(RepoPermission::Admin) {
        return Ok(Some(Reply::not_found()));
    }
    let public = graftyard_git::tiers::get_rec::<graftyard_git::issues::RepoSettings>(&rd.core, "settings", &[])
        .is_none_or(|s| s.visibility == Visibility::Public);
    // "This endpoint only applies to internal and private repositories" [inference: GHES's 422, as `decide` refuses
    // the `PUT`].
    if public {
        let m = "the access level applies only to private and internal repositories";
        return Ok(Some(Reply::error(422, m, graftyard_api::actions_access::DOC)));
    }
    Ok(Some(match method {
        Method::Get => Reply::json(200, graftyard_api::actions_access::access(level(&rd.core))),
        _ => {
            let body: Value = serde_json::from_slice(&req.bytes().await?).unwrap_or(Value::Null);
            match graftyard_api::actions_access::parse(&body) {
                Ok(l) => {
                    crate::api::commit_issue(c, rd, who, IssueOp::SetActionsAccess(l), What::ActionsAccess).await?
                }
                Err(r) => r,
            }
        }
    }))
}

/// The job's own repository, as `may_use` reads it: the run its token names, on the job's shard, then that
/// repository's read gate rows (`settings` and `actions_access`).
pub async fn caller_of_job(
    c: &Ctx<'_>,
    chain: ChainId,
    job: graftyard_actions::JobId,
) -> std::result::Result<Side, String> {
    let v = crate::actions::shard_read(c, chain, json!({ "jobToken": job.0.0 })).await?;
    let run: graftyard_actions::shard::WorkflowRun =
        serde_json::from_value(v["run"].clone()).map_err(|e| format!("the job's run: {e}"))?;
    let repo = crate::repo_by_id(c, run.repo).await?;
    let core = crate::api::core_rows(c, &repo, "access").await.map_err(|e| e.to_string())??;
    Side::of(run.repo, &core).ok_or_else(|| "the job's repository has no settings".into())
}

/// A download token for `source` (`graftyard_actions::access::download_grant`), and its `expires_at` as ISO 8601: the
/// Actions App is installed on the source's owner first if its `Authz` lacks it, as `acquirejob` does.
pub async fn download_token(c: &Ctx<'_>, source: &Side) -> std::result::Result<(String, String), String> {
    crate::actions::actions_installed(c, source.settings.owner).await?;
    let grant = graftyard_actions::access::download_grant(source);
    let mut init = RequestInit::new();
    init.with_method(Method::Post).with_body(Some(serde_json::to_string(&grant).map_err(|e| e.to_string())?.into()));
    let mut res = c.ops("https://graft-ops/mint", init).await.map_err(|e| e.to_string())?;
    if res.status_code() != 200 {
        return Err(format!("graft-ops did not mint ({})", res.status_code()));
    }
    let v: Value = res.json().await.map_err(|e| e.to_string())?;
    let token = v["token"].as_str().ok_or("graft-ops answered no token")?.to_owned();
    let exp = graftyard_types::Timestamp(v["expires_at"].as_u64().unwrap_or(0));
    Ok((token, graftyard_wire::iso(exp)))
}
