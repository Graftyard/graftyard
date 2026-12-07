//! GHES 3.22's SCIM provisioning on the install (`design/SHARED.md`, "SCIM"; `build/BUILD-PLAN.md`, M7-WP14; replies
//! from `graftyard_api::scim`, rows in `graftyard_identity::scim`):
//!
//! - `GET`/`POST /scim/v2/enterprises/{enterprise}/Users` and `GET`/`PUT`/`PATCH`/`DELETE .../Users/{id}`, where
//!   `{enterprise}` is the install account's login (a GHES appliance has one enterprise) and the SCIM `id` is the
//!   account id. `/Groups` answers 404 (F335).
//! - `PUT /api/graftyard/v1/admin/scim` with `{"enabled": bool}` is GHES's "Enable SCIM configuration" (`SetScim`), a
//!   site admin's, refused 422 unless the install signs in with SAML; its `GET` answers the setting.
//!
//! **Who.** A site admin's token, by the install's `Authz` fold read fresh; a classic token stored with named scopes
//! also needs `scim:enterprise` or `admin:enterprise` (`crate::usertok::classic_need`). Anyone else is 403. The leader's
//! `decide` checks the site admin again on every write.
//!
//! **Each write.** A `POST` takes the login `Login::from_idp(userName)`: a user who holds it is linked, a login an org
//! holds is 409, and a free one is opened as `POST /admin/users` opens one. Then `ScimPut` commits the row, and the
//! account's `Names` row is set to the row's `active` (suspended when false), the step `PUT /users/{u}/suspended`
//! takes, which `authenticate` reads with every credential. A `DELETE` commits `ScimHardDelete`, suspends the row, and
//! revokes every token the account lists. Every step converges when the IdP retries: a failure after the row
//! answers 503, and the retry writes the same row (no event) and sets the `Names` row again.
//!
//! Every route answers 404 as before until `FormatsEnable` enabled Authz 0x12.26.

use graftyard_api::scim as wire;
use graftyard_identity::scim::{ScimProfile, ScimRows, ScimUser};
use graftyard_identity::{AccountKind, Actor, AuthzFold, AuthzOp, AuthzRead, Login, Principal, install_account};
use graftyard_types::{AccountId, ChainId, DbId};
use graftyard_wire::{Host, Reply};
use serde_json::{Value, json};
use worker::*;

use crate::Ctx;
use crate::ident::{commit_owner, commit_system, refused};

/// The site setting's route.
pub const SETTING_PATH: &str = "/api/graftyard/v1/admin/scim";

/// The SCIM routes, by path segments after `/api/v3`.
pub fn ours(segs: &[&str]) -> bool {
    matches!(segs, ["scim", "v2", "enterprises", _, ..])
}

type Answer = std::result::Result<Reply, Reply>;

fn scim_error(status: u16, detail: &str, scim_type: Option<&str>) -> Reply {
    Reply::json(status, wire::error(status, detail, scim_type)).with("content-type", wire::CONTENT_TYPE)
}

fn scim_ok(status: u16, v: Value) -> Reply {
    Reply::json(status, v).with("content-type", wire::CONTENT_TYPE)
}

fn not_found() -> Reply {
    Reply::error(404, "Not Found", wire::DOC)
}

/// Whether `who` is a site admin by the install fold `f`.
fn site_admin(f: &AuthzFold, who: &Principal) -> bool {
    matches!(who.actor, Actor::User(u) if graftyard_identity::site_admin(&[f], u))
}

