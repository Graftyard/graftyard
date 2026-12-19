# Release notes

Each release's notes say what changes for the operator and for people signing in, and what to do. A release's label
and the formats it reads are in its folder (`docs/admin-guide.md`, "Building a release folder"). The next release is
the first one that carries these changes; it has no label yet.

## Next release

### Security

- **If you set an OIDC client secret before this version, rotate it at your identity provider.** From Authz format
  0x12.29 the install stores the secret wrapped under `SecretsWrapKey`, and refuses to store it in the clear. A secret
  set before is still in the clear in the install's history and every copy of it. After you rotate it, set OIDC again
  with `PUT /api/graftyard/v1/admin/instance-auth` (F57, `decisions/DECISIONS.md`, "`oidc-wrapped`").
- **Everyone signs in again once Identity 0x14.13 is enabled.** A web session's cookie now carries a secret the
  install keeps only as a hash, so a copy of the `Identity` log no longer holds live sessions. Sessions started before
  the format is enabled stop working at that edge day (F374, `decisions/DECISIONS.md`, "`session-hash`").
- **Classic tokens' GraphQL mutations are scope-checked.** A `ghp_` or `gho_` stored with named scopes needs
  `public_repo` or `repo` for a mutation, and `createRepository` needs what the REST create needs, as GHES 3.22 asks
  (F265).
- **Two-factor requirements are enforced as GHES 3.22 enforces them.** In an org that requires two factors, a member
  or collaborator without one cannot write to any of its repositories; every admin is held to keep a factor however
  they became admin; an outside collaborator needs a factor to accept an invitation, and leaves the org's repositories
  on dropping their last one (F220 to F222).
- **OIDC sign-in needs Identity 0x14.14.** An OIDC sign-in now binds the account to the ID token's issuer and subject,
  so an identity-provider user who sets another user's `preferred_username` is refused. Until the format is enabled,
  OIDC sign-in answers 503. Each account binds on its next OIDC sign-in (F383, `decisions/DECISIONS.md`,
  "`oidc-subject`").
- **Limited tokens stay limited.** A fine-grained token or a GitHub App's user token can no longer mint a token, add an
  SSH or GPG key, or set the account's password, and an App's user token reaches only what the App may reach. A user
  token issued before this version keeps its old reach until it lapses, within 8 hours (F380 to F382,
  `decisions/DECISIONS.md`, "`token-limits`").
- **A classic token's scopes now apply to writes by repository id.** A write to `/api/v3/repositories/{id}/...` used
  to skip the scope check that the same write to `/api/v3/repos/{owner}/{repo}/...` makes, so a `ghp_` or `gho_` stored
  with named scopes but without `public_repo` or `repo` (or `delete_repo` for a delete) could write to any repository
  its account may write to through the id path. Both paths now ask the same scopes. Clients reach the id path through
  pagination links and through a renamed repository's redirect (F408).
- **Changing a password needs the current one.** `PUT /_t/ui/settings/password` takes only a signed-in browser and the
  current password (F380).
- **A restore re-applies suspensions, demotions, App key removals and password changes made after its cutoff.** An
  account whose password changed after the cutoff cannot sign in by password on the restored install until it resets
  it (F379, `decisions/DECISIONS.md`, "`restore-reapply`").
- **Signing out ends the session in use.** `DELETE /_t/ui/login/session` ends the browser's session and clears its
  cookie (F388). A security key's step-up confirmation now proves one change only, even for a key that keeps no
  signature counter (F387).
- **The sign-in rate rule covers the web app's password form.** The install module's default `graftyard_login` rule
  now also matches `/_t/ui/login/`; run `terraform apply` to take it (F386).
- **Actions job logs expire after 90 days and go with their repository.** Logs now live under `actions/logs/` in the
  owner's home bucket, and the install module adds a 90-day lifecycle rule for them, as GHES keeps logs 90 days by
  default. Run `terraform apply` to take it. Logs written before this version, under `actions/<job id>/`, are read as
  before and expire under the same rule. A repository's delete and purge now drop its logs, except those older logs,
  which name no repository and wait for the rule (F405).
