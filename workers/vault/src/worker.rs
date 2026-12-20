//! The Workers host for `pass`: the install's edge over HTTPS (`GRAFTYARD_URL`) with the export token
//! (`EXPORT_TOKEN`, a secret `graftyard vault init` writes), and the `VAULT` bucket.
//!
//! - **Copies stream.** A pack or snapshot object goes into a multipart upload in `PART_BYTES` parts as it arrives,
//!   checked as it goes (`crate::copy`), and the upload completes only once the check passed; a failed check aborts
//!   it, so a bad copy never becomes an object the lock would keep, and no object is held whole. A copy still going
//!   when the invocation's `PASS_BUDGET_MS` runs out stops at a part boundary, and the next pass resumes it by its
//!   upload id (F242).
//! - **Create-only.** Every put but the state's carries `If-None-Match: *` and the object's SHA-256 as `sha256`
//!   metadata, and a copy first HEADs its key, so a pass never overwrites what an earlier one stored. R2 checks a lock
//!   rule before the precondition, so a repeated put under a lock fails with `ObjectLockedByBucketPolicy` rather than
//!   412 (https://developers.cloudflare.com/r2/buckets/bucket-locks/, Notes); `put_once` and a failed upload's
//!   completion judge the key by HEAD instead (`taken`): the same object moves on, another one fails. The state is
//!   written on its etag.
//! - **Triggers.** Two crons fire every minute, each its own invocation with its own CPU limit, and `controller.cron`
//!   says which (`decisions/DECISIONS.md`, "`vault-copy-cron`"). `PULL_CRON` runs feed passes for up to
//!   `POLL_FOR_MS`, one every `POLL_EVERY_MS` while the last found nothing left, back to back while it did and the
//!   invocation's `PASS_BUDGET_MS` lasts, and none that could not end by `INVOCATION_MS` (`next_pass`); it holds
//!   `state/vault`'s lease from its first pass to its last. `COPY_CRON` runs one copy pass of `COPY_BUDGET_MS` under
//!   `state/copy`'s lease. An invocation that finds another's live lease on its state ends at once and writes nothing,
//!   its status included (`decisions/DECISIONS.md`, "`vault-lease`"). Each pass logs one line (`Report::line`,
//!   `Report::copy_line`), with its time by step, as an error when the feed lags past `LAG_ALARM_MS` or a copy was
//!   missed. Any other cron is logged and does nothing.
//! - **Status.** Each feed invocation ends by writing what it saw to the unlocked `STATUS_KEY`, and each copy invocation
//!   to `COPY_STATUS_KEY` (`graftyard_release::status::VaultStatus`); `GET /status` with
//!   `Authorization: Bearer <STATUS_TOKEN>` answers the two merged (`status::merged`), so the install's `graft-ops`
//!   pages on either through the install's pager (`decisions/DECISIONS.md`, "`status-pull`"). It is the only route;
//!   every other request, and one without the token, is a 404.

use futures_util::StreamExt;
use graftyard_types::{ChainId, Digest, Index, NetworkId, Timestamp};
use worker::*;

use crate::{Chunks, Got, Held, Host, PART_BYTES};
use graftyard_git::pack::PackId;
use graftyard_release::status::{self, VaultStatus};

/// The most `get` sets aside for a body before its bytes arrive: two batches pages (`export::BATCHES_PAGE_BYTES`).
const MAX_BODY: usize = 32 << 20;

/// Every export request names this agent: the front refuses a request with none (`tests/m5/bf49/pull.py`).
const AGENT: &str = "graftyard-vault";

