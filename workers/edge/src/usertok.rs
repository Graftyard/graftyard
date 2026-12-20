//! BF-31's tokens at the edge (`build/BUILD-PLAN.md`, M3-WP2): an App's user-to-server `ghu_` with its `ghr_`
//! refresh token, `grant_type=refresh_token`, and a fine-grained `github_pat_` scoped to one owner's repositories.
//!
//! - A `ghu_` and its `ghr_` commit in one `StorePair` entry on one `Tokens` shard, so revoking either revokes both
//!   (`TokensEvent::Revoked` applies to the pair). The `ghu_` lives 8 hours and the `ghr_` 6 months [doc: GitHub,
//!   "Refreshing user access tokens"; unverified for GHES 3.22].
//! - A refresh first revokes the old pair through the `ghr_` (the commit point: a `ghr_` is used once), then stores a
//!   new pair. An edge that dies between the two leaves the user signed out of that App, never with two live pairs.
//! - A `ghr_` is never a bearer credential, and a lapsed token is no caller (`usable`): `decide` sees no clock, so the
//!   edge checks `expires` when it authenticates, as for every stored token.
//! - A `github_pat_` is drawn and stored by `POST /api/graftyard/v1/user/tokens` (test installs stand in for the
//!   settings page, which is not built) under the caller's own stored token, so the leader's `acts_for` is the check.
//!   Its scope is its row's fields; every write's leader checks it (`graftyard_identity::token_allows`), and the REST
//!   repository reads check it here (`reaches`).
//! - M7-WP16: a `ghp_` or `gho_` stored with named classic scopes (Tokens 0x11.6) acts only within them. `classic_need`
//!   is what each REST route asks of one, from GHES 3.22's descriptions; `authenticate` refuses a token that lacks it
//!   before any read or commit, and `scope_refusal` answers it. A private repository's reads ask `repo` in
//!   `graftyard_identity::authorize_read`, and a push that changes `.github/workflows/` asks `workflow` (`workflow_push`).

use graftyard_identity::{
    Access, AppId, ClientId, OpaqueToken, PermissionSet, Principal, RepoScope, TokenFields, TokenKind,
};
use graftyard_types::{AccountId, ChainId, Timestamp};
use graftyard_wire::Reply;
use serde_json::{Value, json};
use worker::*;

use crate::Ctx;
use crate::ident::commit_system;

/// The test installs' stand-in for the fine-grained token settings page.
pub const TOKENS_PATH: &str = "/api/graftyard/v1/user/tokens";
/// A `ghu_`'s lifetime [doc: GitHub's 8 hours].
pub const USER_TOKEN_TTL_MS: u64 = 8 * 3_600_000;
/// A `ghr_`'s lifetime [doc: GitHub's 6 months, taken as 184 days].
pub const REFRESH_TOKEN_TTL_MS: u64 = 184 * 24 * 3_600_000;

/// Whether a stored row may authenticate a request: never a `ghr_`, and only before its `expires`.
pub fn usable(kind: Option<TokenKind>, expires: Option<Timestamp>, now: Timestamp) -> bool {
    kind != Some(TokenKind::Refresh) && expires.is_none_or(|e| e > now)
}

/// Whether the authenticated token reaches the repository for a read: a `github_pat_`'s `resource_owner` and
/// `repos`, as `token_allows` checks them for a write. `Some` is the reply: 404 for a private repository.
pub fn reaches(c: &Ctx<'_>, repo: &dyn graftyard_identity::RepoAccess) -> Option<Reply> {
    let f = c.token_fields.borrow();
    match graftyard_identity::token_allows(f.as_ref(), &[], repo) {
        graftyard_identity::Decision::Allow => None,
        graftyard_identity::Decision::Forbidden => {
            Some(Reply::error(403, "Resource not accessible by personal access token", "rest"))
        }
        graftyard_identity::Decision::Hidden => Some(Reply::not_found()),
    }
}

/// LR-3's review: the answer to a limited token (a `github_pat_` or an App's `ghu_`) on a route that makes a credential
/// for its account, or `None` (`graftyard_identity::acts_on_account`). 403, as GitHub answers a fine-grained token on
/// a route its permissions do not reach.
pub fn account_refusal(c: &Ctx<'_>) -> Option<Reply> {
    (!graftyard_identity::acts_on_account(c.token_fields.borrow().as_ref()))
        .then(|| Reply::error(403, "Resource not accessible by personal access token", "rest"))
}

fn rand_u64() -> u64 {
    let b = crate::rand10();
    u64::from_le_bytes(b[..8].try_into().expect("8"))
}

/// A `ghu_` and a `ghr_` on the same shard: the `ghr_` secret is redrawn onto the `ghu_`'s (`draw_secret_on`).
fn draw_pair() -> std::result::Result<(OpaqueToken, OpaqueToken), Reply> {
    let fam = graftyard_identity::Family::Na;
    let (s, _) = graftyard_identity::draw_secret(rand_u64, fam).map_err(|e| crate::api::unavailable(&e.to_string()))?;
    let u = OpaqueToken::new(TokenKind::UserToServer, s).ok_or_else(|| crate::api::unavailable("token kind"))?;
    let (rs, _) = graftyard_identity::draw_secret_on(rand_u64, u.shard(), 200_000)
        .ok_or_else(|| crate::api::unavailable("no refresh token landed on the user token's shard"))?;
    let r = OpaqueToken::new(TokenKind::Refresh, rs).ok_or_else(|| crate::api::unavailable("token kind"))?;
    Ok((u, r))
}

