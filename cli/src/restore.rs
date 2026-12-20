//! `graftyard restore plan` (`design/DESIGN.md`, "Install operations", Whole-install restore, steps 1 to 3;
//! `decisions/DECISIONS.md`, "`restore-new-install`"): reads the vault bucket as the vault Worker wrote it and reports,
//! for a named cutoff, each chain's index at the cutoff, where its rows start, the packs they need, and the chains
//! that cannot be restored to it. The restore genesis itself is `graftyard genesis --restore-from --cutoff`.
//!
//! The bucket is read over R2's S3 API with a read-only token for the vault bucket, signed as the lifeboat signs its
//! feed reads (`graftyard_lifeboat::feed::S3`), or from a local copy of it (`--dir`), such as one `rclone sync` made.
//! The credentials come from the environment, never from the command line: `VAULT_S3_URL`, `VAULT_S3_KEY_ID`, and
//! `VAULT_S3_SECRET`.
//!
//! `restore apply` copies the packs the restored rows name into the new install's site buckets (step 3,
//! `decisions/DECISIONS.md`, "`restore-packs`") over the same API with a token that writes them: `SITE_S3_URL`,
//! `SITE_S3_KEY_ID`, and `SITE_S3_SECRET`. The CLI reads each pack from the vault, checks its bytes against the row's
//! `PackRef` checksum, and puts it create-only into every site bucket, then the `Committed` marker into each bucket
//! that took it. A chain with a pack that is missing, does not match, or did not reach two regions is held read-only by
//! the manifest and listed in the report.
//!
//! A repository chain whose rows start from a snapshot (`decisions/DECISIONS.md`, "`restore-snapshot`"), because rows
//! below it are stripped (F230) and cannot be replayed, restores from that snapshot when the vault holds every row from
//! entry 1 to it: the manifest signs the chain's base (`base`), read from those rows, and `restore apply` copies the
//! snapshot objects into the site buckets before any row, as it copies packs. A chain the vault holds no entry 1 for is
//! refused: its record and config are in no row it holds (F303).
//!
//! Step 4 (`decisions/DECISIONS.md`, "`restore-reapply`"): `restore apply` reads every row the vault holds past the
//! cutoff on the `Tokens`, `Authz`, `Identity` and `Names` chains and turns what they revoked into the operator commands
//! that commit it again (`reapply`): a token, `jti` or SSH key revocation, an org member's removal or an admin's
//! demotion, a grant's or team member's removal, an uninstall, an App's or OAuth app's keys and secrets, an account's
//! suspension or sign-out everywhere, and a password change (LR-3). It rotates the installation-token signing key on
//! `tokens:0`: a new key one `kid` above the restored ones, whose `MintWrapKey` text it writes to `--mint-key` (mode
//! 0600) and reads again on a rerun, and every older `kid` retired at the cutoff. The customer signs each chain's
//! commands in the manifest, and the edge commits them after the chain's rows.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use graftyard_git::store::{Copies, PutOutcome, durable_sites, marker_meta};
use graftyard_git::{Marker, R2Key};
use graftyard_lifeboat::feed::{S3, Signed, listed};
use graftyard_types::{Region, SiteId, Timestamp};
use graftyard_vault::restore::{PackNeed, Plan, plan};
use graftyard_vault::{STATE_KEY, VaultState};
use serde_json::{Value, json};

use graftyard_git::repo::RepoEvent;
use graftyard_identity::email::EmailEvent;
use graftyard_identity::email::Secret;
use graftyard_identity::factors::FactorEvent;
use graftyard_identity::gpg::GpgEvent;
use graftyard_identity::stateless::SigningSecret;
use graftyard_identity::{
    AccountRow, AppId, AppRecord, AuthzCmd, AuthzEvent, AuthzOp, ClientId, CredentialEvent, Ed25519Public, IdentityCmd,
    IdentityEvent, IdentityOp, Kid, NamesCmd, NamesEvent, NamesOp, OAuthAppRecord, OrgRole, RestoreRemove,
    SessionEvent, SsoEvent, TeamEvent, TokensCmd, TokensEvent, TokensOp, UserId,
};
use graftyard_raft::{EntryBody, LogEntry};
use graftyard_release::InstallId;
use graftyard_release::accept_genesis;
use graftyard_release::restore::{Base, Pages, RestoreManifest, reapply_digest};
use graftyard_types::{AccountId, ChainId, Digest, Index, RepoId};
use graftyard_types::{CredentialShard, TokenShard};
use sha2::{Digest as _, Sha256};

use crate::config::{InstallToml, Res, hex, now, read_private_key};

/// The edge's restore route (`workers/edge/src/restore.rs`).
pub const RESTORE_PATH: &str = "/api/graftyard/v1/release/restore";
/// How many chains `restore apply` posts at a time. Each call waits out its chain's election, about 12 s hosted, so
/// one at a time would take about 11 h for M7-WP7's 3,407 chains; 32 took them at about 180 a minute
/// (`tests/m7/results/m7-wp7-restore.md`), well under the edge's per-isolate subrequest and connection limits.
const RESTORE_AT_ONCE: usize = 32;
/// How long one restore call may take before it counts as failed: the edge's feed (60 s) and election (about 20 s)
/// with room to spare.
const RESTORE_CALL_FOR: std::time::Duration = std::time::Duration::from_secs(180);
/// How long one S3 call to the vault or a site bucket may take, a pack's body included: without it, one GET of graft-m7t's
/// `restore plan` hung for good on a connection R2 never answered (`tests/m7/results/m7-wp7-restore-time.md`).
const S3_CALL_FOR: std::time::Duration = std::time::Duration::from_secs(300);
/// How many times a vault read is sent before it fails the command.
const S3_TRIES: usize = 3;
/// How long `restore apply` sends a snapshot chain's call again while its voters answer `installing`
/// (`decisions/DECISIONS.md`, "`restore-snapshot`"), and how long it waits between calls [guess: a repository's two
/// tiers load at a few MB a second, `workers/site/src/load.rs`'s batches].
const INSTALL_FOR: std::time::Duration = std::time::Duration::from_secs(600);
const INSTALL_EVERY: std::time::Duration = std::time::Duration::from_secs(3);
/// The most row bytes `restore apply` posts in one call (`decisions/DECISIONS.md`, "`restore-pages`"): a chain with more
/// goes in pages. Hex doubles them on the wire, and the edge holds the body, its text and the rows at once, so a page
/// stays well inside an isolate's 128 MB and the zone's 100 MB request body [inference from `research/cloudflare.md`].
pub const PAGE_BYTES: usize = 4 << 20;

/// The prefixes the planner reads: the feed objects, entry pages and their stripped copies hold the rows; only the
/// snapshot keys are needed.
const READ: [&str; 3] = ["feed/", "entries/", graftyard_vault::STRIPPED];
const KEYS_ONLY: &str = "snapshot/";
const LIST_MAX: usize = 1000;

/// Where the vault bucket is read from.
pub enum Source {
    S3(S3),
    Dir(PathBuf),
}

impl Source {
    /// The S3 source from `VAULT_S3_URL`, `VAULT_S3_KEY_ID`, and `VAULT_S3_SECRET`.
    pub fn s3_from_env(bucket: &str) -> Res<Source> {
        let v = |k: &str| std::env::var(k).map_err(|_| format!("{k} is not set: the vault bucket's read token"));
        Ok(Source::S3(S3 {
            endpoint: v("VAULT_S3_URL")?,
            bucket: bucket.into(),
            key_id: v("VAULT_S3_KEY_ID")?,
            secret: v("VAULT_S3_SECRET")?,
            region: "auto".into(),
        }))
    }

    fn list(&self, prefix: &str) -> Res<Vec<String>> {
        match self {
            Source::Dir(d) => {
                let mut out = Vec::new();
                walk(d, d, &mut out)?;
                out.retain(|k| k.starts_with(prefix));
                out.sort();
                Ok(out)
            }
            Source::S3(s3) => {
                let mut out: Vec<String> = Vec::new();
                loop {
                    let max = LIST_MAX.to_string();
                    let mut q = vec![("list-type", "2"), ("prefix", prefix), ("max-keys", max.as_str())];
                    if let Some(after) = out.last() {
                        q.push(("start-after", after.as_str()));
                    }
                    let (keys, more) = listed(&String::from_utf8_lossy(&call(s3, None, &q)?.ok_or("no bucket")?));
                    let done = !more || keys.is_empty();
                    out.extend(keys);
                    if done {
                        return Ok(out);
                    }
                }
            }
        }
    }

    fn get(&self, key: &str) -> Res<Option<Vec<u8>>> {
        match self {
            Source::Dir(d) => match fs::read(d.join(key)) {
                Ok(b) => Ok(Some(b)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(format!("{key}: {e}")),
            },
            Source::S3(s3) => call(s3, Some(key), &[]),
        }
    }
}

/// Every file under `dir`, as a key relative to `root`.
fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) -> Res<()> {
    for e in fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let p = e.map_err(|e| e.to_string())?.path();
        if p.is_dir() {
            walk(root, &p, out)?;
        } else if let Ok(k) = p.strip_prefix(root) {
            out.push(k.to_string_lossy().into_owned());
        }
    }
    Ok(())
}

/// A signed GET; `None` for a 404. A GET that fails in transport or times out (`S3_CALL_FOR`) is sent again, freshly
/// signed, up to `S3_TRIES` times: it reads, so a retry changes nothing.
fn call(s3: &S3, key: Option<&str>, query: &[(&str, &str)]) -> Res<Option<Vec<u8>>> {
    let what = key.unwrap_or("the bucket list");
    let mut tries = 0;
    loop {
        tries += 1;
        let signed = s3.get(key, query, now().0);
        let mut req = ureq::get(&signed.url).timeout(S3_CALL_FOR);
        for (k, v) in &signed.headers {
            req = req.set(k, v);
        }
        let err = match req.call() {
            Ok(r) => {
                let mut b = Vec::new();
                match std::io::Read::read_to_end(&mut r.into_reader(), &mut b) {
                    Ok(_) => return Ok(Some(b)),
                    Err(e) => e.to_string(),
                }
            }
            Err(ureq::Error::Status(404, _)) => return Ok(None),
            Err(e @ ureq::Error::Status(..)) => return Err(format!("{what}: {e}")),
            Err(e) => e.to_string(),
        };
        if tries == S3_TRIES {
            return Err(format!("{what}: {err} ({tries} tries)"));
        }
    }
}

/// A cutoff as ms since the epoch, or an RFC 3339 UTC time such as `2026-12-03T09:00:00Z`.
pub fn parse_cutoff(s: &str) -> Res<Timestamp> {
    if let Ok(ms) = s.parse::<u64>() {
        return Ok(Timestamp(ms));
    }
    let n = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let shape = s.len() >= 20 && s.ends_with('Z') && s.get(10..11) == Some("T");
    let parts = (n(0..4), n(5..7), n(8..10), n(11..13), n(14..16), n(17..19));
    let (Some(y), Some(m), Some(d), Some(hh), Some(mm), Some(ss)) = parts else {
        return Err(format!("cutoff {s:?}: ms since the epoch or YYYY-MM-DDTHH:MM:SSZ"));
    };
    if !shape || !(1..=12).contains(&m) || !(1..=31).contains(&d) || hh > 23 || mm > 59 || ss > 59 {
        return Err(format!("cutoff {s:?}: ms since the epoch or YYYY-MM-DDTHH:MM:SSZ"));
    }
    let (y, m) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let days = 365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + d - 719_469;
    let secs = u64::try_from(days * 86_400 + hh * 3600 + mm * 60 + ss).map_err(|_| format!("cutoff {s:?}"))?;
    Ok(Timestamp(secs * 1000))
}

/// Reads what the planner needs from the vault bucket and plans the restore to `cutoff`.
pub fn read_plan(src: &Source, cutoff: Timestamp) -> Res<(Plan, usize)> {
    let mut objects = BTreeMap::new();
    for prefix in READ {
        for k in src.list(prefix)? {
            let body = src.get(&k)?.ok_or_else(|| format!("{k}: listed, then not found"))?;
            objects.insert(k, body);
        }
    }
    for k in src.list(KEYS_ONLY)? {
        objects.insert(k, Vec::new());
    }
    let state = match src.get(STATE_KEY)? {
        Some(b) => VaultState::decode(&b)?,
        None => return Err(format!("the bucket has no {STATE_KEY}: is it a vault bucket?")),
    };
    let mut p = plan(&objects, &state.networks, cutoff)?;
    // A chain's entry 1 is its bootstrap config, whose `at` is its placement record's, not the chain's creation: a
    // repository created after the cutoff under an owner placed before it shows entry 1 at or before the cutoff. Its
    // `RepoOwner` row is past the cutoff, so the restored `Names` rows name no owner for it: it did not exist then.
    let owned = owners(&p);
    p.chains.retain(|c, _| match c {
        ChainId::Repo(r) | ChainId::RepoMeta(r) => owned.contains_key(r),
        ChainId::Network(n) => owned.contains_key(&n.root()),
        _ => true,
    });
    Ok((p, objects.len()))
}

/// The report `restore plan` writes: every chain's index at the cutoff and what it needs, and the chains that cannot
/// be restored to it.
pub fn report(p: &Plan, cutoff: Timestamp) -> Value {
    let chains: serde_json::Map<String, Value> = p
        .chains
        .iter()
        .map(|(c, cp)| {
            let snapshot: Vec<String> = cp.snapshot.iter().map(ToString::to_string).collect();
            let packs: Vec<Value> = cp
                .packs
                .iter()
                .map(|n| json!({ "network": n.network.0.0, "id": n.id.to_string(), "bytes": n.bytes, "sha256": n.checksum.hex() }))
                .collect();
            let rolled: Vec<String> = cp.rolled.iter().map(ToString::to_string).collect();
            let v = json!({
                "index": cp.index().0,
                "first": cp.first.0,
                "rows": cp.rows.len(),
                "snapshot": snapshot,
                "packs": packs,
                "rolled": rolled,
                "stuck": cp.stuck,
            });
            (c.to_string(), v)
        })
        .collect();
    let stuck: Vec<&String> = chains.iter().filter(|(_, v)| !v["stuck"].is_null()).map(|(k, _)| k).collect();
    json!({
        "cutoff": cutoff.0,
        "newest": p.newest.map(|t| t.0),
        // The restore's point: the newest row it takes. The RPO is the time from here to the loss.
        "behind_cutoff_ms": p.newest.map(|t| cutoff.0.saturating_sub(t.0)),
        "chains": chains,
        "stuck": stuck,
        // F406: the purged accounts whose own chains the restore leaves out.
        "purged": p.purged.iter().map(|a| a.0.0).collect::<Vec<_>>(),
    })
}

/// `graftyard restore plan`: writes the report to `out` and prints its summary. Fails when any chain is stuck, after
/// writing the report, so the operator sees which.
pub fn plan_cmd(src: &Source, cutoff: Timestamp, out: &Path) -> Res<()> {
    let (p, read) = read_plan(src, cutoff)?;
    let r = report(&p, cutoff);
    fs::write(out, serde_json::to_vec_pretty(&r).expect("json")).map_err(|e| format!("{}: {e}", out.display()))?;
    let packs: usize = p.chains.values().map(|c| c.packs.len()).sum();
    let rows: usize = p.chains.values().map(|c| c.rows.len()).sum();
    println!(
        "read {read} objects; {} chains to cutoff {} ms: {rows} rows, {packs} packs; newest row at {:?}; wrote {}",
        p.chains.len(),
        cutoff.0,
        p.newest.map(|t| t.0),
        out.display()
    );
    let stuck = r["stuck"].as_array().map_or(0, Vec::len);
    if stuck > 0 {
        return Err(format!("{stuck} chains cannot be restored to the cutoff; {} lists them", out.display()));
    }
    Ok(())
}

/// The order chains are restored in: `Names` first, whose `RepoOwner` rows name each repository's owner, then every
/// chain but `Identity` and the repositories, then those: the repositories' members check their owner
/// (`design/DESIGN.md`, Shape, `bootstrap`), and an `Identity` chain's re-applied `RemoveCredential` is refused while
/// the credential's `Tokens` row is live, so it follows that row's re-applied revocation.
fn restore_order(c: &ChainId) -> u8 {
    match c {
        ChainId::Names(_) => 0,
        ChainId::Repo(_) | ChainId::RepoMeta(_) | ChainId::Network(_) | ChainId::Identity(_) => 2,
        _ => 1,
    }
}

/// Each owner's last placement record in the plan's `Names` rows, in row order.
pub fn placements(p: &Plan) -> BTreeMap<AccountId, graftyard_types::PlacementRecord> {
    let mut out = BTreeMap::new();
    for (c, cp) in &p.chains {
        if !matches!(c, ChainId::Names(_)) {
            continue;
        }
        for row in &cp.rows {
            let Ok(e) = graftyard_raft::codec::from_bytes::<LogEntry<NamesEvent>>(row) else { continue };
            let EntryBody::Events(evs) = e.body else { continue };
            for ev in evs {
                if let NamesEvent::Placement { owner, record } = ev {
                    out.insert(owner, record);
                }
            }
        }
    }
    out
}

/// The site buckets a network's packs may go to: its root owner's record's content sites (F317: never a `*2w`
/// record's Witness; F320: the network's root owner, never a fork chain's owner on another placement), or every bucket
/// when the plan names no record for that owner.
fn content_sites(p: &Plan, network: graftyard_types::NetworkId) -> Option<graftyard_types::SiteSet> {
    let owner = owners(p).get(&network.root()).copied()?;
    placements(p).get(&owner).map(|r| graftyard_types::SiteSet::of(r.content_sites()))
}

/// Each repository's owner, from the plan's `Names` rows (`RepoOwner` and `ForkOwner`).
pub fn owners(p: &Plan) -> BTreeMap<RepoId, AccountId> {
    let mut out = BTreeMap::new();
    for (c, cp) in &p.chains {
        if !matches!(c, ChainId::Names(_)) {
            continue;
        }
        for row in &cp.rows {
            let Ok(e) = graftyard_raft::codec::from_bytes::<LogEntry<NamesEvent>>(row) else { continue };
            let EntryBody::Events(evs) = e.body else { continue };
            for ev in evs {
                if let NamesEvent::RepoOwner { repo, owner } | NamesEvent::ForkOwner { repo, owner, .. } = ev {
                    out.insert(repo, owner);
                }
            }
        }
    }
    out
}

/// Where `restore apply` ends each page of a chain's `rows` (from entry 1), as indexes ascending, the last the chain's
/// index: one page when the rows fit in `page_bytes`. Otherwise entry 1 and the last config row end pages of their own,
/// so every page can carry both as its head (`RestoreManifest::join_rows`), and the rest is cut greedily by bytes.
pub fn page_ends(rows: &[Vec<u8>], page_bytes: usize) -> Vec<u64> {
    let n = rows.len() as u64;
    if rows.iter().map(Vec::len).sum::<usize>() <= page_bytes {
        return vec![n];
    }
    let config = graftyard_raft::import::last_config(rows).map_or(1, |i| i as u64 + 1);
    let mut ends = vec![1];
    let mut size = 0;
    for (i, r) in rows.iter().enumerate().skip(1) {
        let at = i as u64 + 1;
        if size > 0 && size + r.len() > page_bytes {
            ends.push(at - 1);
            size = 0;
        }
        size += r.len();
        if at == config && at != n {
            ends.push(at);
            size = 0;
        }
    }
    if ends.last() != Some(&n) {
        ends.push(n);
    }
    ends
}

