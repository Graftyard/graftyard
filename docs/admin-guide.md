# Admin guide

This guide is for the operator of a BYOC or self-hosted Graftyard install: someone who holds the customer key, the
Cloudflare accounts, and the pager. It covers installing, the seal, shipping releases, the vault and lifeboat,
restore, repository repair, paging, and the revocation and rotation runbooks that `design/DESIGN.md`, "Install
operations", names.

Graftyard is not ready for production use (`README.md`, "Status"). Parts of the install still need tools that only the
test harnesses have; each such step is marked **Gap**, with what the harness does today.

## Concepts you need first

- **Install.** One Cloudflare account holds three site scripts (one per region), their spares, the edge, `graft-front`,
  `graft-ops`, and a Workflows script. A vault account and, for hosted runners, a runner account sit beside it.
  `install.toml`, which `graftyard init` writes, records the install's id, mode, host, and accounts. Every CLI command
  reads it (`--config`).
- **Customer key.** An Ed25519 key you keep offline. It signs the genesis, `Keys`, `Halt`, `Resume`, `Abort`,
  `SiteLost`, restores, imports, and repository resets (`design/DESIGN.md`, "Install operations", Keys). Make it with
  `openssl genpkey -algorithm ed25519 -out customer.key` and `openssl pkey -in customer.key -pubout -out customer.pub`.
  Every `--key` flag takes this PEM file or a 64-hex-digit seed.
- **Release key.** Signs releases. BYOC gets the vendor's public half. Self-hosted holds both halves, because it signs
  its own releases.
- **The `Release` group.** A signed log of install-level entries: the genesis, keys, release uploads, intents, site
  modes, format enables. `graft-ops` executes what it says. Every entry binds the digest of the one before it, so a
  post with a stale digest answers 409 naming the current one; `graftyard sign --prev <digest>` rebinds and re-signs.
- **Sealed.** After `graftyard seal`, the deploy tools refuse the install, and only `graft-ops` creates script
  versions. Nothing adds or changes a binding or a variable after the seal (`decisions/OPEN-QUESTIONS.md`, F337), so
  everything in "What the seal checks" below is final.

## Installing BYOC or self-hosted

`deploy/install/README.md` is the step-by-step runbook and is the authority for the order. This section adds what that
runbook assumes and corrects it where it lags the CLI.

### What you need

- An install account with Workers Paid, Containers and R2 on, and the container vCPU quota request filed on day 0.
  A separate vault account. A separate runner account if you want hosted runners. `graftyard init` refuses any two
  that are the same.
- A zone on Pro or higher for the install's host. The host may not be or end in `github.com`, `ghe.com`, or
  `localhost` (`design/SHARED.md`, "Hostnames and endpoints"). Pushes over the plan's body limit fail; see the
  [413 runbook](runbook-413.md).
- One install per zone. `deploy/install/` owns the zone's rate limiting rules as a whole: a zone has one
  `http_ratelimit` ruleset, which Terraform names "graftyard rate limits" whatever your prefix, and a Pro zone allows
  only the two rules one install uses, so a second install's `terraform apply` would replace the first's rules
  (`decisions/OPEN-QUESTIONS.md`, F370). Give each install its own zone.
- About $2 of usage for the first install, most of it once: `graftyard install` creates 4,096 Durable Object groups
  (`deploy/install/README.md`, "Before you start").
- `CLOUDFLARE_API_TOKEN` (install account), `CLOUDFLARE_VAULT_API_TOKEN` (vault account) and, for hosted runners,
  `CLOUDFLARE_RUNNER_API_TOKEN`, each with the permissions `deploy/install/README.md`, "Before you start", lists, plus
  `CLOUDFLARE_ACCOUNT_ID` for the Node deploy tools.
- Terraform 1.7 or later, Rust with `worker-build`, Node 24 or later with Wrangler (`npx --prefix tests/m0 wrangler`), Docker
  for the git shard image, Python 3, and `cargo build --release -p graftyard` for the CLI.

### The order

0. Build the site and vault Workers, push the git shard image, find the account's Secrets Store, and store the
   run-service key (`deploy/install/README.md`, step 0).
1. Terraform creates the zone, buckets, queues, rate rules and custom domains (`deploy/install/`, `example.tfvars`).
2. `graftyard init --account <id> --zone <host> --customer-key customer.pub --mode self-hosted --vault-account <id>
   [--runner-account <id>]`. Use `--mode byoc` for BYOC. It creates nothing in Cloudflare.
3. Run `graftyard sites add --script <name> --region <region> --image <image>` for each of the three sites and
   `graftyard sites add-spare --prefix <spare prefix> --regions <r1,r2> --image <image>` for the spares, with the
   digest-pinned image from step 0. Write `sites.json` from the last spare's `GRAFTYARD_SITES` variable.
