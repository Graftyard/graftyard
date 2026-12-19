//! F62 group 4: the OAuth Apps developer settings page, `/_t/ui/settings/oauth-apps` (`decisions/DECISIONS.md`,
//! "`oauth-app-page`"). Served once Authz 0x12.31 is enabled, under the account's own web session only, for the apps
//! the account owns.
//!
//! - A create commits the client id's `Names` route first (`RegisterClient`, the commit point, redrawn if taken), then
//!   the record and its page facts on the owner's `Authz` chain in one `PutOAuthAppPage`. An edge that stops between
//!   the two leaves a route to no record, which no flow can use, since `ident::client_of` reads the record.
//! - Every edit, secret add, and secret delete is one `PutOAuthAppPage` with the whole record; a delete is
//!   `DeleteOAuthApp`, which drops the page facts with the record.
//! - A client secret is 40 hex characters, shown once in the add's answer; the record keeps its SHA-256 and the page
//!   its last eight characters. Its `id` is the first 6 bytes of the hash, as a token's on the token page.
//! - `users` is 0 and each secret's `last_used_at` is `null`: nothing finds the `gho_` tokens of one client (F402).

use graftyard_identity::{AuthzRead, ClientId, OAuthAppRecord, Principal, SecretHash, Url};
use graftyard_types::{AccountId, ChainId, Timestamp};
use graftyard_wire::Reply;
use serde_json::{Value, json};
use worker::*;

use crate::Ctx;
use crate::usertok::{invalid, session_account, token_id};

const R: &str = "OauthApplication";

type Answer = std::result::Result<Reply, Reply>;

/// The page's routes; `None` for any other path, and for every path before Authz 0x12.31 is enabled.
pub async fn ui_route(c: &Ctx<'_>, req: &mut Request, segs: &[&str]) -> Result<Option<Reply>> {
    let method = req.method();
    let route = matches!(
        (&method, segs),
        (Method::Get | Method::Post, ["settings", "oauth-apps"])
            | (Method::Get | Method::Patch | Method::Delete, ["settings", "oauth-apps", _])
            | (Method::Post, ["settings", "oauth-apps", _, "secrets"])
            | (Method::Delete, ["settings", "oauth-apps", _, "secrets", _])
    );
    if !route || !c.cfg.enabled.contains(&graftyard_identity::AUTHZ_FORMAT_V31) {
        return Ok(None);
    }
    let (who, me) = match session_account(c, req).await? {
        Ok(x) => x,
        Err(r) => return Ok(Some(r)),
    };
    let r = match (method, &segs[2..]) {
        (Method::Get, []) => list(c, me).await,
        (Method::Post, []) => create(c, req, &who, me).await,
        (Method::Get, [id]) => one(c, me, id).await,
        (Method::Patch, [id]) => edit(c, req, &who, me, id).await,
        (Method::Delete, [id]) => delete(c, &who, me, id).await,
        (Method::Post, [id, _]) => add_secret(c, &who, me, id).await,
        (_, [id, _, secret]) => delete_secret(c, &who, me, id, secret).await,
        _ => Err(Reply::not_found()),
    };
    Ok(Some(r.unwrap_or_else(|x| x)))
}

async fn fold(c: &Ctx<'_>, me: AccountId) -> std::result::Result<graftyard_identity::AuthzFold, Reply> {
    match crate::ident::authz_of(c, me).await {
        Ok(Some(f)) => Ok(f),
        Ok(None) => Err(Reply::not_found()),
        Err(e) => Err(crate::api::unavailable(&e)),
    }
}

/// The account's app with this client id, and its fold.
async fn find(
    c: &Ctx<'_>,
    me: AccountId,
    id: &str,
) -> std::result::Result<(graftyard_identity::AuthzFold, OAuthAppRecord), Reply> {
    let f = fold(c, me).await?;
    let client = ClientId::parse(id).map_err(|_| Reply::not_found())?;
    let rec = f.oauth_app(&client).cloned().ok_or_else(Reply::not_found)?;
    Ok((f, rec))
}

