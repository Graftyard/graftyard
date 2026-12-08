//! Instance SAML's response verifier (`design/SHARED.md`, "Instance SAML"; M7-WP14): GHES 3.22's service-provider
//! profile, with Graftyard's own verifier on `roxmltree` and the `rsa` crate, pure, so it builds for wasm32 with no
//! randomness and no clock but the `now` the edge passes.
//!
//! It is the smallest verifier that takes an IdP's signed response, and it refuses everything else by name: a
//! response over `SAML_RESPONSE_MAX` [guess], a DTD, a comment, a processing instruction, an `EncryptedAssertion`, a
//! repeated `ID`, and any `Assertion` but one child of the `Response`. Every `ds:Signature` must be the direct child
//! of the `Response` or the `Assertion`, at least one must exist, and each must verify: one SHA-256 `Reference` to its
//! parent's `ID`, exactly the enveloped-signature and exclusive c14n transforms, and RSA-SHA256 under the configured
//! certificate, whose expiry is not enforced, as GHES does not [doc: https://docs.github.com/en/enterprise-server@3.22/admin/managing-iam/iam-configuration-reference/saml-configuration-reference].
//! Every field is read from the single `Assertion`, the element a verified signature covers (its own, or the
//! `Response`'s whose child it is), by walking its children, never by a second search of the document, so a wrapped
//! copy is never read [doc: Somorovsky et al., "On Breaking SAML: Be Whoever You Want to Be", USENIX Security 2012].
//! The bearer checks follow the Web Browser SSO profile [doc: https://docs.oasis-open.org/security/saml/v2.0/saml-profiles-2.0-os.pdf, 4.1.4.2 and 4.1.4.3].
//!
//! Exclusive XML canonicalization without comments [doc: https://www.w3.org/TR/xml-exc-c14n/] is implemented here
//! over a `roxmltree` subtree, with each element's and attribute's prefix read from the source text. Its output is
//! checked byte for byte against libxml2's for the corpus `tests/samlcorpus/gen.py` writes.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use graftyard_types::Timestamp;
use roxmltree::{Document, Node, NodeId, ParsingOptions};
use rsa::RsaPublicKey;
use rsa::pkcs1v15::{Signature, VerifyingKey};
use rsa::pkcs8::DecodePublicKey as _;
use rsa::pkcs8::der::{Reader as _, SliceReader};
use rsa::sha2::Sha256;
use rsa::signature::Verifier as _;
use sha2::Digest as _;

use crate::Login;

/// How far the IdP's clock may be from the edge's either way [guess].
pub const SAML_SKEW_S: u64 = 60;
/// A bearer `SubjectConfirmationData`'s `NotOnOrAfter` may be at most this far ahead (plus the skew) [guess], so the
/// replay row (`crate::tokens::SAML_ASSERTION_TTL`) outlives every assertion the verifier takes.
pub const SAML_ASSERTION_MAX_S: u64 = 3600;
/// The largest decoded `SAMLResponse` taken [guess].
pub const SAML_RESPONSE_MAX: usize = 256 * 1024;
/// `roxmltree`'s node limit: an Okta response is about 60 nodes.
const NODES_MAX: u32 = 10_000;

const PROTOCOL: &str = "urn:oasis:names:tc:SAML:2.0:protocol";
const ASSERTION: &str = "urn:oasis:names:tc:SAML:2.0:assertion";
const DS: &str = "http://www.w3.org/2000/09/xmldsig#";
const EXC_C14N: &str = "http://www.w3.org/2001/10/xml-exc-c14n#";
const ENVELOPED: &str = "http://www.w3.org/2000/09/xmldsig#enveloped-signature";
const RSA_SHA256: &str = "http://www.w3.org/2001/04/xmldsig-more#rsa-sha256";
const SHA256: &str = "http://www.w3.org/2001/04/xmlenc#sha256";
const SUCCESS: &str = "urn:oasis:names:tc:SAML:2.0:status:Success";
const BEARER: &str = "urn:oasis:names:tc:SAML:2.0:cm:bearer";
const UNSPECIFIED: &str = "urn:oasis:names:tc:SAML:1.1:nameid-format:unspecified";
const CLAIM_NAME: &str = "http://schemas.xmlsoap.org/ws/2005/05/identity/claims/name";
const CLAIM_EMAIL: &str = "http://schemas.xmlsoap.org/ws/2005/05/identity/claims/emailaddress";

/// This install as the service provider: entity ID `https://HOST`, ACS `https://HOST/saml/consume`.
#[derive(Clone, Copy, Debug)]
pub struct Sp<'a> {
    pub entity_id: &'a str,
    pub acs: &'a str,
}

/// The configured IdP (`InstanceAuth::Saml`/`SamlWith`): its issuer, its one certificate (DER, from
/// `certificate_der`), and the attribute GHES reads the username from first.
#[derive(Clone, Copy, Debug)]
pub struct Idp<'a> {
    pub issuer: &'a str,
    pub certificate_der: &'a [u8],
    pub username_attribute: Option<&'a str>,
}

