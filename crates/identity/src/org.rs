//! What an org's `Authz` chain holds beyond memberships and grants (`design/SHARED.md`, "Event types" and "Identity
//! and tokens"; `build/BUILD-PLAN.md`, M3-WP3): teams, the org policy, invitations, and, on the install's own chain,
//! `InstanceAuth`. Invitations are also the repository chain's (an outside collaborator's), so their types live here.

use std::collections::BTreeSet;
use std::time::Duration;

use graftyard_raft::Enc;
use graftyard_types::{AccountId, DbId, Digest};
use serde::{Deserialize, Serialize};
use smallvec::SmallVec;

use crate::agents::WorkspaceMode;
use crate::apps::{self, Url};
use crate::authz::{OrgRole, RepoPermission};
use crate::credential::UserId;
use crate::enc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct TeamId(pub DbId);

/// A team and its members. `Created` takes the next id of the org's block.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TeamEvent {
    Created { team: TeamId, name: Box<str> },
    Member { team: TeamId, user: UserId, on: bool },
    Deleted { team: TeamId },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamRow {
    pub name: Box<str>,
    pub members: BTreeSet<UserId>,
}

/// The org policy rows `authorize` reads [inference: SHARED lists base permission and SSO enforcement among the org
/// policies and names `OrgPolicy` without its fields; rulesets, residency, custom roles, webhooks, and secrets are
/// later packages']. Every `Policy` entry carries the whole record.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrgPolicy {
    /// What every member may do on every org repository.
    pub base_permission: Option<RepoPermission>,
    /// Access through membership needs the org in the principal's `sso_orgs`.
    pub sso_enforced: bool,
    /// AM1-WP2: Graftyard-run tasks may be created in the org's repositories. Off by default. Written by
    /// `AuthzEvent::OrgAgents` and stored in the fold's `AgentRows`, so a `Policy` record's shape stays M3-WP3's: read
    /// the whole policy through `AuthzRead::policy`.
    #[serde(skip)]
    pub agents_enabled: bool,
    /// AM1-WP2: where the org's agents work, `Fork` (into `<org>-agents`) by default. Stored as `agents_enabled` is.
    #[serde(skip)]
    pub agents_workspace: WorkspaceMode,
    /// AM4-WP3: `graft-mcp` serves Code Mode (`/codemode`) for the org's repositories. Off by default. Written by
    /// `AuthzEvent::CodeMode` (format 0x12.17) and stored in the fold's `CodeModeRows`, as `agents_enabled` is.
    #[serde(skip)]
    pub code_mode: bool,
    /// M7-WP10: every member and outside collaborator needs a second factor (GHES's "Require two-factor
    /// authentication"). Off by default. Written by `AuthzEvent::TwoFactorRequired` (format 0x12.19) and stored in the
    /// fold's `TwoFactorRows`, as `code_mode` is.
    #[serde(skip)]
    pub two_factor_required: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct InvitationId(pub DbId);

/// A pending invitation lapses at `expires`, 7 days after `Sent` [unverified for GitHub's repository invitations].
pub const INVITATION_TTL: Duration = Duration::from_secs(7 * 86_400);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Invitee {
    User(UserId),
    /// Org invitations only: the user who verifies the email accepts.
    Email(Digest),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum InvitationGrant {
    Repo(RepoPermission),
    Org { role: OrgRole, teams: SmallVec<[TeamId; 2]> },
}

/// SHARED's `InvitationEvent`. `inviter` is SHARED's `Actor`, cut to the account that sent it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum InvitationEvent {
    Sent {
        id: InvitationId,
        invitee: Invitee,
        grant: InvitationGrant,
        inviter: Option<AccountId>,
        expires: graftyard_types::Timestamp,
    },
    Accepted {
        id: InvitationId,
    },
    Declined {
        id: InvitationId,
    },
    Cancelled {
        id: InvitationId,
        actor: Option<AccountId>,
    },
}

/// A pending invitation: `Sent` until it is accepted, declined, cancelled, or lapses at `expires`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InvitationRow {
    pub invitee: Invitee,
    pub grant: InvitationGrant,
    pub inviter: Option<AccountId>,
    pub expires: graftyard_types::Timestamp,
}

