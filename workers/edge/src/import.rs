//! `POST /api/graftyard/v1/release/import` (`design/DESIGN.md`, "Install operations", Import; `decisions/DECISIONS.md`,
//! "`import-route`"): the operator's route for `graftyard import ghes`'s request files, with no token, because the
//! customer key's signature over the file is the credential, as the restore manifest is on the restore route.
//!
//! A request call's body is JSON, `{"file": hex, "from": k, "requests": [text]}`: the signed `ImportFile` and the
//! requests at positions `from`, `from + 1`, ..., each its JSON text as the file signed it (`{"kind", "chain", "cmd",
//! ..}`). The edge checks the whole call before it commits anything: the signature under its anchor's customer key,
//! the install, the signing time within `IMPORT_FRESH_MS`, each text's digest at its position, the page's bounds, each
//! command's JSON, and each unplaced file a step names among the file's signed files. Then it commits the requests in
//! order as the operator, through the normal write path (`commit_system_as`, `commit_owner_as`, or the repository's
//! record), each under the request id the file's digest and its position draw (`ImportFile::rid`), so a call sent
//! again joins every row it committed. A step's file with no site gets its sites from the repository's buckets
//! (`BlobStore::confirm`, two sites in two regions), never from the caller.
//!
//! An upload call (`?repo=N&sha256=H&bytes=T&at=K`, `&end=1` on the last) carries one piece of a file or a pack, from
//! byte `K` of its `T`, behind the signed file: the body is the signed file's length (u32, big-endian), the signed file,
//! then the bytes, streamed into every bucket of the placement in multipart parts with the SHA-256 carried between
//! calls (`graftyard_git::oci::Tee`, as the container registry uploads a layer; `decisions/DECISIONS.md`,
//! "`import-uploads`", F256). The edge takes it only when the file signed (repository, `H`): as a file, which completes
//! at `R2Key::Blob` and answers its `BlobRef`; or as the pack of the git step at the position the file signed for it,
//! which completes at a fresh `R2Key::Pack` of the repository's network, its multipart upload journaled where the
//! sweeper aborts it, and answers its `PackRef::Stored`. The last call completes the parts only when the bytes' SHA-256
//! is `H` and two buckets in two regions hold them. A piece that does not start where the upload ends answers 409 with
//! the offset it does end at, so a rerun goes on from there; one that finds the bytes already placed answers 200. A
//! file call without `sha256` (an earlier CLI's) places one file whole in one body with `BlobStore::place`, as before.
//!
//! A step that names a `pack_file` takes the pack the file signed for its position: the edge confirms that two buckets
//! in two regions hold it, has a git cache shard index it (`index-pack --strict` and the step's tips connected) as it
//! streams from a bucket, and only then commits the step with its `Refs` naming that `PackRef::Stored`. The leader
//! marks the pack committed (`workers/site`, `Family::after_ok`), and the shards' catch-up ingests it from the buckets.
//!
//! Answers 200 `{"from", "outcomes": [{"rid", "done"}]}` once every request has an outcome (`ok` or `refused`); 503
//! with the outcomes so far when one did not reach any (send the rest again: the committed ones join); 422 for a call
//! the check refuses, with nothing committed.

use futures_util::StreamExt as _;
use graftyard_git::blob::{BLOB_MAX, BlobRef, BlobStore};
use graftyard_git::host::R2;
use graftyard_git::oci::{Keys, Refused, Tee, UploadState};
use graftyard_git::repo::{RepoCmd, RepoEvent};
use graftyard_git::{Bucket as _, Copies, ObjectMeta, PackId, PackRef, PackStore, R2Key};
use graftyard_release::import::{IMPORT_FILE_MAX, IMPORT_PAGE_BYTES, ImportFile};
use graftyard_types::{ChainId, Digest, Region, RepoId, RequestId, SiteId, SiteSet, Ulid};
use serde::Deserialize;
use serde_json::{Value, json};
use worker::*;

use crate::{Ctx, ident};

