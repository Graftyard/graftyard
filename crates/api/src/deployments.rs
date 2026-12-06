//! M7-WP14's deployments, piece 2 (`design/SHARED.md`, `rest:deployments`): GHES 3.22's `deployment` and
//! `deployment-status` objects from the repository's metadata rows (`graftyard_git::deployments`). The edge serves them
//! (`workers/edge/src/deployments.rs`) only once repository format 32.63 is enabled.
//!
//! - **`payload`** is stored as the JSON text the create sent: an object renders as that object, and anything else as
//!   the string GitHub keeps [doc: GHES 3.22, `deployment.payload` is an object or a string].
//! - **`performed_via_github_app`** is null: the creator already names an App's bot account, and no client in the
//!   census reads it [inference].
//! - **`target_url`** repeats `log_url`, as GitHub ties them [doc: GHES 3.22, "Create a deployment status",
//!   `target_url`: "We recommend using the `log_url` parameter, which replaces `target_url`"].

use graftyard_git::deployments::{DeploymentRecord, DeploymentStatusRecord};
use graftyard_git::issue_ops::{IssueErr, IssueOut};
use graftyard_types::DbId;

use serde_json::{Value, json};

use crate::view::Repo;
use crate::wire::{NodeType, Reply, iso, scoped, simple_user};

/// The documentation paths a refused deployment write names.
pub const DOC: &str = "rest/deployments/deployments#create-a-deployment";
pub const STATUS_DOC: &str = "rest/deployments/statuses#create-a-deployment-status";
pub const DELETE_DOC: &str = "rest/deployments/deployments#delete-a-deployment";

fn base(r: &Repo<'_>) -> String {
    format!("{}/repos/{}/{}", r.host.api(), r.at.owner, r.at.name)
}

fn payload(text: &str) -> Value {
    match serde_json::from_str::<Value>(text) {
        Ok(v @ Value::Object(_)) => v,
        Ok(Value::String(s)) => Value::String(s),
        _ => Value::String(text.to_owned()),
    }
}

/// GHES 3.22's `deployment`.
pub fn deployment(r: &Repo<'_>, d: &DeploymentRecord) -> Value {
    let b = base(r);
    let id = d.id.0;
    json!({
        "url": format!("{b}/deployments/{id}"), "id": id, "node_id": scoped(NodeType::Deployment, r, id),
        "sha": d.sha.hex(), "ref": &*d.r#ref, "task": &*d.task, "payload": payload(&d.payload),
        "original_environment": &*d.original_environment.0, "environment": &*d.environment.0,
        "description": d.description.as_deref(), "creator": simple_user(r.host, r.dir, Some(d.creator)),
        "created_at": iso(d.created), "updated_at": iso(d.updated),
        "statuses_url": format!("{b}/deployments/{id}/statuses"), "repository_url": b,
        "transient_environment": d.transient, "production_environment": d.production,
        "performed_via_github_app": null,
    })
}

/// GHES 3.22's `deployment-status`.
pub fn status(r: &Repo<'_>, s: &DeploymentStatusRecord) -> Value {
    let b = base(r);
    let (dep, id) = (s.deployment.0, s.id.0);
    let at = iso(s.created);
    json!({
        "url": format!("{b}/deployments/{dep}/statuses/{id}"), "id": id,
        "node_id": scoped(NodeType::DeploymentStatus, r, id), "state": s.state.name(),
        "creator": simple_user(r.host, r.dir, Some(s.creator)), "description": &*s.description,
        "environment": &*s.environment.0, "target_url": &*s.log_url, "created_at": at, "updated_at": at,
        "deployment_url": format!("{b}/deployments/{dep}"), "repository_url": b,
        "environment_url": &*s.environment_url, "log_url": &*s.log_url, "performed_via_github_app": null,
    })
}

/// `POST .../deployments` committed: 201 with the deployment `decide` created.
pub fn created(acked: &graftyard_raft::Acked<IssueOut>, r: &Repo<'_>) -> Reply {
    let IssueOut::Id(id) = acked.out else { return Reply::error(500, "Internal Server Error", "rest") };
    match graftyard_git::deployments::deployment(r.meta, id) {
        Some(d) => Reply::json(201, deployment(r, &d)).with("location", format!("{}/deployments/{}", base(r), id.0)),
        None => Reply::error(500, "Internal Server Error", "rest"),
    }
}

/// `POST .../deployments/{id}/statuses` committed: 201 with the status `decide` created.
pub fn status_created(acked: &graftyard_raft::Acked<IssueOut>, r: &Repo<'_>, deployment: i64) -> Reply {
    let IssueOut::Id(id) = acked.out else { return Reply::error(500, "Internal Server Error", "rest") };
    match graftyard_git::deployments::status(r.meta, DbId(deployment), id) {
        Some(s) => Reply::json(201, status(r, &s))
            .with("location", format!("{}/deployments/{deployment}/statuses/{}", base(r), id.0)),
        None => Reply::error(500, "Internal Server Error", "rest"),
    }
}

/// A refused deployment write: 409 for failed required contexts, 422 for an invalid body or an active delete, GHES's
/// `validation-error` shape.
pub fn refused(e: &IssueErr, doc: &str) -> Reply {
    match e {
        IssueErr::Unauthorized(_) => Reply::error(401, "Bad credentials", "rest"),
        IssueErr::Forbidden => Reply::error(403, "Resource not accessible by integration", doc),
        IssueErr::Agent(a) => Reply::error(403, &a.text, doc),
        IssueErr::NotFound => Reply::not_found(),
        IssueErr::Conflict(m) => Reply::error(409, m, doc),
        IssueErr::Invalid(m) => Reply::json(422, crate::wire::validation_error(m, doc, &[])),
        IssueErr::NeedIdBlock | IssueErr::Unavailable => Reply::error(503, "Service Unavailable", "rest"),
        _ => Reply::json(422, crate::wire::validation_error("Validation Failed", doc, &[])),
    }
}
