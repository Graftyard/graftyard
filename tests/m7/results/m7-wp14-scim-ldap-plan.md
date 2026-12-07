# M7-WP14: BF-86's SCIM and LDAP clauses, design and row plan (for the lead's review, 2026-12-07)

Status: **plan only, nothing built, nothing booked.** It needs three things before code: the lead's formats and ids,
the lead's rulings on the choices below, and an **operator decision on the LDAP directory** (section "The directory").
No hosted row runs without the lead's GO.

BF-86's two remaining identity clauses (`build/BUILD-PLAN.md`, M7-WP14):
- Measurement: "an Okta SAML org with SCIM, a managed user created and deprovisioned by SCIM, and LDAP sign-in on a
  self-hosted install".
- Pass: "SSO and SCIM create and remove the managed user, and LDAP signs in".
- Fail: "a managed user left after deprovision".

The SAML half passed hosted on 2026-12-07 (`m7-wp14-saml-row.md`). Today `LdapConfig { host, base }` exists only as a
type, and nothing of SCIM exists: no route, no row, and no `scim:enterprise` scope (`ScopeSet::NAMES` has 39 names).

## What GHES 3.22 does [doc]

**SCIM.** Sources: GHES 3.22's "About user provisioning with SCIM", "Configuring SCIM provisioning to manage users",
"Provisioning users and groups with SCIM using the REST API" and "Configuring authentication and provisioning with
Okta". The REST description is `ghes-3.22.json`, under `/scim/v2/enterprises/{enterprise}/...`, and it says "currently
in private preview".
- **Prerequisites.** SCIM needs instance SAML. It "cannot mix" with LDAP or CAS. A built-in setup user
  (`scim-admin`) authenticates with a classic PAT that has the `scim:enterprise` scope and no expiry. A site setting
  turns it on ("Enable SCIM configuration", audit `business.enable_open_scim`).
- **Users.** `GET`/`POST /Users`, and `GET`/`PUT`/`PATCH`/`DELETE /Users/{scim_user_id}`.
  - A `POST` matches an existing account by `userName` against the login, else creates one.
  - `active: false` (by `PUT` or `PATCH`) is a **soft deprovision**: GHES suspends the user, ends sessions, and
    changes the login to a hash. `active: true` reactivates and restores the login.
  - `DELETE` is a **hard deprovision**: a permanent suspension that "removes all data for the user, obfuscates the
    login, email, and display name … and deletes the emails, avatar, PATs, SSH keys, OAuth authorizations
    credentials, GPG keys, and SAML mappings". It cannot be undone, and resources and comments stay.
- **SAML with SCIM on.** SAML signs in only SCIM-provisioned users: `NameID` is matched to the SCIM `userName`, and
  there is no JIT. An unmatched user "will fail to sign in". Site admins cannot suspend or delete a SCIM-provisioned
  user directly.
- **Okta.** Okta is a partner IdP. Its features are Push New Users, Push Profile Update, Push User Deactivation (an
  `active: false`), Reactivate Users, and optional Push Groups. "Import Groups" is not supported.

**LDAP.** Source: GHES 3.22's "Using LDAP".
- **Configuration:** host, port, encryption (plain, LDAPS, or StartTLS), an optional domain search user and password,
  one or more domain bases, `User ID` (default `uid`), optional profile name, emails and keys fields, optional
  restricted groups and administrators group, and "Disable LDAP authentication for Git operations".
- **Sign-in:** the search user finds the entry by `User ID`, then GHES binds as that entry with the password. The
  first sign-in creates the account, with the login normalized from the `User ID` value. Every query must finish
  within **10 s**.
- **LDAP Sync** (hourly or daily suspension and team mapping) is optional, as are the `/admin/ldap/*` mapping and
  sync routes.

## Shape (proposed)

### SCIM