pub const IMPORT_PATH: &str = "/api/graftyard/v1/release/import";
/// The largest request call read: a page's text, escaped in JSON at worst twice its length, and the signed file in hex.
const CALL_MAX: usize = IMPORT_PAGE_BYTES * 2 + IMPORT_FILE_MAX * 2 * (32 + 40) + (64 << 10);

fn answer(status: u16, v: Value) -> Result<Response> {
    Ok(Response::from_json(&v)?.with_status(status))
}

#[derive(Deserialize)]
struct Body {
    file: String,
    from: usize,
    requests: Vec<String>,
}

/// One request as the CLI writes it; the rest of its fields (`kind`, `op`, `note`, `blob_files`) are the operator's.
#[derive(Deserialize)]
struct Request1 {
    chain: ChainId,
    cmd: Value,
    #[serde(default)]
    pack_file: Option<String>,
}

pub async fn import(c: &Ctx<'_>, req: &mut Request) -> Result<Response> {
    if req.method() != Method::Post {
        return answer(405, json!({ "message": "POST a signed import file and its requests" }));
    }
    let Some(anchor) = c.anchor else { return answer(422, json!({ "message": "this edge has no trust anchor" })) };
    let url = req.url()?;
    let q = |k: &str| url.query_pairs().find(|(n, _)| n == k).map(|(_, v)| v.into_owned());
    let verify = |signed: &[u8]| -> std::result::Result<ImportFile, String> {
        let f = ImportFile::verify(signed, &anchor.customer)?;
        f.check(anchor.install, crate::now())?;
        Ok(f)
    };
    if let Some(repo) = q("repo") {
        let Ok(id) = repo.parse::<i64>() else { return answer(422, json!({ "message": "repo is not an id" })) };
        let id = RepoId(graftyard_types::DbId(id));
        let Some(sha) = q("sha256") else { return place(c, id, &req.bytes().await?, verify).await };
        let num = |k: &str| q(k).and_then(|v| v.parse::<u64>().ok());
        let (Some(sha), Some(total), Some(at)) = (Digest::parse_hex(&sha), num("bytes"), num("at")) else {
            return answer(422, json!({ "message": "an upload call names sha256, bytes and at" }));
        };
        let piece = Piece { repo: id, sha, total, at, end: q("end").is_some() };
        return upload(c, req, piece, verify).await;
    }
    let bytes = req.bytes().await?;
    if bytes.len() > CALL_MAX {
        return answer(422, json!({ "message": format!("a {}-byte call, over the page's bound", bytes.len()) }));
    }
    let body: Body = match serde_json::from_slice(&bytes) {
        Ok(b) => b,
        Err(e) => return answer(422, json!({ "message": format!("body: {e}") })),
    };
    let file = match graftyard_lookup::unhex(&body.file)
        .ok_or_else(|| "the file is not hex".to_string())
        .and_then(|b| verify(&b))
    {
        Ok(f) => f,
        Err(e) => return answer(422, json!({ "message": e })),
    };
    let texts: Vec<&[u8]> = body.requests.iter().map(|t| t.as_bytes()).collect();
    if let Err(e) = file.page(body.from, &texts) {
        return answer(422, json!({ "message": e }));
    }
    let mut reqs = Vec::with_capacity(texts.len());
    for (i, t) in texts.iter().enumerate() {
        let k = body.from + i;
        let r: Request1 = match serde_json::from_slice(t) {
            Ok(r) => r,
            Err(e) => return answer(422, json!({ "message": format!("request {k}: {e}") })),
        };
        let pack = match signed_pack(&file, k, &r) {
            Ok(p) => p,
            Err(e) => return answer(422, json!({ "message": e })),
        };
        if !matches!(
            r.chain,
            ChainId::Names(_) | ChainId::Tokens(_) | ChainId::Authz(_) | ChainId::Identity(_) | ChainId::Repo(_)
        ) {
            return answer(422, json!({ "message": format!("request {k} is on {}, which no import writes", r.chain) }));
        }
        if let (ChainId::Repo(id), Some(missing)) = (r.chain, unsigned_blob(&file, &r)) {
            return answer(
                422,
                json!({ "message": format!("request {k} names file {missing} of repo:{}, which the file did not sign", id.0.0) }),
            );
        }
        reqs.push((r, pack));
    }
    let mut outcomes = Vec::with_capacity(reqs.len());
    for (i, (r, pack)) in reqs.into_iter().enumerate() {
        let k = body.from + i;
        let rid = RequestId(file.rid(k));
        let done = match commit(c, r, pack, rid).await {
            Ok(done) if done.get("ok").is_some() || done.get("refused").is_some() => done,
            Ok(other) => json!({ "error": other }),
            Err(e) => json!({ "error": e }),
        };
        let reached = done.get("error").is_none();
        outcomes.push(json!({ "rid": rid.to_string(), "done": done }));
        if !reached {
            return answer(503, json!({ "from": body.from, "outcomes": outcomes }));
        }
    }
    answer(200, json!({ "from": body.from, "outcomes": outcomes }))
}

