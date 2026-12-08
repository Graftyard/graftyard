//! M7-WP17's `RestoredTo` on a repository leader (`graftyard_git::repair`; `decisions/DECISIONS.md`, "`restored-to`"):
//! `/repair {"entry": n, "repos": [..], "refs": [..], "at": t, "committed": t}`, which `graft-ops` sends for each
//! committed `RepoRestore`. The leader reads what `decide` cannot, then commits `RepoCmd::Restore` under the entry's
//! request id and answers `{"done": index}`, `{"refused": err}`, or `{"failed": why}`; a follower answers `notLeader`.
//!
//! - **`to`**: the last index whose `at` is at or before t, from the first archive object whose range reaches t (as
//!   B0-30's `at` reads it), else from the stored log.
//! - **The targets**: `graftyard_git::repair::targets_at` over the fold.
//! - **The walk**: the network's shard's `/reach`, after its catch-up, with its cursor on the root chain.

use std::rc::Rc;

use graftyard_fold::{ARCHIVE_HEADER, check_archive_header, decode_archive_some};
use graftyard_git as git;
use graftyard_git::refs::ObjectId;
use graftyard_raft::{self as raft, Index, Role, codec};
use graftyard_types::{NetworkId, SiteId, Timestamp};
use serde_json::{Value, json};
use worker::*;

use crate::family::Repo;
use crate::host::{Host, err, i, int, rows, text};

type Entry = raft::LogEntry<git::repo::RepoEvent>;

/// The `/repair` route.
pub async fn route(h: &Rc<Host<Repo>>, b: Value) -> Result<Value> {
    let entry = b["entry"].as_u64().ok_or_else(|| err("entry"))?;
    let t = Timestamp(b["at"].as_u64().ok_or_else(|| err("at"))?);
    let committed = Timestamp(b["committed"].as_u64().ok_or_else(|| err("committed"))?);
    let refs: Vec<Box<str>> =
        b["refs"].as_array().ok_or_else(|| err("refs"))?.iter().filter_map(|r| r.as_str().map(Box::from)).collect();
    let names = git::repair::names(&refs).ok_or_else(|| err("refs: not ref names"))?;
    // The leader's own checks first: a follower names its leader, and a restore done here answers its index.
    let (net, record) = {
        let core = h.core.borrow();
        let c = core.as_ref().ok_or_else(|| err("not joined"))?;
        if c.m.role() != Role::Leader {
            return Ok(json!({ "error": { "notLeader": crate::host::nl_json(&c.m.not_leader()) } }));
        }
        let f = &c.m.group_fold().fold;
        if let Some(i) = git::repair::restored(&*f.core, entry) {
            return Ok(json!({ "done": i.0 }));
        }
        let graftyard_types::ChainId::Repo(repo) = c.join.chain else { return Err(err("not a repository chain")) };
        (git::tiers::network(&*f.core, repo), c.join.record.clone())
    };
    let to = match index_at(h, t).await {
        Ok(Some(to)) => to,
        Ok(None) => return Ok(json!({ "failed": "no entry at or before t" })),
        Err(e) => return Ok(json!({ "failed": e.to_string() })),
    };
    let targets = {
        let core = h.core.borrow();
        let c = core.as_ref().ok_or_else(|| err("not joined"))?;
        match git::repair::targets_at(&*c.m.group_fold().fold.core, &names, to) {
            Ok(t) => t,
            Err(e) => return Ok(json!({ "refused": e })),
        }
    };
    let oids: Vec<ObjectId> = targets.iter().filter_map(|(_, o)| *o).collect();
    let (walked, missing) = match reach(h, net, &record, &oids).await {
        Ok(r) => r,
        Err(e) => return Ok(json!({ "failed": format!("walk: {e}") })),
    };
    let cmd = git::repo::RepoCmd::Restore(git::repair::RestoreCmd { entry, to, targets, walked, missing });
    let rid = git::repair::RestoreCmd::request(entry, committed);
    let admitted = match h.input(|m, t| m.commit(t, rid, cmd)) {
        Ok(Ok(a)) => a,
        Ok(Err(e)) => return Ok(json!({ "error": crate::host::call_error_json(&e) })),
        Err(e) => return Ok(json!({ "failed": e.to_string() })),
    };
    h.served();
    Ok(match crate::host::within(std::time::Duration::from_secs(10), h.wait_ticket(admitted.ticket, None)).await {
        Some(Ok(Ok(a))) => match a.out {
            git::repo::RepoOut::Restore(Some(i)) => json!({ "done": i.0 }),
            other => json!({ "failed": format!("{other:?}") }),
        },
        Some(Ok(Err(raft::CommitError::Refused { err: git::repo::RepoErr::Restore(e), .. }))) => {
            json!({ "refused": e })
        }
        Some(Ok(Err(e))) => json!({ "failed": format!("{e:?}") }),
        Some(Err(_)) => json!({ "failed": "member reset" }),
        None => json!({ "failed": "the restore did not commit in 10 s" }),
    })
}

