//! Instance LDAP (`design/SHARED.md`, "Instance LDAP"; `build/BUILD-PLAN.md`, M7-WP14, BF-86's LDAP clause): GHES
//! 3.22's LDAP sign-in on the install's password form.
//!
//! - `POST /_t/ui/login/session` (`crate::ui`) comes here when Identity 0x14.11 is enabled and the install's
//!   `InstanceAuth` is `LdapWith`. The edge unwraps the search user's password (`graft-ops`, `POST /unwrap`), opens
//!   one TCP connection to the directory with `connect()` (plain, TLS, or StartTLS), and runs
//!   `graftyard_identity::ldap::SignIn` over it within `LDAP_WITHIN_S`: the search bind, one search per base, and the
//!   user's own bind as the one entry found. The login is `Login::from_idp` of the entry's `uid_attr`, signed up on
//!   first use (GHES: "creates a user account the first time"), then `IdentityOp::LdapSignIn` binds the account to
//!   the entry's DN.
//! - A wrong password, no entry, two entries, and a suspended account all answer the same 401. The directory's own
//!   failures (down, slow, a refused search bind, bytes that are not LDAP) are logged and answer 503; sessions, tokens,
//!   and `graftyard admin bootstrap`'s link keep working.
//! - `PUT /api/graftyard/v1/admin/instance-auth` with `{"type": "ldap", ...}` (`config_of`) writes `LdapWith` under
//!   Authz 0x12.26, the search user's password wrapped by `graft-ops` first; `GET` never shows it.

use std::time::Duration;

use graftyard_identity::ldap::subject_digest;
use graftyard_identity::ldap::{LDAP_BASES_MAX, LDAP_WITHIN_S, LdapFail, LdapSettings, LdapUser, SignIn, Step};
use graftyard_identity::sealed::Wrapped;
use graftyard_identity::{
    IdentityCmd, IdentityOp, InstanceAuth, LdapEncryption, LdapWithConfig, Login, install_account,
};
use graftyard_types::{AccountId, ChainId, CredentialShard, Digest};
use graftyard_wire::Reply;
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use worker::*;

use crate::Ctx;
use crate::api::unavailable;

const DOC: &str = "graftyard/ldap";

/// The formats an LDAP sign-in writes: the sign-in, and `LdapWith`'s config.
pub const NEEDS: [graftyard_raft::Format; 2] =
    [graftyard_identity::IDENTITY_FORMAT_V11, graftyard_identity::AUTHZ_FORMAT_V26];

/// The install's LDAP config, when 0x14.11 is enabled and the install signs in with `LdapWith`.
pub(crate) async fn config(c: &Ctx<'_>) -> std::result::Result<Option<LdapWithConfig>, String> {
    if !c.cfg.enabled.contains(&graftyard_identity::IDENTITY_FORMAT_V11) {
        return Ok(None);
    }
    let a =
        crate::ident::authz_of(c, install_account()).await?.map(|a| graftyard_identity::AuthzRead::instance_auth(&a));
    Ok(match a {
        Some(InstanceAuth::LdapWith(cfg)) => Some(*cfg),
        _ => None,
    })
}

/// `graft-ops` opens a wrapped secret: the search user's password, or the OIDC client secret (`crate::oidc`). It lives
/// only in this request.
pub(crate) async fn unwrap(c: &Ctx<'_>, w: &Wrapped) -> std::result::Result<String, String> {
    let mut init = RequestInit::new();
    init.with_method(Method::Post).with_body(Some(serde_json::to_string(w).map_err(|e| e.to_string())?.into()));
    let mut r = c.ops("https://graft-ops/unwrap", init).await.map_err(|_| "graft-ops did not answer".to_owned())?;
    if r.status_code() != 200 {
        return Err(format!("graft-ops did not unwrap the secret ({})", r.status_code()));
    }
    let v: Value = r.json().await.map_err(|e| e.to_string())?;
    let hex = v["secret"].as_str().ok_or("graft-ops answered no secret")?;
    let bytes = graftyard_lookup::unhex(hex).ok_or("graft-ops answered no hex")?;
    String::from_utf8(bytes).map_err(|_| "the unwrapped secret is not UTF-8".to_owned())
}

async fn write_all(s: &mut Socket, mut b: &[u8]) -> std::io::Result<()> {
    while !b.is_empty() {
        let n = std::future::poll_fn(|cx| std::pin::Pin::new(&mut *s).poll_write(cx, b)).await?;
        if n == 0 {
            return Err(std::io::ErrorKind::WriteZero.into());
        }
        b = &b[n..];
    }
    Ok(())
}

