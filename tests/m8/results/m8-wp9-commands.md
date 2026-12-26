# M8-WP9 steps 1 and 2: every command Ben runs

**Ben runs eleven commands on his own machine, in the order below, each copy-paste.** Every one either signs a file
the thread sent or signs and sends in one step, so the customer and release keys never leave his machine
(`tests/m8/results/m8-wp9-ben-steps.md`, "What Ben signs later, and how"). The thread runs everything else in
`deploy/install/README.md`'s steps 0 to 10, and posts each file below to the thread before the command that reads it.

## R0's build

**R0 is rebuilt before command 1, from the latest main whose CI passed on the day Ben's step-0 items arrive**, so
every merge until then rides along. The table and Ben's CLI line below are the rebuild's, written then. The build
pinned so far, main at `f1959d6dbce123a8bd3c68e4cab1bdac1bb04ee4` (the commit that approved WP9), predates WP8's
restore skip for purged accounts (`e4062c69`, F406) and WP4's Actions pages (`43cbd7af7`, F415), so its table is not
what Ben signs.

R0 is built with the product's own flags: no `test-faults`, `worker-build --release` for site, edge, front, ops and
vault, and Workflows' `entry.mjs` and `move.mjs`. The SHA-256s below are `f1959d6d`'s first build, before any deploy,
until the rebuild replaces them:

| Module | SHA-256 |
| --- | --- |
| `site/index_bg.wasm` | `2a8f076fe19c8ae1b91ce3c831380191d25a4539281c73ac776a921bc24989e2` |
| `edge/index_bg.wasm` | `c890a4a6b577839f61d502dd8504009a976a2bad840f678a323b5e7de821ef44` |
| `front/index_bg.wasm` | `2b145ede4105d9917a9ae49a9d73ca9526d0b24d27156a7552046cd4e35833c0` |
| `ops/index_bg.wasm` | `80fa70da26cde792b11ecf4d0794421d2fa75b21bb102ecc8825f5c8d804084b` |
| `vault/index_bg.wasm` | `2d29942dc64cfa80aca429e21b83cb2722ccfbb2deaddd44f72d9d89e38e2094` |
| `workflows/entry.mjs` | `215bfa7fb7b551fa398610ceec84208a1bcdec9e3ef19dbb5a69386f8b2a9eaa` |
| `formats.txt` | `1f8fafb7ccf6f3343a6e4ad9495283a7bd3749b1e8219bc5b77de65f654bec4a` |

`install --release` compares each deployed module byte for byte, and every deploy tool builds again, so the folder
Ben signs is copied from the deploy tools' own outputs after step 2's deploys (README step 8), not from this build. A
module whose SHA-256 differs from the table is a deploy that built from other source; the thread stops and says so.

The thread runs `release build` with a throwaway key, because only `release.json` is signed and it names no key. Ben
then replaces `release.sig` with his own signature (command 2).

## Before the first command

Ben's CLI is built from R0's commit, which the rebuild names: `git checkout <R0 commit> && cargo build --release -p
graftyard`, then
`graftyard` below is `target/release/graftyard`. Every command runs in `~/graftyard-prod-keys`, which holds
`customer.key`, `release.key`, and each file the thread posts. The thread posts `install.toml` first; every command
reads it.

```bash copy Copy Setup
cd ~/graftyard-prod-keys
EDGE=https://graft-prod-edge.graftyard-m0-be2a.workers.dev
```

Until step 4's host cutover nothing answers on `git.graftyard.dev`, so every `--edge` is the edge script's
`workers.dev` URL.

## The commands, in order

