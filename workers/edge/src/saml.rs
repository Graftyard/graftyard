//! Instance SAML (`design/SHARED.md`, "Instance SAML"; `build/BUILD-PLAN.md`, M7-WP14), GHES 3.22's service-provider
//! profile on the install's host:
//!
//! - `GET /saml/metadata`: the SP metadata, entity ID `https://HOST`, ACS `https://HOST/saml/consume`, HTTP-POST.
//! - `GET /sso`: redirects to the IdP's `sso_url` with a deflated, unsigned `AuthnRequest` whose ID is `_` and the hex
//!   SHA-256 of a drawn `RelayState`. The `RelayState` rides in a cookie scoped to the ACS, HttpOnly, Secure, and
//!   `SameSite=None`, because the IdP's POST back is cross-site.
//! - `POST /saml/consume`: takes a response only when that cookie names its `RelayState`, so `InResponseTo` is the
//!   request this browser started; an unsolicited response gets a new `AuthnRequest`, as GHES does with IdP-initiated
//!   SSO off. `graftyard_identity::saml::verify_response` checks the response, and its login is GHES's username
//!   normalization of the first identifier GHES reads. Then the edge commits the assertion's replay row
//!   (`CodeKind::SamlAssertion`, Tokens 0x11.7), signs up a login no account holds (GHES's JIT provisioning), and
//!   commits `SamlSignIn` (Identity 0x14.10), which binds the account to the assertion's subject on first use. It
//!   answers 200 with a page that moves to `/` within the host, where the `SameSite=Strict` session cookie it set is
//!   sent.
//!
//! Every route answers 404 unless the install's `InstanceAuth` is SAML, and 503 until `FormatsEnable` enabled the
//! formats it writes. The edge calls no IdP.

use graftyard_identity::saml::{Idp, SamlError, Sp, replay_hash, subject_digest, verify_response};
use graftyard_identity::{AccountKind, AuthzRead, IdentityCmd, IdentityOp, InstanceAuth, Login, install_account};
use graftyard_types::{AccountId, ChainId, CredentialShard, Digest};
use graftyard_wire::Reply;
use serde_json::{Value, json};
use sha2::Digest as _;
use worker::*;

use crate::Ctx;

const METADATA: &str = "/saml/metadata";
const SSO: &str = "/sso";
const ACS: &str = "/saml/consume";
const COOKIE: &str = "graftyard_saml";
const DOC: &str = "graftyard/saml";

/// The formats a SAML sign-in writes: the replay row, the sign-in, and `SamlWith`'s config.
pub const NEEDS: [graftyard_raft::Format; 3] = [
    graftyard_identity::TOKENS_FORMAT_V7,
    graftyard_identity::IDENTITY_FORMAT_V10,
    graftyard_identity::AUTHZ_FORMAT_V24,
];

fn respond(c: &Ctx<'_>, r: Reply) -> Result<Option<Response>> {
    crate::agents::respond(c, r).map(Some)
}

/// The request ID an `AuthnRequest` carries for `relay`: an XML ID (it starts with `_`) the browser cannot choose.
pub(crate) fn request_id(relay: &str) -> String {
    let d = sha2::Sha256::digest(format!("graftyard/saml/request\0{relay}").as_bytes());
    format!("_{}", d.iter().map(|b| format!("{b:02x}")).collect::<String>())
}

/// The SP's entity ID and ACS on `host`.
pub(crate) fn sp_of(host: &str) -> (String, String) {
    (format!("https://{host}"), format!("https://{host}{ACS}"))
}

/// GHES's SP metadata for `host` [doc: https://docs.github.com/en/enterprise-server@3.22/admin/managing-iam/iam-configuration-reference/saml-configuration-reference].
pub(crate) fn metadata(host: &str) -> String {
    let (entity, acs) = sp_of(host);
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<md:EntityDescriptor \
         xmlns:md=\"urn:oasis:names:tc:SAML:2.0:metadata\" entityID=\"{entity}\"><md:SPSSODescriptor \
         AuthnRequestsSigned=\"false\" WantAssertionsSigned=\"true\" \
         protocolSupportEnumeration=\"urn:oasis:names:tc:SAML:2.0:protocol\"><md:NameIDFormat>urn:oasis:names:tc:\
         SAML:1.1:nameid-format:unspecified</md:NameIDFormat><md:AssertionConsumerService \
         Binding=\"urn:oasis:names:tc:SAML:2.0:bindings:HTTP-POST\" Location=\"{acs}\" index=\"0\" \
         isDefault=\"true\"/></md:SPSSODescriptor></md:EntityDescriptor>\n"
    )
}