/// Stores a new `ghu_`/`ghr_` pair for `account` and the App, then lists the `ghu_` on the account's `Identity`
/// chain. Returns the OAuth answer's fields. The `ghu_` carries the App's `permissions` as its row's, so every write's
/// leader (`graftyard_identity::token_allows`) holds it to what both the user and the App may do (LR-3's review: it
/// carried none, so it acted with all of the user's rights) [doc: GHES 3.22, "Authenticating with a GitHub App on
/// behalf of a user": the token "can only access resources that both the user and the app can access"].
pub async fn issue_pair(
    c: &Ctx<'_>,
    account: AccountId,
    app: AppId,
    client: ClientId,
    permissions: PermissionSet,
) -> std::result::Result<Value, Reply> {
    let (u, r) = draw_pair()?;
    let now = crate::now().0;
    let fields =
        TokenFields { app: Some(app), client: Some(client), permissions: Some(permissions), ..TokenFields::default() };
    let cmd = json!({ "cred": { "account": null, "key": null }, "op": { "StorePair": {
        "user": u.hash(), "refresh": r.hash(), "account": account, "scopes": 1,
        "user_expires": now + USER_TOKEN_TTL_MS, "refresh_expires": now + REFRESH_TOKEN_TTL_MS, "fields": fields } } });
    let done = commit_system(c, ChainId::Tokens(u.shard()), cmd).await?;
    if done.get("ok").is_none() {
        return Err(crate::api::unavailable(&format!("the token pair did not commit: {}", done["refused"]["err"])));
    }
    let cred = graftyard_identity::CredentialRef::Token { hash: u.hash(), kind: TokenKind::UserToServer };
    crate::ident::list_credential(c, account, cred, &format!("App {}", client.as_str())).await;
    Ok(json!({
        "access_token": u.text(), "expires_in": USER_TOKEN_TTL_MS / 1000,
        "refresh_token": r.text(), "refresh_token_expires_in": REFRESH_TOKEN_TTL_MS / 1000,
        "token_type": "bearer", "scope": "",
    }))
}

/// `grant_type=refresh_token`: the `ghr_` is spent by revoking its pair, then a new pair is stored. A `ghr_` that is
/// unknown, revoked, lapsed, or another client's is `bad_refresh_token`.
pub async fn refresh(
    c: &Ctx<'_>,
    client: ClientId,
    app: AppId,
    permissions: PermissionSet,
    text: &str,
) -> std::result::Result<Value, Reply> {
    let bad = || {
        Reply::json(
            200,
            json!({ "error": "bad_refresh_token", "error_description": "The refresh token passed is incorrect or expired.",
                "error_uri": "https://docs.github.com/apps/managing-oauth-apps/troubleshooting-oauth-app-access-token-request-errors/#bad-refresh-token" }),
        )
    };
    let Ok(tok) = OpaqueToken::parse(text) else { return Err(bad()) };
    if tok.kind() != TokenKind::Refresh {
        return Err(bad());
    }
    let chain = ChainId::Tokens(tok.shard());
    let v = crate::system_read(c, chain, json!({ "token": graftyard_types::Digest(tok.hash()).hex() }))
        .await
        .map_err(|e| crate::api::unavailable(&e))?;
    let row = &v["token"];
    let account = row["account"].as_i64();
    let lapsed = row["expires"].as_u64().is_some_and(|e| e <= crate::now().0);
    let ours = row["fields"]["client"].as_str() == Some(client.as_str());
    let (Some(account), false, false, true) = (account, row["revoked"].as_bool().unwrap_or(true), lapsed, ours) else {
        return Err(bad());
    };
    let cmd = json!({ "cred": { "account": null, "key": null }, "op": { "Revoke": { "hash": tok.hash() } } });
    let done = commit_system(c, chain, cmd).await?;
    if done.get("ok").is_none() {
        // `AlreadyRevoked`: another refresh spent it first.
        return Err(bad());
    }
    issue_pair(c, AccountId(graftyard_types::DbId(account)), app, client, permissions).await
}

/// `POST /api/graftyard/v1/user/tokens` with `{"owner": login, "repositories": [name], "permissions": {"contents":
/// "read"}}`: a `github_pat_` for the caller, stored with `StoreWith` under the caller's own stored token. 201 with
/// the token text, shown once.
pub async fn create_fine_grained(c: &Ctx<'_>, req: &mut Request) -> Result<Reply> {
    let Some(who) = crate::authenticate(c, req).await? else {
        return Ok(Reply::error(401, "Requires authentication", "rest"));
    };
    let graftyard_identity::Actor::User(me) = who.actor else { return Ok(Reply::error(403, "Forbidden", "rest")) };
    if let Some(r) = account_refusal(c) {
        return Ok(r);
    }
    let body: Value = req.json().await.unwrap_or(Value::Null);
    let Some(owner) = body["owner"].as_str() else { return Ok(Reply::error(422, "owner is required", "rest")) };
    let Some(owner_id) = crate::account_of(c, owner).await.map_err(Error::RustError)? else {
        return Ok(Reply::not_found());
    };
    let mut repos = smallvec::SmallVec::new();
    for name in body["repositories"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        let Some(r) = crate::resolve(c, owner, name).await?.map_err(Error::RustError)? else {
            return Ok(Reply::error(422, &format!("no repository {owner}/{name}"), "rest"));
        };
        repos.push(r.id);
    }
    let mut perms = PermissionSet::default();
    for (k, v) in body["permissions"].as_object().into_iter().flatten() {
        let level = match v.as_str() {
            Some("read") => Access::Read,
            Some("write") => Access::Write,
            Some("admin") => Access::Admin,
            _ => return Ok(Reply::error(422, &format!("permission {k} has no level"), "rest")),
        };
        perms.0.insert(k.as_str().into(), level);
    }
    let fam = graftyard_identity::Family::Na;
    let (s, _) = graftyard_identity::draw_secret(rand_u64, fam).map_err(|e| e.to_string())?;
    let Some(tok) = OpaqueToken::new(TokenKind::FineGrained, s) else { return Ok(crate::api::unavailable("kind")) };
    let fields = TokenFields {
        resource_owner: Some(owner_id),
        repos: Some(if repos.is_empty() { RepoScope::All } else { RepoScope::Selected(repos) }),
        permissions: Some(perms),
        ..TokenFields::default()
    };
    let cmd = json!({ "cred": who.credential_shard(), "op": { "StoreWith": {
        "hash": tok.hash(), "kind": "FineGrained", "account": me.0, "scopes": 0, "expires": null, "fields": fields } } });
    let done = match commit_system(c, ChainId::Tokens(tok.shard()), cmd).await {
        Ok(d) => d,
        Err(x) => return Ok(x),
    };
    if let Some(e) = done.pointer("/refused/err") {
        return Ok(Reply::json(422, json!({ "message": format!("the token was refused: {e}") })));
    }
    let cred = graftyard_identity::CredentialRef::Token { hash: tok.hash(), kind: TokenKind::FineGrained };
    let title = body["name"].as_str().unwrap_or("fine-grained token");
    crate::ident::list_credential(c, me.0, cred, title).await;
    Ok(Reply::json(
        201,
        json!({ "token": tok.text(), "owner": owner, "id": graftyard_types::Digest(tok.hash()).hex() }),
    ))
}

