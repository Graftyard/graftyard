//! The merge rules' facts (M7-WP11, `graftyard_git::merge::RuleFacts`): what the code-owner and signature rules of a
//! pull request's base read, which only the git cache and the identity chains know. The git cache's `/rules` reads
//! the base's `CODEOWNERS` against the changed paths and verifies each commit base..head against the keys passed for
//! its committer; the edge resolves each owner to accounts and each committer address to the keys of the account
//! that verified it. A plan carries facts only once `FormatsEnable` enabled `REPO_FORMAT_RULES` and only for a base
//! whose rule needs code owners or signatures, so every other merge keeps its command's bytes.
//!
//! S/MIME (F227, `design/SHARED.md`, "S/MIME roots"): once Authz 0x12.28 is enabled, every verified committer address
//! may sign with S/MIME, and the call passes the install's custom roots, which the git cache trusts beside its CA
//! bundle. `GET`, `POST` (one PEM certificate) and `DELETE /{sha256}` on `/api/graftyard/v1/admin/smime-roots` are a
//! site admin's, as `ghe-ssl-ca-certificate-install -c` and `-r` are on GHES.

use std::collections::BTreeMap;

use graftyard_git::merge::{MergeRequest, REPO_FORMAT_RULES, RuleFacts, rules_over};
use graftyard_identity::smime::{Root, der_of};
use graftyard_identity::{Actor, AuthzOp, AuthzRead, NameKey, RepoPermission, install_account, name_shard};
use graftyard_types::{AccountId, ChainId, Digest};
use graftyard_wire::Reply;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use worker::{Method, Request, Response};

use crate::Ctx;
use crate::api::Read;
use crate::ident::{commit_owner, refused};

/// The site admin's S/MIME roots route.
pub const SMIME_ROOTS_PATH: &str = "/api/graftyard/v1/admin/smime-roots";

#[derive(Default, Serialize)]
struct Keys {
    gpg: Vec<String>,
    ssh: Vec<String>,
    /// An S/MIME signature counts for this address (F227).
    x509: bool,
}

#[derive(Deserialize)]
struct Owned {
    owners: Vec<String>,
}

#[derive(Deserialize)]
struct Answer {
    owners: Vec<Owned>,
    signed: bool,
    committers: Vec<String>,
}

/// Whether the base's rules need facts: a code-owner review or signed commits, on an install that enabled them.
fn needed(c: &Ctx<'_>, rd: &Read, req: &MergeRequest) -> bool {
    c.cfg.enabled.contains(&REPO_FORMAT_RULES)
        && rules_over(&rd.core, &req.base)
            .into_iter()
            .filter_map(|r| r.protection)
            .any(|p| p.signatures || p.reviews.is_some_and(|v| v.code_owners))
}

/// The plan's facts, or `None` when the base needs none; `Err` when the git cache or an identity chain did not answer,
/// which the caller renders as it renders a git cache failure.
pub(crate) async fn facts(c: &Ctx<'_>, rd: &Read, req: &MergeRequest) -> Result<Option<RuleFacts>, String> {
    if !needed(c, rd, req) {
        return Ok(None);
    }
    // The committers first, then their keys: the git cache names the committer addresses, and the second call passes
    // the keys of the accounts that verified them.
    let first = call(c, rd, req, &BTreeMap::new(), &[]).await?;
    let x509 = c.cfg.enabled.contains(&graftyard_identity::AUTHZ_FORMAT_V28);
    let mut keys = BTreeMap::new();
    for email in &first.committers {
        if let Some(mut k) = keys_of(c, email).await? {
            k.x509 = x509;
            keys.insert(email.clone(), k);
        }
    }
    let roots = if x509 && !keys.is_empty() {
        crate::admin::site_fold(c)
            .await
            .map_err(|_| "the install's Authz chain did not answer".to_owned())?
            .smime()
            .pems()
    } else {
        Vec::new()
    };
    let a = if keys.is_empty() { first } else { call(c, rd, req, &keys, &roots).await? };
    let mut owners = Vec::new();
    for line in &a.owners {
        let mut set = Vec::new();
        for o in &line.owners {
            set.extend(owner(c, rd, o).await?);
        }
        set.sort();
        set.dedup();
        // A line whose owners are no account with write access owns nothing [inference: GHES's docs require code
        // owners to have write access, and its CODEOWNERS check flags such a line as an error].
        if !set.is_empty() {
            owners.push(set);
        }
    }
    Ok(Some(RuleFacts { owners, signed: a.signed }))
}