struct Live {
    bucket: Bucket,
    base: String,
    token: String,
    /// A test-faults vault's `PURGE_WINDOW_MS` and `PURGE_BRAKE` vars (`Host::purge_window`, `Host::brake_limit`):
    /// `tests/vaultbed` waits out a purge in seconds and trips the brake with two. Never read by a product vault.
    purge_window: Option<u64>,
    brake: Option<usize>,
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

impl Live {
    fn load(env: &Env) -> std::result::Result<Live, String> {
        let base = env.var("GRAFTYARD_URL").map_err(|_| "GRAFTYARD_URL is not set")?.to_string();
        let token = env.secret("EXPORT_TOKEN").map_err(|_| "EXPORT_TOKEN is not set")?.to_string();
        let bucket = env.bucket("VAULT").map_err(|_| "no VAULT bucket bound")?;
        let var = |k: &str| cfg!(feature = "test-faults").then(|| env.var(k).ok()?.to_string().parse().ok()).flatten();
        let (purge_window, brake) = (var("PURGE_WINDOW_MS"), var("PURGE_BRAKE").map(|n: u64| n as usize));
        Ok(Live { bucket, base: base.trim_end_matches('/').to_string(), token, purge_window, brake })
    }

    async fn fetch(&self, path: &str) -> std::result::Result<Response, String> {
        let h = Headers::new();
        h.set("authorization", &format!("Bearer {}", self.token)).map_err(err)?;
        h.set("user-agent", AGENT).map_err(err)?;
        let mut init = RequestInit::new();
        init.with_headers(h);
        let url = format!("{}{}/{path}", self.base, graftyard_git::export::EXPORT_PREFIX);
        let req = Request::new_with_init(&url, &init).map_err(err)?;
        Fetch::Request(req).send().await.map_err(|e| format!("GET {path}: {e}"))
    }

    async fn held(&self, key: &str) -> std::result::Result<Option<Held>, String> {
        let Some(o) = self.bucket.head(key).await.map_err(err)? else { return Ok(None) };
        Ok(Some(Held { size: o.size(), sha256: o.custom_metadata().map_err(err)?.remove("sha256") }))
    }

    fn upload(&self, key: &str, upload: &str) -> std::result::Result<MultipartUpload, String> {
        self.bucket.resume_multipart_upload(key, upload).map_err(err)
    }
}

/// A copy's read as it streams.
pub(crate) struct Body(ByteStream);

impl Chunks for Body {
    async fn next(&mut self) -> Option<std::result::Result<Vec<u8>, String>> {
        self.0.next().await.map(|c| c.map_err(err))
    }
}

impl Host for Live {
    fn now(&self) -> Timestamp {
        Timestamp(Date::now().as_millis())
    }

    async fn get(&self, path: &str) -> std::result::Result<Got, String> {
        let mut r = self.fetch(path).await?;
        if r.status_code() == 410 && r.text().await.map_err(err)?.contains(graftyard_git::export::INLINE_GONE) {
            return Ok(Got::InlineGone);
        }
        if r.status_code() != 200 {
            return Ok(Got::Status(r.status_code()));
        }
        let more = r.headers().get("link").map_err(err)?.is_some_and(|l| l.contains("rel=\"next\""));
        // F344: the body in a buffer of its declared length. `Response::bytes` grows one by doubling, which held up to
        // three times a 17 MB feed page while it copied, and vault6's vault ran out of memory there.
        let len = r.headers().get("content-length").map_err(err)?.and_then(|l| l.parse::<usize>().ok());
        let mut body = Vec::with_capacity(len.unwrap_or(0).min(MAX_BODY));
        let mut s = r.stream().map_err(err)?;
        while let Some(chunk) = s.next().await {
            body.extend_from_slice(&chunk.map_err(err)?);
        }
        Ok(Got::Ok { body, more })
    }

    type Body = Body;

    async fn open(&self, path: &str) -> std::result::Result<std::result::Result<Body, u16>, String> {
        let mut r = self.fetch(path).await?;
        if r.status_code() != 200 {
            return Ok(Err(r.status_code()));
        }
        Ok(Ok(Body(r.stream().map_err(err)?)))
    }

    fn part_bytes(&self) -> usize {
        PART_BYTES
    }

    fn purge_window(&self) -> Option<u64> {
        self.purge_window
    }

    fn brake_limit(&self) -> Option<usize> {
        self.brake
    }