/// The SHA-256 of a step's first file with no site that the file did not sign for its repository, if any.
fn unsigned_blob(file: &ImportFile, r: &Request1) -> Option<String> {
    let ChainId::Repo(repo) = r.chain else { return None };
    let Ok(RepoCmd::Import(cmd)) = serde_json::from_value::<RepoCmd>(r.cmd.clone()) else { return None };
    cmd.batch
        .items
        .iter()
        .filter_map(|it| graftyard_git::import::blob_of(&it.event))
        .find(|b| b.sites == SiteSet::default() && !file.blobs.contains(&(repo, b.oid)))
        .map(|b| b.oid.hex())
}

/// The pack request `k` takes: the one the file signed for its position. A request that names a `pack_file` must have
/// one signed for its own repository, and a request that names none must have none.
fn signed_pack(file: &ImportFile, k: usize, r: &Request1) -> std::result::Result<Option<Digest>, String> {
    match (&r.pack_file, file.pack_at(k), r.chain) {
        (None, None, _) => Ok(None),
        (Some(_), Some((repo, sha)), ChainId::Repo(id)) if repo == id => Ok(Some(sha)),
        (Some(p), _, _) => Err(format!("request {k} names pack file {p}, which the file did not sign for it")),
        (None, Some(_), _) => Err(format!("the file signs a pack for request {k}, which names none")),
    }
}

/// The import step `cmd` with its git step's `Refs` naming `pack`, and that step's new tips, which validate checks are
/// connected. The step must carry exactly one `Refs`, and it must name no pack yet.
fn fill_pack(cmd: Value, pack: PackRef) -> std::result::Result<(Value, Vec<String>), String> {
    let Ok(RepoCmd::Import(mut ic)) = serde_json::from_value::<RepoCmd>(cmd) else {
        return Err("a pack file on a request that is no import step".into());
    };
    let mut steps = ic.batch.items.iter_mut().filter_map(|it| match &mut it.event {
        RepoEvent::Refs { updates, pack: p, .. } => Some((updates, p)),
        _ => None,
    });
    let (Some((updates, p @ None)), None) = (steps.next(), steps.next()) else {
        return Err("a pack file on a step that is not one git step naming no pack".into());
    };
    let tips = updates.iter().filter_map(|u| u.new.map(|o| o.hex())).collect();
    *p = Some(pack);
    Ok((serde_json::to_value(RepoCmd::Import(ic)).map_err(|e| e.to_string())?, tips))
}

/// Commits one request as the operator under `rid`, through the write path its chain takes.
async fn commit(c: &Ctx<'_>, r: Request1, pack: Option<Digest>, rid: RequestId) -> std::result::Result<Value, String> {
    let reply = |x: graftyard_wire::Reply| format!("{}: {:?}", x.status, x.body);
    match r.chain {
        ChainId::Names(_) | ChainId::Tokens(_) => ident::commit_system_as(c, r.chain, rid, r.cmd).await.map_err(reply),
        ChainId::Authz(o) | ChainId::Identity(o) => {
            ident::commit_owner_as(c, r.chain, o, rid, r.cmd).await.map_err(reply)
        }
        ChainId::Repo(id) => {
            let repo = crate::repo_by_id(c, id).await?;
            let mut cmd = fill_blobs(c, &repo, r.cmd).await?;
            if let Some(sha) = pack {
                cmd = step_pack(c, &repo, cmd, sha).await?;
            }
            graftyard_lookup::commit_as(&c.bindings(), r.chain, &repo.record, rid, cmd).await
        }
        _ => Err(format!("{} takes no import", r.chain)),
    }
}

