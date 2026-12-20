//! F62 group 7: GitHub App installations, as the installations settings page and the install page use them
//! (`decisions/DECISIONS.md`, "`install-page`"). Served once Authz 0x12.34 is enabled.
//!
//! - `POST /_t/ui/settings/installations`, `PATCH` and `DELETE /_t/ui/settings/installations/{id}`, under the
//!   account's own web session only: the install draws a random positive id in the front's cell bits, commits its
//!   `RegisterInstallation` route on `Names` (the commit point; a taken id is drawn again, as an OAuth app's client id
//!   is), then `InstallApp` on the target's `Authz` chain. The uninstall is `Uninstall`.
//! - GHES 3.22's `GET /user/installations`, `GET /user/installations/{id}/repositories`, `PUT` and `DELETE
//!   /user/installations/{id}/repositories/{repository_id}` and `GET /apps/{app_slug}`. GHES lists, to an App's user
//!   access token, that App's installations the user can reach. Here a session or a classic token lists every App's
//!   installations on the caller's own account, which the page needs, and a `ghu_` only its own App's. No row lists the
//!   orgs an account belongs to, so an org's installations are not listed (F412); the routes by id serve them to the
//!   org's admins.
//! - Only the owner's admins see or change an installation: the user itself, or an org's admins, as GHES lets only an
//!   org owner configure the org's installations.

use graftyard_identity::{
    AccountKind, AppId, AppRecord, AuthzFold, AuthzRead, InstallationId, InstallationRow, NameKey, Principal,
    RepoScope, UserId, name_shard,
};
use graftyard_types::{AccountId, ChainId, DbId, RepoId};
use graftyard_wire::{Page, Reply};
use serde_json::{Value, json};
use worker::*;

use crate::Ctx;
use crate::usertok::{invalid, session_account};

const R: &str = "Installation";
const DOC_LIST: &str = "rest/apps/installations#list-app-installations-accessible-to-the-user-access-token";
const DOC_REPOS: &str = "rest/apps/installations#list-repositories-accessible-to-the-user-access-token";
const DOC_ADD: &str = "rest/apps/installations#add-a-repository-to-an-app-installation";
const DOC_SLUG: &str = "rest/apps/apps#get-an-app";

type Answer = std::result::Result<Reply, Reply>;

/// Whether installations are served: 0x12.34 is enabled.
pub fn on(c: &Ctx<'_>) -> bool {
    c.cfg.enabled.contains(&graftyard_identity::AUTHZ_FORMAT_V34)
}

/// The page's `/_t/ui` routes; `None` for any other path, and for every path before 0x12.34 is enabled.
pub async fn ui_route(c: &Ctx<'_>, req: &mut Request, segs: &[&str]) -> Result<Option<Reply>> {
    let method = req.method();
    let route = matches!(
        (&method, segs),
        (Method::Post, ["settings", "installations"])
            | (Method::Patch | Method::Delete, ["settings", "installations", _])
    );
    if !route || !on(c) {
        return Ok(None);
    }
    let (who, me) = match session_account(c, req).await? {
        Ok(x) => x,
        Err(r) => return Ok(Some(r)),
    };
    let r = match (method, &segs[2..]) {
        (Method::Post, []) => create(c, req, &who, me).await,
        (Method::Patch, [id]) => selection(c, req, &who, me, id).await,
        (_, [id]) => uninstall(c, &who, me, id).await,
        _ => Err(Reply::not_found()),
    };
    Ok(Some(r.unwrap_or_else(|x| x)))
}

/// The REST routes; `None` for any other path, and for every path before 0x12.34 is enabled.
pub async fn rest_route(c: &Ctx<'_>, req: &mut Request, segs: &[&str], query: &str) -> Result<Option<Reply>> {
    if !on(c) {
        return Ok(None);
    }
    let method = req.method();
    let r = match (&method, segs) {
        (Method::Get, ["user", "installations"]) => list(c, req, query).await?,
        (Method::Get, ["user", "installations", id, "repositories"]) => repositories(c, req, id, query).await?,
        (Method::Put | Method::Delete, ["user", "installations", id, "repositories", repo]) => {
            repository(c, req, method == Method::Put, id, repo).await?
        }
        (Method::Get, ["apps", slug]) => by_slug(c, req, slug).await?,
        _ => return Ok(None),
    };
    Ok(Some(r.unwrap_or_else(|x| x)))
}

