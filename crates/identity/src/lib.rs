//! Identity: the `Ids` group and `DbId` blocks, the `Names` shards, the `Tokens` shards, and an owner's `Authz` chain.
//!
//! Milestone 1 built the minimal identity (`build/BUILD-PLAN.md`, M1-WP7; `decisions/DECISIONS.md`, "Milestone 1 builds
//! minimal identity"): login claims, `Account` rows, owner placement records and `RepoOwner`, an owner's `Authz`
//! record with admin grants and `RepoName` entries, and stored-token authentication. Milestone 3 adds App and OAuth app
//! records and their names (M3-WP1, `apps`), every token kind's routing and the short-lived codes (M3-WP2), each
//! account's login on its `account_shard` (F50), the `Audit` finisher's plans (`finish`), and the follow-ups the edge
//! sends after each commit point (`edge`). Every group is a
//! `graftyard_raft::Command` with its fold. Pure Rust: no Workers dependency, no clock and no randomness but what the
//! caller passes in.

mod access;
mod agents;
pub mod appauth;
mod apps;
pub mod audit;
mod authz;
mod cache;
mod compat;
mod credential;
pub mod edge;
pub mod email;
mod enc;
pub mod export_token;
pub mod factors;
pub mod finish;
pub mod glob;
pub mod gpg;
pub mod group_move;
mod identity;
mod ids;
pub mod ldap;
pub mod legacy;
pub mod lifeboat;
pub mod manifest;
pub mod members;
mod names;
pub mod oidc;
mod org;
mod overlay;
pub mod packages;
pub mod password;
mod placement;
pub mod purge;
pub mod saml;
pub mod scim;
pub mod sealed;
pub mod smime;
pub mod stateless;
pub mod tenant;
mod tokens;
pub mod webauthn;