/// A step's files with no site, each given the sites whose buckets hold it now; the command as it came otherwise.
async fn fill_blobs(c: &Ctx<'_>, repo: &crate::Repo, cmd: Value) -> std::result::Result<Value, String> {
    let Ok(RepoCmd::Import(mut ic)) = serde_json::from_value::<RepoCmd>(cmd.clone()) else { return Ok(cmd) };
    let mut unplaced = ic
        .batch
        .items
        .iter_mut()
        .filter_map(|it| graftyard_git::import::blob_of_mut(&mut it.event))
        .filter(|b| b.sites == SiteSet::default())
        .peekable();
    if unplaced.peek().is_none() {
        return Ok(cmd);
    }
    let raw = crate::api::buckets(c, repo).map_err(|e| e.to_string())?;
    let refs: Vec<(SiteId, &R2)> = raw.iter().map(|(s, b)| (*s, b)).collect();
    let store = BlobStore { sites: c.sites, buckets: &refs, copies: Copies::of(&repo.record) };
    for b in unplaced {
        let held = store.confirm(repo.id, b.oid, b.bytes).await;
        b.sites =
            held.map_err(|e| format!("file {} is not placed: {e}; send its bytes first", b.oid.hex()))?.blob().sites;
    }
    serde_json::to_value(RepoCmd::Import(ic)).map_err(|e| e.to_string())
}

/// The git step with the pack the file signed for it: placed by its upload, held in two buckets in two regions, and
/// indexed by a git cache shard with the step's tips connected as it streams from one of them.
async fn step_pack(c: &Ctx<'_>, repo: &crate::Repo, cmd: Value, sha: Digest) -> std::result::Result<Value, String> {
    let net = repo.net_record(c).await?;
    let raw = crate::buckets(c.env, c.sites).map_err(|e| e.to_string())?;
    let refs: Vec<(SiteId, &R2)> =
        raw.iter().filter(|(s, _)| net.content_sites().contains(s)).map(|(s, b)| (*s, b)).collect();
    let not_placed = || format!("pack {} is not placed: send its bytes first", sha.hex());
    let Some(PackRef::Stored { id, checksum, bytes, .. }) = placed_pack(&refs, repo.id, sha).await? else {
        return Err(not_placed());
    };
    let store = PackStore { sites: c.sites, buckets: &refs, copies: Copies::of(&net) };
    let sites =
        store.confirm(repo.network(), id, checksum, bytes).await.map_err(|e| format!("{}: {e}", not_placed()))?;
    let (cmd, tips) = fill_pack(cmd, PackRef::Stored { id, checksum, bytes, sites })?;
    let key = R2Key::Pack { network: repo.network(), id }.to_string();
    let mut body = None;
    for (_, b) in refs.iter().filter(|(s, _)| sites.contains(*s)) {
        if let Ok(Some(o)) = b.0.get(&key).execute().await
            && let Some(Ok(s)) = o.body().map(|b| b.stream())
        {
            body = Some(s);
            break;
        }
    }
    let body = body.ok_or_else(|| format!("no bucket answered with pack {}", sha.hex()))?;
    let pack = body.map(|c| c.map_err(|e| e.to_string()));
    let (ix, _) = crate::validate_streamed(c, repo, pack, &tips, "", false, None).await.map_err(|e| e.to_string())?;
    match ix {
        Some(ix) if ix.checksum == checksum && ix.bytes == bytes => Ok(cmd),
        _ => Err(format!("the git cache did not index pack {}'s bytes", sha.hex())),
    }
}

