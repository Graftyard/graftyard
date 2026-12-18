//! A repository's deploy keys (`design/SHARED.md`, `rest:deploy-keys`; `decisions/DECISIONS.md`, "`deploy-keys`").
//!
//! - **Rows.** `RepoEvent::DeployKey` (tag `DEPLOY_KEY_TAG`) writes the core `deploy_key` row keyed by fingerprint, a
//!   `DeployKeyRecord`: the key's text, title, `read_only`, who added it and when. `record: None` deletes it. The
//!   fingerprint's `Tokens` row (`AddSshKey { repo: Some(repo) }`) is the commit point and makes a fingerprint one
//!   key on the install; this row says what the key may do here, and `authorize` reads it through `RepoAccess`.
//! - **Commands.** `IssueOp::AddDeployKey` and `DeleteDeployKey`, admin only (an App needs `administration: write`,
//!   and an `Agent` is refused, as DESIGN's agent rules name deploy-key edits).
//! - **Pushes.** A push under `Credential::DeployKey` is its own form, `REPO_FORMAT_DEPLOY_KEYS`: 32.26's layout with
//!   credential tag 4.
//! - **Format** (`REPO_FORMAT_DEPLOY_KEYS`): main's newest repository format plus one when this merges
//!   (`decisions/DECISIONS.md`, "`format-order`"). No earlier command takes it, so every earlier entry keeps its bytes.

use graftyard_fold::{Read, Rows, Val};
use graftyard_identity::{Fingerprint, RepoPermission};
use graftyard_raft::Format;
use graftyard_types::{AccountId, Timestamp};
use serde::{Deserialize, Serialize};

use crate::repo::RepoEvent;
use crate::tiers::{get_rec, put_rec};

/// `IssueOp::AddDeployKey`, `DeleteDeployKey`, `RepoEvent::DeployKey`, and a push under a deploy key.
pub const REPO_FORMAT_DEPLOY_KEYS: Format = Format { family: 0x20, version: 69 };
/// `RepoEvent::DeployKey`'s wire tag: the next after main's last when this merges.
pub const DEPLOY_KEY_TAG: u8 = 63;
/// Deploy keys per repository [guess: GHES documents none].
pub const DEPLOY_KEYS_MAX: usize = 1_000;
/// A title's length [guess: GHES documents none; a user key's title is free text too].
pub const TITLE_MAX: usize = 1_024;

/// The core `deploy_key` row.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeployKeyRecord {
    /// The public key as GitHub keeps it: its type and base64 blob, without a comment.
    pub key: Box<str>,
    pub title: Box<str>,
    pub read_only: bool,
    /// Who added it: the actor its pushes name, as GitHub names a deploy key's adder as its pusher.
    pub added_by: AccountId,
    pub created: Timestamp,
}

impl DeployKeyRecord {
    /// What the key may do on its repository: GHES's "deploy keys with write access can perform the same actions as
    /// an organization member with admin access".
    pub fn permission(&self) -> RepoPermission {
        if self.read_only { RepoPermission::Read } else { RepoPermission::Admin }
    }
}

fn key(fp: &Fingerprint) -> Vec<Val> {
    vec![Val::Blob(fp.0.to_vec().into())]
}

pub fn deploy_key(core: &(impl Read + ?Sized), fp: &Fingerprint) -> Option<DeployKeyRecord> {
    get_rec(core, "deploy_key", &key(fp))
}

/// Every deploy key of the repository, by fingerprint.
pub fn deploy_keys(core: &(impl Read + ?Sized)) -> Vec<(Fingerprint, DeployKeyRecord)> {
    core.prefix("deploy_key", &[])
        .into_iter()
        .filter_map(|(k, _)| match k.first() {
            Some(Val::Blob(b)) => {
                let fp = Fingerprint(b.as_ref().try_into().ok()?);
                Some((fp, deploy_key(core, &fp)?))
            }
            _ => None,
        })
        .collect()
}

pub(crate) fn write_core(w: &mut dyn Rows, ev: &RepoEvent) {
    if let RepoEvent::DeployKey { fingerprint, record, .. } = ev {
        match record {
            Some(r) => put_rec(w, "deploy_key", key(fingerprint), r),
            None => w.delete("deploy_key", &key(fingerprint)),
        }
    }
}
