//! F62 group 5: the account settings page's rename and delete, `/_t/ui/settings/account` (`decisions/DECISIONS.md`,
//! "`own-account`"). Both run only under the account's own web session (a token answers 403) and only after the
//! caller signs in again: the current password when the account has one, and a code from its authenticator app or a
//! recovery code when it has a second factor (`crate::signin::confirm`), as `PUT /settings/password` asks.
//!
//! - `PATCH settings/account/login` commits `graftyard_identity::edge::rename`'s steps under the caller's session, as
//!   the site admin's rename does as the operator: the new login's claim (the commit point; a taken or reserved one is
//!   422), the old login released to a former name, then the account's login row; the `Audit` finisher completes a
//!   rename this edge stops in. The old login then routes the account's repositories, for git and the API, until
//!   someone claims it (`crate::owner_or_former`). An install that signs in through SAML, OIDC or LDAP takes usernames from
//!   its identity provider, so a user there cannot rename (403), as GHES 3.22 allows only an administrator.
//! - `DELETE settings/account` takes GHES's typed confirmation too (the username or a verified address, and the phrase
//!   `delete my account`), then commits `AuthzOp::DeleteOwnAccount` (Authz 0x12.32), which writes the site admin's
//!   tombstone, and sets the account row suspended in band, as the site admin's delete does (`crate::admin`). The
//!   tombstone keeps `OWN_DELETE_KEEP_MS`, 14 days (F406, `graftyard_identity::purge`), shorter than a site admin's
//!   delete, so a site admin can undelete it for 14 days; then the site's purge erases the account
//!   (`workers/site/src/purge.rs`). Until 0x12.32 is enabled it answers 404, as before.

use graftyard_identity::{AccountKind, Actor, Credential, InstanceAuth, Login, Principal};
use graftyard_types::{AccountId, ChainId, Timestamp};
use graftyard_wire::Reply;
use serde_json::{Value, json};
use worker::*;

use crate::Ctx;
use crate::usertok::invalid;

const DOC: &str = "account-and-profile";
/// The phrase GHES's delete dialog asks for.
pub const DELETE_PHRASE: &str = "delete my account";

/// The page's two routes; `None` for any other path.
pub async fn ui_route(c: &Ctx<'_>, req: &mut Request, segs: &[&str]) -> Result<Option<Reply>> {
    let method = req.method();
    let delete = match (&method, segs) {
        (Method::Patch, ["settings", "account", "login"]) => false,
        (Method::Delete, ["settings", "account"]) if c.cfg.enabled.contains(&graftyard_identity::AUTHZ_FORMAT_V32) => {
            true
        }
        _ => return Ok(None),
    };
    let Some(who) = crate::authenticate(c, req).await? else {
        return Ok(Some(Reply::error(401, "Requires authentication", DOC)));
    };
    let (Actor::User(me), Credential::Session(_)) = (who.actor, &who.credential) else {
        return Ok(Some(Reply::error(403, "Your account changes only from a signed-in browser", DOC)));
    };
    let b: Value = req.json().await.unwrap_or(Value::Null);
    let r = if delete { delete_account(c, &who, me.0, &b).await } else { rename(c, &who, me.0, &b).await };
    Ok(Some(r.unwrap_or_else(|x| x)))
}

type Answer = std::result::Result<Reply, Reply>;

/// The caller's current login.
async fn login(c: &Ctx<'_>, me: AccountId) -> std::result::Result<Login, Reply> {
    let l = crate::ident::login(c, me).await.ok_or_else(|| crate::api::unavailable("the account has no login"))?;
    Login::parse(&l).map_err(|_| crate::api::unavailable("the account's login does not parse"))
}

/// Sudo mode for one change: the current password when the account has one, then its second factor when it has one.
async fn reauth(c: &Ctx<'_>, who: &Principal, me: AccountId, b: &Value) -> std::result::Result<(), Reply> {
    let fold = crate::ui::identity_fold(c, me).await.map_err(|e| crate::api::unavailable(&e))?;
    if let Some(h) = fold.as_ref().and_then(|f| f.password.as_ref())
        && !b["current_password"].as_str().is_some_and(|p| graftyard_identity::password::verify_password(p, &h.0))
    {
        return Err(invalid("User", "current_password", "invalid", "Your current password is incorrect."));
    }
    crate::signin::confirm(c, who, me, b["code"].as_str()).await
}