/// Where an upload records the pack it placed, in each bucket that holds it, for the step that names it.
fn placed_key(repo: RepoId, sha: Digest) -> String {
    format!("import/{}/{}.placed", repo.0.0, sha.hex())
}

/// The pack an upload placed for (`repo`, `sha`), from the first bucket that holds its record, while its `PackId` is
/// at most `PACK_COMMIT_WINDOW` old, as a push's must be: the sweeper and `packs orphans` take an entry naming a pack to
/// be no later than that past its id. An older one is uploaded again under a new id. `Err` only when no bucket
/// answered.
async fn placed_pack(
    refs: &[(SiteId, &R2)],
    repo: RepoId,
    sha: Digest,
) -> std::result::Result<Option<PackRef>, String> {
    let window = graftyard_git::PACK_COMMIT_WINDOW.as_millis() as u64;
    let fresh = |p: &PackRef| p.stored_id().is_some_and(|id| crate::now().0 <= id.time().0 + window);
    let mut err = None;
    let mut answered = false;
    for (_, b) in refs {
        match b.get(&placed_key(repo, sha)).await {
            Ok(Some(v)) => return Ok(serde_json::from_slice(&v).ok().filter(fresh)),
            Ok(None) => answered = true,
            Err(e) => err = Some(e.0),
        }
    }
    match err {
        Some(e) if !answered => Err(e),
        _ => Ok(None),
    }
}

/// What an upload call places: a file the import file signed, or the pack of the step at the position it signed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Upload {
    File,
    Pack(usize),
}

fn upload_kind(file: &ImportFile, repo: RepoId, sha: Digest) -> std::result::Result<Upload, String> {
    if file.blobs.contains(&(repo, sha)) {
        return Ok(Upload::File);
    }
    let unsigned = || format!("the file did not sign {} for repo:{}", sha.hex(), repo.0.0);
    file.pack_step(repo, sha).map(Upload::Pack).ok_or_else(unsigned)
}

/// One upload call's piece: bytes from `at` of the `total` whose SHA-256 is `sha`, and whether it is the last.
struct Piece {
    repo: RepoId,
    sha: Digest,
    total: u64,
    at: u64,
    end: bool,
}

