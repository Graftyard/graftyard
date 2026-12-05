//! M7-WP14's environment renderers (`graftyard_api::environments`) over a repository chain whose `PutEnvironment`
//! committed, and `PUT`'s body as GHES 3.22 takes it. Each reply is written to `$GRAFTYARD_REPLIES` when it is set, for
//! `gh/validate.py` against the pinned GHES 3.22 description.

mod common;

use common::*;
use graftyard_api::environments::{Pending, approval, bare, environment, pending, put_rules, short};
use graftyard_api::wire::{Host, NodeId, NodeType, Reply};
use graftyard_git::environments::{EnvReviewer, EnvironmentRules};
use graftyard_git::issue_ops::{IssueOp, IssueOut};
use graftyard_identity::sealed::EnvName;
use graftyard_identity::{AuthzFold, TeamId};
use graftyard_types::{AccountId, DbId, Timestamp};
use serde_json::{Value, json};

fn keep(case: &str, method: &str, path: &str, status: u16, body: &Value) {
    if let Ok(dir) = std::env::var("GRAFTYARD_REPLIES") {
        let v = json!({ "method": method, "path": path, "status": status, "body": body });
        std::fs::write(format!("{dir}/{case}.rest.json"), serde_json::to_vec_pretty(&v).unwrap()).unwrap();
    }
}

/// The owner org's `Authz` with team 3, "Release Managers", holding the reader.
fn org() -> AuthzFold {
    let mut f = AuthzFold::default();
    f.more.org.teams.insert(
        TeamId(DbId(3)),
        graftyard_identity::TeamRow {
            name: "Release Managers".into(),
            members: [graftyard_identity::UserId(AccountId(DbId(READER)))].into_iter().collect(),
        },
    );
    f
}

#[test]
fn an_environment_renders_ghes_environment_with_each_rule_only_when_set() {
    let prod = EnvName("prod east".into());
    let rules = EnvironmentRules {
        reviewers: [EnvReviewer::User(AccountId(DbId(WRITER))), EnvReviewer::Team(TeamId(DbId(3)))]
            .into_iter()
            .collect(),
        prevent_self_review: true,
        wait_timer: 30,
        can_admins_bypass: false,
    };
    let mut c = Chain::new(3);
    assert_eq!(c.commit(OWNER, IssueOp::PutEnvironment { name: prod.clone(), rules }), Ok(IssueOut::Created));
    let rec = graftyard_git::environments::environment(&c.members[0].core, &prod).unwrap();
    let (h, dir) = (Host::new("ghes.graftyard.test", false).unwrap(), Dir::new(OWNER));
    let r = c.repo(0, &h, &dir);
    let owner = org();
    let v = environment(&r, Some(&owner), &prod, &rec);
    assert_eq!(v["url"], "https://ghes.graftyard.test/api/v3/repos/o/r/environments/prod%20east");
    assert_eq!(v["deployment_branch_policy"], Value::Null);
    assert!(v.get("can_admins_bypass").is_none(), "GHES 3.22's environment has no can_admins_bypass");
    let node = NodeId::parse(v["node_id"].as_str().unwrap()).unwrap();
    assert_eq!((node.ty, node.repo()), (NodeType::Environment, Some(REPO)));
    let rules = v["protection_rules"].as_array().unwrap();
    assert_eq!(rules.len(), 2);
    assert_eq!((rules[0]["type"].as_str(), rules[0]["wait_timer"].as_u64()), (Some("wait_timer"), Some(30)));
    assert_eq!(rules[1]["type"], "required_reviewers");
    assert_eq!(rules[1]["reviewers"][0]["reviewer"]["login"], "alice");
    assert_eq!(rules[1]["reviewers"][1]["reviewer"]["slug"], "release-managers");
    assert_ne!(rules[0]["id"], rules[1]["id"]);
    keep("environments-get", "GET", "/repos/{owner}/{repo}/environments/{environment_name}", 200, &v);
    keep("environments-put", "PUT", "/repos/{owner}/{repo}/environments/{environment_name}", 200, &v);
    let none = bare(&r, &EnvName("staging".into()), Timestamp(5));
    assert_eq!(none["protection_rules"], json!([]));
    let list = json!({ "total_count": 2, "environments": [v.clone(), none] });
    keep("environments-list", "GET", "/repos/{owner}/{repo}/environments", 200, &list);
    keep("environments-delete", "DELETE", "/repos/{owner}/{repo}/environments/{environment_name}", 204, &Value::Null);
    // The run review routes.
    let p = Pending {
        name: &prod,
        id: rec.id,
        wait_timer: 30,
        since: Timestamp(1_000),
        reviewers: &rec.rules.reviewers,
        can_approve: true,
    };
    let waiting = json!([pending(&r, Some(&owner), &p)]);
    assert_eq!(waiting[0]["environment"], short(&r, &prod, rec.id));
    assert_eq!(waiting[0]["wait_timer_started_at"], "1970-01-01T00:00:01Z");
    keep(
        "pending-deployments",
        "GET",
        "/repos/{owner}/{repo}/actions/runs/{run_id}/pending_deployments",
        200,
        &waiting,
    );
    let untimed = Pending { wait_timer: 0, ..p };
    assert_eq!(pending(&r, None, &untimed)["wait_timer_started_at"], Value::Null, "no timer, no start");
    assert_eq!(pending(&r, None, &untimed)["reviewers"][1]["reviewer"], Value::Null, "a team not read is null");
    keep(
        "pending-deployments-review",
        "POST",
        "/repos/{owner}/{repo}/actions/runs/{run_id}/pending_deployments",
        200,
        &json!([]),
    );
    let a = approval(&r, &[(prod.clone(), rec.id)], false, AccountId(DbId(READER)), "not today");
    assert_eq!((a["state"].as_str(), a["user"]["login"].as_str()), (Some("rejected"), Some("bob")));
    keep("approvals", "GET", "/repos/{owner}/{repo}/actions/runs/{run_id}/approvals", 200, &json!([a]));
    let refused = Reply::error(422, "Validation Failed", graftyard_api::environments::DOC);
    keep(
        "environments-put-refused",
        "PUT",
        "/repos/{owner}/{repo}/environments/{environment_name}",
        422,
        refused.value(),
    );
}