4. Deploy the site scripts with `node workers/site/deploy.mjs <sites.json> --anchor install.toml ...` as
   `deploy/install/README.md` step 4 shows.
5. `graftyard genesis --out genesis.unsigned --release-key release.pub` (BYOC adds `--vendor-key vendor.pub`). It
   writes the drain and executor private keys into the account's Secrets Store and keeps no copy. Sign it
   offline with `graftyard sign genesis.unsigned --out genesis.signed --key customer.key`, deploy the edge, then
   `graftyard install --genesis genesis.signed --edge https://<edge>.<workers subdomain>.workers.dev`. The host
   serves nothing until step 6's second Terraform apply, so until then every `--edge` is the edge's `workers.dev` URL.
6. Write `graft-ops`' secrets and its executor file, send `mint-key rotate`'s `PutVerifyingKey` request, deploy
   Workflows, `graft-ops` and `graft-front`, redeploy the sites and edge with `--ops`, and apply Terraform again for
   the host's custom domain, all as `deploy/install/README.md` step 6 shows.
7. Operator-CLI resources: `graftyard oidc bic-rule`, `graftyard oidc check`, optionally `graftyard ssh spectrum`,
   `graftyard vault init` (with step 8's R0 folder), `graftyard runners init` for hosted runners only, `graftyard
   admin name-install`, and the first site admin (below).
8. Build R0 from the deployed modules and record it: `graftyard install --genesis genesis.signed --edge
   https://<host> --release r0 --executor executor.json --key customer.key`. It reads every deployed script back and
   refuses unless each matches the folder byte for byte. See "Building a release folder".
9. `graftyard seal --executor executor.json` (add `--no-actions` only for an install that will never run Actions).
10. Enable R0's formats, so pull requests, Actions and the rest of what R0 can do turn on. A new install enables only
    format 32.1 (pushes and clones) until you do; until then a REST `POST /pulls` answers 404, and other writes,
    gh's GraphQL pull request create among them, answer 503 naming the format they need. See "Enabling a format".

### Where `deploy/install/README.md` lags the CLI

- **`vault init`'s status token.** Pass `--status-token-file` so `graft-ops` can read the vault's status; without it
  the vault has no status route and nothing pages when it stops.
- **`alerts init` does not create a Workers Logs alert.** It tests your destination and writes it as `PAGER_DEST` into
  the Secrets Store you name: `graftyard alerts init --dest @dest.json --store <store id>`. Paging works only if
  `graft-ops` is deployed with `"pages"` and `"pager_dest"` in its executor file, and every site, the edge, and
  `graft-front` with `--pages <dataset>`. All of these are bindings, so they must be in place before the seal. See
  "Paging" below.
- **`admin bootstrap` takes flags**: `--account <id> --link-out <file>`. See "The first site admin".
- **`placement set default` comes before the first account.** It records `default_placement` in `install.toml`, the
  record every account `admin account` and `import ghes` create gets. Genesis already wrote the install account's own
  record, so it sends nothing.

### Secrets `graft-ops` needs before its deploy

An account holds one Secrets Store, and every install in the account shares it (`decisions/OPEN-QUESTIONS.md`, C25).
`graftyard genesis` uses the existing store, or creates `graft-ops-<install>` when the account has none; find its id
with `npx --prefix tests/m0 wrangler secrets-store store list --remote`. Give every secret you write a name that starts
with your script prefix, such as `graft-deploy-token`, so two installs never share a name. Write each with Wrangler,
which reads `CLOUDFLARE_API_TOKEN`, the value on stdin from a 0600 file, never on the command line: `npx --prefix
tests/m0 wrangler secrets-store secret create <store id> --name <name> --scopes workers --remote <value-file`.

| Secret | Value | Bound as |
| --- | --- | --- |
| Deploy token | A token with only Workers Scripts Edit, Containers Edit, and Secrets Store Edit | `deploy_token` in the executor file |
| Read token | Workers R2 Storage Read, Account Analytics Read, Workers Scripts Read, and Workers Containers Read | `read_token` (or `slots`) |
| Drain and executor keys | Written by `graftyard genesis` as `graftyard-<install>-drain-0` and `graftyard-<install>-executor-0`, `<install>` being install.toml's `install` in lower case | `drain_key`, `executor_key` |
| `SecretsWrapKey` slot A | JSON `{"slot": 0, "key": "<64 hex>"}` | the fourth argument of `workers/ops/deploy.mjs` |
| `MintWrapKey` | The text `graftyard mint-key rotate --kid 1 --secret-out <file>` writes | the third argument of `workers/ops/deploy.mjs` |
| Run-service key | A 32-byte Ed25519 seed in hex, drawn with OpenSSL in `deploy/install/README.md` step 0; its public half goes to the edge as `RUN_SERVICE_PUBLIC` | the sites' `--run-key <store id>/<name>` |

`mint-key rotate` also writes the `PutVerifyingKey` request for `tokens:0`, which must commit before anything verifies
a token signed with that key. Send it with `graftyard import send mint-key.request.json --key customer.key --edge
<edge URL>`, the edge's `workers.dev` URL until the host serves.

Without the read token's Workers Containers Read, the vCPU alarm pages a 403 every minute
(`decisions/OPEN-QUESTIONS.md`, F279).

### Building a release folder

`graftyard install --release`, `vault init`, `vault upgrade`, and every release roll take a release folder. `graft-ops`
expects the same layout in the release bucket, one prefix per release:

```
<label>/release.json   {"files": [{"name": "...", "sha256": "..."}], "label": "..."}, every other file listed
<label>/release.sig    the raw 64-byte Ed25519 signature of release.json under the release key
<label>/formats.txt    the formats this release reads, one family.version per line
<label>/site/ edge/ front/ ops/ workflows/ vault/   each tool's build output
```

The release id R is the SHA-256 of `release.json`. `graftyard release build` writes and signs the folder from each
script's build:

```
graftyard release build --label r0 --key release.key --out r0 --formats workers/site/formats.txt \
  --build site=b/site --build edge=b/edge --build front=b/front --build ops=b/ops \
  --build workflows=b/workflows --build vault=b/vault
```

`release build` lists every file in each `--build` folder, and `install --release` refuses any listed module that is
not deployed, so give it fresh folders holding only the modules each tool uploaded, never the build folder itself
(`worker-build` also writes `package.json` and `.gitignore` there):

| Folder | Copy | From |
| --- | --- | --- |
| `site/` | `index.js`, `index_bg.wasm` | `workers/site/build`, which `workers/site/deploy.mjs` writes |
| `edge/` | `index.js`, `index_bg.wasm` | `/tmp/edge-prod-<edge script>`, which `tests/m1/integ/deploy-edge.mjs` writes for a product build |
| `front/`, `ops/` | `index.js`, `index_bg.wasm` | `workers/front/build`, `workers/ops/build` |
| `workflows/` | `entry.mjs`, `move.mjs` | `workers/workflows/`, plain JavaScript |
| `vault/` | `index.js` renamed `entry.js`, and `index_bg.wasm` | `workers/vault/build` (`worker-build --release --out-dir build`); `vault init` refuses a release with no `vault/entry.js` |

`deploy/install/README.md`, step 8, has the copy commands. R0 must hold the very files the deploy tools uploaded,
because `install --release` compares every module byte for byte: copy from the builds the last deploys made, and copy
again after any redeploy. `workers/site/formats.txt` is every format the site build reads, and a site test fails when
it falls behind the code. A BYOC operator gets the folder from the vendor; a self-hosted operator signs with their own
release key.

### The first site admin

A site admin is an admin of the install account's own org, account 1 (`workers/edge/src/enterprise_admin.rs`,
`site_admins`). Name that org first:

```
graftyard admin name-install --login <login>
graftyard import send name-install.json --key customer.key --edge https://<host>
```

Then create the person's account in two runs, because the login claim assigns the account id:

```
graftyard admin account --login <their login> --out claim.json
graftyard import send claim.json --key customer.key --edge https://<host>
# claim.sent.json's outcomes[0].ok.out.Account is the new id
graftyard admin account --login <their login> --id <id> --site-admin --token-out admin.pat --out account.json
graftyard import send account.json --key customer.key --edge https://<host>
```

The second run writes the signup's rows, opens the account, makes it an admin of the install account's org, and with
`--token-out` draws a personal access token whose text goes only to that file (mode 0600). `--scopes
repo,workflow,admin:org,site_admin` stores the token with named classic scopes, which needs Tokens format 17.6 enabled;
without `--scopes` the token acts as `repo` and no classic scope limits it. The person can now use git, gh and the
API with the token, and create other users with `POST /api/v3/admin/users`.

For a browser session, draw a one-time sign-in link:

```
graftyard admin bootstrap --account <id> --link-out link.secret
graftyard import send bootstrap.request.json --key customer.key --edge https://<host>
```

The person opens `https://<host>/login/oauth/link`, pastes the link, and is signed in with a session cookie, then lands
on `/`, the web app's home. That page needs the web build on the edge (`--web`); without it `/` answers "Not Found"
although the sign-in worked. The link works once and lives 15 minutes from its commit. Every sign-in method admits it, so it also recovers a site admin
when SAML, OIDC or LDAP is down.

Once a site admin exists, they choose the sign-in method with `PUT /api/graftyard/v1/admin/instance-auth`
(`{"type": "builtin"}`, `"oidc"`, `"saml"`, or `"ldap"`), and put Cloudflare Access in front of the console with
`graftyard admin access --account <id> --host <host> --email <address>`. If you set an OIDC client secret before
Authz 0x12.29, rotate it at your identity provider and set it again ("Upgrade notes" below).

