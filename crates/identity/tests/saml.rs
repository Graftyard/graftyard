//! Instance SAML's verifier (`graftyard_identity::saml`; `design/SHARED.md`, "Instance SAML") against the corpus
//! `tests/samlcorpus/gen.py` signs with `signxml`: an Okta-shaped response, the response signed alone and with its
//! assertion, the eight signature-wrapping classes, comment injection, each refusal, and GHES's login mapping.
//! Every time is fixed: the fixtures were issued at 2026-12-05T10:00:00Z and the tests verify at 10:01:00Z.

use std::collections::BTreeSet;

use graftyard_identity::Login;
use graftyard_identity::saml::{
    Idp, SAML_RESPONSE_MAX, SamlError, SamlIdentity, Sp, certificate_der, fingerprint, replay_hash, subject_digest,
    verify_response,
};
use graftyard_types::Timestamp;
use sha2::Digest as _;

const SP: Sp = Sp { entity_id: "https://graftyard.example", acs: "https://graftyard.example/saml/consume" };
const ISSUER: &str = "http://www.okta.com/exk1graftyardtest";
/// 2026-12-05T10:01:00Z.
const NOW: Timestamp = Timestamp(1_796_464_860_000);
const NAME_ID: &str = "m7ya@m7y.example";

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/saml/{name}", env!("CARGO_MANIFEST_DIR"))).expect(name)
}

fn text(name: &str) -> String {
    String::from_utf8(fixture(name)).expect("utf-8")
}

/// The AuthnRequest ID the edge sent: `_` and the hex SHA-256 of the RelayState.
fn request_id() -> String {
    let h = sha2::Sha256::digest(b"relay-state-for-tests");
    format!("_{}", h.iter().map(|b| format!("{b:02x}")).collect::<String>())
}

fn cert() -> Vec<u8> {
    certificate_der(&text("idp-cert.pem")).expect("the IdP certificate")
}

fn verify(xml: &[u8]) -> Result<SamlIdentity, SamlError> {
    verify_at(xml, NOW)
}

fn verify_at(xml: &[u8], now: Timestamp) -> Result<SamlIdentity, SamlError> {
    let der = cert();
    verify_response(
        xml,
        &SP,
        &Idp { issuer: ISSUER, certificate_der: &der, username_attribute: None },
        &request_id(),
        now,
    )
}

fn edit(name: &str, from: &str, to: &str) -> Vec<u8> {
    let t = text(name);
    assert_eq!(t.matches(from).count(), 1, "{name}: {from}");
    t.replacen(from, to, 1).into_bytes()
}

/// `okta.xml` with its one `ds:Signature` element cut out.
fn unsigned() -> Vec<u8> {
    let t = text("okta.xml");
    let (a, b) = (t.find("<ds:Signature ").expect("start"), t.find("</ds:Signature>").expect("end"));
    format!("{}{}", &t[..a], &t[b + "</ds:Signature>".len()..]).into_bytes()
}

#[test]
fn an_okta_response_verifies_to_its_identity() {
    let id = verify(&fixture("okta.xml")).expect("verifies");
    assert_eq!(
        id,
        SamlIdentity {
            issuer: ISSUER.into(),
            assertion_id: "id27264047362281682069537577".into(),
            name_id: NAME_ID.into(),
            name_id_format: Some("urn:oasis:names:tc:SAML:1.1:nameid-format:emailAddress".into()),
            login: Login::parse("m7ya").expect("login"),
            // 10:05:00.123Z, the bearer's and the Conditions' NotOnOrAfter.
            not_on_or_after: Timestamp(1_796_465_100_123),
            // 18:00:00Z.
            session_not_on_or_after: Some(Timestamp(1_796_493_600_000)),
        }
    );
    // The response signed alone, and both signed, say the same.
    for f in ["response-signed.xml", "both-signed.xml"] {
        let other = verify(&fixture(f)).expect(f);
        assert_eq!(other, SamlIdentity { session_not_on_or_after: other.session_not_on_or_after, ..id.clone() }, "{f}");
    }
    // The replay row's key and the bound subject are the documented hashes.
    let mut h = sha2::Sha256::new();
    h.update(format!("graftyard/saml/{ISSUER}\0id27264047362281682069537577"));
    assert_eq!(replay_hash(ISSUER, &id.assertion_id), <[u8; 32]>::from(h.finalize()));
    let h = sha2::Sha256::digest(format!("urn:oasis:names:tc:SAML:1.1:nameid-format:emailAddress\0{NAME_ID}"));
    assert_eq!(subject_digest(&id), <[u8; 32]>::from(h));
    assert_ne!(replay_hash(ISSUER, "other"), replay_hash(ISSUER, &id.assertion_id));
    // A Destination is checked even when only the assertion is signed, and may be left out then.
    let wrong = edit("okta.xml", "Destination=\"https://graftyard.example/saml/consume\"", "Destination=\"https://x\"");
    assert_eq!(verify(&wrong), Err(SamlError::Destination));
    let none = edit("okta.xml", " Destination=\"https://graftyard.example/saml/consume\"", "");
    assert_eq!(verify(&none).map(|i| i.name_id), Ok(NAME_ID.into()));
    // Okta's whitespace inside SignatureValue is not signed; a Response attribute outside the signature is.
    let resigned = edit(
        "response-signed.xml",
        "ID=\"id2726404736181761939482611\"",
        "ID=\"id2726404736181761939482611\" Consent=\"x\"",
    );
    assert_eq!(verify(&resigned), Err(SamlError::Digest));
    // Within the skew either side of the window.
    assert!(verify_at(&fixture("okta.xml"), Timestamp(1_796_464_500_123 - 60_000)).is_ok());
    assert!(verify_at(&fixture("okta.xml"), Timestamp(1_796_465_100_123 + 59_999)).is_ok());
}

