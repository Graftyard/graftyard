//! `POST /api/graftyard/v1/admin/repos/{id}/purge`: a deleted repository's purge, on product builds
//! (`design/SHARED.md`, "Repository repair, tombstones, and retention", Purge; `decisions/DECISIONS.md`,
//! "`repo-purge`"; the pure half is `graftyard_git::purge`).
//!
//! - **Who.** A site admin: an admin of the install's own org, whose `Authz` fold the edge reads, as for
//!   `instance-auth`. Anyone else gets 404, so the route does not show which repository ids exist.
//! - **What.** The repository's owner from `RepoOwner`, its `Authz` name, and each member's `/status` for the
//!   repository chain and its metadata child. The gate (`purge::gate`) refuses 409 with its reason, and nothing is
//!   retired, unless the name is `Deleted`, its `retain_until` has passed or the body says `{"early": true}`, every
//!   member answers, and every joined voter and learner of the chain's newest committed config holds the tombstone
//!   and is in no group change. A member outside that config is not checked (`decisions/DECISIONS.md`,
//!   "`purge-outside`").
//!   Before the statuses, one probe read per chain through the lookup wakes a leaderless group (R29).
//! - **Then.** Each member gets `/purge_retire`, outside members first with `{"outside": I}`, the config's index, which
//!   refuses on its own a member that began a change or caught up into the config since, and its site's registry row
//!   naming it is deleted. Then each site's bucket loses the network's objects, once
//!   (`purge::purge_bucket`), and the owner's home bucket the repository's Actions job logs (F405). 200 with the counts. The second pass is a second call once `secondPassAt` has passed:
//!   the gate passes again on members that answer "not joined", and the response says how many objects that pass
//!   found.
//!
//! The body is `graftyard_git::purge_run::purge_repo`, which the site's automatic purge runs too (F406,
//! `workers/site/src/purge.rs`) once a name's `retain_until` passes. No request path calls the Cloudflare API: the
//! members and registries are bindings and the buckets `BUCKET_<n>`.

use graftyard_git::purge::Refused;
use graftyard_git::purge_run::{self, Feed, Outcome, Target};
use graftyard_types::{ChainId, DbId, RepoId};
use graftyard_wire::Reply;
use serde_json::{Value, json};
use worker::*;

use crate::Ctx;

pub const PREFIX: &str = "/api/graftyard/v1/admin/repos/";

/// The route, or `None` for another path.
pub async fn route(c: &Ctx<'_>, req: &mut Request, path: &str) -> Result<Option<Reply>> {
    let Some(id) = path.strip_prefix(PREFIX).and_then(|r| r.strip_suffix("/purge")) else { return Ok(None) };
    let Ok(id) = id.parse::<i64>() else { return Ok(Some(Reply::not_found())) };
    if req.method() != Method::Post {
        return Ok(Some(Reply::error(405, "Method Not Allowed", "graftyard")));
    }
    let Some(who) = crate::authenticate(c, req).await? else {
        return Ok(Some(Reply::error(401, "Requires authentication", "rest")));
    };
    let install = graftyard_identity::install_account();
    let Some(record) = crate::placement(c, install).await.map_err(Error::RustError)? else {
        return Ok(Some(Reply::not_found()));
    };
    let Some(f) = crate::authz_fold(c, install, &record).await else {
        return Ok(Some(crate::api::unavailable("the install's Authz chain did not answer; retry")));
    };
    if !matches!(who.actor, graftyard_identity::Actor::User(u) if graftyard_identity::AuthzRead::is_admin(&f, u)) {
        return Ok(Some(Reply::not_found()));
    }
    let early = req.json::<Value>().await.ok().and_then(|b| b["early"].as_bool()).unwrap_or(false);
    Ok(Some(purge_repo(c, RepoId(DbId(id)), early).await.unwrap_or_else(|e| crate::api::unavailable(&e))))
}

/// `purge_run::purge_repo` for one repository, with its answer as the route's reply.
async fn purge_repo(c: &Ctx<'_>, repo: RepoId, early: bool) -> std::result::Result<Reply, String> {
    let r = crate::repo_by_id(c, repo).await.map_err(|e| format!("the repository's owner: {e}"))?;
    let authz = crate::ident::authz_of(c, r.owner).await?.ok_or("the owner's Authz chain did not answer; retry")?;
    let chain = ChainId::Actions(r.owner, graftyard_actions::actions_shard(repo));
    let t = Target {
        repo,
        record: &r.record,
        deleted: authz.deleted(repo),
        now: crate::now(),
        early,
        logs: graftyard_actions::runsvc::log_prefix(chain, repo),
    };
    Ok(match purge_run::purge_repo(c.env, &c.bindings(), &Feed::of_edge(c.env), &t).await? {
        Outcome::Refused(why) => refused(&why),
        Outcome::FeedBehind { chain, commit, left_ms } => Reply::json(
            503,
            json!({ "message": "The change feed has not carried the chain's last entries yet; retry",
                "chain": chain.to_string(), "commit": commit, "waitLeftMs": left_ms }),
        ),
        Outcome::MemberRefused { member, refused, retired } => Reply::json(
            409,
            json!({ "message": "A member refused its purge", "member": &*member, "refused": refused, "retired": retired }),
        ),
        Outcome::Purged { retired, objects, second_pass_at, unexported } => Reply::json(
            200,
            json!({ "repo": repo.0.0, "retired": retired, "objects": objects, "secondPassAt": second_pass_at.0,
                "unexported": unexported }),
        ),
    })
}

fn refused(why: &Refused) -> Reply {
    let (message, v) = match why {
        Refused::NotDeleted => ("The repository is not deleted", json!({})),
        Refused::Retained { until } => (
            "The repository is within its retention; send {\"early\": true} to purge it now",
            json!({ "retainUntil": until.0 }),
        ),
        Refused::NoTombstone { chain, member } => (
            "A member has not applied the repository's tombstone",
            json!({ "chain": chain.to_string(), "member": &**member }),
        ),
        Refused::Changing { chain, member } => {
            ("A member is in a group change", json!({ "chain": chain.to_string(), "member": &**member }))
        }
        Refused::Unanswered { chain, member } => {
            ("A member did not answer", json!({ "chain": chain.to_string(), "member": &**member }))
        }
    };
    let mut body = json!({ "message": message, "documentation_url": "graftyard" });
    if let Value::Object(m) = v {
        body.as_object_mut().expect("an object").extend(m);
    }
    Reply::json(409, body)
}
