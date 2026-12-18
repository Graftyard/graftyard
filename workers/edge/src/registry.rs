//! M7-WP14's container registry (`design/SHARED.md`, "Container registry"): the OCI distribution spec's pull and push
//! subset at `/v2/`, on `containers.<host>` and on the install host itself.
//!
//! - **Who.** Docker sends the login and a token as Basic on every call after `GET /v2/` answers 401 with
//!   `WWW-Authenticate: Basic`. A package is its namespace owner's: a user's own, an org's pulled by its members and
//!   pushed by its admins or by members while its base permission is write (`AuthzRead::may_pull_packages`,
//!   `may_push_packages`). A classic token stored with named scopes needs `read:packages` to pull and `write:packages`
//!   to push.
//! - **Blobs.** `graftyard_git::oci` streams each request body into the owner's placement buckets in multipart parts
//!   and keeps an upload between requests; a blob is served once its record names two buckets in two regions.
//! - **Manifests and tags.** Rows on the owner's `Authz` chain (`AuthzOp::PutPackageManifest`), committed only once every
//!   blob the manifest names has a record. Its bytes are a blob too, so `GET` streams them from the buckets.
//! - **Off** unless Authz 0x12.27 is enabled: every path answers as it did before, which is the web app's 404.
//!
//! Nothing here calls the Cloudflare API.

use futures_util::{StreamExt as _, TryStreamExt as _};
use graftyard_git::host::R2;
use graftyard_git::oci::{self, BlobRecord, Refused, Tee, UploadState};
use graftyard_git::store::Copies;
use graftyard_identity::packages::{self as pkg, ManifestRow, PackageName, Tag, digest_str, parse_digest};
use graftyard_identity::{Actor, AuthzFold, AuthzOp, AuthzRead, Principal};
use graftyard_types::{AccountId, ChainId, Digest, Region, SiteId};
use serde_json::{Value, json};
use worker::*;

use crate::Ctx;

/// The newest `ScopeSet` names the routes ask for (`usertok::classic_need`).
const READ: &[&str] = &["read:packages"];
const WRITE: &[&str] = &["write:packages"];
const DOC: &str = "packages/working-with-a-github-packages-registry/working-with-the-container-registry";

/// Whether this edge serves the registry: once Authz 0x12.27 is enabled.
pub fn served(c: &Ctx<'_>) -> bool {
    c.cfg.enabled.contains(&graftyard_identity::AUTHZ_FORMAT_V27)
}

/// Whether `authority` and `path` are the registry's: `/v2/` or below, on the install host or `containers.<host>`.
pub fn ours(host: &str, authority: &str, path: &str) -> bool {
    let on_host = authority.eq_ignore_ascii_case(host)
        || authority
            .strip_suffix(host)
            .and_then(|s| s.strip_suffix('.'))
            .is_some_and(|s| s.eq_ignore_ascii_case("containers"));
    on_host && (path == "/v2" || path.starts_with("/v2/"))
}

