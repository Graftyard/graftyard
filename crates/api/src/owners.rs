//! An owner's repository lists (F62 group 8, `decisions/DECISIONS.md`, "`owner-repos`"): GHES 3.22's `GET
//! /users/{username}/repos` and `GET /orgs/{org}/repos`, and GraphQL `repositoryOwner { repositories(ownerAffiliations:
//! OWNER) }`, which gh's `repo list` sends. Each lists the repositories the owner's `Authz` names `Live` that the
//! caller may read, from rows that already exist: the edge reads each repository's access rows and settings, and this
//! module filters, sorts, and pages what it read.
//!
//! - **Who sees what.** Each repository passes the read gate it would pass alone (`authorize_read`), so an anonymous
//!   caller and a stranger see the public ones, and a member, collaborator or owner also the private ones they read.
//!   `GET /users/{username}/repos` lists only public repositories even to their owner, as GHES's description says
//!   ("Lists public repositories for the specified user"). The edge decides, reading each repository as its own
//!   `GET` does (`workers/edge/src/owners.rs`).
//! - **Order.** `pushed_at` and `updated_at` render the creation time (`crate::repos`), so `pushed` and `updated`
//!   sort as `created` does, and gh's `orderBy: PUSHED_AT` is creation order. Ties break by id, so a page is stable.
//! - **Paging.** REST pages with `per_page` and `page` and a `link` header, as `octokit.paginate` follows it. GraphQL
//!   pages with `first` and `after`, a cursor of the position, as gh's `pageInfo.endCursor` loop follows it.

use graftyard_git::issues::{RepoSettings, Visibility};
use graftyard_types::{AccountId, RepoId, Timestamp};
use serde_json::{Value, json};

use crate::exec::{Args, Obj, Out, leaf, obj};
use crate::wire::{Host, NodeId, NodeType, Page, Reply, cursor, iso, parse_cursor};

/// One repository the edge read for a list: its name, its settings (a repository with none reads as
/// `crate::repos::defaults`), when it was created, and whether it is a fork.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    pub id: RepoId,
    pub name: String,
    pub settings: RepoSettings,
    pub created: Timestamp,
    pub fork: bool,
}

/// The sort `GET .../repos` asks for: `full_name`, or creation time for `created`, `updated` and `pushed`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Name,
    Created,
}

/// What a REST list keeps and how it orders it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Query {
    pub sort: Sort,
    pub desc: bool,
    /// `Some(true)` keeps public repositories only, `Some(false)` private ones only.
    pub public: Option<bool>,
    /// `Some(true)` keeps forks only, `Some(false)` sources only.
    pub fork: Option<bool>,
}

fn param<'q>(query: &'q str, k: &str) -> Option<&'q str> {
    query.split('&').filter_map(|kv| kv.split_once('=')).find(|(a, _)| *a == k).map(|(_, v)| v)
}

impl Query {
    /// From `GET /orgs/{org}/repos`' query (`org`) or `GET /users/{username}/repos`'. Each route's own default sort:
    /// `created` for an org, `full_name` for a user; `direction` defaults to `asc` for `full_name`, else `desc`. An
    /// org's `type` filters (`public`, `private`, `forks`, `sources`; `all`, `member` and `internal` keep every
    /// repository, since the install has no internal repository and an org's member sees its repositories through the
    /// read gate). A user's `type` (`all`, `owner`, `member`) lists the user's own repositories either way: `member`
    /// would add repositories the user collaborates on, which no row lists yet (`decisions/OPEN-QUESTIONS.md`, F412).
    /// An unknown value is ignored, as the description's enums leave the answer unspecified [inference].
    pub fn parse(query: &str, org: bool) -> Query {
        let sort = match param(query, "sort") {
            Some("full_name") => Sort::Name,
            Some("created" | "updated" | "pushed") => Sort::Created,
            _ if org => Sort::Created,
            _ => Sort::Name,
        };
        let desc = match param(query, "direction") {
            Some("asc") => false,
            Some("desc") => true,
            _ => sort == Sort::Created,
        };
        let (public, fork) = match (org, param(query, "type")) {
            (true, Some("public")) => (Some(true), None),
            (true, Some("private")) => (Some(false), None),
            (true, Some("forks")) => (None, Some(true)),
            (true, Some("sources")) => (None, Some(false)),
            _ => (None, None),
        };
        Query { sort, desc, public, fork }
    }
}