pub use access::{
    Decision, ReadAction, RepoAccess, Visibility, WriteAction, app_permission, authorize, authorize_app,
    authorize_read, authorize_write, permission, site_admin, token_allows,
};
pub use agents::{AgentApp, AgentKind, SessionId, WorkspaceMode, install_account};
pub use apps::{
    APP_KEYS_MAX, Access, AppId, AppKey, AppPage, AppPages, AppRecord, CLIENT_SECRETS_MAX, ClientId, EventKind,
    InstallationId, OAUTH_TEXT_MAX, OAuthAppRecord, OAuthPage, OAuthPages, PermissionSet, RsaPublic, SecretHash,
    SecretMeta, Slug, Url, app_key_fingerprint, app_key_id, redirect_allowed,
};
pub use authz::{
    AccountKind, AccountTombstone, ActionsRows, ActionsSubstitution, AgentRows, AuthzCmd, AuthzErr, AuthzEvent,
    AuthzFold, AuthzMore, AuthzOp, AuthzOut, AuthzRead, AuthzScratch, CREATE_INIT_MAX, CodeModeRows, CursorRows,
    InstallationRow, InstallationState, MemberRows, NameEpoch, OrgRole, OrgRows, PendingFork, PendingForks,
    RETAIN_DELETED_MS, RepoEntry, RepoPermission, SITE_ADMIN_REASON_MAX, SubstitutionRows, TombstoneRows,
    TwoFactorRows, actions_row, sole_admin_of_requiring,
};
pub use cache::{IDENTITY_BUDGET_PER_ISOLATE, IdentityCache, Lookup, READ_CACHE, RequestClass};
pub use credential::{
    Actor, BaseRows, Credential, CredentialRefusal, IdentityDep, NetworkRows, OrgId, Own, Principal, UserId,
    WebSessionId, check_credential, credential_chains, session_hash,
};
/// What a `Release` dep carries (`IdentityDep::Release`), for crates that read deps without linking the release crate.
pub use graftyard_release::{ReleaseRows, RepoResetRow};
pub use identity::{
    ADMIN_AUDIT_MAX, AUDIT_KEEP, AccountCapture, AuditEvent, CredentialEvent, CredentialRef, GrantRow, IDENTITY_FORMAT,
    IDENTITY_FORMAT_V2, IDENTITY_FORMAT_V3, IDENTITY_FORMAT_V4, IDENTITY_FORMAT_V5, IDENTITY_FORMAT_V6,
    IDENTITY_FORMAT_V7, IDENTITY_FORMAT_V8, IDENTITY_FORMAT_V9, IDENTITY_FORMAT_V10, IDENTITY_FORMAT_V11,
    IDENTITY_FORMAT_V12, IDENTITY_FORMAT_V13, IDENTITY_FORMAT_V14, IDENTITY_FORMAT_V15, IDENTITY_FORMAT_V16,
    IDENTITY_FORMAT_V17, IdentityCmd, IdentityErr, IdentityEvent, IdentityFold, IdentityMore, IdentityOp, IdentityOut,
    IdentityScratch, McpGrant, McpRows, RecordAt, RestoreRemove, SessionEvent, SsoEvent, TOKEN_DESCRIPTION_MAX,
    ThreadId, ThreadRow, TokenMeta, UserRecord, UserRows, WatchRow, admin_audit_line, key_fingerprint,
};
pub use ids::{IdBlock, IdCursor, IdsCmd, IdsErr, IdsEvent, IdsFold, IdsScratch};
pub use manifest::{ManifestCode, ManifestRows};
pub use names::{
    AccountRow, ClientRoute, CursorPart, ForkRows, Login, LoginKey, LoginRow, NAME_SHARDS, NameError, NameKey,
    NamesCmd, NamesErr, NamesEvent, NamesFold, NamesMore, NamesOp, NamesOut, NamesRead, NamesScratch, PurgedRows,
    RESERVED, RESERVED_NEW, RESERVED_REGISTRY, RepoName, RepoNameKey, Shortcode, SlugRow, account_shard, name_shard,
};
pub use org::{
    INVITATION_TTL, InstanceAuth, InvitationEvent, InvitationGrant, InvitationId, InvitationRow, Invitee, LdapConfig,
    LdapEncryption, LdapWithConfig, OidcConfig, OidcWithConfig, OrgPolicy, SamlConfig, SignInMethod, TeamEvent, TeamId,
    TeamRow, is_install_account,
};
pub use placement::{copy_needed, move_copy_needed, validate_record};
pub use tokens::{
    AUTHORIZATION_CODE_TTL, CodeKind, CodeRow, DEVICE_CODE_TTL, Ed25519Public, Family, Fingerprint, GrantId, Jti, Kid,
    OpaqueToken, RedrawExhausted, RepoScope, SAML_ASSERTION_TTL, SHARDS_PER_FAMILY, SIGN_IN_LINK_TTL, ScopeSet,
    SshKeyRow, TOKEN_SHARDS, TokenError, TokenFields, TokenKind, TokenRow, TokensCmd, TokensErr, TokensEvent,
    TokensFold, TokensMore, TokensOp, TokensRead, TokensScratch, VerifyingKeyRow, WriteScope, acts_on_account,
    code_hash, draw_device_code, draw_secret, draw_secret_on, family_of, fingerprint_shard, jti_shard, lifeboat_shard,
    scope_allows, shard_of_hash, token_shard,
};

use graftyard_raft::Format;