/// One SCIM route, once 0x12.26 is enabled.
pub async fn route(c: &Ctx<'_>, req: &mut Request, segs: &[&str], query: &str) -> Result<Reply> {
    let Some(who) = crate::authenticate(c, req).await? else {
        return Ok(Reply::error(401, "Requires authentication", wire::DOC));
    };
    let f = match crate::admin::site_fold(c).await {
        Ok(f) => f,
        Err(r) => return Ok(r),
    };
    if !site_admin(&f, &who) {
        return Ok(scim_error(403, "Only a site admin's token may provision users", None));
    }
    let Some(install) = crate::ident::login(c, install_account()).await else {
        return Ok(crate::api::unavailable("the install's login did not answer; retry"));
    };
    if !segs[3].eq_ignore_ascii_case(&install) {
        return Ok(not_found());
    }
    if !f.scim().on {
        return Ok(scim_error(403, "SCIM provisioning is not enabled on this install", None));
    }
    let Ok(host) = Host::new(&c.cfg.host, false) else { return Ok(crate::api::unavailable("host")) };
    let s = Scim { c, who: &who, rows: f.scim(), host: &host, enterprise: segs[3] };
    let r = match (req.method(), &segs[4..]) {
        (Method::Get, ["Users"]) => Ok(s.list(query)),
        (Method::Post, ["Users"]) => s.create(&body(req).await).await,
        (m, ["Users", id]) => match s.row(id) {
            None => Err(not_found()),
            Some((account, row)) => match m {
                Method::Get => Ok(scim_ok(200, s.render(account, row))),
                Method::Put => s.replace(account, row, &body(req).await).await,
                Method::Patch => s.patch(account, row, &body(req).await).await,
                Method::Delete => s.delete(account).await,
                _ => Err(Reply::error(405, "Method Not Allowed", wire::DOC)),
            },
        },
        _ => Err(not_found()),
    };
    Ok(r.unwrap_or_else(|x| x))
}

/// The body as JSON, or `Value::Null` when it is not.
async fn body(req: &mut Request) -> std::result::Result<Value, Reply> {
    let b = req.bytes().await.unwrap_or_default();
    serde_json::from_slice(&b).map_err(|_| scim_error(400, "The body is not JSON", Some("invalidSyntax")))
}

/// A request's SCIM state: the caller, the install's rows read fresh, and the names replies use.
struct Scim<'a, 'c> {
    c: &'a Ctx<'c>,
    who: &'a Principal,
    rows: &'a ScimRows,
    host: &'a Host,
    enterprise: &'a str,
}

impl Scim<'_, '_> {
    fn row(&self, id: &str) -> Option<(AccountId, &ScimUser)> {
        let account = AccountId(DbId(id.parse().ok()?));
        self.rows.users.get(&account).map(|u| (account, u))
    }

    fn render(&self, account: AccountId, u: &ScimUser) -> Value {
        wire::user(self.host, self.enterprise, account, u)
    }

    /// `GET .../Users`: every row a filter matches, by account id, paged by `startIndex` and `count`.
    fn list(&self, query: &str) -> Reply {
        let q: Vec<(String, String)> =
            url::form_urlencoded::parse(query.as_bytes()).map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
        let get = |k: &str| q.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        let filter = match get("filter").map(wire::filter) {
            None => None,
            Some(Ok(f)) => Some(f),
            Some(Err(e)) => return scim_error(400, &e, Some("invalidFilter")),
        };
        let (start, count) = wire::page(get("startIndex"), get("count"));
        let all: Vec<(&AccountId, &ScimUser)> =
            self.rows.users.iter().filter(|(a, u)| filter.as_ref().is_none_or(|f| wire::matches(**a, u, f))).collect();
        let page = all.iter().skip(start - 1).take(count).map(|(a, u)| self.render(**a, u)).collect();
        scim_ok(200, wire::list(all.len(), start, page))
    }

    /// `ScimPut` (or `ScimHardDelete`) on the install's chain under the caller's own credential.
    async fn commit(&self, op: AuthzOp) -> std::result::Result<(), Reply> {
        let install = install_account();
        let cmd = json!({ "cred": self.who.credential_shard(), "op": op });
        let done = commit_owner(self.c, ChainId::Authz(install), install, cmd).await?;
        match refused(&done).as_deref() {
            None => Ok(()),
            Some("ScimTaken") => {
                Err(scim_error(409, "externalId is already taken by another user", Some("uniqueness")))
            }
            Some("ScimGone") => {
                Err(scim_error(409, "This user was permanently deprovisioned and cannot be provisioned again", None))
            }
            Some("ScimOff") => Err(scim_error(403, "SCIM provisioning is not enabled on this install", None)),
            Some("Forbidden") => Err(scim_error(403, "Only a site admin's token may provision users", None)),
            Some("BadRecord") => Err(scim_error(400, "A value is blank or too long", Some("invalidValue"))),
            Some(e) => Err(crate::api::unavailable(&format!("the SCIM row did not commit: {e}"))),
        }
    }

