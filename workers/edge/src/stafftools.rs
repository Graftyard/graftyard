//! F62 stafftools: the site admin console's lists under `/_t/ui/stafftools/` (`decisions/DECISIONS.md`,
//! "`stafftools-views`"), for a site admin only: anyone else gets 404, as `crate::admin`'s routes answer. GHES 3.22's
//! REST has no site-admin index with suspension and two-factor state, and no list of the install's Apps.
//!
//! - **Which accounts.** No row lists every account: logins live on 1,024 `Names` shards with no index (F416). The
//!   lists start from the install's own `Authz` fold, its members (the site admins) and its SCIM users, add the orgs
//!   each of those belongs to (`MemberRows`, F62 group 9) and those orgs' members, and stop at `LIST_MAX` users and
//!   `LIST_MAX` orgs. Any other user opens by its login (`users/{login}`).
//! - **Users.** The `Account` row's suspension, with the time and reason of the newest suspend line a site admin wrote
//!   on the account's `Identity` audit; the `Identity` fold's creation time, first verified address and second factor;
//!   the `Authz` fold's tombstone. No row keeps a name or an LDAP DN (the LDAP sign-in keeps the DN's digest).
//! - **Repositories.** Each listed owner's `Live` names, up to `LIST_MAX`, each read as `GET /repos/{o}/{r}` reads it
//!   but without the read gate, since a site admin sees every repository's name; `unlocked_until` is the caller's own
//!   live unlock. No repository is ever locked by a migration (F283).
//! - **Apps.** The Apps the install's account owns and those installed on it.

use std::collections::{BTreeMap, BTreeSet};

use graftyard_identity::{
    AccountKind, Actor, AuthzFold, AuthzRead, IdentityFold, OrgRole, RETAIN_DELETED_MS, RepoEntry, UserId,
};
use graftyard_types::{AccountId, ChainId, RepoId, Timestamp};
use graftyard_wire::{Host, Reply};
use serde_json::{Value, json};
use worker::*;

use crate::Ctx;
use crate::api::unavailable;

/// The most users, orgs and repositories one list shows [guess: a first page whose reads stay a few hundred
/// subrequests].
const LIST_MAX: usize = 100;
/// Reads in flight at once, under the runtime's six connections waiting for headers (`research/cloudflare.md`).
const AT_ONCE: usize = 6;

type Answer = std::result::Result<Reply, Reply>;
type Folds = Vec<(AccountId, AuthzFold)>;

/// `GET /_t/ui/stafftools/{users, users/{login}, orgs, repos, apps}`; `None` for any other path.
pub async fn ui_route(c: &Ctx<'_>, req: &Request, segs: &[&str]) -> Result<Option<Reply>> {
    let tail = match (req.method(), segs) {
        (Method::Get, ["stafftools", tail @ ..])
            if matches!(tail, ["users" | "orgs" | "repos" | "apps"] | ["users", _]) =>
        {
            tail
        }
        _ => return Ok(None),
    };
    let Some(who) = crate::authenticate(c, req).await? else {
        return Ok(Some(Reply::error(401, "Requires authentication", "rest")));
    };
    let Actor::User(admin) = who.actor else { return Ok(Some(Reply::not_found())) };
    let install = match crate::admin::site_fold(c).await {
        Ok(f) if f.is_admin(admin) => f,
        Ok(_) => return Ok(Some(Reply::not_found())),
        Err(r) => return Ok(Some(r)),
    };
    c.read_class.set(true);
    let host = Host::new(&c.cfg.host, false).map_err(|e| Error::RustError(e.to_string()))?;
    let r = match tail {
        ["users", login] => user(c, &host, &install, &crate::ui::decode(login)).await,
        ["apps"] => apps(c, &install).await,
        [what] => match walk(c, &install).await {
            Ok((users, orgs)) => match *what {
                "users" => user_list(c, &host, &install, &users).await,
                "orgs" => org_list(c, &host, &orgs).await,
                _ => Box::pin(repo_list(c, &host, admin.0, &install, &users, &orgs)).await,
            },
            Err(e) => Err(unavailable(&e)),
        },
        _ => unreachable!("matched above"),
    };
    Ok(Some(r.unwrap_or_else(|x| x)))
}

/// Each account's `Authz` fold, `AT_ONCE` at a time; an account with none is left out.
async fn folds(c: &Ctx<'_>, ids: Vec<AccountId>) -> std::result::Result<Folds, String> {
    let mut out = Vec::new();
    for batch in ids.chunks(AT_ONCE) {
        let reads = batch.iter().map(|a| async move { (*a, crate::ident::authz_of(c, *a).await) });
        for (a, f) in futures_util::future::join_all(reads).await {
            out.extend(f?.map(|f| (a, f)));
        }
    }
    Ok(out)
}