/// Install scope only (SHARED, "Instance sign-in in installs"). Secrets inside the configs are ciphertext.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum InstanceAuth {
    #[default]
    Builtin,
    Saml(SamlConfig),
    Oidc(OidcConfig),
    Ldap(LdapConfig),
    /// M7-WP14, Authz format 0x12.24: `Saml` with the attribute GHES reads the username from first
    /// (`design/SHARED.md`, "Instance SAML"), as `StoredWith` is `Stored` with fields. The edge writes it for every
    /// SAML config it is sent; `Saml` stays readable.
    SamlWith {
        config: SamlConfig,
        username_attribute: Option<Box<str>>,
    },
    /// M7-WP14, Authz format 0x12.26: GHES's LDAP sign-in (`design/SHARED.md`, "Instance LDAP";
    /// `crate::ldap`). The edge writes it for every LDAP config it is sent; the bare `Ldap` stays readable.
    LdapWith(Box<LdapWithConfig>),
    /// F57, Authz format 0x12.29: `Oidc` with its client secret wrapped by `graft-ops` under `SecretsWrapKey`, so no
    /// fold or snapshot holds it in the clear. The edge writes it for every OIDC config it is sent; a bare `Oidc`
    /// committed before stays readable, and `decide` refuses a new one (`AuthzErr::BadRecord`).
    OidcWith(OidcWithConfig),
}

/// The OIDC client an install signs in through, its secret wrapped (`InstanceAuth::OidcWith`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OidcWithConfig {
    pub issuer: Url,
    pub client: Box<str>,
    pub secret: crate::sealed::Wrapped,
}

/// How the edge reaches the directory [doc: GHES 3.22's "Using LDAP", Encryption].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LdapEncryption {
    Plain,
    Ldaps,
    StartTls,
}

/// The directory a sign-in binds against. `bind_dn` is GHES's "Domain search user" (empty: an anonymous search
/// bind), and `bind_password` its password wrapped by `graft-ops` under `SecretsWrapKey`, so no fold holds it in the
/// clear. A sign-in searches each base for an entry whose `uid_attr` equals the login typed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LdapWithConfig {
    pub host: Box<str>,
    pub port: u16,
    pub encryption: LdapEncryption,
    pub bind_dn: Box<str>,
    pub bind_password: Option<crate::sealed::Wrapped>,
    pub bases: Vec<Box<str>>,
    pub uid_attr: Box<str>,
}

/// [inference: SHARED names the config types only.]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SamlConfig {
    pub sso_url: Url,
    pub issuer: Box<str>,
    /// The IdP's signing certificate, DER.
    pub certificate: Box<[u8]>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OidcConfig {
    pub issuer: Url,
    pub client: Box<str>,
    /// The client secret as the admin sent it: plaintext (F57). Only entries committed before Authz 0x12.29 hold one;
    /// `OidcWith` wraps it.
    pub secret: Box<[u8]>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LdapConfig {
    pub host: Box<str>,
    pub base: Box<str>,
}

/// How a sign-in proves who the user is. It must be the one the install's `InstanceAuth` names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SignInMethod {
    Password,
    Saml,
    Oidc,
    Ldap,
    /// `graftyard admin bootstrap`'s one-time sign-in link, which works whatever `InstanceAuth` says, so the first
    /// site admin can configure it.
    Link,
}

impl InstanceAuth {
    pub fn method(&self) -> SignInMethod {
        match self {
            InstanceAuth::Builtin => SignInMethod::Password,
            InstanceAuth::Saml(_) | InstanceAuth::SamlWith { .. } => SignInMethod::Saml,
            InstanceAuth::Oidc(_) | InstanceAuth::OidcWith(_) => SignInMethod::Oidc,
            InstanceAuth::Ldap(_) | InstanceAuth::LdapWith(_) => SignInMethod::Ldap,
        }
    }

    /// The SAML config and its username attribute, when the install signs in with SAML.
    pub fn saml(&self) -> Option<(&SamlConfig, Option<&str>)> {
        match self {
            InstanceAuth::Saml(c) => Some((c, None)),
            InstanceAuth::SamlWith { config, username_attribute } => Some((config, username_attribute.as_deref())),
            _ => None,
        }
    }

    /// Whether a sign-in by `m` is the one this install takes.
    pub fn admits(&self, m: SignInMethod) -> bool {
        m == SignInMethod::Link || m == self.method()
    }
}

