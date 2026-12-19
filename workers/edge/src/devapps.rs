//! F62 group 6: the GitHub Apps developer settings page, `/_t/ui/settings/apps/{slug}` and its keys
//! (`decisions/DECISIONS.md`, "`app-page`"). Served once Authz 0x12.33 is enabled, under the account's own web session
//! only, for the Apps the account owns. The create, `POST /_t/ui/settings/apps`, is the manifest flow's
//! (`crate::manifest::ui_create`), which then also writes the page row.
//!
//! - Every edit, key add and key delete is one `PutAppPage` with the whole record and the page's facts; a delete is
//!   `CloseApp`, which drops the page row, then the slug's `ReleaseSlug`, which the `Audit` finisher also sends.
//! - A private key is drawn here, answered once as GitHub's PKCS#1 PEM, and never stored: the record keeps the public
//!   half, which App JWTs verify against, and the page shows its fingerprint (`apps::app_key_fingerprint`).
//! - A rename keeps the slug, which GitHub would derive again from the new name (F410).
//! - `installations_count` counts the owner's own installations of the App, as `GET /app/installations` lists them
//!   (F286).

use graftyard_identity::manifest;
use graftyard_identity::{
    AppId, AppKey, AppRecord, AuthzFold, AuthzRead, NameKey, Principal, RsaPublic, app_key_fingerprint, app_key_id,
};
use graftyard_types::{AccountId, ChainId, CredentialShard, Timestamp};
use graftyard_wire::Reply;
use serde_json::{Value, json};
use worker::*;

use crate::Ctx;
use crate::usertok::{invalid, session_account};

const R: &str = "Integration";

type Answer = std::result::Result<Reply, Reply>;

/// Whether the page is served: 0x12.33 is enabled.
pub fn on(c: &Ctx<'_>) -> bool {
    c.cfg.enabled.contains(&graftyard_identity::AUTHZ_FORMAT_V33)
}

/// The page's routes; `None` for any other path, and for every path before Authz 0x12.33 is enabled.
pub async fn ui_route(c: &Ctx<'_>, req: &mut Request, segs: &[&str]) -> Result<Option<Reply>> {
    let method = req.method();
    let route = matches!(
        (&method, segs),
        (Method::Get, ["settings", "apps"])
            | (Method::Get | Method::Patch | Method::Delete, ["settings", "apps", _])
            | (Method::Post, ["settings", "apps", _, "keys"])
            | (Method::Delete, ["settings", "apps", _, "keys", _])
    );
    // `settings/apps/new` is the manifest flow's page, never an App's slug route.
    if !route || segs.get(2) == Some(&"new") || !on(c) {
        return Ok(None);
    }
    let (who, me) = match session_account(c, req).await? {
        Ok(x) => x,
        Err(r) => return Ok(Some(r)),
    };
    let r = match (method, &segs[2..]) {
        (Method::Get, []) => list(c, me).await,
        (Method::Get, [slug]) => one(c, me, slug).await,
        (Method::Patch, [slug]) => edit(c, req, &who, me, slug).await,
        (Method::Delete, [slug]) => delete(c, &who, me, slug).await,
        (Method::Post, [slug, _]) => add_key(c, &who, me, slug).await,
        (_, [slug, _, key]) => delete_key(c, &who, me, slug, key).await,
        _ => Err(Reply::not_found()),
    };
    Ok(Some(r.unwrap_or_else(|x| x)))
}

async fn fold(c: &Ctx<'_>, me: AccountId) -> std::result::Result<AuthzFold, Reply> {
    match crate::ident::authz_of(c, me).await {
        Ok(Some(f)) => Ok(f),
        Ok(None) => Err(Reply::not_found()),
        Err(e) => Err(crate::api::unavailable(&e)),
    }
}