/// An upload call: one piece of a file or a pack the file signed, teed into the placement's buckets.
async fn upload(
    c: &Ctx<'_>,
    req: &mut Request,
    p: Piece,
    verify: impl Fn(&[u8]) -> std::result::Result<ImportFile, String>,
) -> Result<Response> {
    let mut s = req.stream()?;
    let mut head = Vec::new();
    let (signed, first) = loop {
        if let Some((n, rest)) = head.split_at_checked(4) {
            let n = u32::from_be_bytes(n.try_into().expect("4")) as usize;
            if n > CALL_MAX {
                return answer(422, json!({ "message": "the signed file is over its bound" }));
            }
            if let Some((signed, first)) = rest.split_at_checked(n) {
                break (signed.to_vec(), first.to_vec());
            }
        }
        match s.next().await {
            Some(chunk) => head.extend_from_slice(&chunk?),
            None => return answer(422, json!({ "message": "an upload call is length, file, bytes" })),
        }
    };
    drop(head);
    let file = match verify(&signed) {
        Ok(f) => f,
        Err(e) => return answer(422, json!({ "message": e })),
    };
    let kind = match upload_kind(&file, p.repo, p.sha) {
        Ok(k) => k,
        Err(e) => return answer(422, json!({ "message": e })),
    };
    let repo = match crate::repo_by_id(c, p.repo).await {
        Ok(r) => r,
        Err(e) => return answer(503, json!({ "message": e })),
    };
    // A file follows the repository's own record, a pack its network's (`net-root`).
    let record = match kind {
        Upload::File => repo.record.clone(),
        Upload::Pack(_) => match repo.net_record(c).await {
            Ok(r) => r,
            Err(e) => return answer(503, json!({ "message": e })),
        },
    };
    let raw = crate::buckets(c.env, c.sites)?;
    let mut content: Vec<SiteId> = record.content_sites().to_vec();
    content.sort_by_key(|s| *s != record.home);
    let mut bs: Vec<(SiteId, Region, &R2)> = Vec::new();
    for s in &content {
        if let (Some(site), Some((_, b))) = (c.sites.get(*s), raw.iter().find(|(x, _)| x == s)) {
            bs.push((*s, site.region, b));
        }
    }
    let sites: Vec<SiteId> = bs.iter().map(|(s, _, _)| *s).collect();
    let Some(home) = bs.first().map(|(_, _, b)| *b) else {
        return answer(503, json!({ "message": "no bucket of the placement is bound" }));
    };
    let refs: Vec<(SiteId, &R2)> = bs.iter().map(|(s, _, b)| (*s, *b)).collect();
    let copies = Copies::of(&record);
    // Placed already, by an earlier run of this upload or an earlier CLI's file call: nothing to send.
    match kind {
        Upload::File => {
            let store = BlobStore { sites: c.sites, buckets: &refs, copies };
            if let Ok(d) = store.confirm(p.repo, p.sha, p.total).await {
                return answer(200, json!({ "blob": d.blob(), "at": p.total }));
            }
        }
        Upload::Pack(_) => {
            let store = PackStore { sites: c.sites, buckets: &refs, copies };
            if let Ok(Some(PackRef::Stored { id, checksum, bytes, .. })) = placed_pack(&refs, p.repo, p.sha).await
                && let Ok(sites) = store.confirm(repo.network(), id, checksum, bytes).await
            {
                let pack = PackRef::Stored { id, checksum, bytes, sites };
                return answer(200, json!({ "pack": pack, "at": p.total }));
            }
        }
    }
    let state = format!("import/{}/{}", p.repo.0.0, p.sha.hex());
    let saved = match home.get(&state).await {
        Ok(v) => v.and_then(|v| serde_json::from_slice::<UploadState>(&v).ok()),
        Err(e) => return answer(503, json!({ "message": e.0 })),
    };
    let mut st = match saved {
        Some(st) if st.offset() == p.at => st,
        None if p.at == 0 => {
            let (data, journal, request) = match kind {
                Upload::File => {
                    (R2Key::Blob { repo: p.repo, oid: p.sha }.to_string(), format!("{state}.journal"), c.rid)
                }
                Upload::Pack(k) => {
                    let (network, id) = (repo.network(), PackId(Ulid::new(crate::now(), crate::rand10())));
                    let journal = R2Key::Upload { network, id }.to_string();
                    (R2Key::Pack { network, id }.to_string(), journal, RequestId(file.rid(k)))
                }
            };
            let mut st = UploadState::new(repo.owner, "import", &p.sha.hex(), crate::registry::part_size(c), &sites);
            st.keys = Some(Keys { state: state.clone(), data, journal });
            st.meta = ObjectMeta { chain: ChainId::Repo(p.repo), request }.to_pairs().to_vec();
            // A multipart copy carries no SHA-256 of its own: this is what `confirm` reads instead, and `finish`
            // completes the parts only once the bytes' SHA-256 is this one.
            st.meta.push(("sha256".into(), p.sha.hex()));
            st
        }
        st => {
            let at = st.map_or(0, |s| s.offset());
            return answer(409, json!({ "at": at, "message": format!("the upload ends at {at}, not {}", p.at) }));
        }
    };
    let tee = Tee { buckets: &bs, copies };
    let body = futures_util::stream::once(std::future::ready(Ok::<_, Error>(first))).chain(s);
    let a = match tee.append(home, &mut st, body, c.cfg.cap).await? {
        Ok(a) => a,
        Err(r) => {
            tee.abort(home, &st).await;
            return refused(r);
        }
    };
    let at = st.bytes + a.tail();
    if at > p.total || (p.end && at != p.total) {
        tee.abort(home, &st).await;
        return answer(422, json!({ "message": format!("the upload holds {at} bytes, not the {} it names", p.total) }));
    }
    if !p.end {
        return match tee.save(home, &mut st, &a).await {
            Ok(()) => answer(202, json!({ "at": at })),
            Err(e) => answer(503, json!({ "message": e.0 })),
        };
    }
    let rec = match tee.finish(home, &mut st, a, p.sha).await {
        Ok(r) => r,
        Err(r) => return refused(r),
    };
    let sites = SiteSet::of(rec.sites.iter().copied());
    let pack = match (kind, rec.key.parse::<R2Key>()) {
        (Upload::File, _) => {
            return answer(200, json!({ "blob": BlobRef { oid: p.sha, bytes: p.total, sites }, "at": at }));
        }
        (Upload::Pack(_), Ok(R2Key::Pack { id, .. })) => PackRef::Stored { id, checksum: p.sha, bytes: p.total, sites },
        (Upload::Pack(_), _) => return answer(503, json!({ "message": "the pack completed at no pack key" })),
    };
    let body = serde_json::to_vec(&pack).expect("a pack ref");
    let mut kept = 0;
    for (_, b) in refs.iter().filter(|(s, _)| sites.contains(*s)) {
        kept += usize::from(b.put(&placed_key(p.repo, p.sha), &body).await.is_ok());
    }
    if kept == 0 {
        return answer(503, json!({ "message": "no bucket kept the pack's record; send its last piece again" }));
    }
    answer(200, json!({ "pack": pack, "at": at }))
}

