# M7-WP14: BF-86's SAML clause, hosted on graft-m4a against Okta

**Verdict: PASS.** Cases 1 to 9 hold against a real Okta org through graft-m4a's deployed edge. `InstanceAuth` is
back on builtin and the edge is back on its formats from before the row, each read back. 0 wasm traps. graft-m4a
spent **$0.05** against the $0.50 stop; Okta costs $0.

- **When:** 2026-12-07 04:00:08Z to 04:11:34Z, one self-tearing-down chain (`tests/m7/wp14/saml-m4a.sh chain`,
  run as an orb service), from `m7-saml-row` `01596f2c`, which builds site and edge from main `304049d2`. The lead's
  GO of 2026-12-07: stop $0.50, hard end 07:00Z (`END_BY`), not before the site build's `build exit 0`.
- **Plan:** `tests/m7/results/m7-wp14-saml-row-plan.md` (cases, the Okta setup through the API, and the accepted
  deviation: an app-only password sign-on policy).
- **Logs:** `tests/m7/raw/wp14-saml-m4a/` (one log per step, scrubbed; `marks.log`, `results`, `spend.log`).
- **IdP:** `integrator-9129834.okta.com`, app `graftyard-row`, issuer `http://www.okta.com/exk1ao6vmrugP9uVY698`,
  certificate DER SHA-256 `bac494faaf9dde5ed8541922a2672d19bafcbc4b92a7ad7fd6f223eea1b6f047`.

## Steps