/// The account's App with this slug, and its fold.
async fn find(c: &Ctx<'_>, me: AccountId, slug: &str) -> std::result::Result<(AuthzFold, AppRecord), Reply> {
    let f = fold(c, me).await?;
    let rec = f.more.apps.values().find(|r| r.slug.as_str() == slug).cloned().ok_or_else(Reply::not_found)?;
    Ok((f, rec))
}

fn key_json(k: &AppKey) -> Value {
    json!({ "id": k.id.0, "fingerprint": app_key_fingerprint(&k.public),
        "created_at": graftyard_wire::time::iso(k.created) })
}

/// `DeveloperApp` as the page reads it. An App registered before 0x12.33 has no page row: its texts are empty and its
/// times its oldest key's, as GHES's `integration` renders them (`graftyard_api::rest::integration`).
fn app_json(c: &Ctx<'_>, f: &AuthzFold, rec: &AppRecord, login: &str) -> Value {
    let page = f.app_pages().apps.get(&rec.id);
    let since = rec.keys.iter().map(|k| k.created).min().unwrap_or(Timestamp(0));
    let iso = graftyard_wire::time::iso;
    let installed = f.more.installations.values().filter(|s| s.row.as_ref().is_some_and(|r| r.app == rec.id)).count();
    json!({
        "id": rec.id.0.0, "slug": rec.slug.as_str(), "client_id": rec.client.as_str(), "name": rec.name.as_ref(),
        "owner": { "login": login, "avatar_url": format!("https://{}/identicons/{login}.png", c.cfg.host) },
        "description": page.map_or("", |p| &p.description), "homepage_url": page.map_or("", |p| &p.homepage),
        "callback_urls": rec.callbacks.iter().map(|u| &*u.0).collect::<Vec<_>>(),
        "request_oauth_on_install": page.is_some_and(|p| p.request_oauth_on_install),
        "setup_url": page.map_or("", |p| &p.setup_url), "setup_on_update": page.is_some_and(|p| p.setup_on_update),
        "permissions": graftyard_api::rest::app_permissions(&rec.permissions),
        "events": rec.events.iter().map(|e| &*e.0).collect::<Vec<_>>(), "public": rec.public,
        "webhook": { "active": rec.webhook.is_some(), "url": rec.webhook.as_ref().map_or("", |u| &u.0),
            "secret_set": rec.webhook_secret.is_some() },
        "keys": rec.keys.iter().map(key_json).collect::<Vec<_>>(),
        "installations_count": installed,
        "created_at": iso(page.map_or(since, |p| p.created)),
        "updated_at": iso(page.map_or(since, |p| p.updated)),
    })
}

async fn login(c: &Ctx<'_>, me: AccountId) -> String {
    crate::ident::login(c, me).await.unwrap_or_default()
}

/// `GET /settings/apps`: the account's Apps, newest first.
async fn list(c: &Ctx<'_>, me: AccountId) -> Answer {
    let f = fold(c, me).await?;
    let login = login(c, me).await;
    let mut out: Vec<Value> = f.more.apps.values().map(|r| app_json(c, &f, r, &login)).collect();
    out.sort_by(|a, b| b["created_at"].as_str().cmp(&a["created_at"].as_str()));
    Ok(Reply::json(200, Value::Array(out)))
}

async fn one(c: &Ctx<'_>, me: AccountId, slug: &str) -> Answer {
    let (f, rec) = find(c, me, slug).await?;
    Ok(Reply::json(200, app_json(c, &f, &rec, &login(c, me).await)))
}

/// The page's facts beside a record, as `PutAppPage` takes them.
struct Texts {
    description: Box<str>,
    homepage: Box<str>,
    setup_url: Box<str>,
    setup_on_update: bool,
    request_oauth_on_install: bool,
}