/// One OCI route, parsed from the path after `/v2/`.
#[derive(Debug, PartialEq, Eq)]
enum Route<'p> {
    Base,
    Blob { owner: &'p str, name: &'p str, digest: &'p str },
    Uploads { owner: &'p str, name: &'p str },
    Upload { owner: &'p str, name: &'p str, id: &'p str },
    Manifest { owner: &'p str, name: &'p str, reference: &'p str },
    Tags { owner: &'p str, name: &'p str },
}

/// `<owner>/<name...>/<kind>/...`: the owner is the first segment, and the package name every segment up to the kind.
fn route(rest: &str) -> Option<Route<'_>> {
    let rest = rest.trim_start_matches('/');
    if rest.is_empty() {
        return Some(Route::Base);
    }
    let (owner, tail) = rest.split_once('/')?;
    let find = |kind: &str| tail.rfind(&format!("/{kind}/")).map(|i| (&tail[..i], &tail[i + kind.len() + 2..]));
    if let Some((name, r)) = find("blobs") {
        if r == "uploads" || r == "uploads/" {
            return Some(Route::Uploads { owner, name });
        }
        if let Some(id) = r.strip_prefix("uploads/") {
            return (!id.is_empty() && !id.contains('/')).then_some(Route::Upload { owner, name, id });
        }
        return (!r.contains('/')).then_some(Route::Blob { owner, name, digest: r });
    }
    if let Some((name, r)) = find("manifests") {
        return (!r.is_empty() && !r.contains('/')).then_some(Route::Manifest { owner, name, reference: r });
    }
    if let Some(name) = tail.strip_suffix("/tags/list") {
        return Some(Route::Tags { owner, name });
    }
    None
}

/// The spec's error body: `{"errors": [{code, message, detail}]}`.
fn oci_error(status: u16, code: &str, message: &str) -> Result<Response> {
    let body = json!({ "errors": [{ "code": code, "message": message, "detail": Value::Null }] });
    let r = Response::from_json(&body)?.with_status(status);
    r.headers().set("docker-distribution-api-version", "registry/2.0")?;
    Ok(r)
}

fn unauthorized(message: &str) -> Result<Response> {
    let r = oci_error(401, "UNAUTHORIZED", message)?;
    r.headers().set("www-authenticate", "Basic realm=\"Graftyard\"")?;
    Ok(r)
}

fn denied(message: &str) -> Result<Response> {
    oci_error(403, "DENIED", message)
}

fn unavailable(why: &str) -> Result<Response> {
    let r = oci_error(503, "UNAVAILABLE", why)?;
    r.headers().set("retry-after", "5")?;
    Ok(r)
}

fn empty(status: u16) -> Result<Response> {
    let r = Response::empty()?.with_status(status);
    r.headers().set("docker-distribution-api-version", "registry/2.0")?;
    Ok(r)
}

/// The owner a route names, read once: its id, its placement record, and its `Authz` fold.
struct Owner {
    id: AccountId,
    record: graftyard_types::PlacementRecord,
    authz: AuthzFold,
}

async fn owner(c: &Ctx<'_>, login: &str) -> std::result::Result<Option<Owner>, String> {
    let Some(id) = crate::account_of(c, login).await? else { return Ok(None) };
    let Some(record) = crate::placement(c, id).await? else { return Ok(None) };
    let Some(authz) = crate::authz_read_as(c, id, &record, false).await? else { return Ok(None) };
    Ok(Some(Owner { id, record, authz }))
}

type Buckets = Vec<(SiteId, Region, R2)>;

/// The owner's placement buckets with their regions, home first, and the rule they must meet.
fn tee_buckets(c: &Ctx<'_>, o: &Owner) -> Result<(Buckets, Copies)> {
    let mut sites: Vec<SiteId> = o.record.sites.iter().copied().collect();
    sites.sort_by_key(|s| *s != o.record.home);
    let mut out = Vec::new();
    for s in sites {
        let Some(site) = c.sites.get(s) else { continue };
        out.push((s, site.region, R2(c.env.bucket(&format!("BUCKET_{}", s.0))?)));
    }
    Ok((out, Copies::of(&o.record)))
}

/// The registry. `rest` is the path after `/v2`.
pub async fn serve(c: &Ctx<'_>, req: &mut Request, rest: &str) -> Result<Response> {
    let Some(route) = route(rest) else { return oci_error(404, "NAME_UNKNOWN", "no such route") };
    let method = req.method();
    let read = matches!(method, Method::Get | Method::Head);
    c.read_class.set(read);
    c.classic_need.set(Some(crate::usertok::Need { scopes: if read { READ } else { WRITE }, doc: DOC }));
    let who = crate::authenticate(c, req).await?;
    if c.classic_refused.get() {
        let need = if read { "read:packages" } else { "write:packages" };
        let r = denied(&format!("This operation needs the {need} scope"))?;
        r.headers().set("x-accepted-oauth-scopes", need)?;
        return Ok(r);
    }
    let Some(who) = who else { return unauthorized("authentication required") };
    let Actor::User(me) = who.actor else { return denied("Packages take a user's token") };
    let (owner_login, name) = match &route {
        Route::Base => return empty(200),
        Route::Blob { owner, name, .. }
        | Route::Uploads { owner, name }
        | Route::Upload { owner, name, .. }
        | Route::Manifest { owner, name, .. }
        | Route::Tags { owner, name } => (*owner, *name),
    };
    let Some(name) = PackageName::parse(name) else { return oci_error(400, "NAME_INVALID", "invalid package name") };
    let o = match owner(c, owner_login).await {
        Ok(Some(o)) => o,
        Ok(None) => return oci_error(404, "NAME_UNKNOWN", "no such namespace"),
        Err(e) => return unavailable(&e),
    };
    // A push the caller may not make is 403, as GHCR answers one; a read of a package it may not see is 404, which hides
    // it.
    if !read && !o.authz.may_push_packages(me) {
        return denied("permission_denied: write access to this package is not granted");
    }
    if !o.authz.may_pull_packages(me) {
        return oci_error(404, "NAME_UNKNOWN", "repository name not known to registry");
    }
    let (bs, copies) = tee_buckets(c, &o)?;
    let refs: Vec<(SiteId, Region, &R2)> = bs.iter().map(|(s, r, b)| (*s, *r, b)).collect();
    let tee = Tee { buckets: &refs, copies };
    let home = &bs[0].2;
    let prefix = format!("/v2/{owner_login}/{}", name.as_str());
    match (method, route) {
        (Method::Get | Method::Head, Route::Blob { digest, .. }) => {
            let Some(d) = parse_digest(digest) else { return oci_error(400, "DIGEST_INVALID", "invalid digest") };
            blob(c, &tee, o.id, &d, req.method() == Method::Head).await
        }
        (Method::Post, Route::Uploads { .. }) => start(c, req, &tee, home, &o, &name, &prefix).await,
        (Method::Patch, Route::Upload { id, .. }) => chunk(c, req, &tee, home, &o, &name, &prefix, id, false).await,
        (Method::Put, Route::Upload { id, .. }) => chunk(c, req, &tee, home, &o, &name, &prefix, id, true).await,
        (Method::Get, Route::Upload { id, .. }) => match load(home, o.id, &name, id).await {
            Ok(Some(st)) => progress(204, &prefix, &st),
            Ok(None) => oci_error(404, "BLOB_UPLOAD_UNKNOWN", "upload unknown"),
            Err(e) => unavailable(&e),
        },
        (Method::Delete, Route::Upload { id, .. }) => match load(home, o.id, &name, id).await {
            Ok(Some(st)) => {
                tee.abort(home, &st).await;
                empty(204)
            }
            Ok(None) => oci_error(404, "BLOB_UPLOAD_UNKNOWN", "upload unknown"),
            Err(e) => unavailable(&e),
        },
        (Method::Get | Method::Head, Route::Manifest { reference, .. }) => {
            let head = req.method() == Method::Head;
            let Some((d, row)) = o.authz.packages().resolve(&name, reference) else {
                return oci_error(404, "MANIFEST_UNKNOWN", "manifest unknown");
            };
            let row = row.clone();
            let r = blob(c, &tee, o.id, &d, head).await?;
            if r.status_code() != 200 {
                return Ok(r);
            }
            r.headers().set("content-type", &row.media_type)?;
            Ok(r)
        }
        (Method::Put, Route::Manifest { reference, .. }) => {
            put_manifest(c, req, &tee, home, &o, &who, &name, &prefix, reference).await
        }
        (Method::Delete, Route::Manifest { reference, .. }) => {
            let Some(d) = parse_digest(reference) else { return oci_error(400, "UNSUPPORTED", "delete by digest") };
            let op = AuthzOp::DeletePackageManifest { name: name.clone(), digest: d };
            match commit(c, &who, o.id, op).await {
                Ok(()) => empty(202),
                Err(Ok(e)) if e == "NoRecord" => oci_error(404, "MANIFEST_UNKNOWN", "manifest unknown"),
                Err(Ok(e)) => denied(&e),
                Err(Err(e)) => unavailable(&e),
            }
        }
        (Method::Get, Route::Tags { .. }) => {
            let tags: Vec<&str> =
                o.authz.packages().package(&name).map(|p| p.tags.keys().map(Tag::as_str).collect()).unwrap_or_default();
            if tags.is_empty() && o.authz.packages().package(&name).is_none() {
                return oci_error(404, "NAME_UNKNOWN", "repository name not known to registry");
            }
            Ok(Response::from_json(&json!({ "name": format!("{owner_login}/{}", name.as_str()), "tags": tags }))?)
        }
        _ => oci_error(405, "UNSUPPORTED", "the operation is unsupported"),
    }
}

/// A blob's bytes, streamed from the first bucket its record names that has them, or its headers for `HEAD`.
async fn blob(c: &Ctx<'_>, tee: &Tee<'_, R2>, owner: AccountId, d: &Digest, head: bool) -> Result<Response> {
    let rec = match tee.record(owner, d).await {
        Ok(Some(r)) => r,
        Ok(None) => return oci_error(404, "BLOB_UNKNOWN", "blob unknown to registry"),
        Err(e) => return unavailable(&e.0),
    };
    let h = Headers::new();
    h.set("docker-content-digest", &digest_str(d))?;
    h.set("content-type", "application/octet-stream")?;
    h.set("content-length", &rec.bytes.to_string())?;
    h.set("docker-distribution-api-version", "registry/2.0")?;
    if head {
        return Ok(Response::empty()?.with_headers(h));
    }
    for s in &rec.sites {
        let Ok(b) = c.env.bucket(&format!("BUCKET_{}", s.0)) else { continue };
        let Ok(Some(obj)) = b.get(&rec.key).execute().await else { continue };
        if obj.size() != rec.bytes {
            continue;
        }
        let Some(body) = obj.body() else { continue };
        let ResponseBody::Stream(s) = body.response_body()? else { continue };
        return Ok(Response::from_body(ResponseBody::Stream(s))?.with_headers(h));
    }
    unavailable("no bucket answered with the blob")
}

async fn load(
    home: &R2,
    owner: AccountId,
    name: &PackageName,
    id: &str,
) -> std::result::Result<Option<UploadState>, String> {
    use graftyard_git::Bucket as _;
    if id.len() > 64 || !id.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Ok(None);
    }
    let raw = home.get(&oci::upload_key(owner, id)).await.map_err(|e| e.0)?;
    Ok(raw.and_then(|v| serde_json::from_slice::<UploadState>(&v).ok()).filter(|s| s.name == name.as_str()))
}