/// The base a snapshot chain's voters install (`decisions/DECISIONS.md`, "`restore-snapshot`"), from the rows the vault
/// holds below its snapshot (`ChainPlan::below`, 1 to `to`, whole or stripped): entry `to`'s term, digest (a stripped
/// row's own `StrippedRow::digest`) and time, the last `IdBlock` at or below `to`, and the head rows its voters join
/// from, entry 1 and the last config row at or below `to`, each with the bytes to post. A chain whose rows below are not
/// all held, so with no entry 1 (F303), is refused.
pub fn base(c: ChainId, cp: &graftyard_vault::restore::ChainPlan) -> Res<(Base, Vec<Vec<u8>>)> {
    use graftyard_git::inline::StrippedRow;
    use graftyard_raft::{Term, codec};
    let to = cp.first.0.checked_sub(1).filter(|t| *t > 0).ok_or_else(|| format!("{c} starts at entry 1"))?;
    if cp.below.len() as u64 != to {
        return Err(format!(
            "{c} starts from a snapshot at {to} and the vault holds no entry 1 for it: its record and config are in no \
             row the vault holds, so it is not restored (F303)"
        ));
    }
    if !matches!(c, ChainId::Repo(_) | ChainId::RepoMeta(_)) {
        return Err(format!("{c} starts from a snapshot at {to}: only a repository chain does"));
    }
    // Each row below as its entry and digest: a stripped row decodes to the entry without its inline packs.
    let entry = |row: &[u8]| -> Res<(graftyard_raft::LogEntry<graftyard_git::repo::RepoEvent>, Digest)> {
        if row.first() == Some(&graftyard_vault::STRIPPED_ROW) {
            return StrippedRow::decode(&row[1..]).and_then(|s| s.entry());
        }
        let e: graftyard_raft::LogEntry<graftyard_git::repo::RepoEvent> =
            codec::from_bytes(row).map_err(|e| format!("{c}: a row below the snapshot: {e}"))?;
        let d = graftyard_raft::digest(&e);
        Ok((e, d))
    };
    let mut id_block = None;
    for (n, row) in cp.below.iter().enumerate() {
        // Only a row of `IdBlock`'s size can be one; a large row is a push, never decoded here.
        if row.len() < 4096 && row.first() != Some(&graftyard_vault::STRIPPED_ROW) {
            let (e, _) = entry(row)?;
            if e.index.0 != n as u64 + 1 {
                return Err(format!("{c}: row {} holds entry {}", n + 1, e.index.0));
            }
            if let EntryBody::IdBlock(b) = e.body {
                id_block = Some(b);
            }
        }
    }
    let (top, digest) = entry(&cp.below[to as usize - 1])?;
    if top.index.0 != to {
        return Err(format!("{c}: row {to} holds entry {}", top.index.0));
    }
    let config = graftyard_raft::import::last_config(&cp.below).ok_or_else(|| format!("{c}: no config row below"))?;
    let mut rows = vec![cp.below[0].clone()];
    if config > 0 {
        rows.push(cp.below[config].clone());
    }
    let head = rows.iter().zip([0, config]).map(|(r, i)| (Index(i as u64 + 1), Digest(Sha256::digest(r).into())));
    let Term(term) = top.term;
    let snapshot = cp.snapshot.iter().map(ToString::to_string).collect();
    let b = Base { to: Index(to), term, digest, at: top.at, id_block, snapshot, head: head.collect() };
    Ok((b, rows))
}

/// The manifest the customer signs for `p` (`graftyard_release::restore`): every chain the plan restores, with its
/// index at the cutoff and the SHA-256 of that row, and the chains `held` read-only for a pack step 3 did not copy.
/// Refuses a plan with a stuck chain. A repository chain whose rows start from a snapshot gets its base signed (`base`),
/// and one the vault holds no entry 1 for is refused. `reapply` is each chain's step 4 commands, whose digest it signs.
/// A chain whose rows exceed `page_bytes` gets its page ends signed (`page_ends`); a snapshot chain goes whole from
/// `to + 1`, its head on every call.
pub fn manifest(
    p: &Plan,
    install: InstallId,
    cutoff: Timestamp,
    held: Vec<ChainId>,
    reapply: &BTreeMap<ChainId, Vec<String>>,
    page_bytes: usize,
) -> Res<RestoreManifest> {
    let (mut chains, mut pages, mut bases) = (Vec::new(), Vec::new(), Vec::new());
    for (c, cp) in &p.chains {
        if let Some(why) = &cp.stuck {
            return Err(format!("{c} cannot be restored to the cutoff: {why}"));
        }
        let last = cp.rows.last().ok_or_else(|| format!("{c} has no rows"))?;
        chains.push((*c, cp.index(), Digest(Sha256::digest(last).into())));
        if cp.first != Index(1) {
            bases.push((*c, base(*c, cp)?.0));
            continue;
        }
        let ends = page_ends(&cp.rows, page_bytes);
        if ends.len() > 1 {
            let config = graftyard_raft::import::last_config(&cp.rows).map_or(1, |i| i as u64 + 1);
            let signed = ends[..ends.len() - 1]
                .iter()
                .map(|e| (Index(*e), Digest(Sha256::digest(&cp.rows[*e as usize - 1]).into())))
                .collect();
            pages.push((*c, Pages { config: Index(config), ends: signed }));
        }
    }
    let reapply = reapply
        .iter()
        .filter(|(_, cmds)| !cmds.is_empty())
        .map(|(c, cmds)| (*c, reapply_digest(&bytes_of(cmds))))
        .collect();
    Ok(RestoreManifest { install, cutoff, chains, held, reapply, pages, bases })
}

fn bytes_of(cmds: &[String]) -> Vec<Vec<u8>> {
    cmds.iter().map(|c| c.as_bytes().to_vec()).collect()
}

/// Step 4's commands: for each `Tokens`, `Authz`, `Identity` and `Names` chain the plan restores, the operator commands
/// that commit again what the rows past the cutoff revoked, as JSON text. A `LifeboatRevoked` row needs none: no
/// `LifeboatAdd` is restored, so no lifeboat accepts any lifeboat token, and the main edge never does.
///
/// Per event, in log order: on `Tokens`, a token, `jti` or SSH key revocation. On `Authz`, an org member's removal, an
/// org admin's demotion (a role change away from `Admin` for a user who is an admin at that point, starting from the
/// role at the cutoff), a user's or team's repository grant removal, a team member's removal, and an uninstall. On
/// `Identity`, a credential's removal from the list `GET /user/keys` and the token list read, an MCP grant's
/// revocation, and a session's end; and a GPG key's, address's or second factor's removal and an SSO unlink, which
/// only the account commits, as `RestoreRemove` (Identity 0x14.12, F311; `decisions/DECISIONS.md`,
/// "`restore-reapply-identity`").
///
/// Per chain, against its state at the cutoff (`at_cutoff`; a state its rows do not show counts as none): on `Names`,
/// one `PutAccount` per account whose row moved past the cutoff, suspended if it was at the cutoff or was suspended
/// after it, with the latest `sessions_not_before`, and never an unsuspension. On `Authz`, after the per-event
/// commands, each App the cutoff holds, in id order, closed if it was deleted past the cutoff, else put again with only
/// the keys and client secrets every record past the cutoff kept; then each OAuth app the same way, by client id, with
/// its client secrets. On `Identity`, after the per-event commands, a password change past the cutoff sets the password
/// to `!restore`, which no password verifies, so the account resets it: the change may be the owner's or an attacker's.
/// On `Repo`, one `RestoreAccess` (repository format 32.71, F385) with each deploy key deleted past the cutoff and
/// each outside collaborator at the lowest permission a row past the cutoff gave it; the restored fold's `decide`
/// removes or lowers only what it still holds above that.
///
/// A row past the cutoff that does not decode fails the restore, since it may hold a revocation.
pub fn reapply(p: &Plan) -> Res<BTreeMap<ChainId, Vec<String>>> {
    let mut out = BTreeMap::<ChainId, Vec<String>>::new();
    const OP: CredentialShard = CredentialShard::NONE;
    for (c, cp) in &p.chains {
        let cmds: Vec<String> = match c {
            ChainId::Tokens(_) => after::<TokensEvent>(c, cp)?
                .iter()
                .filter_map(|ev| {
                    let op = match ev {
                        TokensEvent::Revoked { hash } => TokensOp::Revoke { hash: *hash },
                        TokensEvent::SshKeyRemoved { fingerprint } => {
                            TokensOp::RemoveSshKey { fingerprint: *fingerprint }
                        }
                        TokensEvent::JtiRevoked { jti, exp } => TokensOp::RevokeJti { jti: *jti, exp: *exp },
                        _ => return None,
                    };
                    Some(serde_json::to_string(&TokensCmd { cred: OP, op }).expect("json"))
                })
                .collect(),
            ChainId::Names(_) => {
                // Only an account with a row at the cutoff: one created after it is not restored at all.
                let mut at = BTreeMap::<AccountId, AccountRow>::new();
                for ev in at_cutoff::<NamesEvent>(cp) {
                    if let NamesEvent::Account { id, suspended, sessions_not_before } = ev {
                        at.insert(id, AccountRow { suspended, sessions_not_before });
                    }
                }
                let mut now = BTreeMap::<AccountId, AccountRow>::new();
                for ev in after::<NamesEvent>(c, cp)? {
                    if let NamesEvent::Account { id, suspended, sessions_not_before } = ev
                        && let Some(was) = at.get(&id).copied()
                    {
                        let r = now.entry(id).or_insert(was);
                        r.suspended |= suspended;
                        r.sessions_not_before = r.sessions_not_before.max(sessions_not_before);
                    }
                }
                now.into_iter()
                    .filter(|(id, r)| at.get(id) != Some(r))
                    .map(|(id, r)| {
                        let op = NamesOp::PutAccount {
                            id,
                            suspended: r.suspended,
                            sessions_not_before: r.sessions_not_before,
                        };
                        serde_json::to_string(&NamesCmd { cred: OP, op }).expect("json")
                    })
                    .collect()
            }
            ChainId::Authz(_) => {
                let mut roles = BTreeMap::<UserId, Option<OrgRole>>::new();
                let mut apps = BTreeMap::<AppId, AppRecord>::new();
                let mut oauth = BTreeMap::<ClientId, OAuthAppRecord>::new();
                for ev in at_cutoff::<AuthzEvent>(cp) {
                    match ev {
                        AuthzEvent::Member { user, role } => {
                            roles.insert(user, role);
                        }
                        AuthzEvent::App { app, record: Some(r) } => {
                            apps.insert(app, *r);
                        }
                        AuthzEvent::App { app, record: None } => {
                            apps.remove(&app);
                        }
                        AuthzEvent::OAuthApp { client, record: Some(r) } => {
                            oauth.insert(client, r);
                        }
                        AuthzEvent::OAuthApp { client, record: None } => {
                            oauth.remove(&client);
                        }
                        _ => {}
                    }
                }
                // What each App and OAuth app the cutoff holds keeps through every record past it; `None` once deleted.
                let mut kept: BTreeMap<AppId, Option<AppRecord>> =
                    apps.iter().map(|(a, r)| (*a, Some(r.clone()))).collect();
                let mut kept_oauth: BTreeMap<ClientId, Option<OAuthAppRecord>> =
                    oauth.iter().map(|(c, r)| (*c, Some(r.clone()))).collect();
                let mut ops = Vec::new();
                for ev in after::<AuthzEvent>(c, cp)? {
                    match ev {
                        AuthzEvent::Member { user, role: None } => {
                            roles.insert(user, None);
                            ops.push(AuthzOp::SetMember { user, role: None });
                        }
                        AuthzEvent::Member { user, role: Some(r) } => {
                            if roles.get(&user) == Some(&Some(OrgRole::Admin)) && r != OrgRole::Admin {
                                roles.insert(user, Some(r));
                                ops.push(AuthzOp::SetMember { user, role: Some(r) });
                            }
                        }
                        AuthzEvent::Grant { repo, grantee, permission: None } => {
                            ops.push(AuthzOp::SetGrant { repo, user: grantee, permission: None });
                        }
                        AuthzEvent::TeamGrant { repo, team, permission: None } => {
                            ops.push(AuthzOp::SetTeamGrant { repo, team, permission: None });
                        }
                        AuthzEvent::Team(TeamEvent::Member { team, user, on: false }) => {
                            ops.push(AuthzOp::SetTeamMember { team, user, on: false });
                        }
                        AuthzEvent::Installation { id, row: None, .. } => ops.push(AuthzOp::Uninstall { id }),
                        AuthzEvent::App { app, record } => {
                            if let Some(k) = kept.get_mut(&app) {
                                match (k.as_mut(), record) {
                                    (Some(k), Some(r)) => {
                                        k.keys.retain(|key| r.keys.contains(key));
                                        k.client_secrets.retain(|s| r.client_secrets.contains(s));
                                    }
                                    _ => *k = None,
                                }
                            }
                        }
                        AuthzEvent::OAuthApp { client, record } => {
                            if let Some(k) = kept_oauth.get_mut(&client) {
                                match (k.as_mut(), record) {
                                    (Some(k), Some(r)) => k.client_secrets.retain(|s| r.client_secrets.contains(s)),
                                    _ => *k = None,
                                }
                            }
                        }
                        _ => {}
                    }
                }
                for (app, k) in kept {
                    match k {
                        None => ops.push(AuthzOp::CloseApp { app }),
                        Some(k) if k != apps[&app] => ops.push(AuthzOp::PutApp { record: Box::new(k) }),
                        Some(_) => {}
                    }
                }
                for (client, k) in kept_oauth {
                    match k {
                        None => ops.push(AuthzOp::DeleteOAuthApp { client }),
                        Some(k) if k != oauth[&client] => ops.push(AuthzOp::PutOAuthApp { record: k }),
                        Some(_) => {}
                    }
                }
                ops.into_iter().map(|op| serde_json::to_string(&AuthzCmd { cred: OP, op }).expect("json")).collect()
            }
            ChainId::Identity(_) => {
                let evs = after::<IdentityEvent>(c, cp)?;
                let mut ops: Vec<IdentityOp> = evs
                    .iter()
                    .filter_map(|ev| {
                        Some(match ev {
                            IdentityEvent::Credential(CredentialEvent::Removed { credential }) => {
                                IdentityOp::RemoveCredential { credential: *credential }
                            }
                            IdentityEvent::McpGrant { grant, revoked: true } => {
                                IdentityOp::RevokeMcpGrant { grant: grant.id }
                            }
                            IdentityEvent::Session(SessionEvent::Ended { id }) => IdentityOp::SignOut { id: *id },
                            // F311: what only the account removes, re-applied by the operator (0x14.12).
                            IdentityEvent::Gpg(GpgEvent::Removed { key_id }) => {
                                IdentityOp::RestoreRemove(RestoreRemove::Gpg { key_id: *key_id })
                            }
                            IdentityEvent::Email(EmailEvent::Removed(a)) => {
                                IdentityOp::RestoreRemove(RestoreRemove::Email(a.clone()))
                            }
                            IdentityEvent::Factor(FactorEvent::Removed { id }) => {
                                IdentityOp::RestoreRemove(RestoreRemove::Factor { id: *id })
                            }
                            IdentityEvent::Sso(SsoEvent::Unlinked { org }) => {
                                IdentityOp::RestoreRemove(RestoreRemove::SsoLink { org: *org })
                            }
                            _ => return None,
                        })
                    })
                    .collect();
                // LR-3: `verify_password` refuses any hash not in its own form, so neither password signs in.
                if evs.iter().any(|ev| matches!(ev, IdentityEvent::Credential(CredentialEvent::Password { .. }))) {
                    ops.push(IdentityOp::SetPassword { hash: Secret("!restore".into()) });
                }
                ops.into_iter().map(|op| serde_json::to_string(&IdentityCmd { cred: OP, op }).expect("json")).collect()
            }
            // F385: an outside collaborator removed or lowered past the cutoff, and a deploy key deleted, as one
            // operator `RestoreAccess` (repository format 32.71): each collaborator at the lowest permission any row
            // past the cutoff gave it, and each deleted key. The restored fold decides what moves: `decide` lowers only
            // a collaborator it holds above that and deletes only a key it holds, so an add or a raise past the cutoff,
            // and a chain whose rows start from a snapshot, need nothing here. A `RepoMeta` chain holds no such rows.
            ChainId::Repo(_) => {
                use graftyard_git::restore_access::{RestoreAccess, RestoreAccessCmd};
                let mut low = BTreeMap::<AccountId, Option<graftyard_identity::RepoPermission>>::new();
                let mut keys = BTreeSet::new();
                for ev in after::<RepoEvent>(c, cp)? {
                    match ev {
                        RepoEvent::Collaborator { who, permission } => {
                            let l = low.entry(who).or_insert(permission);
                            *l = (*l).min(permission);
                        }
                        RepoEvent::DeployKey { fingerprint, record: None, .. } => {
                            keys.insert(fingerprint);
                        }
                        _ => {}
                    }
                }
                let mut ops: Vec<RestoreAccess> =
                    keys.into_iter().map(|fingerprint| RestoreAccess::DeployKey { fingerprint }).collect();
                ops.extend(low.into_iter().map(|(who, to)| RestoreAccess::Collaborator { who, to }));
                if ops.is_empty() {
                    continue;
                }
                let cmd = graftyard_git::repo::RepoCmd::RestoreAccess(RestoreAccessCmd { cred: OP, ops });
                vec![serde_json::to_string(&cmd).expect("json")]
            }
            // Nothing is re-applied on the other chains. `RepoMeta` holds no access rows. `Actions`: a runner's
            // deletion past the cutoff is not. `Network` records forks only and `Ids` id blocks, neither of which
            // revokes anything. `Release` is not restored: the restore genesis carries the customer's current `Keys`
            // and no `LifeboatAdd`.
            _ => continue,
        };
        out.entry(*c).or_default().extend(cmds);
    }
    out.retain(|_, v| !v.is_empty());
    Ok(out)
}

/// The events in a chain's rows past the cutoff, in log order. A row that does not decode fails the restore, since it
/// may hold a revocation.
fn after<E: serde::de::DeserializeOwned>(c: &ChainId, cp: &graftyard_vault::restore::ChainPlan) -> Res<Vec<E>> {
    let mut evs = Vec::new();
    for row in &cp.after {
        let e = graftyard_raft::codec::from_bytes::<LogEntry<E>>(row)
            .map_err(|e| format!("{c}: a row past the cutoff does not decode: {e}"))?;
        if let EntryBody::Events(more) = e.body {
            evs.extend(more);
        }
    }
    Ok(evs)
}

/// The events in a chain's rows at or before the cutoff that decode, in log order: its state at the cutoff as far as
/// those rows show it. A chain that starts from a snapshot may lack earlier rows; what they set counts as none.
fn at_cutoff<E: serde::de::DeserializeOwned>(cp: &graftyard_vault::restore::ChainPlan) -> Vec<E> {
    cp.rows
        .iter()
        .filter_map(|row| graftyard_raft::codec::from_bytes::<LogEntry<E>>(row).ok())
        .flat_map(|e| match e.body {
            EntryBody::Events(evs) => evs,
            _ => Vec::new(),
        })
        .collect()
}

