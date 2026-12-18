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