/// 202 with the upload's `Location` and the bytes it holds as `Range: 0-<end>`, as the spec answers a chunk.
fn progress(status: u16, prefix: &str, st: &UploadState) -> Result<Response> {
    let r = empty(status)?;
    r.headers().set("location", &format!("{prefix}/blobs/uploads/{}", st.id))?;
    r.headers().set("range", &format!("0-{}", st.offset().saturating_sub(1)))?;
    r.headers().set("docker-upload-uuid", &st.id)?;
    Ok(r)
}

fn refused(r: Refused, cap: u64) -> Result<Response> {
    match r {
        Refused::TooLarge(_) => {
            let mb = cap / 1_000_000;
            oci_error(
                413,
                "SIZE_INVALID",
                &format!(
                    "This install takes at most {mb} MB in one request, the limit of its Cloudflare plan's request body; \
                     a layer this size needs the Business or Enterprise plan"
                ),
            )
        }
        Refused::Digest { .. } => oci_error(400, "DIGEST_INVALID", "provided digest did not match uploaded content"),
        Refused::Store(e) => unavailable(&e),
    }
}

/// `POST .../blobs/uploads/`: a new upload, or with `?digest=` one monolithic upload of the body. `?mount=` is answered
/// as a plain new upload (the spec lets a registry decline a mount).
async fn start(
    c: &Ctx<'_>,
    req: &mut Request,
    tee: &Tee<'_, R2>,
    home: &R2,
    o: &Owner,
    name: &PackageName,
    prefix: &str,
) -> Result<Response> {
    let id = crate::artifacts::nonce();
    let sites: Vec<SiteId> = tee.buckets.iter().map(|(s, _, _)| *s).collect();
    let mut st = UploadState::new(o.id, name.as_str(), &id, part_size(c), &sites);
    let digest = query(req, "digest")?;
    if let Some(d) = digest {
        let Some(want) = parse_digest(&d) else { return oci_error(400, "DIGEST_INVALID", "invalid digest") };
        return finish(c, req, tee, home, &mut st, prefix, want).await;
    }
    let a = match tee.append(home, &mut st, futures_util::stream::empty::<Result<Vec<u8>>>(), c.cfg.cap).await? {
        Ok(a) => a,
        Err(r) => return refused(r, c.cfg.cap),
    };
    if let Err(e) = tee.save(home, &mut st, &a).await {
        return unavailable(&e.0);
    }
    progress(202, prefix, &st)
}

