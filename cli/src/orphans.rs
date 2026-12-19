//! `graftyard packs orphans <network>...` (F329; `FRAME.md`, "Operator decision, 2026-12-06, BF-62's full row, G12,
//! F309's time, Okta and F329"): a network's unmarked packs that no committed entry names, checked against every
//! chain's whole log, past `LOOKUP_SETTLED`. The rules are `graftyard_git::orphans::plan`'s; this reads what it needs
//! and, only with `--delete`, deletes what it names.
//!
//! - **Logs.** Each chain's stored rows from index 1 through `GET /api/graftyard/v1/export/chains/{chain}/entries`,
//!   with an install-scoped export token from `--token` (`graftyard vault token`), following `Link: rel="next"` to the
//!   end. The edge answers each page from a follower (never the leader) and links on until the rows reach that
//!   member's commit (`graftyard_git::export::entries_page`), refusing a gap with 410, so a read that followed every
//!   link to a page without one is whole to the commit it reached. Any page that fails leaves the chain without a log,
//!   and `plan` refuses the network. A member behind its group is caught by `plan`: a marker past its commit refuses
//!   the network, and a pack its last row is not a commit window past stays.
//! - **Buckets.** Each site bucket install.toml names (spares too) is listed under `pack/<n>/` and `committed/pack/<n>/`
//!   through the Cloudflare API with the deploy token (`CLOUDFLARE_API_TOKEN`), which returns each object's custom
//!   metadata; S3's listing does not.
//! - **Deletes.** With `--delete` only, over R2's S3 API with `SITE_S3_URL`, `SITE_S3_KEY_ID` and `SITE_S3_SECRET`: one
//!   `DELETE` per key, the `.pack` before the `.idx`. Without it the command writes nothing anywhere: it prints each
//!   network's counts and bytes, per bucket and in all, and writes the plan to `--out`.
//!
//! No request path calls this: an operator runs it from their machine.

use std::collections::BTreeMap;
use std::path::Path;

use graftyard_git::export::{EXPORT_PREFIX, unframe};
use graftyard_git::orphans::{ChainLog, Listing, Plan, chains, plan};
use graftyard_lifeboat::feed::S3;
use graftyard_types::{ChainId, DbId, Index, NetworkId, SiteId};
use serde_json::{Value, json};

use crate::cf::Cf;
use crate::config::{InstallToml, Res, now};

pub struct Args<'a> {
    pub networks: &'a [i64],
    pub edge: &'a str,
    pub token: &'a Path,
    pub delete: bool,
    pub out: &'a Path,
    pub expect: Option<&'a Path>,
}

/// Why `now` may not go ahead against `before`, an earlier report of the same network (`--expect`): it would delete
/// more packs, objects or bytes in any bucket, or it sees fewer marked packs. Fewer deletes are fine.
pub fn grown(before: &Value, now: &Value) -> Option<String> {
    if now["marked"].as_u64() < before["marked"].as_u64() {
        return Some(format!("marked {} is below the expected {}", now["marked"], before["marked"]));
    }
    let mut sets = vec![("all".to_string(), &before["delete"], &now["delete"])];
    if let Some(b) = now["by_bucket"].as_object() {
        sets.extend(b.iter().map(|(k, v)| (k.clone(), &before["by_bucket"][k], v)));
    }
    for (at, b, n) in sets {
        for f in ["packs", "objects", "bytes"] {
            if n[f].as_u64().unwrap_or(0) > b[f].as_u64().unwrap_or(0) {
                return Some(format!("{at}: {f} {} is above the expected {}", n[f], b[f]));
            }
        }
    }
    None
}

/// One chain's whole log through the export entries route: every page from index 1 until one with no `next` link.
/// Its commit is the rows read, which `plan` checks row by row.
pub fn read_log(edge: &str, token: &str, chain: ChainId) -> Res<ChainLog> {
    let mut url = format!("{}{EXPORT_PREFIX}/chains/{chain}/entries?from=1&limit=1000", edge.trim_end_matches('/'));
    let mut rows = Vec::new();
    loop {
        let r = crate::config::edge()
            .get(&url)
            .set("authorization", &format!("Bearer {token}"))
            .timeout(std::time::Duration::from_secs(120))
            .call()
            .map_err(|e| format!("{chain}: {e}"))?;
        let next = r.header("link").and_then(next_link).map(|p| absolute(edge, &p));
        let mut body = Vec::new();
        std::io::Read::read_to_end(&mut r.into_reader(), &mut body).map_err(|e| format!("{chain}: {e}"))?;
        let page = unframe(&body).map_err(|e| format!("{chain}: {e}"))?;
        if page.is_empty() && next.is_some() {
            return Err(format!("{chain}: an empty page that links on"));
        }
        rows.extend(page);
        match next {
            Some(n) => url = n,
            None => return Ok(ChainLog { commit: Index(rows.len() as u64), rows }),
        }
    }
}