/// The `AuthnRequest` for `relay`, as its redirect binding's `SAMLRequest` parameter: raw DEFLATE, then base64
/// [doc: SAML 2.0 Bindings, 3.4.4.1].
pub(crate) fn authn_request(host: &str, sso_url: &str, relay: &str, now: graftyard_types::Timestamp) -> String {
    use std::io::Write as _;
    let (entity, acs) = sp_of(host);
    let xml = format!(
        "<samlp:AuthnRequest xmlns:samlp=\"urn:oasis:names:tc:SAML:2.0:protocol\" \
         xmlns:saml=\"urn:oasis:names:tc:SAML:2.0:assertion\" ID=\"{}\" Version=\"2.0\" IssueInstant=\"{}\" \
         Destination=\"{}\" AssertionConsumerServiceURL=\"{acs}\" \
         ProtocolBinding=\"urn:oasis:names:tc:SAML:2.0:bindings:HTTP-POST\"><saml:Issuer>{entity}</saml:Issuer>\
         </samlp:AuthnRequest>",
        request_id(relay),
        instant(now),
        xml_attr(sso_url),
    );
    let mut z = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
    z.write_all(xml.as_bytes()).expect("a Vec takes every byte");
    graftyard_git::pack::b64::encode(&z.finish().expect("a Vec takes every byte"))
}

fn xml_attr(s: &str) -> String {
    s.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;")
}