/// What a verified response says: the replay row's key (`replay_hash`), the subject the account binds to
/// (`subject_digest`), and the login GHES made from the same assertion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SamlIdentity {
    pub issuer: String,
    pub assertion_id: String,
    pub name_id: String,
    pub name_id_format: Option<String>,
    pub login: Login,
    /// The earlier of the bearer confirmation's and the `Conditions`' `NotOnOrAfter`.
    pub not_on_or_after: Timestamp,
    /// Parsed but not acted on in the first cut (`decisions/OPEN-QUESTIONS.md`, F325).
    pub session_not_on_or_after: Option<Timestamp>,
}

/// One variant per refusal class. None is retried into success.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SamlError {
    #[error("the response is over SAML_RESPONSE_MAX")]
    TooLarge,
    #[error("the response is not well-formed UTF-8 XML")]
    Parse,
    #[error("the response has a DTD")]
    Dtd,
    #[error("the response has a comment")]
    Comment,
    #[error("the response has a processing instruction")]
    ProcessingInstruction,
    #[error("the response has an EncryptedAssertion")]
    Encrypted,
    #[error("two elements have the same ID")]
    DuplicateId,
    #[error("the root is not a samlp:Response")]
    NotResponse,
    #[error("the response does not hold exactly one Assertion, a child of the Response")]
    Assertions,
    #[error("a required element or attribute is missing or repeated")]
    Shape,
    #[error("the status is not Success")]
    Status,
    #[error("no signature")]
    NoSignature,
    #[error("a signature is not a child of the Response or the Assertion")]
    SignaturePlace,
    #[error("a signature is not shaped as an enveloped signature")]
    SignatureShape,
    #[error("a signature uses an algorithm or transform other than exclusive c14n, RSA-SHA256, and SHA-256")]
    Algorithm,
    #[error("a signature does not have exactly one Reference, to its parent's ID")]
    Reference,
    #[error("a reference's digest does not match")]
    Digest,
    #[error("the signature does not verify under the configured certificate")]
    Signature,
    #[error("not an X.509 certificate with an RSA key")]
    Certificate,
    #[error("the issuer is not the configured IdP")]
    Issuer,
    #[error("the Destination is not this install's ACS")]
    Destination,
    #[error("InResponseTo is not this sign-in's AuthnRequest")]
    InResponseTo,
    #[error("the Subject does not hold one NameID that is one text node")]
    Subject,
    #[error("no bearer SubjectConfirmation")]
    Bearer,
    #[error("the Recipient is not this install's ACS")]
    Recipient,
    #[error("expired")]
    Expired,
    #[error("not yet valid")]
    NotYet,
    #[error("the bearer NotOnOrAfter is more than SAML_ASSERTION_MAX_S ahead")]
    TooLong,
    #[error("the audience does not name this install")]
    Audience,
    #[error("a time is not an xs:dateTime in UTC")]
    Time,
    #[error("the identifier maps to no login")]
    NoLogin,
}