/// The users and orgs the lists show, each with its `Authz` fold, in id order (see the module's "Which accounts").
async fn walk(c: &Ctx<'_>, install: &AuthzFold) -> std::result::Result<(Folds, Folds), String> {
    let me = graftyard_identity::install_account();
    let mut seen = BTreeSet::from([me]);
    let seed: Vec<AccountId> =
        install.members.keys().map(|u| u.0).chain(install.scim().users.keys().copied()).collect();
    let seed: Vec<AccountId> = seed.into_iter().filter(|a| seen.insert(*a)).take(LIST_MAX).collect();
    let is = |k: AccountKind| move |(_, f): &(AccountId, AuthzFold)| f.opened == Some(k);
    let mut users: Folds = folds(c, seed).await?.into_iter().filter(is(AccountKind::User)).collect();
    let org_ids: BTreeSet<AccountId> = users.iter().flat_map(|(_, f)| f.member_rows().orgs.keys().copied()).collect();
    let org_ids: Vec<AccountId> = org_ids.into_iter().filter(|o| seen.insert(*o)).take(LIST_MAX).collect();
    let orgs: Folds = folds(c, org_ids).await?.into_iter().filter(is(AccountKind::Org)).collect();
    let room = LIST_MAX.saturating_sub(users.len());
    let more: BTreeSet<AccountId> = orgs.iter().flat_map(|(_, f)| f.members.keys().map(|u| u.0)).collect();
    let more: Vec<AccountId> = more.into_iter().filter(|a| seen.insert(*a)).take(room).collect();
    users.extend(folds(c, more).await?.into_iter().filter(is(AccountKind::User)));
    users.sort_by_key(|(a, _)| *a);
    Ok((users, orgs))
}

/// The logins of `ids`, from their `Names` shards.
async fn logins(c: &Ctx<'_>, ids: impl Iterator<Item = AccountId>) -> BTreeMap<i64, String> {
    let ids: BTreeSet<AccountId> = ids.collect();
    crate::api::account_logins(c, &ids, usize::MAX).await
}

/// A tombstone as the console's `Tombstone`: when, until when, and who, by login when it read.
fn tombstone(f: &AuthzFold, logins: &BTreeMap<i64, String>) -> Value {
    let Some(t) = f.tombstone() else { return Value::Null };
    let by = logins.get(&t.actor.0.0).cloned().unwrap_or_else(|| t.actor.0.0.to_string());
    let iso = graftyard_wire::time::iso;
    json!({ "deleted_at": iso(Timestamp(t.retain_until.0.saturating_sub(RETAIN_DELETED_MS))),
        "retain_until": iso(t.retain_until), "deleted_by": by })
}

/// The time and reason of the newest suspend line a site admin wrote on the account's audit, while it is newer than
/// any unsuspend line (`crate::enterprise_admin`, `suspend`; `graftyard_identity::admin_audit_line`).
fn suspension(i: &IdentityFold) -> Option<(String, Option<String>)> {
    let last =
        i.audit.iter().rev().find(|e| e.action.starts_with("suspend by ") || e.action.starts_with("unsuspend by "))?;
    let reason = last.action.split_once("): ").map(|(_, r)| r.to_owned());
    last.action.starts_with("suspend by ").then(|| (graftyard_wire::time::iso(last.at), reason))
}

/// One user as the console's `StaffUser`; `suspended` is its `Account` row's.
fn user_json(
    host: &Host,
    install: &AuthzFold,
    (a, f): (AccountId, &AuthzFold),
    login: &str,
    suspended: bool,
    ident: Option<&IdentityFold>,
    logins: &BTreeMap<i64, String>,
) -> Value {
    let mut v = graftyard_api::wire::account_json(host, a, login, false, install.is_admin(UserId(a)));
    let created = ident.and_then(|i| i.created.as_ref()).map(|c| graftyard_wire::time::iso(c.created));
    // A suspension with no site admin's line (an account created suspended, or one SCIM deactivated) shows from the
    // account's creation [inference: the closest time a row keeps].
    let (at, reason) = match ident.filter(|_| suspended).and_then(suspension) {
        Some((at, reason)) => (Some(at), reason),
        None if suspended => (Some(created.clone().unwrap_or_else(|| graftyard_wire::time::iso(Timestamp(0)))), None),
        None => (None, None),
    };
    let email = ident.and_then(|i| {
        let e = i.email();
        e.verified().next().or_else(|| e.addresses.keys().next()).map(|x| x.as_str().to_owned())
    });
    let fields = json!({ "name": null, "email": email, "created_at": created,
        "suspended_at": at, "suspension_reason": reason, "ldap_dn": null, "ldap_sync": "never",
        "ldap_synced_at": null, "two_factor": ident.is_some_and(|i| i.factors().enabled()), "public_repos": 0,
        "deleted": tombstone(f, logins) });
    if let (Some(o), Value::Object(m)) = (v.as_object_mut(), fields) {
        o.extend(m);
    }
    v
}