/// `OAuthApp` as the page reads it. An app registered before 0x12.31 has no page row: its texts are empty and its
/// times the epoch, as a token listed before Identity 0x14.15.
fn app_json(c: &Ctx<'_>, f: &graftyard_identity::AuthzFold, rec: &OAuthAppRecord, login: &str) -> Value {
    let page = f.oauth_pages().apps.get(&rec.client);
    let iso = |t: Timestamp| graftyard_wire::time::iso(t);
    let secrets: Vec<Value> = rec
        .client_secrets
        .iter()
        .map(|h| {
            let meta = page.and_then(|p| p.secrets.get(h));
            json!({ "id": token_id(&h.0), "last_eight": meta.map_or("", |m| &m.last_eight),
                "created_at": iso(meta.map_or(Timestamp(0), |m| m.created)), "last_used_at": null })
        })
        .collect();
    json!({
        "client_id": rec.client.as_str(), "name": rec.name.as_ref(),
        "description": page.map_or("", |p| &p.description), "homepage_url": page.map_or("", |p| &p.homepage),
        "callback_url": rec.callbacks.first().map_or("", |u| &u.0), "device_flow": rec.device_flow,
        "owner": { "login": login, "avatar_url": format!("https://{}/identicons/{login}.png", c.cfg.host) },
        "users": 0, "secrets": secrets,
        "created_at": iso(page.map_or(Timestamp(0), |p| p.created)),
        "updated_at": iso(page.map_or(Timestamp(0), |p| p.updated)),
    })
}

async fn login(c: &Ctx<'_>, me: AccountId) -> String {
    crate::ident::login(c, me).await.unwrap_or_default()
}

/// `GET /settings/oauth-apps`: the account's apps, newest first.
async fn list(c: &Ctx<'_>, me: AccountId) -> Answer {
    let f = fold(c, me).await?;
    let login = login(c, me).await;
    let mut out: Vec<Value> = f.more.oauth_apps.values().map(|r| app_json(c, &f, r, &login)).collect();
    out.sort_by(|a, b| b["created_at"].as_str().cmp(&a["created_at"].as_str()));
    Ok(Reply::json(200, Value::Array(out)))
}

async fn one(c: &Ctx<'_>, me: AccountId, id: &str) -> Answer {
    let (f, rec) = find(c, me, id).await?;
    Ok(Reply::json(200, app_json(c, &f, &rec, &login(c, me).await)))
}

/// The form's fields, checked as GitHub's form checks them: a name not blank and not another of the owner's apps'
/// (ignoring case), an http or https homepage, and a callback that is an http or https URL or a custom scheme.
struct Input {
    name: String,
    description: String,
    homepage: String,
    callback: String,
    device_flow: bool,
}

fn input(b: &Value, f: &graftyard_identity::AuthzFold, this: Option<ClientId>) -> std::result::Result<Input, Reply> {
    let text = |k: &str| b[k].as_str().unwrap_or("").trim().to_owned();
    let i = Input {
        name: text("name"),
        description: text("description"),
        homepage: text("homepage_url"),
        callback: text("callback_url"),
        device_flow: b["device_flow"].as_bool().unwrap_or(false),
    };
    if i.name.is_empty() {
        return Err(invalid(R, "name", "missing_field", "Application name can't be blank"));
    }
    if f.more.oauth_apps.iter().any(|(c, r)| Some(*c) != this && r.name.trim().eq_ignore_ascii_case(&i.name)) {
        return Err(invalid(R, "name", "already_exists", "Application name is already in use"));
    }
    if !web_url(&i.homepage) {
        return Err(invalid(R, "homepage_url", "invalid", "Homepage URL must be an http or https URL"));
    }
    if !web_url(&i.callback) && !custom_scheme(&i.callback) {
        return Err(invalid(R, "callback_url", "invalid", "Authorization callback URL is not a valid URL"));
    }
    for (field, t) in [("name", &i.name), ("description", &i.description), ("homepage_url", &i.homepage)] {
        if t.len() > graftyard_identity::OAUTH_TEXT_MAX {
            return Err(invalid(R, field, "invalid", "is too long"));
        }
    }
    if i.callback.len() > graftyard_identity::OAUTH_TEXT_MAX {
        return Err(invalid(R, "callback_url", "invalid", "is too long"));
    }
    Ok(i)
}