fn refused(r: Refused) -> Result<Response> {
    let status = match r {
        Refused::TooLarge(_) => 413,
        Refused::Digest { .. } => 422,
        Refused::Store(_) => 503,
    };
    answer(status, json!({ "message": r.to_string() }))
}

/// A file call: places the bytes in the repository's buckets once the file signed them.
async fn place(
    c: &Ctx<'_>,
    id: RepoId,
    bytes: &[u8],
    verify: impl Fn(&[u8]) -> std::result::Result<ImportFile, String>,
) -> Result<Response> {
    let split = bytes
        .split_at_checked(4)
        .and_then(|(n, rest)| rest.split_at_checked(u32::from_be_bytes(n.try_into().expect("4")) as usize));
    let Some((signed, blob)) = split else {
        return answer(422, json!({ "message": "a file call is length, file, bytes" }));
    };
    let file = match verify(signed) {
        Ok(f) => f,
        Err(e) => return answer(422, json!({ "message": e })),
    };
    if blob.len() as u64 > BLOB_MAX {
        return answer(422, json!({ "message": format!("{} bytes, over BLOB_MAX {BLOB_MAX}", blob.len()) }));
    }
    let oid = graftyard_types::Digest(<sha2::Sha256 as sha2::Digest>::digest(blob).into());
    if !file.blobs.contains(&(id, oid)) {
        return answer(422, json!({ "message": format!("the file did not sign {} for repo:{}", oid.hex(), id.0.0) }));
    }
    let repo = match crate::repo_by_id(c, id).await {
        Ok(r) => r,
        Err(e) => return answer(503, json!({ "message": e })),
    };
    let raw = crate::api::buckets(c, &repo)?;
    let refs: Vec<(SiteId, &R2)> = raw.iter().map(|(s, b)| (*s, b)).collect();
    let store = BlobStore { sites: c.sites, buckets: &refs, copies: Copies::of(&repo.record) };
    let meta = ObjectMeta { chain: ChainId::Repo(id), request: c.rid };
    match store.place(id, blob, Some((oid, blob.len() as u64)), meta).await {
        Ok(d) => answer(200, json!({ "blob": d.blob() })),
        Err(e) => answer(503, json!({ "message": format!("placing {}: {e}", oid.hex()) })),
    }
}

#[cfg(test)]
mod tests {
    use graftyard_git::import::{ImportBatch, ImportCmd, ImportItem, ImportStep};
    use graftyard_git::refs::{ObjectId, RefName, RefUpdate};
    use graftyard_types::{DbId, Timestamp};

    use super::*;

    const REPO: RepoId = RepoId(DbId(7));

    fn file(blobs: Vec<(RepoId, Digest)>, packs: Vec<(RepoId, u32, Digest)>) -> ImportFile {
        ImportFile {
            install: graftyard_release::InstallId(Ulid(1)),
            issued: Timestamp(1),
            name: "requests.json".into(),
            requests: vec![Digest([0; 32]); 3],
            blobs,
            packs,
        }
    }

