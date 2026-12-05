//! M7-WP14's deployments (BF-86, `design/SHARED.md`, `rest:deployments`): GHES 3.22's `environment`,
//! `pending-deployment` and `environment-approvals` objects, from the repository's `environment` rows
//! (`graftyard_git::environments`) and the run's gate snapshot on its Actions shard. The edge serves them
//! (`workers/edge/src/environments.rs`) only once repository format 32.61 and Actions format 0x15.16 are enabled.
//!
//! - **Not rendered:** `can_admins_bypass`, which GHES 3.22's `environment` schema does not have [doc: `ghes-3.22.json`,
//!   `components.schemas.environment`], though its `PUT` takes it. `deployment_branch_policy` is always null: a `PUT`
//!   with a policy is refused (`decisions/OPEN-QUESTIONS.md`, F257's sibling row on branch policies).
//! - **Protection rule ids** are derived from the environment's id, so each rule keeps one id across edits [inference:
//!   GHES's rule ids are their own rows, and no client reads them back except to render them].

use graftyard_git::environments::{EnvReviewer, EnvironmentRecord, EnvironmentRules};
use graftyard_identity::sealed::EnvName;
use graftyard_identity::{AuthzFold, AuthzRead as _};
use graftyard_types::{AccountId, DbId, Timestamp};
use serde_json::{Value, json};

use crate::view::Repo;
use crate::wire::{NodeType, iso, scoped, simple_user};

/// The documentation path a refused environment write names.
pub const DOC: &str = "rest/deployments/environments#create-or-update-an-environment";

/// The rule ids of environment `id`: its wait timer's and its reviewers'.
fn rule_ids(id: DbId) -> (i64, i64) {
    (id.0 * 2, id.0 * 2 + 1)
}

fn urls(r: &Repo<'_>, name: &EnvName) -> (String, String) {
    let (o, n) = (&r.at.owner, &r.at.name);
    let enc = percent(&name.0);
    (
        format!("{}/repos/{o}/{n}/environments/{enc}", r.host.api()),
        format!("{}/{o}/{n}/deployments/activity_log?environments_filter={enc}", r.host.web()),
    )
}