- **Routes.**
  - The edge serves `/api/v3/scim/v2/enterprises/{enterprise}/Users[/{id}]`, as `ghes-3.22.json` describes them.
  - `{enterprise}` must be the install account's login. Anything else answers 404, because a GHES appliance has one
    enterprise.
  - Okta's base URL is then `https://HOST/api/v3/scim/v2/enterprises/<install>`. Replies are `application/scim+json`
    with SCIM's error body (`schemas`, `status`, `detail`).
  - `filter=userName eq "x"` and `externalId eq "x"` are the two filters Okta sends [doc: Okta's SCIM guide]. Any
    other filter is 400 `invalidFilter`.
  - `/Groups` answers 404 in the first cut (below).
- **Who.** A classic PAT with `scim:enterprise`, or `admin:enterprise` as GHES also accepts, of a site admin, checked
  against the install's `Authz` fold read fresh, as `crate::admin` does. Anything else is 403 with SCIM's body.
  `scim:enterprise` joins `ScopeSet::NAMES` as bit 39; `NAMED` stays at bit 40, so the set still fits `u64`. M7-WP16's
  scope checks apply unchanged.
- **State.** All on the install's `Authz` chain, the chain `InstanceAuth` already lives on, so SCIM stays
  install-scoped as on GHES and one fold answers a list:
  - `AuthzOp::SetScim { on }`: GHES's site setting;
  - `AuthzOp::ScimPut { account, external_id, user_name, display, emails, active }`: one row per provisioned account;
  - `AuthzOp::ScimHardDelete { account }`: a tombstone that refuses any later `ScimPut` of that account.

  `decide` refuses an `external_id` another account holds (409 `uniqueness`) and any write while `SetScim` is off. The
  SCIM `id` is the account id, rendered as an opaque string. This is new history only, so there is no activation
  point.
- **Create** (`POST`):
  1. The login is `Login::from_idp(userName)`, the rule GHES and our SAML use.
  2. A user who holds it is linked. A login an org holds is 409. A free login is opened with `crate::mail::open_account`
     (the `POST /admin/users` path).
  3. Then `ScimPut` commits.

  A failure between steps 2 and 3 leaves an account with no row. Okta's retry `POST`s again, and the retry links it,
  so the steps converge.
- **Soft deprovision** (`active: false`): `ScimPut` with `active: false`, then the account's `Names` row is suspended
  (`finish::put_account`, the same step `PUT /users/{u}/suspended` takes). `authenticate` reads that row with every
  credential, so sessions, PATs and SSH keys stop at once. Reactivation reverses both steps.
- **Hard deprovision** (`DELETE`): `ScimHardDelete`, the row suspended, and every token the account holds revoked
  (`TokensOp::Revoke` for each one `GET /admin/users/{u}/authorizations` can list). It answers 204.
- **SAML with SCIM on.** `/saml/consume` reads the install fold it already reads:
  - With `SetScim` on, a login with no active `ScimPut` row gets no JIT `ClaimLogin`, and the reply is GHES's refusal
    (403, "the user is not provisioned" [unverified exact text]).
  - A provisioned user signs in as today. `SamlSignIn` binds the subject on first use.
  - `PUT /users/{u}/suspended` and `DELETE /admin/users/{u}` answer 403 for a SCIM-provisioned user, as GHES does.
- **Left out of the first cut,** each recorded with the condition that builds it:
  - **`/Groups`** and team mapping. Okta's Push Groups is optional, and BF-86 names users only.
  - **The login renamed to a hash** on soft deprovision. The account is suspended and every credential refused, which
    meets BF-86's line. The rename moves the `Names` claim twice per deprovision, so it is a follow-on if a client
    depends on it.
  - **Deleting emails, keys and avatar** on a hard deprovision. The suspension and the token revocation stop all
    access.
  - **`enterprise_owner` and `billing_manager` roles** in `roles`.

### LDAP

- **Config.** `InstanceAuth::LdapWith { host, port, encryption: Plain | Ldaps | StartTls, bind_dn, bind_password,
  bases, uid_attr, name_attr, mail_attr, git_password: bool }`, written only by `SetInstanceAuth`, as `SamlWith` was.
  - `bind_password` is ciphertext under the wrap key `graft-ops`' `/unwrap` already serves for hook secrets, so it is
    never in a fold in the clear. That closes F57 for this config.
  - The bare `Ldap(LdapConfig)` variant stays readable and is never written.
- **Client.** A minimal LDAPv3 client in `graftyard_identity::ldap`, pure BER encode and decode: `BindRequest` (simple),
  `SearchRequest` (an `equalityMatch` on `uid_attr`, scope subtree, size limit 2, the three attributes),
  `SearchResultEntry`/`Done`, and `UnbindRequest`. `ldap3` and similar crates need tokio and do not build for wasm32.
  The edge carries the bytes over `worker::Socket` (`connect()` with `secureTransport` on or starttls [doc:
  developers.cloudflare.com/workers/runtime-apis/tcp-sockets]) within GHES's 10 s overall. A filter value is escaped
  per RFC 4515, so a login cannot inject a filter. An empty password is refused before any bind (RFC 4513 unauthenticated
  bind).
- **Sign-in.**
  1. With `InstanceAuth::LdapWith`, the edge's password sign-in (`/session`) binds as `bind_dn`, searches each base,
     and requires exactly one entry.
  2. It binds as that entry's DN with the password.
  3. The login is `Login::from_idp(uid value)`. The first sign-in claims it through `ClaimLogin`, GHES's "creates a
     user account the first time".
  4. Then `IdentityOp::LdapSignIn { id, install, subject }`, where `subject` is the hash of the DN. As `SamlSignIn`
     does, it binds the subject on first use with `SsoEvent::Linked` and refuses another later (`OtherSubject`).

  A wrong password, no entry, or two entries all answer the same "Incorrect username or password." The directory's
  own errors are logged, not shown.
- **Git over HTTPS.** Basic auth with an LDAP password is accepted only when `git_password` is set. **Off by default**:
  GHES recommends off, and it puts a directory round trip on every git request. PATs and SSH work as before.
- **Left out of the first cut:** LDAP Sync, restricted groups, the administrators group, and the `/admin/ldap/*`
  routes. BF-86 needs sign-in only. GHES's rule that SCIM "cannot mix" with LDAP holds by construction: `SetScim` is
  refused unless `InstanceAuth` is SAML.
- **Failure modes.** The edge now calls an outside system on a request path, which SAML avoided. `design/DESIGN.md`'s
  "Failure modes" and "Deployment modes" get a row per class: a directory down, slow or wrong stops only new LDAP
  sign-ins and LDAP git passwords. Sessions and tokens keep working, and `graftyard admin bootstrap`'s link still signs
  a site admin in. The 10 s cap bounds one request's cost. A noisy tenant is one install's own directory.
  `check_design.py` enforces the rows.

### The directory: an operator decision, not mine

Workers' `connect()` refuses private and Cloudflare addresses [doc: the page above]. So the hosted row needs an LDAP
directory reachable from the public Internet over LDAPS or StartTLS. These are the options I found:

| | Directory | What it costs | What it proves | Open |
| --- | --- | --- | --- | --- |
| A | **Okta's LDAP Interface** on the approved org (`integrator-9129834.ldap.okta.com:636`) | $0, no new account | The product path end to end: `connect()` with TLS to a real directory, a search and a bind | FRAME limits the org to "BF-86's SAML row", so a new use needs the operator. Whether the Integrator Free Plan enables the LDAP Interface is [unverified]; the host answers TLS on 636 with a `*.ldap.okta.com` certificate [measured, 2026-12-07]. Okta may apply its sign-on policy (MFA) to LDAP binds; the row's users use the password-only policy `okta.py` already sets |
| B | A directory on a VM or managed service outside Cloudflare | An outside account; a few dollars a month | The same as A | A new outside account and failure domain for a test fixture |
| C | OpenLDAP in a **Cloudflare Container** on graft-m4a | Cloudflare only; cents | The protocol and the sign-in, but not the product's `connect()` egress: a container has no public inbound TCP, so the edge would reach it by a test-only path through its Durable Object | Proves less, so it falls short of the clause |

My reading is that A proves the clause at $0 if the free plan has the LDAP Interface. I can check that with one
read-only Okta API call, but only if the operator allows a use of the org beyond the SAML row. **I have not called
it.** B and C are listed so the operator sees the trade.

## Formats and ids (the lead decides)

| Ask | For |
| --- | --- |
| Authz **0x12.26** | `SetScim`, `ScimPut`, `ScimHardDelete`, and `SetInstanceAuth(LdapWith)` |
| Identity **0x14.11** | `LdapSignIn` |
| Tokens **0x11.8**, or none | A token whose scopes carry bit 39 (`scim:enterprise`). An older member decodes the `u64` unchanged, so a format is needed only if the lead wants an older release never to store one |
| An F row | The first cut's gaps: Groups, the hash rename, the hard-delete data removal, roles, LDAP Sync and groups, and git LDAP passwords |
| A plant number | The mutants listed under "Tests" |

## Tests at $0 first

- **Native.**
  - `crates/identity/tests/scim.rs`: create, link an existing user, refuse an org's login, deactivate, reactivate,
    hard delete then refuse a `PUT`, a duplicate `externalId` 409, and every op refused with `SetScim` off.
  - The SAML gate: with SCIM on, no JIT and a provisioned user signs in.
  - `crates/identity/tests/ldap.rs`: BER round trips against messages captured from OpenLDAP's `ldapsearch -d`,
    RFC 4515 escaping, two entries refused, empty password refused, and 10,000 fuzzed responses that never panic.
  - Fold corpus and wire-tag rows for the new ops, and replies validated with `validate.py` against `ghes-3.22.json`'s
    SCIM schemas.
- **Plants:**
  - a deactivation that leaves the account row unsuspended;
  - SAML JIT allowed with SCIM on;
  - a hard-deleted user reactivated;
  - a duplicate `externalId` accepted;
  - an unescaped filter;
  - an anonymous bind accepted;
  - a second DN accepted for a held login.
- **`tests/scimbed/run.sh`** (local workerd, the site's and edge's own builds):
  - Okta's own calls replayed from Okta's SCIM 2.0 test suite: the Runscope spec tests Okta publishes for SCIM
    servers, run as plain HTTP.
  - Then samlbed's IdP signs in a provisioned user, a deactivated one is refused on every credential (session, PAT and
    git), and a reactivated one signs in again.