## What the seal checks, and what you must choose before it

`deploy/install/README.md`, "What the seal checks", lists every binding and variable the seal requires. Choose these
before you seal too, because nothing changes them afterwards:

- Paging: `PAGES` on every script, `TRAFFIC` on the edge, and `pages`, `pager_dest`, `traffic`, `vault_status` and
  `runners_status` in the executor file.
- `slots` in the executor file, if you want `Rotate` for the deploy token, read token, or `MintWrapKey`. Without both
  slots bound, those secrets cannot rotate after the seal. For the MCP and Insights App keys and the MCP client secret,
  run `graftyard apps rotate --slot 1` for each before the seal, so slot B exists, then bind it: `MCP_APP_KEY`,
  `MCP_CLIENT_SECRET` and `INSIGHTS_APP_KEY` in `slots`, `graft-mcp`'s `--client-secret-b`, and the sites'
  `--insights-b <prefix>INSIGHTS_APP_KEY_B`. Each first rotation is then a `Rotate` to slot 1 and a `--retire`.
- The edge's `PLAN` (`pro`, `business`, or `enterprise`), `EDGE_CAP_BYTES`, and, with SSH on, `SSH_CAP_BYTES` (one
  push through the SSH front, 2 GB unless set).
- The web assets (`--web` on the edge deploy).
- Features with no format: the sites' `GRAFTYARD_ARTIFACTS_V4` and `GRAFTYARD_INLINE_GC`, the edge's
  `GRAFTYARD_ARTIFACTS` and `GRAFTYARD_MIGRATIONS` (the REST migrations export).
- SSH (`--ssh` on the site and edge deploys) and email (`--email`).

## Shipping a release: site days and the release roll

Every new script version, including a changed secret binding, variable, or container config, ships as a signed
intent that `graft-ops` executes (`design/DESIGN.md`, "Install operations", Site day and Release roll). `graft-ops`
runs every 5 minutes and takes the next action each time.

1. The release service (or, self-hosted, you) puts the signed release folder into the release bucket. `graft-ops`
   verifies it, uploads every script as a version, and commits `ReleaseUploaded`.
2. You run `graftyard release roll <R> --entries <pages.json> --key <intent key>`. It signs and submits the next
   intent that has not finished, one at a time. Rerun it after each `IntentDone`. Pass `--vault-account`,
   `--vault-release` and `--release-key` so it also upgrades the vault Worker at the end; without them it prints the
   vault step as owed, which you then run as `graftyard vault upgrade`.
3. The order is: each member site's `SiteDay`, one a day (drain, 1%, 10%, 50%, 100%, undrain, then a first day at 1%
   lead); each spare's day; the Workflows day; `EdgeRoll`, `OpsRoll`, `FrontRoll`, `McpRoll`; the vault; then a
   `ContainerDay` for each site whose images changed. Each forward step dwells 2 hours by default and is gated on the
   new version's apply lag, exceptions, ack rate, and step-downs against the old one. A breach runs the intent's
   pre-signed rollback with no human.

`--entries` is the `Release` group's committed entries. Write the file with an install-scoped export token, which the
customer key signs offline:

```
graftyard vault token --key customer.key --holder operator --days 1 --out operator.token
graftyard release entries --token-file operator.token --edge https://<host> --out entries.json
```

`release entries` checks every entry against your trust anchor before it writes the file, and prints the last
digest, which `release entry --prev` takes. The same file serves `release entry --entries` and `leave-evaluation`.
Revoke the token's `jti` when you are done with it, as for any export token.

### Enabling a format