/// What a REST route asks of a classic token stored with named scopes: any one of `scopes`, counting what each includes
/// (`ScopeSet::allows`). `doc` is the route's page, for the refusal's `documentation_url`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Need {
    pub scopes: &'static [&'static str],
    pub doc: &'static str,
}

const fn need(scopes: &'static [&'static str], doc: &'static str) -> Option<Need> {
    Some(Need { scopes, doc })
}

/// The classic scope a REST route needs, from GHES 3.22's descriptions ("OAuth app tokens and personal access tokens
/// (classic) need the ... scope"), for the routes this install serves; `None` asks nothing of the token here. An org's
/// members, teams, invitations and memberships ask `read:org` to read and `admin:org` to write, and an org's Actions
/// secrets and variables `admin:org` (`build/BUILD-PLAN.md`, M7-WP16). A private repository's reads and writes ask
/// `repo` through `authorize_read`, and creating one `repo` in `create_need`, since both depend on the repository.
pub fn classic_need(method: &Method, segs: &[&str]) -> Option<Need> {
    const KEYS: &str = "rest/users/keys";
    const GPG: &str = "rest/users/gpg-keys";
    const MEMBERS: &str = "rest/orgs/members";
    const TEAMS: &str = "rest/teams/teams";
    const SECRETS: &str = "rest/actions/secrets";
    const VARIABLES: &str = "rest/actions/variables";
    // `/repositories/{id}/...`, where a client lands after a rename's redirect (F408), asks what `/repos/{o}/{r}/...`
    // asks.
    if let ["repositories", _, tail @ ..] = segs {
        let by_name: Vec<&str> = ["repos", "", ""].into_iter().chain(tail.iter().copied()).collect();
        return classic_need(method, &by_name);
    }
    let read = matches!(method, Method::Get | Method::Head);
    match (method, segs) {
        (Method::Delete, ["repos", _, _]) => need(&["delete_repo"], graftyard_api::repos::DOC_DELETE),
        (_, ["user", "keys", ..]) if read => need(&["read:public_key"], KEYS),
        (Method::Post, ["user", "keys"]) => need(&["write:public_key"], KEYS),
        (Method::Delete, ["user", "keys", _]) => need(&["admin:public_key"], KEYS),
        (_, ["user", "gpg_keys", ..]) if read => need(&["read:gpg_key"], GPG),
        (Method::Post, ["user", "gpg_keys"]) => need(&["write:gpg_key"], GPG),
        (Method::Delete, ["user", "gpg_keys", _]) => need(&["admin:gpg_key"], GPG),
        (_, ["orgs", _, "actions", "secrets", ..]) => need(&["admin:org"], SECRETS),
        (_, ["orgs", _, "actions", "variables", ..]) => need(&["admin:org"], VARIABLES),
        (_, ["orgs", _, "members" | "memberships" | "invitations", ..] | ["user", "memberships", "orgs", ..]) => {
            need(if read { &["read:org"] } else { &["admin:org"] }, MEMBERS)
        }
        (_, ["orgs", _, "teams", ..]) => need(if read { &["read:org"] } else { &["admin:org"] }, TEAMS),
        // "this API requires at least `user` or `read:org` scope" [doc: GHES 3.22, `GET /user/orgs`].
        (Method::Get, ["user", "orgs"]) => {
            need(&["user", "read:org"], "rest/orgs/orgs#list-organizations-for-the-authenticated-user")
        }
        // A deployment write: `repo_deployment` or `repo` [doc: GHES 3.22, "Scopes for OAuth apps", `repo_deployment`].
        (_, ["repos", _, _, "deployments", ..]) if !read => {
            need(&["repo_deployment", "repo"], "rest/deployments/deployments")
        }
        // A write to a repository: `public_repo` or `repo`; a private one also needs `repo` to be seen at all.
        (_, ["repos", _, _, ..]) if !read => need(&["public_repo", "repo"], "rest/repos/repos"),
        // An App installation's repositories: `repo` [doc: GHES 3.22, "Add a repository to an app installation"].
        (Method::Put | Method::Delete, ["user", "installations", _, "repositories", _]) => {
            need(&["repo"], "rest/apps/installations")
        }
        // M7-WP14: SCIM's setup user's scope, or `admin:enterprise` as GHES also takes [doc: GHES 3.22, "Configuring
        // SCIM provisioning to manage users"].
        (_, ["scim", "v2", "enterprises", ..]) => {
            need(&["scim:enterprise", "admin:enterprise"], "rest/enterprise-admin/scim")
        }
        _ => None,
    }
}

/// `POST /user/repos` and `POST /orgs/{org}/repos`: `public_repo` or `repo` for a public repository, `repo` for a
/// private one [doc: GHES 3.22, both operations' descriptions].
pub fn create_need(private: bool, doc: &'static str) -> Need {
    Need { scopes: if private { &["repo"] } else { &["public_repo", "repo"] }, doc }
}

/// F265: a GraphQL mutation by a classic token stored with named scopes. Every mutation the edge serves writes one
/// repository, so it asks what a REST write to one asks: `public_repo` or `repo`; a private repository also needs
/// `repo` to be seen at all (`authorize_read`), and `createRepository` asks `create_need` [doc: GHES 3.22, "Scopes for
/// OAuth apps", `public_repo`: "read/write access to code ... for public repositories"].
pub const GRAPHQL_WRITE: Need = Need { scopes: &["public_repo", "repo"], doc: "graphql" };

/// GitHub's GraphQL answer to a token without the scope `field` needs: 200 with an `INSUFFICIENT_SCOPES` error naming
/// the scope asked and the scopes held, and the same headers as `scope_refusal` [measured on api.github.com by GitHub's
/// users, `cli/cli#12585` and `community#152306`: status 200, `X-Accepted-OAuth-Scopes`, and this message; unverified
/// for GHES 3.22]. No `data`: the operation does not run.
pub fn graphql_scope_refusal(field: &str, need: Need, have: graftyard_identity::ScopeSet, host: &str) -> Reply {
    let list = |v: &[&str]| v.iter().map(|s| format!("'{s}'")).collect::<Vec<_>>().join(", ");
    let message = format!(
        "Your token has not been granted the required scopes to execute this query. The '{field}' field requires one \
         of the following scopes: [{}], but your token has only been granted the: [{}] scopes. Please modify your \
         token's scopes at: https://{host}/settings/tokens.",
        list(&need.scopes[..1]),
        list(&have.names()),
    );
    Reply::json(200, json!({ "errors": [{ "type": "INSUFFICIENT_SCOPES", "message": message }] }))
        .with("x-accepted-oauth-scopes", graftyard_identity::ScopeSet::accepted(need.scopes))
        .with("x-oauth-scopes", have.header())
}