async fn call(
    c: &Ctx<'_>,
    rd: &Read,
    req: &MergeRequest,
    keys: &BTreeMap<String, Keys>,
    roots: &[String],
) -> Result<Answer, String> {
    let mut s = url::form_urlencoded::Serializer::new(String::new());
    s.append_pair("repo", &rd.repo.id.0.0.to_string());
    if rd.repo.network().root() != rd.repo.id {
        s.append_pair("net", &rd.repo.network().0.0.to_string());
    }
    let url = format!("https://shard/rules?{}", s.finish());
    let body = serde_json::to_vec(
        &json!({ "base": req.base_old.hex(), "head": req.head.hex(), "keys": keys, "roots": roots }),
    )
    .map_err(|e| e.to_string())?;
    let mut r = crate::shard_read(c, &rd.repo, &url, Method::Post, "version=2", Some(&body))
        .await
        .map_err(|e| e.to_string())?;
    let text = r.text().await.map_err(|e| e.to_string())?;
    if r.status_code() != 200 {
        return Err(format!("/rules: {} {text}", r.status_code()));
    }
    serde_json::from_str(&text).map_err(|e| format!("/rules: {e}"))
}

/// The keys of the account whose verified address `email` is: its GPG keys whose user IDs name the address, and its
/// SSH keys. An S/MIME certificate is not stored: the git cache checks it against the roots and the address.
async fn keys_of(c: &Ctx<'_>, email: &str) -> Result<Option<Keys>, String> {
    let Some(addr) = graftyard_identity::email::Address::parse(email) else { return Ok(None) };
    let d = graftyard_identity::email::email_digest(&addr);
    let v = crate::system_read(c, ChainId::Names(name_shard(&NameKey::Email(d))), json!({ "email": d.hex() })).await?;
    let Some(account) = v["email"].as_i64().map(|a| AccountId(graftyard_types::DbId(a))) else { return Ok(None) };
    let Some(record) = crate::placement(c, account).await? else { return Ok(None) };
    let read = |q: Value| {
        let body = json!({ "q": q }).to_string();
        let record = record.clone();
        async move {
            match graftyard_lookup::call_opt(
                &c.bindings(),
                ChainId::Identity(account),
                &record,
                "/read",
                body.as_bytes(),
            )
            .await?
            {
                Some((v, _, _)) => Ok::<Value, String>(v["value"].clone()),
                None => Ok(Value::Null),
            }
        }
    };
    let (g, i) = futures_util::future::join(read(json!({ "gpg": true })), read(json!({}))).await;
    let (g, i) = (g?, i?);
    // The address must still be one the account verified: a released address's `Names` row is gone, but read both.
    let verified = g["verified"].as_array().into_iter().flatten().any(|v| v.as_str() == Some(addr.as_str()));
    if !verified {
        return Ok(None);
    }
    let mut k = Keys::default();
    for key in g["keys"].as_array().into_iter().flatten() {
        let Some(armored) = key["armored"].as_str() else { continue };
        if graftyard_identity::gpg::parse(armored).is_some_and(|p| p.emails.iter().any(|e| **e == *addr.as_str())) {
            k.gpg.push(armored.to_owned());
        }
    }
    k.ssh
        .extend(i["credentials"].as_array().into_iter().flatten().filter_map(|c| c["key"].as_str().map(str::to_owned)));
    Ok(Some(k))
}

/// The accounts with write access one `CODEOWNERS` owner names: `@login`, `@org/team` (the owner's team, its members),
/// or a verified address.
async fn owner(c: &Ctx<'_>, rd: &Read, o: &str) -> Result<Vec<AccountId>, String> {
    let writes = |a: &AccountId| crate::collab::permission(rd, *a) >= Some(RepoPermission::Write);
    let found = match o.strip_prefix('@') {
        Some(team) if team.contains('/') => {
            let (org, slug) = team.split_once('/').unwrap_or_default();
            match &rd.dir.authz {
                Some(a) if org.eq_ignore_ascii_case(&rd.at.owner) => crate::collab::team_by_slug(a, slug)
                    .map(|(_, t)| t.members.iter().map(|u| u.0).collect())
                    .unwrap_or_default(),
                _ => Vec::new(),
            }
        }
        Some(login) => crate::account_of(c, login).await?.into_iter().collect(),
        None => {
            let Some(addr) = graftyard_identity::email::Address::parse(o) else { return Ok(Vec::new()) };
            let d = graftyard_identity::email::email_digest(&addr);
            let v = crate::system_read(c, ChainId::Names(name_shard(&NameKey::Email(d))), json!({ "email": d.hex() }))
                .await?;
            v["email"].as_i64().map(|a| AccountId(graftyard_types::DbId(a))).into_iter().collect()
        }
    };
    Ok(found.into_iter().filter(writes).collect())
}