/// `xs:dateTime` in UTC with whole seconds.
fn instant(t: graftyard_types::Timestamp) -> String {
    let s = t.0 / 1000;
    let (days, rem) = (s / 86_400, s % 86_400);
    // Days since 1970-01-01 to a civil date (Howard Hinnant's algorithm).
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

fn relay_cookie(req: &Request) -> Result<Option<String>> {
    let h = req.headers().get("cookie")?.unwrap_or_default();
    Ok(h.split(';').map(str::trim).find_map(|kv| kv.strip_prefix(&format!("{COOKIE}="))).map(str::to_owned))
}

fn random_text() -> String {
    (0..3).flat_map(|_| crate::rand10()).map(|b| format!("{b:02x}")).collect()
}

/// A 302 to the IdP with a new `AuthnRequest` and its `RelayState` cookie.
fn start(c: &Ctx<'_>, sso_url: &str) -> Result<Option<Response>> {
    let relay = random_text();
    let mut to = url::Url::parse(sso_url).map_err(|e| e.to_string())?;
    to.query_pairs_mut()
        .append_pair("SAMLRequest", &authn_request(&c.cfg.host, sso_url, &relay, crate::now()))
        .append_pair("RelayState", &relay);
    let set = format!("{COOKIE}={relay}; Path={ACS}; Max-Age=600; HttpOnly; Secure; SameSite=None");
    let h = crate::headers(c.rid)?;
    h.set("location", to.as_str())?;
    h.set("set-cookie", &set)?;
    Ok(Some(Response::empty()?.with_status(302).with_headers(h)))
}

/// `GET /saml/metadata`, `GET /sso`, and `POST /saml/consume`, or `None` for another path.
pub async fn route(c: &Ctx<'_>, req: &mut Request, path: &str) -> Result<Option<Response>> {
    if path != METADATA && path != SSO && path != ACS {
        return Ok(None);
    }
    let fold = match crate::ident::authz_of(c, install_account()).await {
        Ok(a) => a,
        Err(e) => return respond(c, crate::api::unavailable(&e)),
    };
    let auth = fold.as_ref().map(|a| a.instance_auth()).unwrap_or_default();
    let Some((cfg, username_attribute)) = auth.saml() else {
        return respond(c, Reply::error(404, "This install does not sign in with SAML.", DOC));
    };
    if let Some(f) = NEEDS.iter().find(|f| !c.cfg.enabled.contains(f)) {
        return respond(c, crate::ident::enabled(c, *f).expect_err("not enabled"));
    }
    match (req.method(), path) {
        (Method::Get, METADATA) => {
            respond(c, Reply::bytes(200, "application/samlmetadata+xml", metadata(&c.cfg.host).into_bytes()))
        }
        (Method::Get, SSO) => start(c, &cfg.sso_url.0),
        (Method::Post, ACS) => {
            let form = req.form_data().await?;
            let field = |k: &str| match form.get(k) {
                Some(FormEntry::Field(v)) => Some(v),
                _ => None,
            };
            let (Some(response), Some(relay)) = (field("SAMLResponse"), field("RelayState")) else {
                return start(c, &cfg.sso_url.0);
            };
            // Unsolicited, or another browser's: start again, as GHES does with IdP-initiated SSO off.
            if relay_cookie(req)?.as_deref() != Some(relay.as_str()) {
                return start(c, &cfg.sso_url.0);
            }
            let Some(xml) = crate::b64_decode(&response) else {
                return respond(c, Reply::error(400, "SAMLResponse is not base64", DOC));
            };
            let (entity, acs) = sp_of(&c.cfg.host);
            let idp = Idp { issuer: &cfg.issuer, certificate_der: &cfg.certificate, username_attribute };
            let id = match verify_response(
                &xml,
                &Sp { entity_id: &entity, acs: &acs },
                &idp,
                &request_id(&relay),
                crate::now(),
            ) {
                Ok(i) => i,
                Err(e) => return respond(c, refused(e)),
            };
            respond(c, consume(c, &id, fold.as_ref()).await?)
        }
        _ => respond(c, Reply::error(405, "Method Not Allowed", DOC)),
    }
}

fn refused(e: SamlError) -> Reply {
    Reply::error(401, &format!("the SAML response was refused: {e}"), DOC)
}

/// After the response verified: the account for its login (signed up when none holds it), the replay row, then
/// `SamlSignIn`. 200 with the session cookie and a page that moves within the host.
/// With SCIM on (`crate::scim::saml_refusal`), only a user SCIM provisioned and active signs in, and no login is
/// signed up here.
async fn consume(
    c: &Ctx<'_>,
    id: &graftyard_identity::saml::SamlIdentity,
    install: Option<&graftyard_identity::AuthzFold>,
) -> Result<Reply> {
    let scim_on = install.is_some_and(|f| f.scim().on);
    let account = if scim_on {
        let held = match crate::ident::account_of(c, id.login.as_str()).await {
            Ok(Some((a, AccountKind::User))) => Some(a),
            Ok(_) => None,
            Err(e) => return Ok(crate::api::unavailable(&e)),
        };
        match (crate::scim::saml_refusal(install, held), held) {
            (None, Some(a)) => a,
            (why, _) => return Ok(Reply::error(403, why.unwrap_or("not provisioned"), DOC)),
        }
    } else {
        match account_for(c, &id.login).await {
            Ok(a) => a,
            Err(x) => return Ok(x),
        }
    };
    let hash = replay_hash(&id.issuer, &id.assertion_id);
    let put = json!({ "cred": crate::mail::OPERATOR, "op": { "PutCode": {
        "hash": hash, "kind": "SamlAssertion", "client": null, "scopes": 0, "account": account } } });
    let chain = ChainId::Tokens(graftyard_identity::shard_of_hash(&hash));
    match crate::ident::commit_system(c, chain, put).await {
        Ok(d) => match crate::ident::refused(&d).as_deref() {
            None => {}
            Some("Exists") => return Ok(Reply::error(401, "this SAML assertion was already used", DOC)),
            Some(e) => return Ok(crate::api::unavailable(&format!("the assertion's row did not commit: {e}"))),
        },
        Err(x) => return Ok(x),
    }
    let session = crate::ui::NewSession::new(c);
    let op = IdentityOp::SamlSignIn {
        id: session.id,
        install: install_account(),
        subject: Digest(subject_digest(id)),
        until: id.session_not_on_or_after,
    };
    let cmd = serde_json::to_value(IdentityCmd { cred: CredentialShard::NONE, op: session.op(op) })?;
    Ok(match crate::ident::commit_owner(c, ChainId::Identity(account), account, cmd).await {
        Ok(d) => match crate::ident::refused(&d).as_deref() {
            None => signed_in(account, &session),
            Some("OtherSubject") => Reply::error(403, "Another user already owns the account.", DOC),
            Some("Suspended") => Reply::error(403, "This account is suspended.", DOC),
            Some(e) => Reply::error(403, &format!("the sign-in was refused: {e}"), DOC),
        },
        Err(x) => x,
    })
}

/// The account whose login this is: a user's, or a new user's signed up now. An org's login is 403.
pub(crate) async fn account_for(c: &Ctx<'_>, login: &Login) -> std::result::Result<AccountId, Reply> {
    match crate::ident::account_of(c, login.as_str()).await {
        Ok(Some((a, AccountKind::User))) => return Ok(a),
        Ok(Some(_)) => return Err(Reply::error(403, "This identity's login belongs to an organization.", DOC)),
        Ok(None) => {}
        Err(e) => return Err(crate::api::unavailable(&e)),
    }
    if login.key().is_reserved() {
        return Err(Reply::error(403, "This identity's login is reserved here.", DOC));
    }
    match crate::mail::open_account(c, login, AccountKind::User).await? {
        Some(a) => Ok(a),
        // Taken between the read and the claim: read it again.
        None => match crate::ident::account_of(c, login.as_str()).await {
            Ok(Some((a, AccountKind::User))) => Ok(a),
            Ok(_) => Err(Reply::error(403, "This identity's login belongs to an organization.", DOC)),
            Err(e) => Err(crate::api::unavailable(&e)),
        },
    }
}

/// 200 with the session cookie and a page that moves to `/`: a redirect from the ACS's cross-site POST would not carry
/// the `SameSite=Strict` cookie on its first request.
fn signed_in(account: AccountId, session: &crate::ui::NewSession) -> Reply {
    let page = "<!doctype html><meta charset=\"utf-8\"><meta http-equiv=\"refresh\" content=\"0;url=/\">\
                <title>Signed in</title><p>Signed in. <a href=\"/\">Continue</a>.</p>\n";
    Reply::bytes(200, "text/html; charset=utf-8", page.as_bytes().to_vec())
        .with("set-cookie", session.cookie(account))
        .with("x-graftyard-account", account.0.0.to_string())
}

/// The admin route's SAML half (`crate::oidc::instance_auth`): `{"type": "saml", "sso_url", "issuer", "certificate":
/// PEM or base64 DER, "username_attribute"?}` as `SamlWith`, refused 503 until 0x12.24 is enabled.
pub(crate) fn config_of(c: &Ctx<'_>, b: &Value) -> std::result::Result<InstanceAuth, Reply> {
    crate::ident::enabled(c, graftyard_identity::AUTHZ_FORMAT_V24)?;
    let (Some(sso_url), Some(issuer), Some(cert)) =
        (b["sso_url"].as_str(), b["issuer"].as_str(), b["certificate"].as_str())
    else {
        return Err(Reply::error(422, "sso_url, issuer, and certificate", "graftyard"));
    };
    if url::Url::parse(sso_url).map(|u| u.scheme() != "https").unwrap_or(true) {
        return Err(Reply::error(422, "sso_url is an https URL", "graftyard"));
    }
    let der = graftyard_identity::saml::certificate_der(cert)
        .map_err(|e| Reply::error(422, &format!("certificate: {e}"), "graftyard"))?;
    let username_attribute = b["username_attribute"].as_str().filter(|s| !s.is_empty()).map(Into::into);
    Ok(InstanceAuth::SamlWith {
        config: graftyard_identity::SamlConfig {
            sso_url: graftyard_identity::Url(sso_url.into()),
            issuer: issuer.into(),
            certificate: der.into(),
        },
        username_attribute,
    })
}

/// What `GET /api/graftyard/v1/admin/instance-auth` says of a SAML config: never the certificate, its fingerprint.
pub(crate) fn config_json(a: &InstanceAuth) -> Option<Value> {
    let (cfg, attr) = a.saml()?;
    Some(json!({ "type": "saml", "sso_url": cfg.sso_url.0.as_ref(), "issuer": cfg.issuer.as_ref(),
        "certificate_sha256": graftyard_identity::saml::fingerprint(&cfg.certificate), "username_attribute": attr }))
}

#[cfg(test)]
mod tests {
    use std::io::Read as _;

    use super::*;

    /// The request ID is the same for one `RelayState` and differs for another, and the `AuthnRequest` inflates to the
    /// XML naming it, the ACS, and the SP's entity ID.
    #[test]
    fn an_authn_request_names_its_relay_states_id_and_this_sp() {
        let (a, b) = (request_id("r1"), request_id("r2"));
        assert!(a.starts_with('_') && a.len() == 65 && a != b && a == request_id("r1"));
        let enc = authn_request(
            "git.example",
            "https://idp.example/sso?x=1&y=2",
            "r1",
            graftyard_types::Timestamp(1_796_472_000_000),
        );
        let raw = graftyard_git::pack::b64::decode(&enc).unwrap();
        let mut xml = String::new();
        flate2::read::DeflateDecoder::new(&raw[..]).read_to_string(&mut xml).unwrap();
        assert!(xml.contains(&format!("ID=\"{a}\"")), "{xml}");
        assert!(xml.contains("AssertionConsumerServiceURL=\"https://git.example/saml/consume\""));
        assert!(xml.contains("<saml:Issuer>https://git.example</saml:Issuer>"));
        assert!(xml.contains("Destination=\"https://idp.example/sso?x=1&amp;y=2\""));
        assert!(xml.contains("IssueInstant=\"2026-12-05T12:00:00Z\""), "{xml}");
        let md = metadata("git.example");
        assert!(
            md.contains("entityID=\"https://git.example\"")
                && md.contains("Location=\"https://git.example/saml/consume\"")
        );
    }
}