    async fn up_start(&self, key: &str, sha256: Option<&Digest>) -> std::result::Result<String, String> {
        let mut c = self.bucket.create_multipart_upload(key);
        if let Some(d) = sha256 {
            c = c.custom_metadata(
                [("sha256".to_string(), d.hex())].into_iter().collect::<std::collections::HashMap<_, _>>(),
            );
        }
        Ok(c.execute().await.map_err(err)?.upload_id().await)
    }

    async fn up_part(&self, key: &str, upload: &str, n: u16, body: Vec<u8>) -> std::result::Result<String, String> {
        Ok(self.upload(key, upload)?.upload_part(n, body).await.map_err(err)?.etag())
    }

    async fn up_complete(&self, key: &str, upload: &str, parts: &[(u16, String)]) -> std::result::Result<(), String> {
        let parts = parts.iter().map(|(n, e)| UploadedPart::new(*n, e.clone()));
        self.upload(key, upload)?.complete(parts).await.map_err(err)?;
        Ok(())
    }

    async fn up_abort(&self, key: &str, upload: &str) {
        if let Ok(u) = self.upload(key, upload) {
            let _ = u.abort().await;
        }
    }

    async fn pack_status(&self, network: NetworkId, id: PackId) -> std::result::Result<u16, String> {
        // The body is never read: only the status says whether the install still serves the pack.
        Ok(self.fetch(&format!("packs/{id}?network={}", network.0.0)).await?.status_code())
    }

    async fn inline_status(&self, chain: ChainId, index: Index) -> std::result::Result<(u16, bool), String> {
        let mut r = self.fetch(&format!("chains/{chain}/entries?from={}&limit=1", index.0)).await?;
        let status = r.status_code();
        let gc = status == 410 && r.text().await.map_err(err)?.contains(graftyard_git::export::INLINE_GONE);
        Ok((status, gc))
    }

    async fn read(&self, key: &str) -> std::result::Result<Option<Vec<u8>>, String> {
        let Some(o) = self.bucket.get(key).execute().await.map_err(err)? else { return Ok(None) };
        match o.body() {
            Some(b) => Ok(Some(b.bytes().await.map_err(err)?)),
            None => Ok(Some(Vec::new())),
        }
    }

    async fn read_dated(&self, key: &str) -> std::result::Result<Option<(Vec<u8>, Timestamp)>, String> {
        let Some(o) = self.bucket.get(key).execute().await.map_err(err)? else { return Ok(None) };
        let at = Timestamp(o.uploaded().as_millis());
        match o.body() {
            Some(b) => Ok(Some((b.bytes().await.map_err(err)?, at))),
            None => Ok(Some((Vec::new(), at))),
        }
    }

    async fn put_create(&self, key: &str, body: Vec<u8>, sha256: &Digest) -> std::result::Result<bool, String> {
        let meta: std::collections::HashMap<String, String> =
            [("sha256".to_string(), sha256.hex())].into_iter().collect();
        let put = self
            .bucket
            .put(key, body)
            .custom_metadata(meta)
            .only_if(Conditional { etag_does_not_match: Some("*".into()), ..Default::default() })
            .execute()
            .await
            .map_err(err)?;
        Ok(put.is_some())
    }

    async fn head(&self, key: &str) -> std::result::Result<Option<Held>, String> {
        self.held(key).await
    }

    async fn state(&self, key: &str) -> std::result::Result<Option<(Vec<u8>, String)>, String> {
        let Some(o) = self.bucket.get(key).execute().await.map_err(err)? else { return Ok(None) };
        let etag = o.etag();
        let body = match o.body() {
            Some(b) => b.bytes().await.map_err(err)?,
            None => Vec::new(),
        };
        Ok(Some((body, etag)))
    }