fn unavailable(e: impl std::fmt::Display) -> Reply {
    crate::api::unavailable(&e.to_string())
}

async fn fold(c: &Ctx<'_>, owner: AccountId) -> std::result::Result<AuthzFold, Reply> {
    crate::ident::authz_of(c, owner).await.map_err(unavailable)?.ok_or_else(Reply::not_found)
}

/// The App with this slug and its owner, through its `Names` slug row and the owner's record.
async fn app_by_slug(c: &Ctx<'_>, slug: &str) -> std::result::Result<Option<(AccountId, AppRecord)>, Reply> {
    let Ok(slug) = graftyard_identity::Slug::parse(slug) else { return Ok(None) };
    let route = ChainId::Names(name_shard(&NameKey::AppSlug(slug.clone())));
    let v = crate::system_read(c, route, json!({ "slug": slug.as_str() })).await.map_err(unavailable)?;
    let Some(app) = v["slug"]["app"].as_i64().map(|a| AppId(DbId(a))) else { return Ok(None) };
    crate::ident::app_record(c, app).await
}

/// The installation's App and owner, from its `Names` route.
async fn route_of(c: &Ctx<'_>, id: InstallationId) -> std::result::Result<Option<(AppId, AccountId)>, Reply> {
    let chain = ChainId::Names(name_shard(&NameKey::Installation(id)));
    let v = crate::system_read(c, chain, json!({ "installation": id.0.0 })).await.map_err(unavailable)?;
    serde_json::from_value(v["installation"].clone()).map_err(unavailable)
}

/// An installation the caller administers: its id parsed, its route, its owner's fold with a live row, and its App's
/// record. 404 for anything else, as GHES answers an installation the caller cannot manage.
struct Found {
    id: InstallationId,
    owner: AccountId,
    fold: AuthzFold,
    row: InstallationRow,
    since: graftyard_types::Timestamp,
    app_owner: AccountId,
    app: AppRecord,
}

async fn find(c: &Ctx<'_>, me: AccountId, id: &str) -> std::result::Result<Found, Reply> {
    let id = id.parse::<i64>().ok().filter(|i| *i > 0).map(|i| InstallationId(DbId(i))).ok_or_else(Reply::not_found)?;
    let (app, owner) = route_of(c, id).await?.ok_or_else(Reply::not_found)?;
    let fold = fold(c, owner).await?;
    if !fold.is_admin(UserId(me)) {
        return Err(Reply::not_found());
    }
    let st = fold.installation(id).cloned().ok_or_else(Reply::not_found)?;
    let row = st.row.clone().ok_or_else(Reply::not_found)?;
    let (app_owner, rec) = crate::ident::app_record(c, app).await?.ok_or_else(Reply::not_found)?;
    Ok(Found { id, owner, fold, row, since: st.not_before, app_owner, app: rec })
}

/// GHES's `installation` for one row.
async fn render(c: &Ctx<'_>, f: &Found) -> std::result::Result<Value, Reply> {
    let host = graftyard_wire::Host::new(&c.cfg.host, false).map_err(unavailable)?;
    let login = crate::ident::login(c, f.owner).await.unwrap_or_default();
    let org = f.fold.opened() == Some(AccountKind::Org);
    let account = crate::ident::user_json(c, f.owner, &login, org);
    Ok(graftyard_api::rest::installation(&host, &f.app, f.id, (&f.row, f.since), (f.owner, &login, org), account))
}

/// Commits `InstallApp` for `row` on the owner's chain under the caller's session.
async fn put(
    c: &Ctx<'_>,
    who: &Principal,
    owner: AccountId,
    id: InstallationId,
    row: &InstallationRow,
    app_owner: AccountId,
) -> std::result::Result<(), Reply> {
    let op = json!({ "InstallApp": { "id": id, "row": row, "app_owner": app_owner } });
    let cmd = json!({ "cred": who.credential_shard(), "op": op });
    let done = crate::ident::commit_owner_as(c, ChainId::Authz(owner), owner, crate::mail::rid(), cmd).await?;
    match crate::ident::refused(&done).as_deref() {
        None => Ok(()),
        Some("NotOwnApp") => {
            Err(invalid(R, "account", "invalid", "This App can only be installed on its owner's account"))
        }
        Some("Taken") => Err(invalid(R, "account", "already_exists", "The App is already installed on this account")),
        Some("Forbidden") => Err(Reply::error(403, "You cannot install Apps on this account", "rest")),
        Some("NoApp" | "NotClaimed") => Err(Reply::not_found()),
        Some(e) => Err(unavailable(format!("the installation did not commit: {e}"))),
    }
}