- **`tests/ldapbed/run.sh`**: `glauth` (one static Go binary) on loopback with LDAPS and StartTLS, the edge in local
  workerd. workerd's own `connect()` reaches loopback, unlike Cloudflare's.
  - Cases: a first sign-in creates the account; a wrong password, an unknown user, and a uid that two entries share
    are each refused; a filter-injection login is refused; and the directory down answers within 10 s with
    bootstrap still working.
- edgeboot in both modes, `cargo fmt`, clippy, and the doc checks.

## The hosted row (after the GO; graft-m4a)

One self-tearing-down chain in `tests/envbed/m4a.sh`'s shape:
- a site day (the members read 0x12.26 and 0x14.11), then an edge day adding the new formats after `readers.py`;
- then the cases, then `InstanceAuth` back to builtin and read back, SCIM off, the edge back to its before, and
  teardown.

The sites stay forward on main, as after the SAML row.

| # | Case | Pass |
| --- | --- | --- |
| S1 | A site admin's PAT with `scim:enterprise`; SCIM on; `SamlWith` set to Okta | 204s; `GET /Users` is an empty `ListResponse` |
| S2 | Okta's app with SCIM provisioning (base URL above, the PAT as its token), user `scimrow1` assigned | Okta's push creates the user: `GET /Users?filter=userName eq "scimrow1"` lists it `active: true`, and `/users/scimrow1` exists |
| S3 | `scimrow1` signs in through Okta (SAML) | Session; `/user` answers `scimrow1` |
| S4 | An unprovisioned Okta user signs in | Refused, no account created (no JIT with SCIM on) |
| S5 | `scimrow1` unassigned in Okta | Okta sends `active: false`; the account is suspended; its session, a PAT it made in S3 and a git clone all fail |
| S6 | Reassigned | Reactivated; signs in again |
| S7 | `DELETE /Users/{id}` (by the setup PAT; Okta's app does not send one) | 204; a `PUT active: true` is refused; still suspended |
| L1 | `InstanceAuth` set to `LdapWith` on the chosen directory | 204; `GET` answers `ldap` |
| L2 | `ldaprow1` signs in with its directory password | Session; account created; `Identity` chain has the DN's subject |
| L3 | Wrong password; unknown user | The same refusal, no account |
| L4 | `git clone` with the LDAP password | Refused (`git_password` off), with a PAT it works |

S and L cannot run under one `InstanceAuth`: SCIM needs SAML, and LDAP replaces it. So the chain runs S1 to S7, then
L1 to L4, then puts builtin back.

**Okta setup.** Okta's SCIM 2.0 test app ("SCIM 2.0 Test App (Header Auth)") added beside `graftyard-row`, provisioning
on, To App: create, update, and deactivate. If the API cannot enable provisioning on a custom app, the operator does
that part by hand in about 10 minutes, as the SAML plan allowed. Two more users on the org's 10-user cap: `scimrow1`
and `ldaprow1` (option A).

**Cost.** One site day, one edge day and about 15 minutes of cases with no containers beyond the shard's first touch.
The SAML row cost $0.05 and piece 2 $0.06, so **about $0.10**. **Stop $1.00.** The Okta org is $0. Option B would add
an outside bill, which is the operator's call.

## Estimate (thread time, all $0)

| Part | Size |
| --- | --- |
| Design: SHARED's "SCIM" and "Instance LDAP" paragraphs, DESIGN failure and deployment rows, DECISIONS `scim` and `ldap-client` | 0.5 day |
| SCIM: ops, `decide`, edge routes, SAML gate, scimbed | 2 to 2.5 days |
| LDAP: BER client, `LdapWith`, edge sign-in over `Socket`, ldapbed | 2 to 2.5 days |
| Plants, corpus, validate, edgeboot | 0.5 day |
| **Total** | **about 5 to 6 days** |

SCIM does not wait on the directory decision, so I would build it first. LDAP's client and bed need no directory
either; only its hosted case does.

## Decisions for the lead

1. The formats: Authz 0x12.26 and Identity 0x14.11. Tokens 0x11.8 or none.
2. An F number and a plant number.
3. The first cut's gaps as listed: Groups, the hash rename, the hard-delete data removal, roles, LDAP Sync and groups,
   and git LDAP passwords off by default.
4. **For the operator:** the LDAP directory, A, B or C. If A, whether I may read the Okta org's LDAP Interface state
   with `OKTA_API_TOKEN` first.