    async fn put_state(
        &self,
        key: &str,
        body: &[u8],
        etag: Option<&str>,
    ) -> std::result::Result<Option<String>, String> {
        let cond = match etag {
            Some(e) => Conditional { etag_matches: Some(e.into()), ..Default::default() },
            None => Conditional { etag_does_not_match: Some("*".into()), ..Default::default() },
        };
        let put = self.bucket.put(key, body.to_vec()).only_if(cond).execute().await.map_err(err)?;
        Ok(put.map(|o| o.etag()))
    }

    async fn list(&self, prefix: &str) -> std::result::Result<Vec<String>, String> {
        let mut out = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let mut l = self.bucket.list().prefix(prefix);
            if let Some(c) = cursor.take() {
                l = l.cursor(c);
            }
            let page = l.execute().await.map_err(err)?;
            out.extend(page.objects().iter().map(|o| o.key()));
            match page.cursor().filter(|_| page.truncated()) {
                Some(c) => cursor = Some(c),
                None => return Ok(out),
            }
        }
    }

    async fn list_first(&self, prefix: &str, n: usize) -> std::result::Result<Vec<String>, String> {
        let mut out = Vec::new();
        let mut cursor: Option<String> = None;
        while out.len() < n {
            let mut l = self.bucket.list().prefix(prefix).limit((n - out.len()).min(1_000) as u32);
            if let Some(c) = cursor.take() {
                l = l.cursor(c);
            }
            let page = l.execute().await.map_err(err)?;
            out.extend(page.objects().iter().map(|o| o.key()));
            match page.cursor().filter(|_| page.truncated()) {
                Some(c) => cursor = Some(c),
                None => break,
            }
        }
        out.truncate(n);
        Ok(out)
    }

    async fn delete(&self, key: &str) -> std::result::Result<bool, String> {
        // A lock rule refuses the delete; the binding reports it as an error, which the next day's pass retries.
        Ok(self.bucket.delete(key).await.is_ok())
    }
}

fn wasm_mb() -> usize {
    (core::arch::wasm32::memory_size::<0>() * 65_536) >> 20
}

/// Runs the invocation's passes and answers what the last one saw, for `STATUS_KEY`, or `None` when another
/// invocation held the state's lease, whose own status stands.
async fn passes(live: &Live) -> Option<VaultStatus> {
    let start = Date::now().as_millis();
    // The invocation's lease holder: its start time and a random part, so two invocations never share one.
    let holder = start ^ ((worker::js_sys::Math::random() * 4_294_967_296.0) as u64) << 32;
    let mut hold = crate::Hold { holder, start: Timestamp(start), longest: 0 };
    // One budget for the invocation's copies, since the cron's CPU limit is the invocation's (F242).
    let deadline = Timestamp(start + crate::PASS_BUDGET_MS);
    let mut seen = VaultStatus::default();
    loop {
        let began = Date::now().as_millis();
        match crate::pass_until(live, &hold, deadline).await {
            Ok((r, st)) => {
                // F344: the isolate's wasm memory, which only grows, so the line shows the pass's high-water mark.
                let line = format!("{} wasm_mb={}", r.line(&st), wasm_mb());
                if r.lag_ms.is_some_and(|l| l > crate::LAG_ALARM_MS)
                    || st.missed > 0
                    || st.undecoded > 0
                    || r.no_snapshot > 0
                    || st.brake.is_some()
                    || r.stuck > 0
                {
                    console_error!("{line}");
                } else {
                    console_log!("{line}");
                }
                (seen.lag_ms, seen.missed, seen.undecoded) = (r.lag_ms, st.missed, st.undecoded);
                seen.purges = Some(status::VaultPurges {
                    pending: r.purges as u64,
                    held: st.purge_held,
                    stuck: r.stuck as u64,
                    unverified: st.purge_unverified,
                    brake: st.brake.map(|b| b.purges),
                    compact_behind_ms: st.compact_behind_ms,
                });
                if r.feed_left {
                    seen.behind_ms = seen.behind_ms.max(r.lag_ms);
                }
                if r.leased {
                    return None;
                }
                if r.lost {
                    return Some(seen);
                }
                // The next pass when the pass named one (`crate::next_pass`): it kept the lease for it.
                hold.longest = hold.longest.max(Date::now().as_millis().saturating_sub(began));
                let Some(at) = r.next else { return Some(seen) };
                let wait = at.0.saturating_sub(Date::now().as_millis());
                if wait > 0 {
                    Delay::from(std::time::Duration::from_millis(wait)).await;
                }
            }
            Err(e) => {
                console_error!("vault pass failed: {e}");
                seen.error = Some(e);
                return Some(seen);
            }
        }
    }
}