/// Step 4's key rotation on `tokens:0`: publish `new` one `kid` above every restored one, then retire each restored
/// `kid` not already retired by the cutoff, at the cutoff, so no installation token any of them signed verifies. The
/// commands, as JSON text, follow the chain's re-applied revocations.
pub fn rotation(p: &Plan, cutoff: Timestamp, new: &SigningSecret, kid: Kid) -> Res<Vec<String>> {
    let mut keys: BTreeMap<Kid, (Ed25519Public, Option<Timestamp>)> = BTreeMap::new();
    if let Some(cp) = p.chains.get(&ChainId::Tokens(TokenShard(0))) {
        for row in &cp.rows {
            let e = graftyard_raft::codec::from_bytes::<LogEntry<TokensEvent>>(row)
                .map_err(|e| format!("tokens:0: a restored row does not decode: {e}"))?;
            let EntryBody::Events(evs) = e.body else { continue };
            for ev in evs {
                if let TokensEvent::VerifyingKey { kid, key, retired } = ev {
                    keys.insert(kid, (key, retired));
                }
            }
        }
    }
    if keys.keys().any(|k| *k >= kid) {
        return Err(format!("the new signing key's kid {} is not above every restored kid", kid.0));
    }
    let cmd = |op| serde_json::to_string(&TokensCmd { cred: CredentialShard::NONE, op }).expect("json");
    let mut out = vec![cmd(TokensOp::PutVerifyingKey { kid, key: new.public(), retired: None })];
    for (k, (key, retired)) in keys {
        if retired.is_none_or(|r| r > cutoff) {
            out.push(cmd(TokensOp::PutVerifyingKey { kid: k, key, retired: Some(cutoff) }));
        }
    }
    Ok(out)
}

/// The restored `kid`s' successor on `tokens:0`: one above the highest, or 1.
pub fn next_kid(p: &Plan) -> Kid {
    let mut top = 0;
    if let Some(cp) = p.chains.get(&ChainId::Tokens(TokenShard(0))) {
        for row in &cp.rows {
            if let Ok(e) = graftyard_raft::codec::from_bytes::<LogEntry<TokensEvent>>(row)
                && let EntryBody::Events(evs) = e.body
            {
                for ev in evs {
                    if let TokensEvent::VerifyingKey { kid, .. } = ev {
                        top = top.max(kid.0);
                    }
                }
            }
        }
    }
    Kid(top + 1)
}

/// The new signing key's `MintWrapKey` text at `path`: read when an earlier run wrote it, so a rerun re-applies the
/// same commands, or drawn and written (mode 0600) one `kid` above the restored ones.
fn mint_key(path: &Path, p: &Plan) -> Res<(Kid, SigningSecret)> {
    if let Ok(text) = fs::read_to_string(path) {
        return graftyard_ops::unwrap(&text).map_err(|e| format!("{}: {e}", path.display()));
    }
    let (kid, seed) = (next_kid(p), SigningSecret(crate::config::random::<32>()));
    let w = graftyard_ops::wrap(crate::config::random::<32>(), kid, crate::config::random::<12>(), &seed);
    crate::admin::write_secret(path, &serde_json::to_string(&w).expect("json"))?;
    Ok((kid, seed))
}

/// The new install's site buckets over R2's S3 API, each with its site and region, and a token that writes them.
pub struct Sites {
    pub s3: S3,
    pub buckets: Vec<(SiteId, Region, String)>,
}

impl Sites {
    /// install.toml's sites other than the spares, with `SITE_S3_URL`, `SITE_S3_KEY_ID`, and `SITE_S3_SECRET`.
    pub fn from_env(t: &InstallToml) -> Res<Sites> {
        let v = |k: &str| std::env::var(k).map_err(|_| format!("{k} is not set: a token that writes the site buckets"));
        let buckets: Vec<(SiteId, Region, String)> =
            t.sites.iter().filter(|s| !s.spare).map(|s| (s.id, s.region, s.bucket.clone())).collect();
        if buckets.is_empty() {
            return Err("install.toml names no site bucket".into());
        }
        let s3 = S3 {
            endpoint: v("SITE_S3_URL")?,
            bucket: String::new(),
            key_id: v("SITE_S3_KEY_ID")?,
            secret: v("SITE_S3_SECRET")?,
            region: "auto".into(),
        };
        Ok(Sites { s3, buckets })
    }

    fn of(&self, bucket: &str) -> S3 {
        S3 { bucket: bucket.into(), ..self.s3.clone() }
    }
}

fn send(signed: Signed, method: &str, body: Option<&[u8]>) -> Result<ureq::Response, Box<ureq::Error>> {
    // `identity`: ureq asks for gzip by default and drops `content-length` from a compressed answer, which `put_new`'s
    // `HEAD` reads.
    let mut req = ureq::request(method, &signed.url).timeout(S3_CALL_FOR).set("accept-encoding", "identity");
    for (k, v) in &signed.headers {
        req = req.set(k, v);
    }
    match body {
        Some(b) => req.send_bytes(b),
        None => req.call(),
    }
    .map_err(Box::new)
}

/// A create-only put (`If-None-Match: *`) whose SHA-256 R2 checks against the bytes, with `meta` as custom metadata.
/// A key that exists counts as the same bytes only when its length is theirs: a pack id names one pack, so only an
/// earlier run of this restore put it.
fn put_new(s3: &S3, key: &str, body: &[u8], meta: &[(String, String)]) -> PutOutcome {
    use base64::Engine as _;
    let sum = Sha256::digest(body);
    let mut headers: Vec<(String, String)> = vec![
        ("if-none-match".into(), "*".into()),
        ("x-amz-checksum-sha256".into(), base64::engine::general_purpose::STANDARD.encode(sum)),
    ];
    headers.extend(meta.iter().map(|(k, v)| (format!("x-amz-meta-{k}"), v.clone())));
    let h: Vec<(&str, &str)> = headers.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    match send(s3.put(key, &hex(&sum), &h, now().0), "PUT", Some(body)) {
        Ok(_) => PutOutcome::Created,
        Err(e) if matches!(*e, ureq::Error::Status(412, _)) => match send(s3.head(key, now().0), "HEAD", None) {
            Ok(r) if r.header("content-length").and_then(|l| l.parse::<usize>().ok()) == Some(body.len()) => {
                PutOutcome::ExistedSame
            }
            Ok(_) => PutOutcome::ExistedOther,
            Err(e) => PutOutcome::Failed(format!("{}/{key}: {e}", s3.bucket)),
        },
        Err(e) => PutOutcome::Failed(format!("{}/{key}: {e}", s3.bucket)),
    }
}

/// Copies one pack from the vault into the site buckets and marks it committed where it landed: `Err` names why the
/// pack is not in two regions. A vault that does not answer fails the whole apply instead, so a rerun copies it.
/// `rolled`: a roll among the restored rows consumed the pack, so its produced pack serves it, and a source without it
/// (a lifeboat never pulls one, `graftyard_lifeboat::pass::rolled_off`) holds no chain: `Ok(false)`, nothing copied.
/// `content`: the sites whose buckets may take it (`content_sites`), `None` for all of them.
fn copy_pack(
    src: &Source,
    dst: &Sites,
    chain: ChainId,
    n: &PackNeed,
    rolled: bool,
    content: Option<graftyard_types::SiteSet>,
) -> Res<Result<bool, String>> {
    let key = R2Key::Pack { network: n.network, id: n.id }.to_string();
    let Some(body) = src.get(&key)? else {
        return Ok(if rolled { Ok(false) } else { Err(format!("{key} is not in the vault")) });
    };
    if body.len() as u64 != n.bytes || Digest(Sha256::digest(&body).into()) != n.checksum {
        return Ok(Err(format!("{key} in the vault is not the bytes the row's PackRef names")));
    }
    let results: Vec<(SiteId, Region, PutOutcome)> = dst
        .buckets
        .iter()
        .filter(|(s, ..)| content.is_none_or(|c| c.contains(*s)))
        .map(|(s, r, b)| (*s, *r, put_new(&dst.of(b), &key, &body, &[])))
        .collect();
    let sites = match durable_sites(&results, Copies::TwoRegions) {
        Ok(sites) => sites,
        Err(e) => {
            let why: Vec<String> = results.iter().map(|(s, _, o)| format!("site {}: {o:?}", s.0)).collect();
            return Ok(Err(format!("{key}: {e} ({})", why.join("; "))));
        }
    };
    let m = Marker { chain, index: n.index, checksum: n.checksum, bytes: n.bytes };
    let mkey = R2Key::committed(R2Key::Pack { network: n.network, id: n.id }).expect("a pack marker").to_string();
    let mbody = serde_json::to_vec(&m).expect("marker encodes");
    let mut marked = Vec::new();
    for (s, r, b) in dst.buckets.iter().filter(|(s, ..)| sites.contains(*s)) {
        marked.push((*s, *r, put_new(&dst.of(b), &mkey, &mbody, &marker_meta(&m))));
    }
    // A pack counts only where its marker is too: the sweeper never fills or keeps an unmarked pack it cannot prove.
    if let Err(e) = durable_sites(&marked, Copies::TwoRegions) {
        return Ok(Err(format!("{mkey}: {e}")));
    }
    Ok(Ok(true))
}

/// A snapshot chain's objects (`ChainPlan::snapshot`), each copied from the vault into the site buckets create-only with
/// its SHA-256, as `copy_pack` copies a pack, to the content sites of the chain's owner's record (`content`) or every
/// bucket: `Err` names why one did not reach two regions, which holds the chain, as a missing pack does. A snapshot
/// key names its fold digest, which the voters' install checks the loaded rows against.
fn copy_snapshot(
    src: &Source,
    dst: &Sites,
    cp: &graftyard_vault::restore::ChainPlan,
    content: Option<graftyard_types::SiteSet>,
) -> Res<Result<usize, String>> {
    for k in &cp.snapshot {
        let key = k.to_string();
        let Some(body) = src.get(&key)? else { return Ok(Err(format!("{key} is not in the vault"))) };
        let results: Vec<(SiteId, Region, PutOutcome)> = dst
            .buckets
            .iter()
            .filter(|(site, ..)| content.is_none_or(|c| c.contains(*site)))
            .map(|(s, r, b)| (*s, *r, put_new(&dst.of(b), &key, &body, &[])))
            .collect();
        if let Err(e) = durable_sites(&results, Copies::TwoRegions) {
            let why: Vec<String> = results.iter().map(|(s, _, o)| format!("site {}: {o:?}", s.0)).collect();
            return Ok(Err(format!("{key}: {e} ({})", why.join("; "))));
        }
    }
    Ok(Ok(cp.snapshot.len()))
}

/// A kept chain's object a restored row names (F413): its key and the bytes rebuilt from the vault's rows.
pub type Kept = (String, Vec<u8>);

/// F413: the archive and snapshot objects a kept chain's restored rows name (`graftyard_fold::LogArchived`; DECISIONS
/// `log-keep`), rebuilt from the vault's rows, since only the source's buckets held them and a restored member reads
/// them: a range truncates the log below its snapshot, and a member sent the install reads the snapshot. A `Range` is
/// its rows as `archive_object` writes them; a `Snapshot` is the fold of rows 1 to `to` with the config and id block
/// there, as the leader wrote it (`graftyard_fold::kept_snapshot_bytes`). `Err` names the first object whose rebuilt
/// bytes are not its key's digest, or whose rows the plan lacks: that chain is held, and no object of it is placed.
fn kept_objects<F>(
    c: ChainId,
    cp: &graftyard_vault::restore::ChainPlan,
    fold: F,
    archived: impl Fn(&F::Event) -> Option<&graftyard_fold::LogArchived>,
) -> Result<Vec<Kept>, String>
where
    F: graftyard_raft::Fold<Event: serde::de::DeserializeOwned> + serde::Serialize,
{
    use graftyard_fold::LogArchived;
    let mut entries: Vec<LogEntry<F::Event>> = Vec::with_capacity(cp.rows.len());
    for row in &cp.rows {
        entries.push(
            graftyard_raft::codec::from_bytes(row).map_err(|e| format!("{c}: a restored row does not decode: {e}"))?,
        );
    }
    let named: Vec<LogArchived> = entries
        .iter()
        .flat_map(|e| match &e.body {
            EntryBody::Events(evs) => evs.iter().filter_map(&archived).cloned().collect(),
            _ => Vec::new(),
        })
        .collect();
    if named.is_empty() {
        return Ok(Vec::new());
    }
    if cp.first != Index(1) {
        return Err(format!("{c} names kept objects but starts at entry {}, past its rows", cp.first.0));
    }
    let digest_of = |key: &R2Key| match key {
        R2Key::Snapshot { digest, .. } | R2Key::Archive { digest, .. } => *digest,
        _ => unreachable!("a kept object is a snapshot or an archive"),
    };
    let mut out = Vec::new();
    for a in &named {
        let (key, bytes) = match *a {
            LogArchived::Range { from, to, .. } => {
                let rows: Vec<(Index, Timestamp, Vec<u8>)> = (from.0..=to.0)
                    .map(|i| {
                        let (e, row) = (entries.get(i as usize - 1)?, cp.rows.get(i as usize - 1)?);
                        Some((e.index, e.at, row.clone()))
                    })
                    .collect::<Option<_>>()
                    .ok_or_else(|| format!("{c}: the archive of {}..={} runs past the restored rows", from.0, to.0))?;
                let (bytes, made) = graftyard_git::log_archive::archive_object(c, &rows)?;
                (made.key, bytes)
            }
            LogArchived::Snapshot { chain, to, to_at, digest } => {
                let below = entries
                    .get(..to.0 as usize)
                    .ok_or_else(|| format!("{c}: the snapshot at {} is past the restored rows", to.0))?;
                let mut gf = graftyard_raft::GroupFold::new(fold.clone());
                for e in below {
                    gf.apply(e);
                }
                let fold = graftyard_raft::codec::to_bytes(&gf.fold);
                let bytes = graftyard_fold::kept_snapshot_bytes(to_at, gf.config(), gf.id_block(), &fold);
                (R2Key::Snapshot { chain, tier: graftyard_types::Tier::Core, from: Index(0), to, digest }, bytes)
            }
        };
        let want = match *a {
            LogArchived::Range { digest, .. } | LogArchived::Snapshot { digest, .. } => digest,
        };
        if digest_of(&key) != want || Digest(Sha256::digest(&bytes).into()) != want {
            return Err(format!("{c}: {key} rebuilt from the restored rows is not its key's digest"));
        }
        out.push((key.to_string(), bytes));
    }
    Ok(out)
}

/// `kept_objects` for each kept family (`workers/site/src/logkeep.rs`, `Kept`); `Ok(empty)` for any other chain. The
/// `Ids` fold's cell comes from its first `Leased` block, or 0 with none, as the site's `GRAFTYARD_CELL` would.
pub fn kept(c: ChainId, cp: &graftyard_vault::restore::ChainPlan) -> Result<Vec<Kept>, String> {
    use graftyard_identity as id;
    match c {
        ChainId::Identity(a) => kept_objects(c, cp, id::IdentityFold::new(a), |e| match e {
            id::IdentityEvent::Archived(a) => Some(a),
            _ => None,
        }),
        ChainId::Authz(o) => kept_objects(c, cp, id::AuthzFold::new(o), |e| match e {
            id::AuthzEvent::Archived(a) => Some(a),
            _ => None,
        }),
        ChainId::Names(s) => kept_objects(c, cp, id::NamesFold::new(s), |e| match e {
            id::NamesEvent::Archived(a) => Some(a),
            _ => None,
        }),
        ChainId::Tokens(s) => kept_objects(c, cp, id::TokensFold::new(s), |e| match e {
            id::TokensEvent::Archived(a) => Some(a),
            _ => None,
        }),
        ChainId::Ids => {
            let cell = cp
                .rows
                .iter()
                .filter_map(|r| graftyard_raft::codec::from_bytes::<LogEntry<id::IdsEvent>>(r).ok())
                .find_map(|e| match e.body {
                    EntryBody::Events(evs) => evs.into_iter().find_map(|ev| match ev {
                        id::IdsEvent::Leased { block, .. } => Some(block.base().cell()),
                        _ => None,
                    }),
                    _ => None,
                })
                .unwrap_or(0);
            kept_objects(c, cp, id::IdsFold::new(cell), |e| match e {
                id::IdsEvent::Archived(a) => Some(a),
                _ => None,
            })
        }
        ChainId::Network(n) => kept_objects(c, cp, graftyard_git::network::NetworkFold::new(n), |e| match e {
            graftyard_git::network::NetworkEvent::Archived(a) => Some(a),
            _ => None,
        }),
        ChainId::Actions(..) => kept_objects(c, cp, graftyard_actions::shard::ActionsFold::default(), |e| match e {
            graftyard_actions::shard::ActionsEvent::Archived(a) => Some(a),
            _ => None,
        }),
        ChainId::Repo(_) | ChainId::RepoMeta(_) => repo_archives(c, cp),
        ChainId::Release => Ok(Vec::new()),
    }
}

