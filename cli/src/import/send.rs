//! `graftyard import send <file>` (`design/DESIGN.md`, "Install operations", Import; `decisions/DECISIONS.md`,
//! "`import-route`"): signs one of `graftyard import ghes`'s request files with the customer key and sends it to the
//! edge's `POST /api/graftyard/v1/release/import`, the files and packs its steps name first, then the requests in pages
//! of at most `IMPORT_PAGE_MAX` and `IMPORT_PAGE_BYTES`, in file order. Each file and each pack over `INLINE_MAX` (a git
//! step's `pack_file`, which the signed file names with its step's position) goes in upload calls of at most
//! `UPLOAD_PIECE` bytes each, read from disk a piece at a time, so neither the plan's request body limit nor `BLOB_MAX`
//! bounds it (F256); a rerun goes on from where the edge's upload ends (its 409 names the offset). Each run signs anew; the edge draws every request's
//! id from the requests and their positions, so a rerun after a failure joins what the earlier run committed. Writes
//! each request's answer, in file order, to `--out`, with the requests' digest and, once every request has an answer,
//! when the send completed.
//!
//! A completed send is not sent again past `IMPORT_FRESH_MS`, nor are other requests under the same `--out`
//! (`decisions/DECISIONS.md`, "`import-route`"): past the `request` rows' retention a re-send commits again, and while
//! every step that writes rows refuses an archive id or number it holds, the import's `Begin`, its git step and its
//! `Finish` commit again, and the git step would set each ref back to the archive's tip.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use graftyard_release::import::{IMPORT_FRESH_MS, IMPORT_PAGE_BYTES, IMPORT_PAGE_MAX, ImportFile, request_digest};
use graftyard_types::{ChainId, Digest, RepoId};
use serde_json::{Value, json};
use sha2::Digest as _;

use crate::config::{InstallToml, Res, hex, now, read_private_key};

pub const IMPORT_PATH: &str = "/api/graftyard/v1/release/import";
/// The most bytes of a file or pack one upload call carries [guess: under every plan's 100 MB body limit and the
/// edge's 90% cap, and well over the edge's 16 MiB part so each call puts several parts]. `GRAFTYARD_UPLOAD_PIECE`
/// sets another, for an edge whose `EDGE_CAP_BYTES` is lower (`tests/importbed`).
pub const UPLOAD_PIECE: u64 = 64 << 20;
/// One call's wait: up to `IMPORT_PAGE_MAX` commits in turn, each up to the lookup's two `LOOKUP_FOR` [guess].
const CALL_FOR: std::time::Duration = std::time::Duration::from_secs(600);

pub struct SendOpts<'a> {
    pub file: &'a Path,
    /// The customer's Ed25519 private key: a 64-hex-character seed or a PEM PRIVATE KEY.
    pub key: &'a Path,
    pub edge: Option<&'a str>,
    /// Send only the requests before this position.
    pub to: Option<usize>,
    pub out: Option<&'a Path>,
}

/// Each request's text as signed and sent: its compact JSON.
fn texts(reqs: &[Value]) -> Vec<String> {
    reqs.iter().map(|r| r.to_string()).collect()
}

/// The files the requests name (`blob_files`, beside the request file), each once: its repository, SHA-256 and path.
fn blobs(dir: &Path, reqs: &[Value]) -> Res<Vec<(RepoId, Digest, PathBuf)>> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for (k, r) in reqs.iter().enumerate() {
        let Some(files) = r.get("blob_files").and_then(Value::as_array) else { continue };
        let Ok(ChainId::Repo(repo)) = serde_json::from_value::<ChainId>(r["chain"].clone()) else {
            return Err(format!("request {k} names files but is not on a repository chain"));
        };
        for f in files {
            let path = dir.join(f.as_str().ok_or_else(|| format!("request {k}: a blob_files entry is not a path"))?);
            let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let oid = Digest(sha2::Sha256::digest(&bytes).into());
            if seen.insert((repo, oid)) {
                out.push((repo, oid, path));
            }
        }
    }
    Ok(out)
}