/// Orders `repos` by `sort` and `desc`, with ties broken by id in the same direction, so a page is stable.
pub fn order(repos: &mut [Listed], sort: Sort, desc: bool) {
    repos.sort_by(|a, b| {
        let o = match sort {
            Sort::Name => a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()),
            Sort::Created => a.created.cmp(&b.created),
        }
        .then(a.id.cmp(&b.id));
        if desc { o.reverse() } else { o }
    });
}

/// Keeps what `q` asks for and orders it.
pub fn select(mut repos: Vec<Listed>, q: &Query) -> Vec<Listed> {
    repos.retain(|r| {
        q.public.is_none_or(|p| (r.settings.visibility == Visibility::Public) == p)
            && q.fork.is_none_or(|f| r.fork == f)
    });
    order(&mut repos, q.sort, q.desc);
    repos
}

/// One page of `bodies` (each a `minimal-repository`, in list order) with the `link` header GHES's description gives
/// these routes. `url` is the route's own URL under `/api/v3`.
pub fn page(url: &str, query: &str, bodies: Vec<Value>, total: usize) -> Reply {
    let p = Page::parse(query);
    let keep: Vec<(&str, &str)> = query.split('&').filter_map(|kv| kv.split_once('=')).collect();
    let last = total.div_ceil(p.per_page).max(1);
    let reply = Reply::json(200, Value::Array(bodies));
    match graftyard_wire::link_at(url, &keep, p, total > p.end(), Some(last)) {
        Some(l) => reply.with("link", l),
        None => reply,
    }
}

// ---- `GET /user/repos` and `GET /user/orgs` (F62 group 9, `decisions/DECISIONS.md`, "`memberships`") ----

/// What `GET /user/repos` keeps and how it orders it, from its query; `Err` is GHES's 422 for `type` together with
/// `visibility` or `affiliation` ("Will cause a `422` error if used in the same request as **visibility** or
/// **affiliation**").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MineQuery {
    pub sort: Sort,
    pub desc: bool,
    pub public: Option<bool>,
    /// The caller's own repositories.
    pub owner: bool,
    /// Its orgs' repositories it reads through a membership.
    pub orgs: bool,
    /// Only repositories updated after or before these times (`since`, `before`): the creation time here, as
    /// `updated_at` renders it.
    pub since: Option<Timestamp>,
    pub before: Option<Timestamp>,
}

pub const DOC_MINE: &str = "rest/repos/repos#list-repositories-for-the-authenticated-user";

impl MineQuery {
    pub fn parse(query: &str) -> Result<MineQuery, Reply> {
        let bad = || Reply::error(422, "Validation Failed", DOC_MINE);
        let ty = param(query, "type");
        let vis = param(query, "visibility");
        let aff = param(query, "affiliation");
        if ty.is_some() && (vis.is_some() || aff.is_some()) {
            return Err(bad());
        }
        let sort = match param(query, "sort") {
            Some("created" | "updated" | "pushed") => Sort::Created,
            _ => Sort::Name,
        };
        let desc = match param(query, "direction") {
            Some("asc") => false,
            Some("desc") => true,
            _ => sort == Sort::Created,
        };
        // `type`: `owner` is the caller's own, `member` its orgs' (and, on GHES, collaborations), `public` and
        // `private` every affiliation by visibility.
        let (owner, orgs, public) = match ty {
            Some("owner") => (true, false, None),
            Some("member") => (false, true, None),
            Some("public") => (true, true, Some(true)),
            Some("private") => (true, true, Some(false)),
            _ => {
                // A client percent-encodes the list's commas (`%2C`), as Octokit and GitHub Desktop send it.
                let aff = aff.map(|a| a.replace("%2C", ",").replace("%2c", ","));
                let affs: Vec<&str> = aff
                    .as_deref()
                    .map(|a| a.split([',', '+', ' ']).filter(|x| !x.is_empty()).collect())
                    .unwrap_or_default();
                let all = affs.is_empty();
                let public = match vis {
                    Some("public") => Some(true),
                    Some("private") => Some(false),
                    _ => None,
                };
                (all || affs.contains(&"owner"), all || affs.contains(&"organization_member"), public)
            }
        };
        let time = |k| match param(query, k) {
            None => Ok(None),
            Some(v) => graftyard_wire::parse_iso(&v.replace("%3A", ":")).map(Some).ok_or_else(bad),
        };
        Ok(MineQuery { sort, desc, public, owner, orgs, since: time("since")?, before: time("before")? })
    }
}

