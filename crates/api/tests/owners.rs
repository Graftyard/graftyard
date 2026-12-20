//! F62 group 8: an owner's repository lists (`graftyard_api::owners`). gh 2.106.0's own `repo list` documents
//! (`gh/owners/*.json`) run over a listed owner, and the REST lists' query, order, filter and `link` header. Each
//! reply is written to `$GRAFTYARD_REPLIES` when it is set, for `gh/validate.py` against the pinned GHES 3.22
//! descriptions.

mod common;

use common::*;
use graftyard_api::exec::Request;
use graftyard_api::owners::{Listed, Owner, OwnerAsk, Query, Sort, asks_owner, page, query_owner, select};
use graftyard_api::repos::{apply_body, defaults};
use graftyard_api::wire::Host;
use graftyard_git::issue_ops::IssueOp;
use graftyard_types::{AccountId, DbId, RepoId, Timestamp};
use serde_json::{Map, Value, json};

fn host() -> Host {
    Host::new("ghes.graftyard.test", false).unwrap()
}

struct Doc {
    query: String,
    variables: Map<String, Value>,
}

fn doc(name: &str) -> Doc {
    let path = format!("{}/gh/owners/{name}.json", env!("CARGO_MANIFEST_DIR"));
    let v: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    Doc { query: v["query"].as_str().unwrap().into(), variables: v["variables"].as_object().cloned().unwrap() }
}

fn keep(case: &str, d: &Doc, vars: &Map<String, Value>, reply: &Value) {
    if let Ok(dir) = std::env::var("GRAFTYARD_REPLIES") {
        let v = json!({ "query": d.query, "variables": vars, "reply": reply, "document": case });
        std::fs::write(format!("{dir}/{case}.json"), serde_json::to_vec_pretty(&v).unwrap()).unwrap();
    }
}

/// A repository `name` with id `id`, created at `at`, public or private, a fork or not.
fn listed(id: i64, name: &str, at: u64, public: bool, fork: bool) -> Listed {
    let body = json!({ "private": !public, "description": format!("{name} repo") });
    let settings = apply_body(&defaults(AccountId(DbId(OWNER)), None), &body, false, name).unwrap();
    Listed { id: RepoId(DbId(id)), name: name.into(), settings, created: Timestamp(at), fork }
}

/// Five repositories whose id order, name order and creation order all differ, so a wrong sort key shows.
fn five() -> Vec<Listed> {
    vec![
        listed(11, "zeta", 5_000, true, false),
        listed(12, "Alpha", 1_000, false, false),
        listed(13, "mid", 4_000, true, true),
        listed(14, "beta", 2_000, true, false),
        listed(15, "Gamma", 3_000, false, true),
    ]
}

fn owner() -> Owner {
    Owner { id: AccountId(DbId(OWNER)), login: "o".into(), org: false, repos: five() }
}

fn run(d: &Doc, vars: &Map<String, Value>, o: Option<&Owner>) -> Value {
    let req = Request::parse(&d.query, Some(vars.clone()), None).unwrap();
    query_owner(&req, &host(), o)
}