| # | Thread posts first | Ben runs | Ben sends back |
| --- | --- | --- | --- |
| 1 | `genesis.unsigned` | `graftyard sign genesis.unsigned --out genesis.signed --key customer.key` | `genesis.signed` |
| 2 | `r0.tar` (unpack with `tar xf r0.tar`) | `openssl pkeyutl -sign -rawin -inkey release.key -in r0/release.json -out r0/release.sig` | `r0/release.sig` |
| 3 | `mint-key.request.json` | `graftyard import send mint-key.request.json --key customer.key --edge "$EDGE"` | `mint-key.request.sent.json` |
| 4 | `name-install.json` | `graftyard import send name-install.json --key customer.key --edge "$EDGE"` | `name-install.sent.json` |
| 5 | `placement-default.request.json` | `graftyard import send placement-default.request.json --key customer.key --edge "$EDGE"` | `placement-default.request.sent.json` |
| 6 | `claim.json` | `graftyard import send claim.json --key customer.key --edge "$EDGE"` | `claim.sent.json` |
| 7 | `account.json` (made from 6's id) | `graftyard import send account.json --key customer.key --edge "$EDGE"` | `account.sent.json`; `admin.pat` through the masked dialog |
| 8 | `bootstrap.request.json` | `graftyard import send bootstrap.request.json --key customer.key --edge "$EDGE"` | `bootstrap.request.sent.json` |
| 9 | `executor.json`, `r0/` re-copied if a deploy ran since 2 | see below | the output |
| 10 | — | see below | the output |
| 11 | — | see below | the output |

Commands 1 and 2 sign only. Commands 3 to 8 sign and send in one step and are refused 24 hours after signing
(`IMPORT_FRESH_MS`), so each runs the day the thread posts its file. Command 7's `account.json` carries `--site-admin`
and `--token-out admin.pat`, so the send also writes `admin.pat` on Ben's machine (mode 0600).

### 9. The vault

`vault init` deploys the vault Worker in the vault account from R0's `vault/` modules and writes its export token.
It reads `CLOUDFLARE_VAULT_API_TOKEN` and the vault account from Ben's shell. `vault-status.token` is the token
`graft-ops` reads the vault's `/status` with; Ben draws it here and gives the thread the same text through the masked
dialog, so it reaches the store as `graft-prod-vault-status-token`.

```bash copy Copy Vault Init
umask 077; openssl rand -hex 32 >vault-status.token
graftyard vault init --account "$CLOUDFLARE_VAULT_ACCOUNT_ID" --key customer.key --release r0 \
  --release-key release.pub --bucket graft-prod-vault --script graft-prod-vault --region enam \
  --edge "$EDGE" --status-token-file vault-status.token
```

It prints the vault's status URL. The thread puts it in `executor.json`'s `vault_status` and deploys `graft-ops`
again; when that deploy's `ops/` modules differ from R0's, the thread posts a new `r0.tar` and command 2 runs again.

### 10. R0 recorded

`install --release` reads every script's deployed modules back under `CLOUDFLARE_API_TOKEN` and the install
account, refuses unless each is R0's byte for byte, then records R0 and every site's `SiteRelease`.

```bash copy Copy Install Release
graftyard install --genesis genesis.signed --edge "$EDGE" --release r0 --executor executor.json --key customer.key
```

The thread then runs `graftyard seal --executor executor.json` (it signs nothing).

### 11. Formats

```bash copy Copy Enable Formats
graftyard vault token --key customer.key --holder operator --days 1 --out operator.token
graftyard release enable-formats --formats r0/formats.txt --token-file operator.token \
  --release-key release.key --key customer.key --edge "$EDGE"
```

It is rerun-safe and skips what is on. A write that needs a format just enabled can answer 503 for about 20 seconds.

Commands 9 and 10 need the account API on Ben's machine for that run: a short-lived token for each account, made in
the dashboard and deleted after, or the thread holds the customer key for those minutes. **That choice is Ben's**
(`m8-wp9-ben-steps.md`).

## Step 5: F406's read-backs on the first site day

After that day's `FormatsEnable` of F406's four formats (`build/BUILD-PLAN.md`, M8-WP9, "Formats and switches for the
first site day"), and before the throwaway account's delete, two reads, each with its pass line:

1. **The four formats are enabled in the `Release` view.** Ben writes `f406.txt` with the lines `16.8`, `17.9`,
   `18.36` and `20.17` (Names 0x10.8, Tokens 0x11.9, Authz 0x12.36, Identity 0x14.17, sorted as `formats.txt` is) and
   reruns command 11 with it. A rerun reads the group's entries, replays them against the anchor, and posts only what
   is not enabled (`cli/src/release.rs`, `enable_formats`). **Pass:** it prints `every format in f406.txt is enabled`
   and posts nothing.

   ```bash copy Copy F406 Read-Back
   printf '16.8\n17.9\n18.36\n20.17\n' > f406.txt
   graftyard release enable-formats --formats f406.txt --token-file operator.token \
     --release-key release.key --key customer.key --edge "$EDGE"
   ```

2. **The vault's purge brake is clear.** The thread reads the vault's `/status` with `GRAFT_PROD_VAULT_STATUS_TOKEN`
   (`docs/admin-guide.md`, the vault's status). **Pass:** `at` is under a minute old, `error` is absent, and
   `purges` is present with no `brake` key: each pass writes `purges` and sets `brake` only while the brake holds
   (`workers/vault/src/worker.rs`; `crates/release/src/status.rs`, `VaultPurges`). A `purges` missing altogether is a
   vault built before F406, which fails the read. With the brake set, no account delete is tried that day, and the release is Ben's
   (`graftyard vault purge --release-brake`).

## Step 2's sealed settings

The seal makes every variable and binding below final (`docs/admin-guide.md`, "What the seal checks, and what you
must choose before it"; F337). Each one is set where a document promises what it turns on, and left off only where no
document promises it.

| Setting | Script | Value | Why |
| --- | --- | --- | --- |
| `GRAFTYARD_INLINE_GC` | sites | `1` | SHARED's Retention row and the privacy policy promise force-pushed-away objects are deleted; F230 holds only with it |
| `GRAFTYARD_ARTIFACTS` | edge | `1` | The user guide keeps artifacts 90 days and serves `upload-artifact@v4` through the pin map; SHARED's `actions-artifacts` is T0 (v3) and T1 (v4) |
| `GRAFTYARD_ARTIFACTS_V4` | sites | `1` | The same v4 promise: without it no job message names `ResultsServiceUrl`, and only beside the edge's `GRAFTYARD_ARTIFACTS` |
| `GRAFTYARD_MIGRATIONS` | edge | `1` | `docs/ghes-migration.md` offers the REST migrations export and says it must be set before the seal; off, it can never be offered |
| `PLAN` | edge | `pro` | `graftyard.dev` is a Pro zone (100 MB body limit) |
| `EDGE_CAP_BYTES` | edge | `90000000` | The user guide and `docs/runbook-413.md` promise 90 MB on Pro; `deploy-edge.mjs` sets 80 MB unless overridden |
| `SSH_CAP_BYTES` | edge | unset (2 GB) | The user guide promises 2 GB over SSH unless set; step 4's 150 MB push fits |
| `--web` | edge | `web/dist/client` | The user guide's sign-in, settings and web pages; without it every web page is 404 |
| `slots` | ops | `DEPLOY_TOKEN`, `READ_TOKEN`, `MINT_WRAP_KEY` | The admin guide's Rotation runbook rotates these three only if both slots are bound before the seal |
| `SECRETS_WRAP_KEY_B` | ops | `graft-prod-wrap-key-b`, current slot 0 | The Rotation runbook's `SecretsWrapKey` row writes the idle slot, so slot B must be bound |
| `PAGES`, `TRAFFIC`, `PAGER_DEST`, `vault_status` | sites, edge, front, ops | `graft_prod_pages`, `graft_prod_traffic` | The admin guide's paging section and LR-5's pages |
| `SLO_STREAM` | edge | `graft_prod_slo` | `docs/legal/sla.md` and the admin guide read bad minutes with `graftyard slo query`; LR-7 (M8-WP7) reads production's stream |
| `--oidc` | sites | `<store>/graft-prod-` | The user guide serves cloud OIDC tokens from `/_services/token`; the binding is final once sealed |
| `--ssh` | sites, edge | the store's `SSH_HOST_KEY_A` and `_B` | `ssh.graftyard.dev` moves here in step 4 |
| `SHARD_INSTANCE`, `SHARD_WARM_HOURS` | sites | unset (`standard-2`, 1 h) | The cost plan's 50-developer tier; no document promises a warm shard |
| `--email` | sites, edge | `email.json` (`EMAIL_REPLY_KEY`), `GRAFTYARD_MAIL_FROM=notifications@mail.graftyard.dev`, `GRAFTYARD_REPLY_DOMAIN=reply.graftyard.dev` | The lead's decision (2026-12-20): FRAME's "transactional email in Milestone 7" asked for it, BF-80 and BF-81 passed, Email Sending is already in "Stack", and left off the sealed install would lose signup verification, password reset and notifications for good |
| `AUDIT_STREAM` | sites | unset | No document promises a customer an audit stream; the privacy policy's Basin row has no retention yet (a decision for Ben) |
| `RATE_LIMITS`, `PUSH_CAPS`, `MANAGED` | edge | unset | SHARED: GHES rate limits are off by default in self-hosted; push caps and managed rules are managed mode's |
| `graft-mcp` | front | off | The user guide's MCP line says "if the install runs it"; agents stay off at launch |
| `--insights`, `--insights-b`, `--edge-origin` | sites | `$STORE/graft-prod-INSIGHTS_APP_KEY_A`, `graft-prod-INSIGHTS_APP_KEY_B`, `https://git.graftyard.dev` | Both `InsightsAppKey` slots bound, so `graftyard apps rotate` (M8-WP12) can rotate the key after the seal: the consumer signs with the `Release` view's slot (`workers/site/src/insights.rs`, `app_jwt`). `--insights-b` needs `--insights`, which also sets `GRAFTYARD_INSIGHTS=1`, `GRAFTYARD_EDGE_ORIGIN` and the `global_fetch_strictly_public` flag. The consumer turns on from command 11 either way (32.48, in R0's `formats.txt`), and it moves a repository's cursor without a call until `graftyard-insights` is registered and installed there. No repository exists before command 11, so the variable sends no 32.48 command early |
| `slots` `INSIGHTS_APP_KEY` | ops | `graft-prod-INSIGHTS_APP_KEY_A`, `graft-prod-INSIGHTS_APP_KEY_B` | A `Rotate { InsightsAppKey }` probe reads the new slot through `graft-ops`' `INSIGHTS_APP_KEY_1` and checks the App lists it (`workers/ops/src/exec.rs`, `slot_value`); without the binding the rotation cannot pass its probe |
| `GRAFTYARD_OIDC_CLAIMS` (BF-73) and the other format-tied switches | sites | unset, on from command 11 | Each is on once the `Release` view holds its formats (`decisions/DECISIONS.md`, "`flags-follow-enabled`"; `workers/site/src/actions.rs`, `oidc_claims`, needs 21.8, which R0's `formats.txt` lists). Command 11 enables 21.8, so every run after it records its actor (`RunActor`) for F415's run lists and tokens, and the edge's dispatch names the actor from its own view (F247). Set to `1` at install, a site would send 0x15.8 before command 11 enables it, which SHARED's rule 2 forbids. No run starts before command 11 |

The thread runs these with `STORE` (the account's one Secrets Store), `GIT_IMG` and `SSH_IMG` (the digest-pinned
images from step 1), and `RSP` (the run-service public key, hex). `hostkeys.json` is graft-m3f's edge `SSH_HOST_KEYS`
verbatim (`tests/m8/wp2/m3fstate.sh`), so the edge announces the same slots.

```bash
# Sites (README step 4; again with --ops graft-prod-ops after graft-ops exists)
node workers/site/deploy.mjs sites.json --anchor install.toml --image "$GIT_IMG" \
  --export-bucket graft-prod-export --var GRAFTYARD_HOST=git.graftyard.dev \
  --run-key "$STORE/graft-prod-run-service-key" --pages graft_prod_pages \
  --ssh "$STORE" --ssh-image "$SSH_IMG" --edge graft-prod-edge --oidc "$STORE/graft-prod-" \
  --var GRAFTYARD_INLINE_GC=1 --var GRAFTYARD_ARTIFACTS_V4=1 \
  --email email.json --var GRAFTYARD_MAIL_FROM=notifications@mail.graftyard.dev \
  --var GRAFTYARD_REPLY_DOMAIN=reply.graftyard.dev \
  --insights "$STORE/graft-prod-INSIGHTS_APP_KEY_A" --insights-b graft-prod-INSIGHTS_APP_KEY_B \
  --edge-origin https://git.graftyard.dev
# Edge (README step 5's last deploy; again with --ops graft-prod-ops)
node tests/m1/integ/deploy-edge.mjs sites.json graft-prod-edge --anchor install.toml \
  --genesis-signed genesis.signed --ssh hostkeys.json --var HOST=git.graftyard.dev --var RUN_SERVICE_PUBLIC="$RSP" \
  --var PLAN=pro --var EDGE_CAP_BYTES=90000000 --var GRAFTYARD_ARTIFACTS=1 --var GRAFTYARD_MIGRATIONS=1 \
  --export-bucket graft-prod-export --pages graft_prod_pages --traffic graft_prod_traffic \
  --slo-stream "$(cat slo-stream.id)" --web web/dist/client \
  --email email.json --var GRAFTYARD_MAIL_FROM=notifications@mail.graftyard.dev
# graft-ops: both SecretsWrapKey slots bound, slot 0 current
node workers/ops/deploy.mjs graft-prod-ops "$STORE" graft-prod-mint-key graft-prod-wrap-key-a graft-prod-wrap-key-b 0 \
  --executor executor.json
```

`executor.json` adds, beside README step 6's fields:

```json
"pages": "graft_prod_pages", "pager_dest": "PAGER_DEST", "traffic": "graft_prod_traffic",
"vault_status": {"url": "<command 9's URL>", "token": "graft-prod-vault-status-token"},
"slots": {"DEPLOY_TOKEN": ["graft-prod-deploy-token", "graft-prod-deploy-token-1"],
          "READ_TOKEN": ["graft-prod-read-token", "graft-prod-read-token-1"],
          "MINT_WRAP_KEY": ["graft-prod-mint-key", "graft-prod-mint-key-1"],
          "INSIGHTS_APP_KEY": ["graft-prod-INSIGHTS_APP_KEY_A", "graft-prod-INSIGHTS_APP_KEY_B"]}
```

Before the first site deploy, the thread runs `graftyard apps init --host git.graftyard.dev --store "$STORE"
--secret-prefix graft-prod- --out apps`, which writes the Apps' keys to the store, `graft-prod-INSIGHTS_APP_KEY_A`
among them, and `apps/apps.json` (public halves only). It then writes `graft-prod-INSIGHTS_APP_KEY_B` as a placeholder:
`apps rotate` needs `graftyard-insights`' App id, which its `ClaimSlug` answers only once the edge is up, after this
deploy, and a binding to a missing secret may fail the deploy [unverified, `workers/site/deploy.mjs`]. The consumer
signs with slot 0 until a `Rotate` switches it, and only that `Rotate`'s probe reads slot 1. The first rotation's `graftyard apps rotate --secret InsightsAppKey --slot 1 --store "$STORE" --app-id <id> --out apps` writes
the real key over it.

Slot 1 of the deploy token, read token and mint key holds a placeholder until a `Rotate` writes a real value: only a
`Rotate`'s probe reads an idle slot, and it pages rather than switch to a value that does not work
(`workers/ops/src/exec.rs`, `slot_value`) [code read]. `graft-prod-wrap-key-b` is a real key (`{"slot": 1, "key": ...}`),
because `/wrap` and `/unwrap` parse both bound slots (`wrap_keys`). The SLO stream, its R2 Data Catalog sink and its
pipeline are created as `tests/m7/wp12/gcon.sh` creates m2b's, named `graft_prod_slo`, `graft_prod_slo_sink` and
`graft_prod_slo_pipe`, into bucket `graft-prod-slo`; `slo-stream.id` holds the stream's id. Before the site deploy,
`node deploy/actions-oidc/oidckey.mjs "$STORE" A --sites sites.json --prefix graft-prod-`, then `B --active A`, write
both `ActionsOidcKey` slots; step 7's `oidc bic-rule` and `oidc check` run after the host cutover (step 4). v4
artifacts by tag also need the `graftyard-actions` org with the forks pushed (`tests/m4/wp3/bf76/build-forks.sh`), a
step after the seal that changes no setting.

### Email on graftyard.dev

`email.json` is `{"EMAIL_REPLY_KEY": "<64 hex digits>"}`, drawn by the thread with `openssl rand -hex 32` into a 0600
file, and the same file goes to the sites and the edge, since both sign and check reply addresses. `GRAFTYARD_EMAIL`
stays unset: the sites' switch turns on from the view once command 11 enables 32.41 and 20.5, both in R0's
`formats.txt`, and the edge serves mail once 20.5 is enabled and the key is bound (`workers/edge/src/mail.rs`,
`enabled`). Mail links name `GRAFTYARD_HOST`, so they open only after step 4's host cutover.

The zone needs three changes, all on subdomains, made by the thread under `CLOUDFLARE_API_TOKEN` in step 2's window
after the edge deploy. The account token holds Email Sending Write, Email Routing Rules Write and Zone Settings Write
[measured, `GET accounts/<id>/tokens/<id>`, 2026-12-20]. They follow BF-80's and BF-81's setup on this same zone
(`tests/m7/results/m7-wp9-bf80.md`, "Zone setup"), without its test-only sink on `mail.`:

1. **Sending on `mail.graftyard.dev`:** `POST zones/<zone>/email/sending/subdomains` with
   `{"name": "mail.graftyard.dev"}`. Cloudflare adds and locks MX and SPF on `cf-bounce.mail.graftyard.dev` and DKIM at
   `cf-bounce._domainkey.mail.graftyard.dev`, and `_dmarc.mail.graftyard.dev` `v=DMARC1; p=reject;` because none
   exists [doc: Cloudflare Email Service, "Domain configuration", Sending records]. `p=reject` stays: Email Sending is
   the only sender for `mail.`, and BF-80's forged-header probes show Cloudflare's SMTP refuses a `From` that is not the
   onboarded domain.
2. **Routing on `reply.graftyard.dev`:** `POST zones/<zone>/email/routing/dns` with `{"name": "reply.graftyard.dev"}`,
   then `PUT zones/<zone>/email/routing` with `{"support_subaddress": true}`, because notices carry
   `Reply-To: reply+<token>@reply.graftyard.dev` (`crates/git/src/email.rs`). It adds and locks MX on `reply.`, and
   Routing's own apex records: MX to `route1` to `route3.mx.cloudflare.net`, SPF `v=spf1
   include:_spf.mx.cloudflare.net ~all` and DKIM at `cf2024-1._domainkey` [doc: "Domain configuration", Routing
   records; `m7-wp9-f215.md`, "Teardown", found all three after BF-81's run]. Mail to an apex address then meets
   Cloudflare's MX and, with no rule for it, is refused "Address does not exist".
3. **The rule:** `POST zones/<zone>/email/routing/rules` with matcher `{"type": "literal", "field": "to", "value":
   "reply@reply.graftyard.dev"}` and action `{"type": "worker", "value": ["graft-prod-edge"]}`; the edge's
   `#[event(email)]` handler posts the reply.

**No existing mail on graftyard.dev changes.** Read on 2026-12-20, the zone holds no DNS record of any type, Email
Routing is `unconfigured` with only its disabled catch-all, no sending subdomain exists, and public DNS answers no MX
or TXT at the apex and NXDOMAIN for `_dmarc.`, `mail.` and `reply.` [measured, Cloudflare API and DoH]. With no MX
and no A record at the apex, no address on graftyard.dev receives mail today, so Routing's apex MX replaces nothing
(no error 2008), its SPF is new rather than merged, and subaddressing is a zone setting no other rule uses. Nothing
needs a dashboard click. Teardown follows `deploy/install/README.md`, Teardown step 5.

**The apex lock is accepted.** Cloudflare's API has no way to route a subdomain alone: `POST email/routing/dns`
"Enable[s] your Email Routing zone", and Routing's MX, SPF and DKIM go on the root domain [doc: Email Routing API,
"Enable Email Routing"; "Domain configuration", Routing records], as F215's teardown found after BF-81's
`{"name": "reply.<zone>"}` call. So **any future mailbox on graftyard.dev, such as `security@` or `legal@` for the
legal documents' contact addresses, comes through an Email Routing rule** (forward to a verified destination address,
or a Worker), never another provider's MX, which would need Routing disabled and would drop `reply.`.

**Production has the whole quota.** On 2026-12-20 no deployed version of the account's 43 scripts binds `send_email`
or sets a mail variable, neither zone has a sending subdomain or an enabled routing rule, and the account has no
destination address; graft-m7e's mail setup was torn down with it (`m7-wp9-bf81.md`, "Teardown") [measured, Cloudflare
API]. The per-day number and the request-an-increase step are in `docs/on-call.md`, "Email Sending's daily quota".

**Sending quota.** The account's Email Sending quota is 200 messages a day to arbitrary recipients, shared with the
test installs (`GET accounts/<id>/email/sending/limits`, 2026-12-20, 0 sent). Cloudflare raises it with reputation;
if launch traffic nears it, Ben requests an increase under **Settings > Limits** [doc: Email Service, "Limits"]. A
send over the quota fails with `E_DAILY_LIMIT_EXCEEDED`, which `send_failure` holds (`crates/git/src/email.rs`), so
notices wait and go out once the quota allows, as BF-80's blocked sends did; an account mail from the edge (a verify or
reset link) is logged and lost, and the person asks again (`workers/edge/src/mail.rs`, `send_account`).

