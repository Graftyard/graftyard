//! A whole-install restore's step 4 on a repository chain (F385; `decisions/DECISIONS.md`, "`restore-reapply`"): an
//! outside collaborator removed or lowered after the cutoff stays removed or lowered on the restored install, and so
//! does a deploy key deleted after it.
//!
//! - **Command.** `RestoreAccessCmd`, `{"restoreAccess": ..}`, the operator's only (`CredentialShard::NONE`): the
//!   repository's commands that remove these (`IssueOp::RemoveCollaborator`, an invitation's grant,
//!   `IssueOp::DeleteDeployKey`) need an admin's or the collaborator's own credential, which the restore does not hold.
//! - **What it writes.** The event the repository's own change wrote, from the fold at the restore: `Collaborator` with
//!   no permission, or with the lower one, and `DeployKey` with no record. A row already gone, or already at or below
//!   the permission, writes nothing, so a rerun is a no-op. A permission is never raised: an add or a raise past the
//!   cutoff maps to nothing in `graftyard restore apply`.
//! - **Format** (`REPO_FORMAT_RESTORE_ACCESS`): main's newest repository format plus one when this merges
//!   (`decisions/DECISIONS.md`, "`format-order`"). It writes events members read since 32.6 and 32.69 and adds no tag,
//!   so the format guards the command alone. Only `graftyard restore apply` sends it, and only once `FormatsEnable`
//!   enabled it.

use graftyard_identity::{Fingerprint, RepoPermission};
use graftyard_raft::{Format, Record, TierSet};
use graftyard_types::{AccountId, CredentialShard};
use serde::{Deserialize, Serialize};
use smallvec::SmallVec;

use crate::repo::{RepoEvent, RepoScratch};

/// `RepoCmd::RestoreAccess`.
pub const REPO_FORMAT_RESTORE_ACCESS: Format = Format { family: 0x20, version: 71 };

/// The operator's re-applied removals, in the order the rows past the cutoff made them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoreAccessCmd {
    pub cred: CredentialShard,
    pub ops: Vec<RestoreAccess>,
}

/// One re-applied change. Wire tags: JSON by name; add a variant only at the end.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RestoreAccess {
    /// An outside collaborator's permission lowered to `to`, or removed with `None`.
    Collaborator { who: AccountId, to: Option<RepoPermission> },
    /// A deploy key deleted.
    DeployKey { fingerprint: Fingerprint },
}

/// Wire tags: JSON by name; add a variant only at the end.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RestoreAccessErr {
    /// Not the operator's credential.
    Forbidden,
}

impl Record for RestoreAccessCmd {
    fn encode(&self, out: &mut Vec<u8>) {
        out.push(0x52);
        graftyard_fold::canon::write(out, self);
    }
}

impl RestoreAccessCmd {
    pub fn tiers(&self) -> TierSet {
        TierSet::CORE
    }

    pub fn decide(&self, s: &RepoScratch<'_>) -> Result<SmallVec<[RepoEvent; 4]>, RestoreAccessErr> {
        if !self.cred.is_operator() {
            return Err(RestoreAccessErr::Forbidden);
        }
        let core = s.core();
        let mut evs = SmallVec::new();
        for op in &self.ops {
            match op {
                RestoreAccess::Collaborator { who, to } => {
                    let Some(now) = crate::issue_ops::collaborator(core, *who) else { continue };
                    if to.is_some_and(|t| t >= now) {
                        continue;
                    }
                    evs.push(RepoEvent::Collaborator { who: *who, permission: *to });
                }
                RestoreAccess::DeployKey { fingerprint } => {
                    if crate::deploy_keys::deploy_key(core, fingerprint).is_some() {
                        evs.push(RepoEvent::DeployKey { fingerprint: *fingerprint, record: None, actor: None });
                    }
                }
            }
        }
        Ok(evs)
    }
}