/// The next bytes from the directory; empty when it closed.
async fn read_some(s: &mut Socket) -> std::io::Result<Vec<u8>> {
    let mut buf = vec![0u8; 16 * 1024];
    let mut rb = ReadBuf::new(&mut buf);
    std::future::poll_fn(|cx| std::pin::Pin::new(&mut *s).poll_read(cx, &mut rb)).await?;
    let n = rb.filled().len();
    buf.truncate(n);
    Ok(buf)
}

/// One sign-in's whole conversation with the directory.
async fn converse(cfg: &LdapWithConfig, s: LdapSettings, login: &str, password: &str) -> Outcome {
    let (mut si, mut step) = SignIn::start(s, login, password)?;
    let transport = match cfg.encryption {
        LdapEncryption::Plain => SecureTransport::Off,
        LdapEncryption::Ldaps => SecureTransport::On,
        LdapEncryption::StartTls => SecureTransport::StartTls,
    };
    let closed = |_| LdapFail::Closed;
    let mut sock = ConnectionBuilder::new()
        .secure_transport(transport)
        .connect(cfg.host.to_string(), cfg.port)
        .map_err(|_| LdapFail::Closed)?;
    loop {
        match step {
            Step::Send(b) => write_all(&mut sock, &b).await.map_err(closed)?,
            Step::StartTls(b) => {
                sock = sock.start_tls();
                write_all(&mut sock, &b).await.map_err(closed)?;
            }
            Step::Wait => {}
            Step::Done(r) => {
                let _ = write_all(&mut sock, &si.unbind()).await;
                let _ = sock.close().await;
                return r;
            }
        }
        let got = read_some(&mut sock).await.map_err(closed)?;
        if got.is_empty() {
            return Err(LdapFail::Closed);
        }
        step = si.feed(&got);
    }
}

type Outcome = std::result::Result<LdapUser, LdapFail>;

/// The directory's answer for `login` and `password`, or `None` once `LDAP_WITHIN_S` passed.
async fn directory(cfg: &LdapWithConfig, bind_password: String, login: &str, password: &str) -> Option<Outcome> {
    let s = LdapSettings {
        encryption: cfg.encryption,
        bind_dn: cfg.bind_dn.to_string(),
        bind_password,
        bases: cfg.bases.iter().map(|b| b.to_string()).collect(),
        uid_attr: cfg.uid_attr.to_string(),
    };
    graftyard_git::compose::within(Duration::from_secs(LDAP_WITHIN_S), converse(cfg, s, login, password), Delay::from)
        .await
}

/// The password form's LDAP half: 200 with the session cookie, as a password sign-in answers.
pub(crate) async fn sign_in(c: &Ctx<'_>, cfg: &LdapWithConfig, login: &str, password: &str) -> Result<Reply> {
    let wrong = || Reply::error(401, "Incorrect username or password.", crate::ui::DOC);
    let bind_password = match &cfg.bind_password {
        Some(w) => match unwrap(c, w).await {
            Ok(p) => p,
            Err(e) => return Ok(unavailable(&e)),
        },
        None => String::new(),
    };
    let user = match directory(cfg, bind_password, login, password).await {
        Some(Ok(u)) => u,
        Some(Err(e)) if e.is_user() => return Ok(wrong()),
        Some(Err(e)) => {
            console_log!("ldap: {}:{} {:?}", cfg.host, cfg.port, e);
            return Ok(unavailable("The LDAP directory did not complete the sign-in."));
        }
        None => {
            console_log!("ldap: {}:{} gave no answer within {LDAP_WITHIN_S} s", cfg.host, cfg.port);
            return Ok(unavailable("The LDAP directory did not answer in time."));
        }
    };
    let Ok(login) = Login::from_idp(&user.uid) else {
        return Ok(Reply::error(403, "This directory user's uid makes no login here.", DOC));
    };
    let account = match crate::saml::account_for(c, &login).await {
        Ok(a) => a,
        Err(x) => return Ok(x),
    };
    let session = crate::ui::NewSession::new(c);
    let op = IdentityOp::LdapSignIn {
        id: session.id,
        install: install_account(),
        subject: Digest(subject_digest(&user.dn)),
    };
    let cmd = serde_json::to_value(IdentityCmd { cred: CredentialShard::NONE, op: session.op(op) })?;
    Ok(match crate::ident::commit_owner(c, ChainId::Identity(account), account, cmd).await {
        Ok(d) => match crate::ident::refused(&d).as_deref() {
            None => signed_in(account, &session, login.as_str()),
            Some("Suspended") => wrong(),
            Some("OtherSubject") => Reply::error(403, "Another user already owns the account.", DOC),
            Some("NeedFactor") => Reply::error(
                403,
                "This account has two-factor authentication, which LDAP sign-in does not take yet.",
                DOC,
            ),
            Some("WrongMethod") => Reply::error(403, "This install does not sign in with LDAP.", DOC),
            Some(e) => unavailable(&format!("the sign-in did not commit: {e}")),
        },
        Err(x) => x,
    })
}

