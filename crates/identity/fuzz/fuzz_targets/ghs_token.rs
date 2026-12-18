//! `ghs_` installation tokens (`graftyard_identity::stateless`) as a client sends them: `parse`, the edge's offline
//! check, then `verify` against the Ed25519 key of `seeds/gen.py` (seed `[5; 32]`, kid 3) at the seeds' `now`. Nothing
//! panics; a parsed token names the App its prefix names, and a verified one is live at `now`, no longer-lived than
//! its App allows, and not issued past the clock skew.
#![no_main]

use std::time::Duration;

use graftyard_identity::stateless::{CLOCK_SKEW, SigningSecret, max_lifetime, parse};
use graftyard_types::Timestamp;
use libfuzzer_sys::fuzz_target;

const NOW: Timestamp = Timestamp(1_800_000_000_000);

fn ms(d: Duration) -> u64 {
    d.as_millis() as u64
}

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else { return };
    let Ok(t) = parse(text) else { return };
    let prefix: i64 = text["ghs_".len()..].split('_').next().and_then(|a| a.parse().ok()).expect("parse checked it");
    let key = SigningSecret([5; 32]).public();
    if let Ok(c) = t.verify(&key, NOW) {
        assert_eq!(c.app.0.0, prefix);
        assert!(c.exp > NOW);
        assert!(c.iat.0 <= NOW.0 + ms(CLOCK_SKEW));
        assert!(c.exp.0.saturating_sub(c.iat.0) <= ms(max_lifetime(c.app)));
    }
});