/// A push that changes a path under `.github/workflows/` needs `workflow`, as GitHub refuses one from an OAuth app or a
/// classic token without it [doc: GHES 3.22, "Scopes for OAuth apps", `workflow`]. `paths` are each update's changed
/// paths (`validate`'s detail).
pub const WORKFLOW_NEED: Need =
    Need { scopes: &["workflow"], doc: "apps/oauth-apps/building-oauth-apps/scopes-for-oauth-apps" };

/// Whether a push's changed paths touch `.github/workflows/`.
pub fn touches_workflows<'a>(mut paths: impl Iterator<Item = &'a str>) -> bool {
    paths.any(|p| p.starts_with(".github/workflows/"))
}

/// GHES's answer to a classic token without the scope a route needs: 403 with `X-Accepted-OAuth-Scopes` naming every
/// scope that would do and `X-OAuth-Scopes` naming the token's own [doc: GHES 3.22, "Scopes for OAuth apps", "the
/// headers ... `X-OAuth-Scopes` ... `X-Accepted-OAuth-Scopes`"; inference: the message, as `gh` reads only the
/// headers].
pub fn scope_refusal(need: Need, have: graftyard_identity::ScopeSet) -> Reply {
    let message = format!("This API operation needs the {} scope", need.scopes.join(" or "));
    Reply::error(403, &message, need.doc)
        .with("x-accepted-oauth-scopes", graftyard_identity::ScopeSet::accepted(need.scopes))
        .with("x-oauth-scopes", have.header())
}

// ---- F62: the token settings page, `/_t/ui/settings/tokens` ----

const DOC_TOKENS: &str = "authentication/keeping-your-account-and-data-secure/managing-your-personal-access-tokens";

/// The most repositories a fine-grained token selects, as the page says [doc: GitHub, "Managing your personal access
/// tokens": "select up to 50 repositories"].
const TOKEN_REPOS_MAX: usize = 50;
/// The latest expiry the page offers: a year and a day [inference: the page's custom date picker stops there].
const TOKEN_EXPIRY_MAX_MS: u64 = 366 * 24 * 3_600_000;

/// A page token's id: the first 6 bytes of its hash, as `crate::keys::key_id` makes an SSH key's.
pub(crate) fn token_id(hash: &[u8; 32]) -> i64 {
    let mut b = [0u8; 8];
    b[2..].copy_from_slice(&hash[..6]);
    i64::from_be_bytes(b)
}

pub(crate) fn invalid(resource: &str, field: &str, code: &str, message: &str) -> Reply {
    Reply::json(
        422,
        json!({ "message": "Validation Failed", "status": "422",
            "documentation_url": format!("https://docs.github.com/enterprise-server@3.22/{DOC_TOKENS}"),
            "errors": [{ "resource": resource, "field": field, "code": code, "message": message }] }),
    )
}

/// The page's personal access tokens, `ghp_` and `github_pat_`, among the account's listed credentials.
async fn page_tokens(c: &Ctx<'_>, me: AccountId) -> std::result::Result<Vec<([u8; 32], TokenKind, String)>, Reply> {
    let listed = crate::keys::credentials(c, me).await.map_err(|e| crate::api::unavailable(&e.to_string()))?;
    Ok(listed.into_iter().filter(|(_, k, _)| matches!(k, TokenKind::Pat | TokenKind::FineGrained)).collect())
}

/// The caller's account under its own web session, as `PUT /settings/password` asks: a token never manages tokens.
pub(crate) async fn session_account(
    c: &Ctx<'_>,
    req: &Request,
) -> Result<std::result::Result<(Principal, AccountId), Reply>> {
    let Some(who) = crate::authenticate(c, req).await? else {
        return Ok(Err(Reply::error(401, "Requires authentication", DOC_TOKENS)));
    };
    match (who.actor, &who.credential) {
        (graftyard_identity::Actor::User(me), graftyard_identity::Credential::Session(_)) => Ok(Ok((who, me.0))),
        _ => Ok(Err(Reply::error(403, "Tokens are managed only from a signed-in browser", DOC_TOKENS))),
    }
}

/// One stored token's row as the `Tokens` read answers it: its kind, expiry, scopes, fields, and whether it is live.
async fn token_row(c: &Ctx<'_>, hash: &[u8; 32]) -> std::result::Result<Option<Value>, String> {
    let chain = ChainId::Tokens(graftyard_identity::shard_of_hash(hash));
    let v = crate::system_read(c, chain, json!({ "token": graftyard_types::Digest(*hash).hex() })).await?;
    Ok(Some(v["token"].clone()).filter(|r| r.is_object() && r["revoked"] == Value::Bool(false)))
}

/// `Token` as the page reads it.
async fn token_json(
    c: &Ctx<'_>,
    hash: &[u8; 32],
    kind: TokenKind,
    title: &str,
    row: &Value,
    listing: Option<&graftyard_identity::factors::TokenListing>,
) -> Value {
    let iso = |t: Option<u64>| t.map(|t| graftyard_wire::time::iso(Timestamp(t)));
    let mut t = json!({
        "id": token_id(hash),
        "token_last_eight": listing.map_or("", |l| &l.meta.last_eight),
        // A token listed before Identity 0x14.15 has no listing; the epoch, as an SSH key's `created_at`.
        "created_at": iso(Some(listing.map_or(0, |l| l.created.0))),
        "expires_at": iso(row["expires"].as_u64()),
        // Nothing records a token's use [inference: a write per authenticated request would cost more than the page
        // gains].
        "last_used_at": null,
    });
    let extra = if kind == TokenKind::Pat {
        let scopes = serde_json::from_value(row["scopes"].clone()).unwrap_or(graftyard_identity::ScopeSet(1));
        json!({ "kind": "classic", "note": title, "scopes": scopes.names() })
    } else {
        let fields: TokenFields = serde_json::from_value(row["fields"].clone()).unwrap_or_default();
        let owner = match fields.resource_owner {
            Some(o) => crate::ident::login(c, o).await.unwrap_or_else(|| "ghost".into()),
            None => String::new(),
        };
        let (selection, repos) = match &fields.repos {
            Some(RepoScope::Selected(ids)) => {
                let names = futures_util::future::join_all(ids.iter().map(|id| async move {
                    let repo = crate::repo_by_id(c, *id).await.ok()?;
                    crate::api::repo_named(c, repo).await.map(|(o, n, _, _)| format!("{o}/{n}"))
                }))
                .await;
                ("selected", names.into_iter().flatten().collect())
            }
            _ => ("all", Vec::new()),
        };
        let level = |a: &Access| match a {
            Access::Read => "read",
            Access::Write => "write",
            Access::Admin => "admin",
        };
        let perms: serde_json::Map<String, Value> = fields
            .permissions
            .iter()
            .flat_map(|p| p.0.iter())
            .map(|(k, a)| (k.to_string(), Value::from(level(a))))
            .collect();
        json!({ "kind": "fine_grained", "name": title,
            "description": listing.map_or("", |l| &l.meta.description), "resource_owner": owner,
            "repository_selection": selection, "repositories": repos, "permissions": perms })
    };
    if let (Value::Object(t), Value::Object(e)) = (&mut t, extra) {
        t.extend(e);
    }
    t
}