fn texts(f: &AuthzFold, app: AppId) -> Texts {
    let p = f.app_pages().apps.get(&app);
    Texts {
        description: p.map_or("".into(), |p| p.description.clone()),
        homepage: p.map_or("".into(), |p| p.homepage.clone()),
        setup_url: p.map_or("".into(), |p| p.setup_url.clone()),
        setup_on_update: p.is_some_and(|p| p.setup_on_update),
        request_oauth_on_install: p.is_some_and(|p| p.request_oauth_on_install),
    }
}

/// Commits `PutAppPage` for `record` and `t` on the owner's chain under the caller's session.
async fn put(
    c: &Ctx<'_>,
    who: &Principal,
    me: AccountId,
    record: &AppRecord,
    t: &Texts,
) -> std::result::Result<(), Reply> {
    let op = json!({ "PutAppPage": { "record": record, "description": t.description, "homepage": t.homepage,
        "setup_url": t.setup_url, "setup_on_update": t.setup_on_update,
        "request_oauth_on_install": t.request_oauth_on_install } });
    let cmd = json!({ "cred": who.credential_shard(), "op": op });
    let done = crate::ident::commit_owner_as(c, ChainId::Authz(me), me, crate::mail::rid(), cmd).await?;
    match crate::ident::refused(&done).as_deref() {
        None => Ok(()),
        Some("Taken") => Err(invalid(R, "name", "already_exists", "Name is already in use")),
        Some("NoApp") => Err(Reply::not_found()),
        Some("Forbidden") => Err(Reply::error(403, "You cannot manage GitHub Apps for this account", "rest")),
        Some(e) => Err(crate::api::unavailable(&format!("the GitHub App did not commit: {e}"))),
    }
}

/// The manifest the form sends, over what the App holds, so a field the body leaves out keeps its value.
fn merged(f: &AuthzFold, rec: &AppRecord, body: &Value) -> Value {
    let t = texts(f, rec.id);
    let mut m = json!({
        "name": rec.name.as_ref(), "description": t.description, "homepage_url": t.homepage,
        "callback_urls": rec.callbacks.iter().map(|u| &*u.0).collect::<Vec<_>>(),
        "request_oauth_on_install": t.request_oauth_on_install, "setup_url": t.setup_url,
        "setup_on_update": t.setup_on_update,
        "hook_attributes": { "active": rec.webhook.is_some(), "url": rec.webhook.as_ref().map_or("", |u| &u.0) },
        "permissions": graftyard_api::rest::app_permissions(&rec.permissions),
        "events": rec.events.iter().map(|e| &*e.0).collect::<Vec<_>>(), "public": rec.public,
    });
    for (k, v) in body.as_object().into_iter().flatten() {
        m[k] = v.clone();
    }
    // The homepage may be empty on an App registered before its page existed; the form needs one.
    if m["homepage_url"].as_str().is_some_and(str::is_empty) {
        m["homepage_url"] = Value::Null;
    }
    m
}