/// The repositories `ids` names, each one the owner holds `Live`; 422 for any other.
fn owned(fold: &AuthzFold, ids: &[RepoId]) -> std::result::Result<RepoScope, Reply> {
    let live: Vec<RepoId> = fold
        .names
        .values()
        .filter_map(|e| match e {
            graftyard_identity::RepoEntry::Live { repo, .. } => Some(*repo),
            _ => None,
        })
        .collect();
    if ids.iter().any(|r| !live.contains(r)) {
        return Err(invalid(R, "repositories", "invalid", "A repository is not the account's"));
    }
    let mut v: Vec<RepoId> = ids.to_vec();
    v.sort();
    v.dedup();
    Ok(RepoScope::Selected(v.into_iter().collect()))
}

/// `POST /settings/installations`: `{app_slug, account, repository_selection, repository_ids}`. The App's own
/// permissions are the installation's, as GitHub's install asks for no others.
async fn create(c: &Ctx<'_>, req: &mut Request, who: &Principal, me: AccountId) -> Answer {
    let b: Value = req.json().await.unwrap_or(Value::Null);
    let (app_owner, rec) = app_by_slug(c, b["app_slug"].as_str().unwrap_or("")).await?.ok_or_else(Reply::not_found)?;
    let account = b["account"].as_str().unwrap_or("");
    let not_yours = || invalid(R, "account", "invalid", "You cannot install on that account");
    let (owner, _) = crate::ident::account_of(c, account).await.map_err(unavailable)?.ok_or_else(not_yours)?;
    let f = fold(c, owner).await.map_err(|_| not_yours())?;
    if !f.is_admin(UserId(me)) {
        return Err(not_yours());
    }
    let repos = match b["repository_selection"].as_str() {
        Some("all") => RepoScope::All,
        Some("selected") => {
            let ids: Vec<RepoId> = b["repository_ids"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_i64)
                .map(|i| RepoId(DbId(i)))
                .collect();
            if ids.is_empty() {
                return Err(invalid(R, "repositories", "missing_field", "Select at least one repository"));
            }
            owned(&f, &ids)?
        }
        _ => return Err(invalid(R, "repository_selection", "invalid", "repository_selection is all or selected")),
    };
    // `InstallApp` refuses both of these; answering them first leaves no id route behind.
    if !rec.public && app_owner != owner {
        return Err(invalid(R, "account", "invalid", "This App can only be installed on its owner's account"));
    }
    if f.more.installations.values().any(|s| s.row.as_ref().is_some_and(|r| r.app == rec.id)) {
        return Err(invalid(R, "account", "already_exists", "The App is already installed on this account"));
    }
    let row = InstallationRow { app: rec.id, repos, permissions: rec.permissions.clone() };
    let cell = crate::cell::front(c.env).map_or(0, |cells| cells.own);
    let mut id = None;
    for _ in 0..3 {
        let draw = u64::from_le_bytes(crate::rand10()[..8].try_into().expect("8 bytes"));
        let block = (draw >> 16) as u32 % (DbId::MAX_BLOCK + 1);
        let Some(cand) = DbId::pack(cell, block.max(1), draw as u16).map(InstallationId) else { continue };
        let route = ChainId::Names(name_shard(&NameKey::Installation(cand)));
        let op = json!({ "RegisterInstallation": { "id": cand, "app": rec.id, "owner": owner } });
        let cmd = json!({ "cred": who.credential_shard(), "op": op });
        let done = crate::ident::commit_system_as(c, route, crate::mail::rid(), cmd).await?;
        match crate::ident::refused(&done).as_deref() {
            None => {
                id = Some(cand);
                break;
            }
            Some("Taken" | "Reserved") => continue,
            Some("Forbidden") => return Err(not_yours()),
            Some(e) => return Err(unavailable(format!("the installation id did not commit: {e}"))),
        }
    }
    let id = id.ok_or_else(|| unavailable("no free installation id in 3 draws"))?;
    put(c, who, owner, id, &row, app_owner).await?;
    let found = find(c, me, &id.0.0.to_string()).await?;
    Ok(Reply::json(201, render(c, &found).await?))
}