/// The expiry a body asks for: `null`, or an ISO time in the future and within `TOKEN_EXPIRY_MAX_MS`.
fn expiry(v: &Value, resource: &str) -> std::result::Result<Option<Timestamp>, Reply> {
    let bad = |m: &str| invalid(resource, "expires_at", "invalid", m);
    let Some(s) = v.as_str() else {
        return if v.is_null() { Ok(None) } else { Err(bad("Expiration is not a date")) };
    };
    let t = graftyard_wire::time::parse_iso(s).ok_or_else(|| bad("Expiration is not a date"))?;
    let now = crate::now().0;
    if t.0 <= now {
        return Err(bad("Expiration must be in the future"));
    }
    if t.0 > now + TOKEN_EXPIRY_MAX_MS {
        return Err(bad("Expiration must be within a year"));
    }
    Ok(Some(t))
}

/// Stores a new token of `kind` for `me` and lists it with its page facts, under the caller's session. Returns the
/// token and its text.
#[allow(clippy::too_many_arguments)]
async fn store_page_token(
    c: &Ctx<'_>,
    who: &Principal,
    me: AccountId,
    kind: TokenKind,
    scopes: graftyard_identity::ScopeSet,
    expires: Option<Timestamp>,
    fields: TokenFields,
    title: &str,
    description: &str,
) -> std::result::Result<(OpaqueToken, String), Reply> {
    let (s, _) = graftyard_identity::draw_secret(rand_u64, graftyard_identity::Family::Na)
        .map_err(|e| crate::api::unavailable(&e.to_string()))?;
    let tok = OpaqueToken::new(kind, s).ok_or_else(|| crate::api::unavailable("token kind"))?;
    let op = if kind == TokenKind::Pat {
        json!({ "Store": { "hash": tok.hash(), "kind": kind, "account": me, "scopes": scopes.0, "expires": expires } })
    } else {
        json!({ "StoreWith": { "hash": tok.hash(), "kind": kind, "account": me, "scopes": 0, "expires": expires,
            "fields": fields } })
    };
    let done =
        commit_system(c, ChainId::Tokens(tok.shard()), json!({ "cred": who.credential_shard(), "op": op })).await?;
    if let Some(e) = crate::ident::refused(&done) {
        return Err(crate::api::unavailable(&format!("the token did not commit: {e}")));
    }
    let text = tok.text();
    let cred = graftyard_identity::CredentialRef::Token { hash: tok.hash(), kind };
    if c.cfg.enabled.contains(&graftyard_identity::IDENTITY_FORMAT_V15) {
        let meta = graftyard_identity::TokenMeta {
            last_eight: text[text.len() - 8..].into(),
            description: description.into(),
        };
        let op = json!({ "ListToken": { "credential": cred, "title": title, "meta": meta } });
        // The token is live on `Tokens` either way; `Audit` lists it (without its page facts) if this fails.
        let _ = crate::ident::commit_owner(
            c,
            ChainId::Identity(me),
            me,
            json!({ "cred": who.credential_shard(), "op": op }),
        )
        .await;
    } else {
        crate::ident::list_credential(c, me, cred, title).await;
    }
    Ok((tok, text))
}

/// Revokes a page token (or an App's `ghu_`, with its `ghr_`) and unlists it. Revoked first: the list never drops a live token. Each command has its own
/// request id: regenerate commits the new token's `Store` and `ListToken` first, and a leader takes a second command
/// under the same id as a retry of the first, so the old token's `Revoke` (on the same shard) or `RemoveCredential`
/// never committed (`ident::commit_system_as`).
async fn revoke_page_token(
    c: &Ctx<'_>,
    who: &Principal,
    me: AccountId,
    hash: [u8; 32],
    kind: TokenKind,
) -> std::result::Result<(), Reply> {
    let chain = ChainId::Tokens(graftyard_identity::shard_of_hash(&hash));
    let revoke = json!({ "cred": who.credential_shard(), "op": { "Revoke": { "hash": hash } } });
    let done = crate::ident::commit_system_as(c, chain, crate::mail::rid(), revoke).await?;
    if let Some(e) = crate::ident::refused(&done).filter(|e| e != "AlreadyRevoked" && e != "NoToken") {
        return Err(crate::api::unavailable(&format!("the revocation was refused: {e}")));
    }
    let cred = graftyard_identity::CredentialRef::Token { hash, kind };
    let unlist = json!({ "cred": who.credential_shard(), "op": { "RemoveCredential": { "credential": cred } } });
    // Revoked, so it authenticates nothing; the `Audit` finisher unlists it if this fails.
    let _ = crate::ident::commit_owner_as(c, ChainId::Identity(me), me, crate::mail::rid(), unlist).await;
    Ok(())
}

