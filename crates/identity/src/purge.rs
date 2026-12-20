//! F406, the account purge's pure half (Authz 0x12.36, Identity 0x14.17, Names 0x10.8, Tokens 0x11.9).
//!
//! A deleted account's tombstone (`AuthzEvent::Deleted`) becomes a purge once its `retain_until` passes (`due`), or at
//! once after a site admin's `{"early": true}` (`AuthzOp::ExpediteDelete`). The site's driver then deletes or purges the
//! account's repositories, scrubs its rows from the other chains (`AuthzOp::ScrubMember` on each org it belonged to,
//! `NamesOp::ScrubAccount` and `TokensOp::ScrubAccount` on each shard that holds one), commits `Purge` on the account's
//! own `Identity` and `Authz` chains, and retires their members. `plan` names every command from the account's own two
//! folds; each decides to no events once it committed, so a retried or replayed round is a no-op.

use std::collections::{BTreeMap, BTreeSet};

use graftyard_types::{AccountId, ChainId, CredentialShard, Digest, NameShard, RepoId, Timestamp, TokenShard};
use serde::{Deserialize, Serialize};

use crate::authz::{AuthzCmd, AuthzFold, AuthzOp, AuthzRead, RepoEntry};
use crate::identity::{CredentialRef, IdentityCmd, IdentityFold, IdentityOp};
use crate::names::{LoginKey, NameKey, NamesCmd, NamesOp, RepoNameKey, account_shard, name_shard};
use crate::tokens::{Fingerprint, TokensCmd, TokensOp, fingerprint_shard, shard_of_hash};

/// The self-service delete's undo window: the edge sends `retain_until = now + OWN_DELETE_KEEP_MS` with
/// `AuthzOp::DeleteOwnAccount` [guess: two weeks to change one's mind; a site admin's delete keeps 90 days].
pub const OWN_DELETE_KEEP_MS: u64 = 14 * 86_400_000;

/// The purge's marker, the trailing part of `authz::MemberRows` on an `Authz` chain and of `factors::TokenRows` on an
/// `Identity` chain, so a fold that was never purged keeps its bytes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PurgeRows {
    pub purged: bool,
}

/// Whether the account's purge is due at `now`: it holds a tombstone whose `retain_until` has passed. A purged chain
/// stays due, since its members are retired after its `Purged` commits.
pub fn due(authz: &AuthzFold, now: Timestamp) -> bool {
    authz.tombstone().is_some_and(|t| now >= t.retain_until)
}

/// Everything the driver does for one account, read from its own `Authz` and `Identity` folds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    /// Every repository the account's chain holds under a `Live` name, which the driver deletes and purges.
    pub live_repos: Vec<(RepoNameKey, RepoId)>,
    /// Every repository the chain holds `Deleted`, by name or by F391's by-id row, which the driver purges.
    pub deleted_repos: Vec<RepoId>,
    /// The orgs the account belongs to (F62 group 9's `MemberRows`): `ScrubMember` on each org's chain.
    pub orgs: Vec<AccountId>,
    /// One `ScrubAccount` per `Names` shard that may hold a row of the account.
    pub names: Vec<(ChainId, NamesCmd)>,
    /// One `ScrubAccount` per `Tokens` shard that may hold a row of the account.
    pub tokens: Vec<(ChainId, TokensCmd)>,
    /// The final marker on the account's `Identity` chain.
    pub identity: IdentityCmd,
    /// The final marker on the account's `Authz` chain.
    pub authz: AuthzCmd,
}

/// The purge plan for `account`, whose current login is `login` (read from its `AccountLogin` row; `None` when it has
/// none). Keys are grouped by the shard they live on, so each shard gets one command.
pub fn plan(account: AccountId, authz: &AuthzFold, identity: &IdentityFold, login: Option<&LoginKey>) -> Plan {
    let ops = CredentialShard::NONE;
    let live_repos = authz
        .names
        .iter()
        .filter_map(|(k, e)| match e {
            RepoEntry::Live { repo, .. } => Some((k.clone(), *repo)),
            _ => None,
        })
        .collect();
    let mut deleted: BTreeSet<RepoId> = authz
        .names
        .values()
        .filter_map(|e| match e {
            RepoEntry::Deleted { repo, .. } => Some(*repo),
            _ => None,
        })
        .collect();
    deleted.extend(authz.deleted_rows().repos.keys().copied());
    let orgs = authz.member_rows().orgs.keys().copied().collect();

    let mut names: BTreeMap<NameShard, (Vec<LoginKey>, Vec<Digest>)> = BTreeMap::new();
    names.entry(account_shard(account)).or_default();
    if let Some(l) = login {
        names.entry(name_shard(&NameKey::Login(l.clone()))).or_default().0.push(l.clone());
    }
    for a in identity.email().addresses.keys() {
        let d = crate::email::email_digest(a);
        names.entry(name_shard(&NameKey::Email(d))).or_default().1.push(d);
    }
    let names = names
        .into_iter()
        .map(|(shard, (logins, emails))| {
            let op = NamesOp::ScrubAccount { account, logins, emails };
            (ChainId::Names(shard), NamesCmd { cred: ops, op })
        })
        .collect();

    let mut tokens: BTreeMap<TokenShard, (BTreeSet<[u8; 32]>, BTreeSet<Fingerprint>)> = BTreeMap::new();
    for c in identity.credentials.keys() {
        match c {
            CredentialRef::Token { hash, .. } => {
                tokens.entry(shard_of_hash(hash)).or_default().0.insert(*hash);
            }
            CredentialRef::SshKey(fp) => {
                tokens.entry(fingerprint_shard(fp)).or_default().1.insert(*fp);
            }
        }
    }
    for hash in identity.factors().more.more.more.tokens.keys() {
        tokens.entry(shard_of_hash(hash)).or_default().0.insert(*hash);
    }
    let tokens = tokens
        .into_iter()
        .map(|(shard, (hashes, fingerprints))| {
            let op = TokensOp::ScrubAccount {
                shard,
                account,
                hashes: hashes.into_iter().collect(),
                fingerprints: fingerprints.into_iter().collect(),
            };
            (ChainId::Tokens(shard), TokensCmd { cred: ops, op })
        })
        .collect();

    Plan {
        live_repos,
        deleted_repos: deleted.into_iter().collect(),
        orgs,
        names,
        tokens,
        identity: IdentityCmd { cred: ops, op: IdentityOp::Purge },
        authz: AuthzCmd { cred: ops, op: AuthzOp::Purge },
    }
}