#[test]
fn a_certificate_is_read_from_pem_or_base64_and_named_by_its_fingerprint() {
    let pem = text("idp-cert.pem");
    let der = certificate_der(&pem).expect("PEM");
    let body: String = pem.lines().filter(|l| !l.starts_with("-----")).collect();
    assert_eq!(certificate_der(&body), Ok(der.clone()));
    assert_eq!(fingerprint(&der), text("idp-cert.sha256").trim());
    assert_eq!(certificate_der("not base64!"), Err(SamlError::Certificate));
    assert_eq!(certificate_der("aGVsbG8="), Err(SamlError::Certificate));
    let b64 = |d: &[u8]| base64_encode(d);
    assert_eq!(certificate_der(&b64(&der[..der.len() - 1])), Err(SamlError::Certificate));
    // PEM armour around nothing.
    assert_eq!(certificate_der("-----BEGIN CERTIFICATE-----\n-----END CERTIFICATE-----"), Err(SamlError::Certificate));
}

fn base64_encode(d: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for c in d.chunks(3) {
        let n =
            (u32::from(c[0]) << 16) | (u32::from(*c.get(1).unwrap_or(&0)) << 8) | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            s.push(if i <= c.len() { A[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' });
        }
    }
    s
}

#[test]
fn a_saml_response_is_accepted_only_signed_for_this_sp_in_time() {
    let other = certificate_der(&text("other-cert.pem")).expect("other");
    let idp_other = Idp { issuer: ISSUER, certificate_der: &other, username_attribute: None };
    assert_eq!(
        verify_response(&fixture("okta.xml"), &SP, &idp_other, &request_id(), NOW),
        Err(SamlError::Signature),
        "wrong certificate"
    );
    let der = cert();
    let idp = Idp { issuer: ISSUER, certificate_der: &der, username_attribute: None };
    assert_eq!(
        verify_response(&fixture("okta.xml"), &SP, &idp, "_another_request", NOW),
        Err(SamlError::InResponseTo),
        "a different InResponseTo"
    );
    let sp_other = Sp { entity_id: "https://other.example", acs: SP.acs };
    assert_eq!(verify_response(&fixture("okta.xml"), &sp_other, &idp, &request_id(), NOW), Err(SamlError::Audience));

    let dtd = |name: &str, decl: &str| {
        edit(
            name,
            "<?xml version='1.0' encoding='UTF-8'?>\n",
            &format!("<?xml version='1.0' encoding='UTF-8'?>\n{decl}"),
        )
    };
    let mut huge = fixture("okta.xml");
    huge.resize(SAML_RESPONSE_MAX + 1, b' ');
    let assertion_id = "id27264047362281682069537577";
    let rows: Vec<(&str, Vec<u8>, Timestamp, SamlError)> = vec![
        (
            "NameID edited after signing",
            edit("okta.xml", ">m7ya@m7y.example</saml2:NameID>", ">admin@m7y.example</saml2:NameID>"),
            NOW,
            SamlError::Digest,
        ),
        (
            "NameID edited after signing the Response",
            edit("response-signed.xml", ">m7ya@m7y.example</saml2:NameID>", ">admin@m7y.example</saml2:NameID>"),
            NOW,
            SamlError::Digest,
        ),
        ("wrong Audience", fixture("bad-audience.xml"), NOW, SamlError::Audience),
        ("wrong Recipient", fixture("bad-recipient.xml"), NOW, SamlError::Recipient),
        ("wrong Issuer", fixture("bad-issuer.xml"), NOW, SamlError::Issuer),
        ("wrong Destination on a signed Response", fixture("bad-destination.xml"), NOW, SamlError::Destination),
        ("InResponseTo missing", fixture("no-inresponseto.xml"), NOW, SamlError::InResponseTo),
        // 10:06:01Z: the 10:05:00.123Z NotOnOrAfter is more than the skew behind.
        ("expired", fixture("okta.xml"), Timestamp(1_796_465_161_000), SamlError::Expired),
        // 09:53:59Z: the 09:55:00.123Z NotBefore is more than the skew ahead.
        ("NotBefore ahead of the skew", fixture("okta.xml"), Timestamp(1_796_464_439_000), SamlError::NotYet),
        ("bearer NotOnOrAfter over an hour ahead", fixture("long-bearer.xml"), NOW, SamlError::TooLong),
        ("rsa-sha1 signature", fixture("rsa-sha1.xml"), NOW, SamlError::Algorithm),
        ("sha1 digest", fixture("sha1-digest.xml"), NOW, SamlError::Algorithm),
        ("an extra transform", fixture("extra-transform.xml"), NOW, SamlError::Algorithm),
        ("two References", fixture("two-references.xml"), NOW, SamlError::Reference),
        ("a DTD with an entity", dtd("okta.xml", "<!DOCTYPE r [<!ENTITY e \"m7yb\">]>\n"), NOW, SamlError::Dtd),
        ("an empty DTD", dtd("okta.xml", "<!DOCTYPE saml2p:Response>\n"), NOW, SamlError::Dtd),
        (
            "a processing instruction",
            dtd("okta.xml", "<?xml-stylesheet href=\"x\"?>\n"),
            NOW,
            SamlError::ProcessingInstruction,
        ),
        (
            "a processing instruction in the assertion",
            edit("okta.xml", "<saml2:Subject ", "<?x y?><saml2:Subject "),
            NOW,
            SamlError::ProcessingInstruction,
        ),
        (
            "a duplicate ID",
            edit("okta.xml", "<saml2p:Status ", &format!("<saml2p:Status ID=\"{assertion_id}\" ")),
            NOW,
            SamlError::DuplicateId,
        ),
        ("two Assertions", fixture("xsw3.xml"), NOW, SamlError::Assertions),
        (
            "an EncryptedAssertion",
            edit(
                "okta.xml",
                "</saml2p:Status>",
                "</saml2p:Status><saml2:EncryptedAssertion xmlns:saml2=\"urn:oasis:names:tc:SAML:2.0:assertion\"/>",
            ),
            NOW,
            SamlError::Encrypted,
        ),
        ("no signature", unsigned(), NOW, SamlError::NoSignature),
        ("oversized", huge, NOW, SamlError::TooLarge),
        ("a comment", fixture("comment-signed.xml"), NOW, SamlError::Comment),
        ("not Success", edit("okta.xml", "status:Success", "status:Requester"), NOW, SamlError::Status),
        (
            "not a Response",
            text("okta.xml").replace("saml2p:Response", "saml2p:Request").into_bytes(),
            NOW,
            SamlError::NotResponse,
        ),
        ("not well-formed", edit("okta.xml", "</saml2p:Response>", "</saml2p:Respons>"), NOW, SamlError::Parse),
        ("not UTF-8", [fixture("okta.xml"), vec![0xff]].concat(), NOW, SamlError::Parse),
        (
            "a signature in the Subject",
            edit(
                "okta.xml",
                "<saml2:SubjectConfirmation ",
                "<ds:Signature xmlns:ds=\"http://www.w3.org/2000/09/xmldsig#\"/><saml2:SubjectConfirmation ",
            ),
            NOW,
            SamlError::SignaturePlace,
        ),
    ];
    for (label, xml, now, want) in rows {
        assert_eq!(verify_at(&xml, now), Err(want), "{label}");
    }
}

/// XSW1: the signed Response is moved into the evil Response's Signature.
#[test]
fn xsw1_signed_response_inside_the_signature_is_refused() {
    assert_eq!(verify(&fixture("xsw1.xml")), Err(SamlError::DuplicateId));
}

/// XSW2: the signed Response is moved before the Signature, a detached signature over it.
#[test]
fn xsw2_signed_response_beside_the_signature_is_refused() {
    assert_eq!(verify(&fixture("xsw2.xml")), Err(SamlError::DuplicateId));
    // One Assertion, an unsigned Subject in a ds:Object of the Response's signature.
    assert_eq!(verify(&fixture("xsw2-subject.xml")), Err(SamlError::SignatureShape));
}

/// XSW3: an evil Assertion is inserted before the signed one.
#[test]
fn xsw3_evil_assertion_before_the_signed_one_is_refused() {
    assert_eq!(verify(&fixture("xsw3.xml")), Err(SamlError::Assertions));
}

/// XSW4: the signed Assertion is moved inside an evil Assertion.
#[test]
fn xsw4_signed_assertion_inside_an_evil_one_is_refused() {
    assert_eq!(verify(&fixture("xsw4.xml")), Err(SamlError::Assertions));
}

/// XSW5: the evil Assertion carries the signature; the referenced copy goes after it.
#[test]
fn xsw5_evil_assertion_with_the_signature_is_refused() {
    assert_eq!(verify(&fixture("xsw5.xml")), Err(SamlError::Assertions));
}

/// XSW6: the referenced copy is moved into the evil Assertion's Signature.
#[test]
fn xsw6_signed_copy_inside_the_evil_signature_is_refused() {
    assert_eq!(verify(&fixture("xsw6.xml")), Err(SamlError::Assertions));
}

/// XSW7: an evil Assertion in the Response's Extensions, the signed one in place.
#[test]
fn xsw7_evil_assertion_in_extensions_is_refused_and_a_wrapped_subject_is_never_read() {
    assert_eq!(verify(&fixture("xsw7.xml")), Err(SamlError::Assertions));
    // With one Assertion, an unsigned Subject earlier in the document: valid, and read from the signed Assertion.
    let id = verify(&fixture("xsw7-subject.xml")).expect("the signed assertion verifies");
    assert_eq!((id.name_id.as_str(), id.login.as_str()), (NAME_ID, "m7ya"));
}

/// XSW8: the referenced copy is moved into a ds:Object of the evil Assertion's Signature.
#[test]
fn xsw8_signed_copy_in_an_object_is_refused() {
    assert_eq!(verify(&fixture("xsw8.xml")), Err(SamlError::Assertions));
    assert_eq!(verify(&fixture("xsw8-subject.xml")), Err(SamlError::SignatureShape));
}

/// A comment in the NameID is dropped by exclusive c14n, so the signature verifies with it there, whether the IdP
/// signed it so or an attacker put it in after. It must never shorten the NameID to the text before it.
#[test]
fn a_comment_in_the_name_id_never_truncates_it() {
    // Signed with the comment: the canonical text is `admin-evil@corp.example`, never `admin`.
    let signed = verify(&fixture("comment-signed.xml"));
    assert!(signed.as_ref().is_err() || signed.as_ref().is_ok_and(|i| i.login.as_str() != "admin"), "{signed:?}");
    assert_eq!(signed, Err(SamlError::Comment));
    // Put in after signing: the digest still matches, and `m7` must not be read.
    let after = edit("login-1.xml", ">m7ya</saml2:NameID>", ">m7<!---->ya</saml2:NameID>");
    let r = verify(&after);
    assert!(r.as_ref().is_err() || r.as_ref().is_ok_and(|i| i.login.as_str() != "m7"), "{r:?}");
    assert_eq!(r, Err(SamlError::Comment));
    // An element in the NameID is not one text node either.
    let el = edit("login-1.xml", ">m7ya</saml2:NameID>", ">m7<x/>ya</saml2:NameID>");
    assert!(verify(&el).is_err());
}

#[test]
fn a_saml_identity_maps_to_the_login_ghes_made_from_it() {
    let der = cert();
    let rows: [(usize, Option<&str>, Result<&str, SamlError>); 10] = [
        (1, None, Ok("m7ya")),
        (2, None, Ok("m7ya")),
        (3, None, Ok("m7yb")),
        (4, None, Ok("Mona-Lisa")),
        (5, None, Ok("The-Octocat")),
        (6, Some("uid"), Ok("m7yc")),
        (7, Some("uid"), Ok("m7yw")),
        (8, Some("uid"), Ok("The-Octocat")),
        (9, None, Ok("m7ya")),
        (10, None, Err(SamlError::NoLogin)),
    ];
    for (n, attr, want) in rows {
        let idp = Idp { issuer: ISSUER, certificate_der: &der, username_attribute: attr };
        let got = verify_response(&fixture(&format!("login-{n}.xml")), &SP, &idp, &request_id(), NOW);
        assert_eq!(got.as_ref().map(|i| i.login.as_str()).map_err(|e| *e), want, "login-{n}");
    }
    // Row 10's NameID has no Format: its subject is under the unspecified format.
    let one = verify(&fixture("login-1.xml")).expect("login-1");
    assert_eq!(one.name_id_format.as_deref(), Some("urn:oasis:names:tc:SAML:1.1:nameid-format:unspecified"));
    assert_eq!(subject_digest(&one), subject_digest(&SamlIdentity { name_id_format: None, ..one.clone() }));
}

/// Deterministic mutation of the corpus: byte changes, truncations, splices, inserted tags, comments, entities and
/// attributes, and duplicated attributes. Nothing panics, and anything accepted (a mutant that left every signed
/// byte alone, say one in SignatureValue's whitespace) names the assertion and subject an unmutated fixture names.
#[test]
fn fuzzed_responses_never_panic() {
    let files: Vec<String> = [
        "okta",
        "response-signed",
        "both-signed",
        "xsw1",
        "xsw2",
        "xsw3",
        "xsw4",
        "xsw5",
        "xsw6",
        "xsw7",
        "xsw8",
        "xsw7-subject",
        "comment-signed",
        "two-references",
        "login-5",
        "login-7",
    ]
    .iter()
    .map(|f| format!("{f}.xml"))
    .collect();
    let corpus: Vec<Vec<u8>> = files.iter().map(|f| fixture(f)).collect();
    let signed: BTreeSet<(String, String)> =
        corpus.iter().filter_map(|x| verify(x).ok()).map(|i| (i.assertion_id, i.name_id)).collect();
    assert!(signed.contains(&("id27264047362281682069537577".to_owned(), NAME_ID.to_owned())));
    const TOKENS: &[&str] = &[
        "<!---->",
        "<?x?>",
        "&amp;",
        "&lt;",
        "&#0;",
        "&#x10FFFF;",
        "&e;",
        "<!DOCTYPE x>",
        "]]>",
        "<![CDATA[x]]>",
        "<saml2:Assertion xmlns:saml2=\"urn:oasis:names:tc:SAML:2.0:assertion\" ID=\"z\">",
        "</saml2:Assertion>",
        "<ds:Signature xmlns:ds=\"http://www.w3.org/2000/09/xmldsig#\"/>",
        " ID=\"id27264047362281682069537577\"",
        " xmlns:saml2=\"urn:x\"",
        " xmlns=\"\"",
        "<saml2:NameID>admin</saml2:NameID>",
        "\r\n",
        "\u{feff}",
        "\0",
        ">",
        "<",
        "\"",
        " Format=\"x\"",
    ];
    let mut s: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut next = move |n: usize| {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        (s % n.max(1) as u64) as usize
    };
    for _ in 0..20_000 {
        let mut x = corpus[next(corpus.len())].clone();
        for _ in 0..=next(3) {
            let at = next(x.len() + 1);
            match next(7) {
                0 if !x.is_empty() => {
                    let i = at.min(x.len() - 1);
                    x[i] = next(256) as u8;
                }
                1 => x.truncate(at),
                2 => {
                    let from = &corpus[next(corpus.len())];
                    let a = next(from.len());
                    let b = (a + next(400)).min(from.len());
                    x.splice(at..at, from[a..b].iter().copied());
                }
                3 => {
                    x.splice(at..at, TOKENS[next(TOKENS.len())].bytes());
                }
                4 => {
                    // Repeat an attribute right after itself.
                    let quotes: Vec<usize> = x.windows(2).enumerate().filter(|w| w.1 == b"=\"").map(|w| w.0).collect();
                    if let Some(&eq) = quotes.get(next(quotes.len())) {
                        let start = x[..eq].iter().rposition(|c| *c == b' ').unwrap_or(eq);
                        let end = x[eq + 2..].iter().position(|c| *c == b'"').map_or(x.len(), |p| eq + 3 + p);
                        let attr = x[start..end].to_vec();
                        x.splice(end..end, attr);
                    }
                }
                5 => {
                    let b = (at + next(200)).min(x.len());
                    x.drain(at..b);
                }
                _ => {
                    // Swap two ranges of the same file: moves elements around.
                    let a = next(x.len());
                    let len = next(300).min(x.len() - a);
                    let piece: Vec<u8> = x.drain(a..a + len).collect();
                    let to = next(x.len() + 1);
                    x.splice(to..to, piece);
                }
            }
        }
        if let Ok(id) = verify(&x) {
            assert!(signed.contains(&(id.assertion_id.clone(), id.name_id.clone())), "accepted {id:?}");
        }
    }
}