#[test]
fn a_put_body_keeps_what_it_omits_and_refuses_a_branch_policy() {
    let old = EnvironmentRules {
        reviewers: [EnvReviewer::User(AccountId(DbId(7)))].into_iter().collect(),
        prevent_self_review: true,
        wait_timer: 5,
        can_admins_bypass: false,
    };
    assert_eq!(put_rules(&Value::Null, None), Ok(EnvironmentRules::default()), "a create with no body has no rules");
    assert_eq!(put_rules(&Value::Null, Some(&old)), Ok(old.clone()), "an update with no body changes nothing");
    let timer = put_rules(&json!({ "wait_timer": 0 }), Some(&old)).unwrap();
    assert_eq!((timer.wait_timer, timer.reviewers.len(), timer.prevent_self_review), (0, 1, true));
    let team = put_rules(&json!({ "reviewers": [{ "type": "Team", "id": 3 }] }), Some(&old)).unwrap();
    assert_eq!(team.reviewers.as_slice(), &[EnvReviewer::Team(TeamId(DbId(3)))]);
    assert!(put_rules(&json!({ "reviewers": [] }), Some(&old)).unwrap().reviewers.is_empty(), "[] clears them");
    assert!(put_rules(&json!({ "reviewers": null }), Some(&old)).unwrap().reviewers.is_empty(), "null clears them");
    assert!(put_rules(&json!({ "deployment_branch_policy": null }), None).is_ok());
    let policy = json!({ "deployment_branch_policy": { "protected_branches": true, "custom_branch_policies": false } });
    assert!(put_rules(&policy, None).is_err());
    assert!(put_rules(&json!({ "wait_timer": 43_201 }), None).is_err());
    assert!(put_rules(&json!({ "reviewers": [{ "type": "Bot", "id": 3 }] }), None).is_err());
    assert!(put_rules(&json!({ "reviewers": [{ "type": "User" }] }), None).is_err());
}
