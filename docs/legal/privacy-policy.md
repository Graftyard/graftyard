# Privacy policy

> **DRAFT for Ben's review.** This is a first draft written from the design and the code at main `ca4eace4`, not legal
> advice. Counsel must review it before it is published. Bracketed text is a decision for Ben; [README](README.md)
> lists every open question. Each statement about what the product stores cites the code or design that makes it
> true. Notes marked **Gap** are places where the product does not yet do what a privacy policy would normally
> promise. Ben decides whether to fix the product or the text.

## Who we are

**[Entity, legal name]**, **[address]** ("Graftyard"). Contact for privacy questions: **[privacy contact address]**.

Which party is responsible for your data depends on how your organization runs Graftyard:

- **Managed.** Graftyard runs the install in its own Cloudflare accounts. Your organization is the controller of the
  data in its install, and Graftyard processes it on your organization's behalf under the [DPA](dpa.md).
- **BYOC and self-hosted.** Your organization runs the install in its own Cloudflare accounts. Graftyard has no access
  to that data at runtime: no request path calls Graftyard (`design/DESIGN.md`, "Deployment modes", release control;
  `docs/support-policy.md`). This policy then covers only what you send Graftyard directly, such as a support case.
  Your organization's own policy covers the install.

The rest of this policy describes what a Graftyard install stores, so it applies to managed installs. It also shows a
BYOC or self-hosted operator what their install keeps.

## What an install stores, and for how long

| Data | What exactly | Kept | Source |
| --- | --- | --- | --- |
| **Account** | Login, name, avatar, up to 10 email addresses and whether each is verified, and a password hash (PBKDF2-SHA256 with a per-user salt) | Until the account is deleted; see "Deleting your data" | `crates/identity/src/email.rs` (`MAX_ADDRESSES`); `crates/identity/src/identity.rs` |
| **Two-factor factors** | The authenticator app's seed, security keys' public keys, and recovery codes as hashes | Until you remove them | `crates/identity/src/factors.rs` |
| **Tokens** | A hash of each token, never the token. From format 20.15, the token page also keeps each personal access token's last eight characters and its description | Until revoked or expired | `design/SHARED.md`, "Identity and tokens"; `IDENTITY_FORMAT_V15` |
| **SSH and GPG keys** | Public keys and their fingerprints | Until you remove them | `IdentityMore.key_text` |
| **Sessions** | A session id, how you signed in, and a hash of a secret only your browser's cookie holds. **No IP address and no browser details** | A session lasts 14 days, or less where your identity provider sets an end | `workers/edge/src/ui.rs` (`SESSION_DAYS`); `crates/identity/src/factors.rs` (`SessionHashes`) |
| **Device cookie** | A random value in your browser, used only to notice a sign-in from a new device. It is not stored on the server | 1 year in your browser | `workers/edge/src/signin.rs` (`DEVICE_COOKIE`) |
| **Security log** | Your sign-ins, factor changes, and tokens and keys created or removed. **No IP address or location** | The last 30 days are shown, at most 1,000 events. The entries stay 30 to 37 days in the live log, then in archive objects until the account is purged, about 50 days after a self-service delete | `workers/edge/src/seclog.rs`; `decisions/DECISIONS.md`, "`security-log`" and "`log-keep`" |
| **Audit log** | Who did what: account, org, repository, app, actor and action. No IP address | The log entries themselves; the audit stream's tables in Cloudflare's Basin have no retention set **[decision for Ben]** | `workers/site/src/audit.rs` (`STREAM_FIELDS`) |
| **Your content** | Repositories (git commits carry author names and emails), issues, pull requests, reviews, comments, releases, packages | Until you or an admin deletes it; then as "Deleting your data" says | `design/SHARED.md`, "Repository repair, tombstones, and retention" |
| **Actions** | Run and job state, logs, artifacts and caches | Logs and artifacts 90 days; caches 7 days after last use, at most 10 GB per repository; all three deleted with their repository | `deploy/install/main.tf` (lifecycle rules); `design/SHARED.md`, "Repository repair, tombstones, and retention" |
| **Webhook deliveries** | Each delivery's payload, and the first part of the receiver's answer | 3 days after the last attempt | `crates/git/src/hooks.rs` (`DELIVERY_KEEP_MS`) |
| **Rate limiting** | A counter keyed by your IP address (an IPv6 address by its /64), for limits on requests and sign-ups | The current and previous window only | `crates/wire/src/rate.rs` (`RateKey`, `IpPrefix`); `workers/site/src/rate.rs` |
| **Traffic and reliability metrics** | Per-minute counts by region and kind of request, with no user id or IP address | Analytics Engine keeps 3 months | `crates/release/src/traffic.rs`; `research/cloudflare.md` |
| **Service logs** | Cloudflare Workers Logs, which can include logins in error lines | 7 days | `research/cloudflare.md` |

## Email

If your install has email turned on, it sends account mail: sign-up and address verification, password reset,
notices of a sign-in from a new device or a two-factor change, notifications you subscribed to, and organization
invitations. You can reply to a notification by email. Mail is sent and received through Cloudflare's Email Sending
and Email Routing, with no other email provider (`workers/edge/src/mail.rs`; `design/DESIGN.md`, "Stack").

