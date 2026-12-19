# Threat model: credentials, keys and the restore path

Graftyard's credentials are only as strong as the chain that records them and the key that signs or wraps them, so this page lists, for each credential and each install key, who can obtain it, what it reaches, and what ends it. It covers tokens, web sessions, App keys, the install's signing and wrapping keys, and the whole-install restore. It does not cover the Cloudflare account itself: whoever holds the install account's `DeployToken` can deploy any script and is outside every boundary here (`design/DESIGN.md`, "Install operations", Keys). Written for M8-WP3 (`build/BUILD-PLAN.md`) and reviewed for LR-3 by an internal adversarial review on 2026-12-18, which proved five high findings and one low against the code; each is fixed and this page states the result (`decisions/OPEN-QUESTIONS.md`, F379 to F384, and "Security ratings"). Every line cites the rule it rests on. A finding still open names its row in `decisions/OPEN-QUESTIONS.md`.

## Assets and attackers

| Asset | Where it lives | Who must never read it |
| --- | --- | --- |
| Stored tokens (`ghp_`, `gho_`, `ghu_`, `github_pat_`, `ghr_`) | Only their SHA-256 hash, on a `Tokens` shard (`design/SHARED.md`, "Stored tokens") | Anyone with a copy of the log: members, snapshots, exports, the vault, a lifeboat |
| Web sessions | A `WebSessionId` row on the account's `Identity` chain with the SHA-256 of a secret only the cookie carries (Identity 0x14.13); the cookie carries the account, the id and the secret | Another site on the user's browser; anyone with a copy of the log, for the secret |
| Passwords and second factors | PBKDF2-SHA256 hashes (100,000 rounds) and TOTP seeds and WebAuthn public keys on `Identity` (`crates/identity/src/password.rs`, `crate::factors`) | Anyone with a copy of the log, for the seeds |
| Instance sign-in secrets (OIDC client secret, LDAP search password) | `Wrapped` under `SecretsWrapKey` on the install's `Authz` chain (F57, `decisions/DECISIONS.md`, "`oidc-wrapped`"); the edge holds the clear value for the one request that uses it | Anyone with a copy of the log |
| The installation-token signing key | An Ed25519 seed in `MintWrapKey`, wrapped by AES-256-GCM, unwrapped only in `graft-ops` (`design/DESIGN.md`, "Install operations", the rotation table) | The edge, members, the vendor |
| `SecretsWrapKey` | Secrets Store, two slots, read only by `graft-ops` | Members, the vendor; the edge sees only the values `graft-ops` unwraps for it |
| App private keys | Never on the install: an `AppRecord` holds RS256 public keys only (`design/SHARED.md`, `AppKey`) | Everyone but the App's owner |
| Release, customer, drain, executor and ring keys | The `Release` chain's `Keys` entry holds the public halves; each private half lives with its holder (`design/DESIGN.md`, "Install operations", Keys) | Each other's holders |

The attackers considered: a stranger on the network; a signed-in user reaching past their grants; a stolen token or cookie; a leaked copy of the log (a snapshot, an export bucket, a vault object or a lifeboat disk); a compromised vendor release service; and an operator restoring from the vault after an account compromise.

## Tokens: a leaked log yields no usable token

- **Stored tokens are hashes.** Creating one stores SHA-256 of the secret, never the secret, and the 30 base62 characters carry about 177 random bits, so a copy of every `Tokens` shard yields nothing to replay (`design/SHARED.md`, "Stored tokens"). The edge checks the prefix and CRC offline before any read, so a guessed token costs no member a read.
- **Revocation binds every later write.** The leader reads each command's credential shard once per entry and the `Account` row (`suspended`, `sessions_not_before`), so a revoked or suspended credential's next write is refused. Reads honor it within `READ_CACHE`, 10 s (`design/SHARED.md`, "Revocation").
- **A limited token stays limited.** A `github_pat_` acts within its owner, repositories and permissions, and a `ghu_` within its App's permissions as well as the user's, which its row carries since LR-3 (F382). Neither makes a credential: minting a token, adding an SSH or GPG key and minting a lifeboat token answer either 403, so a narrow token can never mint a wider one (F381), and neither sets the account's password (F380; `decisions/DECISIONS.md`, "`token-limits`").
- **Classic scopes bind at the edge.** A `ghp_` or `gho_` stored with named scopes (Tokens 0x11.6) is refused a REST route outside them, and since M8-WP3 a GraphQL mutation without `public_repo` or `repo` (F265). A set stored before 0x11.6 keeps `repo`'s reach, which is what every such token had. REST routes outside `usertok::classic_need` ask nothing of a classic token (`decisions/DECISIONS.md`, "`classic-scopes`").
- **Installation tokens are stateless.** A `ghs_` is an Ed25519 JWS over its claims: at most 1 h (24 h for the Actions App), revoked by `jti`, or wholesale by `not_before` on uninstall. `authorize` intersects its claims with the installation's current row, so a token cannot outlive a narrowed selection (`design/SHARED.md`, "Installation tokens are stateless").
- **Residual risk.** A stored token is a bearer secret, so one copied from a client acts until it is revoked. There is no binding to a device or address, as on GHES.