/// `PATCH /settings/installations/{id}`: `{repository_selection}`. To `selected` keeps the repositories the
/// installation reaches now, every repository the owner holds when it reached all, as GitHub's form starts from them.
async fn selection(c: &Ctx<'_>, req: &mut Request, who: &Principal, me: AccountId, id: &str) -> Answer {
    let f = find(c, me, id).await?;
    let b: Value = req.json().await.unwrap_or(Value::Null);
    let repos = match (b["repository_selection"].as_str(), &f.row.repos) {
        (Some("all"), _) => RepoScope::All,
        (Some("selected"), RepoScope::Selected(s)) => RepoScope::Selected(s.clone()),
        (Some("selected"), RepoScope::All) => {
            let all: Vec<RepoId> = live_repos(&f.fold);
            if all.is_empty() {
                return Err(invalid(R, "repositories", "missing_field", "Select at least one repository"));
            }
            RepoScope::Selected(all.into_iter().collect())
        }
        _ => return Err(invalid(R, "repository_selection", "invalid", "repository_selection is all or selected")),
    };
    let row = InstallationRow { repos, ..f.row.clone() };
    put(c, who, f.owner, f.id, &row, f.app_owner).await?;
    let found = find(c, me, id).await?;
    Ok(Reply::json(200, render(c, &found).await?))
}

fn live_repos(fold: &AuthzFold) -> Vec<RepoId> {
    fold.names
        .values()
        .filter_map(|e| match e {
            graftyard_identity::RepoEntry::Live { repo, .. } => Some(*repo),
            _ => None,
        })
        .collect()
}

/// `DELETE /settings/installations/{id}`: `Uninstall` on the owner's chain.
async fn uninstall(c: &Ctx<'_>, who: &Principal, me: AccountId, id: &str) -> Answer {
    let f = find(c, me, id).await?;
    let cmd = json!({ "cred": who.credential_shard(), "op": { "Uninstall": { "id": f.id } } });
    let done = crate::ident::commit_owner_as(c, ChainId::Authz(f.owner), f.owner, crate::mail::rid(), cmd).await?;
    match crate::ident::refused(&done).as_deref() {
        None | Some("NoInstallation") => Ok(Reply::empty(204)),
        Some("Forbidden") => Err(Reply::not_found()),
        Some(e) => Err(unavailable(format!("the uninstall did not commit: {e}"))),
    }
}

/// The caller of a REST route: a user, by a session, a classic token, or an App's `ghu_` (which reaches only its
/// App's installations). An installation token or another caller is 403, as GHES answers.
async fn caller(
    c: &Ctx<'_>,
    req: &Request,
    doc: &str,
) -> Result<std::result::Result<(Principal, AccountId, Option<AppId>), Reply>> {
    let Some(who) = crate::authenticate(c, req).await? else {
        return Ok(Err(Reply::error(401, "Requires authentication", doc)));
    };
    let graftyard_identity::Actor::User(me) = who.actor else {
        let m = "You must authenticate with an access token authorized to a GitHub App in order to list installations";
        return Ok(Err(Reply::error(403, m, doc)));
    };
    let fields = c.token_fields.borrow().clone();
    let app = fields.as_ref().and_then(|f| f.app);
    if app.is_none() && !graftyard_identity::acts_on_account(fields.as_ref()) {
        return Ok(Err(Reply::error(403, "Resource not accessible by personal access token", doc)));
    }
    Ok(Ok((who, me.0, app)))
}