A new-device notice includes the country and browser of that sign-in. The install puts them in the email and does
not store them (`workers/edge/src/signin.rs`). Verification and reset links are stored only as hashes, and lapse
after 24 hours and 1 hour (`crates/identity/src/email.rs`, `VERIFY_TTL_MS`, `RESET_TTL_MS`).

## Copies kept for durability and recovery

To survive the loss of a data center, a region or an account, an install keeps copies, and each has its own
retention (`design/DESIGN.md`, "Downtime", RPO and RTO):

- **Three sites.** Every write is held on sites in different regions: North America, Western Europe and Asia-Pacific
  by default.
- **The live log.** Each repository's and each account's recent changes are kept 30 days (an account's up to 37),
  then moved to archive objects in the install's own storage (`decisions/DECISIONS.md`, "`log-keep`"). Archive
  objects are deleted only when the repository is purged (`design/SHARED.md`,
  "Repository repair, tombstones, and retention"; `design/DESIGN.md`, "Install operations").
- **Point-in-time recovery.** Cloudflare keeps 30 days of point-in-time recovery for each storage object
  (`design/DESIGN.md`, "Downtime").
- **The vault.** A separate account holds a signed copy of the install's data, for recovery after a compromise or a
  destructive deploy. That includes account data such as emails, token hashes and two-factor seeds
  (`workers/vault/src/lib.rs`; `design/threat-model.md`). Its objects are locked for 35 days. Packs are deleted 35
  days after the install deletes them, but the vault never deletes its copies of change entries (see "Deleting your
  data").
- **The lifeboat.** If your organization runs one (BYOC and self-hosted only), it is a read-only copy of the install
  on your organization's own servers, outside Cloudflare (`design/DESIGN.md`, "Deployment modes").

## Who receives your data

- **Cloudflare, Inc.** runs every part of the service as Graftyard's subprocessor in managed mode
  ([DPA](dpa.md), annex 1).
- **Graftyard-run agents,** if your organization turns them on, send what the agent reads to a model provider.
  It uses Graftyard's model keys, or your organization's own keys (`design/AGENT-LAYER.md`, "Deployment modes";
  the `Allowed::ModelInference` rule). **[Decision for Ben: name the provider.]**
- **Places your organization chooses:** its identity provider (OIDC, SAML or LDAP), webhook receivers, the pager
  destination for operator alerts, and self-hosted runners. They receive what your organization configures them to
  receive.
- **Within the install,** other users see what your permissions on each repository and organization allow, as on
  GitHub.

We do not sell personal data, and the product sends no data to Graftyard at runtime.

## Where your data is

Each managed install places its sites in the regions above, so your data is stored and processed in those regions
and moves between them. Organizations that need data to stay in one region can ask for a residency placement **[decision
for Ben: whether offered at launch]**. Even then, login names, token hashes and SSH key fingerprints are kept on all
three continents, so they leave the residency region (`design/SHARED.md`, "Public service concerns", Residency).

## Deleting your data

- **Repositories.** A deleted repository is kept 90 days so it can be restored, then purged automatically; a site admin
  can purge it sooner. The purge removes its storage and every copy in the install's buckets (`design/SHARED.md`,
  "Repository repair, tombstones, and retention"; `decisions/DECISIONS.md`, "`repo-purge`", "`account-purge`"). The
  vault deletes its packs 35 days later.
- **Accounts.** You can delete your own account at `/settings/account`, and a site admin can delete any account. Your
  data is erased within about 50 days of a self-service delete request, and about 125 days after an admin delete unless
  the admin expedites it, unless a purge brake is holding it. Until the purge, 14 days after your own request or 90
  after an admin's, the account is suspended and a site admin can restore it. The purge removes your account's
  records, email addresses, factors, tokens, keys, security log and repositories from the install's members and
  archives. The install's backup vault erases them 35 days after the purge; if an unusual number of accounts are purged
  at once, the vault pauses erasure until your organization's administrator confirms them (the purge brake). Any
  lifeboat copy drops them when it next reads the install's changes. Issues and comments you wrote stay, shown as
  `ghost`: the same name and id every deleted account shows, so nothing on them links them to you or to each other
  (`decisions/DECISIONS.md`, "`account-purge`", "`vault-purge`"). Their text is not changed, so anything you wrote in
  them about yourself stays.
- **Your username after a purge.** It becomes free, and anyone may sign up with it. An `@mention` of it in an issue or
  comment written before then points at whoever holds it next, as on GitHub and GitHub Enterprise Server: mentions are
  stored as text, not as a link to your account.
- **Your own actions.** You can remove email addresses, keys, tokens, two-factor factors and sessions yourself.
  Removing one ends its use at once; the change itself stays in the account's history, as the [security
  log](#what-an-install-stores-and-for-how-long) shows.

## Your rights

**[Counsel to draft for the jurisdictions served: access, correction, erasure, portability, objection, complaint to a
supervisory authority.]** In managed mode, send requests to your organization's administrator, who controls your
data. Graftyard helps them under the [DPA](dpa.md). You can export your repositories at any time with git, and your
account data through the GitHub-compatible API.

## Changes to this policy

**[Counsel]**