/// The page's routes: `GET` and `POST /settings/tokens`, `DELETE /settings/tokens/{id}`, and
/// `POST /settings/tokens/{id}/regenerate`; and the applications page's `GET /settings/applications/apps` and
/// `DELETE /settings/applications/apps/{slug}`. `None` for any other path.
pub async fn ui_route(c: &Ctx<'_>, req: &mut Request, segs: &[&str]) -> Result<Option<Reply>> {
    let method = req.method();
    let id = match (&method, segs) {
        (Method::Get | Method::Post, ["settings", "tokens"]) => None,
        (Method::Delete, ["settings", "tokens", id]) | (Method::Post, ["settings", "tokens", id, "regenerate"]) => {
            match id.parse::<i64>() {
                Ok(id) => Some(id),
                Err(_) => return Ok(Some(Reply::not_found())),
            }
        }
        (Method::Get, ["settings", "applications", "apps"])
        | (Method::Delete, ["settings", "applications", "apps", _]) => {
            let (who, me) = match session_account(c, req).await? {
                Ok(x) => x,
                Err(r) => return Ok(Some(r)),
            };
            let r = match segs.get(3) {
                None => authorized_apps(c, me).await,
                Some(slug) => revoke_app(c, &who, me, slug).await,
            };
            return Ok(Some(r.unwrap_or_else(|x| x)));
        }
        _ => return Ok(None),
    };
    let (who, me) = match session_account(c, req).await? {
        Ok(x) => x,
        Err(r) => return Ok(Some(r)),
    };
    let r = match (method, id) {
        (Method::Get, _) => list(c, me).await,
        (Method::Post, None) => create(c, req, &who, me).await,
        (Method::Delete, Some(id)) => delete(c, &who, me, id).await,
        (_, Some(id)) => regenerate(c, req, &who, me, id).await,
        _ => Err(Reply::not_found()),
    };
    Ok(Some(r.unwrap_or_else(|x| x)))
}

type Answer = std::result::Result<Reply, Reply>;

async fn identity(c: &Ctx<'_>, me: AccountId) -> std::result::Result<graftyard_identity::IdentityFold, Reply> {
    match crate::ui::identity_fold(c, me).await {
        Ok(Some(f)) => Ok(f),
        Ok(None) => Err(Reply::not_found()),
        Err(e) => Err(crate::api::unavailable(&e)),
    }
}

async fn list(c: &Ctx<'_>, me: AccountId) -> Answer {
    let (tokens, f) = (page_tokens(c, me).await?, identity(c, me).await?);
    let rows = futures_util::future::join_all(tokens.iter().map(|(h, _, _)| token_row(c, h))).await;
    let mut out = Vec::new();
    for ((hash, kind, title), row) in tokens.iter().zip(rows) {
        // A row that is gone, revoked, or lapsed is not a token the page manages.
        // A revoked or gone row is not a token the page manages; an expired one stays, marked expired, as GitHub's.
        let Some(row) = row.map_err(|e| crate::api::unavailable(&e))? else { continue };
        out.push(token_json(c, hash, *kind, title, &row, f.token_listing(hash)).await);
    }
    out.sort_by(|a, b| b["created_at"].as_str().cmp(&a["created_at"].as_str()));
    Ok(Reply::json(200, Value::Array(out)))
}

/// The listed page token with this id.
async fn find(c: &Ctx<'_>, me: AccountId, id: i64) -> std::result::Result<([u8; 32], TokenKind, String), Reply> {
    page_tokens(c, me).await?.into_iter().find(|(h, _, _)| token_id(h) == id).ok_or_else(Reply::not_found)
}

async fn delete(c: &Ctx<'_>, who: &Principal, me: AccountId, id: i64) -> Answer {
    let (hash, kind, _) = find(c, me, id).await?;
    revoke_page_token(c, who, me, hash, kind).await?;
    Ok(Reply::empty(204))
}

/// A new value for the same token: a new token with the old one's title, description, scopes and fields and the
/// expiry the body asks, then the old one revoked, as GitHub's regenerate replaces the value and keeps the settings.
async fn regenerate(c: &Ctx<'_>, req: &mut Request, who: &Principal, me: AccountId, id: i64) -> Answer {
    let (hash, kind, title) = find(c, me, id).await?;
    let body: Value = req.json().await.unwrap_or(Value::Null);
    let resource = if kind == TokenKind::Pat { "OauthAccess" } else { "PersonalAccessToken" };
    let expires = expiry(&body["expires_at"], resource)?;
    let row = token_row(c, &hash).await.map_err(|e| crate::api::unavailable(&e))?.ok_or_else(Reply::not_found)?;
    let f = identity(c, me).await?;
    let description = f.token_listing(&hash).map_or("", |l| &l.meta.description).to_owned();
    let scopes = serde_json::from_value(row["scopes"].clone()).unwrap_or(graftyard_identity::ScopeSet(1));
    let fields: TokenFields = serde_json::from_value(row["fields"].clone()).unwrap_or_default();
    let (tok, text) = store_page_token(c, who, me, kind, scopes, expires, fields, &title, &description).await?;
    revoke_page_token(c, who, me, hash, kind).await?;
    issued(c, me, tok, &title, text, 200).await
}

// ---- F62 group 3: the authorized GitHub Apps, `/_t/ui/settings/applications/apps` ----

/// The Apps the account authorized, each with its live `ghu_` hashes and the earliest one's issue time: every listed
/// `ghu_` whose pair is live (its row unrevoked and its `ghr_` not lapsed, so the App can still act as the user),
/// grouped by its row's App.
async fn live_apps(c: &Ctx<'_>, me: AccountId) -> std::result::Result<Vec<(AppId, Vec<[u8; 32]>, u64)>, Reply> {
    let listed = crate::keys::credentials(c, me).await.map_err(|e| crate::api::unavailable(&e.to_string()))?;
    let ghus: Vec<[u8; 32]> =
        listed.into_iter().filter(|(_, k, _)| *k == TokenKind::UserToServer).map(|(h, _, _)| h).collect();
    let rows = futures_util::future::join_all(ghus.iter().map(|h| token_row(c, h))).await;
    let now = crate::now().0;
    let mut apps: Vec<(AppId, Vec<[u8; 32]>, u64)> = Vec::new();
    for (hash, row) in ghus.iter().zip(rows) {
        let Some(row) = row.map_err(|e| crate::api::unavailable(&e))? else { continue };
        let fields: TokenFields = serde_json::from_value(row["fields"].clone()).unwrap_or_default();
        let (Some(app), Some(refresh)) = (fields.app, fields.paired) else { continue };
        let Some(r) = token_row(c, &refresh).await.map_err(|e| crate::api::unavailable(&e))? else { continue };
        if r["expires"].as_u64().is_some_and(|e| e <= now) {
            continue;
        }
        // `issue_pair` stores the `ghu_` to lapse USER_TOKEN_TTL_MS after it issues the pair.
        let issued = row["expires"].as_u64().unwrap_or(0).saturating_sub(USER_TOKEN_TTL_MS);
        match apps.iter_mut().find(|(a, _, _)| *a == app) {
            Some((_, hs, at)) => {
                hs.push(*hash);
                *at = (*at).min(issued);
            }
            None => apps.push((app, vec![*hash], issued)),
        }
    }
    Ok(apps)
}

