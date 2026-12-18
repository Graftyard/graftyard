# M7-WP14: BF-86's SCIM clause, hosted on graft-m4a against Okta's provisioning

**Counted (2026-12-18, M8-WP2):** the install-path fix is on main as `2d75cd21c` (`graftyard admin name-install`, `cli/src/admin.rs`, `name_install_requests`), and it writes the same two ops the seed wrote, `ClaimLogin {ghe, Org, 1}` then `SetAccountLogin {1, ghe}`, so the evidence below carries over and BF-86's SCIM clause counts, with no rerun.

**Verdict as of 2026-12-08: the row's cases pass, but the clause stays open.** Okta's own provisioning engine created, updated,
deactivated and reactivated a user through the deployed edge's `/api/v3/scim/v2/enterprises/ghe/Users`. That user
signed in by Okta SAML with SCIM on, and a hard delete held. S1 and S3 to S10 pass, `validate.py` checked 18 replies
with 0 failures, there were 0 wasm traps, and the read-back is clean. BF-86's SCIM clause still **does not count as
passed** (the lead's ruling, 2026-12-08). The row had to seed the install account's login `ghe` through the
test-faults edge, because no real install names its install account. Without that login, every
`/scim/v2/enterprises/*` call answers 503 (`decisions/OPEN-QUESTIONS.md`, F335 (6)). Today's Okta evidence carries
over without a rerun if the install-path fix writes the same two ops the seed wrote: `ClaimLogin {ghe, Org, 1}` and
`SetAccountLogin {1, ghe}`. **Cost: $0.51** for both runs, under the $1.00 stop. Okta costs $0.

- **Plan:** `tests/m7/results/m7-wp14-scim-row-plan.md`. The lead's GO was given on 2026-12-08: stop $1.00, 3 h end,
  from main 82835593 or later.
- **Chain:** `tests/m7/wp14/scim-m4a.sh`, run as an orb service, with sites and edge built from main `2b97a6de`.
- **Logs:**
  - `tests/m7/raw/wp14-scim-m4a-r1/`: the first run, 00:54 to 03:34Z, which stopped at the marker.
  - `tests/m7/raw/wp14-scim-m4a/`: the rerun, 03:38 to 04:03Z.

## The first run: the base URL we gave was wrong

The first run reached the provisioning marker at 01:03Z. Ben then set the app's Integration in the Okta console.
Okta's "Test Connector Configuration" failed ("Error authenticating: No results for users returned"), so the
Integration did not save and no To App tab appeared.

**The cause was our base URL.** We gave `https://<edge>/scim/v2/enterprises/ghe`, without GHES's `/api/v3` prefix.
graft-m4a-edge's Workers Logs show Okta's test (user-agent `Okta SCIM Client 1.0.0`) sending
`GET /scim/v2/enterprises/ghe/Users?startIndex=1&count=2` and the edge answering **404**, at 03:29:49, 03:30:11,
03:32:51 and 03:52:38Z. This was the lead's read of the logs. An empty list was not the cause. The rerun still seeds
one SCIM user, `scimseed`, before the marker; that is harmless, and `down` deletes the user it created.

The marker wait ran out at 03:33:07Z and `down` ran clean:
- SCIM off, `InstanceAuth` builtin, and alice's password 200.
- The edge back on its 59 formats.
- The Okta app, users and group deleted.
- The PAT revoked (401).
- The sweep found no container running.

First run's spend: **$0.45**. Most of it accrued while the chain waited at the marker with the edge on test formats
(about $0.02 every 10 minutes).

## The rerun

| Step | Time (Z) | Exit | What it read |
| --- | --- | --- | --- |
| state | 03:38:33 | 0 | Edge 59 formats; `InstanceAuth` builtin kept as the before |
| site | 03:38:44 to 03:40:14 | 0 | No site day. `readers.py`: all three sites (build `2b97a6de`) read 17.7, 18.24, 20.10, 16.5, 18.26 and 20.9 |
| edge | 03:40:15 to 03:42:27 | 0 | Edge `653be2a4` with 65 formats; `edgever` 0 |
| seed | 03:42:28 to 03:42:58 | 0 | Account 1 names itself `ghe`. A fresh m3-admin PAT (`GET /user` 200, `site_admin` true). Before: `InstanceAuth` builtin, SCIM off. Alice 7870001 has a web password |
| okta | 03:42:59 to 03:43:09 | 0 | Created `scimrow1`, `scimrow2` (its `username` attribute is `scimjit`), group `graftyard-scim`, and app `graftyard-scim` `0oa1apvqqq2HE0r97698` (issuer `http://www.okta.com/exk1apvqqq1NtK1bq698`). 8 org users before, 10 with these. Nothing assigned |
| config | 03:43:11 to 03:43:21 | 0 | S1 |
| scimseed | 03:43:23 to 03:43:43 | 0 | `POST scimseed` 201. `GET /Users?startIndex=1&count=1`: totalResults 1, Resources[0] `scimseed` |
| provisioning | 03:43:44 to 03:59:02 | 0 | Ben's console step on the corrected URL: the connector test passed and the Integration saved (03:56:31 and 03:57:18Z in Okta's System Log) |
| drive | 03:59:04 to 04:01:36 | 0 | S3 to S9, Playwright 7 passed (2.4 min) |
| restore-auth | 04:01:37 to 04:01:47 | 0 | S10 |
| validate | 04:01:48 to 04:01:58 | 1 | `KeyError: '/users/scimrow1'`: the spec kept a GHES reply under its concrete path, not `/users/{username}`. Fixed in `scim.spec.mjs` after the row. The kept replies, rewritten to the template, pass: **18 REST replies, 0 failed** |
| down | 04:01:58 to 04:03:12 | 0 | `scimseed-down` found no `scimseed` (see "Left behind"); edge-back, okta-down (app kept), pat and teardown each 0 |