## Masked-dialog secrets

The thread opens one masked dialog per name, and never prints a value.

| Amp secret | From | Ends up |
| --- | --- | --- |
| `GRAFT_PROD_PAGER_DEST` | Step 0, item 1 | `graftyard alerts init --dest @<file> --store <store>`, which writes the store's `PAGER_DEST` |
| `GRAFT_PROD_VAULT_STATUS_TOKEN` | Command 9's `vault-status.token` | Store secret `graft-prod-vault-status-token` |
| `GRAFT_PROD_ADMIN_PAT` | Command 7's `admin.pat` | Step 2's smoke push, clone and PR |

The thread draws and stores the rest itself, each in the account's one Secrets Store from a 0600 file on stdin:
`graft-prod-run-service-key`, `graft-prod-deploy-token`, `graft-prod-read-token`, `graft-prod-wrap-key-a`,
`graft-prod-wrap-key-b`, `graft-prod-mint-key`, the three idle slots `graft-prod-deploy-token-1`,
`graft-prod-read-token-1` and `graft-prod-mint-key-1`, `apps init`'s keys under `graft-prod-` with the placeholder
`graft-prod-INSIGHTS_APP_KEY_B`, and `oidckey.mjs`'s `graft-prod-ACTIONS_OIDC_KEY_A` and `_B`. `genesis` writes `graftyard-<install>-drain-0` and `graftyard-<install>-executor-0`.

## Names

| Resource | Name |
| --- | --- |
| Sites | `graft-prod-site-a` (enam), `graft-prod-site-b` (weur), `graft-prod-site-c` (apac); spares `graft-prod-spare-<region>` |
| Edge, front, ops, Workflows | `graft-prod-edge`, `graft-prod-front`, `graft-prod-ops`, `graft-prod-workflows` |
| Vault | bucket and script `graft-prod-vault`, in the vault account |
| Images | `graft-prod-gitshard`, `graft-prod-sshfront` |
| Analytics Engine datasets | `graft_prod_pages`, `graft_prod_traffic` |