/// `GET /settings/applications/apps`: the page's `AuthorizedApp` for each App in `live_apps`, newest first.
/// `authorized_at` is its oldest live pair's issue time (a refresh replaces the pair, so it can be later than the
/// first authorization); `last_used_at` is `null`, as on the token page (F398).
async fn authorized_apps(c: &Ctx<'_>, me: AccountId) -> Answer {
    let mut out = Vec::new();
    for (app, _, at) in live_apps(c, me).await? {
        let Some((owner, rec)) = crate::ident::app_record(c, app).await? else { continue };
        let login = crate::ident::login(c, owner).await.unwrap_or_default();
        out.push(json!({
            "slug": rec.slug.as_str(), "name": rec.name.as_ref(),
            "owner": { "login": login, "avatar_url": format!("https://{}/identicons/{login}.png", c.cfg.host) },
            "authorized_at": graftyard_wire::time::iso(Timestamp(at)), "last_used_at": null,
            "permissions": crate::ident::permissions_json(&rec.permissions),
        }));
    }
    out.sort_by(|a, b| b["authorized_at"].as_str().cmp(&a["authorized_at"].as_str()));
    Ok(Reply::json(200, Value::Array(out)))
}

/// `DELETE /settings/applications/apps/{slug}`: revokes every live pair of that App for the account and unlists each
/// `ghu_`, as GitHub's "Revoke" ends the App's user authorization; its installations stay. 404 when the account has
/// authorized no App of that slug.
async fn revoke_app(c: &Ctx<'_>, who: &Principal, me: AccountId, slug: &str) -> Answer {
    for (app, hashes, _) in live_apps(c, me).await? {
        let Some((_, rec)) = crate::ident::app_record(c, app).await? else { continue };
        if !rec.slug.as_str().eq_ignore_ascii_case(slug) {
            continue;
        }
        for hash in hashes {
            revoke_page_token(c, who, me, hash, TokenKind::UserToServer).await?;
        }
        return Ok(Reply::empty(204));
    }
    Err(Reply::not_found())
}

/// The `IssuedToken` answer for a token just stored, read back as the list renders it.
async fn issued(c: &Ctx<'_>, me: AccountId, tok: OpaqueToken, title: &str, text: String, status: u16) -> Answer {
    let row = token_row(c, &tok.hash()).await.map_err(|e| crate::api::unavailable(&e))?.unwrap_or(Value::Null);
    let f = identity(c, me).await?;
    let token = token_json(c, &tok.hash(), tok.kind(), title, &row, f.token_listing(&tok.hash())).await;
    Ok(Reply::json(status, json!({ "token": token, "value": text })))
}

async fn create(c: &Ctx<'_>, req: &mut Request, who: &Principal, me: AccountId) -> Answer {
    let b: Value = req.json().await.unwrap_or(Value::Null);
    let fine = b["kind"] == "fine_grained";
    let (resource, field) = if fine { ("PersonalAccessToken", "name") } else { ("OauthAccess", "note") };
    let title = b[field].as_str().unwrap_or("").trim().to_owned();
    if title.is_empty() {
        let what = if fine { "Token name" } else { "Note" };
        return Err(invalid(resource, field, "missing_field", &format!("{what} can't be blank")));
    }
    let expires = expiry(&b["expires_at"], resource)?;
    let kind = if fine { TokenKind::FineGrained } else { TokenKind::Pat };
    let taken = page_tokens(c, me).await?.iter().any(|(_, k, t)| *k == kind && t.eq_ignore_ascii_case(&title));
    if taken {
        let what = if fine { "Token name" } else { "Note" };
        return Err(invalid(resource, field, "already_exists", &format!("{what} has already been taken")));
    }
    let description = b["description"].as_str().unwrap_or("").trim().to_owned();
    if description.len() > graftyard_identity::TOKEN_DESCRIPTION_MAX {
        return Err(invalid(resource, "description", "invalid", "Description is too long"));
    }
    let (scopes, fields) = if fine {
        (graftyard_identity::ScopeSet(0), fine_fields(c, &b, me).await?)
    } else {
        (classic_scopes(c, &b)?, TokenFields::default())
    };
    let (tok, text) = store_page_token(c, who, me, kind, scopes, expires, fields, &title, &description).await?;
    issued(c, me, tok, &title, text, 201).await
}

