//! Arbitrary bytes as a decoded `SAMLResponse`, under the corpus's IdP certificate, the SP, the AuthnRequest ID, and
//! the `now` of `crates/identity/tests/saml.rs`: `verify_response` never panics, and anything it accepts names the
//! IdP's issuer and a non-empty NameID. Seed it with `../tests/saml`, whose signed fixtures reach the deep checks.
#![no_main]

use graftyard_identity::saml::{Idp, Sp, certificate_der, verify_response};
use graftyard_types::Timestamp;
use libfuzzer_sys::fuzz_target;

const SP: Sp = Sp { entity_id: "https://graftyard.example", acs: "https://graftyard.example/saml/consume" };
const ISSUER: &str = "http://www.okta.com/exk1graftyardtest";
/// `_` and the hex SHA-256 of `relay-state-for-tests`, as `tests/samlcorpus/gen.py` writes InResponseTo.
const REQUEST: &str = "_4416557c28eaf566ade630e9d3d8f6e70ae0ccbe5f5f8364e6cde9f9888b7696";

fuzz_target!(|data: &[u8]| {
    let der = certificate_der(include_str!("../../tests/saml/idp-cert.pem")).expect("the corpus certificate");
    let idp = Idp { issuer: ISSUER, certificate_der: &der, username_attribute: Some("uid") };
    if let Ok(id) = verify_response(data, &SP, &idp, REQUEST, Timestamp(1_796_464_860_000)) {
        assert_eq!(id.issuer, ISSUER);
        assert!(!id.name_id.is_empty());
    }
});