| Step | Time (Z) | Exit | What it read |
| --- | --- | --- | --- |
| state | 04:00:11 | 0 | Sites `4acec6ac` / `65c77ad2` / `7f809ced`, edge `9e0ce7d4` with 59 formats (none of the row's four), `InstanceAuth` `{"type":"builtin"}` saved |
| site | 04:00:32 to 04:02:12 | 0 | Site day from `304049d2` (test-faults), the live shard image `sha256:7efb8455…` and every live flag, binding and the insights consumer kept, nothing added; sites now `6c114d70` / `c98de7aa` / `945f97b9`; site a's flags read back equal to the row's before |
| edge | 04:02:13 to 04:07:02 | 0 | `readers.py`: 17.7, 18.24, 20.10 and 16.5 each read by all three sites (reader `0fa1da416`); edge `93700926` with 63 formats; `edgever` 0 |
| lf10 | 04:07:09 to 04:07:42 | 0 | F326, below |
| seed | 04:07:50 to 04:08:06 | 0 | `alice` = 7870001, a web password, no SAML link |
| drive | 04:08:11 to 04:09:04 | 0 | Cases 1 to 8, Playwright 8 passed (51.8 s) |
| restore-auth | 04:09:11 to 04:09:15 | 0 | Case 9, below |
| validate | 04:09:24 | 0 | `validate.py`: 3 REST replies (lf10's `pulls/{n}/commits`, cases 3 and 4's `GET /user`), 0 failed |
| edge-back | 04:09:33 to 04:10:20 | 0 | Edge `23fcaede` with the 59 formats from before; every plain binding equal to the row's before; `edgever` 0 |
| teardown | 04:10:23 to 04:10:57 | 0 | 3 shard containers torn down (net 65671), sweep: none running |
| traps | 04:11:04 to 04:11:17 | 0 | 0 traps on the edge and the three sites from 04:00:08Z to 04:11:04Z |
| cost | 04:11:26 | 0 | graft-m4a $0.05 since 04:00:08Z |

## Cases

| # | Case | Result |
| --- | --- | --- |
| 1 | Config | PUT `type: saml` 204; GET 200 `saml`, `certificate_sha256` `bac494fa…6f047`, equal to the DER SHA-256 of Okta's metadata certificate; no certificate in the GET. **Pass** |
| 2 | Metadata | `GET /saml/metadata` 200, entity `https://graft-m4a-edge.<sub>.workers.dev` and ACS `…/saml/consume`, as Okta's app is configured. **Pass** |
| 3 | JIT | `/users/samlrow1` 404 before; Okta's widget sign-in; consume 200 with a session cookie; the browser lands on the edge's `/`; `GET /user` 200 `samlrow1`; `/users/samlrow1` 200, id 9109504. The `SameSite=None` relay cookie rode Okta's form POST. **Pass** |
| 4 | Imported user | Okta user `alice@example.com` signs in to the seeded `alice`: `GET /user` 200, id 7870001, the seeded id. **Pass** |
| 5 | Replay | Case 3's response and cookie posted again: 401 "this SAML assertion was already used", no session cookie. **Pass** |
| 6 | Second subject | `samlrow2@example.com`, whose `username` is `samlrow1`: 403 "Another user already owns the account.", no session; `GET /user` 401. **Pass** |
| 7 | Unsolicited | Okta's embed link (IdP-initiated): the response has `RelayState` but no `InResponseTo`, and no relay cookie; the edge answers 302 to Okta's SSO URL with a new `AuthnRequest`, no session. Okta then answered that request from its session (one more POST, 200), so the browser ended signed in as alice by an SP-initiated sign-in, as GHES does. **Pass** |
| 8 | Session bound | Okta sends no `SessionNotOnOrAfter`, so the pass written before the row applies: no `SessionUntil` row (read: `null`) and the cookie's Max-Age 1,209,600 s (14.00 d). **Pass** |
| 9 | Restore | PUT `{"type":"builtin"}` 204; GET `{"type":"builtin"}`, equal to the saved `auth.before`; alice's password sign-in (`POST /_t/ui/login/session`) 200. **Pass** |

Read back independently after the chain (04:2xZ): `GET instance-auth` `{"type":"builtin"}`; edge `23fcaede`,
`FORMATS_ENABLED` equal to `formats.before` (59); sites `6c114d70` / `c98de7aa` / `945f97b9`, forward on main as the
lead decided on 2026-12-05.

## F326: the hosted read of `pulls/{n}/commits`

`tests/m7/wp14/lf10.mjs` made a private `m3org/saml-f326-040709`, pushed a branch with two commits (the second with a
`Graftyard-Session:` trailer) and opened pull request #1. m3-admin's `GET /repos/m3org/saml-f326-040709/pulls/1/commits`
answered 200 with both commits oldest first, their SHAs equal to the branch's, and the trailer read back; an anonymous
read answered 404; the reply validates against `ghes-3.22.json`. The repository was deleted (204).

**How it differs from fork-mode `lf10`** (`tests/am3/hosted/fork.mjs`, the lead's ruling, 2026-12-07): fork-mode
`lf10` reads the route as m3-reader (read access to the private base only) on a fork-mode a3 task's draft, then
follows the trailer's session URL and checks that the page reads the log from the private workspace fork. This read
covers the route itself, as F326 asks, on a pull request it makes; it does not run an agents task, use m3-reader, or
follow a session URL.

## F325 (5): what Okta sends

From case 3's captured response (`~/.graft-m4a/saml/f325.json`, no NameIDs or signatures kept) and the three
preflight responses (`tests/m7/results/m7-wp14-saml-row-plan.md`, "Setup"):

| Guess | Okta | Within it |
| --- | --- | --- |
| `SAML_RESPONSE_MAX` 256 KB | 7,817 bytes (10,424 in base64); preflight 7,815 to 7,821 | yes, 33 times under |
| `SAML_ASSERTION_MAX_S` 1 h | bearer and `Conditions` `NotOnOrAfter` 300 s after `IssueInstant`; `NotBefore` 300 s before it | yes |
| 60 s skew | 12 s from the assertion's `IssueInstant` to the consume's `Date` header; that includes the browser's redirect and POST, so the clock skew itself is at most that | yes |
| `SessionNotOnOrAfter` | absent | the session is the 14-day cookie |

Shape: NameID format `unspecified`; the response and the assertion both signed, RSA-SHA256 with SHA-256 digests; no
`ds:Object`; `InclusiveNamespaces` present with prefix list `xs` (not `#default`). Neither of the two known gaps the
verifier refuses appeared.

## Cost

graft-m4a **$0.05** from 04:00:08Z (`tests/fanout/acctcost.py`, prefix `graft-m4a`), against the $0.50 stop. Okta
$0 (Integrator Free). The plan expected under $0.15.

## Okta state left

The org keeps the app, the group, the three users and the "graftyard-row password" policy; it deactivates after 90
days without a sign-in. Passwords stay in `~/.graft-m4a/okta-row.json` (0600). `tests/m7/wp14/okta.py` rebuilds or
reuses each object.