/// `PATCH` (a chunk) or `PUT ?digest=` (the last chunk, maybe empty, and the end) of an upload.
#[allow(clippy::too_many_arguments)]
async fn chunk(
    c: &Ctx<'_>,
    req: &mut Request,
    tee: &Tee<'_, R2>,
    home: &R2,
    o: &Owner,
    name: &PackageName,
    prefix: &str,
    id: &str,
    end: bool,
) -> Result<Response> {
    let mut st = match load(home, o.id, name, id).await {
        Ok(Some(st)) => st,
        Ok(None) => return oci_error(404, "BLOB_UPLOAD_UNKNOWN", "upload unknown"),
        Err(e) => return unavailable(&e),
    };
    // A chunk must start where the upload ends (the spec's 416).
    if let Some(range) = req.headers().get("content-range")?
        && let Some(start) = range.split('-').next().and_then(|s| s.trim().parse::<u64>().ok())
        && start != st.offset()
    {
        let r = oci_error(416, "BLOB_UPLOAD_INVALID", "the chunk does not start at the upload's end")?;
        r.headers().set("range", &format!("0-{}", st.offset().saturating_sub(1)))?;
        return Ok(r);
    }
    if end {
        let Some(want) = query(req, "digest")?.and_then(|d| parse_digest(&d)) else {
            return oci_error(400, "DIGEST_INVALID", "the final PUT names no digest");
        };
        return finish(c, req, tee, home, &mut st, prefix, want).await;
    }
    let body = req.stream()?.map_ok(|c| c.to_vec());
    let a = match tee.append(home, &mut st, body, c.cfg.cap).await? {
        Ok(a) => a,
        Err(r) => {
            tee.abort(home, &st).await;
            return refused(r, c.cfg.cap);
        }
    };
    if let Err(e) = tee.save(home, &mut st, &a).await {
        return unavailable(&e.0);
    }
    progress(202, prefix, &st)
}