/// The packs the git steps name (`pack_file`, beside the request file): each one's repository, its step's position,
/// its SHA-256 (read from disk a piece at a time) and path.
fn packs(dir: &Path, reqs: &[Value]) -> Res<Vec<(RepoId, u32, Digest, PathBuf)>> {
    let mut out = Vec::new();
    for (k, r) in reqs.iter().enumerate() {
        let Some(f) = r.get("pack_file") else { continue };
        let Ok(ChainId::Repo(repo)) = serde_json::from_value::<ChainId>(r["chain"].clone()) else {
            return Err(format!("request {k} names a pack but is not on a repository chain"));
        };
        let path = dir.join(f.as_str().ok_or_else(|| format!("request {k}: pack_file is not a path"))?);
        out.push((repo, k as u32, sha256_file(&path)?, path));
    }
    Ok(out)
}

fn sha256_file(path: &Path) -> Res<Digest> {
    let mut f = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut h = sha2::Sha256::new();
    std::io::copy(&mut f, &mut h).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(Digest(h.finalize().into()))
}

/// Sends one file or pack to `url` (`?repo=N`) in upload calls of at most `piece` bytes, from where the edge's upload
/// ends; the last call's answer.
fn upload(
    agent: &ureq::Agent,
    url: &str,
    signed: &[u8],
    repo: RepoId,
    sha: Digest,
    path: &Path,
    piece: u64,
) -> Res<Value> {
    use std::io::{Read as _, Seek as _};
    let mut f = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let total = f.metadata().map_err(|e| format!("{}: {e}", path.display()))?.len();
    let mut at = 0u64;
    let mut restarts = 0;
    loop {
        let n = piece.min(total - at);
        let end = at + n == total;
        let mut body = (signed.len() as u32).to_be_bytes().to_vec();
        body.extend_from_slice(signed);
        f.seek(std::io::SeekFrom::Start(at)).map_err(|e| format!("{}: {e}", path.display()))?;
        (&mut f).take(n).read_to_end(&mut body).map_err(|e| format!("{}: {e}", path.display()))?;
        let u = format!(
            "{url}?repo={}&sha256={}&bytes={total}&at={at}{}",
            repo.0.0,
            sha.hex(),
            if end { "&end=1" } else { "" }
        );
        let (status, v) = post(agent, &u, Body::Bytes(&body))?;
        match status {
            200 => return Ok(v),
            202 => at = v["at"].as_u64().ok_or_else(|| format!("{}: 202 with no offset: {v}", path.display()))?,
            // The edge's upload ends elsewhere: an earlier run's, or none. Go on from there.
            409 if restarts < 3 => {
                at = v["at"].as_u64().ok_or_else(|| format!("{}: 409 with no offset: {v}", path.display()))?;
                restarts += 1;
            }
            _ => return Err(format!("placing {} from byte {at}: {status} {v}", path.display())),
        }
    }
}

/// The requests from `from` that fit one call: at most `IMPORT_PAGE_MAX`, and `IMPORT_PAGE_BYTES` of text unless one
/// request alone is larger.
fn page_end(texts: &[String], from: usize, to: usize) -> usize {
    let (mut end, mut bytes) = (from, 0);
    while end < to && end - from < IMPORT_PAGE_MAX && (end == from || bytes + texts[end].len() <= IMPORT_PAGE_BYTES) {
        bytes += texts[end].len();
        end += 1;
    }
    end
}

/// Refuses a send the earlier one under `out` completed, unless it is the same requests within `IMPORT_FRESH_MS`.
fn check_earlier(out: &Path, digest: &str, now: u64) -> Res<()> {
    let Ok(text) = std::fs::read(out) else { return Ok(()) };
    let v: Value = serde_json::from_slice(&text).map_err(|e| format!("{}: {e}", out.display()))?;
    let Some(done) = v["completed"].as_u64() else { return Ok(()) };
    if v["digest"].as_str() != Some(digest) {
        return Err(format!(
            "{} records a completed send of other requests: a regenerated stage would import again (its Begin, git \
             step and Finish commit anew); send the file that completed, or move {0} aside if this is a new import",
            out.display()
        ));
    }
    if now.saturating_sub(done) > IMPORT_FRESH_MS {
        return Err(format!(
            "{} records this file's completed send more than {} h ago: the edge no longer holds every request id, so a \
             re-send would commit its Begin, git step and Finish again and set the refs back to the archive's",
            out.display(),
            IMPORT_FRESH_MS / 3_600_000
        ));
    }
    Ok(())
}