/// Verifies a decoded `SAMLResponse` for this install, the configured IdP, and the `AuthnRequest` ID the edge sent,
/// at `now`.
pub fn verify_response(
    xml: &[u8],
    sp: &Sp,
    idp: &Idp,
    request_id: &str,
    now: Timestamp,
) -> Result<SamlIdentity, SamlError> {
    if xml.len() > SAML_RESPONSE_MAX {
        return Err(SamlError::TooLarge);
    }
    let src = core::str::from_utf8(xml).map_err(|_| SamlError::Parse)?;
    let opts = ParsingOptions { allow_dtd: false, nodes_limit: NODES_MAX, ..ParsingOptions::default() };
    let doc = match Document::parse_with_options(src, opts) {
        Ok(d) => d,
        Err(roxmltree::Error::DtdDetected) => return Err(SamlError::Dtd),
        Err(_) => return Err(SamlError::Parse),
    };
    let root = doc.root_element();
    // `roxmltree` takes a DTD with no internal subset; refuse it too.
    if src[..root.range().start].contains("<!DOCTYPE") {
        return Err(SamlError::Dtd);
    }
    let mut ids: Vec<&str> = Vec::new();
    for n in doc.descendants() {
        if n.is_comment() {
            return Err(SamlError::Comment);
        }
        if n.is_pi() {
            return Err(SamlError::ProcessingInstruction);
        }
        if n.tag_name().name() == "EncryptedAssertion" {
            return Err(SamlError::Encrypted);
        }
        ids.extend(n.attributes().filter(|a| a.name() == "ID").map(|a| a.value()));
    }
    ids.sort_unstable();
    if ids.windows(2).any(|w| w[0] == w[1]) {
        return Err(SamlError::DuplicateId);
    }
    if !root.has_tag_name((PROTOCOL, "Response")) {
        return Err(SamlError::NotResponse);
    }
    let assertions: Vec<Node> = doc.descendants().filter(|n| n.has_tag_name((ASSERTION, "Assertion"))).collect();
    let [assertion] = assertions[..] else { return Err(SamlError::Assertions) };
    if assertion.parent() != Some(root) {
        return Err(SamlError::Assertions);
    }

    let key = public_key(idp.certificate_der)?;
    let signatures: Vec<Node> = doc.descendants().filter(|n| n.has_tag_name((DS, "Signature"))).collect();
    if signatures.is_empty() {
        return Err(SamlError::NoSignature);
    }
    if signatures.iter().any(|s| s.parent() != Some(root) && s.parent() != Some(assertion)) {
        return Err(SamlError::SignaturePlace);
    }
    for sig in &signatures {
        verify_signature(src, *sig, &key)?;
    }
    let response_signed = signatures.iter().any(|s| s.parent() == Some(root));

    // The Response's own fields: covered when it is signed, and only ever a reason to refuse when it is not.
    match root.attribute("Destination") {
        Some(d) if d != sp.acs => return Err(SamlError::Destination),
        None if response_signed => return Err(SamlError::Destination),
        _ => {}
    }
    if root.attribute("InResponseTo").is_some_and(|r| r != request_id) {
        return Err(SamlError::InResponseTo);
    }
    if let Some(issuer) = one_child(root, ASSERTION, "Issuer")?
        && text(issuer) != Some(idp.issuer)
    {
        return Err(SamlError::Issuer);
    }
    let status = one_child(root, PROTOCOL, "Status")?.ok_or(SamlError::Status)?;
    let code = one_child(status, PROTOCOL, "StatusCode")?.ok_or(SamlError::Status)?;
    if code.attribute("Value") != Some(SUCCESS) {
        return Err(SamlError::Status);
    }

    // Everything below is read from `assertion`, the element a verified signature covers.
    let assertion_id = assertion.attribute("ID").filter(|i| !i.is_empty()).ok_or(SamlError::Shape)?;
    let issuer = one_child(assertion, ASSERTION, "Issuer")?.ok_or(SamlError::Issuer)?;
    if text(issuer) != Some(idp.issuer) {
        return Err(SamlError::Issuer);
    }
    let subject = one_child(assertion, ASSERTION, "Subject")?.ok_or(SamlError::Subject)?;
    let name_id_node =
        one_child(subject, ASSERTION, "NameID").map_err(|_| SamlError::Subject)?.ok_or(SamlError::Subject)?;
    // One text node, so a comment or an element inside the NameID can never shorten what is read.
    let mut name_kids = name_id_node.children();
    let name_id = match (name_kids.next(), name_kids.next()) {
        (Some(t), None) if t.is_text() => t.text().unwrap_or_default(),
        _ => return Err(SamlError::Subject),
    };
    if name_id.is_empty() {
        return Err(SamlError::Subject);
    }
    let name_id_format = name_id_node.attribute("Format");

    let skew = SAML_SKEW_S * 1000;
    let mut bearer_until = None;
    for sc in elements(subject).filter(|n| n.has_tag_name((ASSERTION, "SubjectConfirmation"))) {
        if sc.attribute("Method") != Some(BEARER) {
            continue;
        }
        let data = one_child(sc, ASSERTION, "SubjectConfirmationData")?.ok_or(SamlError::Bearer)?;
        if data.attribute("Recipient") != Some(sp.acs) {
            return Err(SamlError::Recipient);
        }
        if data.attribute("InResponseTo") != Some(request_id) {
            return Err(SamlError::InResponseTo);
        }
        let until = time(data.attribute("NotOnOrAfter").ok_or(SamlError::Bearer)?)?;
        if until.0 <= now.0.saturating_sub(skew) {
            return Err(SamlError::Expired);
        }
        if until.0 > now.0 + (SAML_ASSERTION_MAX_S * 1000) + skew {
            return Err(SamlError::TooLong);
        }
        if let Some(nb) = data.attribute("NotBefore")
            && time(nb)?.0 > now.0 + skew
        {
            return Err(SamlError::NotYet);
        }
        bearer_until = Some(bearer_until.map_or(until, |u: Timestamp| u.min(until)));
    }
    let mut not_on_or_after = bearer_until.ok_or(SamlError::Bearer)?;

    let conditions = one_child(assertion, ASSERTION, "Conditions")?.ok_or(SamlError::Audience)?;
    if let Some(nb) = conditions.attribute("NotBefore")
        && time(nb)?.0 > now.0 + skew
    {
        return Err(SamlError::NotYet);
    }
    if let Some(na) = conditions.attribute("NotOnOrAfter") {
        let na = time(na)?;
        if na.0 <= now.0.saturating_sub(skew) {
            return Err(SamlError::Expired);
        }
        not_on_or_after = not_on_or_after.min(na);
    }
    // Every AudienceRestriction must name this install [doc: SAML core 2.0, 2.5.1.4].
    let restrictions: Vec<Node> =
        elements(conditions).filter(|n| n.has_tag_name((ASSERTION, "AudienceRestriction"))).collect();
    let names_us =
        |r: &Node| elements(*r).any(|a| a.has_tag_name((ASSERTION, "Audience")) && text(a) == Some(sp.entity_id));
    if restrictions.is_empty() || !restrictions.iter().all(names_us) {
        return Err(SamlError::Audience);
    }

    let session_not_on_or_after = match one_child(assertion, ASSERTION, "AuthnStatement") {
        Ok(Some(s)) => s.attribute("SessionNotOnOrAfter").map(time).transpose()?,
        Ok(None) => None,
        // More than one AuthnStatement: the first one's session bound.
        Err(_) => elements(assertion)
            .find(|n| n.has_tag_name((ASSERTION, "AuthnStatement")))
            .and_then(|s| s.attribute("SessionNotOnOrAfter"))
            .map(time)
            .transpose()?,
    };
    let login = login_of(assertion, name_id, idp.username_attribute)?;
    Ok(SamlIdentity {
        issuer: idp.issuer.into(),
        assertion_id: assertion_id.into(),
        name_id: name_id.into(),
        name_id_format: name_id_format.map(Into::into),
        login,
        not_on_or_after,
        session_not_on_or_after,
    })
}