    fn step(pack: Option<PackRef>) -> Value {
        let refs = RepoEvent::Refs {
            push: RequestId(Ulid(9)),
            actor: None,
            updates: vec![RefUpdate {
                name: RefName::parse(b"refs/heads/main").unwrap(),
                expect: None,
                new: Some(ObjectId([0xab; 20])),
            }],
            pack,
        };
        let item = ImportItem { event: refs, legacy: 0, created: Timestamp(1), author: None, merged: None };
        let batch = ImportBatch { import: Ulid(3), step: ImportStep::Items, items: vec![item] };
        serde_json::to_value(RepoCmd::Import(ImportCmd { batch, request: RequestId(Ulid(4)) })).unwrap()
    }

    fn request(chain: ChainId, pack_file: Option<&str>) -> Request1 {
        Request1 { chain, cmd: step(None), pack_file: pack_file.map(str::to_owned) }
    }

    /// A step takes only the pack the file signed for its own position and repository; a step with no pack file must
    /// have none signed for it.
    #[test]
    fn a_step_takes_only_the_pack_the_file_signed_for_its_position() {
        let f = file(Vec::new(), vec![(REPO, 1, Digest([5; 32]))]);
        let named = request(ChainId::Repo(REPO), Some("o_r.pack"));
        assert_eq!(signed_pack(&f, 1, &named), Ok(Some(Digest([5; 32]))));
        assert!(signed_pack(&f, 2, &named).unwrap_err().contains("did not sign"), "another position");
        let other = request(ChainId::Repo(RepoId(DbId(8))), Some("o_r.pack"));
        assert!(signed_pack(&f, 1, &other).is_err(), "another repository");
        assert!(signed_pack(&file(Vec::new(), Vec::new()), 1, &named).is_err(), "a file that signs no pack");
        assert!(signed_pack(&f, 1, &request(ChainId::Repo(REPO), None)).is_err(), "a signed pack the step drops");
        assert_eq!(signed_pack(&f, 0, &request(ChainId::Repo(REPO), None)), Ok(None));
    }

    /// An upload is taken only for bytes the file signed: a file for its repository, or a pack, at its step.
    #[test]
    fn an_upload_is_taken_only_for_bytes_the_file_signed() {
        let f = file(vec![(REPO, Digest([3; 32]))], vec![(REPO, 2, Digest([5; 32]))]);
        assert_eq!(upload_kind(&f, REPO, Digest([3; 32])), Ok(Upload::File));
        assert_eq!(upload_kind(&f, REPO, Digest([5; 32])), Ok(Upload::Pack(2)));
        assert!(upload_kind(&f, REPO, Digest([4; 32])).is_err(), "bytes the file did not sign");
        assert!(upload_kind(&f, RepoId(DbId(8)), Digest([3; 32])).is_err(), "another repository's");
    }

    /// The git step's `Refs` names the placed pack once filled, and its tips are the step's new values; a step that
    /// already names a pack, or is no git step, is refused.
    #[test]
    fn a_git_step_is_filled_with_the_stored_pack() {
        let stored = PackRef::Stored {
            id: PackId(Ulid(77 << 80)),
            checksum: Digest([5; 32]),
            bytes: 2 << 20,
            sites: SiteSet::of([SiteId(0), SiteId(1)]),
        };
        let (cmd, tips) = fill_pack(step(None), stored.clone()).unwrap();
        assert_eq!(cmd, step(Some(stored.clone())));
        assert_eq!(tips, [ObjectId([0xab; 20]).hex()]);
        assert!(fill_pack(step(Some(PackRef::Inline(b"PACK".to_vec()))), stored.clone()).is_err(), "a pack already");
        let names =
            json!({ "import": { "batch": { "import": Ulid(3), "step": "Begin", "items": [] }, "request": Ulid(4) } });
        assert!(fill_pack(names, stored).is_err(), "no git step");
    }
}