    /// The account's `Names` row set to the SCIM row's `active`: suspended when false. A failure answers 503, so the
    /// IdP retries and the retry sets it again.
    async fn suspend(&self, account: AccountId, suspended: bool) -> std::result::Result<(), Reply> {
        let row = crate::account_row(self.c, account).await.map_err(|e| crate::api::unavailable(&e))?;
        let Some(graftyard_identity::finish::Step::Names(chain, cmd)) =
            graftyard_identity::finish::put_account(account, row, suspended)
        else {
            return Ok(());
        };
        let cmd = serde_json::to_value(&cmd).map_err(|e| crate::api::unavailable(&e.to_string()))?;
        let done = commit_system(self.c, chain, cmd).await?;
        match refused(&done) {
            None => Ok(()),
            Some(e) => Err(crate::api::unavailable(&format!("the account row was refused, retry: {e}"))),
        }
    }

    /// The row written, then the account's suspension set to match; answers the row as it now reads.
    async fn put(&self, account: AccountId, was: Option<&ScimUser>, p: ScimProfile, status: u16) -> Answer {
        let active = p.active;
        self.commit(AuthzOp::ScimPut { account, profile: p.clone() }).await?;
        self.suspend(account, !active).await?;
        let now = crate::now();
        let row = ScimUser { profile: p, created: was.map_or(now, |u| u.created), modified: now };
        Ok(scim_ok(status, self.render(account, &row)))
    }

    /// `POST .../Users`: the account `userName` names, linked or opened, then its row.
    async fn create(&self, b: &std::result::Result<Value, Reply>) -> Answer {
        let b = b.as_ref().map_err(Clone::clone)?;
        let p = wire::profile(b).map_err(|e| scim_error(400, &e, Some("invalidValue")))?;
        let login = Login::from_idp(&p.user_name)
            .map_err(|_| scim_error(400, "userName makes no valid login", Some("invalidValue")))?;
        let taken = || scim_error(409, "User already exists", Some("uniqueness"));
        let held = self.rows.external_holder(&p.external_id, AccountId(DbId(0)));
        let account = match crate::ident::account_of(self.c, login.as_str()).await {
            Ok(Some((a, AccountKind::User))) => a,
            Ok(Some(_)) => return Err(scim_error(409, "The userName's login belongs to an organization", None)),
            // Another account holds the externalId: refused before any account is opened.
            Ok(None) if held.is_some() => return Err(taken()),
            Ok(None) if login.key().is_reserved() => {
                return Err(scim_error(400, "The userName's login is reserved", Some("invalidValue")));
            }
            Ok(None) => match crate::mail::open_account(self.c, &login, AccountKind::User).await? {
                Some(a) => a,
                // Taken between the read and the claim: read it again.
                None => match crate::ident::account_of(self.c, login.as_str()).await {
                    Ok(Some((a, AccountKind::User))) => a,
                    Ok(_) => return Err(scim_error(409, "The userName's login belongs to an organization", None)),
                    Err(e) => return Err(crate::api::unavailable(&e)),
                },
            },
            Err(e) => return Err(crate::api::unavailable(&e)),
        };
        // A user SCIM already provisioned is GHES's 409, which Okta's tests expect of a second `POST`. When it is a
        // retry of this same create (its row committed, its suspension step failed), its account row is set to match
        // the row first, so the retry converges before the IdP reads the user back.
        match self.rows.users.get(&account) {
            Some(u) => {
                if u.profile.external_id == p.external_id {
                    self.suspend(account, !u.profile.active).await?;
                }
                Err(taken())
            }
            None if held.is_some() => Err(taken()),
            None => self.put(account, None, p, 201).await,
        }
    }

