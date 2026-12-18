//! OIDC ID tokens at the sign-in callback (`graftyard_identity::oidc::verify_id_token`), for the issuer, client and
//! nonce of `seeds/gen.py`, at its `now`. The first byte picks the issuer's JWKS: the RSA key in `seeds/oidc-jwks.json`,
//! or the input's own first part (`common::parts`), so the JWKS parser is fuzzed too. Nothing panics; under the fixed
//! JWKS an accepted token maps to a valid login. Under a JWKS from the input any signature may verify, so only the
//! login is checked there.
#![no_main]

#[path = "common.rs"]
mod common;

use graftyard_identity::Login;
use graftyard_identity::oidc::{nonce_for, verify_id_token};
use graftyard_types::Timestamp;
use libfuzzer_sys::fuzz_target;

const JWKS: &str = include_str!("../seeds/oidc-jwks.json");
const NOW: Timestamp = Timestamp(1_800_000_000_000);

fuzz_target!(|data: &[u8]| {
    let Some((&mode, rest)) = data.split_first() else { return };
    let (jwks, token) = if mode & 1 == 0 {
        (JWKS.as_bytes(), rest)
    } else {
        let [j, t] = common::parts::<2>(rest);
        (j, t)
    };
    let Ok(token) = std::str::from_utf8(token) else { return };
    let nonce = nonce_for("fuzz-state");
    if let Ok(id) = verify_id_token(token, jwks, "https://idp.example", "graftyard", &nonce, NOW) {
        assert!(Login::parse(&id.username).is_ok(), "{id:?}");
    }
});