/// `GET /_t/ui/repos/{o}/{r}/installations` (F62): the owner's installations that reach `repo` (all repositories, or
/// selected with it), as GHES's `installation`, in id order, from the owner's `Authz` fold `authz` the read already
/// holds; the Actions App's own row is left out, as GitHub lists no installation for it. GHES 3.22's REST lists only
/// the installation of the authenticated App on a repository.
pub(crate) async fn repo_installations(c: &Ctx<'_>, owner: AccountId, authz: &AuthzFold, repo: RepoId) -> Reply {
    let mut items = Vec::new();
    for (id, st) in &authz.more.installations {
        let Some(row) = st.row.as_ref() else { continue };
        if graftyard_identity::stateless::is_actions_installation(*id) {
            continue;
        }
        let reaches = match &row.repos {
            graftyard_identity::RepoScope::All => true,
            graftyard_identity::RepoScope::Selected(ids) => ids.contains(&repo),
        };
        if !reaches {
            continue;
        }
        let Ok(Some((app_owner, app))) = crate::ident::app_record(c, row.app).await else { continue };
        let f = Found { id: *id, owner, fold: authz.clone(), row: row.clone(), since: st.not_before, app_owner, app };
        match render(c, &f).await {
            Ok(v) => items.push(v),
            Err(r) => return r,
        }
    }
    Reply::json(200, Value::Array(items))
}

/// `GET /user/installations`: `{total_count, installations}`, in id order.
async fn list(c: &Ctx<'_>, req: &Request, query: &str) -> Result<Answer> {
    let (_, me, only) = match caller(c, req, DOC_LIST).await? {
        Ok(x) => x,
        Err(r) => return Ok(Err(r)),
    };
    // The caller's own account only: no row lists the orgs an account belongs to (F412), so an org's installations
    // are reached by id from its own settings, not listed here.
    let accounts = match fold(c, me).await {
        Ok(f) => vec![(me, f)],
        Err(r) => return Ok(Err(r)),
    };
    let mut rows = Vec::new();
    for (owner, f) in accounts {
        for (id, st) in &f.more.installations {
            let Some(row) = st.row.as_ref().filter(|r| only.is_none_or(|a| a == r.app)) else { continue };
            if graftyard_identity::stateless::is_actions_installation(*id) {
                continue;
            }
            rows.push((*id, owner, f.clone(), row.clone(), st.not_before));
        }
    }
    rows.sort_by_key(|r| r.0);
    let page = Page::parse(query);
    let total = rows.len();
    let mut items = Vec::new();
    for (id, owner, fold, row, since) in rows.into_iter().skip(page.skip()).take(page.per_page) {
        let Ok(Some((app_owner, app))) = crate::ident::app_record(c, row.app).await else { continue };
        let f = Found { id, owner, fold, row, since, app_owner, app };
        match render(c, &f).await {
            Ok(v) => items.push(v),
            Err(r) => return Ok(Err(r)),
        }
    }
    Ok(Ok(Reply::json(200, json!({ "total_count": total, "installations": items }))))
}

/// `GET /user/installations/{id}/repositories`: the repositories the installation reaches that the caller may read,
/// as GHES's `repository`, with the installation's `repository_selection`.
async fn repositories(c: &Ctx<'_>, req: &Request, id: &str, query: &str) -> Result<Answer> {
    let (who, me, only) = match caller(c, req, DOC_REPOS).await? {
        Ok(x) => x,
        Err(r) => return Ok(Err(r)),
    };
    let f = match find(c, me, id).await {
        Ok(f) if only.is_none_or(|a| a == f.row.app) => f,
        Ok(_) => return Ok(Err(Reply::error(404, "Not Found", DOC_REPOS))),
        Err(r) => return Ok(Err(r)),
    };
    let mut reach: Vec<RepoId> = match &f.row.repos {
        RepoScope::All => live_repos(&f.fold),
        RepoScope::Selected(s) => s.iter().copied().filter(|r| f.fold.id_name(*r).is_some()).collect(),
    };
    reach.sort();
    let page = Page::parse(query);
    let total = reach.len();
    let host = match graftyard_wire::Host::new(&c.cfg.host, false) {
        Ok(h) => h,
        Err(e) => return Ok(Err(unavailable(e))),
    };
    let login = crate::ident::login(c, f.owner).await.unwrap_or_default();
    let record = match crate::placement(c, f.owner).await {
        Ok(Some(r)) => r,
        Ok(None) => return Ok(Err(Reply::not_found())),
        Err(e) => return Ok(Err(unavailable(e))),
    };
    let mut items = Vec::new();
    for repo in reach.into_iter().skip(page.skip()).take(page.per_page) {
        let Some(name) = f.fold.id_name(repo).map(|k| k.as_str().to_owned()) else { continue };
        let r = crate::Repo::new(repo, f.owner, record.clone());
        let rd = crate::api::read_repo(
            c,
            r,
            &login,
            &name,
            Some(&who),
            Some(f.fold.clone()),
            crate::api::Rows::Core,
            crate::api::Gate::Readers,
        )
        .await?;
        if let Ok(rd) = rd {
            items.push(graftyard_api::repos::full_repository(&rd.view(&host)));
        }
    }
    let selection = if matches!(f.row.repos, RepoScope::All) { "all" } else { "selected" };
    Ok(Ok(Reply::json(200, json!({ "total_count": total, "repository_selection": selection, "repositories": items }))))
}