    /// `PUT .../Users/{id}`: the whole profile replaced.
    async fn replace(&self, account: AccountId, was: &ScimUser, b: &std::result::Result<Value, Reply>) -> Answer {
        let b = b.as_ref().map_err(Clone::clone)?;
        let p = wire::profile(b).map_err(|e| scim_error(400, &e, Some("invalidValue")))?;
        self.put(account, Some(was), p, 200).await
    }

    /// `PATCH .../Users/{id}`: the operations applied to the row.
    async fn patch(&self, account: AccountId, was: &ScimUser, b: &std::result::Result<Value, Reply>) -> Answer {
        let b = b.as_ref().map_err(Clone::clone)?;
        let p = wire::patch(&was.profile, b).map_err(|e| scim_error(400, &e, Some("invalidPath")))?;
        self.put(account, Some(was), p, 200).await
    }

    /// `DELETE .../Users/{id}`: the hard deprovision, the account suspended, and every token it lists revoked.
    async fn delete(&self, account: AccountId) -> Answer {
        self.commit(AuthzOp::ScimHardDelete { account }).await?;
        self.suspend(account, true).await?;
        let tokens =
            crate::keys::credentials(self.c, account).await.map_err(|e| crate::api::unavailable(&e.to_string()))?;
        for (hash, kind, _) in tokens {
            let chain = ChainId::Tokens(graftyard_identity::shard_of_hash(&hash));
            let revoke = json!({ "cred": crate::mail::OPERATOR, "op": { "Revoke": { "hash": hash } } });
            let done = commit_system(self.c, chain, revoke).await?;
            if let Some(e) = refused(&done).filter(|e| e != "AlreadyRevoked" && e != "NoToken") {
                return Err(crate::api::unavailable(&format!("a token's revocation was refused, retry: {e}")));
            }
            let cred = json!({ "Token": { "hash": hash, "kind": kind } });
            let unlist = json!({ "cred": crate::mail::OPERATOR, "op": { "RemoveCredential": { "credential": cred } } });
            // The token is revoked and the account suspended, so it authenticates nothing either way.
            let _ = commit_owner(self.c, ChainId::Identity(account), account, unlist).await;
        }
        Ok(Reply::empty(204))
    }
}

/// `GET` and `PUT /api/graftyard/v1/admin/scim`: the install's SCIM setting, a site admin's.
pub async fn setting(c: &Ctx<'_>, req: &mut Request) -> Result<Response> {
    let r = setting_reply(c, req).await?;
    crate::agents::respond(c, r)
}

async fn setting_reply(c: &Ctx<'_>, req: &mut Request) -> Result<Reply> {
    if let Err(r) = crate::ident::enabled(c, graftyard_identity::AUTHZ_FORMAT_V26) {
        return Ok(r);
    }
    let Some(who) = crate::authenticate(c, req).await? else {
        return Ok(Reply::error(401, "Requires authentication", "rest"));
    };
    let f = match crate::admin::site_fold(c).await {
        Ok(f) => f,
        Err(r) => return Ok(r),
    };
    if !site_admin(&f, &who) {
        return Ok(Reply::error(403, "Only a site admin sets SCIM provisioning.", "graftyard"));
    }
    Ok(match req.method() {
        Method::Get => Reply::json(200, json!({ "enabled": f.scim().on })),
        Method::Put => {
            let b: Value = req.json().await.unwrap_or(Value::Null);
            let Some(on) = b["enabled"].as_bool() else {
                return Ok(Reply::error(422, "enabled is true or false", "graftyard"));
            };
            let install = install_account();
            let cmd = json!({ "cred": who.credential_shard(), "op": AuthzOp::SetScim { on } });
            match commit_owner(c, ChainId::Authz(install), install, cmd).await {
                Ok(d) => match refused(&d).as_deref() {
                    None => Reply::json(200, json!({ "enabled": on })),
                    Some("ScimNeedsSaml") => {
                        Reply::error(422, "SCIM needs the install to sign in with SAML first.", "graftyard")
                    }
                    Some("Forbidden") => Reply::error(403, "Only a site admin sets SCIM provisioning.", "graftyard"),
                    Some(e) => crate::api::unavailable(&format!("the SCIM setting did not commit: {e}")),
                },
                Err(x) => x,
            }
        }
        _ => Reply::error(405, "Method Not Allowed", "graftyard"),
    })
}