/// F418: a repository chain's archive objects (each `RepoEvent::Archived` with an `Archive` key), rebuilt from the
/// vault's rows below and from `first`, since only the source's buckets held them and a restored member truncates
/// through a range once its key is in two buckets. The source wrote each range whole (`ARCHIVE_FORMAT`) or, with inline
/// GC on, stripped (`ARCHIVE_FORMAT_STRIPPED`, each inline pack first under its own `Inline` key); no row says which, so
/// a range is whichever format rebuilds to its key's digest. A stripped range's `Inline` keys come back for the entries
/// the vault holds whole; one it holds stripped lost its packs to GC, as on the source, and reads of it answer as they
/// did there (410, or its stripped row to a backfill). `Err` names a range whose rows the plan lacks or that neither
/// format rebuilds: that chain is held and not posted (`copy_packs`).
fn repo_archives(c: ChainId, cp: &graftyard_vault::restore::ChainPlan) -> Result<Vec<Kept>, String> {
    use graftyard_fold::{ARCHIVE_FORMAT_STRIPPED, archive_header, archive_header_of, encode_archive_row};
    use graftyard_git::inline::{StrippedRow, strip};
    let stripped = |r: &[u8]| r.first() == Some(&graftyard_vault::STRIPPED_ROW);
    let entry = |r: &[u8]| -> Result<LogEntry<RepoEvent>, String> {
        if stripped(r) {
            return Ok(StrippedRow::decode(&r[1..])?.entry()?.0);
        }
        graftyard_raft::codec::from_bytes(r).map_err(|e| e.to_string())
    };
    // `below` is rows 1 to `first - 1` when the vault holds every one, and empty otherwise.
    let start = if cp.below.is_empty() { cp.first.0 } else { 1 };
    let rows: Vec<&[u8]> = cp.below.iter().chain(&cp.rows).map(Vec::as_slice).collect();
    let named: Vec<graftyard_git::pack::Archived> = rows
        .iter()
        .filter_map(|r| entry(r).ok())
        .flat_map(|e| match e.body {
            EntryBody::Events(evs) => evs
                .into_iter()
                .filter_map(|ev| match ev {
                    RepoEvent::Archived(a) if matches!(a.key, R2Key::Archive { .. }) => Some(a),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        })
        .collect();
    let sum = |b: &[u8]| Digest(Sha256::digest(b).into());
    let mut out = Vec::new();
    for a in named {
        let R2Key::Archive { digest, .. } = a.key else { unreachable!("filtered to archive keys") };
        let range = a.from.0.checked_sub(start).and_then(|lo| rows.get(lo as usize..=(a.to.0 - start) as usize));
        let Some(range) = range else {
            // A range wholly below a snapshot the vault lacks the rows under: no restored member holds a row of it.
            if a.to.0 < cp.first.0 {
                continue;
            }
            return Err(format!("{c}: the archive of {}..={} is not in the restored rows", a.from.0, a.to.0));
        };
        if range.iter().all(|r| !stripped(r)) {
            let mut whole = archive_header();
            range.iter().for_each(|r| encode_archive_row(r, &mut whole));
            if sum(&whole) == digest {
                out.push((a.key.to_string(), whole));
                continue;
            }
        }
        let (mut object, mut inline) = (archive_header_of(ARCHIVE_FORMAT_STRIPPED), Vec::new());
        for (n, r) in range.iter().enumerate() {
            if stripped(r) {
                encode_archive_row(&r[1..], &mut object);
                continue;
            }
            let index = Index(a.from.0 + n as u64);
            let (s, packs) = strip(r).map_err(|e| format!("{c} entry {}: {e}", index.0))?;
            encode_archive_row(&s.encode(), &mut object);
            inline.extend(packs.into_iter().map(|(slot, b)| (R2Key::Inline { chain: c, index, slot }.to_string(), b)));
        }
        if sum(&object) != digest {
            return Err(format!("{c}: {} rebuilt from the restored rows is not its key's digest", a.key));
        }
        // Each inline pack before the object that names it, as the source's leader put them.
        out.extend(inline);
        out.push((a.key.to_string(), object));
    }
    Ok(out)
}

/// F413: a kept chain's rebuilt objects (`kept`), each put create-only with its SHA-256 into the content sites of the
/// chain's record (`content`) or every bucket. `Err` names why one did not reach two regions, or why none was built,
/// which holds the chain, as a missing pack does.
fn copy_kept(
    c: ChainId,
    cp: &graftyard_vault::restore::ChainPlan,
    dst: &Sites,
    content: Option<graftyard_types::SiteSet>,
) -> Result<usize, String> {
    let objects = kept(c, cp)?;
    for (key, body) in &objects {
        let results: Vec<(SiteId, Region, PutOutcome)> = dst
            .buckets
            .iter()
            .filter(|(site, ..)| content.is_none_or(|s| s.contains(*site)))
            .map(|(s, r, b)| (*s, *r, put_new(&dst.of(b), key, body, &[])))
            .collect();
        if let Err(e) = durable_sites(&results, Copies::TwoRegions) {
            let why: Vec<String> = results.iter().map(|(s, _, o)| format!("site {}: {o:?}", s.0)).collect();
            return Err(format!("{key}: {e} ({})", why.join("; ")));
        }
    }
    Ok(objects.len())
}

/// Each held chain, with why: a pack, snapshot or kept object that did not land.
pub type Held = BTreeMap<ChainId, Vec<String>>;

/// Step 3: every pack the plan's chains name, copied from the vault into the site buckets, each snapshot chain's
/// snapshot objects (`copy_snapshot`), and each kept chain's archive and snapshot objects rebuilt from its rows
/// (`copy_kept`, F413). Answers, for each chain with a pack or an object that did not reach two regions or did not
/// rebuild to its key's digest, why; the kept chains among them, which `apply` does not post; and the number of packs
/// copied.
pub fn copy_packs(p: &Plan, src: &Source, dst: &Sites) -> Res<(Held, BTreeSet<ChainId>, usize)> {
    let (mut held, mut unposted, mut copied) = (BTreeMap::new(), BTreeSet::new(), 0);
    let (records, repo_owners) = (placements(p), owners(p));
    for (c, cp) in &p.chains {
        // A system chain's record is the genesis's, on every site; an owner's chain's is its owner's `Placement`, and a
        // repository's is its own owner's (the site's `archive::buckets` of the chain's record).
        let owner = match c {
            ChainId::Identity(a) | ChainId::Authz(a) | ChainId::Actions(a, _) => Some(*a),
            ChainId::Repo(r) | ChainId::RepoMeta(r) => repo_owners.get(r).copied(),
            _ => None,
        };
        let content = owner.and_then(|a| records.get(&a)).map(|r| graftyard_types::SiteSet::of(r.content_sites()));
        let content = match c {
            ChainId::Network(n) => content_sites(p, *n),
            _ => content,
        };
        if let Err(why) = copy_kept(*c, cp, dst, content) {
            held.entry(*c).or_insert_with(Vec::new).push(why);
            unposted.insert(*c);
        }
        if !cp.snapshot.is_empty() {
            let content = match c {
                ChainId::Repo(r) | ChainId::RepoMeta(r) => content_sites(p, graftyard_types::NetworkId::of_root(*r)),
                _ => None,
            };
            if let Err(why) = copy_snapshot(src, dst, cp, content)? {
                held.entry(*c).or_insert_with(Vec::new).push(why);
            }
        }
        for n in &cp.packs {
            match copy_pack(src, dst, *c, n, cp.rolled.contains(&n.id), content_sites(p, n.network))? {
                Ok(true) => copied += 1,
                Ok(false) => {}
                Err(why) => held.entry(*c).or_insert_with(Vec::new).push(why),
            }
        }
    }
    Ok((held, unposted, copied))
}

/// `restore apply`'s inputs beyond install.toml and the vault.
#[derive(Clone, Copy)]
pub struct ApplyOpts<'a> {
    /// The signed restore genesis the install committed.
    pub genesis: &'a Path,
    /// The customer key, which signs the manifest.
    pub key: &'a Path,
    pub edge: Option<&'a str>,
    pub out: &'a Path,
    /// Create the `Tokens` and `Names` shards the source lacked.
    pub tokens: bool,
    /// The new signing key's `MintWrapKey` text (step 4).
    pub mint_key: Option<&'a Path>,
    /// Sign and send the open statement once every chain answered at its index (step 5).
    pub open: bool,
    /// The most row bytes in one call; a larger chain goes in pages (`PAGE_BYTES`).
    pub page_bytes: usize,
    /// Post every chain, even one an earlier run under the same signed manifest left at its index (`earlier`).
    pub all: bool,
}

/// `graftyard restore apply`: plans the restore from the vault to the cutoff the held restore genesis names, signs the
/// manifest with the customer key, and posts each chain's rows to the edge, `Names` first and repositories last. Writes
/// each chain's answer to `out` as it goes. A failed run is run again: it posts only the chains `out` does not show at
/// their index under the same signed manifest, then opens only the chains not opened yet (`earlier`); a chain posted
/// again answers from what its members hold.
pub fn apply(config: &Path, src: &Source, o: &ApplyOpts<'_>) -> Res<()> {
    let ApplyOpts { genesis, key, edge, out, tokens, mint_key: mint_key_path, open, page_bytes, all } = *o;
    let t = InstallToml::load(config)?;
    let anchor = t.anchor()?;
    let g = accept_genesis(&anchor, &fs::read(genesis).map_err(|e| format!("{}: {e}", genesis.display()))?)
        .map_err(|e| format!("{}: {e}", genesis.display()))?;
    let cutoff = g.restore.as_ref().map(|r| r.cutoff).ok_or("the genesis is no restore genesis")?;
    let seed = read_private_key(key)?;
    if graftyard_release::public_key(&seed) != anchor.customer {
        return Err(format!("{} is not install.toml's customer key", key.display()));
    }
    let (p, _) = read_plan(src, cutoff)?;
    // Step 3 before the rows: the manifest names the chains whose packs did not all land.
    let owes = |c: &ChainId, cp: &graftyard_vault::restore::ChainPlan| {
        !cp.packs.is_empty() || !cp.snapshot.is_empty() || kept(*c, cp).map_or(true, |k| !k.is_empty())
    };
    // A kept chain whose objects did not rebuild to their digests or reach two regions (`unposted`) is held and not
    // posted at all (F413): its members would truncate or answer from objects its buckets lack, and a leader of it
    // could archive past them. The manifest still holds it, so the edge pages it, and a rerun once the vault is
    // whole posts it.
    let (held, unposted, copied) = if p.chains.iter().any(|(c, cp)| owes(c, cp)) {
        copy_packs(&p, src, &Sites::from_env(&t)?)?
    } else {
        (BTreeMap::new(), BTreeSet::new(), 0)
    };
    println!("copied {copied} packs into the site buckets; {} chains held read-only", held.len());
    // Step 4: the revocations past the cutoff and the signing key's rotation, signed with the rows.
    let mut again = reapply(&p)?;
    let rotated = match (p.chains.contains_key(&ChainId::Tokens(TokenShard(0))), mint_key_path) {
        (false, _) => None,
        (true, None) => return Err("tokens:0 is restored: --mint-key names the file for the new signing key".into()),
        (true, Some(path)) => {
            let (kid, seed) = mint_key(path, &p)?;
            again.entry(ChainId::Tokens(TokenShard(0))).or_default().extend(rotation(&p, cutoff, &seed, kid)?);
            Some((kid, seed.public(), path))
        }
    };
    let m = manifest(&p, anchor.install, cutoff, held.keys().copied().collect(), &again, page_bytes)?;
    let signed_bytes = m.sign(&seed);
    let signed = hex(&signed_bytes);
    // What the voters answered an earlier run under this same manifest, which names every chain's index: a chain the
    // edge answered 200 is at its index and is not posted again, and one it answered opened is not opened again (M7-WP7's
    // hosted rerun posted all 4,106 chains for 2 that failed, F239). A run that reached the open pass had every chain at
    // its index, though a chain whose open failed now shows that answer instead.
    let before = if all { serde_json::Map::new() } else { earlier(out, &signed) };
    let (mut done_rows, mut done_open) = (BTreeSet::new(), BTreeSet::new());
    for c in p.chains.keys() {
        let a = before.get(&c.to_string()).unwrap_or(&Value::Null);
        if a["status"] == json!(200) || (before.contains_key("open") && a.is_object()) {
            done_rows.insert(*c);
        }
        if a["status"] == json!(200) && a["answer"]["opened"] == json!(true) {
            done_open.insert(*c);
        }
    }
    let owners = owners(&p);
    let edge = edge.map(String::from).unwrap_or_else(|| format!("https://{}", t.zone));
    let mut order: Vec<(&ChainId, &graftyard_vault::restore::ChainPlan)> = p.chains.iter().collect();
    order.sort_by_key(|(c, _)| (restore_order(c), **c));
    // The signed manifest heads the report, so the operator keeps what the customer key signed, then the chains held
    // read-only with each missing pack.
    let held_json: serde_json::Map<String, Value> = held.iter().map(|(c, w)| (c.to_string(), json!(w))).collect();
    let mut report = serde_json::Map::from_iter([
        ("manifest".to_string(), json!(signed)),
        (
            "packs".to_string(),
            json!({ "copied": copied, "held": held_json, "unposted": unposted.iter().map(ChainId::to_string).collect::<Vec<_>>() }),
        ),
        ("reapply".to_string(), json!(again)),
        (
            "pages".to_string(),
            m.pages
                .iter()
                .map(|(c, p)| {
                    (
                        c.to_string(),
                        json!({ "config": p.config.0, "ends": p.ends.iter().map(|(i, _)| i.0).collect::<Vec<_>>() }),
                    )
                })
                .collect::<serde_json::Map<_, _>>()
                .into(),
        ),
        (
            "mintKey".to_string(),
            json!(rotated.map(
                |(k, key, path)| json!({ "kid": k.0, "public": hex(&key.0), "file": path.display().to_string() })
            )),
        ),
    ]);
    for c in &done_rows {
        report.insert(c.to_string(), before[&c.to_string()].clone());
    }
    if let Some(o) = before.get("open").filter(|_| !done_rows.is_empty()) {
        report.insert("open".into(), o.clone());
    }
    if !done_rows.is_empty() {
        println!(
            "{} of {} chains are at their index from an earlier run ({}), {} of them opened: posting the rest; --all \
             posts every chain",
            done_rows.len(),
            p.chains.len(),
            out.display(),
            done_open.len()
        );
    }
    // Step 5: every chain's rows and re-apply commands first, its voters' write gates closed; then, only once every
    // chain answered 200 at its index, the customer's open statement over this manifest, which opens every chain the
    // manifest does not hold for a missing pack.
    let url = format!("{}{RESTORE_PATH}", edge.trim_end_matches('/'));
    // One agent for every call, so the threads reuse their connections: a new TLS handshake per call, thousands of
    // them 32 at a time, failed now and then with EAGAIN on M7-WP7's hosted pair.
    let agent =
        ureq::AgentBuilder::new().timeout(RESTORE_CALL_FOR).max_idle_connections_per_host(RESTORE_AT_ONCE).build();
    // Each `restore_order` class finishes before the next starts (`Names` before the owners' chains, repositories
    // last); within a class, RESTORE_AT_ONCE chains are posted at a time, since each call waits out its own election.
    let pass = |open: Option<&str>, report: &mut serde_json::Map<String, Value>| -> Res<usize> {
        use std::sync::Mutex;
        use std::sync::atomic::{AtomicUsize, Ordering};
        let failed = AtomicUsize::new(0);
        let shared = Mutex::new((std::mem::take(report), None::<String>));
        let done = if open.is_some() { &done_open } else { &done_rows };
        for class in order.chunk_by(|a, b| restore_order(a.0) == restore_order(b.0)) {
            let next = AtomicUsize::new(0);
            std::thread::scope(|s| {
                for _ in 0..RESTORE_AT_ONCE.min(class.len()) {
                    s.spawn(|| {
                        while let Some((c, cp)) = class.get(next.fetch_add(1, Ordering::Relaxed)) {
                            if shared.lock().expect("no thread panics holding it").1.is_some() {
                                return;
                            }
                            if done.contains(c) {
                                continue;
                            }
                            if unposted.contains(c) {
                                continue;
                            }
                            let owner = match c {
                                ChainId::Repo(r) | ChainId::RepoMeta(r) => owners.get(r).copied(),
                                ChainId::Network(n) => owners.get(&n.root()).copied(),
                                _ => None,
                            };
                            // A call that fails in transport counts as a chain not restored yet, as a 503 does: over
                            // thousands of calls one TLS connect fails now and then, and the rerun repeats it.
                            let call =
                                |body: &Value| post(&agent, &url, body).unwrap_or_else(|e| (0, json!({ "error": e })));
                            let (status, v) = post_chain(c, cp, &m, &signed, owner, &again, open, call);
                            if status != 200 {
                                failed.fetch_add(1, Ordering::Relaxed);
                            }
                            let mut g = shared.lock().expect("no thread panics holding it");
                            println!(
                                "{c}: {status} index {} leader {} opened {}",
                                cp.index().0,
                                v["leader"],
                                v["opened"]
                            );
                            g.0.insert(c.to_string(), json!({ "status": status, "answer": v }));
                            if let Err(e) = fs::write(out, serde_json::to_vec_pretty(&g.0).expect("json")) {
                                g.1.get_or_insert(format!("{}: {e}", out.display()));
                            }
                        }
                    });
                }
            });
            if shared.lock().expect("no thread panicked").1.is_some() {
                break;
            }
        }
        let (r, err) = shared.into_inner().expect("no thread panicked");
        *report = r;
        match err {
            Some(e) => Err(e),
            None => Ok(failed.into_inner()),
        }
    };
    let mut failed = pass(None, &mut report)?;
    if failed == 0 && !open {
        println!("--no-open: every chain is at its index and its writes stay closed; run apply again without it");
        return Ok(());
    }
    if failed == 0 {
        let open = hex(&graftyard_release::restore::sign_open(&seed, anchor.install, cutoff, &signed_bytes));
        report.insert("open".into(), json!(open));
        failed = pass(Some(&open), &mut report)?;
    }
    if failed > 0 {
        return Err(format!(
            "{failed} of {} chains are not restored and open yet; {} lists them, run apply again",
            p.chains.len(),
            out.display()
        ));
    }
    println!("restored {} chains to cutoff {} ms", p.chains.len(), cutoff.0);
    if let Some((kid, _, path)) = rotated {
        println!(
            "tokens:0 signs with kid {} only: put {}'s text into graft-ops's MintWrapKey secret with the customer's \
             Wrangler login, then remove the file",
            kid.0,
            path.display()
        );
    }
    // Every `Tokens` and `Names` shard the source lacked: a restored shard's group answers the create's probe and is
    // left as is.
    if tokens {
        crate::genesis::precreate_all(&edge, &fs::read(genesis).map_err(|e| format!("{}: {e}", genesis.display()))?)?;
    } else {
        println!("--no-tokens: the shards the source lacked are not created; run apply again without it");
    }
    if !held.is_empty() {
        return Err(format!(
            "{} chains are read-only for a missing pack; {} lists them under packs.held. Put each pack back in the \
             vault and run apply again",
            held.len(),
            out.display()
        ));
    }
    Ok(())
}

/// The report an earlier `restore apply` wrote to `out`, when it is under this same signed manifest; empty otherwise,
/// so a run for another manifest (other packs held, other re-apply commands) posts every chain.
fn earlier(out: &Path, signed: &str) -> serde_json::Map<String, Value> {
    match fs::read(out).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) {
        Some(Value::Object(m)) if m.get("manifest") == Some(&json!(signed)) => m,
        _ => serde_json::Map::new(),
    }
}

