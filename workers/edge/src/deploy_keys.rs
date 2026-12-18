//! G32's deploy keys (`decisions/DECISIONS.md`, "`deploy-keys`"; `design/SHARED.md`, `rest:deploy-keys`): GHES 3.22's
//! `GET` and `POST /repos/{o}/{r}/keys` and `GET` and `DELETE /repos/{o}/{r}/keys/{key_id}`, admin only, rendered by
//! `graftyard_api::deploy_keys`. Until `FormatsEnable` enabled 32.69 every route falls through to the reply it had.
//!
//! - `POST` commits `AddSshKey { repo: Some(repo) }` on the key's `fingerprint_shard` under the caller's credential
//!   (the commit point, where a fingerprint has one owner), then `IssueOp::AddDeployKey`, whose leader checks that row
//!   names this repository and the caller. A retry whose `Tokens` row already names both goes on to the second step.
//! - `DELETE` removes the `Tokens` row first, as the operator, since its adder may not be the admin deleting it, so the
//!   key authenticates nothing from then on; then `IssueOp::DeleteDeployKey`. A retry finds the first step done.

use graftyard_api::deploy_keys::{self as api, key_id};
use graftyard_api::hosted::What;
use graftyard_git::deploy_keys::{REPO_FORMAT_DEPLOY_KEYS, deploy_keys};
use graftyard_git::issue_ops::IssueOp;
use graftyard_identity::{Actor, Principal, RepoPermission, fingerprint_shard, key_fingerprint};
use graftyard_types::ChainId;
use graftyard_wire::Reply;
use serde_json::{Value, json};
use worker::*;

use crate::Ctx;
use crate::api::Read;

const DOC_DELETE: &str = "rest/deploy-keys/deploy-keys#delete-a-deploy-key";

/// `/repos/{o}/{r}/keys[/{key_id}]`, or `None` for another tail or before 32.69 is enabled.
pub async fn repo_route(
    c: &Ctx<'_>,
    req: &mut Request,
    rd: &Read,
    who: Option<&Principal>,
    tail: &[&str],
) -> Result<Option<Reply>> {
    let method = req.method();
    let ours =
        matches!((&method, tail), (Method::Get | Method::Post, ["keys"]) | (Method::Get | Method::Delete, ["keys", _]));
    if !ours || !c.cfg.enabled.contains(&REPO_FORMAT_DEPLOY_KEYS) {
        return Ok(None);
    }
    let Some(who) = who else { return Ok(Some(Reply::error(401, "Requires authentication", "rest"))) };
    let Actor::User(me) = who.actor else {
        return Ok(Some(Reply::error(403, "Resource not accessible by integration", api::DOC)));
    };
    // `rd` exists only for a caller the read gate let read the repository; the keys are its admins' alone.
    if crate::collab::permission(rd, me.0) != Some(RepoPermission::Admin) {
        return Ok(Some(Reply::not_found()));
    }
    let h = graftyard_wire::Host::new(&c.cfg.host, false).map_err(|e| Error::RustError(format!("{e:?}")))?;
    let view = rd.view(&h);
    let keys = deploy_keys(&rd.core);
    let by_id = |id: &str| keys.iter().find(|(fp, _)| id.parse() == Ok(key_id(fp)));
    let r = match (method, tail) {
        (Method::Get, ["keys"]) => {
            let mut out = Vec::new();
            for (fp, rec) in &keys {
                out.push(with_adder(c, api::deploy_key(&view, fp, rec), rec.added_by).await);
            }
            Reply::json(200, Value::Array(out))
        }
        (Method::Get, ["keys", id]) => match by_id(id) {
            Some((fp, rec)) => Reply::json(200, with_adder(c, api::deploy_key(&view, fp, rec), rec.added_by).await),
            None => Reply::not_found(),
        },
        (Method::Delete, ["keys", id]) => {
            let Some((fp, _)) = by_id(id) else { return Ok(Some(Reply::not_found())) };
            let remove =
                json!({ "cred": { "account": null, "key": null }, "op": { "RemoveSshKey": { "fingerprint": fp } } });
            match crate::ident::commit_system(c, ChainId::Tokens(fingerprint_shard(fp)), remove).await {
                Ok(d)
                    if d.get("ok").is_some() || d.pointer("/refused/err").and_then(Value::as_str) == Some("NoKey") => {}
                Ok(d) => {
                    return Ok(Some(crate::api::unavailable(&format!(
                        "the key's removal was refused: {}",
                        d["refused"]
                    ))));
                }
                Err(x) => return Ok(Some(x)),
            }
            crate::api::commit_deleted(c, rd, who, IssueOp::DeleteDeployKey { fingerprint: *fp }, DOC_DELETE).await?
        }
        (Method::Post, ["keys"]) => {
            let body: Value = serde_json::from_slice(&req.bytes().await?).unwrap_or(Value::Null);
            // The type and the blob; GitHub drops the comment.
            let text = body["key"].as_str().unwrap_or_default();
            let key: String = text.split_ascii_whitespace().take(2).collect::<Vec<_>>().join(" ");
            let Some(fp) = key_fingerprint(&key) else { return Ok(Some(api::invalid("key is invalid"))) };
            // GHES answers a key this repository already holds as one in use; only a retry that stopped between
            // the two commits goes on below.
            if keys.iter().any(|(f, _)| *f == fp) {
                return Ok(Some(api::invalid("key is already in use")));
            }
            let title = body["title"].as_str().unwrap_or_default().to_owned();
            // GHES: a key is read and write unless `read_only` is true.
            let read_only = body["read_only"].as_bool().unwrap_or(false);
            let add = json!({ "cred": who.credential_shard(),
                "op": { "AddSshKey": { "fingerprint": fp, "account": me.0, "repo": rd.repo.id } } });
            let done = match crate::ident::commit_system(c, ChainId::Tokens(fingerprint_shard(&fp)), add).await {
                Ok(d) => d,
                Err(x) => return Ok(Some(x)),
            };
            if let Some(e) = done.pointer("/refused/err").and_then(Value::as_str) {
                // A retry: the row already names this repository and this caller.
                let ours = e.starts_with("KeyTaken")
                    && crate::ssh::key_row(c, &fp)
                        .await
                        .map_err(Error::RustError)?
                        .is_some_and(|r| r.repo == Some(rd.repo.id) && r.account == me.0);
                if !ours {
                    return Ok(Some(if e.starts_with("KeyTaken") {
                        api::invalid("key is already in use")
                    } else {
                        Reply::error(403, &format!("the key was refused: {e}"), api::DOC)
                    }));
                }
            }
            let op = IssueOp::AddDeployKey { fingerprint: fp, key: key.into(), title: title.into(), read_only };
            crate::api::commit_issue(c, rd, who, op, What::DeployKey { fingerprint: fp }).await?
        }
        _ => return Ok(None),
    };
    Ok(Some(r))
}

/// The key with its adder's login, which the repository read may not have named.
async fn with_adder(c: &Ctx<'_>, mut v: Value, adder: graftyard_types::AccountId) -> Value {
    if v["added_by"].is_null()
        && let Some(l) = crate::ident::login(c, adder).await
    {
        v["added_by"] = json!(l);
    }
    v
}
