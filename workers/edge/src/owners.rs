//! F62 group 8: an owner's repository lists (`decisions/DECISIONS.md`, "`owner-repos`"), from rows that already exist:
//! GHES 3.22's `GET /users/{username}/repos` and `GET /orgs/{org}/repos`, and gh's `repo list` document,
//! `repositoryOwner(login:)` or `repositoryOwner: viewer` with `repositories(ownerAffiliations: OWNER)`. The pure half
//! is `graftyard_api::owners`.
//!
//! - **The read.** The owner's `Authz` names each repository `Live`. Each one is read as its own `GET /repos/{o}/{r}`
//!   reads it (a narrow read on a follower, `Rows::Api`), through the same read gate, the caller's token reach
//!   (`usertok::reaches`) and the two-factor bar, so the list shows exactly the repositories the caller could open. The
//!   read gives what the list filters and sorts by and the `minimal-repository` it renders, so each repository costs
//!   one read, `READS_AT_ONCE` at a time.
//! - **Bounds.** At most `LIST_MAX` repositories are read per request, so one owner with many repositories cannot take
//!   an isolate's subrequests; past it the list is the first `LIST_MAX` by name [guess, the bound's size].
//! - **Counts.** A body's `forks_count` and `network_count` read 0, as a repository with no forks does: the fork counts
//!   are a network chain read each (`crate::forks::with_fork_fields`), which the list does not make. `fork` is right.
//! - **Callers.** Anonymous callers and any token read these, as on GHES; a token the edge refuses is 401.

use std::collections::BTreeMap;

use graftyard_api::owners::{Listed, Owner, OwnerAsk, Query};
use graftyard_identity::{AccountKind, Actor, AuthzFold, Principal, RepoEntry};
use graftyard_types::{AccountId, RepoId, Timestamp};
use graftyard_wire::Reply;
use serde_json::Value;
use worker::*;

use crate::Ctx;
use crate::api::unavailable;

/// The most repositories one list reads [guess]: each costs one narrow read, a few subrequests.
const LIST_MAX: usize = 300;
/// Reads in flight at once, under the runtime's six connections waiting for headers per invocation
/// (`research/cloudflare.md`, "Subrequests").
const READS_AT_ONCE: usize = 6;

const DOC_USER: &str = "rest/repos/repos#list-repositories-for-a-user";
const DOC_ORG: &str = "rest/repos/repos#list-organization-repositories";

/// The owner's repositories the caller may read, in id order, each with its `minimal-repository`, and the owner's
/// login and kind; `Ok(None)` when the account has no fold or was deleted.
pub(crate) async fn listed(
    c: &Ctx<'_>,
    who: Option<&Principal>,
    id: AccountId,
    kind: AccountKind,
) -> std::result::Result<Option<(Owner, BTreeMap<RepoId, Value>)>, String> {
    let Some(record) = crate::placement(c, id).await? else { return Ok(None) };
    let (login, a) = futures_util::future::join(crate::ident::login(c, id), crate::authz_read(c, id, &record)).await;
    let Some(a) = a? else { return Ok(None) };
    if !graftyard_identity::edge::account_shown(&a) {
        return Ok(None);
    }
    let login = login.ok_or("the owner's login did not answer")?;
    let host = graftyard_wire::Host::new(&c.cfg.host, false).map_err(|e| e.to_string())?;
    let names: Vec<(RepoId, String)> = a
        .names
        .iter()
        .filter_map(|(k, e)| match e {
            RepoEntry::Live { repo, .. } => Some((*repo, k.as_str().to_owned())),
            _ => None,
        })
        .take(LIST_MAX)
        .collect();
    let (mut repos, mut bodies) = (Vec::new(), BTreeMap::new());
    for batch in names.chunks(READS_AT_ONCE) {
        let reads = batch.iter().map(|(repo, name)| {
            let r = crate::Repo::new(*repo, id, record.clone());
            // Boxed: six `read_repo` futures inline took the edge past wasm's 1 MiB stack before (`rest_repo`).
            Box::pin(one(c, who, r, &login, name, &a, &host))
        });
        for got in futures_util::future::join_all(reads).await {
            if let Some((l, body)) = got? {
                bodies.insert(l.id, body);
                repos.push(l);
            }
        }
    }
    repos.sort_by_key(|l| l.id);
    Ok(Some((Owner { id, login, org: kind == AccountKind::Org, repos }, bodies)))
}

