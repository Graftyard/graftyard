//! F90 (`decisions/DECISIONS.md`, "`actions-access`"): GHES 3.22's `actions-workflow-access-to-repository`, a private
//! or internal repository's Actions access level (`graftyard_git::actions_access`). The edge serves `GET` and `PUT
//! /repos/{o}/{r}/actions/permissions/access` (`workers/edge/src/actions_access.rs`) only once repository format 32.70
//! is enabled.

use graftyard_git::actions_access::AccessLevel;
use graftyard_git::issue_ops::IssueErr;
use serde_json::{Value, json};

use crate::wire::Reply;

pub const DOC: &str = "rest/actions/permissions#set-the-level-of-access-for-workflows-outside-of-the-repository";

/// GHES's `actions-workflow-access-to-repository`.
pub fn access(level: AccessLevel) -> Value {
    json!({ "access_level": level.as_str() })
}

/// A `PUT` body's level, or GHES's 422 for one it does not take.
pub fn parse(body: &Value) -> Result<AccessLevel, Reply> {
    body["access_level"].as_str().and_then(AccessLevel::parse).ok_or_else(|| {
        Reply::error(422, "Invalid request.\n\nInvalid property /access_level: is not one of the allowed values.", DOC)
    })
}

/// A refused `SetActionsAccess`: 422 for a public repository, as GHES refuses the endpoint there.
pub fn refused(e: &IssueErr) -> Reply {
    match e {
        IssueErr::Invalid(m) => Reply::error(422, m, DOC),
        e => crate::webhooks::refused(e),
    }
}