/// Each user's `StaffUser`, reading its `Account` row and `Identity` fold `AT_ONCE` at a time.
async fn render_users(
    c: &Ctx<'_>,
    host: &Host,
    install: &AuthzFold,
    users: &[(AccountId, AuthzFold)],
) -> std::result::Result<Vec<Value>, Reply> {
    let ids = users.iter().map(|(a, _)| *a).chain(users.iter().filter_map(|(_, f)| f.tombstone().map(|t| t.actor)));
    let logins = logins(c, ids).await;
    let mut out = Vec::new();
    for batch in users.chunks(AT_ONCE) {
        let reads = batch.iter().map(|(a, _)| async move {
            let (row, ident) =
                futures_util::future::join(crate::account_row(c, *a), crate::ui::identity_fold(c, *a)).await;
            Ok::<_, String>((row?, ident?))
        });
        for ((a, f), got) in batch.iter().zip(futures_util::future::join_all(reads).await) {
            let (row, ident) = got.map_err(|e| unavailable(&e))?;
            let Some(login) = logins.get(&a.0.0) else { continue };
            let suspended = row.is_some_and(|r| r.suspended);
            out.push(user_json(host, install, (*a, f), login, suspended, ident.as_ref(), &logins));
        }
    }
    Ok(out)
}

async fn user_list(c: &Ctx<'_>, host: &Host, install: &AuthzFold, users: &[(AccountId, AuthzFold)]) -> Answer {
    Ok(Reply::json(200, Value::Array(render_users(c, host, install, users).await?)))
}

/// `users/{login}`: any user by its login, listed or not; an org or an unknown login is 404.
async fn user(c: &Ctx<'_>, host: &Host, install: &AuthzFold, login: &str) -> Answer {
    let a = match crate::ident::account_of(c, login).await {
        Ok(Some((a, AccountKind::User))) => a,
        Ok(_) => return Err(Reply::not_found()),
        Err(e) => return Err(unavailable(&e)),
    };
    let f = match crate::ident::authz_of(c, a).await {
        Ok(Some(f)) => f,
        Ok(None) => return Err(Reply::not_found()),
        Err(e) => return Err(unavailable(&e)),
    };
    let mut v = render_users(c, host, install, &[(a, f)]).await?;
    v.pop().map(|v| Reply::json(200, v)).ok_or_else(Reply::not_found)
}

/// The listed orgs as the console's `StaffOrg`: owners by login, member and repository counts, and a tombstone.
async fn org_list(c: &Ctx<'_>, host: &Host, orgs: &[(AccountId, AuthzFold)]) -> Answer {
    let admins = |f: &AuthzFold| -> Vec<AccountId> {
        f.members.iter().filter(|(_, r)| **r == OrgRole::Admin).map(|(u, _)| u.0).collect()
    };
    let ids = orgs.iter().flat_map(|(o, f)| std::iter::once(*o).chain(admins(f)).chain(f.tombstone().map(|t| t.actor)));
    let logins = logins(c, ids).await;
    let out: Vec<Value> = orgs
        .iter()
        .filter_map(|(o, f)| {
            let login = logins.get(&o.0.0)?;
            let mut v = graftyard_api::enterprise_admin::organization_simple(host, *o, login);
            let owners: Vec<&String> = admins(f).iter().filter_map(|u| logins.get(&u.0.0)).collect();
            let repos = f.names.values().filter(|e| matches!(e, RepoEntry::Live { .. })).count();
            v["name"] = Value::Null;
            v["admins"] = json!(owners);
            v["members"] = json!(f.members.len());
            v["repositories"] = json!(repos);
            v["deleted"] = tombstone(f, &logins);
            Some(v)
        })
        .collect();
    Ok(Reply::json(200, Value::Array(out)))
}

/// The listed owners' repositories, the install's own first, as the console's `StaffRepo`, in owner and name order.
async fn repo_list(
    c: &Ctx<'_>,
    host: &Host,
    admin: AccountId,
    install: &AuthzFold,
    users: &[(AccountId, AuthzFold)],
    orgs: &[(AccountId, AuthzFold)],
) -> Answer {
    let me = graftyard_identity::install_account();
    let owners: Vec<(AccountId, &AuthzFold)> =
        std::iter::once((me, install)).chain(orgs.iter().chain(users).map(|(a, f)| (*a, f))).collect();
    let logins = logins(c, owners.iter().map(|(a, _)| *a)).await;
    let mut names: Vec<(&str, String, AccountId, RepoId, &AuthzFold)> = owners
        .iter()
        .filter(|(_, f)| graftyard_identity::edge::account_shown(*f))
        .filter_map(|(a, f)| Some((logins.get(&a.0.0)?.as_str(), *a, *f)))
        .flat_map(|(login, a, f)| {
            f.names.iter().filter_map(move |(k, e)| match e {
                RepoEntry::Live { repo, .. } => Some((login, k.as_str().to_owned(), a, *repo, f)),
                _ => None,
            })
        })
        .collect();
    names.sort_by(|x, y| (x.0, &x.1).cmp(&(y.0, &y.1)));
    names.truncate(LIST_MAX);
    let mut out = Vec::new();
    for batch in names.chunks(AT_ONCE) {
        let reads = batch
            .iter()
            .map(|(login, name, owner, repo, f)| Box::pin(repo_one(c, host, admin, *owner, login, name, *repo, f)));
        for got in futures_util::future::join_all(reads).await {
            out.extend(got.map_err(|e| unavailable(&e))?);
        }
    }
    Ok(Reply::json(200, Value::Array(out)))
}