/// One repository as its own `GET` reads it: `Some` when the caller may read it. A repository whose group is gone,
/// and a fork whose first touch has not landed (F324), are left out, as a list cannot show what its `GET` hides.
async fn one(
    c: &Ctx<'_>,
    who: Option<&Principal>,
    r: crate::Repo,
    login: &str,
    name: &str,
    a: &AuthzFold,
    host: &graftyard_wire::Host,
) -> std::result::Result<Option<(Listed, Value)>, String> {
    let route = graftyard_api::narrow::Route::Rest {
        tail: Vec::new(),
        query: String::new(),
        path: format!("/repos/{login}/{name}"),
        agent: false,
    };
    let gate = crate::api::Gate::Readers;
    let read = |rows| crate::api::read_repo(c, r.clone(), login, name, who, Some(a.clone()), rows, gate);
    let mut rd = match read(crate::api::Rows::Api(route)).await.map_err(|e| e.to_string())? {
        Ok(rd) => rd,
        Err(x) if x.status == 404 => return Ok(None),
        Err(x) => return Err(format!("{name}: {}", x.status)),
    };
    // A member of another release that made no pick for a count: both tiers, as `rest_narrow`'s caller reads them.
    if rd.dir.picks.missed() {
        rd = match read(crate::api::Rows::Core).await.map_err(|e| e.to_string())? {
            Ok(rd) => rd,
            Err(x) if x.status == 404 => return Ok(None),
            Err(x) => return Err(format!("{name}: {}", x.status)),
        };
    }
    let access = graftyard_git::issue_ops::Access { repo: rd.repo.id, owner: rd.repo.owner, core: &rd.core };
    if crate::usertok::reaches(c, &access).is_some() {
        return Ok(None);
    }
    let created = graftyard_git::tiers::created(&rd.core);
    if created.is_none() && crate::forks::pending(Some(a), rd.repo.id, &rd.core).is_some() {
        return Ok(None);
    }
    let fork = graftyard_git::tiers::fork(&rd.core).is_some() || graftyard_git::tiers::detached(&rd.core).is_some();
    let view = rd.view(host);
    let mut body = graftyard_api::activity::minimal_repository(&view);
    body["fork"] = Value::Bool(fork);
    let settings = view
        .settings()
        .unwrap_or_else(|| graftyard_api::repos::defaults(rd.repo.owner, graftyard_identity::AuthzRead::enterprise(a)));
    let l = Listed { id: rd.repo.id, name: name.to_owned(), settings, created: created.unwrap_or(Timestamp(0)), fork };
    Ok(Some((l, body)))
}

/// The caller: `Err` with GHES's 401 for a credential the edge refuses, as `rest_repo` answers one.
async fn caller(c: &Ctx<'_>, req: &Request) -> Result<std::result::Result<Option<Principal>, Reply>> {
    let who = crate::authenticate(c, req).await?;
    if who.is_none() && crate::token_of(req)?.is_some() {
        return Ok(Err(crate::refused(c)));
    }
    Ok(Ok(who))
}

/// `GET /users/{username}/repos` and `GET /orgs/{org}/repos`; `None` for any other path.
pub async fn rest_route(c: &Ctx<'_>, req: &Request, segs: &[&str], query: &str) -> Result<Option<Reply>> {
    let (org, login) = match (req.method(), segs) {
        (Method::Get, ["users", login, "repos"]) => (false, *login),
        (Method::Get, ["orgs", login, "repos"]) => (true, *login),
        _ => return Ok(None),
    };
    c.read_class.set(true);
    let doc = if org { DOC_ORG } else { DOC_USER };
    let who = match caller(c, req).await? {
        Ok(w) => w,
        Err(r) => return Ok(Some(r)),
    };
    let found = match crate::ident::account_of(c, login).await {
        Ok(Some((id, kind))) if !org || kind == AccountKind::Org => Some((id, kind)),
        Ok(_) => None,
        Err(e) => return Ok(Some(unavailable(&e))),
    };
    let Some((id, kind)) = found else { return Ok(Some(Reply::error(404, "Not Found", doc))) };
    let (owner, bodies) = match listed(c, who.as_ref(), id, kind).await {
        Ok(Some(x)) => x,
        Ok(None) => return Ok(Some(Reply::error(404, "Not Found", doc))),
        Err(e) => return Ok(Some(unavailable(&e))),
    };
    let mut q = Query::parse(query, org);
    // GHES: "Lists public repositories for the specified user."
    if !org {
        q.public = Some(true);
    }
    let picked = graftyard_api::owners::select(owner.repos.clone(), &q);
    let total = picked.len();
    let p = graftyard_wire::Page::parse(query);
    let page: Vec<Value> =
        picked.iter().skip(p.skip()).take(p.per_page).filter_map(|l| bodies.get(&l.id).cloned()).collect();
    let kind_path = if org { "orgs" } else { "users" };
    let url = format!("https://{}/api/v3/{kind_path}/{}/repos", c.cfg.host, owner.login);
    Ok(Some(graftyard_api::owners::page(&url, query, page, total)))
}

/// gh's `repo list` document, or `None` for any other: `repositoryOwner(login:)`, or `viewer` selecting
/// `repositories`. A null `repositoryOwner` for a login no account holds, as GHES answers it.
pub async fn graphql(
    c: &Ctx<'_>,
    req: &Request,
    gq: &graftyard_api::exec::Request<'_>,
    text: &str,
) -> Result<Option<Reply>> {
    let Some(ask) = graftyard_api::owners::asks_owner(gq, text) else { return Ok(None) };
    c.read_class.set(true);
    let who = match caller(c, req).await? {
        Ok(w) => w,
        Err(r) => return Ok(Some(r)),
    };
    let found = match &ask {
        OwnerAsk::Login(l) => match crate::ident::account_of(c, l).await {
            Ok(f) => f,
            Err(e) => return Ok(Some(unavailable(&e))),
        },
        OwnerAsk::Viewer => match who.as_ref().map(|w| w.actor) {
            Some(Actor::User(u)) => Some((u.0, AccountKind::User)),
            // GHES answers `viewer` to a signed-in user only.
            _ => return Ok(Some(crate::refused(c))),
        },
    };
    let owner = match found {
        Some((id, kind)) => match listed(c, who.as_ref(), id, kind).await {
            Ok(o) => o.map(|(o, _)| o),
            Err(e) => return Ok(Some(unavailable(&e))),
        },
        None => None,
    };
    let host = graftyard_wire::Host::new(&c.cfg.host, false).map_err(|e| Error::RustError(e.to_string()))?;
    Ok(Some(Reply::json(200, graftyard_api::owners::query_owner(gq, &host, owner.as_ref()))))
}