fn names(v: &Value) -> Vec<String> {
    v["data"]["repositoryOwner"]["repositories"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["nameWithOwner"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn gh_repo_list_gets_the_owners_repositories_newest_first_and_pages_with_its_cursor() {
    let o = owner();
    for case in ["RepositoryList-viewer", "RepositoryList-owner"] {
        let d = doc(case);
        let v = run(&d, &d.variables, Some(&o));
        assert!(v.get("errors").is_none(), "{case}: {v}");
        let conn = &v["data"]["repositoryOwner"]["repositories"];
        // `orderBy: PUSHED_AT DESC`, which is creation order here, newest first; not id or name order.
        assert_eq!(names(&v), ["o/zeta", "o/mid", "o/Gamma", "o/beta", "o/Alpha"], "{case}");
        assert_eq!((conn["totalCount"].clone(), conn["pageInfo"]["hasNextPage"].clone()), (json!(5), json!(false)));
        assert_eq!(v["data"]["repositoryOwner"]["login"], "o");
        let first = &conn["nodes"][0];
        assert_eq!((first["isPrivate"].clone(), first["visibility"].clone()), (json!(false), json!("PUBLIC")));
        assert_eq!(first["pushedAt"], graftyard_wire::iso(Timestamp(5_000)));
        assert_eq!(conn["nodes"][2]["isFork"], true);
        keep(case, &d, &d.variables, &v);
    }
    // gh's paging loop: 2 a page, `after` the last page's `endCursor`, until `hasNextPage` is false.
    let d = doc("RepositoryList-owner");
    let (mut seen, mut vars, mut pages) = (Vec::new(), d.variables.clone(), 0);
    vars.insert("perPage".into(), json!(2));
    loop {
        let v = run(&d, &vars, Some(&o));
        seen.extend(names(&v));
        pages += 1;
        let info = &v["data"]["repositoryOwner"]["repositories"]["pageInfo"];
        if info["hasNextPage"] != true {
            break;
        }
        vars.insert("endCursor".into(), info["endCursor"].clone());
    }
    assert_eq!(pages, 3);
    assert_eq!(seen, ["o/zeta", "o/mid", "o/Gamma", "o/beta", "o/Alpha"]);
}

#[test]
fn gh_repo_list_filters_privacy_and_forks_and_a_missing_owner_is_null() {
    let o = owner();
    // `--visibility private --source`: Alpha is the only private source; Gamma is private but a fork.
    let d = doc("RepositoryList-filter");
    let v = run(&d, &d.variables, Some(&o));
    assert_eq!(names(&v), ["o/Alpha"], "{v}");
    assert_eq!(v["data"]["repositoryOwner"]["repositories"]["totalCount"], 1);
    keep("RepositoryList-filter", &d, &d.variables, &v);
    // `ownerAffiliations: [COLLABORATOR]` names others' repositories, which no row lists yet (F412): none.
    let q = d.query.replace("ownerAffiliations: OWNER", "ownerAffiliations: [COLLABORATOR]");
    let req = Request::parse(&q, Some(d.variables.clone()), None).unwrap();
    assert_eq!(query_owner(&req, &host(), Some(&o))["data"]["repositoryOwner"]["repositories"]["totalCount"], 0);
    // A login no account holds: GHES's null `repositoryOwner`, which gh reports as "not recognized".
    let d = doc("RepositoryList-owner");
    let v = run(&d, &d.variables, None);
    assert_eq!(v, json!({ "data": { "repositoryOwner": null } }));
}

#[test]
fn only_a_repository_list_document_is_taken_from_the_viewer_route() {
    let ask = |q: &str| asks_owner(&Request::parse(q, None, None).unwrap(), q);
    // gh's `auth status` keeps `query_viewer`'s answer.
    assert_eq!(ask("query { viewer { login } }"), None);
    assert_eq!(ask(&doc("RepositoryList-viewer").query), Some(OwnerAsk::Viewer));
    let d = doc("RepositoryList-owner");
    let req = Request::parse(&d.query, Some(d.variables.clone()), None).unwrap();
    assert_eq!(asks_owner(&req, &d.query), Some(OwnerAsk::Login("o".into())));
    assert_eq!(ask("query { repository(owner: \"o\", name: \"r\") { id } }"), None);
}

#[test]
fn rest_lists_take_each_routes_default_sort_and_ghes_type_filters() {
    let order = |q: &str, org: bool| -> Vec<String> {
        select(five(), &Query::parse(q, org)).into_iter().map(|l| l.name).collect()
    };
    // A user's default: `full_name` ascending, case-insensitive (not byte order, which puts "Alpha" before "beta"
    // only by luck of case, and "Gamma" before "beta" by byte).
    assert_eq!(order("", false), ["Alpha", "beta", "Gamma", "mid", "zeta"]);
    // An org's default: `created`, newest first.
    assert_eq!(order("", true), ["zeta", "mid", "Gamma", "beta", "Alpha"]);
    assert_eq!(order("sort=created&direction=asc", true), ["Alpha", "beta", "Gamma", "mid", "zeta"]);
    assert_eq!(order("sort=full_name&direction=desc", true), ["zeta", "mid", "Gamma", "beta", "Alpha"]);
    // `pushed` and `updated` render the creation time, so they sort as `created` does.
    assert_eq!(order("sort=pushed", false), order("sort=created", false));
    assert_eq!(order("type=private", true), ["Gamma", "Alpha"]);
    assert_eq!(order("type=forks", true), ["mid", "Gamma"]);
    assert_eq!(order("type=sources&sort=full_name", true), ["Alpha", "beta", "zeta"]);
    // A user's `type` names no visibility: `type=private` on a user lists them all.
    assert_eq!(order("type=private", false).len(), 5);
    let q = Query::parse("", false);
    assert_eq!((q.sort, q.desc), (Sort::Name, false));
}

#[test]
fn a_rest_page_links_next_and_last_and_renders_ghes_minimal_repository() {
    let mut c = Chain::new(1);
    let s = apply_body(&defaults(AccountId(DbId(OWNER)), None), &json!({ "private": false }), false, "r").unwrap();
    c.commit(OWNER, IssueOp::InitRepo(s)).unwrap();
    let (h, dir) = (host(), Dir::new(READER));
    let body = graftyard_api::activity::minimal_repository(&c.repo(0, &h, &dir));
    let url = "https://ghes.graftyard.test/api/v3/users/o/repos";
    let r = page(url, "per_page=2&page=2&sort=created", vec![body.clone(), body.clone()], 5);
    assert_eq!(r.status, 200);
    let link = r.header("link").unwrap();
    assert!(link.contains(&format!("<{url}?sort=created&per_page=2&page=3>; rel=\"next\"")), "{link}");
    assert!(link.contains(&format!("<{url}?sort=created&per_page=2&page=3>; rel=\"last\"")), "{link}");
    assert!(link.contains("page=1>; rel=\"prev\""), "{link}");
    // One page holds every repository: no link.
    assert!(page(url, "", vec![body.clone()], 1).header("link").is_none());
    if let Ok(dir) = std::env::var("GRAFTYARD_REPLIES") {
        for (case, path) in
            [("owners-user-repos", "/users/{username}/repos"), ("owners-org-repos", "/orgs/{org}/repos")]
        {
            let v = json!({ "method": "GET", "path": path, "status": r.status, "body": r.value() });
            std::fs::write(format!("{dir}/{case}.rest.json"), serde_json::to_vec_pretty(&v).unwrap()).unwrap();
        }
    }
}

/// F62 group 9: `GET /user/repos`' query, order and filter over the caller's and its orgs' repositories, and `GET
/// /user/orgs`' `organization-simple` page.
#[test]
fn user_repos_take_ghes_affiliation_type_and_full_name_order_and_user_orgs_page() {
    use graftyard_api::owners::{MineQuery, orgs_page, select_mine};
    // The user "o" owns two; org "Acme" owns two. `full_name` sorts `owner/name` without case, so Acme's come first
    // although their names sort after o's.
    let all = || {
        vec![
            ("o".to_owned(), listed(21, "zz", 4_000, true, false)),
            ("o".to_owned(), listed(22, "aa", 1_000, false, false)),
            ("Acme".to_owned(), listed(31, "yy", 3_000, false, false)),
            ("Acme".to_owned(), listed(32, "xx", 2_000, true, false)),
        ]
    };
    let names = |q: &str| -> Vec<String> {
        select_mine(all(), &MineQuery::parse(q).unwrap()).into_iter().map(|(o, l)| format!("{o}/{}", l.name)).collect()
    };
    assert_eq!(names(""), ["Acme/xx", "Acme/yy", "o/aa", "o/zz"]);
    assert_eq!(names("sort=created"), ["o/zz", "Acme/yy", "Acme/xx", "o/aa"], "created defaults to desc");
    assert_eq!(names("visibility=private"), ["Acme/yy", "o/aa"]);
    assert_eq!(names("since=2026-01-01T00:00:00Z").len(), 0);
    let q = |s: &str| MineQuery::parse(s).unwrap();
    assert!(q("").owner && q("").orgs, "GHES's default affiliation lists both");
    assert!(q("affiliation=owner").owner && !q("affiliation=owner").orgs);
    assert!(!q("affiliation=organization_member").owner && q("affiliation=organization_member").orgs);
    assert!(q("affiliation=owner,organization_member").orgs && q("affiliation=owner%2Corganization_member").orgs);
    assert!(!q("affiliation=collaborator").owner && !q("affiliation=collaborator").orgs, "no collaborator rows");
    assert_eq!((q("type=owner").owner, q("type=owner").orgs), (true, false));
    assert_eq!((q("type=member").owner, q("type=member").orgs), (false, true));
    assert_eq!(q("type=private").public, Some(false));
    for bad in ["type=owner&visibility=public", "type=all&affiliation=owner", "since=yesterday"] {
        assert_eq!(MineQuery::parse(bad).unwrap_err().status, 422, "{bad}");
    }

    let h = host();
    let orgs = vec![(AccountId(DbId(9)), "zorg".to_owned()), (AccountId(DbId(3)), "aorg".to_owned())];
    let r = orgs_page(&h, "per_page=1", orgs.clone());
    assert_eq!(r.status, 200);
    assert_eq!(r.value()[0]["login"], "aorg", "orgs list by id");
    assert!(r.header("link").unwrap().contains("rel=\"next\""));
    let all_orgs = orgs_page(&h, "", orgs).value().clone();
    if let Ok(dir) = std::env::var("GRAFTYARD_REPLIES") {
        let mut c = Chain::new(1);
        let s = apply_body(&defaults(AccountId(DbId(OWNER)), None), &json!({ "private": true }), false, "r").unwrap();
        c.commit(OWNER, IssueOp::InitRepo(s)).unwrap();
        let body = graftyard_api::activity::minimal_repository(&c.repo(0, &h, &Dir::new(READER)));
        for (case, path, body) in [
            ("memberships-user-orgs", "/user/orgs", all_orgs),
            ("memberships-user-repos", "/user/repos", json!([body])),
        ] {
            let v = json!({ "method": "GET", "path": path, "status": 200, "body": body });
            std::fs::write(format!("{dir}/{case}.rest.json"), serde_json::to_vec_pretty(&v).unwrap()).unwrap();
        }
    }
}