### Okta's provisioning, as To App was set

Okta's Application Features API does not serve a custom app. `GET /apps/{id}/features/USER_PROVISIONING` answers 400
"Provisioning is not supported" even after the Integration saved. The app record's `features` list does show the To
App state: `PUSH_NEW_USERS`, `PUSH_PROFILE_UPDATES`, `PUSH_USER_DEACTIVATION`, `REACTIVATE_USERS`,
`PUSH_PENDING_USERS`, `SCIM_PROVISIONING` and `AUTO_CONFIRM_IMPORTS`. `PUSH_PASSWORD_UPDATES` is absent, so create,
update and deactivate were on and password sync was off. The marker was written from that read.

## Cases

| # | Case | Result |
| --- | --- | --- |
| S1 | Config | PUT `type: saml` on `graftyard-scim` 204; GET reads back the issuer and certificate SHA-256 equal to Okta's metadata. `PUT admin/scim` on 200, GET `enabled: true`. `GET .../ghe/Users` 200 with totalResults 0. Filter `userName eq "scimrow1"`: 0. No token: 401. **Pass** |
| S2 | Okta's "Test Connector Configuration" | Passed on the `/api/v3` base URL (Ben). It failed on the first run's URL, which lacked `/api/v3` (404, above). **Pass** |
| S3 | Assigned (API): Okta's push creates scimrow1 | After 27 s, filter `userName eq "scimrow1"` gives 1, `active` true, `externalId` set. `GET /users/scimrow1` 200, id 9437184, equal to the SCIM id. **Pass** |
| S4 | scimrow1 signs in through Okta (Chromium) | Consume 200 with a session cookie. `GET /user` 200 `scimrow1`. A PAT minted for it: 200. **Pass** |
| S5 | No JIT | scimrow2, provisioned as `scimrow2`, sends `username` `scimjit`. Consume 403 "This user is not provisioned by SCIM on this install.", no session. `/users/scimjit` 404. **Pass** |
| S6 | Family name changed in Okta | After 12 s, `GET /Users/9437184` `familyName` `Renamed20916`. **Pass** |
| S7 | Unassigned (API) | After 12 s, `active` false. scimrow1's PAT 401, its session 401. An Okta response held from before the push, posted after it: 403 "This user is not provisioned by SCIM on this install." **Pass** |
| S8 | Reassigned | After 11 s, `active` true. The PAT 200 again; a new Okta sign-in 200; `GET /user` `scimrow1`. **Pass** |
| S9 | Hard delete with the setup PAT | `DELETE /Users/9437184` 204, then GET 404. A `POST` of scimrow1 again: 409 "This user was permanently deprovisioned and cannot be provisioned again". The PAT 401. **Pass** |
| S10 | Restore | `PUT admin/scim` off 200 and `PUT instance-auth` builtin 204, each read back (`{"enabled":false}`, `{"type":"builtin"}`, equal to the before). Alice's password sign-in 200. **Pass** |

## Read-back and what stays

- **graft-m4a:**
  - `InstanceAuth` `{"type":"builtin"}` and SCIM off (`restore-auth`).
  - Edge `0272ede9` with the 59 formats from before; every plain binding equal; `edgever` 0.
  - No shard container running. 0 wasm traps on the edge and the three sites from 03:38Z to 04:14Z.
  - The row's m3-admin PAT revoked (`GET /user` with it 401).
  - The sites stay forward on main.
- **Okta:**
  - `scimrow1`, `scimrow2` and the group deleted; 8 users not deprovisioned.
  - App `graftyard-scim` `0oa1apvqqq2HE0r97698` **kept**, with provisioning set, by the lead's ruling, for a rerun.
- **Left behind on graft-m4a, by ruling or by fault:**
  - Account 1's login `ghe`. This is the lead's ruling; it is the state the install-path fix will produce.
  - Accounts `scimrow1` (9437184, hard-deprovisioned and suspended) and `scimrow2` (provisioned by Okta's push, then
    deactivated when its user was deleted).
  - **The SCIM row `scimseed` (account 9371648), active.** The chain ran `scimseed-down` after `restore-auth` had
    turned SCIM off, so its lookup got 403 and read that as "no scimseed". It is harmless with SCIM off. The order
    is fixed (`scimseed-down` now runs before `restore-auth`, and its lookup fails on anything but 200), and the row
    is removed the next time SCIM is on.

## Deviations

- The install account's login `ghe` was seeded through `/_bed/identity` (the lead's ruling (1)). F335 (6) holds the
  product fix.
- The site admin's PAT was minted through the test-faults edge's `/_bed/identity` and revoked in `down` (the lead's
  ruling (d)), because `m3-tokens.txt` is only on the SAML row's orb.
- The first run's console step used the wrong base URL. Ben did the console step twice, once on each app.

## Cost

graft-m4a, by `tests/fanout/acctcost.py`: **$0.45** for the first run (00:54 to 03:34Z, mostly the 2.5 h at the
marker) and **$0.06** for the rerun (03:38 to 04:03Z). **$0.51 in total, against the $1.00 stop.** Okta: $0.