/// Stored formats of the identity groups' commands and events. `crates/raft` uses family 0 and the test and
/// register folds family 1; no registry of family numbers exists yet, so these are this crate's choice.
pub const NAMES_FORMAT: Format = Format { family: 0x10, version: 1 };
pub const TOKENS_FORMAT: Format = Format { family: 0x11, version: 1 };
pub const AUTHZ_FORMAT: Format = Format { family: 0x12, version: 1 };
pub const IDS_FORMAT: Format = Format { family: 0x13, version: 1 };
/// Reserved for F404, the `Ids` family's `Archived`, which archives and truncates its log by `LOG_KEEP` (M8-WP10,
/// 2026-12-19): no op takes it and no member reads it until F404 lands, so `workers/site/formats.txt` does not list it
/// yet.
pub const IDS_FORMAT_V2: Format = Format { family: 0x13, version: 2 };
/// Milestone 3's formats: every command that writes an event Milestone 1 did not have. A member reads them once its
/// release lists them, and the edge sends them only once `FormatsEnable` enabled them (`design/SHARED.md`, "Record
/// formats and the two-release rule"). Milestone 1's commands keep version 1, so their entries are unchanged.
pub const NAMES_FORMAT_V2: Format = Format { family: 0x10, version: 2 };
pub const TOKENS_FORMAT_V2: Format = Format { family: 0x11, version: 2 };
pub const AUTHZ_FORMAT_V2: Format = Format { family: 0x12, version: 2 };
/// AM1-WP2's `AgentApp` rows and the org's agent settings. Sent only once `FormatsEnable` enabled it.
pub const AUTHZ_FORMAT_V3: Format = Format { family: 0x12, version: 3 };
/// The `Audit` consumer's cursor on `Authz` chains (`crate::audit`), which finishes transfers and enterprise changes.
/// Read and enabled on the same terms as version 2.
pub const AUTHZ_FORMAT_V4: Format = Format { family: 0x12, version: 4 };
/// F59: `AuthzOp::CreateRepoWith`, whose entry also records `AuthzEvent::RepoCreate` so the `Audit` consumer can
/// finish or abort the create, and `AuthzOp::AbortCreate`, the abort's release of the name. Read and enabled on the
/// same terms as version 2. Versions 5 to 10 are other work's.
pub const AUTHZ_FORMAT_V11: Format = Format { family: 0x12, version: 11 };
/// M4-WP3: the owner's `SealKey`s and its org Actions secrets and variables (`AuthzOp::PutSealKey` to
/// `DeleteOrgVariable`, `AuthzEvent::SealKey`, `OrgSecret`, `OrgVariable`). Read and enabled on the same terms as
/// version 2.
pub const AUTHZ_FORMAT_V12: Format = Format { family: 0x12, version: 12 };
/// `app-hook-config`: `AuthzOp::SetAppHook`, `PATCH /app/hook/config`'s patch of an App's webhook and secret. It writes
/// only `AuthzEvent::App`, which members read since version 2, so the format guards the op alone. Read and enabled on
/// the same terms as version 2.
pub const AUTHZ_FORMAT_V13: Format = Format { family: 0x12, version: 13 };
/// `gh-token`: `AuthzOp::Install` of the Actions App on an owner (`crate::authz::actions_row`), which `acquirejob`
/// commits before it mints the owner's first job token. It writes only `AuthzEvent::Installation`, which members read
/// since version 2; the format guards `decide`'s rule for it, which needs no `Names` route and no App record. Read and
/// enabled on the same terms as version 2.
pub const AUTHZ_FORMAT_V14: Format = Format { family: 0x12, version: 14 };
/// BF-76 (`pin-map`): `AuthzOp::SetActionsSubstitution` and `AuthzEvent::ActionsSubstitution`, an org's tag
/// substitution and approved pin-map digest. Read and enabled on the same terms as version 2.
pub const AUTHZ_FORMAT_V15: Format = Format { family: 0x12, version: 15 };
/// AM3-WP2a: `AuthzOp::CreateFork` and `AuthzEvent::ForkCreate`, a fork's create with its parent and network
/// (`build/BUILD-PLAN.md`, AM3-WP2a). Read and enabled on the same terms as version 2.
pub const AUTHZ_FORMAT_V16: Format = Format { family: 0x12, version: 16 };
/// AM4-WP3: `AuthzOp::SetCodeMode` and `AuthzEvent::CodeMode`, an org's `OrgPolicy.code_mode` (`decisions/DECISIONS.md`,
/// "`codemode-own-lane`"). Read and enabled on the same terms as version 2.
pub const AUTHZ_FORMAT_V17: Format = Format { family: 0x12, version: 17 };
/// M7-WP13: a site admin's account delete and undelete and repository undelete (`AuthzOp::DeleteAccount`,
/// `UndeleteAccount`, `UndeleteRepo`; `AuthzEvent::Deleted` and `Undeleted`, canonical tags 11 and 12, which M3 kept
/// for them). Read and enabled on the same terms as version 2. No entry before it holds an account tombstone, so the
/// refusals it adds bind only entries after its first `Deleted` (`decisions/DECISIONS.md`, "`site-admin`").
pub const AUTHZ_FORMAT_V18: Format = Format { family: 0x12, version: 18 };
/// M7-WP10: `AuthzOp::SetTwoFactorRequired` and `AuthzEvent::TwoFactorRequired`, an org's
/// `OrgPolicy.two_factor_required`. Read and enabled on the same terms as version 2.
pub const AUTHZ_FORMAT_V19: Format = Format { family: 0x12, version: 19 };
/// M7-WP6: `AuthzOp::Legacy` and `AuthzEvent::Legacy`, an import's `legacy_id` rows for accounts, teams, and
/// repositories on the importing owner's chain (`crate::legacy`). Read and enabled on the same terms as version 2.
pub const AUTHZ_FORMAT_V20: Format = Format { family: 0x12, version: 20 };
/// AM3-WP6: the GitHub App manifest flow (`crate::manifest`), `AuthzOp::PutManifestApp` and `ConvertManifest` and the
/// one-hour code's row, `AuthzEvent::ManifestCode`. Read and enabled on the same terms as version 2.
pub const AUTHZ_FORMAT_V21: Format = Format { family: 0x12, version: 21 };
/// M7-WP14 residency (`decisions/DECISIONS.md`, "`residency`"): `AuthzOp::ReserveTransferResident`, a transfer's
/// commit point refused `AuthzErr::Residency` across a residency boundary, and `AuthzOp::CreateDetachedFork`, a fork
/// whose network is its own id. Read and enabled on the same terms as version 2.
pub const AUTHZ_FORMAT_V22: Format = Format { family: 0x12, version: 22 };
/// M7-WP3 (`decisions/DECISIONS.md`, "`tenant-app-keys`"): `AuthzOp::SetTenantAppKey` and `AuthzEvent::TenantAppKey`,
/// the key an owner's installations of a `GraftyardRun` App take JWTs of in managed mode (`crate::tenant`). Read and
/// enabled on the same terms as version 2.
pub const AUTHZ_FORMAT_V23: Format = Format { family: 0x12, version: 23 };
/// M7-WP14 (`design/SHARED.md`, "Instance SAML"): `SetInstanceAuth(InstanceAuth::SamlWith)`, a SAML config with its
/// username attribute. Read and enabled on the same terms as version 2.
pub const AUTHZ_FORMAT_V24: Format = Format { family: 0x12, version: 24 };
/// F324: AuthzOp::CreateForkPending and ForkDone, and AuthzEvent::ForkPending, a fork's pending row (crate::authz::PendingForks) from its commit point until its chain is created. Read and enabled on the same terms as version 2.
pub const AUTHZ_FORMAT_V25: Format = Format { family: 0x12, version: 25 };
/// M7-WP14's SCIM (`crate::scim`; `design/SHARED.md`, "SCIM"): `AuthzOp::SetScim`, `ScimPut` and `ScimHardDelete`
/// on the install's own chain, and their events. Read and enabled on the same terms as version 2.
pub const AUTHZ_FORMAT_V26: Format = Format { family: 0x12, version: 26 };
/// M7-WP14's container registry (`crate::packages`; `design/SHARED.md`, "Container registry"):
/// `AuthzOp::PutPackageManifest` and `DeletePackageManifest` on the owner's chain, and `AuthzEvent::Package`. Read and
/// enabled on the same terms as version 2.
pub const AUTHZ_FORMAT_V27: Format = Format { family: 0x12, version: 27 };
/// F227's S/MIME roots (`crate::smime`; `design/SHARED.md`, "S/MIME roots"): `AuthzOp::AddSmimeRoot` and
/// `RemoveSmimeRoot` on the install's own chain, and `AuthzEvent::SmimeRoot`. Read and enabled on the same terms as
/// version 2.
pub const AUTHZ_FORMAT_V28: Format = Format { family: 0x12, version: 28 };
/// F57: `SetInstanceAuth(InstanceAuth::OidcWith)`, an OIDC config whose client secret is `Wrapped`, and the activation
/// point of `decide`'s refusal of a bare `Oidc`: a `SetInstanceAuth(Oidc)` stays format 2, a release that reads this
/// format refuses it `BadRecord`, and an `Oidc` entry already committed replays unchanged, since followers' `check`
/// does not refuse it (`decisions/DECISIONS.md`, "`oidc-wrapped`"). Read and enabled on the same terms as version 2.
pub const AUTHZ_FORMAT_V29: Format = Format { family: 0x12, version: 29 };
/// F391: `AuthzOp::FreeingDeleted`, a create, fork, rename or transfer reservation that may take a name held `Deleted`,
/// as GHES frees a deleted repository's name at once; the deleted repository's tombstone moves to a by-id row
/// (`AuthzEvent::DeletedRepo`, `crate::authz::DeletedRows`), which the purge, the finisher and an undelete read. An op
/// committed before it is still refused `Taken` on such a name, so committed history replays unchanged (`decisions/
/// DECISIONS.md`, "`free-deleted-names`"). Read and enabled on the same terms as version 2.
pub const AUTHZ_FORMAT_V30: Format = Format { family: 0x12, version: 30 };
/// F62 group 4: `AuthzOp::PutOAuthAppPage`, an OAuth app's record with what the OAuth Apps settings page shows of it
/// (`AuthzEvent::OAuthPage`, `apps::OAuthPage`: description, homepage, created and updated times, and each client
/// secret's last eight characters). A record committed by `PutOAuthApp` before it has no page row and replays
/// unchanged (`decisions/DECISIONS.md`, "`oauth-app-page`"). Read and enabled on the same terms as version 2.
pub const AUTHZ_FORMAT_V31: Format = Format { family: 0x12, version: 31 };
/// F62 group 5: `AuthzOp::DeleteOwnAccount`, a user's delete of its own account from its settings page, writing the
/// same `AuthzEvent::Deleted` tombstone as a site admin's `DeleteAccount` (0x12.18), which the finisher, the read gate
/// and a site admin's undelete already read. Its refusals are its own op's, which no entry before it holds, so committed
/// history replays unchanged (`decisions/DECISIONS.md`, "`own-account`"). Read and enabled on the same terms as
/// version 2.
pub const AUTHZ_FORMAT_V32: Format = Format { family: 0x12, version: 32 };
/// F62 group 6: `AuthzOp::PutAppPage`, a GitHub App's record with what the GitHub Apps settings page shows of it
/// (`AuthzEvent::AppPage`, `apps::AppPage`: description, homepage, setup URL and its two flags, created and updated
/// times), and up to 25 private keys where `PutApp` takes two. Its refusals are its own op's, which no entry before it
/// holds, so committed history replays unchanged (`decisions/DECISIONS.md`, "`app-page`"). Read and enabled on the
/// same terms as version 2.
pub const AUTHZ_FORMAT_V33: Format = Format { family: 0x12, version: 33 };
/// F62 group 7: `AuthzOp::InstallApp`, the installations settings page's install and repository edits, `Install` with
/// GHES's owner-side refusals (a private App off its owner, a second installation of one App). Its refusals are its own
/// op's, which no entry before it holds, so committed history replays unchanged (`decisions/DECISIONS.md`,
/// "`install-page`"). Read and enabled on the same terms as version 2.
pub const AUTHZ_FORMAT_V34: Format = Format { family: 0x12, version: 34 };
/// Reserved for F404, the `Authz` family's `Archived`, which archives and truncates its log by `LOG_KEEP` (M8-WP10,
/// 2026-12-19): no op takes it and no member reads it until F404 lands, so `workers/site/formats.txt` does not list it
/// yet.
pub const AUTHZ_FORMAT_V35: Format = Format { family: 0x12, version: 35 };
/// F406, the account purge (`crate::purge`): a site admin's `{"early": true}` on a deleted account
/// (`AuthzOp::ExpediteDelete`, `AuthzEvent::Expedited`, which moves the tombstone's `retain_until` to the entry's
/// time), the operator's `ScrubMember` of a purged account's member and grant rows on another chain (existing `Member`
/// and `Grant` events), and the operator's `Purge` once the tombstone is due (`AuthzEvent::Purged`, the trailing
/// `purge::PurgeRows` after `MemberRows`), after which `decide` refuses every op but `Purge` and the cursors. Its
/// refusals are its own ops', which no entry before it holds, so committed history replays unchanged. Read and
/// enabled on the same terms as version 2.
pub const AUTHZ_FORMAT_V36: Format = Format { family: 0x12, version: 36 };
/// F62 group 9: the `Members` consumer's `MembersCursor` on an org's chain and `SetMembership` on each member's own
/// chain, which `/user/orgs` and `/user/repos` read. Both ops are the operator's and new, so no entry before it holds
/// one and committed history replays unchanged (`decisions/DECISIONS.md`, "`memberships`"). Read and enabled on the
/// same terms as version 2. The next Authz format is 0x12.38.
pub const AUTHZ_FORMAT_V37: Format = Format { family: 0x12, version: 37 };
/// The `Audit` consumer's cursor on `Names` and `Tokens` shards (`crate::audit`), M3's close. Read and enabled on the
/// same terms as version 2.
pub const NAMES_FORMAT_V3: Format = Format { family: 0x10, version: 3 };
/// AM3-WP2a: `NamesOp::RepoOwnerIn` and `NamesEvent::ForkOwner`, a fork's `RepoOwner` row with its network
/// (`build/BUILD-PLAN.md`, AM3-WP2a). Read and enabled on the same terms as version 2.
pub const NAMES_FORMAT_V4: Format = Format { family: 0x10, version: 4 };
/// F325: a `ClaimLogin` of a login in `names::RESERVED_NEW` (`saml`, `sso`), which `decide` refuses `Reserved`. A
/// claim committed before it is format 1 and replays as it was, since followers' `check` keeps `RESERVED` only; a
/// member that does not read this format answers such a claim `Unsupported`, so none commits on the old rule once the
/// edge sends it. Read on the same terms as version 2.
pub const NAMES_FORMAT_V5: Format = Format { family: 0x10, version: 5 };
/// M7-WP14's container registry: a `ClaimLogin` of `v2`, which `decide` refuses `Reserved` because `/v2/` is the
/// registry's on the install host (`names::RESERVED_REGISTRY`). The same terms as version 5: a claim committed before
/// it is format 1 and replays, and a member that does not read this format answers a new one `Unsupported`.
pub const NAMES_FORMAT_V6: Format = Format { family: 0x10, version: 6 };
/// Reserved for F404, the `Names` family's `Archived`, which archives and truncates its log by `LOG_KEEP` (M8-WP10,
/// 2026-12-19): no op takes it and no member reads it until F404 lands, so `workers/site/formats.txt` does not list it
/// yet.
pub const NAMES_FORMAT_V7: Format = Format { family: 0x10, version: 7 };
/// F406, the account purge (`crate::purge`): the operator's `NamesOp::ScrubAccount` and `NamesEvent::Scrubbed`, which
/// delete a purged account's login and email rows on the shard and its `Account`, `Placement` and `AccountLogin` rows,
/// so its login is free to claim, as GHES frees a deleted user's username. Its refusals are its own op's, which no
/// entry before it holds, so committed history replays unchanged. Read and enabled on the same terms as version 2.
pub const NAMES_FORMAT_V8: Format = Format { family: 0x10, version: 8 };
pub const TOKENS_FORMAT_V3: Format = Format { family: 0x11, version: 3 };
/// AM2-WP1: `StoreWith` of a `ghu_` from `token/scoped`, which may carry `repos` and an MCP grant's `grant` and
/// `write` (`TokenFields::fits_at`). Read and enabled on the same terms as version 2.
pub const TOKENS_FORMAT_V4: Format = Format { family: 0x11, version: 4 };
/// M6-WP3's `lifeboat-revoke`: `StoreLifeboat`, whose entry revokes every earlier lifeboat token of the account with
/// `TokensEvent::LifeboatRevoked`. Read and enabled on the same terms as version 2; the lifeboat token route answers
/// 503 until it is enabled.
pub const TOKENS_FORMAT_V5: Format = Format { family: 0x11, version: 5 };
/// M7-WP16: a token or code whose classic scopes are stored as it was asked (`ScopeSet::NAMED`). The bytes are
/// version 1's and 2's; the format only keeps a named set off the log until the edge enables it, after which a token
/// acts within its scopes (`decisions/DECISIONS.md`, "`classic-scopes`"). Read and enabled on the same terms as
/// version 2.
pub const TOKENS_FORMAT_V6: Format = Format { family: 0x11, version: 6 };
/// M7-WP14 (`design/SHARED.md`, "Instance SAML"): `PutCode` of a `CodeKind::SamlAssertion`, a SAML assertion's
/// replay row. Read and enabled on the same terms as version 2.
pub const TOKENS_FORMAT_V7: Format = Format { family: 0x11, version: 7 };
/// Reserved for F404, the `Tokens` family's `Archived`, which archives and truncates its log by `LOG_KEEP` (M8-WP10,
/// 2026-12-19): no op takes it and no member reads it until F404 lands, so `workers/site/formats.txt` does not list it
/// yet.
pub const TOKENS_FORMAT_V8: Format = Format { family: 0x11, version: 8 };
/// F406, the account purge (`crate::purge`): the operator's `TokensOp::ScrubAccount` and `TokensEvent::Scrubbed`,
/// which delete a purged account's token, field and lifeboat rows on the shard (a paired `ghu_` and `ghr_` together)
/// and move its SSH fingerprints to `ssh_removed`, so a fingerprint stays unique forever. Its refusals are its own
/// op's, which no entry before it holds, so committed history replays unchanged. Read and enabled on the same terms as
/// version 2.
pub const TOKENS_FORMAT_V9: Format = Format { family: 0x11, version: 9 };
