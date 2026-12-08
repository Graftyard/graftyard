# M7-WP14: BF-86's SCIM clause, hosted row plan (for the lead's GO)

Status: **plan only, nothing run.** SCIM is on main (`3f4acc6f`, merged from `m7-scim` `e8fb1ae5`):
`tests/scimbed/run.sh` 33 of 33 in local workerd, plant468 9 of 9 (`design/SHARED.md`, "SCIM";
`decisions/DECISIONS.md`, "`scim`"; F335). The SAML half of BF-86 passed hosted on graft-m4a against the same Okta
org on 2026-12-07 for $0.05 (`tests/m7/results/m7-wp14-saml-row.md`). This row does not wait on the LDAP directory
decision, and it makes no Okta LDAP call.

## What the row proves

BF-86's SCIM clause: "SSO and SCIM create and remove the managed user". Okta's own provisioning engine, not our replay
of its calls, creates, deactivates, reactivates and updates a user through the deployed edge's
`/api/v3/scim/v2/enterprises/{e}/Users`, and that user signs in by Okta SAML with SCIM on (no JIT). The local bed already
covers the refusals; the new evidence is that **the requests Okta itself sends** (its filter, `POST`, `PATCH` and `PUT`
shapes and its paging) are answered as Okta expects on Cloudflare.

## Install and code

- **graft-m4a**, free now. Its sites are forward on main from the SAML row; its edge is back on its 59 formats.
- **Site day** from main at the head when the GO comes (`3f4acc6f` or later), test-faults, every live flag, binding,
  the insights consumer and the live shard image kept, nothing added, as the SAML row's `site` step did. The members
  must read Authz 0x12.26 and Identity 0x14.9 (`rest:enterprise-admin`, which SCIM's 403 checks use). No site-back: the
  sites stay forward on main (the lead's ruling of 2026-12-05).
- **Edge day** from the same tree: the live `FORMATS_ENABLED` plus `17.7,18.24,20.10,16.5` (SAML's four) and
  `18.26,20.9`, after `readers.py` confirms all three sites read each. The formats before are kept and put back at
  the end.

## Okta setup, through the management API (`okta.py`'s pattern, idempotent, nothing printed but names and ids)

A new `tests/m7/wp14/okta_scim.py <edge host> <out json>`:
1. Users `scimrow1` and `scimrow2` (`<name>@example.com`, ACTIVE, generated passwords, no email), plus the group
   `graftyard-scim`. With `samlrow1`, `samlrow2` and `alice` already there, that is 5 of the org's 10 users.
2. A second SAML app `graftyard-scim`, the same settings as `graftyard-row` (ACS and audience on the edge's host,
   NameID the username prefix, response and assertion signed RSA-SHA256, `username` = `user.nickName`) and the same
   password-only sign-on policy.
3. Provisioning on that app: SCIM 2.0, base URL `https://<edge host>/api/v3/scim/v2/enterprises/<install login>` (GHES's REST
   prefix; without `/api/v3` the edge answers 404), unique
   identifier `userName`, header auth with the site admin's `scim:enterprise` PAT; To App: create users, update user
   attributes, deactivate users.

**Open point, said plainly:** whether Okta's public API can turn on SCIM provisioning for a custom SAML app is
[unverified]; Okta documents provisioning set-up in the admin console. If the API refuses, **Ben does step 3 by hand in
the admin console (about 10 minutes)**, as the SAML plan allowed. The chain then waits for a marker file before the
drive. Steps 1 and 2 are API calls on the org Ben already approved for BF-86.

## Cases (one self-tearing-down chain, `tests/m7/wp14/scim-m4a.sh chain`, in `saml-m4a.sh`'s shape)

| # | Case | Pass |
| --- | --- | --- |
| S1 | `InstanceAuth` set to `SamlWith` on `graftyard-scim`; a site admin's PAT named `scim:enterprise`; `PUT /api/graftyard/v1/admin/scim` on | 204s; `GET .../Users` is an empty `ListResponse` |
| S2 | Okta's "Test API credentials" | Okta reports success (its `GET /Users?filter=...&count=1`) |
| S3 | `scimrow1` assigned to the app (API) | Within 2 minutes Okta's push creates it: `GET /Users?filter=userName eq "scimrow1"` lists it `active: true`; `/users/scimrow1` exists |
| S4 | `scimrow1` signs in through Okta (Playwright, as the SAML row) | Session; `GET /user` answers `scimrow1` |
| S5 | `scimrow2`, not assigned, signs in | Refused 403; `/users/scimrow2` is 404 (no JIT with SCIM on) |
| S6 | `scimrow1`'s family name changed in Okta | Okta's `PATCH`/`PUT` lands: `GET /Users/{id}` shows the new name |
| S7 | `scimrow1` unassigned (API) | Okta sends `active: false`; a PAT `scimrow1` made in S4 answers 401, its session 401, and a SAML sign-in 403 |
| S8 | Reassigned | `active: true`; `scimrow1` signs in again |
| S9 | `DELETE /Users/{id}` with the setup PAT (Okta sends none) | 204; then a `PUT active: true` is 409 and the account stays suspended |
| S10 | Restore | SCIM off, `InstanceAuth` back to builtin, each read back; alice's password signs in (200) |

Every SCIM reply is kept and checked with `validate.py` against `ghes-3.22.json`, as scimbed does.

## Teardown and what stays

- In the chain's `down` (on any exit): SCIM off, `InstanceAuth` builtin, the edge back to its formats from before, every
  shard container stopped, a sweep that fails while one runs, traps read from Workers Logs, then the cost.
- Okta: the app `graftyard-scim` deactivated and deleted, `scimrow1` and `scimrow2` deactivated and deleted, the group
  deleted. `graftyard-row` and its three users stay, as after the SAML row.
- The sites stay forward on main.

## Cost and stop

- **Estimate: about $0.10.** One site day, one edge day and about 15 minutes of cases, with no container beyond the
  shard's first touch: the SAML row cost $0.05 with the same shape, and SCIM's provisioning adds a few hundred requests.
  Okta: $0.
- **Stop: $1.00** for the row (well under the $10 per row and $40 per install per UTC day), read before each step and
  every 120 s inside one; past it the step is killed and `down` runs.
- **Hard end:** 3 hours after the start (`END_BY`).

## Asks

1. **GO** for the row on graft-m4a at a $1.00 stop, from main at the time of the GO.
2. Whether Ben is available for step 3 by hand if Okta's API cannot turn on provisioning (about 10 minutes, the
   chain waits for him).
