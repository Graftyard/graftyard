# M7-WP14: BF-86's SAML clause, hosted row plan (for the lead's review)

Status: **ran 2026-12-07 04:00Z to 04:11Z on graft-m4a, PASS, $0.05** (`tests/m7/results/m7-wp14-saml-row.md`). The plan as it stood before the row follows. It needs Ben's approval for a new outside account (an Okta Integrator Free Plan
org) and the lead's GO for the install day. Instance SAML is on main (`fbcd2b76`): `tests/samlbed/run.sh` 20 of 20 in
local workerd, plant460 8 of 8 (`build/BUILD-PLAN.md`, M7-WP14; `design/SHARED.md`, "Instance SAML";
`decisions/DECISIONS.md`, "`saml-verifier`").

## What the row proves

BF-86's SAML clause, read as instance SAML on an install (F325's ruling (1)): a real IdP's signed response signs a person
in through the deployed edge, as GHES 3.22's instance SAML does. The local bed already covers the refusals with our own
test IdP; the row's new evidence is that **a response Okta itself signs** verifies under our verifier on Cloudflare,
and it settles F325 (5)'s guesses (`SAML_SKEW_S` 60 s, `SAML_ASSERTION_MAX_S` 1 h, `SAML_RESPONSE_MAX` 256 KB) against
what Okta sends.

## The outside account (needs Ben)

