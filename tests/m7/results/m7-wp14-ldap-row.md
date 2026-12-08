# M7-WP14: BF-86's LDAP clause, hosted on graft-m4a against Okta's LDAP Interface

**Verdict: PASS, L0 to L11.** The deployed edge signed users in against Okta's LDAP Interface through Cloudflare's
own `connect()`, over LDAPS on 636 and StartTLS on 389. First-use signup, the refusals, the certificate-name check, a
directory failure and a site admin's suspension each answered as designed. L10b, the suspension, failed in the first
chain because that edge day did not enable Identity 0x14.9 (`rest:enterprise-admin`), which the suspend routes need.
It passed when rerun alone with 20.9 on the edge (the lead's ruling, 2026-12-08). The read-back is clean after each
chain, with 0 wasm traps. **Cost: $0.02 and $0.01** against stops of $1.00 and $0.25. Okta costs $0.

- **Plan:** `tests/m7/results/m7-wp14-ldap-row-plan.md`. The directory is option (A), Okta's LDAP Interface on
  `integrator-9129834` (`FRAME.md`, "Operator decision, 2026-12-07, F309's seventh window and BF-86's LDAP
  directory").
- **GO:** the lead, 2026-12-08, after Ben's "LDAP Interface on". Stop $1.00, 3 h end, run only after the SCIM row's
  `down`.
- **Chain:** `tests/m7/wp14/ldap-m4a.sh`, run as an orb service, edge built from main `2b97a6de`. The chain ran
  04:05:11 to 04:11:17Z.
- **Logs:** `tests/m7/raw/wp14-ldap-m4a/` (the chain) and `tests/m7/raw/wp14-ldap-m4a-l10b/` (L10b's rerun).

## Deviation: the LDAP Interface's sign-on policy

Ben's console step created the app `LDAP Interface` (`0oa1apqbtb4DrBuse698`, `ldap_interface`) on the org's default
policy "Any two factors". Its only rule requires a phishing-resistant, device-bound factor, which a password bind can
never meet. The search user's first bind answered **49 invalidCredentials**. That was one attempt, with the right
password.

By the lead's condition, the app moved to a new policy, **"graftyard-ldap password"** (`rst1apq9lquK6Pntz698`). The
SAML row took the same deviation; this policy is narrower than that row's "graftyard-row password", which covers
Everyone. Read back before the rerun of L0:

| Rule | People | Access |
| --- | --- | --- |
| `password`, priority 0 | `{"users":{"exclude":[]},"groups":{"include":["00g1apq8tqf65qTB8698"]}}`, group `graftyard-ldap` alone | ALLOW, 1FA, the password |
| `Catch-all Rule`, priority 99 | everyone else | **DENY** |

While the row ran, no one outside `graftyard-ldap` could bind with a password alone, and Ben's super admin could not
bind at all. The row's `down` put the app back on "Any two factors" and deleted the policy. Okta refuses to
deactivate an access policy, so it is deleted directly. Both are read back below.

## Steps

| Step | Time (Z) | Exit | What it read |
| --- | --- | --- | --- |
| state | 04:05:13 | 0 | The SCIM row's chain had ended: restore-auth, edge-back, okta-down, pat and teardown each 0 |
| preflight (L0) | 04:05:26 to 04:05:36 | 0 | The policy read back as above; L0, below |
| site | 04:05:37 to 04:06:27 | 0 | No site day: `readers.py` says all three sites read 16.5, 18.26 and 20.11 |
| edge | 04:06:28 to 04:07:58 | 0 | Edge `8ad88878` with 62 formats (59 plus 16.5, 18.26 and 20.11); `edgever` 0 |
| seed | 04:07:59 to 04:08:29 | 0 | A fresh m3-admin PAT (`GET /user` 200, `site_admin` true). Before: `InstanceAuth` builtin, SCIM off. Alice has a web password |
| drive | 04:08:31 to 04:10:21 | 1 | L1 to L10a pass; L10b fails (below) |
| down | 04:10:21 to 04:11:17 | 1 | restore-auth 0; **edge-back 1**; okta-down 0; pat 0; teardown 0 |
| edge-back, again | 04:12:01 to 04:12:41 | 0 | Run by hand once the chain had ended: edge `9867a641` with the 59 formats from before; every plain binding equal; `edgever` 0 |

The chain's edge-back failed before deploying. `deploy-edge.mjs` could not list Spectrum apps
("cannot list Spectrum apps to check that this deploy keeps SSH on (fetch failed)"), a one-off network failure from
the orb. The edge stayed on `8ad88878` with 62 formats until the retry about a minute later succeeded.

## Cases

| # | Case | Result |
| --- | --- | --- |
| L0 | Preflight from the orb: `ldap3` over LDAPS, `CERT_REQUIRED`, TLS 1.3; 3 binds, each with the right password | Search user `uid=ldapsearch@example.com,ou=users,dc=integrator-9129834,dc=okta,dc=com`: 0 success. `(uid=ldaprow1@example.com)` under `ou=users,…`: exactly one entry, uid `ldaprow1@example.com`; `ldaprow1@example.net` is its own DN. ldaprow1's bind: 0. **ldaprow2, suspended in Okta: 49 invalidCredentials, "User is not assigned to the client application."** **Pass** |
| L1 | Config, LDAPS 636 | PUT 204. GET `ldap integrator-9129834.ldap.okta.com:636 ldaps`, `bind_password_set` true, no password field. **Pass** |
| L2 | ldaprow1, first use | 200 with a session (12.9 s, including the first-use signup). `GET /user` 200 `ldaprow1`, id 9568256. `/users/ldaprow1` 404 before, 200 after. **Pass** |
| L3 | ldaprow1 again | 200 (2.7 s), the same account. **Pass** |
| L4 | Wrong password (ldaprow1's one) | 401 "Incorrect username or password.", no cookie. **Pass** |
| L5 | ldaprow2, suspended in Okta | 401, the same answer. Okta's code was 49 (L0). `/users/ldaprow2` 404. **Pass** |
| L6 | `ldaprow1@example.net`, another DN for the login `ldaprow1` | 403 "Another user already owns the account." **Pass** |
| L7 | `nobody@example.com` | 401. **Pass** |
| L8 | StartTLS on 389 | 200 (3.7 s). **Pass** |
| L9 | LDAPS to the endpoint's address `13.248.212.212`, a name the certificate does not carry | **503** "The LDAP directory did not complete the sign-in." (0.5 s): Cloudflare's hosted `connect()` refuses the name mismatch. **Pass** |
| L10a | A wrong search password (the search user's one wrong attempt) | 503, the same message. **Pass** |
| L10b | Site admin suspends ldaprow1, then unsuspends | First chain: `PUT /users/ldaprow1/suspended` 404 and `DELETE` 404, because that edge day lacked 0x14.9. **Rerun alone with 20.9:** ldaprow1 signs in 200; `PUT .../suspended` 204, then the LDAP sign-in 401; `DELETE .../suspended` 204, then 200. **Pass** |
| L11 | Restore | `PUT instance-auth` builtin 204; GET `{"type":"builtin"}`, equal to the before. Alice's password sign-in 200. ldaprow1's LDAP sign-in 401. **Pass** |

`validate.py`: 2 REST replies (`GET /user`, `GET /users/{username}`), 0 failed. The drive kept the second under its
concrete path, which validate.py does not read; that is fixed in `ldap-drive.mjs`.

## L10b's rerun

`ONLY=L10b LDAP_RUN=wp14-ldap-m4a-l10b bash tests/m7/wp14/ldap-m4a.sh chain`, 04:27:21 to 04:33:15Z, with a stop of
$0.25 and the LDAP Interface still on. The steps:

1. `okta_ldap.py up` and `policy` recreated the row's four users, the group and the group-only policy
   (`rst1apx67maIyGdk2698`, its ALLOW rule limited to group `00g1apx25isfo6iSo698`, the catch-all DENY).
2. L0 passed again; ldaprow2 got 49 again.
3. There was no site day. The edge day deployed edge `8c971345` with 63 formats (the row's 16.5, 18.26 and 20.11,
   plus 20.9).
4. The seed minted a fresh PAT.
5. The drive passed (above).
6. `down` read back: `InstanceAuth` builtin; alice 200; ldaprow1 401; edge `625db7a4` on the 59 formats with every
   binding equal; the app back on "Any two factors" and the policy, users and group deleted (4 org users); the PAT
   401; no container running; 0 traps.

## Read-back and what stays

- **graft-m4a:**
  - `InstanceAuth` `{"type":"builtin"}`.
  - Edge `9867a641` with the 59 formats from before; every plain binding equal to the row's before.
  - No shard container running. 0 wasm traps on the edge and the three sites from 03:38Z to 04:14Z.
  - The row's m3-admin PAT revoked (401).
  - Account `ldaprow1` (9568256) stays, with its DN linked, as other rows' accounts stay.
- **Okta:**
  - `ldapsearch`, `ldaprow1`, `ldaprow1@example.net`, `ldaprow2` and the group `graftyard-ldap` deleted; 4 users
    not deprovisioned.
  - The LDAP Interface app is back on "Any two factors" (`rst1ao2pwlcHwRwcE698`), and "graftyard-ldap password" is
    deleted. Its first deletion, in the chain's `down`, missed: the committed `okta_ldap.py` lacked the policy restore
    (an uncommitted edit). It ran by hand at 04:16Z and read back as stated.
  - The project secret `OKTA_LDAP_SEARCH_PASSWORD` the plan named was not created. The edge took the search password
    from the 0600 row file in L1's `PUT` body and wrapped it through `graft-ops`; the file is deleted.
  - Ben deactivates the LDAP Interface after L10b's rerun (the lead's ruling (c)).

## Cost

graft-m4a, by `tests/fanout/acctcost.py`: **$0.02** from 04:05:11Z, against the $1.00 stop, and **$0.01** for L10b's
rerun from 04:27:21Z, against its $0.25 stop. Okta: $0.