/// One restore call. The edge feeds the voters for up to a minute and then elects (`workers/edge/src/restore.rs`,
/// `FEED_FOR` and `ELECT_FOR_MS`), so an answer later than RESTORE_CALL_FOR is lost: M7-WP7's hosted pass hung on one.
/// Posts chain `c`'s rows to the edge's restore route through `call`, and answers the last call's status and answer.
/// A chain the manifest does not page goes whole. A paged chain goes page by page, each with its head (entry 1 and the
/// last config row), and with the re-apply commands, which the edge checks on every page: the first page always, then
/// from the first page past what every voter holds, as the first page's answer reports it, so a rerun sends no page
/// twice, then each page to the last, which elects, re-applies and opens as a whole chain's call does. A page the edge
/// does not answer 202 ends the chain's call with that answer, to which `"pages"` adds how many calls were made. A
/// snapshot chain goes whole from its base's `to + 1`, with the base's head, sent again while its voters answer
/// `installing`; `"installCalls"` counts the calls.
#[allow(clippy::too_many_arguments)]
fn post_chain(
    c: &ChainId,
    cp: &graftyard_vault::restore::ChainPlan,
    m: &RestoreManifest,
    signed: &str,
    owner: Option<AccountId>,
    again: &BTreeMap<ChainId, Vec<String>>,
    open: Option<&str>,
    mut call: impl FnMut(&Value) -> (u16, Value),
) -> (u16, Value) {
    let body = |from: u64, rows: &[Vec<u8>], head: &[&Vec<u8>], open: Option<&str>| {
        json!({
            "chain": c,
            "manifest": signed,
            "rows": rows.iter().map(|r| hex(r)).collect::<Vec<_>>(),
            "owner": owner,
            "reapply": again.get(c).cloned().unwrap_or_default(),
            "open": open,
            "from": from,
            "head": head.iter().map(|r| hex(r)).collect::<Vec<_>>(),
        })
    };
    // A snapshot chain (`restore-snapshot`) goes whole from `to + 1` with its base's head rows. Its voters answer
    // `installing` while they load the snapshot: the call is sent again every INSTALL_EVERY, up to INSTALL_FOR, and the
    // rows go in once every voter holds `to`.
    if m.base(*c).is_some() {
        let head = match base(*c, cp) {
            Ok((_, head)) => head,
            Err(e) => return (422, json!({ "error": e })),
        };
        let head: Vec<&Vec<u8>> = head.iter().collect();
        let b = body(cp.first.0, &cp.rows, &head, open);
        let mut calls = 0u64;
        loop {
            let (status, mut v) = call(&b);
            calls += 1;
            let waiting = status == 202 && v["installing"] == json!(true);
            if !waiting || calls * INSTALL_EVERY.as_secs() >= INSTALL_FOR.as_secs() {
                if let Some(o) = v.as_object_mut() {
                    o.insert("installCalls".into(), json!(calls));
                }
                return (status, v);
            }
            if !cfg!(test) {
                std::thread::sleep(INSTALL_EVERY);
            }
        }
    }
    let Some((_, pages)) = m.pages.iter().find(|(x, _)| x == c) else {
        return call(&body(1, &cp.rows, &[], open));
    };
    let mut head = vec![&cp.rows[0]];
    if pages.config != Index(1) {
        head.push(&cp.rows[pages.config.0 as usize - 1]);
    }
    let mut ends: Vec<u64> = pages.ends.iter().map(|(i, _)| i.0).collect();
    ends.push(cp.index().0);
    let (mut k, mut from, mut calls) = (0, 1, 0);
    loop {
        let end = ends[k];
        let last = k + 1 == ends.len();
        let rows = &cp.rows[from as usize - 1..end as usize];
        let (status, mut v) = call(&body(from, rows, &head, if last { open } else { None }));
        calls += 1;
        if last || status != 202 {
            if let Some(o) = v.as_object_mut() {
                o.insert("pages".into(), json!(calls));
            }
            return (status, v);
        }
        // What every voter holds: the next page starts past the least of it, and the last page is always sent.
        let least =
            v["fed"].as_array().into_iter().flatten().map(|f| f["held"].as_u64().unwrap_or(0)).min().unwrap_or(0);
        let next = if k == 0 { ends.iter().position(|e| *e > least.max(end)).unwrap_or(ends.len() - 1) } else { k + 1 };
        from = ends[next - 1] + 1;
        k = next;
    }
}

fn post(agent: &ureq::Agent, url: &str, body: &Value) -> Res<(u16, Value)> {
    let r = agent.post(url).set("user-agent", "graftyard-cli").send_json(body.clone());
    let (status, r) = match r {
        Ok(r) => (r.status(), r),
        Err(ureq::Error::Status(s, r)) => (s, r),
        Err(e) => return Err(format!("{url}: {e}")),
    };
    Ok((status, r.into_json().unwrap_or(Value::Null)))
}

#[cfg(test)]
mod tests {
    use graftyard_git::export::{self, ChangeBatch, ExportObject};
    use graftyard_raft::{EntryBody, Format, LogEntry, Term, TierSet, codec};
    use graftyard_types::{ChainId, Digest, Index, TokenShard};

    use super::*;
    use crate::genesis::tests::{scratch, serve};

    fn row(i: u64, at: u64) -> Vec<u8> {
        codec::to_bytes(&LogEntry::<()> {
            term: Term(1),
            index: Index(i),
            prev: Digest([0; 32]),
            format: Format { family: 0x11, version: 1 },
            tiers: TierSet::CORE,
            at: Timestamp(at),
            requests: Default::default(),
            extend: None,
            body: EntryBody::Noop,
        })
    }