/// `GET /user/repos`'s order and filter over `(owner login, repository)` pairs, each read by the edge as its own `GET`
/// reads it: `full_name` compares `owner/name` without case, `created`, `updated` and `pushed` the creation time, and
/// ties break by id.
pub fn select_mine(mut repos: Vec<(String, Listed)>, q: &MineQuery) -> Vec<(String, Listed)> {
    repos.retain(|(_, r)| {
        q.public.is_none_or(|p| (r.settings.visibility == Visibility::Public) == p)
            && q.since.is_none_or(|t| r.created > t)
            && q.before.is_none_or(|t| r.created < t)
    });
    repos.sort_by(|(oa, a), (ob, b)| {
        let o = match q.sort {
            Sort::Name => {
                format!("{oa}/{}", a.name).to_ascii_lowercase().cmp(&format!("{ob}/{}", b.name).to_ascii_lowercase())
            }
            Sort::Created => a.created.cmp(&b.created),
        }
        .then(a.id.cmp(&b.id));
        if q.desc { o.reverse() } else { o }
    });
    repos
}

/// `GET /user/orgs`' page: each org as `organization-simple`, by id, with the route's `link` header.
pub fn orgs_page(h: &Host, query: &str, mut orgs: Vec<(AccountId, String)>) -> Reply {
    orgs.sort_by_key(|(id, _)| *id);
    let p = Page::parse(query);
    let total = orgs.len();
    let body: Vec<Value> = orgs
        .iter()
        .skip(p.skip())
        .take(p.per_page)
        .map(|(id, login)| crate::enterprise_admin::organization_simple(h, *id, login))
        .collect();
    page(&format!("{}/user/orgs", h.api()), query, body, total)
}

// ---- GraphQL ----

/// gh's `repo list` root fields: `repositoryOwner(login:)`, or `repositoryOwner: viewer` for the signed-in user.
/// The edge answers a document whose only root is one of these with `query_owner`.
/// `text` is the document as sent: a `viewer` document asks for the list only when it selects `repositories`, and
/// gh's `auth status`, which asks `viewer { login }`, keeps `crate::graphql::query_viewer`'s answer.
pub fn asks_owner(req: &crate::exec::Request<'_>, text: &str) -> Option<OwnerAsk> {
    let roots = req.roots().ok()?;
    let [(field, a)] = roots.as_slice() else { return None };
    match field.as_str() {
        "repositoryOwner" => a.get("login").and_then(Value::as_str).map(|l| OwnerAsk::Login(l.to_owned())),
        "viewer" if text.contains("repositories") => Some(OwnerAsk::Viewer),
        _ => None,
    }
}

/// The owner a `repositoryOwner` document names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OwnerAsk {
    Login(String),
    Viewer,
}

/// The owner as the edge found it: its id, its login as stored, whether it is an org, and the repositories it listed
/// that the caller may read, in id order.
#[derive(Clone, Debug, PartialEq)]
pub struct Owner {
    pub id: AccountId,
    pub login: String,
    pub org: bool,
    pub repos: Vec<Listed>,
}