pub fn send(config: &Path, o: &SendOpts) -> Res<()> {
    let t = InstallToml::load(config)?;
    let anchor = t.anchor()?;
    let seed = read_private_key(o.key)?;
    if graftyard_release::public_key(&seed) != anchor.customer {
        return Err(format!("{} is not the customer key {} names", o.key.display(), config.display()));
    }
    let text = std::fs::read(o.file).map_err(|e| format!("{}: {e}", o.file.display()))?;
    let reqs: Vec<Value> = serde_json::from_slice(&text).map_err(|e| format!("{}: {e}", o.file.display()))?;
    let texts = texts(&reqs);
    let dir = o.file.parent().unwrap_or(Path::new("."));
    let files = blobs(dir, &reqs)?;
    let pack_files = packs(dir, &reqs)?;
    let name = o.file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let file = ImportFile {
        install: anchor.install,
        issued: now(),
        name: name.clone(),
        requests: texts.iter().map(|t| request_digest(t.as_bytes())).collect(),
        blobs: files.iter().map(|(r, d, _)| (*r, *d)).collect(),
        packs: pack_files.iter().map(|(r, k, d, _)| (*r, *k, *d)).collect(),
    };
    let signed = file.sign(&seed);
    let digest = file.digest().hex();
    let edge = o.edge.map(String::from).unwrap_or_else(|| format!("https://{}", t.zone));
    let url = format!("{}{IMPORT_PATH}", edge.trim_end_matches('/'));
    let agent = crate::config::edge_agent().timeout(CALL_FOR).build();
    let out_path = o.out.map(Path::to_path_buf).unwrap_or_else(|| o.file.with_extension("sent.json"));
    check_earlier(&out_path, &digest, file.issued.0)?;
    let mut placed = serde_json::Map::new();
    let mut outcomes = vec![Value::Null; reqs.len()];
    let write = |placed: &serde_json::Map<String, Value>, outcomes: &[Value]| -> Res<()> {
        let completed = outcomes.iter().all(|d| !d.is_null()).then(|| now().0);
        let v = json!({ "file": name, "digest": digest, "requests": reqs.len(), "placed": placed, "outcomes": outcomes,
            "completed": completed });
        std::fs::write(&out_path, serde_json::to_string_pretty(&v).expect("json") + "\n")
            .map_err(|e| format!("{}: {e}", out_path.display()))
    };
    let to = o.to.unwrap_or(reqs.len()).min(reqs.len());
    // The files every step up to `to` names, before any step: the edge refuses a step whose file no bucket holds.
    let wanted: BTreeSet<(RepoId, Digest)> = blobs(dir, &reqs[..to])?.into_iter().map(|(r, d, _)| (r, d)).collect();
    let piece = std::env::var("GRAFTYARD_UPLOAD_PIECE").ok().and_then(|v| v.parse().ok()).unwrap_or(UPLOAD_PIECE);
    let sent = files
        .iter()
        .filter(|(r, d, _)| wanted.contains(&(*r, *d)))
        .map(|(r, d, p)| (*r, *d, p, "blob"))
        .chain(pack_files.iter().filter(|(_, k, _, _)| (*k as usize) < to).map(|(r, _, d, p)| (*r, *d, p, "pack")));
    for (repo, oid, path, what) in sent {
        match upload(&agent, &url, &signed, repo, oid, path, piece) {
            Ok(v) => placed.insert(oid.hex(), v[what].clone()),
            Err(e) => {
                write(&placed, &outcomes)?;
                return Err(e);
            }
        };
    }
    let mut from = 0;
    while from < to {
        let end = page_end(&texts, from, to);
        let body = json!({ "file": hex(&signed), "from": from, "requests": texts[from..end] });
        let (status, v) = post(&agent, &url, Body::Json(&body))?;
        for (i, x) in v["outcomes"].as_array().into_iter().flatten().enumerate() {
            outcomes[from + i] = x["done"].clone();
        }
        if status != 200 {
            write(&placed, &outcomes)?;
            // A 503 carries the outcomes so far, the last of them the error that stopped the call.
            let why = v["message"].as_str().map(String::from).or_else(|| {
                v["outcomes"].as_array()?.iter().rev().find_map(|o| o["done"]["error"].as_str().map(String::from))
            });
            return Err(format!("requests {from} to {}: {status} {}", end - 1, why.unwrap_or_default()));
        }
        from = end;
    }
    write(&placed, &outcomes)?;
    let refused = outcomes[..to].iter().filter(|d| d.get("refused").is_some()).count();
    println!(
        "{}: {to} of {} requests sent, {refused} refused, {} files placed; answers in {}",
        o.file.display(),
        reqs.len(),
        placed.len(),
        out_path.display()
    );
    Ok(())
}