- **Okta Integrator Free Plan org** (developer.okta.com/signup, the "Okta Workforce Identity" tile). Okta's
  Developer Edition was retired on 2025-05-22; the Integrator Free Plan replaced it [doc:
  https://support.okta.com/help/s/article/introducing-integrator-free-orgs].
- **Cost: $0.** Free, does not expire, 10 active users, no card [doc:
  https://developer.okta.com/docs/reference/org-defaults]. Custom SAML 2.0 app integrations, attribute statements and
  SHA-256 signing are included [doc: https://developer.okta.com/docs/guides/create-an-app-integration/saml2/main/].
- **Who signs up:** Ben, with a **unique business email** (Okta refuses reused and some consumer addresses). The org
  deactivates after 90 days with no sign-in, which is fine for one row.
- **What it holds:** one custom SAML app ("graftyard-row"), three test users (`samlrow1`, `samlrow2`, and `alice`'s
  stand-in, below), each with a password; one admin (Ben). No production identity, no SCIM (BF-86's SCIM clause is
  separate and not in this row).
- **What we keep from it:** the IdP's SSO URL, entity ID, and signing certificate (public), in the results doc. The
  users' passwords go to `~/.graft-<install>/okta-row.json` (0600) on the orb, never printed.
- **Failure domain:** the IdP is called only by the browser, never by the edge (`design/SHARED.md`, "Instance SAML"), so
  Okta adds no failure class to the install; an Okta outage stops only new SAML sign-ins, and the bootstrap link still
  signs a site admin in.

## Which install

**graft-m4a**, on its own site and edge day. graft-m2b is reserved for WP12's F229 run 3 and then F324's site and edge day, by
the lead's schedule. SAML touches no site code, but its members must read four new formats:
- the edge from main (`fbcd2b76` or later), with every live variable kept, plus `FORMATS_ENABLED` adding Tokens 0x11.7,
  Authz 0x12.24, Identity 0x14.10 and Names 0x10.5 (written `17.7,18.24,20.10,16.5`) beside the live list, as BF-82
  did on graft-m7s (F124);
- the sites keep their versions **only if** they were built from a commit whose members read those four formats (the
  SAML merge, `fbcd2b76`, or later). graft-m4a's sites are `4acec6ac` / `65c77ad2` / `7f809ced`, the BF-86 deployment
  row's site-back from main `a29b3c48` (2026-12-05, `tests/am1/results/install-m4a.md`, "Site-day log"), which predates
  them, so **the row needs a site day too**: the three sites from main with every live variable, binding, `--insights`
  and the live shard image kept, then the edge. A member that does not read a format refuses the command
  `Unsupported`, so skipping the site day would fail case 3, not corrupt anything.
- Revert: the edge back to its handover formats (`FORMATS_ENABLED` as before the row), every plain binding read back
  equal. **The sites stay forward on main after the row: accepted by the lead, 2026-12-05 (T-01a17bda).** Once a chain
  holds an entry of a format the earlier release does not read (the row's `Identity` 0x14.10 `SamlSignIn`, `Tokens`
  0x11.7 code rows, `Names` 0x10.5 claims, `Authz` 0x12.24 `SamlWith`), a member rolled back to `a29b3c48`'s build
  could not replay it and would stop following that chain (`design/DESIGN.md`, Shape, `cannot_follow`). Main reads
  every earlier format, so leaving the sites forward is safe; this is recorded in `install-m4a.md`'s log.

The instance's sign-in switches to SAML for the row (`PUT /api/graftyard/v1/admin/instance-auth`), which changes how
everyone on graft-m4a signs in. The row saves the current `InstanceAuth`, and its last step puts it back and reads it
back. PATs and the bootstrap link keep working throughout.

## Setup (Okta side, through the API, done 2026-12-07)

Done by `tests/m7/wp14/okta.py` with the project secret `OKTA_API_TOKEN` on `integrator-9129834.okta.com`, the org
Ben signed up for (`FRAME.md`, "Operator decision, 2026-12-06, BF-62's full row, G12, F309's time, Okta and F329"),
instead of by hand. It is idempotent: every object is found by name and reused.

1. Users `samlrow1`, `samlrow2` and `alice` (logins `<name>@example.com`), active, with no activation email; their
   passwords are in `~/.graft-m4a/okta-row.json` (0600). The `username` attribute is `user.nickName`, which is the
   name except for samlrow2, whose is `samlrow1` (case 6). The three are in group `graftyard-row`.
2. SAML 2.0 app `graftyard-row` (`0oa1ao6vmrv3b35X5698`): ACS `https://<m4a host>/saml/consume`, audience
   `https://<m4a host>`, NameID `Unspecified` as the username prefix, response and assertion signed RSA-SHA256,
   attribute `username`. The group is assigned.
3. IdP metadata: issuer `http://www.okta.com/exk1ao6vmrugP9uVY698`, SSO
   `https://integrator-9129834.okta.com/app/integrator-9129834_graftyardrow_1/exk1ao6vmrugP9uVY698/sso/saml`,
   certificate DER SHA-256 `bac494faaf9dde5ed8541922a2672d19bafcbc4b92a7ad7fd6f223eea1b6f047`.

**Deviation (accepted by the lead, 2026-12-07):** the app has its own sign-on policy, "graftyard-row password", one
factor, the password, applied to this app only. The org's default app policy, "Any two factors", requires a
phishing-resistant, device-bound factor that a test user cannot have. Authenticator enrollment stays the org's
default (password required, the rest optional), because Okta refuses a policy that allows the password alone.

**Preflight ($0, nothing sent to graft-m4a):** `tests/m7/wp14/preflight.mjs` signed each user in once through Okta's
own widget with an `AuthnRequest` shaped as the edge's; each went from the password straight to the POST with no
enrollment, MFA or password-change prompt. `graftyard_identity::saml::verify_response` (a scratch test, not kept)
accepted all three responses: samlrow1 to `samlrow1`, samlrow2 to `samlrow1`, alice to `alice`. Each is about 7.8 KB
with six `ds:Signature` elements, `InclusiveNamespaces` and no `ds:Object`, an assertion life of about 5 minutes and
**no `SessionNotOnOrAfter`**.

## Cases (Playwright in Chromium, as `tests/m7/wp10/bf82.spec.mjs`)

Driver: `tests/m7/wp14/saml.spec.mjs` and a seed through `/_bed/identity` (the edge with `--test-faults`, as BF-82),
plus the admin PUT as the install's site admin. Each case checks the browser's final page and `GET /api/v3/user` with
the session cookie.

| # | Case | Pass |
| --- | --- | --- |
| 1 | Config: the site admin PUTs `type: saml` with Okta's SSO URL, issuer and certificate | 204; `GET` answers `saml` and the certificate's SHA-256 fingerprint as Okta's metadata shows it |
| 2 | Metadata: `GET /saml/metadata` | 200, entity ID and ACS as configured in Okta |
| 3 | JIT: `samlrow1` (no account) opens `/sso`, signs in at Okta with its password | lands signed in on the host; `/user` answers `samlrow1`; an `Identity` chain and `ClaimLogin` exist |
| 4 | Imported user: `alice` seeded with a password and no SAML link, Okta user `alice` signs in | `/user` answers the seeded `alice` (same account id) |
| 5 | Replay: the browser's captured SAMLResponse POSTed again with its cookie | 401 "already used", no session |
| 6 | Second subject: Okta user `samlrow2` whose `username` attribute is set to `samlrow1` | 403 "Another user already owns the account." |
| 7 | Unsolicited: Okta's "launch app" tile (IdP-initiated) | a new AuthnRequest (302 to Okta), not a session (IdP-initiated is out of scope) |
| 8 | Session bound: the assertion's `SessionNotOnOrAfter` as Okta sets it | the session cookie's life is min(14 d, it), read from `SessionUntil`. Okta's preflight responses carry no `SessionNotOnOrAfter`, so the pass is **no `SessionUntil` row for the session and a cookie Max-Age of at most 14 d** (the lead's ruling, 2026-12-07, written before the row) |
| 9 | Restore: the saved `InstanceAuth` PUT back | `GET` answers it; a password sign-in works again |

Recorded for F325 (5): Okta's assertion lifetime, `SessionNotOnOrAfter`, response size and clock skew, from the
captured responses (signatures and NameIDs only, no passwords).

## Pass and fail

Pass: cases 1 to 9 as above, 0 wasm traps in Workers Logs, the edge back on its formats from before the row and `InstanceAuth`
restored, each read back; the sites stay on main.
Fail: any case answers otherwise, a session from a replayed or unsolicited response, or the restore fails. Okta-side
setup mistakes make the run void, not failed.

## Cost

- **Okta: $0** (Integrator Free Plan).
- **graft-m4a: under $0.15 expected** (a site day and an edge deploy, a few dozen requests, three `Identity` chains, a handful of
  `Tokens` and `Names` writes; the BF-86 deployment row, a site day, an edge day and both back on graft-m4a, cost $0.07).
- **Stop: $0.50** on graft-m4a, read with `tests/fanout/acctcost.py` at start, after the cases and after the revert.
- Orb time: about 1.5 hours, mostly the site build, Okta setup and the deploys.

## What I need

1. **Ben:** approve the new outside account and sign up for the Okta Integrator Free Plan org with a business email,
   then add me (or share the admin session in the orb's browser) to create the app. The org's admin credentials stay
   with Ben.
2. **The lead:** a GO for a graft-m4a site and edge day at a $0.50 stop, and confirmation that switching graft-m4a's sign-in to
   SAML for about 30 minutes collides with no other thread's row.

## Known gaps carried into the row

The verifier refuses a `ds:Object` element in a `Signature` and an `InclusiveNamespaces` `#default` prefix; each flips
only when a real IdP response carries it (the lead's ruling, 2026-12-05). Okta's responses are expected to carry neither;
if one does, the row records it and stops for a ruling. `crates/identity/fuzz` was built and **not run** (no nightly);
`fuzzed_responses_never_panic`'s 20,000 mutations on stable are what ran.