    /// A vault bucket on disk as the vault Worker writes it: `tokens:3`'s rows 1 to 3 in one feed object, written a
    /// minute apart, and `tokens:4`'s rows 1 and 3 with 2 in neither the feed nor an entries page.
    fn bucket(dir: &Path) {
        let put = |k: &str, b: &[u8]| {
            let p = dir.join(k);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, b).unwrap();
        };
        let (a, b) = (ChainId::Tokens(TokenShard(3)), ChainId::Tokens(TokenShard(4)));
        // Two repositories under one owner whose placement record is from 30 s, so each one's bootstrap entry 1 is at
        // 30 s: `old`'s `RepoOwner` row is before the cutoff, `new`'s (created after it) past it (M7-WP7's hosted row,
        // `m7ra/after`).
        use graftyard_identity::NamesEvent;
        use graftyard_types::{AccountId, DbId, NameShard, RepoId};
        let id = |b: u32| DbId::pack(0, b, 1).unwrap();
        let (old, new, owner) = (RepoId(id(10)), RepoId(id(11)), AccountId(id(20)));
        let names_row = |i: u64, at: u64, repo: RepoId| {
            codec::to_bytes(&LogEntry::<NamesEvent> {
                term: Term(1),
                index: Index(i),
                prev: Digest([0; 32]),
                format: Format { family: 0x10, version: 4 },
                tiers: TierSet::CORE,
                at: Timestamp(at),
                requests: Default::default(),
                extend: None,
                body: EntryBody::Events([NamesEvent::RepoOwner { repo, owner }].into_iter().collect()),
            })
        };
        let names = ChainId::Names(NameShard(5));
        let o = ExportObject {
            batch: ChangeBatch {
                minute: 1,
                seq: 0,
                chains: vec![
                    (a, Index(3)),
                    (b, Index(1)),
                    (names, Index(2)),
                    (ChainId::Repo(old), Index(1)),
                    (ChainId::Repo(new), Index(1)),
                ],
            },
            entries: vec![
                (a, Index(1), vec![row(1, 60_000), row(2, 120_000), row(3, 180_000)]),
                (b, Index(1), vec![row(1, 60_000)]),
                (names, Index(1), vec![names_row(1, 90_000, old), names_row(2, 150_000, new)]),
                (ChainId::Repo(old), Index(1), vec![row(1, 30_000)]),
                (ChainId::Repo(new), Index(1), vec![row(1, 30_000)]),
            ],
        };
        put("feed/000000000001/0000000000", &export::encode_object(&o));
        let mut page = Vec::new();
        export::frame(&mut page, &row(3, 61_000));
        put(&graftyard_vault::entries_key(b, Index(3), Index(3)), &page);
        put(STATE_KEY, &VaultState::default().encode());
    }

    /// `restore plan` over a copy of the vault bucket: each chain's index at the cutoff (an entry written exactly at
    /// it counts), the restore's newest row, and a chain with a gap below the cutoff named stuck, which fails the
    /// command after the report is written.
    #[test]
    fn restore_plan_reports_each_chains_index_at_the_cutoff_and_fails_on_a_stuck_one() {
        let dir = scratch();
        bucket(&dir.join("bucket"));
        let out = dir.join("plan.json");
        let err = plan_cmd(&Source::Dir(dir.join("bucket")), Timestamp(120_000), &out).unwrap_err();
        assert!(err.contains("1 chains cannot be restored"), "{err}");
        let r: Value = serde_json::from_slice(&fs::read(&out).unwrap()).unwrap();
        assert_eq!(r["chains"]["tokens:3"]["index"], json!(2));
        assert_eq!(r["chains"]["tokens:3"]["stuck"], Value::Null);
        assert_eq!(r["chains"]["tokens:4"]["stuck"], json!("entry 2 is not in the vault"));
        assert_eq!(r["stuck"], json!(["tokens:4"]));
        // A repository whose owner row is past the cutoff did not exist then, though its entry 1 is before it.
        let repo = |n: u32| format!("repo:{}", graftyard_types::DbId::pack(0, n, 1).unwrap().0);
        assert_eq!(r["chains"][repo(10)]["index"], json!(1));
        assert_eq!(r["chains"][repo(11)], Value::Null);
        assert_eq!((r["newest"].clone(), r["behind_cutoff_ms"].clone()), (json!(120_000), json!(0)));
        // A bucket with no vault state is no vault bucket.
        fs::remove_file(dir.join("bucket").join(STATE_KEY)).unwrap();
        assert!(read_plan(&Source::Dir(dir.join("bucket")), Timestamp(1)).is_err_and(|e| e.contains("no state/vault")));
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Over R2's S3 API, a list that R2 truncates is read page after page, each from the last key of the one before,
    /// every request SigV4-signed with the read token.
    #[test]
    fn an_s3_list_reads_every_page() {
        let page = |keys: &[&str], more: bool| {
            let c: String = keys.iter().map(|k| format!("<Contents><Key>{k}</Key></Contents>")).collect();
            format!("<ListBucketResult><IsTruncated>{more}</IsTruncated>{c}</ListBucketResult>")
        };
        let (a, b) = (page(&["feed/1", "feed/2"], true), page(&["feed/3"], false));
        let (url, seen) = serve(2, move |s| (200, if s.line.contains("start-after") { b.clone() } else { a.clone() }));
        let src = Source::S3(S3 {
            endpoint: url,
            bucket: "graft-vault".into(),
            key_id: "k".into(),
            secret: "s".into(),
            region: "auto".into(),
        });
        assert_eq!(src.list("feed/").unwrap(), ["feed/1", "feed/2", "feed/3"]);
        let (first, second) = (seen.recv().unwrap(), seen.recv().unwrap());
        assert!(first.line.starts_with("GET /graft-vault?list-type=2&max-keys=1000&prefix=feed%2F "), "{}", first.line);
        assert!(second.line.contains("start-after=feed%2F2"), "{}", second.line);
        assert!(
            first.headers.iter().any(|(k, v)| k == "authorization" && v.starts_with("AWS4-HMAC-SHA256 Credential=k/"))
        );
    }

    /// The manifest names each chain's index at the cutoff and its last row's SHA-256, under the customer key; a stuck
    /// chain or one that starts from a snapshot is refused. `owners` reads each repository's owner from `Names` rows,
    /// a fork's from its `ForkOwner` row.
    #[test]
    fn the_manifest_names_each_chains_last_row_and_owners_come_from_names_rows() {
        use graftyard_identity::NamesEvent;
        use graftyard_types::{AccountId, DbId, NetworkId, RepoId};
        use graftyard_vault::restore::{ChainPlan, Plan};
        let id = |b: u32| DbId::pack(0, b, 1).unwrap();
        let (root, fork) = (RepoId(id(10)), RepoId(id(11)));
        let (alice, bob) = (AccountId(id(20)), AccountId(id(21)));
        let names_row = codec::to_bytes(&LogEntry::<NamesEvent> {
            term: Term(1),
            index: Index(1),
            prev: Digest([0; 32]),
            format: Format { family: 0x10, version: 4 },
            tiers: TierSet::CORE,
            at: Timestamp(60_000),
            requests: Default::default(),
            extend: None,
            body: EntryBody::Events(
                [
                    NamesEvent::RepoOwner { repo: root, owner: alice },
                    NamesEvent::ForkOwner { repo: fork, owner: bob, network: NetworkId(root.0) },
                ]
                .into_iter()
                .collect(),
            ),
        });
        let cp = |first: u64, rows: Vec<Vec<u8>>| ChainPlan {
            snapshot: vec![],
            below: vec![],
            first: Index(first),
            rows,
            packs: vec![],
            rolled: vec![],
            after: vec![],
            stuck: None,
        };
        let names = ChainId::Names(graftyard_types::NameShard(7));
        let tokens = ChainId::Tokens(TokenShard(3));
        let mut p = Plan::default();
        p.chains.insert(names, cp(1, vec![names_row.clone()]));
        p.chains.insert(tokens, cp(1, vec![row(1, 1), row(2, 2), row(3, 3)]));
        assert_eq!(owners(&p), BTreeMap::from([(root, alice), (fork, bob)]));

        let seed = [7u8; 32];
        let install = InstallId(graftyard_types::Ulid(42));
        let m = manifest(&p, install, Timestamp(120_000), vec![], &BTreeMap::new(), PAGE_BYTES).unwrap();
        let signed = m.sign(&seed);
        let back = RestoreManifest::verify(&signed, &graftyard_release::public_key(&seed)).unwrap();
        assert_eq!(back.chain(tokens), Some((Index(3), Digest(Sha256::digest(row(3, 3)).into()))));
        assert_eq!(back.chain(names), Some((Index(1), Digest(Sha256::digest(&names_row).into()))));
        assert!(RestoreManifest::verify(&signed, &graftyard_release::public_key(&[8; 32])).is_err());

        let mut snap = p.clone();
        snap.chains.insert(tokens, cp(3, vec![row(3, 3)]));
        assert!(
            manifest(&snap, install, Timestamp(1), vec![], &BTreeMap::new(), PAGE_BYTES)
                .is_err_and(|e| e.contains("starts from a snapshot at 2 and the vault holds no entry 1"))
        );
        snap.chains.get_mut(&tokens).unwrap().below = vec![row(1, 1), row(2, 2)];
        assert!(
            manifest(&snap, install, Timestamp(1), vec![], &BTreeMap::new(), PAGE_BYTES)
                .is_err_and(|e| e.contains("only a repository chain does"))
        );
        assert_eq!(m.bases, vec![], "a manifest with no snapshot chain names no base: it is /4");
        let mut stuck = p.clone();
        stuck.chains.get_mut(&tokens).unwrap().stuck = Some("entry 2 is not in the vault".into());
        assert!(
            manifest(&stuck, install, Timestamp(1), vec![], &BTreeMap::new(), PAGE_BYTES)
                .is_err_and(|e| e.contains("entry 2 is not in the vault"))
        );
    }

    /// `restore-snapshot`: a repository chain whose rows start past a snapshot at 5, entry 4 held stripped (its inline
    /// pack gone to GC), gets its base from the rows the vault holds below: entry 5's term, digest and time, the id
    /// block entry 3 committed, the snapshot keys, and entry 1 and the config row 2 as the signed head; entry 4's digest
    /// is the stripped row's own. The manifest becomes /5. A chain with no entry 1 in the vault is refused. `post_chain`
    /// sends the rows from 6 with the head, and again while the voters answer `installing`.
    #[test]
    fn a_snapshot_chains_base_comes_from_the_rows_below_with_a_stripped_one() {
        use graftyard_git::refs::{ObjectId, RefName, RefUpdate};
        use graftyard_git::repo::{REPO_FORMAT_V1, RepoEvent};
        use graftyard_types::{DbId, IdBlock, PlacementName, PlacementRecord, RepoId, RequestId, SiteId, Tier, Ulid};
        use graftyard_vault::restore::{ChainPlan, Plan};
        let chain = ChainId::Repo(RepoId(DbId(65561)));
        let rec = PlacementRecord {
            name: PlacementName::Tri,
            sites: [SiteId(0), SiteId(1), SiteId(2)].into_iter().collect(),
            home: SiteId(0),
            generation: 1,
            moving_from: None,
            at: Timestamp(1_000),
        };
        let mut log: Vec<LogEntry<RepoEvent>> = vec![graftyard_raft::bootstrap(chain, &rec).unwrap()];
        let next = |log: &Vec<LogEntry<RepoEvent>>, body| {
            let prev = log.last().unwrap();
            LogEntry {
                term: Term(2),
                index: Index(prev.index.0 + 1),
                prev: graftyard_raft::digest(prev),
                format: REPO_FORMAT_V1,
                tiers: TierSet::CORE,
                at: Timestamp(2_000 + prev.index.0),
                requests: Default::default(),
                extend: None,
                body,
            }
        };
        // Entry 2 re-commits entry 1's config, so the head is entry 1 and the config row 2.
        let EntryBody::Config(cfg) = log[0].body.clone() else { unreachable!() };
        log.push(next(&log, EntryBody::Config(cfg)));
        let block = IdBlock::whole(0, 9).unwrap();
        log.push(next(&log, EntryBody::IdBlock(block)));
        let push = RepoEvent::Refs {
            push: RequestId(Ulid(7)),
            actor: None,
            updates: vec![RefUpdate {
                name: RefName::parse(b"refs/heads/a").unwrap(),
                expect: None,
                new: Some(ObjectId([1; 20])),
            }],
            pack: Some(graftyard_git::pack::PackRef::Inline(b"PACK inline".to_vec())),
        };
        log.push(next(&log, EntryBody::Events(vec![push])));
        for _ in 5..=7 {
            log.push(next(&log, EntryBody::Noop));
        }
        let stored: Vec<Vec<u8>> = log.iter().map(codec::to_bytes).collect();
        let (cut, _) = graftyard_git::inline::strip(&stored[3]).unwrap();
        let mut below = stored[..5].to_vec();
        below[3] = [&[graftyard_vault::STRIPPED_ROW][..], &cut.encode()].concat();
        let snap = |tier| R2Key::Snapshot { chain, tier, from: Index(0), to: Index(5), digest: Digest([4; 32]) };
        let cp = ChainPlan {
            snapshot: vec![snap(Tier::Core), snap(Tier::Metadata)],
            below: below.clone(),
            first: Index(6),
            rows: stored[5..].to_vec(),
            packs: vec![],
            rolled: vec![],
            after: vec![],
            stuck: None,
        };
        let (b, head) = base(chain, &cp).unwrap();
        assert_eq!((b.to, b.term, b.at), (Index(5), 2, log[4].at));
        assert_eq!(b.digest, graftyard_raft::digest(&log[4]), "entry 5's digest");
        assert_eq!(b.id_block, Some(block), "the id block entry 3 committed");
        assert_eq!(b.snapshot, vec![snap(Tier::Core).to_string(), snap(Tier::Metadata).to_string()]);
        assert_eq!(head, vec![stored[0].clone(), stored[1].clone()], "entry 1 and the config row 2");
        let sum = |r: &[u8]| Digest(Sha256::digest(r).into());
        assert_eq!(b.head, vec![(Index(1), sum(&stored[0])), (Index(2), sum(&stored[1]))]);
        // The stripped row's digest is the whole entry's, so a base at 4 takes it from the stripped row.
        let at4 = ChainPlan { below: below[..4].to_vec(), first: Index(5), ..cp.clone() };
        assert_eq!(base(chain, &at4).unwrap().0.digest, graftyard_raft::digest(&log[3]));

        let mut p = Plan::default();
        p.chains.insert(chain, cp.clone());
        let install = InstallId(Ulid(42));
        let m = manifest(&p, install, Timestamp(9_000), vec![], &BTreeMap::new(), 1).unwrap();
        assert_eq!(m.chain(chain), Some((Index(7), sum(&stored[6]))));
        assert_eq!(m.base(chain), Some(&b));
        assert!(m.pages.is_empty(), "a snapshot chain goes whole from to + 1, however small the pages");
        let signed = m.sign(&[7; 32]);
        assert!(signed.starts_with(graftyard_release::restore::MANIFEST_DOMAIN_5));
        assert_eq!(RestoreManifest::verify(&signed, &graftyard_release::public_key(&[7; 32])), Ok(m.clone()));
        // The vault holds no entry 1: refused, by name (F303).
        let mut lost = p.clone();
        lost.chains.get_mut(&chain).unwrap().below = Vec::new();
        assert!(
            manifest(&lost, install, Timestamp(9_000), vec![], &BTreeMap::new(), PAGE_BYTES)
                .is_err_and(|e| e.contains("holds no entry 1") && e.contains("F303"))
        );

        // Two `installing` answers, then the rows are taken: the same body each time, rows from 6, the head.
        let mut bodies = Vec::new();
        let (status, v) = post_chain(&chain, &cp, &m, "aa", None, &BTreeMap::new(), None, |b| {
            bodies.push(b.clone());
            if bodies.len() < 3 { (202, json!({ "installing": true })) } else { (200, json!({ "index": 7 })) }
        });
        assert_eq!((status, v["installCalls"].clone()), (200, json!(3)));
        assert!(bodies.windows(2).all(|w| w[0] == w[1]));
        assert_eq!(bodies[0]["from"], json!(6));
        assert_eq!(bodies[0]["rows"], json!(stored[5..].iter().map(|r| hex(r)).collect::<Vec<_>>()));
        assert_eq!(bodies[0]["head"], json!([hex(&stored[0]), hex(&stored[1])]));
    }

    /// Step 4: every revocation-class event past the cutoff becomes the operator command that commits it again, in log
    /// order, and nothing else does (a store, a member added, a team member added, an install). The signing key
    /// rotates: the new key one `kid` above the restored ones, each restored key retired at the cutoff unless it
    /// retired by then. The manifest signs each chain's commands, and nothing for a chain with none.
    #[test]
    fn revocations_past_the_cutoff_are_reapplied_and_the_signing_key_rotates() {
        use graftyard_identity::stateless::SigningSecret;
        use graftyard_identity::{
            AuthzEvent, CredentialEvent, CredentialRef, Ed25519Public, Fingerprint, GrantId, IdentityEvent,
            InstallationId, InstallationRow, Jti, Kid, McpGrant, OrgId, ScopeSet, SessionEvent, SignInMethod, SsoEvent,
            TeamEvent, TeamId, TokenKind, TokensEvent, Url, UserId, WebSessionId, WriteScope, actions_row,
        };
        use graftyard_types::{AccountId, DbId, Ulid};
        use graftyard_vault::restore::{ChainPlan, Plan};
        fn ev<E: serde::Serialize>(i: u64, at: u64, family: u16, evs: Vec<E>) -> Vec<u8> {
            codec::to_bytes(&LogEntry::<E> {
                term: Term(2),
                index: Index(i),
                prev: Digest([0; 32]),
                format: Format { family, version: 1 },
                tiers: TierSet::CORE,
                at: Timestamp(at),
                requests: Default::default(),
                extend: None,
                body: EntryBody::Events(evs.into_iter().collect()),
            })
        }
        let cp = |rows, after| ChainPlan {
            snapshot: vec![],
            below: vec![],
            first: Index(1),
            rows,
            packs: vec![],
            rolled: vec![],
            after,
            stuck: None,
        };
        let (u, v) = (UserId(AccountId(DbId(31))), UserId(AccountId(DbId(32))));
        let key = |b: u8| SigningSecret([b; 32]).public();
        let tok = |i, evs| ev::<TokensEvent>(i, 200_000 + i, 0x11, evs);
        let t0 = ChainId::Tokens(TokenShard(0));
        let t5 = ChainId::Tokens(TokenShard(5));
        let org = ChainId::Authz(AccountId(DbId(40)));
        let mut p = Plan::default();
        // tokens:0 at the cutoff holds kid 1 (live), kid 2 (retired before the cutoff) and kid 3 (retiring after it).
        p.chains.insert(
            t0,
            cp(
                vec![
                    row(1, 1),
                    tok(2, vec![TokensEvent::VerifyingKey { kid: Kid(1), key: key(1), retired: None }]),
                    tok(3, vec![TokensEvent::VerifyingKey { kid: Kid(2), key: key(2), retired: Some(Timestamp(90)) }]),
                    tok(4, vec![TokensEvent::VerifyingKey { kid: Kid(3), key: key(3), retired: Some(Timestamp(500)) }]),
                ],
                vec![],
            ),
        );
        let stored = TokensEvent::Stored {
            hash: [7; 32],
            kind: TokenKind::Pat,
            account: AccountId(DbId(31)),
            scopes: ScopeSet(1),
            expires: None,
        };
        let jti = Jti(Ulid(99));
        p.chains.insert(
            t5,
            cp(
                vec![row(1, 1)],
                vec![
                    tok(2, vec![stored, TokensEvent::Revoked { hash: [8; 32] }]),
                    tok(3, vec![TokensEvent::JtiRevoked { jti, exp: Timestamp(9_000) }]),
                    tok(4, vec![TokensEvent::SshKeyRemoved { fingerprint: Fingerprint([6; 32]) }]),
                    tok(5, vec![TokensEvent::LifeboatRevoked { hash: [5; 32] }]),
                ],
            ),
        );
        let row_at = |i, evs| ev::<AuthzEvent>(i, 200_000 + i, 0x12, evs);
        let inst = InstallationId(DbId(77));
        p.chains.insert(
            org,
            cp(
                vec![row(1, 1)],
                vec![
                    row_at(2, vec![AuthzEvent::Member { user: v, role: None }]),
                    row_at(3, vec![AuthzEvent::Member { user: u, role: Some(graftyard_identity::OrgRole::Member) }]),
                    row_at(4, vec![AuthzEvent::Team(TeamEvent::Member { team: TeamId(DbId(4)), user: u, on: false })]),
                    row_at(5, vec![AuthzEvent::Team(TeamEvent::Member { team: TeamId(DbId(4)), user: v, on: true })]),
                    row_at(
                        6,
                        vec![AuthzEvent::Installation {
                            id: inst,
                            row: Some(InstallationRow { ..actions_row() }),
                            not_before: Timestamp(1),
                        }],
                    ),
                    row_at(7, vec![AuthzEvent::Installation { id: inst, row: None, not_before: Timestamp(2) }]),
                ],
            ),
        );
        // identity:31 past the cutoff: an SSH key unlisted (after its `RemoveSshKey` on tokens:5), a grant revoked, a
        // session ended, and F311's four: a GPG key, an address and a second factor removed and an SSO unlink; and what
        // is not re-applied: a credential added, a grant moved a generation, a session started, a factor spent.
        let id31 = ChainId::Identity(AccountId(DbId(31)));
        let grant = |revoked| IdentityEvent::McpGrant {
            grant: McpGrant {
                id: GrantId(DbId(3)),
                client: Url("https://client.example".into()),
                redirect_hosts: Default::default(),
                generation: 1,
                write: WriteScope::Read,
            },
            revoked,
        };
        let (key6, sess) = (CredentialRef::SshKey(Fingerprint([6; 32])), WebSessionId(Ulid(55)));
        let idr = |i, evs| ev::<IdentityEvent>(i, 200_000 + i, 0x14, evs);
        let addr = graftyard_identity::email::Address::parse("lost@example.com").unwrap();
        p.chains.insert(
            id31,
            cp(
                vec![row(1, 1)],
                vec![
                    idr(
                        2,
                        vec![IdentityEvent::Credential(CredentialEvent::Added { credential: key6, title: "k".into() })],
                    ),
                    idr(3, vec![IdentityEvent::Credential(CredentialEvent::Removed { credential: key6 })]),
                    idr(4, vec![grant(false), grant(true)]),
                    idr(
                        5,
                        vec![IdentityEvent::Session(SessionEvent::Started {
                            id: sess,
                            method: SignInMethod::Password,
                        })],
                    ),
                    idr(6, vec![IdentityEvent::Session(SessionEvent::Ended { id: sess })]),
                    idr(7, vec![IdentityEvent::Gpg(graftyard_identity::gpg::GpgEvent::Removed { key_id: 9 })]),
                    idr(8, vec![IdentityEvent::Sso(SsoEvent::Unlinked { org: OrgId(AccountId(DbId(40))) })]),
                    idr(
                        9,
                        vec![
                            IdentityEvent::Factor(FactorEvent::Spent {
                                id: 2,
                                spend: graftyard_identity::factors::Spend::Step(7),
                            }),
                            IdentityEvent::Factor(FactorEvent::Removed { id: 1 }),
                            IdentityEvent::Factor(FactorEvent::Removed { id: 3 }),
                        ],
                    ),
                    idr(10, vec![IdentityEvent::Email(EmailEvent::Removed(addr.clone()))]),
                ],
            ),
        );
        // repo:50 past the cutoff (F385): collaborator 61 removed, 62 lowered from Admin to Read, 63 removed and
        // re-added at Write, 64 added and 65 raised, and a deploy key deleted; one `RestoreAccess` carries the lowest
        // permission each row gave and the key, and the restored fold decides what moves.
        let repo50 = ChainId::Repo(RepoId(DbId(50)));
        let collab = |w: i64, p| RepoEvent::Collaborator { who: AccountId(DbId(w)), permission: p };
        let rr = |i, evs| ev::<RepoEvent>(i, 200_000 + i, 0x20, evs);
        use graftyard_identity::RepoPermission::{Admin, Read, Write};
        p.chains.insert(
            repo50,
            cp(
                vec![row(1, 1)],
                vec![
                    rr(2, vec![collab(61, None), collab(62, Some(Read))]),
                    rr(3, vec![collab(63, None)]),
                    rr(4, vec![collab(63, Some(Write)), collab(64, Some(Write)), collab(65, Some(Admin))]),
                    rr(5, vec![RepoEvent::DeployKey { fingerprint: Fingerprint([7; 32]), record: None, actor: None }]),
                ],
            ),
        );
        let again = reapply(&p).unwrap();
        let ra: Value = serde_json::from_str(&again[&repo50][0]).unwrap();
        assert_eq!(again[&repo50].len(), 1);
        assert_eq!(
            ra,
            json!({ "restoreAccess": { "cred": { "account": null, "key": null }, "ops": [
                { "DeployKey": { "fingerprint": ([7u8; 32]) } },
                { "Collaborator": { "who": 61, "to": null } },
                { "Collaborator": { "who": 62, "to": "Read" } },
                { "Collaborator": { "who": 63, "to": null } },
                { "Collaborator": { "who": 64, "to": "Write" } },
                { "Collaborator": { "who": 65, "to": "Admin" } },
            ] } })
        );
        let parsed = |c: ChainId| -> Vec<Value> {
            again[&c].iter().map(|s| serde_json::from_str::<Value>(s).unwrap()["op"].clone()).collect()
        };
        let op = json!({ "account": null, "key": null });
        assert!(again[&t5].iter().chain(&again[&org]).all(|s| serde_json::from_str::<Value>(s).unwrap()["cred"] == op));
        assert_eq!(
            parsed(t5),
            vec![
                json!({ "Revoke": { "hash": ([8u8; 32]) } }),
                json!({ "RevokeJti": { "jti": jti, "exp": 9_000 } }),
                json!({ "RemoveSshKey": { "fingerprint": ([6u8; 32]) } }),
            ]
        );
        assert_eq!(
            parsed(org),
            vec![
                json!({ "SetMember": { "user": 32, "role": null } }),
                json!({ "SetTeamMember": { "team": 4, "user": 31, "on": false } }),
                json!({ "Uninstall": { "id": 77 } }),
            ]
        );
        assert!(!again.contains_key(&t0), "nothing past the cutoff on tokens:0");
        assert!(again[&id31].iter().all(|s| serde_json::from_str::<Value>(s).unwrap()["cred"] == op));
        assert_eq!(
            parsed(id31),
            vec![
                json!({ "RemoveCredential": { "credential": { "SshKey": ([6u8; 32]) } } }),
                json!({ "RevokeMcpGrant": { "grant": 3 } }),
                json!({ "SignOut": { "id": sess } }),
                json!({ "RestoreRemove": { "Gpg": { "key_id": 9 } } }),
                json!({ "RestoreRemove": { "SsoLink": { "org": 40 } } }),
                json!({ "RestoreRemove": { "Factor": { "id": 1 } } }),
                json!({ "RestoreRemove": { "Factor": { "id": 3 } } }),
                json!({ "RestoreRemove": { "Email": "lost@example.com" } }),
            ]
        );
        // The unlisting commits only once the key's row is gone from tokens:5, which an earlier class restores.
        assert!(restore_order(&t5) < restore_order(&id31));

        assert_eq!(next_kid(&p), Kid(4));
        let new = SigningSecret([9; 32]);
        let rot: Vec<Value> = rotation(&p, Timestamp(300), &new, Kid(4))
            .unwrap()
            .iter()
            .map(|s| serde_json::from_str(s).unwrap())
            .collect();
        let put = |kid: u32, k: Ed25519Public, retired: Option<u64>| json!({ "cred": op, "op": { "PutVerifyingKey": { "kid": kid, "key": k.0, "retired": retired } } });
        assert_eq!(rot, vec![put(4, new.public(), None), put(1, key(1), Some(300)), put(3, key(3), Some(300))]);
        assert!(rotation(&p, Timestamp(300), &new, Kid(3)).is_err(), "a new kid at or below a restored one");

        let mut all = again.clone();
        all.insert(t0, rotation(&p, Timestamp(300), &new, Kid(4)).unwrap());
        let m = manifest(&p, InstallId(Ulid(42)), Timestamp(300), vec![], &all, PAGE_BYTES).unwrap();
        for c in [t0, t5, org, id31, repo50] {
            assert!(m.reapplies(c, &bytes_of(&all[&c])), "{c}");
        }
        assert!(!m.reapplies(t5, &bytes_of(&again[&org])));
        assert_eq!(m.reapply.len(), 5);
    }

    /// LR-3: what the rows past the cutoff took away stays away, against each chain's state at the cutoff. `Names`: a
    /// suspension and a sign-out-everywhere come back as `PutAccount`, and an unsuspension of an account suspended at
    /// the cutoff does not. `Authz`: an admin's demotion, and a user's and a team's grant removal, in log order, then
    /// an App put again with only the keys and client secrets every later record kept, a deleted App closed, an OAuth
    /// app put again with its kept secrets and a deleted one deleted; an add or promotion past the cutoff is not
    /// re-applied. `Identity`: a password change past the cutoff locks the password.
    #[test]
    fn suspensions_demotions_app_keys_and_password_changes_past_the_cutoff_are_reapplied() {
        use graftyard_identity::{
            AppKey, ClientId, PermissionSet, RsaPublic, SecretHash, Slug, TeamId, UserId, WebSessionId,
        };
        use graftyard_types::{AccountId, DbId, NameShard, RepoId, Ulid};
        use graftyard_vault::restore::{ChainPlan, Plan};
        use smallvec::smallvec;
        fn ev<E: serde::Serialize>(i: u64, at: u64, family: u16, evs: Vec<E>) -> Vec<u8> {
            codec::to_bytes(&LogEntry::<E> {
                term: Term(2),
                index: Index(i),
                prev: Digest([0; 32]),
                format: Format { family, version: 1 },
                tiers: TierSet::CORE,
                at: Timestamp(at),
                requests: Default::default(),
                extend: None,
                body: EntryBody::Events(evs.into_iter().collect()),
            })
        }
        let cp = |rows, after| ChainPlan {
            snapshot: vec![],
            below: vec![],
            first: Index(1),
            rows,
            packs: vec![],
            rolled: vec![],
            after,
            stuck: None,
        };
        let mut p = Plan::default();

        // names:3. At the cutoff A is live, B signed in from 200 on, and C suspended. Past it A is suspended and then
        // unsuspended, B signs out everywhere at 400, and C is unsuspended.
        let (a, b, cc) = (AccountId(DbId(51)), AccountId(DbId(52)), AccountId(DbId(53)));
        let acct = |id, suspended, at| NamesEvent::Account { id, suspended, sessions_not_before: Timestamp(at) };
        let nm = |i, evs| ev::<NamesEvent>(i, 200_000 + i, 0x10, evs);
        let names = ChainId::Names(NameShard(3));
        p.chains.insert(
            names,
            cp(
                vec![row(1, 1), nm(2, vec![acct(a, false, 100), acct(b, false, 200), acct(cc, true, 50)])],
                vec![
                    nm(3, vec![acct(a, true, 100)]),
                    nm(4, vec![acct(b, false, 400)]),
                    nm(5, vec![acct(cc, false, 50)]),
                    nm(6, vec![acct(a, false, 100)]),
                    // D is created after the cutoff, so it is not restored and nothing is re-applied for it.
                    nm(7, vec![acct(AccountId(DbId(54)), true, 900)]),
                ],
            ),
        );

        // authz:60. At the cutoff U is an admin, App X holds keys k1 and k2 and secrets s1 and s2, App Y is live, and
        // OAuth apps O (secrets s1 and s2) and Q are registered.
        let (u, w) = (UserId(AccountId(DbId(31))), UserId(AccountId(DbId(32))));
        let (x, y) = (graftyard_identity::AppId(DbId(71)), graftyard_identity::AppId(DbId(72)));
        let (repo, team) = (RepoId(DbId(81)), TeamId(DbId(4)));
        let key = |n: u8| AppKey { id: DbId(n.into()), public: RsaPublic(vec![n; 4].into()), created: Timestamp(5) };
        let (s1, s2) = (SecretHash([1; 32]), SecretHash([2; 32]));
        let app = |id: graftyard_identity::AppId, keys: Vec<AppKey>, secrets: Vec<SecretHash>| AppRecord {
            id,
            slug: Slug::parse(&format!("app-{}", id.0.0)).unwrap(),
            name: "An App".into(),
            client: ClientId::for_app(id),
            keys: keys.into_iter().collect(),
            permissions: PermissionSet::default(),
            events: smallvec![],
            webhook: None,
            webhook_secret: None,
            client_secrets: secrets.into_iter().collect(),
            callbacks: smallvec![],
            public: true,
        };
        let (o, q) =
            (ClientId::parse("0123456789abcdef0001").unwrap(), ClientId::parse("0123456789abcdef0002").unwrap());
        let oauth = |client, secrets: Vec<SecretHash>| OAuthAppRecord {
            client,
            name: "An OAuth app".into(),
            callbacks: smallvec![],
            client_secrets: secrets.into_iter().collect(),
            device_flow: false,
        };
        let put_app = |r: AppRecord| AuthzEvent::App { app: r.id, record: Some(Box::new(r)) };
        let put_oauth = |r: OAuthAppRecord| AuthzEvent::OAuthApp { client: r.client, record: Some(r) };
        let az = |i, evs| ev::<AuthzEvent>(i, 200_000 + i, 0x12, evs);
        let org = ChainId::Authz(AccountId(DbId(60)));
        p.chains.insert(
            org,
            cp(
                vec![
                    row(1, 1),
                    az(
                        2,
                        vec![
                            AuthzEvent::Member { user: u, role: Some(OrgRole::Admin) },
                            put_app(app(x, vec![key(1), key(2)], vec![s1, s2])),
                            put_app(app(y, vec![key(5)], vec![s1])),
                            put_oauth(oauth(o, vec![s1, s2])),
                            put_oauth(oauth(q, vec![s1])),
                        ],
                    ),
                ],
                vec![
                    az(3, vec![AuthzEvent::Member { user: u, role: Some(OrgRole::Member) }]),
                    // W is added as an admin past the cutoff and demoted: neither comes back.
                    az(4, vec![AuthzEvent::Member { user: w, role: Some(OrgRole::Admin) }]),
                    az(5, vec![AuthzEvent::Member { user: w, role: Some(OrgRole::Member) }]),
                    az(6, vec![put_app(app(x, vec![key(2)], vec![s1, s2]))]),
                    az(7, vec![put_app(app(x, vec![key(2), key(3)], vec![s2]))]),
                    az(8, vec![AuthzEvent::App { app: y, record: None }]),
                    az(
                        9,
                        vec![
                            AuthzEvent::Grant {
                                repo,
                                grantee: w,
                                permission: Some(graftyard_identity::RepoPermission::Write),
                            },
                            AuthzEvent::Grant { repo, grantee: u, permission: None },
                            AuthzEvent::TeamGrant { repo, team, permission: None },
                        ],
                    ),
                    az(10, vec![put_oauth(oauth(o, vec![s2, SecretHash([3; 32])]))]),
                    az(11, vec![AuthzEvent::OAuthApp { client: q, record: None }]),
                ],
            ),
        );

        // identity:51: a password set before the cutoff and changed past it, and a session ended past it.
        let id51 = ChainId::Identity(a);
        let pw = |h: &str| IdentityEvent::Credential(CredentialEvent::Password { hash: Secret(h.into()) });
        let sess = WebSessionId(Ulid(55));
        let idr = |i, evs| ev::<IdentityEvent>(i, 200_000 + i, 0x14, evs);
        p.chains.insert(
            id51,
            cp(
                vec![row(1, 1), idr(2, vec![pw("$pbkdf2-sha256$old")])],
                vec![
                    idr(3, vec![pw("$pbkdf2-sha256$new")]),
                    idr(4, vec![IdentityEvent::Session(SessionEvent::Ended { id: sess })]),
                ],
            ),
        );

        let again = reapply(&p).unwrap();
        assert_eq!(again.keys().copied().collect::<Vec<_>>(), vec![org, id51, names]);
        let op = json!({ "account": null, "key": null });
        assert!(again.values().flatten().all(|s| serde_json::from_str::<Value>(s).unwrap()["cred"] == op));
        let parsed = |c: ChainId| -> Vec<Value> {
            again[&c].iter().map(|s| serde_json::from_str::<Value>(s).unwrap()["op"].clone()).collect()
        };
        assert_eq!(
            parsed(names),
            vec![
                json!({ "PutAccount": { "id": 51, "suspended": true, "sessions_not_before": 100 } }),
                json!({ "PutAccount": { "id": 52, "suspended": false, "sessions_not_before": 400 } }),
            ]
        );
        let kept_x = serde_json::to_value(app(x, vec![key(2)], vec![s2])).unwrap();
        let kept_o = serde_json::to_value(oauth(o, vec![s2])).unwrap();
        assert_eq!(
            parsed(org),
            vec![
                json!({ "SetMember": { "user": 31, "role": "Member" } }),
                json!({ "SetGrant": { "repo": 81, "user": 31, "permission": null } }),
                json!({ "SetTeamGrant": { "repo": 81, "team": 4, "permission": null } }),
                json!({ "PutApp": { "record": kept_x } }),
                json!({ "CloseApp": { "app": 72 } }),
                json!({ "PutOAuthApp": { "record": kept_o } }),
                json!({ "DeleteOAuthApp": { "client": "0123456789abcdef0002" } }),
            ]
        );
        assert_eq!(
            parsed(id51),
            vec![json!({ "SignOut": { "id": sess } }), json!({ "SetPassword": { "hash": "!restore" } })]
        );
        assert!(!graftyard_identity::password::verify_password("", "!restore"));
    }

    /// F239: a rerun posts only the chains the last run's report does not show at their index under the same signed
    /// manifest, then opens only the chains it does not show opened; `--all` posts every chain. Run 1: two of five
    /// chains answer 503, so no chain opens. Run 2: exactly those two, then all five opened, one of which answers 503.
    /// Run 3: that one's open alone. Run 4 (`--all`): all five, twice. Run 5, with a sixth chain in the vault and so
    /// another manifest: all six, twice.
    #[test]
    fn a_rerun_posts_only_the_chains_not_at_their_index_and_all_posts_every_one() {
        use std::sync::{Arc, Mutex};

        use graftyard_release::{RestoreFrom, RestoreSource};
        use graftyard_types::NameShard;

        use crate::genesis::tests::{install_toml, key_file};
        let dir = scratch();
        let vault = dir.join("vault");
        let chains = [
            ChainId::Ids,
            ChainId::Names(NameShard(5)),
            ChainId::Tokens(TokenShard(3)),
            ChainId::Tokens(TokenShard(5)),
            ChainId::Tokens(TokenShard(6)),
        ];
        let o = ExportObject {
            batch: ChangeBatch { minute: 1, seq: 0, chains: chains.iter().map(|c| (*c, Index(1))).collect() },
            entries: chains.iter().map(|c| (*c, Index(1), vec![row(1, 60_000)])).collect(),
        };
        fs::create_dir_all(vault.join("feed/000000000001")).unwrap();
        fs::write(vault.join("feed/000000000001/0000000000"), export::encode_object(&o)).unwrap();
        fs::create_dir_all(vault.join(STATE_KEY).parent().unwrap()).unwrap();
        fs::write(vault.join(STATE_KEY), VaultState::default().encode()).unwrap();
        // The new install's restore genesis to a cutoff past every row, signed with its customer key.
        let customer = [7; 32];
        let config = install_toml(&dir, &customer);
        let unsigned = dir.join("restore.unsigned");
        let from = RestoreFrom { source: RestoreSource::Vault { account: "v".into() }, cutoff: Timestamp(120_000) };
        let args = crate::genesis::GenesisArgs {
            out: &unsigned,
            release_key: &key_file(&dir, "release.pub", &[3; 32], true),
            vendor_key: None,
            sites: None,
            offline_keys: true,
            restore: Some(from),
        };
        crate::genesis::genesis(&config, args).unwrap();
        let (genesis, key) = (dir.join("restore.signed"), key_file(&dir, "customer.key", &customer, false));
        crate::genesis::sign(&unsigned, &genesis, &key, None).unwrap();
        // The edge: what each call posted, and a 503 for the chains `fail` names on the pass it names.
        type Fail = Vec<(&'static str, bool)>;
        let fail: Arc<Mutex<Fail>> = Arc::new(Mutex::new(vec![("names:5", false), ("tokens:5", false)]));
        let posted: Arc<Mutex<Vec<(String, bool)>>> = Arc::default();
        let (f, p) = (fail.clone(), posted.clone());
        let (url, _seen) = serve(64, move |s| {
            let b: Value = serde_json::from_slice(&s.body).unwrap();
            let (c, open) = (b["chain"].as_str().unwrap().to_string(), !b["open"].is_null());
            p.lock().unwrap().push((c.clone(), open));
            if f.lock().unwrap().contains(&(c.as_str(), open)) {
                return (503, json!({ "chain": c, "index": 1, "fed": [] }).to_string());
            }
            (
                200,
                json!({ "chain": c, "index": 1, "leader": 0, "held": false, "opened": open.then_some(true) })
                    .to_string(),
            )
        });
        let out = dir.join("restore-apply.json");
        let apply_run = |all: bool| {
            posted.lock().unwrap().clear();
            let o = ApplyOpts {
                genesis: &genesis,
                key: &key,
                edge: Some(&url),
                out: &out,
                tokens: false,
                mint_key: None,
                open: true,
                page_bytes: PAGE_BYTES,
                all,
            };
            let r = apply(&config, &Source::Dir(vault.clone()), &o);
            let mut sent = posted.lock().unwrap().clone();
            sent.sort();
            (r, sent)
        };
        let both = |names: &[&str], open: bool| names.iter().map(|c| (c.to_string(), open)).collect::<Vec<_>>();
        let every = ["ids", "names:5", "tokens:3", "tokens:5", "tokens:6"];
        let (r, sent) = apply_run(false);
        assert!(r.is_err_and(|e| e.contains("2 of 5 chains")));
        assert_eq!(sent, both(&every, false), "run 1 posts every chain and opens none");
        *fail.lock().unwrap() = vec![("tokens:3", true)];
        let (r, sent) = apply_run(false);
        assert!(r.is_err_and(|e| e.contains("1 of 5 chains")));
        let mut want = both(&["names:5", "tokens:5"], false);
        want.extend(both(&every, true));
        want.sort();
        assert_eq!(sent, want, "run 2 posts the two not at their index, then opens all five");
        fail.lock().unwrap().clear();
        let (r, sent) = apply_run(false);
        r.unwrap();
        assert_eq!(sent, both(&["tokens:3"], true), "run 3 opens only the one not opened");
        let report: Value = serde_json::from_slice(&fs::read(&out).unwrap()).unwrap();
        for c in every {
            assert_eq!(report[c]["answer"]["opened"], json!(true), "{c} stays in the report as opened");
        }
        let (r, sent) = apply_run(true);
        r.unwrap();
        let mut want = both(&every, false);
        want.extend(both(&every, true));
        want.sort();
        assert_eq!(sent, want, "--all posts and opens every chain");
        let six = ChainId::Tokens(TokenShard(7));
        let o = ExportObject {
            batch: ChangeBatch { minute: 1, seq: 1, chains: vec![(six, Index(1))] },
            entries: vec![(six, Index(1), vec![row(1, 60_000)])],
        };
        fs::write(vault.join("feed/000000000001/0000000001"), export::encode_object(&o)).unwrap();
        let (r, sent) = apply_run(false);
        r.unwrap();
        let mut want = both(&every, false);
        want.extend(both(&every, true));
        want.extend([("tokens:7".to_string(), false), ("tokens:7".to_string(), true)]);
        want.sort();
        assert_eq!(sent, want, "under another manifest the last report counts for nothing");
        fs::remove_dir_all(&dir).unwrap();
    }

    /// `restore-pages`: a chain over the page size goes in pages, each ending at a row the manifest signed, with entry 1
    /// and the last config row ending pages of their own so every page can carry them; a rerun skips the pages every
    /// voter holds and always sends the last, which alone carries the open statement.
    #[test]
    fn a_large_chain_goes_in_signed_pages_and_a_rerun_skips_what_every_voter_holds() {
        use graftyard_types::{PlacementName, PlacementRecord, SiteId};
        use graftyard_vault::restore::{ChainPlan, Plan};
        let chain = ChainId::Tokens(TokenShard(3));
        let rec = PlacementRecord {
            name: PlacementName::Tri,
            sites: [SiteId(0), SiteId(1), SiteId(2)].into_iter().collect(),
            home: SiteId(0),
            generation: 1,
            moving_from: None,
            at: Timestamp(5),
        };
        let mut rows = vec![codec::to_bytes(&graftyard_raft::bootstrap::<()>(chain, &rec).unwrap())];
        rows.extend((2..=10).map(|i| row(i, 100 + i)));
        // Row 4 is the last config: a copy of entry 1's body at index 4.
        let mut cfg = graftyard_raft::bootstrap::<()>(chain, &rec).unwrap();
        cfg.index = Index(4);
        rows[3] = codec::to_bytes(&cfg);
        let size = rows[1].len();
        // Whole when the rows fit; otherwise cut at 1 and at the config row 4, then about two rows a page.
        assert_eq!(page_ends(&rows, usize::MAX), vec![10]);
        assert_eq!(page_ends(&rows, 2 * size), vec![1, 3, 4, 6, 8, 10]);
        // A page big enough to hold rows 2 to 5 still ends at the config row, so later pages can carry it alone.
        assert!(page_ends(&rows, rows[3].len() + 3 * size).contains(&4));
        let ends = page_ends(&rows, 2 * size);
        let mut p = Plan::default();
        let cp = ChainPlan {
            snapshot: vec![],
            below: vec![],
            first: Index(1),
            rows: rows.clone(),
            packs: vec![],
            rolled: vec![],
            after: vec![],
            stuck: None,
        };
        p.chains.insert(chain, cp.clone());
        let m = manifest(&p, InstallId(graftyard_types::Ulid(42)), Timestamp(500), vec![], &BTreeMap::new(), 2 * size)
            .unwrap();
        let pages = &m.pages[0].1;
        assert_eq!(pages.config, Index(4));
        assert_eq!(pages.ends.iter().map(|(i, _)| i.0).collect::<Vec<_>>(), ends[..ends.len() - 1]);
        for (i, d) in &pages.ends {
            assert_eq!(*d, Digest(Sha256::digest(&rows[i.0 as usize - 1]).into()), "page end {}", i.0);
        }
        let whole =
            manifest(&p, InstallId(graftyard_types::Ulid(42)), Timestamp(500), vec![], &BTreeMap::new(), PAGE_BYTES);
        assert!(whole.unwrap().pages.is_empty(), "a chain that fits is posted whole, with no page ends");
        // A fresh install: every page in order, each with the head, the open statement on the last alone.
        let run = |held: u64| {
            let mut sent = Vec::new();
            let r = post_chain(&chain, &cp, &m, "aa", None, &BTreeMap::new(), Some("open"), |b| {
                let from = b["from"].as_u64().unwrap();
                let n = b["rows"].as_array().unwrap().len() as u64;
                assert_eq!(b["head"], json!([hex(&rows[0]), hex(&rows[3])]), "every page carries the head");
                assert_eq!(b["rows"][0], json!(hex(&rows[from as usize - 1])), "page from {from}");
                sent.push((from, from + n - 1, b["open"].as_str().map(String::from)));
                let end = from + n - 1;
                let h = held.max(end);
                if end == 10 {
                    (200, json!({ "index": 10 }))
                } else {
                    (202, json!({ "fed": [{ "held": h }, { "held": h + 1 }] }))
                }
            });
            (r.0, sent)
        };
        let (status, sent) = run(0);
        assert_eq!(status, 200);
        let open = Some("open".to_string());
        assert_eq!(
            sent,
            vec![(1, 1, None), (2, 3, None), (4, 4, None), (5, 6, None), (7, 8, None), (9, 10, open.clone())]
        );
        // A rerun on voters that all hold 7: the first page, then on from the page past 7.
        let (_, sent) = run(7);
        assert_eq!(sent, vec![(1, 1, None), (7, 8, None), (9, 10, open.clone())]);
        // Voters that hold the whole chain: the first page and the last.
        let (_, sent) = run(10);
        assert_eq!(sent, vec![(1, 1, None), (9, 10, open)]);
    }

    #[test]
    fn a_cutoff_is_ms_or_an_rfc3339_utc_time() {
        assert_eq!(parse_cutoff("1800000000123"), Ok(Timestamp(1_800_000_000_123)));
        assert_eq!(parse_cutoff("1970-01-01T00:00:00Z"), Ok(Timestamp(0)));
        assert_eq!(parse_cutoff("2024-03-01T00:00:00Z"), Ok(Timestamp(1_709_251_200_000)));
        assert_eq!(parse_cutoff("2026-12-03T09:30:15Z"), Ok(Timestamp(1_796_290_215_000)));
        for bad in ["2026-12-03 09:30:15", "2026-13-03T09:30:15Z", "2026-12-03T09:30:15+01:00", "yesterday"] {
            assert!(parse_cutoff(bad).is_err(), "{bad}");
        }
    }

    /// Step 3's copy: a pack whose vault bytes match the row's `PackRef` is put create-only into every site bucket,
    /// SigV4-signed with its SHA-256, then its `Committed` marker with the restored chain and the index of the row that
    /// names it; a pack missing from the vault, or whose vault bytes are not the ones named, is put nowhere and holds
    /// its chain; a pack only one region took holds it too.
    #[test]
    fn packs_are_copied_checked_and_marked_and_a_chain_with_a_missing_one_is_held() {
        use graftyard_git::pack::PackId;
        use graftyard_types::{DbId, NetworkId, RepoId, Ulid};
        use graftyard_vault::restore::ChainPlan;
        let dir = scratch();
        let vault = dir.join("vault");
        let net = NetworkId(DbId(77));
        let (good, wrong, gone) = (b"PACK good".to_vec(), b"PACK the vaults!".to_vec(), b"PACK never".to_vec());
        let need = |id: u128, b: &[u8], index: u64| PackNeed {
            network: net,
            id: PackId(Ulid(id)),
            checksum: Digest(Sha256::digest(b).into()),
            bytes: b.len() as u64,
            index: Index(index),
        };
        let put = |n: &PackNeed, b: &[u8]| {
            let p = vault.join(R2Key::Pack { network: n.network, id: n.id }.to_string());
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, b).unwrap();
        };
        let (a, b, c) = (need(1, &good, 3), need(2, b"PACK of the row!", 4), need(3, &gone, 5));
        put(&a, &good);
        put(&b, &wrong);
        let (ok, bad) = (ChainId::Repo(RepoId(DbId(77))), ChainId::Repo(RepoId(DbId(78))));
        let plan = |packs, rolled| ChainPlan {
            snapshot: vec![],
            below: vec![],
            first: Index(1),
            rows: vec![],
            packs,
            rolled,
            after: vec![],
            stuck: None,
        };
        let cp = |packs| plan(packs, vec![]);
        let mut p = Plan::default();
        p.chains.insert(ok, cp(vec![a.clone()]));
        p.chains.insert(bad, cp(vec![b.clone(), c.clone()]));
        // A pack a restored roll consumed, which the source lacks (a lifeboat never pulls one): its produced pack serves
        // it, so the chain is not held. The same pack not consumed holds `bad` above.
        let rolled = ChainId::Repo(RepoId(DbId(79)));
        let d = need(4, b"PACK rolled away", 6);
        p.chains.insert(rolled, plan(vec![d.clone()], vec![d.id]));
        // Three buckets: the good pack and its marker, one each, then nothing else.
        let (url, seen) = serve(6, |_| (200, String::new()));
        let sites = |url: &str| Sites {
            s3: S3 {
                endpoint: url.into(),
                bucket: String::new(),
                key_id: "k".into(),
                secret: "s".into(),
                region: "auto".into(),
            },
            buckets: vec![
                (SiteId(0), Region::Enam, "b0".into()),
                (SiteId(1), Region::Weur, "b1".into()),
                (SiteId(2), Region::Apac, "b2".into()),
            ],
        };
        let (held, _, copied) = copy_packs(&p, &Source::Dir(vault.clone()), &sites(&url)).unwrap();
        assert_eq!(copied, 1);
        assert_eq!(held.keys().copied().collect::<Vec<_>>(), vec![bad]);
        assert!(held[&bad][0].contains("not the bytes the row's PackRef names"), "{:?}", held[&bad]);
        assert!(held[&bad][1].contains("is not in the vault"), "{:?}", held[&bad]);
        let reqs: Vec<_> = (0..6).map(|_| seen.recv().unwrap()).collect();
        let key = R2Key::Pack { network: net, id: a.id }.to_string();
        for (i, r) in reqs[..3].iter().enumerate() {
            assert_eq!(r.line, format!("PUT /b{i}/{key} HTTP/1.1"));
            assert_eq!(r.body, good);
            let h = |k: &str| r.headers.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
            assert_eq!(h("if-none-match"), Some("*"));
            assert_eq!(h("x-amz-content-sha256"), Some(a.checksum.hex().as_str()));
            assert!(h("authorization").is_some_and(|v| v.contains("if-none-match;x-amz-checksum-sha256")));
        }
        for (i, r) in reqs[3..].iter().enumerate() {
            assert_eq!(r.line, format!("PUT /b{i}/committed/pack/77/{} HTTP/1.1", a.id));
            let m: Marker = serde_json::from_slice(&r.body).unwrap();
            assert_eq!(m, Marker { chain: ok, index: Index(3), checksum: a.checksum, bytes: a.bytes });
            let h = |k: &str| r.headers.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
            assert_eq!(h("x-amz-meta-chain"), Some("repo:77".into()));
            assert_eq!(h("x-amz-meta-index"), Some("3".into()));
        }
        // Only enam's two buckets take it: one region, so the chain is held and no marker is written.
        let mut p1 = Plan::default();
        p1.chains.insert(ok, cp(vec![a.clone()]));
        let (url, seen) = serve(3, |s| (if s.line.contains("/b2/") { 500 } else { 200 }, String::new()));
        let mut one = sites(&url);
        one.buckets[1].1 = Region::Enam;
        let (held, _, copied) = copy_packs(&p1, &Source::Dir(vault.clone()), &one).unwrap();
        assert_eq!((copied, held[&ok].len()), (0, 1));
        assert!(held[&ok][0].contains("in 1 regions"), "{:?}", held[&ok]);
        assert_eq!((0..3).filter_map(|_| seen.recv().ok()).filter(|r| r.line.contains("committed/")).count(), 0);
        // F317: an `Eu2w` owner on [1, 0, 2] (site 2 its Witness), named by the plan's `Names` rows: the pack and its
        // marker go to buckets 1 and 0 only, never to the Witness site's bucket 2.
        use graftyard_raft::{Format, Term, TierSet, codec};
        let owner = AccountId(DbId(5));
        let eu = graftyard_types::PlacementRecord {
            name: graftyard_types::PlacementName::Eu2w,
            sites: [SiteId(1), SiteId(0), SiteId(2)].into_iter().collect(),
            home: SiteId(1),
            generation: 1,
            moving_from: None,
            at: Timestamp(1),
        };
        let names_row = codec::to_bytes(&LogEntry::<NamesEvent> {
            term: Term(1),
            index: Index(1),
            prev: Digest([0; 32]),
            format: Format { family: 0x10, version: 4 },
            tiers: TierSet::CORE,
            at: Timestamp(60_000),
            requests: Default::default(),
            extend: None,
            body: EntryBody::Events(
                [NamesEvent::Placement { owner, record: eu }, NamesEvent::RepoOwner { repo: RepoId(DbId(77)), owner }]
                    .into_iter()
                    .collect(),
            ),
        });
        let mut p2 = Plan::default();
        p2.chains.insert(ok, cp(vec![a.clone()]));
        p2.chains
            .insert(ChainId::Names(graftyard_types::NameShard(3)), ChainPlan { rows: vec![names_row], ..cp(vec![]) });
        let (url, seen) = serve(4, |_| (200, String::new()));
        let (held, _, copied) = copy_packs(&p2, &Source::Dir(vault.clone()), &sites(&url)).unwrap();
        assert_eq!((copied, held.len()), (1, 0), "{held:?}");
        let lines: Vec<String> = (0..4).map(|_| seen.recv().unwrap().line).collect();
        assert!(lines.iter().all(|l| !l.contains("/b2/")), "the Witness site's bucket took nothing: {lines:?}");
        assert_eq!(lines.iter().filter(|l| l.contains("/b0/") || l.contains("/b1/")).count(), 4, "{lines:?}");
        // F320: the same network's pack named by a fork's chain, `repo:90`, whose owner is `Tri` on [2, 1, 0]: the
        // network root's `Eu2w` record places it, so bucket 2 still takes nothing (the fork owner's would put it there).
        let tri_owner = AccountId(DbId(6));
        let tri = graftyard_types::PlacementRecord {
            name: graftyard_types::PlacementName::Tri,
            sites: [SiteId(2), SiteId(1), SiteId(0)].into_iter().collect(),
            home: SiteId(2),
            generation: 1,
            moving_from: None,
            at: Timestamp(1),
        };
        let fork = ChainId::Repo(RepoId(DbId(90)));
        let fork_row = codec::to_bytes(&LogEntry::<NamesEvent> {
            term: Term(1),
            index: Index(2),
            prev: Digest([0; 32]),
            format: Format { family: 0x10, version: 4 },
            tiers: TierSet::CORE,
            at: Timestamp(60_000),
            requests: Default::default(),
            extend: None,
            body: EntryBody::Events(
                [
                    NamesEvent::Placement { owner: tri_owner, record: tri },
                    NamesEvent::ForkOwner { repo: RepoId(DbId(90)), owner: tri_owner, network: net },
                ]
                .into_iter()
                .collect(),
            ),
        });
        let mut p3 = p2.clone();
        p3.chains.remove(&ok);
        p3.chains.insert(fork, cp(vec![a.clone()]));
        p3.chains.get_mut(&ChainId::Names(graftyard_types::NameShard(3))).unwrap().rows.push(fork_row);
        let (url, seen) = serve(4, |_| (200, String::new()));
        let (held, _, copied) = copy_packs(&p3, &Source::Dir(vault), &sites(&url)).unwrap();
        assert_eq!((copied, held.len()), (1, 0), "{held:?}");
        let lines: Vec<String> = (0..4).map(|_| seen.recv().unwrap().line).collect();
        assert!(lines.iter().all(|l| !l.contains("/b2/")), "a fork's chain places by its network's root: {lines:?}");
        fs::remove_dir_all(&dir).unwrap();
    }
}