/// The body as the upload's last bytes, then the digest check and the record: 201 with the blob's `Location`.
async fn finish(
    c: &Ctx<'_>,
    req: &mut Request,
    tee: &Tee<'_, R2>,
    home: &R2,
    st: &mut UploadState,
    prefix: &str,
    want: Digest,
) -> Result<Response> {
    let body = req
        .stream()
        .map(|s| s.map_ok(|c| c.to_vec()).boxed_local())
        .unwrap_or_else(|_| futures_util::stream::empty().boxed_local());
    let a = match tee.append(home, st, body, c.cfg.cap).await? {
        Ok(a) => a,
        Err(r) => {
            tee.abort(home, st).await;
            return refused(r, c.cfg.cap);
        }
    };
    match tee.finish(home, st, a, want).await {
        Ok(BlobRecord { .. }) => {
            let r = empty(201)?;
            r.headers().set("location", &format!("{prefix}/blobs/{}", digest_str(&want)))?;
            r.headers().set("docker-content-digest", &digest_str(&want))?;
            Ok(r)
        }
        Err(r) => refused(r, c.cfg.cap),
    }
}

/// The tee's part size: `PART_BYTES` rounded down to a whole number of SHA-256 blocks, at least R2's 5 MiB minimum.
pub(crate) fn part_size(c: &Ctx<'_>) -> usize {
    (c.cfg.part.max(5 << 20)) / 64 * 64
}

fn query(req: &Request, k: &str) -> Result<Option<String>> {
    Ok(req.url()?.query_pairs().find(|(n, _)| n == k).map(|(_, v)| v.into_owned()))
}