/// `PATCH /settings/account/login` with `{login, current_password, code}`: GHES's `private-user` under the new login.
async fn rename(c: &Ctx<'_>, who: &Principal, me: AccountId, b: &Value) -> Answer {
    let bad = || {
        invalid(
            "User",
            "login",
            "invalid",
            "Username may only contain letters, digits, and single hyphens, and cannot begin or end with a hyphen",
        )
    };
    let new = Login::parse(b["login"].as_str().unwrap_or("").trim()).map_err(|_| bad())?;
    let old = login(c, me).await?;
    if new.key() == old.key() {
        return Err(invalid("User", "login", "unchanged", "That is already your username"));
    }
    let taken = || invalid("User", "login", "already_exists", &format!("Username {} is not available", new.as_str()));
    if new.key().is_reserved() {
        return Err(taken());
    }
    let install = crate::install_authz(c).await;
    if install.is_some_and(|f| !matches!(graftyard_identity::AuthzRead::instance_auth(&f), InstanceAuth::Builtin)) {
        return Err(Reply::error(403, "Your username comes from your identity provider; ask an administrator", DOC));
    }
    reauth(c, who, me, b).await?;
    let steps = graftyard_identity::edge::rename(me, AccountKind::User, who.credential_shard(), &old, &new);
    for (i, step) in steps.into_iter().enumerate() {
        let graftyard_identity::finish::Step::Names(chain, cmd) = step else { continue };
        let cmd = serde_json::to_value(&cmd).map_err(|e| crate::api::unavailable(&e.to_string()))?;
        // Each step on its own request id: two of them may land on one shard (`ident::commit_system_as`).
        let done = crate::ident::commit_system_as(c, chain, crate::mail::rid(), cmd).await?;
        match crate::ident::refused(&done).as_deref() {
            None => {}
            Some("Taken" | "Reserved") if i == 0 => return Err(taken()),
            // Past the commit point the `Audit` finisher completes the rename (`Owed::Login`).
            Some(e) if i > 0 => console_error!("rename {}: step {i} is left to the finisher: {e}", old.as_str()),
            Some(e) => return Err(crate::api::unavailable(&format!("the new username did not commit: {e}"))),
        }
    }
    Ok(Reply::json(200, crate::ident::user_json(c, me, new.as_str(), false)))
}

/// `DELETE /settings/account` with `{confirm_login, confirm_phrase, current_password, code}`: 202 `{deleted_at}`.
async fn delete_account(c: &Ctx<'_>, who: &Principal, me: AccountId, b: &Value) -> Answer {
    let login = login(c, me).await?;
    let typed = b["confirm_login"].as_str().unwrap_or("").trim();
    let mine = typed.eq_ignore_ascii_case(login.as_str()) || verified_address(c, me, typed).await?;
    if !mine {
        return Err(invalid("User", "confirm_login", "invalid", "Type your username exactly"));
    }
    if b["confirm_phrase"].as_str().map(str::trim) != Some(DELETE_PHRASE) {
        return Err(invalid("User", "confirm_phrase", "invalid", &format!("Type {DELETE_PHRASE} to confirm")));
    }
    reauth(c, who, me, b).await?;
    let row = crate::account_row(c, me).await.map_err(|e| crate::api::unavailable(&e))?;
    let now = crate::now();
    let retain_until = Timestamp(now.0 + own_keep_ms(crate::retain_ms(c)));
    let op =
        graftyard_identity::AuthzOp::DeleteOwnAccount { retain_until, suspended: row.is_some_and(|r| r.suspended) };
    let cmd = json!({ "cred": who.credential_shard(), "op": op });
    let done = crate::ident::commit_owner(c, ChainId::Authz(me), me, cmd).await?;
    match crate::ident::refused(&done).as_deref() {
        None => {}
        Some("Forbidden") => {
            return Err(Reply::error(403, "A site admin's account is deleted by another site admin", DOC));
        }
        Some("AlreadyDeleted") => return Err(Reply::error(409, "The account is already deleted", DOC)),
        Some(e) => return Err(crate::api::unavailable(&format!("the delete did not commit: {e}"))),
    }
    // The row suspended in band, so the account's sessions and tokens stop at once; the finisher does it otherwise.
    crate::admin::put_suspended(c, login.as_str(), me, row, true).await;
    Ok(Reply::json(202, json!({ "deleted_at": graftyard_wire::time::iso(now) })))
}

/// How long a self-service delete keeps its tombstone: `OWN_DELETE_KEEP_MS`, or a test install's shorter
/// `x-graft-test-retain-ms` (`crate::retain_ms`, which answers 90 days without one).
fn own_keep_ms(retain_ms: u64) -> u64 {
    retain_ms.min(graftyard_identity::purge::OWN_DELETE_KEEP_MS)
}

/// Whether `typed` is one of the account's verified addresses, which GHES's dialog also takes.
async fn verified_address(c: &Ctx<'_>, me: AccountId, typed: &str) -> std::result::Result<bool, Reply> {
    if !typed.contains('@') {
        return Ok(false);
    }
    let fold = crate::ui::identity_fold(c, me).await.map_err(|e| crate::api::unavailable(&e))?;
    Ok(fold.is_some_and(|f| f.email().verified().any(|a| a.as_str().eq_ignore_ascii_case(typed))))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// F406: a user's own delete keeps 14 days, not a site admin's 90, and a test install's shorter retention wins.
    #[test]
    fn a_self_delete_keeps_a_fortnight_or_the_test_installs_shorter_retention() {
        let keep = graftyard_identity::purge::OWN_DELETE_KEEP_MS;
        assert_eq!(own_keep_ms(graftyard_identity::RETAIN_DELETED_MS), keep);
        assert_eq!(own_keep_ms(60_000), 60_000);
        assert_eq!(keep, 14 * 86_400_000);
    }
}