/// The last index whose `at` is at or before `t`: the first archived range whose last entry is at or past `t`, read
/// from a bucket, else the stored log. `None` when the chain's first entry is after `t`.
async fn index_at(h: &Rc<Host<Repo>>, t: Timestamp) -> Result<Option<Index>> {
    let sql = h.state.storage().sql();
    let q = "SELECT from_idx, key FROM archive_keys WHERE to_at >= ? ORDER BY from_idx LIMIT 1";
    if let Some(r) = rows(&sql, q, vec![i(t.0)])?.into_iter().next() {
        let from = int(&r[0])? as u64;
        let key = text(&r[1])?.to_owned();
        let es = archived(h, &key).await?;
        return Ok(Some(match es.iter().rev().find(|e| e.at <= t) {
            Some(e) => e.index,
            None => Index(from - 1),
        })
        .filter(|i| i.0 > 0));
    }
    // Past every archived range: the stored log holds it. Its rows are in index order, and `at` never falls along it.
    let mut found = None;
    for r in rows(&sql, "SELECT idx, row FROM log ORDER BY idx", vec![])? {
        let e: Entry = codec::from_bytes(crate::host::blob(&r[1])?).map_err(|e| err(e.to_string()))?;
        if e.at > t {
            break;
        }
        found = Some(e.index);
    }
    if found.is_none() {
        // Every stored entry is after t: the last archived one is the answer, when one is.
        let q = "SELECT to_idx FROM archive_keys ORDER BY from_idx DESC LIMIT 1";
        found = rows(&sql, q, vec![])?.first().map(|r| int(&r[0])).transpose()?.map(|i| Index(i as u64));
    }
    Ok(found)
}

/// The entries of the archive object `key`, from the first content site's bucket that holds it.
async fn archived(h: &Rc<Host<Repo>>, key: &str) -> Result<Vec<Entry>> {
    let sites: Vec<SiteId> = {
        let core = h.core.borrow();
        let c = core.as_ref().ok_or_else(|| err("not joined"))?;
        c.join.record.content_sites().to_vec()
    };
    for s in sites {
        let Some(o) = h.env.bucket(&format!("BUCKET_{}", s.0))?.get(key).execute().await? else { continue };
        let b = o.body().ok_or_else(|| err("no body"))?.bytes().await?;
        check_archive_header(&b).map_err(|e| err(e.to_string()))?;
        let (rs, _, _) = decode_archive_some(&b[ARCHIVE_HEADER..]);
        return rs.into_iter().map(|r| codec::from_bytes::<Entry>(r).map_err(|e| err(e.to_string()))).collect();
    }
    Err(err(format!("{key} is in no bucket")))
}

/// The network shard's `/reach` over `targets`: its cursor and the objects it found missing. The network's own
/// record places the shard (F320), as a promotion's does.
async fn reach(
    h: &Rc<Host<Repo>>,
    net: NetworkId,
    own: &graftyard_types::PlacementRecord,
    targets: &[ObjectId],
) -> std::result::Result<(Index, Vec<ObjectId>), String> {
    let chain = graftyard_types::ChainId::Repo(net.root());
    let record = crate::member::net_record(&h.env, chain, net, own).await?;
    let site = crate::SiteEnv::read(&h.env).map_err(|e| e.to_string())?;
    let at = git::promote_sites(&record, site.id).into_iter().next().ok_or("no content site")?;
    let region = site.sites.get(at).ok_or("site not in GRAFTYARD_SITES")?.region;
    let stub = h
        .env
        .durable_object(&format!("SHARD_{}", at.0))
        .and_then(|ns| ns.get_by_name_with_location_hint(&git::first_shard_name(net, at), region.hint()))
        .map_err(|e| e.to_string())?;
    let rec = serde_json::to_string(&record).map_err(|e| e.to_string())?;
    let url = format!(
        "https://shard/reach?wait=60&{}&record={}",
        git::shard_query(net.root(), net),
        js_sys::encode_uri_component(&rec)
    );
    let body: String = targets.iter().map(|o| format!("{}\n", o.hex())).collect();
    let mut init = RequestInit::new();
    init.with_method(Method::Post).with_body(Some(body.into()));
    let req = Request::new_with_init(&url, &init).map_err(|e| e.to_string())?;
    let mut r = stub.fetch_with_request(req).await.map_err(|e| e.to_string())?;
    if r.status_code() != 200 {
        return Err(format!("shard /reach: {} {}", r.status_code(), r.text().await.unwrap_or_default()));
    }
    let v: Value = r.json().await.map_err(|e| e.to_string())?;
    let walked = Index(v["walked"].as_u64().ok_or("no walked")?);
    let missing = v["missing"]
        .as_array()
        .ok_or("no missing")?
        .iter()
        .map(|o| o.as_str().and_then(|h| ObjectId::parse_hex(h.as_bytes())).ok_or_else(|| format!("oid {o}")))
        .collect::<std::result::Result<_, _>>()?;
    Ok((walked, missing))
}
