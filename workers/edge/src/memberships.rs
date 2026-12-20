//! F62 group 9: GHES 3.22's `GET /user/orgs` and `GET /user/repos` (`decisions/DECISIONS.md`, "`memberships`"),
//! served once Authz 0x12.37 is enabled; 404 as before otherwise. The pure half is `graftyard_api::owners`.
//!
//! - **The orgs.** The caller's own `Authz` chain holds a `Membership` row for each org, which the `Members` consumer
//!   copies from the org's `Member` rows seconds after they commit (`workers/site/src/members.rs`). Each org's fold is
//!   read again and kept only while it still names the caller, so a removal shows at once even before its row does.
//! - **The repositories.** `affiliation=owner` is the caller's own, `organization_member` each org's, each read as its
//!   own `GET` reads it (`crate::owners::listed`, group 8's), so a list shows exactly the repositories the caller could
//!   open. `collaborator` lists nothing: no row lists a user's collaborations yet (F412). At most `LIST_MAX`
//!   repositories are read per owner, and owners are read until `LIST_MAX` are listed [guess, the bound's size].
//! - **Callers.** A signed-in user only (401 otherwise). A classic token needs `user` or `read:org` for the orgs
//!   (`crate::usertok::classic_need`); a fine-grained token gets an empty list there, as GHES's description says.

use graftyard_api::owners::{Listed, MineQuery};
use graftyard_identity::{AccountKind, Actor, AuthzRead, Principal};
use graftyard_types::AccountId;
use graftyard_wire::Reply;
use serde_json::Value;
use worker::*;

use crate::Ctx;
use crate::api::unavailable;

/// The most repositories one `/user/repos` lists [guess]: group 8's per-owner bound.
const LIST_MAX: usize = 300;

/// Whether these routes are served: 0x12.37 is enabled.
fn on(c: &Ctx<'_>) -> bool {
    c.cfg.enabled.contains(&graftyard_identity::AUTHZ_FORMAT_V37)
}

/// `GET /user/orgs` and `GET /user/repos`; `None` for any other path, and for these before 0x12.37 is enabled.
pub async fn rest_route(c: &Ctx<'_>, req: &Request, segs: &[&str], query: &str) -> Result<Option<Reply>> {
    let orgs = match (req.method(), segs) {
        (Method::Get, ["user", "orgs"]) => true,
        (Method::Get, ["user", "repos"]) => false,
        _ => return Ok(None),
    };
    if !on(c) {
        return Ok(None);
    }
    c.read_class.set(true);
    let who = crate::authenticate(c, req).await?;
    let Some((me, who)) = who.and_then(|w| match w.actor {
        Actor::User(u) => Some((u.0, w)),
        _ => None,
    }) else {
        return Ok(Some(Reply::error(401, "Requires authentication", "rest")));
    };
    let r = if orgs { user_orgs(c, me, query).await } else { Box::pin(user_repos(c, &who, me, query)).await };
    Ok(Some(r.unwrap_or_else(|x| x)))
}

type Answer = std::result::Result<Reply, Reply>;

/// The caller's orgs: its `Membership` rows, each org's fold read again and kept while it still names the caller,
/// with the org's login. The caller's own fold is read fresh, and an org's cached fold that no longer names the
/// caller is read again fresh, so a membership shows as soon as its row commits and only a removal waits out
/// `READ_CACHE`, as a repository read's grant does (`crate::api::read_repo`).
async fn orgs_of(c: &Ctx<'_>, me: AccountId) -> std::result::Result<Vec<(AccountId, String)>, Reply> {
    let fresh = |id: AccountId, cached: bool| async move {
        let Some(record) = crate::placement(c, id).await? else { return Ok(None) };
        crate::authz_read_as(c, id, &record, cached && c.read_class.get()).await
    };
    let mine = fresh(me, false).await.map_err(|e| unavailable(&e))?;
    let rows: Vec<AccountId> = mine.map(|f| f.member_rows().orgs.keys().copied().collect()).unwrap_or_default();
    let names = |f: &Option<graftyard_identity::AuthzFold>| {
        f.as_ref().is_some_and(|f| {
            f.opened == Some(AccountKind::Org)
                && graftyard_identity::edge::account_shown(f)
                && f.members.contains_key(&graftyard_identity::UserId(me))
        })
    };
    let reads = rows.into_iter().map(|org| async move {
        let (fold, login) = futures_util::future::join(fresh(org, true), crate::ident::login(c, org)).await;
        let mut kept = names(&fold?);
        if !kept && c.read_class.get() {
            kept = names(&fresh(org, false).await?);
        }
        Ok::<_, String>(login.filter(|_| kept).map(|l| (org, l)))
    });
    let got = futures_util::future::join_all(reads).await;
    got.into_iter().filter_map(|r| r.map_err(|e| unavailable(&e)).transpose()).collect()
}

async fn user_orgs(c: &Ctx<'_>, me: AccountId, query: &str) -> Answer {
    let host = graftyard_wire::Host::new(&c.cfg.host, false).map_err(|e| unavailable(&e.to_string()))?;
    // "Requests using a fine-grained access token will receive a `200 Success` response with an empty list."
    // A `github_pat_` is the token that names a resource owner (`TokenFields::fits`).
    let fine = c.token_fields.borrow().as_ref().is_some_and(|f| f.resource_owner.is_some());
    let orgs = if fine { Vec::new() } else { orgs_of(c, me).await? };
    Ok(graftyard_api::owners::orgs_page(&host, query, orgs))
}

async fn user_repos(c: &Ctx<'_>, who: &Principal, me: AccountId, query: &str) -> Answer {
    let q = MineQuery::parse(query)?;
    let mut owners: Vec<(AccountId, AccountKind)> = Vec::new();
    if q.owner {
        owners.push((me, AccountKind::User));
    }
    if q.orgs {
        owners.extend(orgs_of(c, me).await?.into_iter().map(|(o, _)| (o, AccountKind::Org)));
    }
    let mut all: Vec<(String, Listed)> = Vec::new();
    let mut bodies = std::collections::BTreeMap::new();
    for (owner, kind) in owners {
        if all.len() >= LIST_MAX {
            break;
        }
        let Some((o, b)) = crate::owners::listed(c, Some(who), owner, kind).await.map_err(|e| unavailable(&e))? else {
            continue;
        };
        all.extend(o.repos.into_iter().map(|l| (o.login.clone(), l)));
        bodies.extend(b);
    }
    all.truncate(LIST_MAX);
    let picked = graftyard_api::owners::select_mine(all, &q);
    let total = picked.len();
    let p = graftyard_wire::Page::parse(query);
    let page: Vec<Value> =
        picked.iter().skip(p.skip()).take(p.per_page).filter_map(|(_, l)| bodies.get(&l.id).cloned()).collect();
    let url = format!("https://{}/api/v3/user/repos", c.cfg.host);
    Ok(graftyard_api::owners::page(&url, query, page, total))
}
