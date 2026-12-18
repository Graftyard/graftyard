//! WebAuthn registrations and assertions (`graftyard_identity::webauthn`) as a browser posts them, under a fixed
//! challenge, origin, RP id and, for assertions, the P-256 key of `seeds/gen.py`. The first byte picks a registration
//! (attestation object, clientDataJSON) or an assertion (authenticatorData, clientDataJSON, DER signature), each part
//! length-prefixed (`common::parts`). Nothing panics; a registration that passes holds a P-256 point and a credential
//! id of 1 to 1023 bytes; an assertion that passes carries this RP id's hash, the user-present flag, and the
//! assertion type and challenge in its client data.
#![no_main]

#[path = "common.rs"]
mod common;

use graftyard_identity::webauthn::{Expect, assert, b64url, register};
use libfuzzer_sys::fuzz_target;
use p256::ecdsa::{SigningKey, VerifyingKey};
use sha2::{Digest, Sha256};

const E: Expect<'static> =
    Expect { challenge: b"fuzz-challenge", origin: "https://graftyard.example", rp_id: "graftyard.example" };

fuzz_target!(|data: &[u8]| {
    let Some((&mode, rest)) = data.split_first() else { return };
    if mode & 1 == 0 {
        let [att, cd] = common::parts::<2>(rest);
        if let Ok(r) = register(att, cd, &E) {
            assert!((1..=1023).contains(&r.credential.len()));
            assert_eq!(r.public.len(), 65);
            assert!(VerifyingKey::from_sec1_bytes(&r.public).is_ok());
        }
    } else {
        let key = SigningKey::from_bytes(&[7u8; 32].into()).expect("a scalar");
        let public = key.verifying_key().to_encoded_point(false);
        let [auth, cd, sig] = common::parts::<3>(rest);
        if assert(public.as_bytes(), auth, cd, sig, &E).is_ok() {
            assert_eq!(&auth[..32], &Sha256::digest(E.rp_id.as_bytes())[..]);
            assert_ne!(auth[32] & 1, 0, "user present");
            let v: serde_json::Value = serde_json::from_slice(cd).expect("client data checked");
            assert_eq!(v["type"], "webauthn.get");
            assert_eq!(v["challenge"].as_str(), Some(b64url(E.challenge).as_str()));
        }
    }
});