/// GHES's order of identifiers [doc: https://docs.github.com/en/enterprise-server@3.22/admin/managing-iam/iam-configuration-reference/username-considerations-for-external-authentication]:
/// the attribute `username_attribute` names (by `Name` or `FriendlyName`), the `claims/name` attribute, the
/// `claims/emailaddress` attribute, then the `NameID`; `Login::from_idp` of the first present (its first
/// `AttributeValue`'s text). The first present decides: one that maps to nothing is `NoLogin`, with no fallback.
fn login_of(assertion: Node, name_id: &str, username_attribute: Option<&str>) -> Result<Login, SamlError> {
    let attrs: Vec<(Option<&str>, Option<&str>, &str)> = elements(assertion)
        .filter(|n| n.has_tag_name((ASSERTION, "AttributeStatement")))
        .flat_map(elements)
        .filter(|n| n.has_tag_name((ASSERTION, "Attribute")))
        .filter_map(|a| {
            let v = elements(a).find(|v| v.has_tag_name((ASSERTION, "AttributeValue")))?;
            Some((a.attribute("Name"), a.attribute("FriendlyName"), text(v).filter(|t| !t.is_empty())?))
        })
        .collect();
    let by_name = |n: &str| attrs.iter().find(|a| a.0 == Some(n)).map(|a| a.2);
    let configured =
        username_attribute.and_then(|u| attrs.iter().find(|a| a.0 == Some(u) || a.1 == Some(u)).map(|a| a.2));
    let identifier = configured.or_else(|| by_name(CLAIM_NAME)).or_else(|| by_name(CLAIM_EMAIL)).unwrap_or(name_id);
    Login::from_idp(identifier).map_err(|_| SamlError::NoLogin)
}

/// The replay row's key: SHA-256 of `graftyard/saml/` ‖ issuer ‖ NUL ‖ assertion ID (`PutCode { kind:
/// SamlAssertion }`, Tokens 0x11.7).
pub fn replay_hash(issuer: &str, assertion_id: &str) -> [u8; 32] {
    let mut h = sha2::Sha256::new();
    h.update(b"graftyard/saml/");
    h.update(issuer.as_bytes());
    h.update([0]);
    h.update(assertion_id.as_bytes());
    h.finalize().into()
}

/// The subject the account binds to (`SsoEvent::Linked`): SHA-256 of the NameID format ‖ NUL ‖ NameID. A NameID with
/// no `Format` has the unspecified format [doc: SAML core 2.0, 8.3.1], so the subject does not change if an IdP
/// starts sending it.
pub fn subject_digest(id: &SamlIdentity) -> [u8; 32] {
    let mut h = sha2::Sha256::new();
    h.update(id.name_id_format.as_deref().unwrap_or(UNSPECIFIED).as_bytes());
    h.update([0]);
    h.update(id.name_id.as_bytes());
    h.finalize().into()
}

/// The DER of a PEM (`-----BEGIN CERTIFICATE-----`) or bare base64 certificate, refused unless it holds an RSA key.
pub fn certificate_der(text: &str) -> Result<Vec<u8>, SamlError> {
    const BEGIN: &str = "-----BEGIN CERTIFICATE-----";
    const END: &str = "-----END CERTIFICATE-----";
    let body = match text.find(BEGIN) {
        Some(i) => {
            let rest = &text[i + BEGIN.len()..];
            &rest[..rest.find(END).ok_or(SamlError::Certificate)?]
        }
        None => text,
    };
    let der = b64(body).ok_or(SamlError::Certificate)?;
    public_key(&der)?;
    Ok(der)
}

/// The SHA-256 fingerprint of a certificate's DER, in lowercase hex with no colons, as the admin route's `GET`
/// answers it.
pub fn fingerprint(der: &[u8]) -> String {
    sha2::Sha256::digest(der).iter().map(|b| format!("{b:02x}")).collect()
}