/// `PATCH /settings/apps/{slug}`: the form's fields, checked as the manifest flow checks them. A new webhook secret is
/// wrapped by `graft-ops` and stored only wrapped; none keeps the old one.
async fn edit(c: &Ctx<'_>, req: &mut Request, who: &Principal, me: AccountId, slug: &str) -> Answer {
    let (f, rec) = find(c, me, slug).await?;
    let mut body: Value = req.json().await.unwrap_or(Value::Null);
    let secret = body.pointer("/hook_attributes/secret").and_then(Value::as_str).unwrap_or("").to_owned();
    if let Some(h) = body.get_mut("hook_attributes").and_then(Value::as_object_mut) {
        h.remove("secret");
    }
    let m = manifest::parse(&merged(&f, &rec, &body)).map_err(|field| {
        let field = if field == "url" { "homepage_url" } else { field };
        invalid(R, field, "invalid", &format!("{field} is not valid"))
    })?;
    if !m.events.is_empty() && m.webhook.is_none() {
        return Err(invalid(R, "events", "invalid", "Events need an active webhook"));
    }
    let long = |t: Option<&str>| t.is_some_and(|t| t.len() > graftyard_identity::OAUTH_TEXT_MAX);
    for (field, t) in [
        ("description", m.description.as_deref()),
        ("homepage_url", Some(&*m.url.0)),
        ("setup_url", m.setup_url.as_ref().map(|u| &*u.0)),
    ] {
        if long(t) {
            return Err(invalid(R, field, "invalid", "is too long"));
        }
    }
    // A name another owner's App holds as its slug would show two Apps under one name.
    if m.slug != rec.slug {
        let route = ChainId::Names(graftyard_identity::name_shard(&NameKey::AppSlug(m.slug.clone())));
        let v = crate::system_read(c, route, json!({ "slug": m.slug.as_str() }))
            .await
            .map_err(|e| crate::api::unavailable(&e))?;
        if !v["slug"].is_null() {
            return Err(invalid(R, "name", "already_exists", "Name is already in use"));
        }
    }
    let webhook_secret = match (&m.webhook, secret.is_empty()) {
        (None, _) => None,
        (Some(_), true) => rec.webhook_secret.clone(),
        (Some(_), false) => Some(graftyard_api::webhooks::app_secret_bytes(&crate::hooks::wrap(c, &secret).await?)),
    };
    let record = AppRecord {
        name: m.name.clone(),
        permissions: m.permissions.clone(),
        events: m.events.clone(),
        webhook: m.webhook.clone(),
        webhook_secret,
        callbacks: m.callbacks.clone(),
        public: m.public,
        ..rec.clone()
    };
    let t = Texts {
        description: m.description.clone().unwrap_or_default(),
        homepage: m.url.0.clone(),
        setup_url: m.setup_url.as_ref().map_or("".into(), |u| u.0.clone()),
        setup_on_update: m.setup_on_update,
        request_oauth_on_install: m.request_oauth_on_install,
    };
    put(c, who, me, &record, &t).await?;
    let f = fold(c, me).await?;
    let rec = f.app(rec.id).cloned().ok_or_else(Reply::not_found)?;
    Ok(Reply::json(200, app_json(c, &f, &rec, &login(c, me).await)))
}

/// `DELETE /settings/apps/{slug}`: `CloseApp`, then the slug's release, which the `Audit` finisher sends if this
/// request stops between the two.
async fn delete(c: &Ctx<'_>, who: &Principal, me: AccountId, slug: &str) -> Answer {
    let (_, rec) = find(c, me, slug).await?;
    let cmd = json!({ "cred": who.credential_shard(), "op": { "CloseApp": { "app": rec.id } } });
    let done = crate::ident::commit_owner_as(c, ChainId::Authz(me), me, crate::mail::rid(), cmd).await?;
    if let Some(e) = crate::ident::refused(&done) {
        return Err(crate::api::unavailable(&format!("the delete did not commit: {e}")));
    }
    let route = ChainId::Names(graftyard_identity::name_shard(&NameKey::AppSlug(rec.slug.clone())));
    let op = json!({ "ReleaseSlug": { "slug": rec.slug, "app": rec.id, "owner": me } });
    let cmd = json!({ "cred": CredentialShard::NONE, "op": op });
    let done = crate::ident::commit_system_as(c, route, crate::mail::rid(), cmd).await?;
    match crate::ident::refused(&done).as_deref() {
        None | Some("NoSlug") => Ok(Reply::empty(204)),
        Some(e) => Err(crate::api::unavailable(&format!("the slug was not released: {e}"))),
    }
}