/// The accounts `Genesis` and the CLI create sit in cell block 0, which `Ids` never leases (`IdsFold::new`), so no
/// user, org, or enterprise has one: only such an account's `Authz` chain is the install's own [inference: the CLI's
/// install account is `DbId::pack(0, 0, 1)`; `Genesis.account` is whatever it names].
pub fn is_install_account(a: AccountId) -> bool {
    a.0.block() == 0
}

// ---- canonical encodings ----

pub(crate) fn team_event(e: &mut Enc, t: &TeamEvent) {
    match t {
        TeamEvent::Created { team, name } => {
            e.u8(0);
            enc::db(e, team.0);
            e.str(name);
        }
        TeamEvent::Member { team, user, on } => {
            e.u8(1);
            enc::db(e, team.0);
            enc::account(e, user.0);
            e.u8(u8::from(*on));
        }
        TeamEvent::Deleted { team } => {
            e.u8(2);
            enc::db(e, team.0);
        }
    }
}

pub(crate) fn policy(e: &mut Enc, p: &OrgPolicy) {
    e.option(p.base_permission.as_ref(), |e, b| e.u8(*b as u8));
    e.u8(u8::from(p.sso_enforced));
}

fn invitee(e: &mut Enc, i: &Invitee) {
    match i {
        Invitee::User(u) => {
            e.u8(0);
            enc::account(e, u.0);
        }
        Invitee::Email(d) => {
            e.u8(1);
            e.0.extend_from_slice(&d.0);
        }
    }
}

fn grant(e: &mut Enc, g: &InvitationGrant) {
    match g {
        InvitationGrant::Repo(p) => {
            e.u8(0);
            e.u8(*p as u8);
        }
        InvitationGrant::Org { role, teams } => {
            e.u8(1);
            e.u8(*role as u8);
            e.count(teams.len());
            for t in teams {
                enc::db(e, t.0);
            }
        }
    }
}

pub fn invitation_event(e: &mut Enc, i: &InvitationEvent) {
    let id = |e: &mut Enc, id: &InvitationId| enc::db(e, id.0);
    match i {
        InvitationEvent::Sent { id: x, invitee: who, grant: g, inviter, expires } => {
            e.u8(0);
            id(e, x);
            invitee(e, who);
            grant(e, g);
            e.option(inviter.as_ref(), |e, a| enc::account(e, *a));
            enc::at(e, *expires);
        }
        InvitationEvent::Accepted { id: x } => {
            e.u8(1);
            id(e, x);
        }
        InvitationEvent::Declined { id: x } => {
            e.u8(2);
            id(e, x);
        }
        InvitationEvent::Cancelled { id: x, actor } => {
            e.u8(3);
            id(e, x);
            e.option(actor.as_ref(), |e, a| enc::account(e, *a));
        }
    }
}

pub(crate) fn instance_auth(e: &mut Enc, a: &InstanceAuth) {
    match a {
        InstanceAuth::Builtin => e.u8(0),
        InstanceAuth::Saml(c) => {
            e.u8(1);
            apps::url(e, &c.sso_url);
            e.str(&c.issuer);
            e.bytes(&c.certificate);
        }
        InstanceAuth::Oidc(c) => {
            e.u8(2);
            apps::url(e, &c.issuer);
            e.str(&c.client);
            e.bytes(&c.secret);
        }
        InstanceAuth::Ldap(c) => {
            e.u8(3);
            e.str(&c.host);
            e.str(&c.base);
        }
        InstanceAuth::SamlWith { config: c, username_attribute } => {
            e.u8(4);
            apps::url(e, &c.sso_url);
            e.str(&c.issuer);
            e.bytes(&c.certificate);
            e.option(username_attribute.as_ref(), |e, a| e.str(a));
        }
        InstanceAuth::LdapWith(c) => {
            e.u8(5);
            e.str(&c.host);
            e.u16(c.port);
            e.u8(c.encryption as u8);
            e.str(&c.bind_dn);
            e.option(c.bind_password.as_ref(), |e, w| {
                e.u8(w.slot);
                e.0.extend_from_slice(&w.nonce);
                e.bytes(&w.ciphertext);
            });
            e.count(c.bases.len());
            for b in &c.bases {
                e.str(b);
            }
            e.str(&c.uid_attr);
        }
        InstanceAuth::OidcWith(c) => {
            e.u8(6);
            apps::url(e, &c.issuer);
            e.str(&c.client);
            e.u8(c.secret.slot);
            e.0.extend_from_slice(&c.secret.nonce);
            e.bytes(&c.secret.ciphertext);
        }
    }
}