fn web_url(s: &str) -> bool {
    let rest = s.strip_prefix("https://").or_else(|| s.strip_prefix("http://"));
    rest.is_some_and(|r| !r.is_empty() && !r.starts_with('/'))
        && !s.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// A native app's callback such as `myapp://callback`; an http or https one must be a `web_url`.
fn custom_scheme(s: &str) -> bool {
    let Some((scheme, rest)) = s.split_once("://") else { return false };
    let mut cs = scheme.chars();
    !matches!(scheme, "http" | "https")
        && cs.next().is_some_and(|c| c.is_ascii_lowercase())
        && cs.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "+.-".contains(c))
        && !rest.is_empty()
        && !s.chars().any(|c| c.is_whitespace() || c.is_control())
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Commits `PutOAuthAppPage` for `record` on the owner's chain, keeping the page's description and homepage unless
/// `texts` gives new ones; `last_eight` names the one secret the record adds.
async fn put(
    c: &Ctx<'_>,
    who: &Principal,
    me: AccountId,
    record: &OAuthAppRecord,
    texts: (&str, &str),
    last_eight: Option<&str>,
) -> std::result::Result<(), Reply> {
    let op = json!({ "PutOAuthAppPage": { "record": record, "description": texts.0, "homepage": texts.1,
        "last_eight": last_eight } });
    let cmd = json!({ "cred": who.credential_shard(), "op": op });
    let done = crate::ident::commit_owner_as(c, ChainId::Authz(me), me, crate::mail::rid(), cmd).await?;
    match crate::ident::refused(&done).as_deref() {
        None => Ok(()),
        Some("Taken") => Err(invalid(R, "name", "already_exists", "Application name is already in use")),
        Some("Forbidden") => Err(Reply::error(403, "You cannot register OAuth apps for this account", "rest")),
        Some(e) => Err(crate::api::unavailable(&format!("the OAuth app did not commit: {e}"))),
    }
}

/// The page's own description and homepage for an app, empty when it has no page row.
fn texts(f: &graftyard_identity::AuthzFold, client: &ClientId) -> (String, String) {
    f.oauth_pages()
        .apps
        .get(client)
        .map_or_else(Default::default, |p| (p.description.to_string(), p.homepage.to_string()))
}

/// `POST /settings/oauth-apps`: a new app with no secret, its client id `Ov23li` and 14 random hex digits, as GitHub
/// draws them.
async fn create(c: &Ctx<'_>, req: &mut Request, who: &Principal, me: AccountId) -> Answer {
    let b: Value = req.json().await.unwrap_or(Value::Null);
    let f = fold(c, me).await?;
    let i = input(&b, &f, None)?;
    let mut client = None;
    for _ in 0..3 {
        let id = ClientId::parse(&format!("Ov23li{}", hex(&crate::rand10()[..7]))).expect("20 characters");
        let route = ChainId::Names(graftyard_identity::name_shard(&graftyard_identity::NameKey::Client(id)));
        let op = json!({ "RegisterClient": { "client": id, "owner": me, "app": null } });
        let done = crate::ident::commit_system_as(
            c,
            route,
            crate::mail::rid(),
            json!({ "cred": who.credential_shard(), "op": op }),
        )
        .await?;
        match crate::ident::refused(&done).as_deref() {
            None => {
                client = Some(id);
                break;
            }
            Some("Taken") => continue,
            Some(e) => return Err(crate::api::unavailable(&format!("the client id did not commit: {e}"))),
        }
    }
    let client = client.ok_or_else(|| crate::api::unavailable("no free client id in 3 draws"))?;
    let record = OAuthAppRecord {
        client,
        name: i.name.as_str().into(),
        callbacks: smallvec::smallvec![Url(i.callback.as_str().into())],
        client_secrets: smallvec::SmallVec::new(),
        device_flow: i.device_flow,
    };
    put(c, who, me, &record, (&i.description, &i.homepage), None).await?;
    let f = fold(c, me).await?;
    let rec = f.oauth_app(&client).cloned().ok_or_else(|| crate::api::unavailable("the OAuth app is not read back"))?;
    Ok(Reply::json(201, app_json(c, &f, &rec, &login(c, me).await)))
}

async fn edit(c: &Ctx<'_>, req: &mut Request, who: &Principal, me: AccountId, id: &str) -> Answer {
    let (f, mut rec) = find(c, me, id).await?;
    let b: Value = req.json().await.unwrap_or(Value::Null);
    let i = input(&b, &f, Some(rec.client))?;
    rec.name = i.name.as_str().into();
    rec.callbacks = smallvec::smallvec![Url(i.callback.as_str().into())];
    rec.device_flow = i.device_flow;
    put(c, who, me, &rec, (&i.description, &i.homepage), None).await?;
    let f = fold(c, me).await?;
    let rec = f.oauth_app(&rec.client).cloned().ok_or_else(Reply::not_found)?;
    Ok(Reply::json(200, app_json(c, &f, &rec, &login(c, me).await)))
}

async fn delete(c: &Ctx<'_>, who: &Principal, me: AccountId, id: &str) -> Answer {
    let (_, rec) = find(c, me, id).await?;
    let cmd = json!({ "cred": who.credential_shard(), "op": { "DeleteOAuthApp": { "client": rec.client } } });
    let done = crate::ident::commit_owner_as(c, ChainId::Authz(me), me, crate::mail::rid(), cmd).await?;
    match crate::ident::refused(&done).as_deref() {
        None => Ok(Reply::empty(204)),
        Some("NoApp") => Err(Reply::not_found()),
        Some(e) => Err(crate::api::unavailable(&format!("the delete did not commit: {e}"))),
    }
}

/// `POST .../secrets`: a new client secret, answered once with its value. An app holds at most
/// `CLIENT_SECRETS_MAX`, so a rotation deletes the old one after adding the new.
async fn add_secret(c: &Ctx<'_>, who: &Principal, me: AccountId, id: &str) -> Answer {
    let (f, mut rec) = find(c, me, id).await?;
    if rec.client_secrets.len() >= graftyard_identity::CLIENT_SECRETS_MAX {
        let m = format!("An OAuth app has at most {} client secrets", graftyard_identity::CLIENT_SECRETS_MAX);
        return Err(invalid(R, "client_secret", "invalid", &m));
    }
    let mut b = [0u8; 20];
    b[..10].copy_from_slice(&crate::rand10());
    b[10..].copy_from_slice(&crate::rand10());
    let value = hex(&b);
    let hash = graftyard_identity::appauth::secret_hash(&value);
    rec.client_secrets.push(hash);
    let (d, h) = texts(&f, &rec.client);
    put(c, who, me, &rec, (&d, &h), Some(&value[32..])).await?;
    let f = fold(c, me).await?;
    let rec = f.oauth_app(&rec.client).cloned().ok_or_else(Reply::not_found)?;
    let app = app_json(c, &f, &rec, "");
    let secret = app["secrets"].as_array().and_then(|s| s.iter().find(|s| s["id"] == token_id(&hash.0)).cloned());
    Ok(Reply::json(201, json!({ "secret": secret, "value": value })))
}

async fn delete_secret(c: &Ctx<'_>, who: &Principal, me: AccountId, id: &str, secret: &str) -> Answer {
    let (f, mut rec) = find(c, me, id).await?;
    let sid = secret.parse::<i64>().map_err(|_| Reply::not_found())?;
    let held: Vec<SecretHash> = rec.client_secrets.iter().copied().filter(|h| token_id(&h.0) != sid).collect();
    if held.len() == rec.client_secrets.len() {
        return Err(Reply::not_found());
    }
    rec.client_secrets = held.into_iter().collect();
    let (d, h) = texts(&f, &rec.client);
    put(c, who, me, &rec, (&d, &h), None).await?;
    Ok(Reply::empty(204))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The callback forms GitHub's form takes: a web URL or a native app's custom scheme, nothing else.
    #[test]
    fn a_callback_is_a_web_url_or_a_custom_scheme() {
        for ok in ["https://ci.example/cb", "http://127.0.0.1:8080/cb", "myapp://callback", "x-app.v2://cb"] {
            assert!(web_url(ok) || custom_scheme(ok), "{ok}");
        }
        for bad in ["", "ci.example/cb", "https://", "https:///cb", "MyApp://cb", "1app://cb", "myapp://", "a b://c"] {
            assert!(!web_url(bad) && !custom_scheme(bad), "{bad}");
        }
        assert!(!web_url("myapp://callback"), "a homepage must be http or https");
    }
}