fn signed_in(account: AccountId, session: &crate::ui::NewSession, login: &str) -> Reply {
    Reply::json(200, json!({ "login": login, "two_factor": false, "attempt": "" }))
        .with("set-cookie", session.cookie(account))
}

/// The admin route's LDAP half (`crate::oidc::instance_auth`): `{"type": "ldap", "host", "port"?, "encryption":
/// "plain" | "ldaps" | "starttls", "bind_dn"?, "bind_password"?, "bases": [...], "uid_attr"?}` as `LdapWith`, refused
/// 503 until 0x12.26 and 0x14.11 are enabled. `port` defaults to 636 for LDAPS and 389 otherwise, `uid_attr` to `uid`.
pub(crate) async fn config_of(c: &Ctx<'_>, b: &Value) -> std::result::Result<InstanceAuth, Reply> {
    for f in NEEDS {
        crate::ident::enabled(c, f)?;
    }
    let bad = |m: &str| Reply::error(422, m, "graftyard");
    let host = b["host"].as_str().filter(|h| !h.is_empty() && h.len() <= 253 && !h.contains(['/', ' ', ':']));
    let Some(host) = host else { return Err(bad("host is a hostname or address")) };
    let encryption = match b["encryption"].as_str() {
        Some("plain") => LdapEncryption::Plain,
        Some("ldaps") => LdapEncryption::Ldaps,
        Some("starttls") => LdapEncryption::StartTls,
        _ => return Err(bad("encryption is plain, ldaps, or starttls")),
    };
    let port = match &b["port"] {
        Value::Null => {
            if encryption == LdapEncryption::Ldaps {
                636
            } else {
                389
            }
        }
        p => match p.as_u64().and_then(|p| u16::try_from(p).ok()).filter(|p| *p > 0) {
            Some(p) => p,
            None => return Err(bad("port is 1 to 65535")),
        },
    };
    let bases: Vec<Box<str>> = b["bases"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(Into::into)
        .collect();
    if bases.is_empty() || bases.len() > LDAP_BASES_MAX {
        return Err(bad("bases names 1 to 8 search bases"));
    }
    let uid_attr = b["uid_attr"].as_str().unwrap_or("uid");
    if uid_attr.is_empty() || !uid_attr.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'.') {
        return Err(bad("uid_attr is an attribute name"));
    }
    let bind_dn = b["bind_dn"].as_str().unwrap_or("");
    let bind_password = match b["bind_password"].as_str().filter(|p| !p.is_empty()) {
        Some(p) => Some(crate::hooks::wrap(c, p).await?),
        None => None,
    };
    Ok(InstanceAuth::LdapWith(Box::new(LdapWithConfig {
        host: host.into(),
        port,
        encryption,
        bind_dn: bind_dn.into(),
        bind_password,
        bases,
        uid_attr: uid_attr.into(),
    })))
}

/// What `GET /api/graftyard/v1/admin/instance-auth` says of an LDAP config: never the password.
pub(crate) fn config_json(cfg: &LdapWithConfig) -> Value {
    let enc = match cfg.encryption {
        LdapEncryption::Plain => "plain",
        LdapEncryption::Ldaps => "ldaps",
        LdapEncryption::StartTls => "starttls",
    };
    json!({ "type": "ldap", "host": cfg.host.as_ref(), "port": cfg.port, "encryption": enc,
        "bind_dn": cfg.bind_dn.as_ref(), "bind_password_set": cfg.bind_password.is_some(),
        "bases": cfg.bases.iter().map(AsRef::as_ref).collect::<Vec<&str>>(), "uid_attr": cfg.uid_attr.as_ref() })
}
