//! The `Members` consumer's pure half (F62 group 9, Authz format 0x12.37; `decisions/DECISIONS.md`, "`memberships`").
//!
//! On an org's `Authz` leader, from its `MembersCursor`, `plan` names each user whose `Member` row changed in the
//! committed entries after the cursor, with the role the org's fold holds now: the user's whole state in this org,
//! never a delta, so a retried or replayed round writes the same row. The site commits `SetMembership` for each on the
//! user's own chain (`set_membership`), then `MembersCursor` on the org's (`cursor`), as `Counts` moves its cursor.

use std::collections::BTreeMap;

use graftyard_raft::{EntryBody, LogEntry};
use graftyard_types::{AccountId, CredentialShard, Index};

use crate::authz::{AuthzCmd, AuthzEvent, AuthzFold, AuthzOp, AuthzRead};
use crate::{AccountKind, OrgRole};

/// Entries one round reads at most [guess].
pub const BATCH: u64 = 100;

/// How soon after it applies entries a leader runs the consumer, so a membership reaches `/user/orgs` in seconds.
pub const MEMBERS_AFTER_MS: u64 = 1_000;

/// Each user whose `Member` row changed in `entries`, with `org`'s current role for it (`None` once it left), in user
/// order. Nothing on a chain that is not an org's. Before the first cursor every current member is planned from the
/// fold, whatever `entries` holds: an org older than the consumer may have archived the entries that added them.
pub fn plan(org: &AuthzFold, entries: &[LogEntry<AuthzEvent>]) -> BTreeMap<AccountId, Option<OrgRole>> {
    if org.opened != Some(AccountKind::Org) {
        return BTreeMap::new();
    }
    let mut out: BTreeMap<AccountId, Option<OrgRole>> = BTreeMap::new();
    if org.member_rows().cursor == Index(0) {
        out.extend(org.members.iter().map(|(u, r)| (u.0, Some(*r))));
    }
    let changed = entries
        .iter()
        .filter_map(|e| match &e.body {
            EntryBody::Events(evs) => Some(evs),
            _ => None,
        })
        .flatten()
        .filter_map(|ev| match ev {
            AuthzEvent::Member { user, .. } => Some(user.0),
            _ => None,
        })
        .map(|u| (u, org.members.get(&crate::UserId(u)).copied()));
    out.extend(changed);
    out
}

/// Whether `entries` hold nothing but the consumer's own `MembersCursor`, so a round owes no new cursor. An empty read
/// (entries archived past the member's log) is not: its cursor still moves, or the consumer would stop there.
pub fn only_cursors(entries: &[LogEntry<AuthzEvent>]) -> bool {
    !entries.is_empty()
        && entries.iter().all(|e| match &e.body {
            EntryBody::Events(evs) => evs.iter().all(|ev| matches!(ev, AuthzEvent::MembersCursor { .. })),
            _ => false,
        })
}

/// Whether the org's leader has entries the consumer has not read: its applied index is past the cursor.
pub fn owed(org: &AuthzFold, applied: Index) -> bool {
    org.opened == Some(AccountKind::Org) && applied > org.member_rows().cursor
}

/// The command that writes `org`'s membership row on the user's own chain.
pub fn set_membership(org: AccountId, role: Option<OrgRole>) -> AuthzCmd {
    AuthzCmd { cred: CredentialShard { account: None, key: None }, op: AuthzOp::SetMembership { org, role } }
}

/// The command that moves the org's cursor past `through`.
pub fn cursor(through: Index) -> AuthzCmd {
    AuthzCmd { cred: CredentialShard { account: None, key: None }, op: AuthzOp::MembersCursor { through } }
}