/// `POST .../keys`: a new RSA-2048 key, answered once as GitHub's PKCS#1 PEM; the record keeps its public half.
async fn add_key(c: &Ctx<'_>, who: &Principal, me: AccountId, slug: &str) -> Answer {
    let (f, mut rec) = find(c, me, slug).await?;
    if rec.keys.len() >= graftyard_identity::APP_KEYS_MAX {
        let m = format!("An App has at most {} private keys. Delete one first.", graftyard_identity::APP_KEYS_MAX);
        return Err(invalid("IntegrationKey", "id", "invalid", &m));
    }
    let (pem, public): (String, RsaPublic) = crate::manifest::keypair()
        .await
        .and_then(|der| manifest::key_pair(&der))
        .map_err(|e| crate::api::unavailable(&format!("no App key: {e}")))?;
    let id = app_key_id(&public);
    rec.keys.push(AppKey { id, public, created: crate::now() });
    put(c, who, me, &rec, &texts(&f, rec.id)).await?;
    let f = fold(c, me).await?;
    let key = f.app(rec.id).and_then(|r| r.keys.iter().find(|k| k.id == id)).map(key_json);
    let key = key.ok_or_else(|| crate::api::unavailable("the key is not read back"))?;
    Ok(Reply::json(201, json!({ "key": key, "pem": pem })))
}

/// `DELETE .../keys/{id}`: 422 for an App's last key, as GitHub asks for a new one first.
async fn delete_key(c: &Ctx<'_>, who: &Principal, me: AccountId, slug: &str, key: &str) -> Answer {
    let (f, mut rec) = find(c, me, slug).await?;
    let id = key.parse::<i64>().map_err(|_| Reply::not_found())?;
    let before = rec.keys.len();
    rec.keys.retain(|k| k.id.0 != id);
    if rec.keys.len() == before {
        return Err(Reply::not_found());
    }
    if rec.keys.is_empty() {
        return Err(invalid(
            "IntegrationKey",
            "id",
            "invalid",
            "An App needs at least one private key. Generate another first.",
        ));
    }
    put(c, who, me, &rec, &texts(&f, rec.id)).await?;
    Ok(Reply::empty(204))
}

/// After a manifest create, once 0x12.33 is enabled: the page row with the manifest's description, homepage and setup
/// fields, which the record has no place for. A failure leaves the App listed with empty texts, as one registered
/// before 0x12.33, so the create still answers its code.
pub async fn after_create(c: &Ctx<'_>, m: &manifest::Manifest, owner: AccountId, cred: CredentialShard, id: AppId) {
    if !on(c) {
        return;
    }
    let cmd = json!({ "cred": cred, "op": manifest::page(m, id) });
    let _ = crate::ident::commit_owner_as(c, ChainId::Authz(owner), owner, crate::mail::rid(), cmd).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The body's fields win, the App's fill the rest, and an empty homepage asks the form for one.
    #[test]
    fn a_partial_body_keeps_the_apps_other_fields() {
        let rec = AppRecord {
            id: AppId(graftyard_types::DbId(9)),
            slug: graftyard_identity::Slug::parse("ci-bot").unwrap(),
            name: "CI bot".into(),
            client: graftyard_identity::ClientId::for_app(AppId(graftyard_types::DbId(9))),
            keys: Default::default(),
            permissions: Default::default(),
            events: smallvec::smallvec![graftyard_identity::EventKind("push".into())],
            webhook: Some(graftyard_identity::Url("https://ci.example/hook".into())),
            webhook_secret: None,
            client_secrets: Default::default(),
            callbacks: Default::default(),
            public: true,
        };
        let f = AuthzFold::new(AccountId(graftyard_types::DbId(1)));
        let m = merged(&f, &rec, &json!({ "public": false }));
        assert_eq!((m["name"].as_str(), m["public"].as_bool()), (Some("CI bot"), Some(false)));
        assert_eq!(m["hook_attributes"]["url"], "https://ci.example/hook");
        assert!(m["homepage_url"].is_null(), "an App with no page row has no homepage to keep");
        assert_eq!(manifest::parse(&m), Err("url"));
        let m = merged(&f, &rec, &json!({ "homepage_url": "https://ci.example" }));
        assert_eq!(manifest::parse(&m).map(|m| m.events.len()), Ok(1));
    }
}