## Sessions: cookie theft is the risk, cross-site use and a leaked log are not

- **The cookie** is `__Host-gy_session=<account>.<session ulid>.<secret>`, `Secure`, `HttpOnly`, `SameSite=Strict`, 14 days (`workers/edge/src/ui.rs`, `NewSession`). The secret is 32 bytes from `crypto.getRandomValues`, and the `Identity` chain keeps only its SHA-256, so a copy of the log names sessions but signs none in, as a stored token's copy yields only its hash (F374, `decisions/DECISIONS.md`, "`session-hash`"). The edge accepts the cookie only on a request that carries `x-graftyard-web: 1`, or on a WebSocket upgrade whose `Origin` is the edge's own host, so a cross-site form cannot use it (`web_request`).
- **A session ends** on its revocation from another session's sessions list, after 14 days, at a SAML assertion's `SessionNotOnOrAfter`, on suspension, or on sign-out everywhere (`sessions_not_before` on the `Account` row, which every write reads). No route yet signs out the session in use (F388).
- **A stolen session alone cannot take the account.** A new password needs the current one and, with a factor, a current second factor; every factor change spends one first (`decisions/DECISIONS.md`, "`second-factors`" and "`token-limits`"). A token never changes the password. A sign-in from a browser without the device cookie mails a notice.
- **SSO binds the IdP's subject.** SAML binds the `NameID`, LDAP the DN, and since Identity 0x14.14 OIDC the issuer and `sub`, on the first sign-in, so another IdP user who claims the same username is refused (F383; `decisions/DECISIONS.md`, "`oidc-subject`").
- **Password guessing** is limited per address by the install's sign-in rate rule, which covers `/_t/ui/login/` since LR-3, and by PBKDF2's cost; nothing limits it per account (F386).
- **Residual risk.** Until an install enables Identity 0x14.13, its sessions have no hash and its log still names live ones; the edge day that enables it ends them all. A cookie stolen from a browser acts until the session ends or is revoked, as on GHES.

## Two factors in an org that requires them

GHES 3.22's rule is that a member without a second factor keeps the membership but cannot reach the org's resources, an outside collaborator without one is removed, and the sole owner cannot drop their last factor [doc: GHES 3.22, "Requiring two-factor authentication in your organization"]. Graftyard keeps that rule as follows (`decisions/DECISIONS.md`, "`second-factors`"):

- **Reads** of the org's non-public repositories are refused to a member or collaborator without a factor, from an `Identity` read at most `READ_CACHE` old.
- **Writes** to any of the org's repositories are refused to them from a fresh read of the writer's `Identity`, so the first write after a factor goes is refused (F220). The check is the edge's, not `decide`'s: a write already past the gate when the factor goes still commits.
- **Admins.** Every admin is held (`HoldForOrg`) whatever path made them admin, and `RemoveFactor` refuses the only admin's last factor (F221).
- **Collaborators** need a factor to accept, and one who drops their last factor leaves the org's repositories (F222). If that removal fails partway, the collaborator stays gated, not removed.

## App keys: the install never holds an App's private key

- **An App's own key** is RS256. The install keeps only public keys in `AppRecord.keys`, and verifies an App JWT whose `exp` is after its `iat` (F384), whose lifetime is at most 600 s, and whose `iat` is at most 60 s ahead (`design/SHARED.md`, "Installation tokens are stateless"). A leaked log reveals no App's private key.
- **First-party Apps** (`McpAppKey`, `InsightsAppKey`, `AgentsAppKey`, `WorkspaceAppKey`, `HostedRunnersAppKey`) keep their private keys in Secrets Store slots of the account that runs them, and rotate by adding a second public key to the App's record before the switch (`design/DESIGN.md`, "Install operations", the rotation table).
- **Webhook secrets and OAuth client secrets.** An App's webhook secret is `Wrapped` like a repository hook's. Client secrets are stored as SHA-256 hashes, at most two, and shown once.
- **Residual risk.** An App owner who leaks their private key lets anyone mint installation tokens for every installation of that App until the owner removes the key from the record. That is GitHub's model too.

## The install's signing and wrapping keys

