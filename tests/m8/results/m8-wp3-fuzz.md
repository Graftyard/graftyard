# M8-WP3: the fuzzers in `crates/identity/fuzz`

LR-3 asks for "the fuzzers for 24 hours each" (`build/BUILD-PLAN.md`, M8-WP3). The directory holds one target, `saml_response`, which feeds arbitrary bytes to `graftyard_identity::saml::verify_response` as a decoded `SAMLResponse` under the corpus's IdP certificate, and asserts that nothing panics and that an accepted response names the IdP's issuer and a non-empty NameID. Before this run it had been built but never run.

**Result: no crash, panic, timeout, out-of-memory or assertion failure in about 7.1 hours and about 126 million executions.** The run is short of the 24 hours LR-3 asks, and five more parsers that take outside bytes have no target at all (`decisions/OPEN-QUESTIONS.md`, F375).

## How it ran

At $0 in an orb (4 vCPU, 15 GB), from main `d84e817f0` with M8-WP3's commits, on nightly `rustc 1.102.0-nightly (781473635 2026-12-17)` and `cargo-fuzz 0.13.2`. Seeds: the 41 files of `crates/identity/tests/saml` (signed fixtures that reach the deep checks, and the c14n vectors). From `crates/identity/fuzz`:

```
nice -n 19 cargo +nightly fuzz run saml_response /tmp/fz/corpus ../tests/saml -- \
  -jobs=2 -workers=2 -max_total_time=86400 -artifact_prefix=/tmp/fz/artifacts/
```

Two libFuzzer workers shared one corpus. Run 1 ended when the orb's executor restarted, run 2 resumed from run 1's corpus, and run 2 was stopped to free the orb for the edge's beds.

| Run | Span (UTC, 2026-12-18) | Executions (worker 0 + worker 1) | Speed per worker | Coverage (edges) | Features | Corpus | Peak RSS | Findings |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | 07:01 to about 10:43 (3 h 42 m) | 34.6 M + 35.1 M | about 2,600 exec/s | 2,942 at seeds, 4,521 at end | 16,544 | about 3,500 units, 5.6 MB | 582 MB | none |
| 2 | 10:44 to 14:08 (3 h 24 m) | 28.6 M + 27.7 M | about 2,350 exec/s | 4,521 at start, 4,533 at end | 16,746 | 3,839 units, 4.2 MB | 697 MB | none |

Coverage rose from 2,942 to 4,521 edges in run 1's first hours and then held flat: run 2 added 12 edges in 3 h 24 m more, so the target's reachable code in `verify_response` looks saturated for this harness. The artifact directory stayed empty in both runs, and neither log holds `deadly signal`, `panicked`, `ERROR` or a timeout report.

## What it does not cover

- **24 hours.** The two runs add up to about 7.1 hours of one target, against LR-3's 24. A 24-hour run fits in one orb at $0 when nothing else shares it; it needs an orb that stays up that long.
- **Five more parsers.** LDAP replies (`ldap::take_message`), WebAuthn registrations and assertions (`webauthn::register`, `webauthn::assert`), `ghs_` tokens (`stateless::parse`), armored GPG keys (`gpg::parse`) and OIDC ID tokens (`oidc::verify_id_token`) each take bytes from outside the install and have no target (F375, `design/threat-model.md`).
- **The edge.** The target runs the native crate. The edge links the same code into wasm, where a panic is a trap and a 500, so a finding here would hold there too, but the wasm build itself is not fuzzed.

The stable stand-in that CI runs on every change stays `fuzzed_responses_never_panic` in `crates/identity/tests/saml.rs`.