/// The RSA key of an X.509 certificate: Certificate ::= SEQUENCE { tbsCertificate SEQUENCE { [0] version OPTIONAL,
/// serialNumber, signature, issuer, validity, subject, subjectPublicKeyInfo, ... }, ... } [doc: RFC 5280, 4.1].
fn public_key(der: &[u8]) -> Result<RsaPublicKey, SamlError> {
    let spki = (|| {
        let mut r = SliceReader::new(der)?;
        let spki = r.sequence(|cert| {
            let spki = cert.sequence(|tbs| {
                if tbs.peek_byte() == Some(0xA0) {
                    tbs.tlv_bytes()?;
                }
                for _ in 0..5 {
                    tbs.tlv_bytes()?;
                }
                let spki = tbs.tlv_bytes()?;
                while !tbs.is_finished() {
                    tbs.tlv_bytes()?;
                }
                Ok(spki)
            })?;
            while !cert.is_finished() {
                cert.tlv_bytes()?;
            }
            Ok(spki)
        })?;
        r.finish(spki)
    })()
    .map_err(|_: rsa::pkcs8::der::Error| SamlError::Certificate)?;
    RsaPublicKey::from_public_key_der(spki).map_err(|_| SamlError::Certificate)
}

/// Checks one enveloped signature against `key` [doc: XML Signature 1.1, 3.2, Core Validation].
fn verify_signature(src: &str, sig: Node, key: &RsaPublicKey) -> Result<(), SamlError> {
    let parent = sig.parent_element().ok_or(SamlError::SignaturePlace)?;
    let kids = element_children(sig)?;
    let (signed_info, value) = match kids[..] {
        [si, sv] | [si, sv, _] if kids.get(2).is_none_or(|k| is(*k, DS, "KeyInfo")) => (si, sv),
        _ => return Err(SamlError::SignatureShape),
    };
    if !is(signed_info, DS, "SignedInfo") || !is(value, DS, "SignatureValue") {
        return Err(SamlError::SignatureShape);
    }
    let si = element_children(signed_info)?;
    let [c14n_method, method, references @ ..] = &si[..] else { return Err(SamlError::SignatureShape) };
    if !is(*c14n_method, DS, "CanonicalizationMethod")
        || !is(*method, DS, "SignatureMethod")
        || !references.iter().all(|r| is(*r, DS, "Reference"))
    {
        return Err(SamlError::SignatureShape);
    }
    let [reference] = references[..] else { return Err(SamlError::Reference) };
    let signed_info_prefixes = exc_c14n(*c14n_method)?;
    if method.attribute("Algorithm") != Some(RSA_SHA256) {
        return Err(SamlError::Algorithm);
    }
    if !element_children(*method)?.is_empty() {
        return Err(SamlError::SignatureShape);
    }
    let id = parent.attribute("ID").ok_or(SamlError::Reference)?;
    if reference.attribute("URI").and_then(|u| u.strip_prefix('#')) != Some(id) {
        return Err(SamlError::Reference);
    }
    let rk = element_children(reference)?;
    let [transforms, digest_method, digest_value] = rk[..] else { return Err(SamlError::SignatureShape) };
    if !is(transforms, DS, "Transforms")
        || !is(digest_method, DS, "DigestMethod")
        || !is(digest_value, DS, "DigestValue")
    {
        return Err(SamlError::SignatureShape);
    }
    let tk = element_children(transforms)?;
    let [enveloped, c14n] = tk[..] else { return Err(SamlError::Algorithm) };
    if !is(enveloped, DS, "Transform")
        || enveloped.attribute("Algorithm") != Some(ENVELOPED)
        || !element_children(enveloped)?.is_empty()
        || !is(c14n, DS, "Transform")
    {
        return Err(SamlError::Algorithm);
    }
    let reference_prefixes = exc_c14n(c14n)?;
    if digest_method.attribute("Algorithm") != Some(SHA256) {
        return Err(SamlError::Algorithm);
    }
    let expected = text(digest_value).and_then(b64).ok_or(SamlError::SignatureShape)?;
    let computed = sha2::Sha256::digest(canonicalize(src, parent, Some(sig.id()), &reference_prefixes));
    if computed[..] != expected[..] {
        return Err(SamlError::Digest);
    }
    let value = text(value).and_then(b64).ok_or(SamlError::SignatureShape)?;
    let value = Signature::try_from(value.as_slice()).map_err(|_| SamlError::Signature)?;
    let signed = canonicalize(src, signed_info, None, &signed_info_prefixes);
    VerifyingKey::<Sha256>::new(key.clone()).verify(&signed, &value).map_err(|_| SamlError::Signature)
}

/// An exclusive c14n `CanonicalizationMethod` or `Transform`: its InclusiveNamespaces PrefixList, if any. A list
/// naming `#default` is refused: libxml2 ignores the token where the spec renders the default namespace
/// (`tests/samlcorpus/gen.py`), and no IdP needs it.
fn exc_c14n<'a>(n: Node<'a, '_>) -> Result<Vec<&'a str>, SamlError> {
    if n.attribute("Algorithm") != Some(EXC_C14N) {
        return Err(SamlError::Algorithm);
    }
    match element_children(n)?[..] {
        [] => Ok(Vec::new()),
        [inc] if is(inc, EXC_C14N, "InclusiveNamespaces") && element_children(inc)?.is_empty() => {
            let list: Vec<&str> = inc.attribute("PrefixList").unwrap_or_default().split_ascii_whitespace().collect();
            if list.contains(&"#default") { Err(SamlError::Algorithm) } else { Ok(list) }
        }
        _ => Err(SamlError::SignatureShape),
    }
}