/// An environment name in a URL path or query: GitHub's names may hold spaces and other characters [doc: GHES 3.22,
/// "Managing environments for deployment", names are up to 255 characters and not case sensitive].
fn percent(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The short environment object `pending-deployment` and `environment-approvals` hold.
pub fn short(r: &Repo<'_>, name: &EnvName, id: DbId) -> Value {
    let (url, html_url) = urls(r, name);
    json!({
        "id": id.0, "node_id": scoped(NodeType::Environment, r, id.0), "name": &*name.0,
        "url": url, "html_url": html_url,
    })
}

/// A reviewer as `protection_rules[].reviewers[]` and `pending-deployment.reviewers[]` hold it: `{type, reviewer}`,
/// the team from the owner's `Authz` the edge read. A team no longer in it renders as `null`.
pub fn reviewer(r: &Repo<'_>, owner: Option<&AuthzFold>, x: &EnvReviewer) -> Value {
    match x {
        EnvReviewer::User(u) => json!({ "type": "User", "reviewer": simple_user(r.host, r.dir, Some(*u)) }),
        EnvReviewer::Team(t) => {
            let team = owner.and_then(|a| a.org().teams.get(t)).map(|row| {
                let slug = graftyard_identity::manifest::slug_of(&row.name).map(|s| s.as_str().to_owned());
                let (api, web) = (r.host.api(), r.host.web());
                crate::rest::team_json(
                    &api,
                    &web,
                    &r.at.owner,
                    r.at.owner_id.0.0,
                    t.0.0,
                    &row.name,
                    &slug.unwrap_or_default(),
                )
            });
            json!({ "type": "Team", "reviewer": team })
        }
    }
}

/// GHES 3.22's `environment`: each rule only when set, as GHES lists `protection_rules`.
pub fn environment(r: &Repo<'_>, owner: Option<&AuthzFold>, name: &EnvName, rec: &EnvironmentRecord) -> Value {
    let (url, html_url) = urls(r, name);
    let (timer_id, reviewers_id) = rule_ids(rec.id);
    let mut rules = Vec::new();
    let x = &rec.rules;
    if x.wait_timer > 0 {
        rules.push(json!({
            "id": timer_id, "node_id": scoped(NodeType::ProtectionRule, r, timer_id), "type": "wait_timer",
            "wait_timer": x.wait_timer,
        }));
    }
    if !x.reviewers.is_empty() {
        let reviewers: Vec<Value> = x.reviewers.iter().map(|v| reviewer(r, owner, v)).collect();
        rules.push(json!({
            "id": reviewers_id, "node_id": scoped(NodeType::ProtectionRule, r, reviewers_id),
            "type": "required_reviewers", "prevent_self_review": x.prevent_self_review, "reviewers": reviewers,
        }));
    }
    json!({
        "id": rec.id.0, "node_id": scoped(NodeType::Environment, r, rec.id.0), "name": &*name.0,
        "url": url, "html_url": html_url, "created_at": iso(rec.created), "updated_at": iso(rec.updated),
        "protection_rules": rules, "deployment_branch_policy": null,
    })
}

/// An environment that has `env:` secrets or variables and no row (`gh secret set --env` made it): GHES lists it with
/// no rules [inference: GHES creates the environment then; this keeps listing it as before rows existed]. Its id is
/// 0, so no review can name it.
pub fn bare(r: &Repo<'_>, name: &EnvName, at: Timestamp) -> Value {
    let rec = EnvironmentRecord { id: DbId(0), rules: EnvironmentRules::default(), created: at, updated: at };
    environment(r, None, name, &rec)
}

/// Why a `PUT /environments/{name}` body cannot be taken, else its rules: GHES's body, with
/// `deployment_branch_policy` only `null` (F257's sibling: branch policies are not built) and reviewers each
/// `{type, id}`.
pub fn put_rules(body: &Value, old: Option<&EnvironmentRules>) -> Result<EnvironmentRules, &'static str> {
    let mut rules = old.cloned().unwrap_or_default();
    if body.is_null() {
        return Ok(rules);
    }
    if !body.is_object() {
        return Err("Invalid request body");
    }
    if !body["deployment_branch_policy"].is_null() {
        return Err(
            "Deployment branch policies are not supported on this server; send deployment_branch_policy: null.",
        );
    }
    if let Some(t) = body.get("wait_timer").filter(|v| !v.is_null()) {
        let t = t.as_u64().filter(|t| *t <= u64::from(graftyard_git::environments::WAIT_TIMER_MAX));
        rules.wait_timer = t.ok_or("wait_timer must be an integer between 0 and 43200")? as u16;
    }
    if let Some(p) = body.get("prevent_self_review").filter(|v| !v.is_null()) {
        rules.prevent_self_review = p.as_bool().ok_or("prevent_self_review must be a boolean")?;
    }
    if let Some(p) = body.get("can_admins_bypass").filter(|v| !v.is_null()) {
        rules.can_admins_bypass = p.as_bool().ok_or("can_admins_bypass must be a boolean")?;
    }
    if let Some(v) = body.get("reviewers") {
        let mut out = smallvec::SmallVec::new();
        for x in v.as_array().into_iter().flatten() {
            let id = x["id"].as_i64().filter(|i| *i > 0).ok_or("each reviewer needs a type and an id")?;
            out.push(match x["type"].as_str() {
                Some("User") => EnvReviewer::User(AccountId(DbId(id))),
                Some("Team") => EnvReviewer::Team(graftyard_identity::TeamId(DbId(id))),
                _ => return Err("a reviewer's type is User or Team"),
            });
        }
        rules.reviewers = out;
    }
    Ok(rules)
}

/// One waiting environment of a run, as `GET .../pending_deployments` lists it.
pub struct Pending<'a> {
    pub name: &'a EnvName,
    pub id: DbId,
    pub wait_timer: u16,
    /// When the job entered its wait, which the timer runs from.
    pub since: Timestamp,
    pub reviewers: &'a [EnvReviewer],
    pub can_approve: bool,
}

pub fn pending(r: &Repo<'_>, owner: Option<&AuthzFold>, p: &Pending<'_>) -> Value {
    let started = (p.wait_timer > 0).then(|| iso(p.since));
    let reviewers: Vec<Value> = p.reviewers.iter().map(|v| reviewer(r, owner, v)).collect();
    json!({
        "environment": short(r, p.name, p.id), "wait_timer": p.wait_timer, "wait_timer_started_at": started,
        "current_user_can_approve": p.can_approve, "reviewers": reviewers,
    })
}

/// One `DeploymentReviewed` as `GET .../approvals` lists it; `envs` are the environments it named, by name.
pub fn approval(r: &Repo<'_>, envs: &[(EnvName, DbId)], approve: bool, user: AccountId, comment: &str) -> Value {
    let envs: Vec<Value> = envs.iter().map(|(n, id)| short(r, n, *id)).collect();
    json!({
        "environments": envs, "state": if approve { "approved" } else { "rejected" },
        "user": simple_user(r.host, r.dir, Some(user)), "comment": comment,
    })
}