/// Runs gh's `repositoryOwner` document over `owner` (`None`: no such login, which GHES answers with a null
/// `repositoryOwner`, as gh's "was not recognized" check reads it).
pub fn query_owner(req: &crate::exec::Request<'_>, host: &Host, owner: Option<&Owner>) -> Value {
    struct Root<'o> {
        host: &'o Host,
        owner: Option<&'o Owner>,
    }
    impl Obj for Root<'_> {
        fn type_name(&self) -> &'static str {
            "Query"
        }
        fn field<'s>(&'s self, f: &str, _: &Args) -> Option<Out<'s>> {
            match f {
                "repositoryOwner" | "viewer" => Some(match self.owner {
                    Some(o) => obj(OwnerObj { host: self.host, o }),
                    None if f == "viewer" => return None,
                    None => Out::Null,
                }),
                _ => None,
            }
        }
    }
    match req.is_mutation() {
        Ok(false) => req.run(&Root { host, owner }),
        Ok(true) => json!({ "errors": [{ "type": "unsupported", "message": "a mutation runs through plan" }] }),
        Err(e) => json!({ "errors": [e.json()] }),
    }
}

struct OwnerObj<'o> {
    host: &'o Host,
    o: &'o Owner,
}

impl Obj for OwnerObj<'_> {
    fn type_name(&self) -> &'static str {
        if self.o.org { "Organization" } else { "User" }
    }
    fn field<'s>(&'s self, f: &str, a: &Args) -> Option<Out<'s>> {
        let ty = if self.o.org { NodeType::Organization } else { NodeType::User };
        Some(match f {
            "login" => leaf(self.o.login.clone()),
            "id" => leaf(NodeId::top(ty, self.o.id.0.0).encode()),
            "databaseId" => leaf(graftyard_wire::database_id(self.o.id.0.0)),
            "url" => leaf(format!("{}/{}", self.host.web(), self.o.login)),
            "repositories" => obj(repositories(self.host, self.o, a)),
            _ => return None,
        })
    }
}

/// `repositories(first:, after:, privacy:, isFork:, ownerAffiliations:, orderBy:)`. `ownerAffiliations` without
/// `OWNER` lists none: every repository here is the owner's own, and `COLLABORATOR` or `ORGANIZATION_MEMBER` alone
/// would name others', which no row lists yet (F412). `orderBy` takes `NAME`, or creation order for `CREATED_AT`,
/// `PUSHED_AT` and `UPDATED_AT`; `STARGAZERS` sorts as creation too [inference: the list holds no counts]. With no
/// `orderBy`, GHES's connection default is ascending by creation [inference].
fn repositories<'o>(host: &'o Host, o: &'o Owner, a: &Args) -> Conn<'o> {
    // gh writes `ownerAffiliations: OWNER`, one enum value, which GraphQL coerces to a one-item list.
    let owner_only = match a.get("ownerAffiliations") {
        Some(Value::Array(v)) => v.iter().any(|x| x.as_str() == Some("OWNER")),
        Some(Value::String(x)) => x == "OWNER",
        _ => true,
    };
    let privacy = a.get("privacy").and_then(Value::as_str);
    let fork = a.get("isFork").and_then(Value::as_bool);
    let archived = a.get("isArchived").and_then(Value::as_bool);
    let mut repos: Vec<Listed> = if owner_only { o.repos.clone() } else { Vec::new() };
    repos.retain(|r| {
        let public = r.settings.visibility == Visibility::Public;
        privacy.is_none_or(|p| (p == "PUBLIC") == public)
            && fork.is_none_or(|f| r.fork == f)
            && archived.is_none_or(|x| r.settings.archived == x)
    });
    let by = a.get("orderBy");
    let sort = match by.and_then(|b| b.get("field")).and_then(Value::as_str) {
        Some("NAME") => Sort::Name,
        _ => Sort::Created,
    };
    let desc = by.and_then(|b| b.get("direction")).and_then(Value::as_str) == Some("DESC");
    order(&mut repos, sort, desc);
    let total = repos.len();
    let skip = a.get("after").and_then(Value::as_str).and_then(parse_cursor).unwrap_or(0).max(0) as usize;
    let n = a.get("first").or_else(|| a.get("last")).and_then(Value::as_u64).map_or(100, |n| n.min(100) as usize);
    let rest: Vec<Listed> = repos.into_iter().skip(skip).collect();
    let more = rest.len() > n;
    let nodes: Vec<Listed> = rest.into_iter().take(n).collect();
    let end = (!nodes.is_empty()).then(|| cursor((skip + nodes.len()) as i64));
    Conn { host, o, nodes, total, more, end }
}