#[cfg(test)]
mod kept_tests {
    use graftyard_fold::LogArchived;
    use graftyard_identity::{IDENTITY_FORMAT_V16, IdentityEvent, IdentityFold};
    use graftyard_raft::{EntryBody, GroupFold, LogEntry, Term, TierSet, bootstrap, codec, digest};
    use graftyard_types::{
        AccountId, ChainId, DbId, Digest, Index, PlacementName, PlacementRecord, Region, SiteId, Tier, Timestamp,
    };
    use graftyard_vault::restore::{ChainPlan, Plan};

    use super::*;
    use crate::genesis::tests::serve;

    /// An `Identity` chain as a kept leader leaves it: entry 1, `CountsCursor` rows at 2 to 4, a snapshot of the fold
    /// at 3 and the range 1..=3 toward it, then one more cursor at 7 past the snapshot. The snapshot's fold is the one
    /// at 3 (cursor 3), not the chain's last (cursor 7), and each object's digest is its key's.
    fn chain(a: AccountId) -> (ChainId, Vec<Vec<u8>>, Vec<u8>, Vec<u8>) {
        let c = ChainId::Identity(a);
        let rec = PlacementRecord {
            name: PlacementName::Tri,
            sites: [SiteId(0), SiteId(1), SiteId(2)].into_iter().collect(),
            home: SiteId(0),
            generation: 1,
            moving_from: None,
            at: Timestamp(1_000),
        };
        let mut rows: Vec<LogEntry<IdentityEvent>> = vec![bootstrap(c, &rec).unwrap()];
        let push = |rows: &mut Vec<LogEntry<IdentityEvent>>, evs: Vec<IdentityEvent>| {
            let prev = rows.last().unwrap();
            let e = LogEntry {
                term: Term(2),
                index: Index(prev.index.0 + 1),
                prev: digest(prev),
                format: IDENTITY_FORMAT_V16,
                tiers: TierSet::CORE,
                at: Timestamp(1_000 + 10 * (prev.index.0 + 1)),
                requests: Default::default(),
                extend: None,
                body: EntryBody::Events(evs),
            };
            rows.push(e);
        };
        for i in 2..=4 {
            push(&mut rows, vec![IdentityEvent::CountsCursor(Index(i))]);
        }
        let mut gf = GroupFold::new(IdentityFold::new(a));
        for e in &rows[..3] {
            gf.apply(e);
        }
        let to_at = rows[2].at;
        let snap = graftyard_fold::kept_snapshot_bytes(to_at, gf.config(), gf.id_block(), &codec::to_bytes(&gf.fold));
        let stored: Vec<Vec<u8>> = rows.iter().map(codec::to_bytes).collect();
        let range: Vec<(Index, Timestamp, Vec<u8>)> =
            (0..3).map(|n| (rows[n].index, rows[n].at, stored[n].clone())).collect();
        let (arch, made) = graftyard_git::log_archive::archive_object(c, &range).unwrap();
        let sum = |b: &[u8]| Digest(Sha256::digest(b).into());
        let named = [
            LogArchived::Snapshot { chain: c, to: Index(3), to_at, digest: sum(&snap) },
            LogArchived::Range {
                chain: c,
                from: Index(1),
                to: Index(3),
                from_at: rows[0].at,
                to_at,
                digest: made.digest,
                snapshot: Index(3),
            },
        ];
        push(&mut rows, named.iter().cloned().map(IdentityEvent::Archived).collect());
        push(&mut rows, vec![IdentityEvent::CountsCursor(Index(7))]);
        (c, rows.iter().map(codec::to_bytes).collect(), snap, arch)
    }