/// SAML's gate with SCIM on (`crate::saml`): GHES signs in only users SCIM provisioned and active, with no JIT
/// provisioning. `None` lets the sign-in go on as before; `Some` is the refusal.
pub(crate) fn saml_refusal(install: Option<&AuthzFold>, account: Option<AccountId>) -> Option<&'static str> {
    let rows = install?.scim();
    if !rows.on {
        return None;
    }
    match account {
        Some(a) if rows.active(a) => None,
        _ => Some("This user is not provisioned by SCIM on this install."),
    }
}

/// Whether a site admin's own suspend or delete of `account` is refused: SCIM manages it (GHES refuses both for a
/// SCIM-provisioned user).
pub(crate) fn managed(install: &AuthzFold, account: AccountId) -> bool {
    install.scim().manages(account)
}

#[cfg(test)]
mod tests {
    use graftyard_identity::scim::ScimEmail;
    use graftyard_identity::{AuthzEvent, OrgRole, UserId};
    use graftyard_raft::Fold;
    use graftyard_types::Timestamp;

    use super::*;

    fn install(on: bool, rows: &[(i64, bool)]) -> AuthzFold {
        let mut f = AuthzFold::new(install_account());
        f.apply(&AuthzEvent::Opened { kind: AccountKind::Org, enterprise: None });
        f.apply(&AuthzEvent::Member { user: UserId(AccountId(DbId(7))), role: Some(OrgRole::Admin) });
        f.apply(&AuthzEvent::Scim { on });
        for (a, active) in rows {
            let profile = ScimProfile {
                external_id: format!("e{a}").into(),
                user_name: format!("u{a}").into(),
                display: None,
                given: None,
                family: None,
                emails: vec![ScimEmail { value: "a@b".into(), primary: true }],
                active: *active,
            };
            let row = ScimUser { profile, created: Timestamp(1), modified: Timestamp(1) };
            f.apply(&AuthzEvent::ScimUser { account: AccountId(DbId(*a)), row: Some(row) });
        }
        f
    }

    /// With SCIM on, SAML signs in only an active provisioned user and never one with no account (no JIT); with it
    /// off, or with no install fold read, the gate stays out of the way.
    #[test]
    fn saml_with_scim_on_signs_in_only_active_provisioned_users() {
        let on = install(true, &[(10, true), (11, false)]);
        assert_eq!(saml_refusal(Some(&on), Some(AccountId(DbId(10)))), None);
        assert!(saml_refusal(Some(&on), Some(AccountId(DbId(11)))).is_some(), "deactivated");
        assert!(saml_refusal(Some(&on), Some(AccountId(DbId(12)))).is_some(), "an existing user SCIM never sent");
        assert!(saml_refusal(Some(&on), None).is_some(), "no JIT");
        let off = install(false, &[(11, false)]);
        assert_eq!(saml_refusal(Some(&off), None), None);
        assert_eq!(saml_refusal(None, None), None);
        assert!(managed(&on, AccountId(DbId(11))) && !managed(&on, AccountId(DbId(12))));
        assert!(!managed(&off, AccountId(DbId(11))), "with SCIM off the site admin manages everyone");
    }

    #[test]
    fn the_routes_are_ghes_scim_paths_only() {
        for p in ["scim/v2/enterprises/e/Users", "scim/v2/enterprises/e/Users/1", "scim/v2/enterprises/e/Groups"] {
            assert!(ours(&p.split('/').collect::<Vec<_>>()), "{p}");
        }
        for p in ["scim/v2/organizations/o/Users", "scim/v2/enterprises", "enterprises/e/Users"] {
            assert!(!ours(&p.split('/').collect::<Vec<_>>()), "{p}");
        }
    }
}