/// The URL of a `Link` header's `rel="next"`.
fn next_link(h: &str) -> Option<String> {
    h.split(',').find(|p| p.contains("rel=\"next\"")).and_then(|p| Some(p.split_once('<')?.1.split_once('>')?.0.into()))
}

fn absolute(edge: &str, link: &str) -> String {
    if link.starts_with("http") { link.into() } else { format!("{}{link}", edge.trim_end_matches('/')) }
}

/// Every content bucket's listing of `network`.
pub fn list(cf: &Cf, buckets: &[(SiteId, String)], network: NetworkId) -> Res<Vec<Listing>> {
    let n = network.0.0;
    buckets
        .iter()
        .map(|(site, b)| {
            Ok(Listing {
                site: *site,
                packs: cf.list_objects(b, &format!("pack/{n}/"))?,
                markers: cf.list_objects(b, &format!("committed/pack/{n}/"))?,
            })
        })
        .collect()
}

/// The report of one network's plan, as the dry run prints and `--out` keeps it.
pub fn report(network: NetworkId, p: &Plan, buckets: &[(SiteId, String)]) -> Value {
    let t = p.total();
    json!({
        "network": network.0.0,
        "rows": p.rows.iter().map(|(c, n)| (c.to_string(), *n)).collect::<BTreeMap<_, _>>(),
        "named": p.named,
        "marked": p.marked,
        "named_unmarked": p.named_unmarked.len(),
        "young": p.young,
        "open_window": p.open_window,
        "no_meta": p.no_meta,
        "delete": { "packs": t.packs, "objects": t.objects, "bytes": t.bytes },
        "by_bucket": buckets.iter().map(|(s, b)| {
            let x = p.by_site.get(s).copied().unwrap_or_default();
            (b.clone(), json!({ "packs": x.packs, "objects": x.objects, "bytes": x.bytes }))
        }).collect::<BTreeMap<_, _>>(),
    })
}

/// Deletes `p`'s keys, `.pack` before `.idx` in each bucket, over one agent's kept connections. A `DELETE` that fails
/// to connect is sent again, up to three times in all, since it is idempotent; any other failure stops it, and a rerun
/// plans again from what is left. Answers how many objects went.
pub fn delete(s3: &S3, buckets: &[(SiteId, String)], p: &Plan) -> Res<usize> {
    let agent = crate::config::edge_agent().timeout(std::time::Duration::from_secs(60)).build();
    let mut gone = 0;
    for (site, bucket) in buckets {
        let Some(keys) = p.delete.get(site) else { continue };
        let mut keys = keys.clone();
        keys.sort_by_key(|k| (!k.ends_with(".pack"), k.clone()));
        let b = S3 { bucket: bucket.clone(), ..s3.clone() };
        for k in keys {
            for attempt in 1.. {
                let signed = b.delete(&k, now().0);
                let mut req = agent.delete(&signed.url);
                for (h, v) in &signed.headers {
                    req = req.set(h, v);
                }
                match req.call() {
                    Ok(_) => break,
                    Err(ureq::Error::Transport(_)) if attempt < 3 => {
                        std::thread::sleep(std::time::Duration::from_secs(2))
                    }
                    Err(e) => return Err(format!("{bucket}/{k}: {e}")),
                }
            }
            gone += 1;
        }
    }
    Ok(gone)
}