/// One repository's `full-repository` with the console's two fields, or `None` when its group is gone.
#[allow(clippy::too_many_arguments)]
async fn repo_one(
    c: &Ctx<'_>,
    host: &Host,
    admin: AccountId,
    owner: AccountId,
    login: &str,
    name: &str,
    repo: RepoId,
    a: &AuthzFold,
) -> std::result::Result<Option<Value>, String> {
    let Some(record) = crate::placement(c, owner).await? else { return Ok(None) };
    let r = crate::Repo::new(repo, owner, record.clone());
    let route = graftyard_api::narrow::Route::Rest {
        tail: Vec::new(),
        query: String::new(),
        path: format!("/repos/{login}/{name}"),
        agent: false,
    };
    let gate = crate::api::Gate::Invitees;
    let read = |rows| crate::api::read_repo(c, r.clone(), login, name, None, Some(a.clone()), rows, gate);
    let mut rd = match read(crate::api::Rows::Api(route)).await.map_err(|e| e.to_string())? {
        Ok(rd) => rd,
        Err(x) if x.status == 404 => return Ok(None),
        Err(x) => return Err(format!("{login}/{name}: {}", x.status)),
    };
    if rd.dir.picks.missed() {
        rd = match read(crate::api::Rows::Core).await.map_err(|e| e.to_string())? {
            Ok(rd) => rd,
            Err(x) if x.status == 404 => return Ok(None),
            Err(x) => return Err(format!("{login}/{name}: {}", x.status)),
        };
    }
    let mut v = graftyard_api::repos::full_repository(&rd.view(host));
    // Only a private repository shows the unlock control, so only its unlock is read.
    let until = if v["visibility"] == "private" { unlocked_until(c, admin, repo, &record).await } else { None };
    v["locked_by_migration"] = Value::Null;
    v["unlocked_until"] = json!(until.map(graftyard_wire::time::iso));
    Ok(Some(v))
}

/// When the caller's own site-admin unlock of `repo` ends, while it holds (`crate::admin::unlocked`).
async fn unlocked_until(
    c: &Ctx<'_>,
    admin: AccountId,
    repo: RepoId,
    record: &graftyard_types::PlacementRecord,
) -> Option<Timestamp> {
    let q = json!({ "q": { "siteAdmin": admin.0.0 } }).to_string();
    let (v, _, _) =
        graftyard_lookup::call_opt(&c.bindings(), ChainId::Repo(repo), record, "/read", q.as_bytes()).await.ok()??;
    v["value"]["unlock"]["until"].as_u64().filter(|t| *t > crate::now().0).map(Timestamp)
}

/// The Apps the install's account owns, then those installed on it, as the console's `InstallApp`, in id order.
async fn apps(c: &Ctx<'_>, install: &AuthzFold) -> Answer {
    let mut out: BTreeMap<i64, Value> = BTreeMap::new();
    let pages = &install.app_pages().apps;
    for (id, rec) in install.more.apps.iter().filter(|(id, _)| !install.more.closed.contains(*id)) {
        let description = pages.get(id).map(|p| &*p.description).unwrap_or_default();
        out.insert(
            id.0.0,
            json!({ "app_id": id.0.0, "slug": rec.slug.as_str(), "name": &*rec.name, "owned": true,
            "description": description }),
        );
    }
    let installed: BTreeSet<graftyard_identity::AppId> = install
        .more
        .installations
        .values()
        .filter_map(|s| s.row.as_ref().map(|r| r.app))
        .filter(|a| !out.contains_key(&a.0.0))
        .collect();
    for app in installed {
        if let Some((_, rec)) = crate::ident::app_record(c, app).await? {
            out.insert(
                app.0.0,
                json!({ "app_id": app.0.0, "slug": rec.slug.as_str(), "name": &*rec.name,
                "owned": false, "description": "" }),
            );
        }
    }
    Ok(Reply::json(200, Value::Array(out.into_values().collect())))
}