fn is(n: Node, ns: &str, name: &str) -> bool {
    n.has_tag_name((ns, name))
}

fn elements<'a, 'i>(n: Node<'a, 'i>) -> impl Iterator<Item = Node<'a, 'i>> {
    n.children().filter(Node::is_element)
}

/// The element children of a signature's parts, refusing any text that is not whitespace between them.
fn element_children<'a, 'i>(n: Node<'a, 'i>) -> Result<Vec<Node<'a, 'i>>, SamlError> {
    let stray =
        n.children().any(|c| c.is_text() && !c.text().unwrap_or_default().bytes().all(|b| b.is_ascii_whitespace()));
    if stray { Err(SamlError::SignatureShape) } else { Ok(elements(n).collect()) }
}

/// The child element `name` if there is at most one; `Shape` if there are more.
fn one_child<'a, 'i>(n: Node<'a, 'i>, ns: &str, name: &str) -> Result<Option<Node<'a, 'i>>, SamlError> {
    let mut it = elements(n).filter(|c| c.has_tag_name((ns, name)));
    match (it.next(), it.next()) {
        (first, None) => Ok(first),
        _ => Err(SamlError::Shape),
    }
}

/// An element's text when its content is exactly one text node (or none: the empty string).
fn text<'a>(n: Node<'a, '_>) -> Option<&'a str> {
    let mut it = n.children();
    match (it.next(), it.next()) {
        (None, _) => Some(""),
        (Some(t), None) if t.is_text() => t.text(),
        _ => None,
    }
}

fn b64(s: &str) -> Option<Vec<u8>> {
    let s: String = s.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    B64.decode(s).ok()
}

/// An `xs:dateTime` in UTC (`Z` or `+00:00`, optional fractional seconds, kept to the millisecond) as a `Timestamp`.
fn time(s: &str) -> Result<Timestamp, SamlError> {
    utc_ms(s).map(Timestamp).ok_or(SamlError::Time)
}