/// `PUT .../manifests/<reference>`: the body is the manifest. Its digest is its SHA-256; a reference that is a digest
/// must be it. Every blob it names must have a record, and its own bytes are stored as a blob; then the row commits,
/// with the tag conditional on the digest the tag named in the fold this request read.
#[allow(clippy::too_many_arguments)]
async fn put_manifest(
    c: &Ctx<'_>,
    req: &mut Request,
    tee: &Tee<'_, R2>,
    home: &R2,
    o: &Owner,
    who: &Principal,
    name: &PackageName,
    prefix: &str,
    reference: &str,
) -> Result<Response> {
    let media_type = req.headers().get("content-type")?.unwrap_or_default();
    let body = req.bytes().await?;
    if body.len() as u64 > pkg::MANIFEST_MAX {
        return oci_error(413, "SIZE_INVALID", "a manifest is at most 4 MiB");
    }
    let mut h = oci::Sha::new();
    h.update(&body);
    let d = h.finish();
    let tag = match parse_digest(reference) {
        Some(r) if r != d => return oci_error(400, "DIGEST_INVALID", "the manifest's digest is not the reference"),
        Some(_) => None,
        None => match Tag::parse(reference) {
            Some(t) => Some(t),
            None => return oci_error(400, "TAG_INVALID", "invalid tag"),
        },
    };
    let Ok(v) = serde_json::from_slice::<Value>(&body) else {
        return oci_error(400, "MANIFEST_INVALID", "the manifest is not JSON");
    };
    let media_type = v["mediaType"].as_str().map(str::to_owned).unwrap_or(media_type);
    let blobs = match manifest_blobs(&v) {
        Some(b) => b,
        None => return oci_error(400, "MANIFEST_INVALID", "the manifest names a malformed descriptor"),
    };
    let index = blobs.manifests;
    for b in &blobs.blobs {
        match tee.record(o.id, b).await {
            Ok(Some(_)) => {}
            Ok(None) => {
                return oci_error(
                    400,
                    "MANIFEST_BLOB_UNKNOWN",
                    &format!("blob unknown to registry: {}", digest_str(b)),
                );
            }
            Err(e) => return unavailable(&e.0),
        }
    }
    for m in &index {
        if o.authz.packages().package(name).and_then(|p| p.manifests.get(m)).is_none() {
            return oci_error(400, "MANIFEST_UNKNOWN", &format!("manifest unknown: {}", digest_str(m)));
        }
    }
    // The manifest's own bytes, as a blob, unless they already are one.
    if !matches!(tee.record(o.id, &d).await, Ok(Some(_))) {
        let sites: Vec<SiteId> = tee.buckets.iter().map(|(s, _, _)| *s).collect();
        let mut st = UploadState::new(o.id, name.as_str(), &crate::artifacts::nonce(), part_size(c), &sites);
        let one = futures_util::stream::once(async { Ok::<_, Error>(body.clone()) });
        let a = match tee.append(home, &mut st, one, c.cfg.cap).await? {
            Ok(a) => a,
            Err(r) => return refused(r, c.cfg.cap),
        };
        if let Err(r) = tee.finish(home, &mut st, a, d).await {
            return refused(r, c.cfg.cap);
        }
    }
    let mut all = blobs.blobs;
    all.extend(index);
    let row = ManifestRow { media_type: media_type.into(), bytes: body.len() as u64, blobs: all, at: crate::now() };
    if !row.fits() {
        return oci_error(400, "MANIFEST_INVALID", "the manifest names too many blobs");
    }
    let expect = tag.as_ref().map(|t| o.authz.packages().package(name).and_then(|p| p.tags.get(t)).copied());
    let op = AuthzOp::PutPackageManifest { name: name.clone(), digest: d, row, tag: tag.clone().zip(expect) };
    match commit(c, who, o.id, op).await {
        Ok(()) => {
            let r = empty(201)?;
            r.headers().set("location", &format!("{prefix}/manifests/{}", digest_str(&d)))?;
            r.headers().set("docker-content-digest", &digest_str(&d))?;
            Ok(r)
        }
        // A tag another push moved since this request read it: the client pushes again against the new digest.
        Err(Ok(e)) if e == "TagMoved" => oci_error(409, "TAG_INVALID", "the tag moved during this push; push again"),
        Err(Ok(e)) if e == "Forbidden" => denied("permission_denied: write access to this package is not granted"),
        Err(Ok(e)) => oci_error(400, "MANIFEST_INVALID", &e),
        Err(Err(e)) => unavailable(&e),
    }
}

/// What a manifest names: an image manifest's config and layers, or an index's manifests.
struct Named {
    blobs: Vec<Digest>,
    manifests: Vec<Digest>,
}