/// `PUT` and `DELETE /user/installations/{id}/repositories/{repository_id}`: 204. The repository must be the
/// installation owner's. A delete from an installation on all repositories, or of its last repository, is 422, as
/// GHES answers.
async fn repository(c: &Ctx<'_>, req: &Request, add: bool, id: &str, repo: &str) -> Result<Answer> {
    let (who, me, _) = match caller(c, req, DOC_ADD).await? {
        Ok(x) => x,
        Err(r) => return Ok(Err(r)),
    };
    let f = match find(c, me, id).await {
        Ok(f) => f,
        Err(r) => return Ok(Err(r)),
    };
    let Some(repo) = repo.parse::<i64>().ok().map(|r| RepoId(DbId(r))).filter(|r| live_repos(&f.fold).contains(r))
    else {
        return Ok(Err(Reply::not_found()));
    };
    let repos = match (&f.row.repos, add) {
        (RepoScope::All, true) => return Ok(Ok(Reply::empty(204))),
        (RepoScope::All, false) => {
            let m = "The installation is on all repositories: choose selected repositories first";
            return Ok(Err(Reply::error(422, m, DOC_ADD)));
        }
        (RepoScope::Selected(s), true) if s.contains(&repo) => return Ok(Ok(Reply::empty(204))),
        (RepoScope::Selected(s), true) => {
            let mut v: Vec<RepoId> = s.iter().copied().chain([repo]).collect();
            v.sort();
            RepoScope::Selected(v.into_iter().collect())
        }
        (RepoScope::Selected(s), false) if !s.contains(&repo) => return Ok(Ok(Reply::empty(204))),
        (RepoScope::Selected(s), false) if s.len() == 1 => {
            let m = "An installation on selected repositories needs at least one";
            return Ok(Err(Reply::error(422, m, DOC_ADD)));
        }
        (RepoScope::Selected(s), false) => RepoScope::Selected(s.iter().copied().filter(|r| *r != repo).collect()),
    };
    let row = InstallationRow { repos, ..f.row.clone() };
    Ok(put(c, &who, f.owner, f.id, &row, f.app_owner).await.map(|()| Reply::empty(204)))
}

/// `GET /apps/{app_slug}`: the App as GHES's `integration`, with its page's description and homepage. A private App
/// is shown only to its owner's admins, as GHES hides it from others (404).
async fn by_slug(c: &Ctx<'_>, req: &Request, slug: &str) -> Result<Answer> {
    let (owner, rec) = match app_by_slug(c, slug).await {
        Ok(Some(x)) => x,
        Ok(None) => return Ok(Err(Reply::error(404, "Not Found", DOC_SLUG))),
        Err(r) => return Ok(Err(r)),
    };
    let f = match fold(c, owner).await {
        Ok(f) => f,
        Err(r) => return Ok(Err(r)),
    };
    if !rec.public {
        let me = crate::authenticate(c, req).await?.and_then(|w| w.actor.user());
        if !me.is_some_and(|u| f.is_admin(u)) {
            return Ok(Err(Reply::error(404, "Not Found", DOC_SLUG)));
        }
    }
    let login = crate::ident::login(c, owner).await.unwrap_or_default();
    let org = f.opened() == Some(AccountKind::Org);
    let host = match graftyard_wire::Host::new(&c.cfg.host, false) {
        Ok(h) => h,
        Err(e) => return Ok(Err(unavailable(e))),
    };
    let page = f.app_pages().apps.get(&rec.id);
    let external = page.map(|p| (&*p.homepage, Some(&*p.description)));
    let owner_json = crate::ident::user_json(c, owner, &login, org);
    Ok(Ok(Reply::json(200, graftyard_api::rest::integration(&host, &rec, owner_json, external))))
}
