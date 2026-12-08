//! M7-WP14's SCIM provisioning rows on the install's own `Authz` chain (`design/SHARED.md`, "SCIM"; BF-86's SCIM
//! clause). GHES 3.22 keeps SCIM install-wide, behind one site setting, so the rows sit beside `InstanceAuth`:
//!
//! - `AuthzOp::SetScim { on }` is the site setting ("Enable SCIM configuration"); turning it on needs a SAML
//!   `InstanceAuth`, since GHES's SCIM "cannot mix" with LDAP or CAS.
//! - `AuthzOp::ScimPut` writes one provisioned user's row, keyed by its account: what the IdP sent, and `active`.
//!   `decide` refuses it while SCIM is off (`ScimOff`), for an `externalId` another account holds (`ScimTaken`, SCIM's
//!   409 `uniqueness`), and for an account hard-deprovisioned before (`ScimGone`).
//! - `AuthzOp::ScimHardDelete` is GHES's hard deprovision: the row is dropped and the account kept in `deleted`, so no
//!   later `ScimPut` brings it back.
//!
//! The edge carries out the rest of each deprovision (the `Account` row's suspension and the token revocations,
//! `workers/edge/src/scim.rs`). Format 0x12.26; the rows are `PendingForks`' trailing part, so a fold that never held
//! one keeps 0x12.25's bytes.

use std::collections::{BTreeMap, BTreeSet};

use graftyard_types::{AccountId, Timestamp};
use serde::{Deserialize, Serialize};

/// The longest `externalId`, `userName`, name part, or email a row keeps, in bytes, and the most emails [guess: an
/// IdP's identifiers and addresses are well under these; GHES documents no limit].
pub const SCIM_FIELD_MAX: usize = 256;
pub const SCIM_EMAILS_MAX: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScimEmail {
    pub value: Box<str>,
    pub primary: bool,
}

/// What the IdP sent for one user, as `ScimPut` carries it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScimProfile {
    pub external_id: Box<str>,
    pub user_name: Box<str>,
    pub display: Option<Box<str>>,
    pub given: Option<Box<str>>,
    pub family: Option<Box<str>>,
    pub emails: Vec<ScimEmail>,
    pub active: bool,
}

impl ScimProfile {
    /// Every field within `SCIM_FIELD_MAX`, at most `SCIM_EMAILS_MAX` emails, and a non-blank `externalId` and
    /// `userName` (GHES's `user` schema requires both).
    pub fn fits(&self) -> bool {
        let short = |s: &str| s.len() <= SCIM_FIELD_MAX;
        let opt = |s: &Option<Box<str>>| s.as_deref().is_none_or(short);
        !self.external_id.trim().is_empty()
            && !self.user_name.trim().is_empty()
            && short(&self.external_id)
            && short(&self.user_name)
            && opt(&self.display)
            && opt(&self.given)
            && opt(&self.family)
            && self.emails.len() <= SCIM_EMAILS_MAX
            && self.emails.iter().all(|e| short(&e.value))
    }
}

/// A provisioned user's row: the profile, and when `ScimPut` first and last wrote it (SCIM's `meta`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScimUser {
    pub profile: ScimProfile,
    pub created: Timestamp,
    pub modified: Timestamp,
}

/// The install's SCIM rows: the site setting, each provisioned user by account, and the accounts hard-deprovisioned;
/// then M7-WP14's container registry rows (format 0x12.27, `crate::packages`) as a trailing part, so a fold that never
/// held one keeps 0x12.26's bytes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScimRows {
    pub on: bool,
    pub users: BTreeMap<AccountId, ScimUser>,
    pub deleted: BTreeSet<AccountId>,
    pub more: crate::packages::PackageRows,
}

crate::compat::tail_serde!(ScimRows {
    on: bool,
    users: BTreeMap<AccountId, ScimUser>,
    deleted: BTreeSet<AccountId>,
} more: crate::packages::PackageRows);

impl ScimRows {
    /// The account another row holds `external_id` for, other than `except`.
    pub fn external_holder(&self, external_id: &str, except: AccountId) -> Option<AccountId> {
        self.users.iter().find(|(a, u)| **a != except && &*u.profile.external_id == external_id).map(|(a, _)| *a)
    }

    /// Whether `account` is provisioned and active: with SCIM on, the only users SAML signs in.
    pub fn active(&self, account: AccountId) -> bool {
        self.users.get(&account).is_some_and(|u| u.profile.active)
    }

    /// Whether `account` is SCIM's to suspend or delete: a site admin's own suspend and delete are refused for it, as
    /// GHES refuses them for a SCIM-provisioned user.
    pub fn manages(&self, account: AccountId) -> bool {
        self.on && (self.users.contains_key(&account) || self.deleted.contains(&account))
    }
}