/// `GET`, `POST` and `DELETE /{sha256}` on `SMIME_ROOTS_PATH`; `None` for another path.
pub async fn smime_roots(c: &Ctx<'_>, req: &mut Request, path: &str) -> worker::Result<Option<Response>> {
    let Some(rest) = path.strip_prefix(SMIME_ROOTS_PATH) else { return Ok(None) };
    let r = smime_reply(c, req, rest).await?;
    crate::agents::respond(c, r).map(Some)
}

async fn smime_reply(c: &Ctx<'_>, req: &mut Request, rest: &str) -> worker::Result<Reply> {
    let one = match rest {
        "" => None,
        r => match r.strip_prefix('/').and_then(Digest::parse_hex) {
            Some(d) => Some(d),
            None => return Ok(Reply::not_found()),
        },
    };
    if let Err(r) = crate::ident::enabled(c, graftyard_identity::AUTHZ_FORMAT_V28) {
        return Ok(r);
    }
    let Some(who) = crate::authenticate(c, req).await? else {
        return Ok(Reply::error(401, "Requires authentication", "rest"));
    };
    let f = match crate::admin::site_fold(c).await {
        Ok(f) => f,
        Err(r) => return Ok(r),
    };
    if !matches!(who.actor, Actor::User(u) if graftyard_identity::site_admin(&[&f], u)) {
        return Ok(Reply::error(403, "Only a site admin manages S/MIME roots.", "graftyard"));
    }
    let row = |sha: &Digest, r: &graftyard_identity::smime::SmimeRoot| {
        json!({
            "sha256": sha.hex(),
            "name": r.name,
            "not_after": graftyard_wire::time::iso(r.not_after),
            "added": graftyard_wire::time::iso(r.added),
            "pem": graftyard_identity::smime::pem(&r.der),
        })
    };
    let op = match (req.method(), one) {
        (Method::Get, None) => {
            return Ok(Reply::json(200, json!(f.smime().roots.iter().map(|(d, r)| row(d, r)).collect::<Vec<_>>())));
        }
        (Method::Post, None) => {
            let text = req.text().await.unwrap_or_default();
            let Some(der) = der_of(&text) else {
                return Ok(Reply::error(422, "The body is one PEM certificate.", "graftyard"));
            };
            if Root::parse(&der).is_none() {
                return Ok(Reply::error(
                    422,
                    "The certificate is not a CA certificate of at most 8 KB (basicConstraints CA:TRUE).",
                    "graftyard",
                ));
            }
            AuthzOp::AddSmimeRoot { der }
        }
        (Method::Delete, Some(sha256)) => AuthzOp::RemoveSmimeRoot { sha256 },
        _ => return Ok(Reply::error(405, "Method Not Allowed", "graftyard")),
    };
    let install = install_account();
    let cmd = json!({ "cred": who.credential_shard(), "op": op });
    let adding = matches!(op, AuthzOp::AddSmimeRoot { .. });
    Ok(match commit_owner(c, ChainId::Authz(install), install, cmd).await {
        Ok(d) => match refused(&d).as_deref() {
            None if adding => {
                let AuthzOp::AddSmimeRoot { der } = &op else { unreachable!() };
                let sha = Root::parse(der).map(|r| r.sha256).unwrap_or(Digest([0; 32]));
                Reply::json(201, json!({ "sha256": sha.hex() }))
            }
            None => Reply::empty(204),
            Some("NoRecord") => Reply::not_found(),
            Some("BadRecord") => {
                Reply::error(422, "The root is expired, or the install already holds 32 roots.", "graftyard")
            }
            Some("Forbidden") => Reply::error(403, "Only a site admin manages S/MIME roots.", "graftyard"),
            Some(e) => crate::api::unavailable(&format!("the S/MIME root did not commit: {e}")),
        },
        Err(x) => x,
    })
}
