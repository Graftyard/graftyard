# M7-WP14: BF-86's LDAP clause, hosted row plan (for the lead's GO)

Status: **plan only, nothing run against graft-m4a.** The directory is the operator's choice (A), Okta's LDAP
Interface on `integrator-9129834` (`FRAME.md`, "Operator decision, 2026-12-07, F309's seventh window and BF-86's LDAP
directory"). LDAP sign-in is on main (`82835593`): `tests/ldapbed/run.sh` 30 of 30 against GLAuth in local workerd,
plant469 7 of 7 (`design/SHARED.md`, "Instance LDAP"; `decisions/DECISIONS.md`, "`ldap-client`"). The row proves the
same code against a real directory, from Cloudflare's own `connect()`.

## What was checked on 2026-12-08, at $0

| Check | Result |
| --- | --- |
| Does the Integrator Free plan list the LDAP Interface? | Not by name. The plan lists SSO, Universal Directory, AMFA, LCM, API AM and Workflows (developer.okta.com/docs/reference/org-defaults); Okta documents the LDAP Interface as part of Universal Directory. **Whether the console offers it on this plan is [unverified] until Ben opens the page** |
| Is it on now? | **No.** A bind over LDAPS answers 50 `insufficientAccessRights` "E0000006", which is Okta's documented answer when the interface is not enabled (support.okta.com, "Enable the Okta LDAP Interface"). `/api/v1/apps` lists no LDAP app |
| Can the API turn it on? | **No.** Okta documents only the console path (Directory > Directory Integrations > Add LDAP Interface, super admin). The management API (`management-minimal.yaml`) mentions the LDAP Interface only as a sign-on policy condition (`authType: LDAP_INTERFACE`). There is no operation that enables it |
| The endpoint | `integrator-9129834.ldap.okta.com` resolves (AWS Global Accelerator). On 636 it serves `CN=*.ldap.okta.com`, issued by DigiCert Global G2 TLS RSA SHA256 2020 CA1. `openssl s_client` verifies it with `Verify return code: 0`, over TLS 1.3 [measured] (Okta's page says 1.2 only) |
| From workerd's `connect()` | Local workerd (`tests/m0`'s), `connect(..., {secureTransport: "on"})` with only the browser CAs trusted: the handshake completed and an anonymous bind got Okta's LDAP answer (53, "BindDN is invalid") [measured]. A public CA chain, so the edge needs no CA setting. **Whether Cloudflare's hosted `connect()` refuses a name mismatch is case L9** |
| Sign-on and lockout | The global session policy's only rule is password, no factor, from anywhere (`authType: ANY`), so a bind should need only the password [inference; L0 proves it]. Password policy: 10 failed attempts lock a user, and `autoUnlockMinutes: 0` means **a locked user never unlocks on its own**. The row makes at most one wrong attempt per user |

## Ben's console step (about 5 minutes; nothing else needs the console)

1. Sign in to `https://integrator-9129834-admin.okta.com` as the super admin.
2. **Directory > Directory Integrations > Add LDAP Interface** (or **Add Directory > Add LDAP Interface**).
3. Groups: **Okta groups**. Time before token rotation: leave the default. **Save**.
4. Reply "LDAP Interface on". If the page or the **Add LDAP Interface** option is missing, the plan does not
   include it. Reply with that instead, and the row stops here (a paid plan needs Ben's approval).

At the end of the row, Ben may set it Inactive (the interface's dropdown > **Deactivate**). Leaving it on exposes
nothing once the row's users are deleted. The lead decides which.

## Okta objects, through the management API (`okta_ldap.py`, `okta.py`'s pattern, idempotent)

| Object | Purpose | Deleted at teardown |
| --- | --- | --- |
| `ldapsearch@example.com`, role `READ_ONLY_ADMIN` | The search user. Okta's LDAP Interface binds only an admin, and read-only is enough (help.okta.com, "LDAP Interface connection settings") | yes |
| `ldaprow1@example.com` | Signs in. Graftyard login `ldaprow1` (`Login::from_idp` of uid `ldaprow1@example.com`) | yes |
| `ldaprow1@example.net` | A second DN whose uid maps to the same login: `OtherSubject` (L6) | yes |
| `ldaprow2@example.com` | Suspended in Okta before any sign-in (L5) | yes |
| Group `graftyard-ldap` | Holds the four users | yes |

**The 10-user cap.** Active users now: 4 (Ben, `alice`, `samlrow1` and `samlrow2`, kept from the SAML row). The row
adds 4, for 8. `okta_ldap.py` counts every user that is not DEPROVISIONED and stops before it creates anything when
the count plus 4 is over 10. That happens only if the SCIM row's two users were not deleted. The rows do not overlap
on graft-m4a, and the SCIM row deletes its users in `down`.

**The credentials.** `okta_ldap.py` generates each password, sets it in Okta and writes `~/.graft-m4a/ldap-row.json`
(0600). The search user's password also goes to the **project secret `OKTA_LDAP_SEARCH_PASSWORD`**:
`manage_amp secrets set` with `value_file` pointing at a 0600 file that holds only that password, so the value never
passes through the thread, argv or a log.
- The chain reads it from the environment, after `amp orb restart-processes`.
- It reaches the edge only in L1's `PUT` body over TLS. The edge wraps it through `graft-ops` `/wrap` (`SecretsWrapKey`)
  before it commits, and `GET` shows only `bind_password_set`.
- The wrapped value stays in the install's `Authz` history after the restore. It is dead once Okta deletes the search
  user, and the project secret is deleted in the same teardown step.

Nothing prints a password, the PAT, a cookie or the token.

## graft-m4a: code and formats

- **Site day**, only when needed. The sites run `658f009b`, which does not read Identity 0x14.11. A site day from main
  at the time of the GO (`cbdbb79d` or later) has the same shape as the SAML row's: test-faults, every live flag,
  binding, the insights consumer and the live shard image kept, nothing added. **When the SCIM row runs first, its
  site day from main already brings that reader.** `readers.py check m4a 16.5,18.26,20.11` passing then skips this
  step. No site-back: the sites stay forward on main, by the lead's ruling of 2026-12-05.
- **Edge day** from the same tree: the live `FORMATS_ENABLED` plus `16.5,18.26,20.11`. That is Names 0x10.5 for the
  first-use signup, Authz 0x12.26 for `LdapWith`, and Identity 0x14.11 for `LdapSignIn`, the same set `ldapbed`
  enables. It runs after `readers.py` confirms all three sites read each format. The formats from before are put
  back in `edge-back`.
- **The site admin's PAT.** `m3/m3-tokens.txt` is on the SAML row's orb, not this one. `seed` mints a fresh classic
  PAT for `m3-admin` (7100003, the site admin) through the test-faults edge's `/_bed/identity`: `Store` at format 1,
  then `AddCredential`, as `tests/scimbed/drive.mjs` does. `seed` also sets alice's web password again for L10.
  `down` revokes the PAT (`Revoke`, `RemoveCredential`).

## Cases (one self-tearing-down chain, `tests/m7/wp14/ldap-m4a.sh chain`, in `saml-m4a.sh`'s shape)

Every sign-in is the password form's `POST /_t/ui/login/session` with `{login, password}`, so no browser is needed.
Base DN `ou=users,dc=integrator-9129834,dc=okta,dc=com`, `uid_attr` `uid`, bind DN
`uid=ldapsearch@example.com,ou=users,dc=integrator-9129834,dc=okta,dc=com`.

| # | Case | Pass |
| --- | --- | --- |
| L0 | Preflight from the orb, before the chain spends anything: `ldap3` over LDAPS with `CERT_REQUIRED` | The search user binds. `(uid=ldaprow1@example.com)` under the base finds exactly one entry with that uid. ldaprow1's own bind is 0. No wrong password is tried here |
| L1 | `PUT /api/graftyard/v1/admin/instance-auth` `{type: "ldap", host, port: 636, encryption: "ldaps", bind_dn, bind_password, bases, uid_attr}` | 204. `GET` shows the config with `bind_password_set: true` and no password field |
| L2 | ldaprow1 signs in, its first use | 200 and a session cookie. `GET /user` answers `ldaprow1`. `/users/ldaprow1` now exists (signup on first use) |
| L3 | ldaprow1 again | 200, the same account id, no second account |
| L4 | ldaprow1 with a wrong password (its one wrong attempt) | 401 "Incorrect username or password.", no cookie |
| L5 | ldaprow2, suspended in Okta | 401 (record which LDAP result code Okta gave). `/users/ldaprow2` stays 404 |
| L6 | `ldaprow1@example.net`, another DN with the same login | 403 "Another user already owns the account." |
| L7 | `nobody@example.com` | 401 |
| L8 | Config on StartTLS, port 389; ldaprow1 signs in | 200 (Okta requires StartTLS on 389, so this covers the second transport) |
| L9 | Certificate check: config host set to the endpoint's IP, LDAPS, read at drive time | **503**, and Workers Logs shows the TLS failure. A 200 means hosted `connect()` did not check the name, which would be a finding to report, not a pass |
| L10 | Directory failure: config with a wrong search password (the search user's one wrong attempt) | 503 "The LDAP directory did not complete the sign-in." Then the site admin suspends ldaprow1 in Graftyard (`PUT /users/ldaprow1/suspended`) with the right config back: 401; unsuspend: 200 |
| L11 | Restore | `InstanceAuth` back to `{"type":"builtin"}`, read back. Alice's web password signs in (200). An LDAP login is 401 |

The chain never uses `encryption: "plain"` against Okta: that would send the search password in the clear, and
Okta refuses an unencrypted operation anyway. GHES replies (`/user`, `/users/{u}`) are kept and checked with
`validate.py` against `ghes-3.22.json`, as the SAML row did.

## Teardown (`down`, on any exit) and what stays

- On graft-m4a:
  - `InstanceAuth` builtin, read back.
  - The row's PAT revoked.
  - The edge back on its formats from before, every plain binding compared.
  - Every shard container stopped, with a sweep that fails while one runs.
  - Traps read from Workers Logs, then the cost.
- In Okta, `okta_ldap.py down`:
  - The four users deactivated and deleted. Their admin role goes with them.
  - The group deleted, and the count read back: 4 active users.
  - The project secret `OKTA_LDAP_SEARCH_PASSWORD` and `ldap-row.json` deleted.
  - `graftyard-row` and its three users stay. The LDAP Interface itself stays on or off as the lead decides.
- Stays: the sites forward on main, plus the accounts `ldaprow1` and `alice` on graft-m4a, as other rows' accounts stay.

## Cost and stop

- **Estimate: about $0.10** with a site day, about $0.05 without one: one edge day and about 10 minutes of cases. The
  SAML row, with the same shape, cost $0.05. Okta: $0.
- **Stop: $1.00** for the row, read before each step and every 120 s inside one. Past it, the step is killed and
  `down` runs. That is well under the $10 per row and $40 per install per UTC day.
- **Hard end:** 3 hours after the start (`END_BY`).
- It does not overlap the SCIM row on graft-m4a. `state` refuses to start unless `InstanceAuth` is builtin and SCIM
  is off (`SetInstanceAuth(LdapWith)` is refused `ScimNeedsSaml` while SCIM is on).

## Asks

1. Ben's console step above, or word that the plan lacks the LDAP Interface.
2. **GO** for the row on graft-m4a at a $1.00 stop, from main at the time of the GO, after the SCIM row.
3. Whether the LDAP Interface is deactivated after the row.
