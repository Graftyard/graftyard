//! G32 (`decisions/DECISIONS.md`, "`deploy-keys`"; `design/SHARED.md`, `rest:deploy-keys`): GHES 3.22's `deploy-key`
//! object from a repository's `deploy_key` rows (`graftyard_git::deploy_keys`). The edge serves the routes
//! (`workers/edge/src/deploy_keys.rs`) only once repository format 32.69 is enabled.
//!
//! - **`id`** is the first 6 bytes of the fingerprint as a number, as `/user/keys` numbers a user's key [inference:
//!   GHES assigns ids from a sequence; a fingerprint is already unique on the install].
//! - **`added_by`** is the adder's login; **`last_used`** is null, since no use is recorded; **`enabled`** is true.

use graftyard_git::deploy_keys::DeployKeyRecord;
use graftyard_git::issue_ops::IssueErr;
use graftyard_identity::Fingerprint;
use serde_json::{Value, json};

use crate::view::Repo;
use crate::wire::{FieldError, Reply, iso, validation_error};

pub const DOC: &str = "rest/deploy-keys/deploy-keys#create-a-deploy-key";

/// A key's REST id: the first 6 bytes of its fingerprint.
pub fn key_id(fp: &Fingerprint) -> i64 {
    let mut b = [0u8; 8];
    b[2..].copy_from_slice(&fp.0[..6]);
    i64::from_be_bytes(b)
}

/// GHES's `deploy-key`.
pub fn deploy_key(r: &Repo<'_>, fp: &Fingerprint, rec: &DeployKeyRecord) -> Value {
    let id = key_id(fp);
    json!({
        "id": id, "key": &*rec.key,
        "url": format!("{}/repos/{}/{}/keys/{id}", r.host.api(), r.at.owner, r.at.name),
        "title": &*rec.title, "verified": true, "created_at": iso(rec.created), "read_only": rec.read_only,
        "added_by": r.dir.login(rec.added_by), "last_used": null, "enabled": true,
    })
}

/// GHES's 422 for a key it does not take: "key is invalid" or "key is already in use" [doc: GHES 3.22, `POST
/// /repos/{o}/{r}/keys` answers 422 "Validation failed"].
pub fn invalid(message: &str) -> Reply {
    let e = FieldError { resource: "PublicKey", field: "key", code: "custom" };
    Reply::json(422, validation_error(message, DOC, &[e]))
}

/// A refused `AddDeployKey` or `DeleteDeployKey`.
pub fn refused(e: &IssueErr) -> Reply {
    match e {
        IssueErr::Invalid(m) => invalid(m),
        e => crate::webhooks::refused(e),
    }
}
