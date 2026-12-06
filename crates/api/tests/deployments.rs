//! M7-WP14's deployment renderers (`graftyard_api::deployments`) over a repository chain whose deployment commands
//! committed. Each reply is written to `$GRAFTYARD_REPLIES` when it is set, for `gh/validate.py` against the pinned
//! GHES 3.22 description.

mod common;

use common::*;
use graftyard_api::deployments::{DELETE_DOC, DOC, STATUS_DOC, deployment, refused, status};
use graftyard_api::wire::{Host, NodeId, NodeType};
use graftyard_git::deployments::{DeploymentState, NewDeployment, NewStatus};
use graftyard_git::issue_ops::{IssueErr, IssueOp, IssueOut};
use graftyard_identity::sealed::EnvName;
use graftyard_types::DbId;
use serde_json::{Value, json};

fn keep(case: &str, method: &str, path: &str, status: u16, body: &Value) {
    if let Ok(dir) = std::env::var("GRAFTYARD_REPLIES") {
        let v = json!({ "method": method, "path": path, "status": status, "body": body });
        std::fs::write(format!("{dir}/{case}.rest.json"), serde_json::to_vec_pretty(&v).unwrap()).unwrap();
    }
}

const ONE: &str = "/repos/{owner}/{repo}/deployments/{deployment_id}";
const LIST: &str = "/repos/{owner}/{repo}/deployments";
const STATUSES: &str = "/repos/{owner}/{repo}/deployments/{deployment_id}/statuses";

#[test]
fn a_deployment_and_its_statuses_render_ghes_objects() {
    let mut c = Chain::new(3);
    c.push("refs/heads/main", oid(1));
    let new = |payload: &str, e: &str| NewDeployment {
        r#ref: "main".into(),
        task: "deploy:migrate".into(),
        environment: EnvName(e.into()),
        description: None,
        payload: payload.into(),
        transient: true,
        production: None,
        required_contexts: Some(Vec::new()),
    };
    let id = |o| match o {
        Ok(IssueOut::Id(i)) => i,
        o => panic!("{o:?}"),
    };
    let a = id(c.commit(WRITER, IssueOp::CreateDeployment(Box::new(new("{\"db\":\"main\"}", "production")))));
    let b = id(c.commit(WRITER, IssueOp::CreateDeployment(Box::new(new("\"plain text\"", "qa")))));
    let st = NewStatus {
        deployment: a,
        state: DeploymentState::InProgress,
        log_url: "https://ci.example/log/1".into(),
        environment_url: "https://prod.example".into(),
        description: "rolling out".into(),
        environment: None,
        auto_inactive: true,
    };
    let s = id(c.commit(WRITER, IssueOp::CreateDeploymentStatus(Box::new(st))));
    let (h, dir) = (Host::new("ghes.graftyard.test", false).unwrap(), Dir::new(OWNER));
    let r = c.repo(0, &h, &dir);
    let meta = &c.members[0].meta;
    let da = graftyard_git::deployments::deployment(meta, a).unwrap();
    let v = deployment(&r, &da);
    assert_eq!(v["url"], format!("https://ghes.graftyard.test/api/v3/repos/o/r/deployments/{}", a.0));
    assert_eq!(v["statuses_url"], format!("https://ghes.graftyard.test/api/v3/repos/o/r/deployments/{}/statuses", a.0));
    assert_eq!((v["sha"].as_str(), v["ref"].as_str()), (Some(oid(1).hex().as_str()), Some("main")));
    assert_eq!(v["payload"], json!({ "db": "main" }), "an object payload renders as the object");
    assert_eq!((v["production_environment"].as_bool(), v["transient_environment"].as_bool()), (Some(true), Some(true)));
    assert_eq!(v["creator"]["login"], "alice");
    let node = NodeId::parse(v["node_id"].as_str().unwrap()).unwrap();
    assert_eq!((node.ty, node.repo()), (NodeType::Deployment, Some(REPO)));
    let vb = deployment(&r, &graftyard_git::deployments::deployment(meta, b).unwrap());
    assert_eq!(vb["payload"], "plain text", "a string payload renders as the string");
    keep("deployments-get", "GET", ONE, 200, &v);
    keep("deployments-create", "POST", LIST, 201, &v);
    keep("deployments-list", "GET", LIST, 200, &json!([vb, v]));
    keep("deployments-delete", "DELETE", ONE, 204, &Value::Null);
    let rs = graftyard_git::deployments::status(meta, a, s).unwrap();
    let sv = status(&r, &rs);
    assert_eq!((sv["state"].as_str(), sv["environment"].as_str()), (Some("in_progress"), Some("production")));
    assert_eq!(sv["target_url"], sv["log_url"], "target_url repeats log_url");
    assert_eq!(sv["deployment_url"], v["url"]);
    let node = NodeId::parse(sv["node_id"].as_str().unwrap()).unwrap();
    assert_eq!(node.ty, NodeType::DeploymentStatus);
    keep(
        "deployment-status-get",
        "GET",
        "/repos/{owner}/{repo}/deployments/{deployment_id}/statuses/{status_id}",
        200,
        &sv,
    );
    keep("deployment-statuses-list", "GET", STATUSES, 200, &json!([sv]));
    keep("deployment-status-create", "POST", STATUSES, 201, &sv);
    // Refusals, each in the shape GHES documents for its route.
    let conflict = refused(&IssueErr::Conflict("Conflict: Commit status checks failed for main.".into()), DOC);
    // The 3.22 description gives the 409 no body; GitHub's carries the message, as this one does, so it is not kept.
    assert_eq!(conflict.status, 409);
    assert_eq!(conflict.value()["message"], "Conflict: Commit status checks failed for main.");
    let bad = refused(&IssueErr::Invalid("No ref found"), DOC);
    assert_eq!((bad.status, bad.value()["message"].as_str()), (422, Some("No ref found")));
    keep("deployments-create-422", "POST", LIST, 422, bad.value());
    let active = refused(
        &IssueErr::Invalid(
            "We cannot delete an active deployment unless it is the only deployment in a given environment.",
        ),
        DELETE_DOC,
    );
    keep("deployments-delete-422", "DELETE", ONE, 422, active.value());
    keep("deployment-status-create-422", "POST", STATUSES, 422, refused(&IssueErr::Invalid("x"), STATUS_DOC).value());
    assert_eq!(refused(&IssueErr::NotFound, DOC).status, 404);
    assert_eq!(c.commit(READER, IssueOp::DeleteDeployment { id: DbId(a.0) }), Err(IssueErr::Forbidden));
}