/// One copy invocation's pass (`crate::copies_until`), and what it saw for `COPY_STATUS_KEY`, or `None` when another
/// invocation held `state/copy`'s lease.
async fn copy_pass(live: &Live) -> Option<VaultStatus> {
    let start = Date::now().as_millis();
    let holder = start ^ ((worker::js_sys::Math::random() * 4_294_967_296.0) as u64) << 32;
    let hold = crate::Hold { holder, start: Timestamp(start), longest: u64::MAX };
    let mut seen = VaultStatus::default();
    match crate::copies_until(live, &hold, Timestamp(start + crate::COPY_BUDGET_MS)).await {
        Ok((r, cs)) => {
            let line = format!("{} wasm_mb={}", r.copy_line(&cs), wasm_mb());
            if r.missed > 0 {
                console_error!("{line}")
            } else {
                console_log!("{line}")
            }
            if r.leased {
                return None;
            }
        }
        Err(e) => {
            console_error!("vault copy pass failed: {e}");
            seen.error = Some(e);
        }
    }
    Some(seen)
}

#[event(scheduled)]
async fn scheduled(event: ScheduledEvent, env: Env, _ctx: ScheduleContext) {
    let live = match Live::load(&env) {
        Ok(l) => l,
        Err(e) => return console_error!("vault: {e}"),
    };
    let cron = event.cron();
    let (seen, key) = match cron.as_str() {
        crate::PULL_CRON => (passes(&live).await, crate::STATUS_KEY),
        crate::COPY_CRON => (copy_pass(&live).await, crate::COPY_STATUS_KEY),
        other => return console_error!("vault: cron {other:?} is neither the feed's nor the copies'"),
    };
    let Some(mut seen) = seen else { return };
    seen.at = Date::now().as_millis();
    let body = serde_json::to_vec(&seen).unwrap_or_default();
    if let Err(e) = live.bucket.put(key, body).execute().await {
        console_error!("vault: {key} not written: {e}");
    }
}

/// A status object as stored, or `None` when there is none or it does not decode.
async fn read_status(bucket: &Bucket, key: &str) -> Result<Option<VaultStatus>> {
    let Some(o) = bucket.get(key).execute().await? else { return Ok(None) };
    let body = match o.body() {
        Some(b) => b.bytes().await?,
        None => Vec::new(),
    };
    Ok(serde_json::from_slice(&body).ok())
}

/// `GET /status` with the status token: the last feed invocation's `VaultStatus` with the last copy invocation's merged
/// in (`status::merged`). Anything else is a 404, so the
/// route says nothing to a caller without the token.
#[event(fetch)]
async fn fetch(req: Request, env: Env, _ctx: Context) -> Result<Response> {
    let want = env.secret("STATUS_TOKEN").map(|s| s.to_string()).unwrap_or_default();
    let auth = req.headers().get(status::AUTHORIZATION)?;
    if req.method() != Method::Get || req.path() != "/status" || !status::token_ok(&want, auth.as_deref()) {
        return Response::error("Not Found", 404);
    }
    let bucket = env.bucket("VAULT")?;
    let Some(feed) = read_status(&bucket, crate::STATUS_KEY).await? else {
        return Response::error("no status yet", 503);
    };
    let copy = read_status(&bucket, crate::COPY_STATUS_KEY).await?;
    let mut r = Response::from_bytes(serde_json::to_vec(&status::merged(feed, copy))?)?;
    r.headers_mut().set("content-type", "application/json")?;
    Ok(r)
}
