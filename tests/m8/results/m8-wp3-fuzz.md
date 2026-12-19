# M8-WP3: the fuzzers in `crates/identity/fuzz`

LR-3 asks for "the fuzzers for 24 hours each" (`build/BUILD-PLAN.md`, M8-WP3). The directory holds six targets, one for each parser in `graftyard_identity` that takes bytes from outside the install (F375): SAML responses, LDAP replies, WebAuthn registrations and assertions, `ghs_` installation tokens, armored GPG keys and OIDC ID tokens. Each asserts that nothing panics and that what the parser accepts holds the property the edge relies on (each target's header states it).

**Result: every target ran 24 hours, about 5.8 billion executions in all, with no crash, panic, timeout, out-of-memory or assertion failure.** Every artifact directory is empty, and no log holds `deadly signal`, `panicked`, `ERROR: libFuzzer`, a timeout or a leak report. F375 is closed.

## How it ran

At $0 in one orb (4 vCPU, 15 GB), from main `e65e3ed78` (the targets' commit), on nightly `rustc 1.102.0-nightly (781473635 2026-12-17)` and `cargo-fuzz 0.13.2`, release builds with libFuzzer's defaults. `crates/identity/fuzz/run24.sh` ran all six at once as the orb service `fuzz-lr3`, one worker each at nice 19 beside the edge's beds, in one-hour slices that resume from each target's corpus, from 2026-12-18 14:43:50 UTC to 2026-12-19 14:44:44 UTC. Seeds: `crates/identity/tests/saml` for `saml_response`, and `crates/identity/fuzz/seeds/<target>` (written by `seeds/gen.py`) for the rest. Every slice ran its whole hour and exited 0; none was cut short.

| Target | Hours | Executions | Coverage (edges) at hour 1, 12, 24 | Features at hour 1, 24 | Last edge gained | Corpus | Peak RSS | Findings |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `saml_response` | 24.0 | 151 M | 4,533, 4,540, 4,548 | 16,763, 16,996 | hour 22 | 3,804 units | 796 MB | none |
| `ldap_reply` | 24.0 | 686 M | 624, 640, 642 | 2,005, 2,146 | hour 19 | 337 units | 577 MB | none |
| `webauthn` | 24.0 | 42 M | 1,933, 2,106, 2,117 | 5,178, 7,017 | hour 24 | 1,412 units | 514 MB | none |
| `ghs_token` | 24.0 | 3,453 M | 2,880, 2,947, 2,997 | 7,609, 8,231 | hour 23 | 2,137 units | 689 MB | none |
| `gpg_key` | 24.0 | 795 M | 1,080, 1,123, 1,123 | 4,611, 5,182 | hour 9 | 867 units | 542 MB | none |
| `oidc_id_token` | 24.0 | 674 M | 2,567, 2,996, 3,031 | 5,630, 7,797 | hour 24 | 1,575 units | 651 MB | none |

## The coverage plateau

- **Flat:** `gpg_key` gained no edge after hour 9, `ldap_reply` two edges after hour 6, and `saml_response` 15 edges in 24 hours on top of its earlier 7.1-hour run. Their reachable code looks saturated for these harnesses.
- **Still creeping:** `ghs_token`, `oidc_id_token` and `webauthn` gained 1 to 4 edges an hour at the end. Each sits behind a signature check the fuzzer cannot forge (Ed25519, RSA, P-256), so the new edges are in the parsing before it; a longer run would add a few more parsing paths, not reach accepted inputs.
- **Slow targets:** `webauthn` ran about 500 executions a second and `saml_response` about 1,800, against 6,000 to 45,000 for the others, because every input runs a signature verification or an XML canonicalization.

## What it does not cover

- **Inputs past the signatures.** A fuzzer cannot forge a valid signature, so the property checks on accepted inputs ran only on the seeds' signed fixtures and their mutations that still verify. The native tests cover accepted inputs (`crates/identity/tests/saml.rs`, `wp3.rs`, `ldap.rs`).
- **The edge.** The targets run the native crate. The edge links the same code into wasm, where a panic is a trap and a 500, so a finding here would hold there too, but the wasm build itself is not fuzzed.

The stable stand-in CI runs on every change stays `fuzzed_responses_never_panic` in `crates/identity/tests/saml.rs`.