- **The installation-token signing key** never leaves `graft-ops`. The edge asks `graft-ops` to sign, and verifies against the `VerifyingKey` rows on `Tokens`. A rotation publishes the new key at least one token lifetime before it signs, and retires the old one at the switch plus `SIGNING_KEY_CACHE`, `JOB_TOKEN_MAX` and `CLOCK_SKEW` (`design/SHARED.md`, "Installation tokens are stateless"). Secrets Store holds it wrapped, so a dashboard read of the secret alone yields ciphertext without `MintWrapKey`'s wrap key, which sits in the same object. The protection is Secrets Store's own access control, not the wrap.
- **`SecretsWrapKey`** wraps Actions secrets, hook secrets, App webhook secrets, the LDAP search password and, since M8-WP3, the OIDC client secret. Only `graft-ops` holds the key and unwraps, through `/unwrap`; the edge asks it for the LDAP search password and the OIDC client secret on each sign-in that needs them and keeps the clear value only for that request, so a compromised edge script reads them, as it reads every request. A rotation fills the inactive slot, switches, and has each owner admin rewrap. A value committed before F57 as a bare `Oidc` stays plaintext in the log's history: rotate that secret at the IdP and set OIDC again (`decisions/DECISIONS.md`, "`oidc-wrapped`").
- **Release control keys.** The vendor's release key signs releases only; a release whose signature does not verify under `Keys.release` is never uploaded. The customer key co-signs `FormatsEnable`, `SiteLost` and restore manifests, so a compromised vendor alone cannot enable a format or restore an install (`design/DESIGN.md`, "Install operations", Keys; DESIGN's failure-mode row for release control).
- **Residual risk.** Secrets Store is beta and on the minting path (`design/DESIGN.md`, "Open questions and risks"). Its loss stops new installation tokens after the isolate's one-hour cache; it does not expose a key.

## The restore path: a restored install re-applies what was revoked after the cutoff

- **What it trusts.** A whole-install restore reads the vault, whose objects the vault Worker wrote create-only under a 35-day bucket lock and checked against each entry's checksum. The customer signs the restore manifest offline, naming each chain's index at the cutoff and the SHA-256 of that row. Every restored voter stores rows only under that manifest and refuses every write until the customer signs the open statement (`design/DESIGN.md`, "Install operations", Whole-install restore).
- **What it refuses to bring back.** Steps 4 and 5 re-apply every revocation-class entry newer than the cutoff: token, `jti` and SSH key revocations, uninstalls, member and team removals, grant revocations, sign-outs, and since F311 the removal of GPG keys, addresses, second factors and SSO links. Since LR-3 (F379) they also re-apply suspensions and sign-out everywhere, admin demotions, App and OAuth app key and secret removals and deletions, and lock out every password changed past the cutoff (`decisions/DECISIONS.md`, "`restore-reapply`"). Since F385 they also keep a repository's outside collaborators removed or lowered, and its deploy keys deleted, as the rows past the cutoff left them (`RestoreAccess`, repository 32.71). The installation-token signing key is rotated with every old `kid` dropped, and the restored install takes a new `InstallId` and a fresh `Release` group, never the source's.
- **What a vault reader learns.** Everything a leaked log reveals (above): token hashes, session ids and hashes, factor seeds, `Wrapped` secrets without their key, and any plaintext a bare `Oidc` committed before F57. The vault's read token is the customer's, and `lifeboat:read` tokens are refused by the main edge.
- **Residual risk.** The restore trusts the customer key's holder for the cutoff. A cutoff chosen after the compromise brings the attacker's writes back; the operator names the cutoff before the compromise, and the restore report states the RPO.

## Open findings

None is rated high or critical. `decisions/OPEN-QUESTIONS.md`, "Security ratings", rates every open security row; these are the ones this page's credentials and paths leave. The six parsers that take outside bytes (SAML responses, LDAP replies, WebAuthn, `ghs_` tokens, GPG keys and OIDC ID tokens) each ran 24 hours under a fuzzer with no finding (F375, closed; `tests/m8/results/m8-wp3-fuzz.md`).

| Finding | Rating | Row |
| --- | --- | --- |
| Failed passwords are limited per address, not per account | Medium: SSO installs take no password, and a second factor still applies | F386 |
| The step-up WebAuthn challenge repeats within its 5-minute bucket | Low: a replay needs the cookie and a captured assertion | F387 |
| No route signs out the session in use | Low: another session's revoke and sign-out everywhere end it | F388 |
| A bare `Oidc` committed before Authz 0x12.29 keeps its secret in the log | Low: the hosted OIDC installs used test secrets, and the fix is a rotation at the IdP | F57, closed |
| REST routes outside `classic_need` ask nothing of a classic token | Low: as before M7-WP16, and each still checks the user's own permission | `classic-scopes`, Flip |