/// Milliseconds since the epoch of `YYYY-MM-DDTHH:MM:SS[.fff](Z|+00:00)`, or `None` (also `crate::smime`'s, for an
/// X.509 time it writes in this form).
pub(crate) fn utc_ms(s: &str) -> Option<u64> {
    let b = s.as_bytes();
    let num = |r: core::ops::Range<usize>| -> Option<u64> {
        let d = b.get(r)?;
        d.iter().all(u8::is_ascii_digit).then(|| d.iter().fold(0, |a, c| a * 10 + u64::from(c - b'0')))
    };
    (|| {
        if b.len() < 20 || b[4] != b'-' || b[7] != b'-' || b[10] != b'T' || b[13] != b':' || b[16] != b':' {
            return None;
        }
        let (y, mo, d, h, mi, sec) = (num(0..4)?, num(5..7)?, num(8..10)?, num(11..13)?, num(14..16)?, num(17..19)?);
        let mut rest = &b[19..];
        let mut ms = 0;
        if let [b'.', frac @ ..] = rest {
            let n = frac.iter().take_while(|c| c.is_ascii_digit()).count();
            if n == 0 {
                return None;
            }
            ms = frac[..n].iter().chain(b"000").take(3).fold(0, |a, c| a * 10 + u64::from(c - b'0'));
            rest = &frac[n..];
        }
        if rest != b"Z" && rest != b"+00:00" {
            return None;
        }
        let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
        let days_in = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
        if y < 1970 || !(1..=12).contains(&mo) || d < 1 || d > days_in[mo as usize - 1] || h > 23 || mi > 59 || sec > 59
        {
            return None;
        }
        // Days from the civil date [doc: Howard Hinnant, "chrono-Compatible Low-Level Date Algorithms"].
        let (y, mo) = if mo <= 2 { (y - 1, mo + 9) } else { (y, mo - 3) };
        let era = y / 400;
        let yoe = y - era * 400;
        let doy = (153 * mo + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        let days = era * 146_097 + doe - 719_468;
        Some(((days * 24 + h) * 60 + mi) * 60_000 + sec * 1000 + ms)
    })()
}

/// Exclusive XML canonicalization without comments of the subtree at `apex`, leaving out the subtree `skip` (the
/// enveloped-signature transform), with the InclusiveNamespaces `inclusive` handled as Canonical XML handles them
/// [doc: https://www.w3.org/TR/xml-exc-c14n/, 3]. Iterative, so a deep document cannot exhaust the stack.
fn canonicalize(src: &str, apex: Node, skip: Option<NodeId>, inclusive: &[&str]) -> Vec<u8> {
    enum Step<'a, 'i> {
        Open(Node<'a, 'i>),
        Close(&'i str, usize),
    }
    let mut out = Vec::new();
    // The namespace declarations output ancestors rendered, innermost last; the default namespace starts empty.
    let mut rendered: Vec<(&str, &str)> = vec![("", "")];
    let mut stack = vec![Step::Open(apex)];
    while let Some(step) = stack.pop() {
        let n = match step {
            Step::Close(qname, mark) => {
                out.extend_from_slice(b"</");
                out.extend_from_slice(qname.as_bytes());
                out.push(b'>');
                rendered.truncate(mark);
                continue;
            }
            Step::Open(n) => n,
        };
        if n.is_text() {
            escape(&mut out, n.text().unwrap_or_default(), false);
            continue;
        }
        if let Some(pi) = n.pi() {
            out.extend_from_slice(b"<?");
            out.extend_from_slice(pi.target.as_bytes());
            if let Some(v) = pi.value.filter(|v| !v.is_empty()) {
                out.push(b' ');
                out.extend_from_slice(v.as_bytes());
            }
            out.extend_from_slice(b"?>");
            continue;
        }
        if !n.is_element() || Some(n.id()) == skip {
            continue;
        }
        let qname = element_qname(src, n);
        let mut used: Vec<(&str, &str)> =
            vec![(qname.split_once(':').map_or("", |p| p.0), n.tag_name().namespace().unwrap_or(""))];
        let mut attrs: Vec<(&str, &str, &str, &str)> = Vec::new();
        for a in n.attributes() {
            let q = &src[a.range_qname()];
            if let Some((p, _)) = q.split_once(':')
                && p != "xml"
            {
                used.push((p, a.namespace().unwrap_or("")));
            }
            attrs.push((a.namespace().unwrap_or(""), a.name(), q, a.value()));
        }
        for p in inclusive {
            if let Some(uri) = n.lookup_namespace_uri(Some(p)).filter(|_| *p != "xml") {
                used.push((p, uri));
            }
        }
        used.sort_unstable();
        used.dedup_by_key(|u| u.0);
        let mark = rendered.len();
        out.push(b'<');
        out.extend_from_slice(qname.as_bytes());
        for (prefix, uri) in used {
            let current = rendered.iter().rev().find(|r| r.0 == prefix).map(|r| r.1);
            if current == Some(uri) {
                continue;
            }
            if prefix.is_empty() {
                out.extend_from_slice(b" xmlns=\"");
            } else {
                out.extend_from_slice(b" xmlns:");
                out.extend_from_slice(prefix.as_bytes());
                out.extend_from_slice(b"=\"");
            }
            escape(&mut out, uri, true);
            out.push(b'"');
            rendered.push((prefix, uri));
        }
        attrs.sort_unstable_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
        for (_, _, q, v) in attrs {
            out.push(b' ');
            out.extend_from_slice(q.as_bytes());
            out.extend_from_slice(b"=\"");
            escape(&mut out, v, true);
            out.push(b'"');
        }
        out.push(b'>');
        stack.push(Step::Close(qname, mark));
        stack.extend(n.children().rev().map(Step::Open));
    }
    out
}

/// An element's QName as written: `roxmltree` keeps the namespace but not the prefix, so it is read from the start
/// tag in the source.
fn element_qname<'i>(src: &'i str, n: Node<'_, 'i>) -> &'i str {
    let tag = &src[n.range().start + 1..];
    let end = tag.find(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>').unwrap_or(tag.len());
    &tag[..end]
}

/// C14N's escaping: `&`, `<`, `>`, and CR in text; `&`, `<`, `"`, TAB, LF, and CR in attribute values.
fn escape(out: &mut Vec<u8>, s: &str, attr: bool) {
    for c in s.bytes() {
        match (c, attr) {
            (b'&', _) => out.extend_from_slice(b"&amp;"),
            (b'<', _) => out.extend_from_slice(b"&lt;"),
            (b'>', false) => out.extend_from_slice(b"&gt;"),
            (b'"', true) => out.extend_from_slice(b"&quot;"),
            (b'\t', true) => out.extend_from_slice(b"&#x9;"),
            (b'\n', true) => out.extend_from_slice(b"&#xA;"),
            (b'\r', _) => out.extend_from_slice(b"&#xD;"),
            _ => out.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(format!("{}/tests/saml/{name}", env!("CARGO_MANIFEST_DIR"))).expect(name)
    }

    fn exc(src: &str, apex: Node, skip: Option<NodeId>, inclusive: &[&str]) -> String {
        String::from_utf8(canonicalize(src, apex, skip, inclusive)).expect("utf-8")
    }

    /// The two documents of the spec's section 2.2, whose `elem2` subtrees canonicalize the same.
    #[test]
    fn exclusive_c14n_matches_the_w3c_example() {
        let first = r#"<n0:local xmlns:n0="foo:bar"
             xmlns:n3="ftp://example.org">
      <n1:elem2 xmlns:n1="http://example.net"
                xml:lang="en">
          <n3:stuff xmlns:n3="ftp://example.org"/>
      </n1:elem2>
   </n0:local>"#;
        let second = r#"<n2:pdu xmlns:n1="http://example.com"
           xmlns:n2="http://foo.example"
           xml:lang="fr"
           xml:space="retain">
      <n1:elem2 xmlns:n1="http://example.net"
                xml:lang="en">
          <n3:stuff xmlns:n3="ftp://example.org"/>
      </n1:elem2>
   </n2:pdu>"#;
        let want = "<n1:elem2 xmlns:n1=\"http://example.net\" xml:lang=\"en\">\n          \
                    <n3:stuff xmlns:n3=\"ftp://example.org\"></n3:stuff>\n      </n1:elem2>";
        for src in [first, second] {
            let doc = Document::parse(src).expect("parses");
            let elem2 = doc.descendants().find(|n| n.has_tag_name("elem2")).expect("elem2");
            assert_eq!(exc(src, elem2, None, &[]), want);
        }
        // Section 2.1: the n1 declaration moves into the subtree it is used in.
        let src = "<n0:pdu xmlns:n0=\"http://a.example\">\n<n1:elem1 xmlns:n1=\"http://b.example\">\ncontent\n\
                   </n1:elem1>\n</n0:pdu>";
        let doc = Document::parse(src).expect("parses");
        assert_eq!(
            exc(src, doc.root_element(), None, &[]),
            "<n0:pdu xmlns:n0=\"http://a.example\">\n<n1:elem1 xmlns:n1=\"http://b.example\">\ncontent\n\
             </n1:elem1>\n</n0:pdu>"
        );
    }

    /// Byte for byte against libxml2's exclusive c14n (`tests/samlcorpus/gen.py` writes `c14n/`): each signature's
    /// SignedInfo and its referenced element with the signature left out, and the corner cases of `tricky.xml`.
    #[test]
    fn exclusive_c14n_matches_libxml2() {
        for (file, count) in
            [("okta", 1), ("response-signed", 1), ("both-signed", 2), ("login-7", 1), ("two-references", 1)]
        {
            let xml = fixture(&format!("{file}.xml"));
            let src = core::str::from_utf8(&xml).expect("utf-8");
            let doc = Document::parse(src).expect("parses");
            let sigs: Vec<Node> = doc.descendants().filter(|n| n.has_tag_name((DS, "Signature"))).collect();
            assert_eq!(sigs.len(), count, "{file}");
            for (i, sig) in sigs.iter().enumerate() {
                let si = sig.first_element_child().expect("SignedInfo");
                let cm = si.first_element_child().expect("CanonicalizationMethod");
                let got = canonicalize(src, si, None, &exc_c14n(cm).expect("exc-c14n"));
                assert_eq!(got, fixture(&format!("c14n/{file}.sig{i}.signedinfo")), "{file} sig{i} SignedInfo");
                let reference = elements(si).find(|n| is(*n, DS, "Reference")).expect("Reference");
                let c14n = elements(reference.first_element_child().expect("Transforms")).nth(1).expect("c14n");
                let got = canonicalize(
                    src,
                    sig.parent_element().expect("parent"),
                    Some(sig.id()),
                    &exc_c14n(c14n).expect("exc"),
                );
                assert_eq!(got, fixture(&format!("c14n/{file}.sig{i}.referenced")), "{file} sig{i} referenced");
            }
        }
        let xml = fixture("c14n/tricky.xml");
        let src = core::str::from_utf8(&xml).expect("utf-8");
        let doc = Document::parse(src).expect("parses");
        let cases: [(&str, &[&str]); 9] = [
            ("t0", &[]),
            ("t1", &[]),
            ("t2", &[]),
            ("t3", &[]),
            ("t4", &[]),
            ("t1", &["unused", "b"]),
            ("t2", &["r"]),
            ("t4", &["r", "unused"]),
            ("t3", &["r", "a"]),
        ];
        for (id, prefixes) in cases {
            let node = doc.descendants().find(|n| n.attribute("ID") == Some(id)).expect(id);
            let tag = if prefixes.is_empty() { "none".to_owned() } else { prefixes.join("_") };
            let want = fixture(&format!("c14n/tricky.{id}.{tag}"));
            assert_eq!(exc(src, node, None, prefixes), String::from_utf8(want).expect("utf-8"), "{id} {tag}");
        }
    }

    #[test]
    fn an_xs_datetime_parses_only_in_utc() {
        assert_eq!(time("2026-12-05T10:00:00Z"), Ok(Timestamp(1_796_464_800_000)));
        assert_eq!(time("2026-12-05T10:00:00.123Z"), Ok(Timestamp(1_796_464_800_123)));
        assert_eq!(time("2026-12-05T10:00:00.1+00:00"), Ok(Timestamp(1_796_464_800_100)));
        assert_eq!(time("2026-12-05T10:00:00.123456789Z"), Ok(Timestamp(1_796_464_800_123)));
        assert_eq!(time("1970-01-01T00:00:00Z"), Ok(Timestamp(0)));
        assert_eq!(time("2028-02-29T00:00:00Z"), Ok(Timestamp(1_835_395_200_000)));
        for bad in [
            "2026-12-05T10:00:00",
            "2026-12-05T10:00:00+01:00",
            "2026-12-05T10:00:00.Z",
            "2026-12-05 10:00:00Z",
            "2026-13-05T10:00:00Z",
            "2027-02-29T10:00:00Z",
            "2026-12-05T24:00:00Z",
            "1969-12-31T23:59:59Z",
            "+2026-12-05T10:00:00Z",
            "2026-12-05T10:00:00ZZ",
            "２026-12-05T10:00:00Z",
        ] {
            assert_eq!(time(bad), Err(SamlError::Time), "{bad}");
        }
    }
}
