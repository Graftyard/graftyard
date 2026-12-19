//! A private or internal repository's Actions access level (`decisions/DECISIONS.md`, "`actions-access`"): who outside
//! the repository may use its actions and reusable workflows, GHES 3.22's `GET` and `PUT
//! /repos/{o}/{r}/actions/permissions/access`.
//!
//! - **Row.** `RepoEvent::ActionsAccess` (tag `ACTIONS_ACCESS_TAG`) writes the core `actions_access` row, an
//!   `AccessLevel`. No row reads as `AccessLevel::None`, GHES's default.
//! - **Command.** `IssueOp::SetActionsAccess`, admin only, for a private or internal repository (an App needs
//!   `administration: write`, and an `Agent` is refused, as DESIGN's agent rules name settings edits).
//! - **Readers.** `graftyard_actions::access::may_use` reads the row beside both repositories' `settings`; the edge's
//!   read gate rows carry it (`graftyard_api::hosted::TierRows::access_rows`), so the launch service and the reusable
//!   workflow planners have it without another read.
//! - **Format** (`REPO_FORMAT_ACTIONS_ACCESS`): main's newest repository format plus one when this merges
//!   (`decisions/DECISIONS.md`, "`format-order`"). No earlier command takes it, so every earlier entry keeps its bytes.

use graftyard_fold::{Read, Rows};
use graftyard_raft::Format;
use serde::{Deserialize, Serialize};

use crate::repo::RepoEvent;
use crate::tiers::{get_rec, put_rec};

/// `IssueOp::SetActionsAccess` and `RepoEvent::ActionsAccess`.
pub const REPO_FORMAT_ACTIONS_ACCESS: Format = Format { family: 0x20, version: 70 };
/// `RepoEvent::ActionsAccess`'s wire tag: the next after main's last when this merges.
pub const ACTIONS_ACCESS_TAG: u8 = 64;

/// GHES's `access_level`: how far outside the repository its actions and reusable workflows reach.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AccessLevel {
    /// Only workflows in this repository.
    #[default]
    None,
    /// Private repositories of the same user.
    User,
    /// Repositories of the same organization.
    Organization,
    /// Repositories of the same enterprise.
    Enterprise,
}

impl AccessLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            AccessLevel::None => "none",
            AccessLevel::User => "user",
            AccessLevel::Organization => "organization",
            AccessLevel::Enterprise => "enterprise",
        }
    }

    pub fn parse(s: &str) -> Option<AccessLevel> {
        [AccessLevel::None, AccessLevel::User, AccessLevel::Organization, AccessLevel::Enterprise]
            .into_iter()
            .find(|l| l.as_str() == s)
    }
}

/// The repository's level: its `actions_access` row, or `None` without one.
pub fn level(core: &(impl Read + ?Sized)) -> AccessLevel {
    get_rec(core, "actions_access", &[]).unwrap_or_default()
}

pub(crate) fn write_core(w: &mut dyn Rows, ev: &RepoEvent) {
    if let RepoEvent::ActionsAccess { level, .. } = ev {
        put_rec(w, "actions_access", Vec::new(), level);
    }
}