pub fn run(config: &Path, a: Args) -> Res<()> {
    let t = InstallToml::load(config)?;
    let buckets: Vec<(SiteId, String)> = t.sites.iter().map(|s| (s.id, s.bucket.clone())).collect();
    if buckets.is_empty() {
        return Err("install.toml names no site bucket".into());
    }
    let token = std::fs::read_to_string(a.token).map_err(|e| format!("{}: {e}", a.token.display()))?;
    let token = token.trim();
    let cf = Cf::from_env(&t.account)?;
    let expected: Option<Value> = match a.expect {
        Some(f) => Some(
            serde_json::from_slice(&std::fs::read(f).map_err(|e| format!("{}: {e}", f.display()))?)
                .map_err(|e| format!("{}: {e}", f.display()))?,
        ),
        None => None,
    };
    let s3 = if a.delete {
        let v = |k: &str| {
            std::env::var(k).map_err(|_| format!("{k} is not set: a token that deletes from the site buckets"))
        };
        Some(S3 {
            endpoint: v("SITE_S3_URL")?,
            bucket: String::new(),
            key_id: v("SITE_S3_KEY_ID")?,
            secret: v("SITE_S3_SECRET")?,
            region: "auto".into(),
        })
    } else {
        None
    };
    let mut reports = Vec::new();
    let mut refused = Vec::new();
    for &n in a.networks {
        let network = NetworkId(DbId(n));
        let listings = list(&cf, &buckets, network)?;
        let mut logs = BTreeMap::new();
        for c in chains(network, &listings) {
            match read_log(a.edge, token, c) {
                Ok(l) => {
                    logs.insert(c, l);
                }
                Err(e) => eprintln!("network {n}: {e}"),
            }
        }
        let p = match plan(network, &listings, &logs, now()) {
            Ok(p) => p,
            Err(why) => {
                eprintln!("network {n}: refused, nothing deleted: {why}");
                refused.push(json!({ "network": n, "refused": why.to_string() }));
                continue;
            }
        };
        let mut r = report(network, &p, &buckets);
        if let Some(e) = &expected {
            let before = e["networks"].as_array().and_then(|v| v.iter().find(|x| x["network"] == json!(n)));
            let why = match before {
                Some(b) => grown(b, &r),
                None => Some("not in the expected report".into()),
            };
            if let Some(why) = why {
                println!("{r}");
                return Err(format!("network {n}: stopped, nothing deleted: {why}"));
            }
        }
        if let Some(s3) = &s3 {
            r["deleted"] = json!(delete(s3, &buckets, &p)?);
        }
        println!("{r}");
        reports.push(r);
    }
    let out = json!({ "at": now().0, "delete": a.delete, "networks": reports, "refused": refused });
    std::fs::write(a.out, serde_json::to_vec_pretty(&out).expect("json"))
        .map_err(|e| format!("{}: {e}", a.out.display()))?;
    if refused.is_empty() { Ok(()) } else { Err(format!("{} network(s) refused", refused.len())) }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Read, Write};

    use super::*;

    /// A stub on localhost: answers each request with what `answer` gives for its request line, records the lines.
    fn serve(
        answer: impl Fn(&str) -> (u16, Vec<(String, String)>, Vec<u8>) + Send + 'static,
    ) -> (String, std::sync::mpsc::Receiver<String>) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let mut s = s.unwrap();
                let mut r = BufReader::new(s.try_clone().unwrap());
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                let mut len = 0;
                loop {
                    let mut h = String::new();
                    r.read_line(&mut h).unwrap();
                    if h.trim().is_empty() {
                        break;
                    }
                    if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; len];
                r.read_exact(&mut body).unwrap();
                let line = line.trim_end().to_string();
                let (code, headers, body) = answer(&line);
                let mut head = format!("HTTP/1.1 {code} X\r\ncontent-length: {}\r\nconnection: close\r\n", body.len());
                for (k, v) in headers {
                    head.push_str(&format!("{k}: {v}\r\n"));
                }
                head.push_str("\r\n");
                let _ = s.write_all(head.as_bytes()).and_then(|_| s.write_all(&body));
                let _ = tx.send(line);
            }
        });
        (url, rx)
    }

    fn frames(rows: &[&[u8]]) -> Vec<u8> {
        let mut out = Vec::new();
        for r in rows {
            graftyard_git::export::frame(&mut out, r);
        }
        out
    }

    /// The read follows `Link: rel="next"` to the page without one and keeps every row; a page that fails leaves the
    /// chain with no log, so `plan` refuses its network.
    #[test]
    fn a_log_is_read_to_its_last_page_and_a_failed_page_is_no_log() {
        let chain = ChainId::Repo(graftyard_types::RepoId(DbId(131394)));
        let path = format!("{EXPORT_PREFIX}/chains/{chain}/entries");
        let p2 = path.clone();
        let (url, seen) = serve(move |line| {
            if line.contains("from=1&") {
                let next = format!("<{p2}?from=3&limit=1000>; rel=\"next\"");
                (200, vec![("link".into(), next)], frames(&[b"r1", b"r2"]))
            } else if line.contains("from=3&") {
                (200, vec![], frames(&[b"r3"]))
            } else {
                (503, vec![], b"{}".to_vec())
            }
        });
        let log = read_log(&url, "tok", chain).unwrap();
        assert_eq!(log.rows, vec![b"r1".to_vec(), b"r2".to_vec(), b"r3".to_vec()]);
        assert_eq!(log.commit, Index(3));
        assert_eq!(seen.recv().unwrap(), format!("GET {path}?from=1&limit=1000 HTTP/1.1"));
        assert_eq!(seen.recv().unwrap(), format!("GET {path}?from=3&limit=1000 HTTP/1.1"));

        let (url, _) = serve(move |line| {
            if line.contains("from=1&") {
                (200, vec![("link".into(), "</x?from=3&limit=1000>; rel=\"next\"".into())], frames(&[b"r1"]))
            } else {
                (503, vec![], b"{}".to_vec())
            }
        });
        let e = read_log(&url, "tok", chain).unwrap_err();
        assert!(e.contains("503"), "{e}");
    }

    /// `--delete` sends one signed `DELETE` per key the plan names, the `.pack` before its `.idx`, in each bucket.
    #[test]
    fn a_delete_sends_each_pack_before_its_index_in_each_bucket() {
        let (url, seen) = serve(|_| (204, vec![], Vec::new()));
        let s3 =
            S3 { endpoint: url, bucket: String::new(), key_id: "k".into(), secret: "s".into(), region: "auto".into() };
        let keys =
            vec!["pack/9/01M8426HBC12J63N8C63BQJKBR.idx".to_string(), "pack/9/01M8426HBC12J63N8C63BQJKBR.pack".into()];
        let p = Plan { delete: BTreeMap::from([(SiteId(0), keys.clone()), (SiteId(2), keys)]), ..Plan::default() };
        let buckets = vec![(SiteId(0), "a".to_string()), (SiteId(1), "b".into()), (SiteId(2), "c".into())];
        assert_eq!(delete(&s3, &buckets, &p).unwrap(), 4);
        let lines: Vec<String> = (0..4).map(|_| seen.recv().unwrap()).collect();
        assert_eq!(
            lines,
            [
                "DELETE /a/pack/9/01M8426HBC12J63N8C63BQJKBR.pack HTTP/1.1",
                "DELETE /a/pack/9/01M8426HBC12J63N8C63BQJKBR.idx HTTP/1.1",
                "DELETE /c/pack/9/01M8426HBC12J63N8C63BQJKBR.pack HTTP/1.1",
                "DELETE /c/pack/9/01M8426HBC12J63N8C63BQJKBR.idx HTTP/1.1",
            ]
        );
    }

    /// `--expect`: a plan that deletes more in one bucket, even with the same total, or sees fewer marked packs stops;
    /// one that deletes less goes ahead.
    #[test]
    fn a_plan_past_the_expected_report_stops() {
        let r = |marked: u64, a: u64, b: u64| {
            json!({ "marked": marked, "delete": { "packs": a + b, "objects": a + b, "bytes": 10 * (a + b) },
                "by_bucket": { "a": { "packs": a, "objects": a, "bytes": 10 * a },
                               "b": { "packs": b, "objects": b, "bytes": 10 * b } } })
        };
        let before = r(5, 3, 3);
        assert_eq!(grown(&before, &r(5, 3, 3)), None);
        assert_eq!(grown(&before, &r(6, 2, 1)), None);
        assert!(grown(&before, &r(5, 4, 2)).unwrap().starts_with("a: packs 4"));
        assert!(grown(&before, &r(4, 3, 3)).unwrap().starts_with("marked 4"));
    }

    #[test]
    fn the_next_link_is_read_from_its_rel() {
        let h = "<https://e.example/api/graftyard/v1/export/chains/repo:1/entries?from=1001&limit=1000>; rel=\"next\"";
        assert_eq!(
            next_link(h).unwrap(),
            "https://e.example/api/graftyard/v1/export/chains/repo:1/entries?from=1001&limit=1000"
        );
        assert_eq!(next_link("<x>; rel=\"prev\""), None);
    }
}