A release that writes a new record format writes it only after the `Release` group enables it, once every site, spare,
and registered lifeboat reports a release that reads it (`design/SHARED.md`, "Record formats and the two-release
rule"). On a new install, once `install --release` recorded R0 and you sealed, enable every format R0 reads in one
command, with an install-scoped export token to read the group:

```
graftyard vault token --key customer.key --holder operator --days 1 --out operator.token
graftyard release enable-formats --formats r0/formats.txt --token-file operator.token --release-key release.key \
  --key customer.key --edge https://<host>
```

It posts one `FormatsEnable` per format not yet enabled, in the file's order, and stops before any format a site,
spare or lifeboat does not read yet. Rerun it after a failure; it skips what is on. After a later release, run it
again with that release's `formats.txt` once every site reports the release.

To enable one format by hand, build it as an entry:

```
echo '{"FormatsEnable": {"format": "20.2", "release_key": "release.key"}}' > fe.json
graftyard release entry fe.json --out fe.unsigned --prev <last digest> [--entries entries.json]
graftyard sign fe.unsigned --out fe.signed --key customer.key
graftyard release post fe.signed --edge https://<host>
```

The spec's `release_key` is the release key's private half, so only a self-hosted operator, or the vendor with you,
can build one. Formats 16.3 and 17.3 (audit) also need `--entries`, which checks the edge's release reads them first.
Features tied to formats turn on by themselves once their formats are enabled (`decisions/DECISIONS.md`,
"`flags-follow-enabled`"), including Actions' `push` and `pull_request` triggers and the activity feed.

### A drained site, a lost site, and a spare

- `graft-ops` drains a site on its own when both other sites see it burning its error budget, and undrains it when it
  recovers. A site a human drained (a `SiteMode` signed by an intent key) is undrained only by a human: sign
  `{"SiteMode": {"site": <n>, "mode": "Normal"}}` with the same kind of key and post it.
- A site lost for good: sign `{"SiteLost": {"site": <n>}}` with the customer key and post it. `graft-ops` signs
  `ReplaceMember` onto the spare and starts one Workflow per group. Once the site is back and healthy for 24 hours,
  sign `{"Intent": {"intent": {"RestorePlacement": {"site": <n>}}}}` to move groups home.

### Moving an owner to another placement

An owner that has a record moves with `graftyard placement set <account id> <name> --sites <...> --move`, which writes
a `MovePlacement` request. Send it with `graftyard import send <file> --key <customer key> --edge <url>`. Once it
commits, the `Audit` consumer on the owner's `Names` shard moves each of the owner's groups about a minute later and
then clears the move, so the install's site scripts must run with the consumer on (`GRAFTYARD_AUDIT`, or its formats
enabled). An owner with many repositories moves over several alarms: each moves groups for about a minute and the next
resumes where it stopped.

Only a move that keeps every site of the current record, with its member kind, and keeps the home is taken today, such
as `solo` to `tri` on the same home site. Any other answers `NeedsCopy` with the reason in `import send`'s output,
because nothing copies an owner's packs, Actions data, and migration archives between buckets yet
(`decisions/OPEN-QUESTIONS.md`, F423). `NoRecord` means the owner has no record yet: send `placement set <id>` without
`--move`. `Unchanged` means the owner already has that record.

## The vault

The vault is a Worker in its own account that pulls the install's change feed and copies every chain's entries and
packs into a bucket with 35-day lock rules (`design/DESIGN.md`, "Install operations", Vault). It is required in every
mode.

- Create it with `graftyard vault init` (flags above). It mints an install-scoped export token signed by the customer
  key and stores it only as the Worker's secret.
- Upgrade it with `graftyard vault upgrade --account <id> --release <folder> --release-key release.pub`, or let
  `release roll` do it.
- Read export tokens for other tools with `graftyard vault token --key customer.key --scope install --out <file>`
  (also `owner:<id>` or `repo:<id>`).
- The vault account's token can remove the lock rules and delete every object. Keep it away from the install's
  operators.
- **Account purges reach the vault 35 days late.** The vault erases a purged account's chains only after the install
  has answered 404 for them for 35 days, and compacts its `feed/` objects into per-chain `entries/` objects once their
  lock ends (`decisions/DECISIONS.md`, "`vault-purge`", "`vault-compact`"). More than 20 purges in a week (or 5% of the
  chains it holds) stop every erasure and page `vault purge brake`. If the purges are real, the customer releases it
  with the vault account's token:

  ```
  CLOUDFLARE_VAULT_API_TOKEN=... graftyard vault purge --account <vault account> --bucket <vault bucket> --release-brake
  ```

  Each paused purge then waits its own 35 days. If they are not real, do not release it: treat the install as
  compromised and restore from the vault (below).

## The lifeboat

A lifeboat is a read-only copy of the install on your own hosts, running workerd, for when Cloudflare is down
(`design/DESIGN.md`, "Install operations", Lifeboat). Two hosts are recommended for BYOC and self-hosted.

1. On the host: `graftyard lifeboat init --host <lifeboat host> --key customer.key --dir <dir> --genesis genesis.signed`.
   It makes the host's key and registers it with a customer-signed `LifeboatAdd`.
2. Put `feed.json` in `<dir>`: `{"FEED_URL", "FEED_BUCKET", "FEED_KEY_ID", "FEED_SECRET", "FEED_REGION"}` for an R2
   token that can only read the export bucket.
3. `graftyard lifeboat bundle --dir <dir> --builds <release builds> --release <R> --state <state dir> --out <out>
   [--git <lifeboat-git build> --git-data <dir> --blob-root <dir>] [--tls-key <pem> --tls-chain <pem>]`, then run the
   `start.sh` it writes beside `graft-blob`.