fn manifest_blobs(v: &Value) -> Option<Named> {
    let digest = |d: &Value| parse_digest(d["digest"].as_str()?);
    let mut blobs = Vec::new();
    if let Some(cfg) = v.get("config") {
        blobs.push(digest(cfg)?);
    }
    for l in v["layers"].as_array().into_iter().flatten() {
        // A foreign layer is fetched from its own URLs, never this registry.
        if l["urls"].as_array().is_some_and(|u| !u.is_empty()) {
            continue;
        }
        blobs.push(digest(l)?);
    }
    let mut manifests = Vec::new();
    for m in v["manifests"].as_array().into_iter().flatten() {
        manifests.push(digest(m)?);
    }
    Some(Named { blobs, manifests })
}

/// One registry op on the owner's chain: `Ok(())` committed, `Err(Ok(name))` refused by `decide`, `Err(Err(why))` a
/// commit that did not answer.
async fn commit(
    c: &Ctx<'_>,
    who: &Principal,
    owner: AccountId,
    op: AuthzOp,
) -> std::result::Result<(), std::result::Result<String, String>> {
    let cmd = json!({ "cred": who.credential_shard(), "op": op });
    let done = crate::ident::commit_owner(c, ChainId::Authz(owner), owner, cmd)
        .await
        .map_err(|r| Err(format!("the package write did not commit ({})", r.status)))?;
    match crate::ident::refused(&done) {
        None => Ok(()),
        // F353: the leader could not read the caller's credential shard, a retryable 503.
        Some(e) if e == "NotRead" => Err(Err(format!("the package write was not decided: {done}"))),
        Some(e) => Err(Ok(e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_split_the_owner_the_name_and_the_kind() {
        assert_eq!(route(""), Some(Route::Base));
        assert_eq!(route("/"), Some(Route::Base));
        let d = "sha256:".to_owned() + &"a".repeat(64);
        assert_eq!(
            route(&format!("/acme/web/api/blobs/{d}")),
            Some(Route::Blob { owner: "acme", name: "web/api", digest: &d })
        );
        assert_eq!(route("/acme/app/blobs/uploads/"), Some(Route::Uploads { owner: "acme", name: "app" }));
        assert_eq!(route("/acme/app/blobs/uploads/x1"), Some(Route::Upload { owner: "acme", name: "app", id: "x1" }));
        assert_eq!(
            route("/acme/app/manifests/latest"),
            Some(Route::Manifest { owner: "acme", name: "app", reference: "latest" })
        );
        assert_eq!(route("/acme/a/b/tags/list"), Some(Route::Tags { owner: "acme", name: "a/b" }));
        // A package named like a kind still splits at the last one.
        assert_eq!(
            route("/acme/blobs/manifests/v1"),
            Some(Route::Manifest { owner: "acme", name: "blobs", reference: "v1" })
        );
        assert_eq!(route("/acme/app/other"), None);
        assert_eq!(route("/acme"), None);
    }

    #[test]
    fn the_registry_is_v2_on_the_host_and_on_containers() {
        assert!(ours("cw.example", "cw.example", "/v2/"));
        assert!(ours("cw.example", "containers.cw.example", "/v2/acme/app/tags/list"));
        assert!(ours("cw.example", "cw.example", "/v2"));
        assert!(!ours("cw.example", "cw.example", "/v2x/"));
        assert!(!ours("cw.example", "raw.cw.example", "/v2/"));
        assert!(!ours("cw.example", "evil.example", "/v2/"));
    }

    #[test]
    fn a_manifest_names_its_config_layers_and_an_index_its_manifests() {
        let d = |c: char| format!("sha256:{}", c.to_string().repeat(64));
        let v = json!({ "schemaVersion": 2, "config": { "digest": d('a') },
            "layers": [{ "digest": d('b') }, { "digest": d('c'), "urls": ["https://example/x"] }] });
        let n = manifest_blobs(&v).unwrap();
        assert_eq!(n.blobs.iter().map(digest_str).collect::<Vec<_>>(), [d('a'), d('b')]);
        let i = json!({ "manifests": [{ "digest": d('e') }] });
        assert_eq!(manifest_blobs(&i).unwrap().manifests.iter().map(digest_str).collect::<Vec<_>>(), [d('e')]);
        assert!(manifest_blobs(&json!({ "layers": [{ "digest": "md5:x" }] })).is_none());
    }
}