    fn plan(rows: Vec<Vec<u8>>) -> ChainPlan {
        ChainPlan {
            snapshot: vec![],
            below: vec![],
            first: Index(1),
            rows,
            packs: vec![],
            rolled: vec![],
            after: vec![],
            stuck: None,
        }
    }

    /// F413: a restored kept chain's archive and snapshot objects, which only the source's buckets held, are rebuilt
    /// from its rows byte for byte under the keys its `Archived` rows name, and put create-only in its owner's
    /// content buckets. A row that changes the rebuilt bytes holds the chain, and `apply` does not post it.
    #[test]
    fn a_kept_chains_objects_are_rebuilt_from_its_rows_and_a_wrong_one_holds_it() {
        let a = AccountId(DbId(31));
        let (c, rows, snap, arch) = chain(a);
        let got = kept(c, &plan(rows.clone())).unwrap();
        let want = vec![
            (
                R2Key::Snapshot {
                    chain: c,
                    tier: Tier::Core,
                    from: Index(0),
                    to: Index(3),
                    digest: Digest(Sha256::digest(&snap).into()),
                }
                .to_string(),
                snap,
            ),
            (
                R2Key::Archive { chain: c, from: Index(1), to: Index(3), digest: Digest(Sha256::digest(&arch).into()) }
                    .to_string(),
                arch,
            ),
        ];
        assert_eq!(got, want);
        // A chain with no `Archived` row, or no kept family, owes nothing.
        assert_eq!(kept(c, &plan(rows[..4].to_vec())).unwrap(), vec![]);
        assert_eq!(kept(ChainId::Repo(graftyard_types::RepoId(DbId(9))), &plan(vec![])).unwrap(), vec![]);
        // Row 2 changed after the leader wrote the objects: both rebuild to other bytes than their keys name.
        let mut bad = rows.clone();
        let mut e: LogEntry<IdentityEvent> = codec::from_bytes(&bad[1]).unwrap();
        e.body = EntryBody::Events(vec![IdentityEvent::CountsCursor(Index(99))]);
        bad[1] = codec::to_bytes(&e);
        assert!(kept(c, &plan(bad.clone())).unwrap_err().contains("is not its key's digest"));
        // Rows that start past entry 1 cannot rebuild a range from 1.
        let late = ChainPlan { first: Index(2), rows: rows[1..].to_vec(), ..plan(vec![]) };
        assert!(kept(c, &late).unwrap_err().contains("starts at entry 2"));
        // `copy_packs`: the two objects go to the owner's content buckets (`Eu2w` on [1, 0, 2]: sites 1 and 0, never
        // the Witness site 2), create-only; the wrong chain is held, unposted, and nothing of it is put.
        let eu = PlacementRecord {
            name: PlacementName::Eu2w,
            sites: [SiteId(1), SiteId(0), SiteId(2)].into_iter().collect(),
            home: SiteId(1),
            generation: 1,
            moving_from: None,
            at: Timestamp(1),
        };
        let names = codec::to_bytes(&LogEntry::<graftyard_identity::NamesEvent> {
            term: Term(1),
            index: Index(1),
            prev: Digest([0; 32]),
            format: graftyard_raft::Format { family: 0x10, version: 4 },
            tiers: TierSet::CORE,
            at: Timestamp(1),
            requests: Default::default(),
            extend: None,
            body: EntryBody::Events(vec![graftyard_identity::NamesEvent::Placement { owner: a, record: eu }]),
        });
        let other = ChainId::Identity(AccountId(DbId(32)));
        let mut p = Plan::default();
        p.chains.insert(c, plan(rows));
        p.chains.insert(other, plan(bad));
        p.chains.insert(ChainId::Names(graftyard_types::NameShard(0)), plan(vec![names]));
        let (url, seen) = serve(4, |_| (200, String::new()));
        let sites = Sites {
            s3: S3 {
                endpoint: url,
                bucket: String::new(),
                key_id: "k".into(),
                secret: "s".into(),
                region: "auto".into(),
            },
            buckets: vec![
                (SiteId(0), Region::Enam, "b0".into()),
                (SiteId(1), Region::Weur, "b1".into()),
                (SiteId(2), Region::Apac, "b2".into()),
            ],
        };
        let dir = crate::genesis::tests::scratch();
        let (held, unposted, copied) = copy_packs(&p, &Source::Dir(dir.clone()), &sites).unwrap();
        assert_eq!(copied, 0);
        assert_eq!(held.keys().copied().collect::<Vec<_>>(), vec![other]);
        assert_eq!(unposted.into_iter().collect::<Vec<_>>(), vec![other]);
        let puts: Vec<_> = (0..4).map(|_| seen.recv().unwrap()).collect();
        for ((key, body), pair) in want.iter().zip(puts.chunks(2)) {
            for (b, r) in ["b0", "b1"].iter().zip(pair) {
                assert_eq!(r.line, format!("PUT /{b}/{} HTTP/1.1", key.replace(':', "%3A")));
                assert_eq!(&r.body, body);
                assert!(r.headers.iter().any(|(k, v)| k == "if-none-match" && v == "*"));
            }
        }
        fs::remove_dir_all(&dir).ok();
    }
}

#[cfg(test)]
mod repo_archive_tests {
    use graftyard_git::log_archive::archive_object_in;
    use graftyard_git::pack::PackRef;
    use graftyard_git::repo::{REPO_FORMAT_V1, RepoEvent};
    use graftyard_raft::{EntryBody, LogEntry, Term, TierSet, bootstrap, codec, digest};
    use graftyard_types::{DbId, PlacementName, PlacementRecord, RequestId, SiteId, Ulid};
    use graftyard_vault::restore::ChainPlan;

    use super::*;

    /// F418: a restored repository chain's archive objects, which only the source's buckets held, are rebuilt from the
    /// vault's rows as the source's leader wrote them: a whole range in `ARCHIVE_FORMAT`, and a range written with
    /// inline GC on in `ARCHIVE_FORMAT_STRIPPED` from rows the vault holds whole or stripped, with the inline packs of
    /// the whole ones first. A range whose rows changed holds the chain; one below a snapshot without rows is skipped.
    #[test]
    fn a_repo_chains_whole_and_stripped_archives_are_rebuilt_from_its_rows() {
        let c = ChainId::Repo(RepoId(DbId(902_778)));
        let rec = PlacementRecord {
            name: PlacementName::Tri,
            sites: [SiteId(0), SiteId(1), SiteId(2)].into_iter().collect(),
            home: SiteId(0),
            generation: 1,
            moving_from: None,
            at: Timestamp(1_000),
        };
        let mut log: Vec<LogEntry<RepoEvent>> = vec![bootstrap(c, &rec).unwrap()];
        let push = |log: &mut Vec<LogEntry<RepoEvent>>, body| {
            let prev = log.last().unwrap();
            let e = LogEntry {
                term: Term(2),
                index: Index(prev.index.0 + 1),
                prev: digest(prev),
                format: REPO_FORMAT_V1,
                tiers: TierSet::CORE,
                at: Timestamp(2_000 + prev.index.0),
                requests: Default::default(),
                extend: None,
                body,
            };
            log.push(e);
        };
        let refs = |k: u8| {
            EntryBody::Events(vec![RepoEvent::Refs {
                push: RequestId(Ulid(u128::from(k))),
                actor: None,
                updates: Vec::new(),
                pack: Some(PackRef::Inline(format!("PACK inline {k}").into_bytes())),
            }])
        };
        push(&mut log, EntryBody::Noop);
        push(&mut log, refs(3));
        push(&mut log, refs(4));
        let stored: Vec<Vec<u8>> = log.iter().map(codec::to_bytes).collect();
        let range = |lo: usize, hi: usize| -> Vec<(Index, Timestamp, Vec<u8>)> {
            (lo..=hi).map(|i| (log[i - 1].index, log[i - 1].at, stored[i - 1].clone())).collect()
        };
        // The source's leader: 1..=2 whole, then 3..=4 with inline GC on, its packs put first.
        let ((whole, wa), none) = archive_object_in(c, &range(1, 2), false).unwrap();
        let ((cut, ca), puts) = archive_object_in(c, &range(3, 4), true).unwrap();
        assert!(none.is_empty());
        assert_eq!(puts.len(), 2);
        push(&mut log, EntryBody::Events(vec![RepoEvent::Archived(wa.clone()), RepoEvent::Archived(ca.clone())]));
        push(&mut log, EntryBody::Noop);
        let mut rows: Vec<Vec<u8>> = log.iter().map(codec::to_bytes).collect();
        let plan = |rows: Vec<Vec<u8>>| ChainPlan {
            snapshot: vec![],
            below: vec![],
            first: Index(1),
            rows,
            packs: vec![],
            rolled: vec![],
            after: vec![],
            stuck: None,
        };
        let s = |k: &R2Key| k.to_string();
        // Every row whole: both inline packs come back before the stripped object.
        let want = vec![
            (s(&wa.key), whole.clone()),
            (s(&puts[0].0), puts[0].1.clone()),
            (s(&puts[1].0), puts[1].1.clone()),
            (s(&ca.key), cut.clone()),
        ];
        assert_eq!(kept(c, &plan(rows.clone())).unwrap(), want);
        // GC took entry 3's pack: the vault holds it stripped, the object still rebuilds, and only entry 4's pack is put.
        let (sr, _) = graftyard_git::inline::strip(&rows[2]).unwrap();
        rows[2] = [&[graftyard_vault::STRIPPED_ROW][..], &sr.encode()].concat();
        let got = kept(c, &plan(rows.clone())).unwrap();
        assert_eq!(got, vec![want[0].clone(), want[2].clone(), want[3].clone()]);
        assert!(want[2].0.starts_with(&format!("inline/{c}/")) && want[2].0.ends_with("4-0"), "{}", want[2].0);
        // Entry 4 changed after the leader archived it: the stripped range matches its digest in neither format.
        let mut bad = rows.clone();
        let mut e: LogEntry<RepoEvent> = codec::from_bytes(&bad[3]).unwrap();
        e.at = Timestamp(9);
        bad[3] = codec::to_bytes(&e);
        assert!(kept(c, &plan(bad)).unwrap_err().contains("is not its key's digest"));
        // From a snapshot at 4 without the rows below: 3..=4 lies wholly below it and owes nothing, 1..=2 too.
        let from5 = ChainPlan { first: Index(5), ..plan(rows[4..].to_vec()) };
        assert_eq!(kept(c, &from5).unwrap(), vec![]);
        // From a snapshot at 3 without the rows below: 3..=4 reaches a posted row the plan cannot rebuild it from.
        let from4 = ChainPlan { first: Index(4), ..plan(rows[3..].to_vec()) };
        assert!(kept(c, &from4).unwrap_err().contains("3..=4 is not in the restored rows"));
        // With the rows below, the snapshot's chain rebuilds both.
        let below = ChainPlan { first: Index(5), below: rows[..4].to_vec(), ..plan(rows[4..].to_vec()) };
        assert_eq!(kept(c, &below).unwrap(), got);
    }
}