4. Use disks that honor cache flushes. `start.sh` refuses to start with an open-file limit under 65,536 (or 4 per
   chain), with under 3 times the repository bytes free for git, or with a different workerd than the release pinned.
   A workerd version change starts from a fresh state directory.
5. Developers opt in with `graftyard lifeboat enroll` (see the [user guide](user-guide.md)).
6. Retire a host with `graftyard lifeboat remove --host <host> --key customer.key`. A lifeboat that sends no decoder
   report for 7 days pages, and a registered lifeboat that runs an old release blocks every format enable.

The lifeboat alarms in its own log when its lag passes 5 minutes or a pack stays unserved for an hour. These are log
lines on the host, not pager pages; watch them with your own log tooling.

## Restore

A whole-install restore builds a new install from the vault, or from a lifeboat export after a Cloudflare-wide loss.
The restored install has a new install id; the source may still be live (`design/DESIGN.md`, "Install operations",
Whole-install restore).

1. Pick the cutoff: a minute before the compromise, or the source's last cursor after a loss.
2. `graftyard init` a new install, and create its sites as for a new install.
3. `graftyard genesis --restore-from vault:<vault account> --cutoff <time> --out genesis.unsigned --release-key
   release.pub`, then sign it and `graftyard install` it.
4. `graftyard restore plan --cutoff <time>` with `VAULT_S3_URL`, `VAULT_S3_KEY_ID` and `VAULT_S3_SECRET` for a read
   token on the vault bucket. It reports each chain's index at the cutoff and the chains that cannot reach it.
5. `graftyard restore apply --genesis genesis.signed --key customer.key --mint-key <file>`. It places every pack,
   posts each chain's rows, re-applies every revocation newer than the cutoff, and opens writes only when every chain
   is at its index. Rerun it after any failure. Put the `--mint-key` file's text into `graft-ops`'s `MintWrapKey`.

After a Cloudflare-wide loss, export a lifeboat first with
`graftyard lifeboat export --admin <admin socket> --out <dir>`, then pass `--dir <dir>` to `restore plan` and
`restore apply` and use `--restore-from lifeboat:<host>`.

Changing a restore path's code runs `bash tests/restorebed/run.sh` first (`AGENTS.md`).

## Repairing one repository

| Need | Command |
| --- | --- |
| Put back refs as they were at a time | `graftyard admin repo-restore <owner/name> --refs refs/heads/main --to <time> --reason <why> --key customer.key [--token-file <file>]` |
| Reset a repository's whole content to a time | `graftyard admin repo-reset <owner/name> --to <time> --reason <why> --key customer.key [--token-file <file>]` |
| Bring back a deleted repository or account before its retention ends | `graftyard admin undelete <owner/name or login> --reason <why> --edge https://<host> --token-file <site admin token>` |
| Delete an account (kept 90 days, then purged) | `curl -X DELETE -H "authorization: Bearer $(cat <site admin token>)" -d '{"reason": "<why>"}' https://<host>/api/graftyard/v1/admin/accounts/<login>` |
| Purge a deleted account now (an erasure request) | The same `DELETE` with `{"reason": "<why>", "early": true}`. Needs Authz format 0x12.36 enabled; 503 until then |
| Purge a deleted repository before its 90 days | `curl -X POST -H "authorization: Bearer $(cat <site admin token>)" -d '{"early": true}' https://<host>/api/graftyard/v1/admin/repos/<id>/purge` |
| Delete packs no chain names | `graftyard packs orphans <network ids> --edge https://<host> --token <export token file>`; rerun with `--delete --expect orphans.json` |

`graft-ops` carries out `repo-restore` and `repo-reset`; a refusal pages.