struct Conn<'o> {
    host: &'o Host,
    o: &'o Owner,
    nodes: Vec<Listed>,
    total: usize,
    more: bool,
    end: Option<String>,
}

impl Obj for Conn<'_> {
    fn type_name(&self) -> &'static str {
        "RepositoryConnection"
    }
    fn field<'s>(&'s self, f: &str, _: &Args) -> Option<Out<'s>> {
        Some(match f {
            "nodes" => Out::List(
                self.nodes
                    .iter()
                    .map(|r| Box::new(RepoObj { host: self.host, o: self.o, r }) as Box<dyn Obj + 's>)
                    .collect(),
            ),
            "totalCount" => leaf(self.total),
            "pageInfo" => obj(PageInfo { more: self.more, end: self.end.clone() }),
            _ => return None,
        })
    }
}

struct PageInfo {
    more: bool,
    end: Option<String>,
}

impl Obj for PageInfo {
    fn type_name(&self) -> &'static str {
        "PageInfo"
    }
    fn field<'s>(&'s self, f: &str, _: &Args) -> Option<Out<'s>> {
        Some(match f {
            "hasNextPage" => leaf(self.more),
            "endCursor" => leaf(self.end.clone()),
            _ => return None,
        })
    }
}

/// One listed `Repository`, with the fields gh's `repo list` asks for by default and with `--json`'s scalars that
/// the rows hold. Any other field is `undefinedField`, never invented.
struct RepoObj<'o> {
    host: &'o Host,
    o: &'o Owner,
    r: &'o Listed,
}

impl Obj for RepoObj<'_> {
    fn type_name(&self) -> &'static str {
        "Repository"
    }
    fn field<'s>(&'s self, f: &str, _: &Args) -> Option<Out<'s>> {
        let (r, s) = (self.r, &self.r.settings);
        let full = format!("{}/{}", self.o.login, r.name);
        Some(match f {
            "id" => leaf(NodeId::top(NodeType::Repository, r.id.0.0).encode()),
            "databaseId" => leaf(graftyard_wire::database_id(r.id.0.0)),
            "name" => leaf(r.name.clone()),
            "nameWithOwner" => leaf(full),
            "owner" => obj(OwnerObj { host: self.host, o: self.o }),
            "url" => leaf(format!("{}/{full}", self.host.web())),
            "sshUrl" => leaf(format!("git@{}:{full}.git", self.host.name())),
            "description" => leaf(s.description.as_deref().map(str::to_owned)),
            "homepageUrl" => leaf(s.homepage.as_ref().map(|u| u.0.to_string())),
            "isPrivate" => leaf(s.visibility != Visibility::Public),
            "visibility" => leaf(crate::repos::vis_name(s.visibility).to_ascii_uppercase()),
            "isFork" => leaf(r.fork),
            "isArchived" => leaf(s.archived),
            "isInOrganization" => leaf(self.o.org),
            "hasIssuesEnabled" => leaf(s.has_issues),
            "hasWikiEnabled" => leaf(s.has_wiki),
            "createdAt" | "pushedAt" | "updatedAt" => leaf(iso(r.created)),
            _ => return None,
        })
    }
}