/// A classic token's scopes, each one GHES names, stored as asked: only once Tokens 0x11.6 is enabled, since an
/// older member stores every `ghp_` as `repo` and the token would act wider than asked.
fn classic_scopes(c: &Ctx<'_>, b: &Value) -> std::result::Result<graftyard_identity::ScopeSet, Reply> {
    let asked: Vec<&str> = b["scopes"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    if let Some(s) = asked.iter().find(|s| !graftyard_identity::ScopeSet::NAMES.contains(s)) {
        return Err(invalid("OauthAccess", "scopes", "invalid", &format!("Unknown scope {s}")));
    }
    if !c.cfg.enabled.contains(&graftyard_identity::TOKENS_FORMAT_V6) {
        return Err(crate::api::unavailable(
            "classic token scopes need record format 17.6, which FormatsEnable has not enabled",
        ));
    }
    Ok(graftyard_identity::ScopeSet::parse(asked))
}

/// A fine-grained token's fields: its resource owner (the caller, or an org it belongs to), its repositories (all of
/// the owner's, or up to `TOKEN_REPOS_MAX` the owner owns), and its permissions.
async fn fine_fields(c: &Ctx<'_>, b: &Value, me: AccountId) -> std::result::Result<TokenFields, Reply> {
    const R: &str = "PersonalAccessToken";
    let owner = b["resource_owner"].as_str().unwrap_or("");
    let no_owner = || invalid(R, "resource_owner", "invalid", "You cannot create tokens for that owner");
    let (owner_id, kind) =
        crate::ident::account_of(c, owner).await.map_err(|e| crate::api::unavailable(&e))?.ok_or_else(no_owner)?;
    let allowed = match kind {
        graftyard_identity::AccountKind::User => owner_id == me,
        graftyard_identity::AccountKind::Org => {
            let a = crate::ident::authz_of(c, owner_id).await.map_err(|e| crate::api::unavailable(&e))?;
            a.is_some_and(|a| graftyard_identity::AuthzRead::role(&a, graftyard_identity::UserId(me)).is_some())
        }
        graftyard_identity::AccountKind::Enterprise => false,
    };
    if !allowed {
        return Err(no_owner());
    }
    let repos = match b["repository_selection"].as_str() {
        Some("all") => RepoScope::All,
        Some("selected") => {
            let names: Vec<&str> =
                b["repositories"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            if names.is_empty() || names.len() > TOKEN_REPOS_MAX {
                return Err(invalid(R, "repositories", "missing_field", "Select between 1 and 50 repositories"));
            }
            let mut ids = smallvec::SmallVec::new();
            for full in names {
                let name = full.split_once('/').filter(|(o, _)| o.eq_ignore_ascii_case(owner)).map(|(_, n)| n);
                let found = match name {
                    Some(n) => {
                        crate::resolve(c, owner, n).await.map_err(|e| crate::api::unavailable(&e.to_string()))?
                    }
                    None => Ok(None),
                };
                match found.map_err(|e| crate::api::unavailable(&e))? {
                    Some(r) => ids.push(r.id),
                    None => {
                        return Err(invalid(
                            R,
                            "repositories",
                            "invalid",
                            &format!("{full} is not a repository of {owner}"),
                        ));
                    }
                }
            }
            RepoScope::Selected(ids)
        }
        // `RepoScope` has no public-only reach yet.
        _ => {
            return Err(invalid(
                R,
                "repository_selection",
                "invalid",
                "Choose all repositories or select repositories",
            ));
        }
    };
    let mut perms = PermissionSet::default();
    for (k, v) in b["permissions"].as_object().into_iter().flatten() {
        let level = match v.as_str() {
            Some("read") => Access::Read,
            Some("write") => Access::Write,
            Some("admin") => Access::Admin,
            None if v.is_null() => continue,
            _ => return Err(invalid(R, "permissions", "invalid", &format!("permission {k} has no level"))),
        };
        perms.0.insert(k.as_str().into(), level);
    }
    Ok(TokenFields {
        resource_owner: Some(owner_id),
        repos: Some(repos),
        permissions: Some(perms),
        ..TokenFields::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use graftyard_identity::ScopeSet;

    fn segs(p: &str) -> Vec<&str> {
        p.split('/').collect()
    }

    /// The table against GHES 3.22's own sentences for the routes BF-88 sends, and what a narrower token may still do.
    #[test]
    fn each_route_asks_what_ghes_documents() {
        let cases: [(Method, &str, Option<&[&str]>); 18] = [
            (Method::Get, "scim/v2/enterprises/e/Users", Some(&["scim:enterprise", "admin:enterprise"])),
            (Method::Delete, "scim/v2/enterprises/e/Users/9", Some(&["scim:enterprise", "admin:enterprise"])),
            (Method::Delete, "repos/o/r", Some(&["delete_repo"])),
            (Method::Get, "repos/o/r", None),
            (Method::Post, "repos/o/r/issues", Some(&["public_repo", "repo"])),
            (Method::Get, "user/keys", Some(&["read:public_key"])),
            (Method::Post, "user/keys", Some(&["write:public_key"])),
            (Method::Delete, "user/keys/9", Some(&["admin:public_key"])),
            (Method::Delete, "user/gpg_keys/9", Some(&["admin:gpg_key"])),
            (Method::Get, "orgs/o/members", Some(&["read:org"])),
            (Method::Put, "orgs/o/memberships/u", Some(&["admin:org"])),
            (Method::Post, "orgs/o/teams", Some(&["admin:org"])),
            (Method::Get, "orgs/o/actions/secrets", Some(&["admin:org"])),
            (Method::Get, "orgs/o", None),
            (Method::Get, "user", None),
            (Method::Get, "user/orgs", Some(&["user", "read:org"])),
            (Method::Delete, "repositories/7", Some(&["delete_repo"])),
            (Method::Post, "repositories/7/issues", Some(&["public_repo", "repo"])),
        ];
        for (m, p, want) in cases {
            assert_eq!(classic_need(&m, &segs(p)).map(|n| n.scopes), want, "{m:?} {p}");
        }
        let read_org = ScopeSet::parse(["read:org"]);
        assert!(read_org.allows(classic_need(&Method::Get, &segs("orgs/o/members")).unwrap().scopes));
        assert!(!read_org.allows(classic_need(&Method::Post, &segs("orgs/o/teams")).unwrap().scopes));
        assert!(
            ScopeSet::parse(["admin:org"]).allows(classic_need(&Method::Get, &segs("orgs/o/teams")).unwrap().scopes)
        );
        assert!(!ScopeSet::parse(["repo"]).allows(classic_need(&Method::Delete, &segs("repos/o/r")).unwrap().scopes));
        let scim = classic_need(&Method::Post, &segs("scim/v2/enterprises/e/Users")).unwrap().scopes;
        assert!(
            ScopeSet::parse(["scim:enterprise"]).allows(scim) && ScopeSet::parse(["admin:enterprise"]).allows(scim)
        );
        assert!(!ScopeSet::parse(["site_admin", "admin:org"]).allows(scim));
        assert!(ScopeSet::parse(["public_repo"]).allows(create_need(false, "d").scopes));
        assert!(!ScopeSet::parse(["public_repo"]).allows(create_need(true, "d").scopes));
    }

    /// The refusal names every scope that would do, and the token's own, as gh reads them.
    #[test]
    fn a_refusal_names_what_would_do_and_what_the_token_has() {
        let need = classic_need(&Method::Post, &segs("user/keys")).unwrap();
        let r = scope_refusal(need, ScopeSet::parse(["read:org", "public_repo"]));
        assert_eq!(r.status, 403);
        assert_eq!(r.header("x-accepted-oauth-scopes"), Some("admin:public_key, write:public_key"));
        assert_eq!(r.header("x-oauth-scopes"), Some("public_repo, read:org"));
        assert!(touches_workflows([".github/workflows/ci.yml"].into_iter()));
        assert!(!touches_workflows([".github/workflowsx", "src/a.rs", ".github/actions/a.yml"].into_iter()));
    }
}