**Purges run themselves.** Once a site day enables Authz 0x12.36, Identity 0x14.17, Names 0x10.8 and Tokens 0x11.9
(`release enable-formats` with that release's `formats.txt`), the leader of each deleted account's `Authz` chain purges
it when its retention ends: 14 days after a person deletes their own account, 90 after a site admin does, or at once
after `"early": true`. It purges the account's repositories, removes its memberships, tokens, keys and login rows,
retires its two chains and deletes their archives and Actions files. Its issues and comments stay, shown as `ghost`,
and its login becomes free. A deleted repository is purged the same way when its 90 days end. Undelete works only until
the purge runs. The vault erases the account 35 days later, and each lifeboat when it next reads the feed
(`decisions/DECISIONS.md`, "`account-purge`"). A restore never brings a purged account back, even from a vault that
still holds its rows: `graftyard restore plan` leaves its chains out and lists it under `purged` in the report.

## Paging and alerts

Every component writes a `PAGE` line to Workers Logs and one point to the `pages` Analytics Engine dataset.
`graft-ops`'s pager reads that dataset every minute and sends each new page to your destination: PagerDuty, Slack, or a
webhook. The [on-call runbook](on-call.md) lists every page. Each page goes once, and a cause that lasts repeats at
most hourly until it clears. `graft-ops` keeps what it sent and paged in a ledger on the first site's registry
(`decisions/DECISIONS.md`, "`pager-ledger`"). If no site answers it, `graft-ops` logs `graft-ops pager ledger: site N`
and falls back to per-isolate memory, and pages can repeat every few minutes until the site answers again.

1. Write the destination as JSON, for example `{"kind": "pagerduty", "routing_key": "...", "heartbeat":
   "https://..."}`, or `{"kind": "slack", "url": "..."}`, or `{"kind": "webhook", "url": "..."}`. A webhook or
   heartbeat on a `workers.dev` host of the install's own account does not work: `graft-ops` gets 404 (error 1042)
   from it, while `alerts init`, which tests from your machine, passes (F394). Use a destination outside the account.
2. `graftyard alerts init --dest @dest.json --store <store id>` sends a test page and the heartbeat, then writes
   `PAGER_DEST`. It has no name flag, so the secret carries no prefix and one account's store holds one install's
   destination (`decisions/OPEN-QUESTIONS.md`, C25). After `graft-ops`' first run, check its Workers Logs for
   `graft-ops pager: sent` or `page ... not sent`: that is the first send from inside Cloudflare. `PAGER_DEST` is a
   value, not a binding, so you can run `alerts init` again after the seal.
3. Deploy `graft-ops` with `"pages": "<dataset>"` and `"pager_dest": "PAGER_DEST"` in its executor file, and every site,
   the edge, and `graft-front` with `--pages <dataset>`, before the seal. A dataset name holds only letters, digits
   and `_`, at most 64 characters, so write your prefix with underscores (`graft_pages`). The edge also takes
   `--traffic <dataset>`, which the executor file names as `traffic` (`deploy/install/README.md`, step 5).
4. Point your monitoring at the heartbeat URL and alert when it goes silent. The pager calls it only after a run that
   read and sent everything, so a broken pager shows as a missing heartbeat.

Add `"vault_status": {"url": "<vault URL>", "token": "<secret name>"}` and `"runners_status"` to the executor file so
the vault and hosted runners page too. The URL is the one `graftyard vault init` prints, and the secret is the
`--status-token-file` text, written to the install's store under a name with your prefix. To read the vault's status
yourself: `curl -H "Authorization: Bearer $(cat <status token file>)" <vault URL>/status`. It answers 404 without the
token. `at` is the last feed pass and `copy_at` the last copy pass; each should be under a minute old.

### SLOs

The edge streams one row per minute per journey. `graftyard slo query --bucket <warehouse bucket> --since
YYYY-MM-DD` with `GRAFTYARD_BASIN_SQL_TOKEN` reports bad minutes against the monthly budgets: reads 4.3 minutes,
writes 21.6, web pages and Actions job starts 43.2 (`design/DESIGN.md`, "Downtime", SLOs). `graftyard slo sql --since
YYYY-MM-DD` prints the query.

## Revocation runbook: removing the vendor

For BYOC, when you need the vendor out (`design/DESIGN.md`, "Install operations", Revocation runbook):

1. Revoke the vendor's token on the release bucket in the Cloudflare dashboard.
2. Halt the current intent with the customer key:

   ```
   echo '{"Halt": {"intent": "<intent ulid>"}}' > halt.json
   graftyard release entry halt.json --out halt.unsigned --prev <last digest>
   graftyard sign halt.unsigned --out halt.signed --key customer.key
   graftyard release post halt.signed --edge https://<host>
   ```

   A 409 names the current digest; `graftyard sign halt.signed --out halt.signed2 --key customer.key --prev <digest>`
   rebinds it.
3. Sign `Keys` with no vendor key at the next generation: `{"Keys": {"vendor": null}}` with `--keys <latest signed
   genesis or Keys entry>`, then sign and post it.
4. Finish the halted intent: `{"Resume": {"intent": "<ulid>", "undo": []}}` to continue, or
   `{"Abort": {"intent": "<ulid>", "target": "<release id>"}}` to go back. `graft-ops` executes either with your
   deploy token. A breach while halted still rolls back on its own.

From then on, every vendor-signed entry is refused.

## Rotation runbook

Each rotatable secret has two Secrets Store slots, both bound at install (`design/DESIGN.md`, "Install operations",
Rotation runbook). Write the new value into the idle slot with your own Wrangler login, then sign
`{"Intent": {"intent": {"Rotate": {"secret": "<name>", "slot": <0 or 1>}}}}` with the customer key (or the vendor key,
BYOC) and post it. `graft-ops` checks the new value works, switches, and commits `IntentDone`. A `Rotate` it cannot do
pages and waits for your `Abort`.

| Secret | How you make the new value |
| --- | --- |
| `DeployToken`, `ReadToken` | A new account-owned token in the dashboard |
| `MintWrapKey` | `graftyard mint-key rotate --kid <current + 1> --secret-out <file>`, then `graftyard mint-key step` to learn when to switch and retire. Send each request file it writes with `graftyard import send` |
| `SshHostKeys` | `node deploy/ssh-front/hostkeys.mjs <store id> <A or B> <public JSON> --sites sites.json` |
| `ActionsOidcKey` | `node deploy/actions-oidc/oidckey.mjs <store id> <A or B> --sites sites.json --prefix <prefix> --active <A or B>`, with the prefix step 4 of the install used (none for an install whose `--oidc` named no prefix) |
| `SecretsWrapKey` | A new 32-byte key in the idle slot |
| `AgentsAppKey`, `WorkspaceAppKey` | `graftyard agents rotate --app <graftyard-agent or graftyard-workspace> --app-id <id>`, then commit its `PutApp` |
| `McpAppKey`, `McpClientSecret`, `InsightsAppKey` | `graftyard apps rotate --secret <name> --slot <idle slot> --app-id <id> --out <apps folder>` draws the new value into the idle slot (`_B` for slot 1, `_A` for slot 0) and writes `apps-rotate.request.json`; send it with `graftyard import send`, then sign the `Rotate`. 24 hours after the switch, `graftyard apps rotate --secret <name> --slot <same slot> --app-id <id> --retire --out <apps folder>` writes the `PutApp` that takes the old value off; send it too. The `--out` folder is the one `apps init` wrote `apps.json` to. Both slots must be bound before the seal: `slots` in `graft-ops`' executor file, `graft-mcp`'s `--client-secret-b`, and the sites' `--insights-b` |
| `HostedRunnersAppKey` | No `Rotate`: add a key to the App, write it over the runner account's one slot, and remove the old key after 24 hours |
| Export token | `graftyard vault token`, given to the vault Worker; revoke the old `jti` after the next pull |
| Lifeboat key | `graftyard lifeboat remove`, then `graftyard lifeboat init` |

The deploy and read tokens and `MintWrapKey` rotate only if the executor file's `slots` bound both slots before the
seal. The customer, vendor, release, drain, executor, and ring keys rotate by a new `Keys` entry.

## Upgrade notes

Read these before a release roll that enables the formats they name. `docs/release-notes.md` lists each release's.

- **OIDC client secret (Authz 0x12.29, F57).** If you set an OIDC client secret before this version, rotate it at your
  identity provider. Then set OIDC again with `PUT /api/graftyard/v1/admin/instance-auth`, so the install stores the
  new secret wrapped. The old secret stays readable in the `Authz` chain's history, in every snapshot, export, vault
  object and lifeboat copy made before (`decisions/DECISIONS.md`, "`oidc-wrapped`").
- **Web sessions (Identity 0x14.13, F374).** Once the edge enables 0x14.13, every session started before it stops
  working, and everyone signs in once again. The new cookie carries a secret the log keeps only as a hash, so a copy
  of the log no longer holds a live session (`decisions/DECISIONS.md`, "`session-hash`").
- **OIDC subject binding (Identity 0x14.14, F383).** Enable 0x14.14 before you rely on OIDC sign-in: until then it
  answers 503. Each account binds to the issuer and subject of the first ID token that signs it in after that, so
  before you enable it, check at the identity provider that users cannot set their own `preferred_username`, or that
  no two users hold the same one (`decisions/DECISIONS.md`, "`oidc-subject`").
- **Token page listings (Identity 0x14.15, F62).** Until the edge enables 0x14.15, the token settings page lists a
  token without its last eight characters or description, dated 1970-01-01; tokens made before then keep that until
  their owner regenerates them. The tokens themselves work either way (`decisions/DECISIONS.md`, "`token-page`").
- **Restores lock out changed passwords (F379).** After a whole-install restore, an account whose password changed
  after the cutoff signs in by SSO or resets its password; tell those users before you open the install
  (`decisions/DECISIONS.md`, "`restore-reapply`").

## Teardown

`deploy/install/README.md`, "Teardown", gives the order: Terraform state for the zone, queue consumers before scripts,
the export bucket emptied, then the vault account.

## Known gaps in this guide

These steps have no product tool today.

| Step | Gap | Test installs use |
| --- | --- | --- |
| Security log past 30 days | The account security log (`/settings/security`) shows the last 30 days of events, the entries the members keep; GHES keeps 90. Older events are in the archive objects but no page reads them (F401) | Nothing |
| Moving an owner to other sites | `placement set <id> --move` takes only a move that keeps every site and the home (see "Moving an owner to another placement"); a move that drops a site or moves the home is refused, since nothing copies the owner's objects between buckets (F423) | Nothing |