enum Body<'a> {
    Json(&'a Value),
    Bytes(&'a [u8]),
}

fn post(agent: &ureq::Agent, url: &str, body: Body) -> Res<(u16, Value)> {
    let r = agent.post(url).set("user-agent", "graftyard-cli");
    let r = match body {
        Body::Json(v) => r.send_json(v.clone()),
        Body::Bytes(b) => r.set("content-type", "application/octet-stream").send_bytes(b),
    };
    let (status, r) = match r {
        Ok(r) => (r.status(), r),
        Err(ureq::Error::Status(s, r)) => (s, r),
        Err(e) => return Err(format!("{url}: {e}")),
    };
    Ok((status, r.into_json().unwrap_or(Value::Null)))
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use graftyard_types::DbId;

    use super::*;
    use crate::genesis::tests::{scratch, serve};

    const SEED: [u8; 32] = [5; 32];

    fn install(dir: &Path) -> PathBuf {
        let p = dir.join("install.toml");
        let key = graftyard_release::public_key(&SEED).hex();
        std::fs::write(
            &p,
            format!(
                "install = \"01JM7Y00000000000000001MP0\"\naccount = \"a\"\nzone = \"z\"\ncustomer_key = \"{key}\"\n"
            ),
        )
        .unwrap();
        std::fs::write(dir.join("customer.key"), hex(&SEED)).unwrap();
        p
    }

    #[test]
    fn a_file_goes_signed_with_its_blobs_first_then_in_pages_at_their_positions() {
        let dir = scratch();
        let config = install(&dir);
        std::fs::create_dir_all(dir.join("blobs")).unwrap();
        let sum = Digest(sha2::Sha256::digest(b"apng!").into()).hex();
        std::fs::write(dir.join("blobs").join(&sum), b"apng!").unwrap();
        // 40 requests, the 3rd naming the file twice: two calls of 32 and 8 after the one file call.
        let reqs: Vec<Value> = (0..40)
            .map(|k| {
                let mut r =
                    json!({ "kind": "graftyard.repo.command", "chain": "repo:7", "op": "Import", "cmd": { "k": k } });
                if k == 2 {
                    r["blob_files"] = json!([format!("blobs/{sum}"), format!("blobs/{sum}")]);
                }
                r
            })
            .collect();
        let file = dir.join("requests.json");
        std::fs::write(&file, serde_json::to_string_pretty(&reqs).unwrap()).unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        let (url, _rx) = serve(3, move |s| {
            log.lock().unwrap().push((s.line.clone(), s.body.clone()));
            if s.line.contains("?repo=") {
                return (200, json!({ "blob": { "oid": vec![0; 32], "bytes": 5, "sites": 3 } }).to_string());
            }
            let b: Value = serde_json::from_slice(&s.body).unwrap();
            let n = b["requests"].as_array().unwrap().len();
            let outs: Vec<Value> = (0..n).map(|_| json!({ "done": { "ok": { "index": 1 } } })).collect();
            (200, json!({ "outcomes": outs }).to_string())
        });
        let opts = SendOpts { file: &file, key: &dir.join("customer.key"), edge: Some(&url), to: None, out: None };
        send(&config, &opts).unwrap();
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 3);
        let sum5 = Digest(sha2::Sha256::digest(b"apng!").into()).hex();
        let call = format!("POST {IMPORT_PATH}?repo=7&sha256={sum5}&bytes=5&at=0&end=1 ");
        assert!(seen[0].0.starts_with(&call), "{}", seen[0].0);
        // The upload call: the signed file's length, the signed file, the bytes.
        let b = &seen[0].1;
        let n = u32::from_be_bytes(b[..4].try_into().unwrap()) as usize;
        assert_eq!(&b[4 + n..], b"apng!");
        let f = ImportFile::verify(&b[4..4 + n], &graftyard_release::public_key(&SEED)).unwrap();
        assert_eq!(f.blobs, vec![(RepoId(DbId(7)), Digest(sha2::Sha256::digest(b"apng!").into()))]);
        assert_eq!((f.name.as_str(), f.packs.len()), ("requests.json", 0), "a file with no pack signs none");
        let pages: Vec<Value> = seen[1..].iter().map(|(_, b)| serde_json::from_slice(b).unwrap()).collect();
        assert_eq!((pages[0]["from"].as_u64(), pages[1]["from"].as_u64()), (Some(0), Some(32)));
        let all: Vec<&str> =
            pages.iter().flat_map(|p| p["requests"].as_array().unwrap()).map(|t| t.as_str().unwrap()).collect();
        assert_eq!(all.len(), 40);
        // Each page is the text the file signed at its position, and both calls carry the same signed file.
        let signed = crate::config::unhex(pages[1]["file"].as_str().unwrap()).unwrap();
        assert_eq!(&signed[..], &b[4..4 + n]);
        let texts: Vec<&[u8]> = all.iter().map(|t| t.as_bytes()).collect();
        assert_eq!(f.page(0, &texts[..32]), Ok(()));
        assert_eq!(f.page(32, &texts[32..]), Ok(()));
        let out: Value = serde_json::from_slice(&std::fs::read(dir.join("requests.sent.json")).unwrap()).unwrap();
        assert_eq!(out["outcomes"].as_array().unwrap().len(), 40);
        assert_eq!((out["digest"].as_str(), out["completed"].is_u64()), (Some(f.digest().hex().as_str()), true));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A git step's pack over `INLINE_MAX` is signed with its step's position and uploaded in pieces read from disk
    /// before any request, each piece from where the edge's upload ends: a 409 naming another offset moves the next
    /// piece there, so a rerun after a failure sends only the rest.
    #[test]
    fn a_pack_goes_signed_for_its_step_in_pieces_from_where_the_edge_upload_ends() {
        let dir = scratch();
        let config = install(&dir);
        let pack: Vec<u8> = (0..2_500u32).map(|i| (i * 7) as u8).collect();
        std::fs::write(dir.join("o_r.pack"), &pack).unwrap();
        let sha = Digest(sha2::Sha256::digest(&pack).into());
        let reqs = vec![
            json!({ "chain": "repo:7", "op": "Import", "cmd": { "k": 0 } }),
            json!({ "chain": "repo:7", "op": "Import", "cmd": { "k": 1 }, "pack_file": "o_r.pack" }),
        ];
        let file = dir.join("requests.json");
        std::fs::write(&file, serde_json::to_string(&reqs).unwrap()).unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        // An earlier run's upload holds the first 1,000 bytes, so the edge answers a piece from 0 with 409.
        let (url, _rx) = serve(6, move |s| {
            log.lock().unwrap().push((s.line.clone(), s.body.clone()));
            let Some(q) = s.line.split(' ').nth(1).and_then(|p| p.split_once("&at=")) else {
                return (200, json!({ "outcomes": [{ "done": { "ok": {} } }, { "done": { "ok": {} } }] }).to_string());
            };
            let from: u64 = q.1.split('&').next().unwrap().parse().unwrap();
            let n = (s.body.len() - 4 - u32::from_be_bytes(s.body[..4].try_into().unwrap()) as usize) as u64;
            match (from, q.1.contains("&end=1")) {
                (0, _) => (409, json!({ "at": 1000 }).to_string()),
                (_, false) => (202, json!({ "at": from + n }).to_string()),
                (_, true) => (200, json!({ "pack": { "bytes": from + n } }).to_string()),
            }
        });
        // Pieces of 1,024: 0 (refused, 409 at 1,000), then 1,000 and 2,024 to the end.
        let agent = ureq::AgentBuilder::new().build();
        let signed = b"signed file".to_vec();
        let v =
            upload(&agent, &format!("{url}{IMPORT_PATH}"), &signed, RepoId(DbId(7)), sha, &dir.join("o_r.pack"), 1024);
        assert_eq!(v.unwrap()["pack"]["bytes"], json!(2500));
        let calls: Vec<(String, Vec<u8>)> = seen.lock().unwrap().drain(..).collect();
        let at: Vec<&str> =
            calls.iter().map(|(l, _)| l.split("&at=").nth(1).unwrap().split(' ').next().unwrap()).collect();
        assert_eq!(at, ["0", "1000", "2024&end=1"], "a 409 moves the next piece to the edge's offset");
        assert!(calls[0].0.contains(&format!("?repo=7&sha256={}&bytes=2500&", sha.hex())), "{}", calls[0].0);
        for ((_, b), from) in calls.iter().zip([0usize, 1000, 2024]) {
            assert_eq!(&b[..4 + signed.len()], [&(signed.len() as u32).to_be_bytes()[..], &signed].concat());
            assert_eq!(&b[4 + signed.len()..], &pack[from..(from + 1024).min(2500)], "the piece from byte {from}");
        }
        // `send` signs the pack with its step's position and uploads it (from 0, then from the 409's 1,000, whole)
        // before the requests.
        let opts = SendOpts { file: &file, key: &dir.join("customer.key"), edge: Some(&url), to: None, out: None };
        send(&config, &opts).unwrap();
        let calls = seen.lock().unwrap();
        assert_eq!(calls.len(), 3);
        let b = &calls[0].1;
        let n = u32::from_be_bytes(b[..4].try_into().unwrap()) as usize;
        let f = ImportFile::verify(&b[4..4 + n], &graftyard_release::public_key(&SEED)).unwrap();
        assert_eq!(f.packs, vec![(RepoId(DbId(7)), 1, sha)]);
        assert!(calls[1].0.contains("&at=1000&end=1 "), "{}", calls[1].0);
        assert!(calls[2].0.starts_with(&format!("POST {IMPORT_PATH} ")), "then the requests: {}", calls[2].0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_completed_send_goes_again_only_as_the_same_requests_within_the_window() {
        let dir = scratch();
        let out = dir.join("r.sent.json");
        let now = 1_800_000_000_000;
        assert_eq!(check_earlier(&out, "aa", now), Ok(()), "no earlier send");
        let write = |digest: &str, completed: Option<u64>| {
            std::fs::write(&out, json!({ "digest": digest, "completed": completed }).to_string()).unwrap()
        };
        write("aa", None);
        assert_eq!(check_earlier(&out, "bb", now), Ok(()), "an unfinished send of other requests (--to) goes on");
        write("aa", Some(now - IMPORT_FRESH_MS));
        assert_eq!(check_earlier(&out, "aa", now), Ok(()), "the same requests at the window's end join");
        assert!(check_earlier(&out, "aa", now + 1).unwrap_err().contains("more than 24 h ago"));
        write("aa", Some(now));
        assert!(check_earlier(&out, "bb", now).unwrap_err().contains("other requests"), "a regenerated stage");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_page_holds_one_request_over_the_bytes_alone() {
        let big = "x".repeat(IMPORT_PAGE_BYTES);
        let t: Vec<String> = vec!["a".into(), big.clone(), "b".into(), big, "c".into()];
        assert_eq!(page_end(&t, 0, 5), 1, "a then the big one does not fit");
        assert_eq!(page_end(&t, 1, 5), 2, "the big one alone");
        assert_eq!(page_end(&t, 2, 5), 3);
        assert_eq!(page_end(&t, 4, 5), 5);
        assert_eq!(page_end(&t, 0, 0), 0);
    }

    #[test]
    fn a_key_that_is_not_the_installs_is_refused_before_anything_is_sent() {
        let dir = scratch();
        let config = install(&dir);
        std::fs::write(dir.join("other.key"), hex(&[6; 32])).unwrap();
        std::fs::write(dir.join("r.json"), "[]").unwrap();
        let opts = SendOpts {
            file: &dir.join("r.json"),
            key: &dir.join("other.key"),
            edge: Some("http://127.0.0.1:9"),
            to: None,
            out: None,
        };
        assert!(send(&config, &opts).unwrap_err().contains("is not the customer key"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
