# Installing Graftyard: BYOC and self-hosted

This is the runbook for a customer install (M7-WP1; `design/DESIGN.md`, "Install operations" and "Deployment modes",
"What each mode requires of the customer"). It uses the same tools as the test installs. Terraform creates the zone,
DNS, buckets, queues and WAF. The operator CLI creates the Spectrum app and the Actions OIDC rule. Wrangler creates
each script once, and from `graftyard seal` on only `graft-ops` creates versions.

## Before you start

- An install account with Workers Paid, Containers and R2 on, and the container vCPU quota request filed. Also a
  vault account, and a runner account if the install uses hosted runners. All three are separate accounts.
- A zone for the install's host. The rate rules need Pro or higher, and pushes over 200 MB need Enterprise.
- Tokens, each set only for its own steps:
  - `CLOUDFLARE_API_TOKEN`, the deploy token. It has Workers Scripts Edit, Containers Edit and Secrets Store Edit on
    the install account. For Terraform and the CLI's zone steps it also needs Zone Edit, DNS Edit, Workers R2
    Storage Edit, Queues Edit, Zone WAF Edit, Workers Routes Edit and Config Rules Edit (`oidc bic-rule`). The site
    and edge deploy tools read the account's Spectrum apps first unless you pass `--ssh` or `--ssh-off`, which needs
    Zone Read and Spectrum Read; an install without SSH passes `--ssh-off` to every site and edge deploy instead.
    `graft-ops` later stores a token with only the first three.
  - `CLOUDFLARE_ACCOUNT_ID`, the install account's id, which the Node deploy tools and Wrangler read.
  - `CLOUDFLARE_VAULT_API_TOKEN` on the vault account, and `CLOUDFLARE_RUNNER_API_TOKEN` on the runner account.
- The customer key pair (`openssl genpkey -algorithm ed25519`), kept offline. Self-hosted also signs releases, so it
  holds the release key too. BYOC gets the vendor's release and intent public keys.
- Terraform 1.7 or later, Node 24 or later (CI runs 24) with Wrangler (`npm ci --prefix tests/m0`, then `npx
  --prefix tests/m0 wrangler`), Docker, OpenSSL, `jq`, and `cargo build --release -p graftyard` (the CLI,
  `target/release/graftyard`). Wrangler drives Docker for the image push, so the user running it needs the Docker
  socket; where only `sudo docker` works, pass `--path-to-docker` a script that runs `sudo docker "$@"`.
- The Node deploy tools (`workers/*/deploy.mjs`, `tests/m1/integ/deploy-edge.mjs`) have no `--help`: each prints a
  one-line usage on a missing argument, and the flags this runbook gives are the ones a product install needs.
- An install's first `graftyard install` creates every `Tokens` and `Names` shard's group, 4,096 Durable Object groups
  across the three sites. It takes about 15 minutes, prints nothing until each family is done, and costs about $1.30 of
  Durable Object writes once. LR-8's whole install, from Terraform to a first Actions job, used $1.86 of Workers,
  Durable Objects and containers (`tests/m8/results/lr8.md`); the zone's Pro plan and Workers Paid are separate.

Every name below (`<site a>`, `<edge>`, `<graft-ops>` and the rest) is a script name you choose. Start each with one
prefix, such as `acme-`, so the install's scripts, buckets and secrets are easy to find and remove.

## Steps

0. **Builds, the image and the store.** Every deploy tool builds its own Worker, but `sites add` and the vault need
   builds first:

   ```
   rustup target add wasm32-unknown-unknown
   cargo install worker-build --version 0.8.7 --locked
   (cd workers/site && worker-build --release)                      # workers/site/build, which sites add uploads
   (cd workers/vault && worker-build --release --out-dir build)     # workers/vault/build, for vault init
   ```

   Build the git shard image and push it to the account's registry, then take its digest-pinned name, which every
   `--image` below takes:

   ```
   I=registry.cloudflare.com/$CLOUDFLARE_ACCOUNT_ID/<prefix>gitshard:v1
   docker build -t "$I" containers/git
   npx --prefix tests/m0 wrangler containers push "$I"
   docker inspect --format '{{join .RepoDigests "\n"}}' "$I" | grep registry.cloudflare.com/
   # registry.cloudflare.com/<account>/<prefix>gitshard@sha256:...
   ```

   Tag with the full registry name and a tag that is not only digits: Wrangler 4.153 reads `<name>:1` as a host and
   port and pushes to Docker Hub, which refuses with "insufficient_scope".

   An account holds one Secrets Store, which every install in it shares. Find its id with `npx --prefix tests/m0
   wrangler secrets-store store list --remote`; on an account with none, create one with `... store create
   <prefix>store --remote`. `genesis` later writes its keys into the same store.

   Draw the run-service key, which signs Actions runner and job tokens. Its seed goes into the store; its public half
   goes to the edge as `RUN_SERVICE_PUBLIC`:

   ```
   openssl genpkey -algorithm ed25519 -out run-service.pem
   openssl pkey -in run-service.pem -outform DER | tail -c 32 | od -An -v -tx1 | tr -d ' \n' >run-service.seed
   openssl pkey -in run-service.pem -pubout -outform DER | tail -c 32 | od -An -v -tx1 | tr -d ' \n'   # public, hex
   npx --prefix tests/m0 wrangler secrets-store secret create <store id> --name <prefix>run-service-key \
     --scopes workers --remote <run-service.seed
   ```

   Every secret in these steps is written the same way, the value on stdin from a 0600 file, never with `--value`.

1. **Terraform: zone, buckets, queues, WAF.** Copy `example.tfvars`, set `account_id`, `zone`, `host`, the bucket
   names and one `sites` entry per site and spare (each script's region, and its jurisdiction if it has one). Pass
   `zone_id` to import a zone that already exists.

   ```
   terraform init
   terraform apply -var-file=install.tfvars
   ```

   A new zone starts on Free, so the rate rules refuse the first apply until the plan changes. Point the registrar at
   the `name_servers` output, buy Pro in the dashboard, and apply again.
2. **`graftyard init`.** It mints the install id and records the mode and the side accounts. It creates nothing.

   ```
   graftyard init --account <install account> --zone <host> --customer-key customer.pub \
     --mode self-hosted --vault-account <vault account> [--runner-account <runner account>]
   ```

   The vault and runner accounts must differ from the install account and from each other. From now on, `vault` and
   `runners` commands refuse any `--account` other than the one recorded here.
3. **Sites.** Run `graftyard sites add --script <name> --region <region> --image <git shard image>` for each of the
   three sites, then `sites add-spare --prefix <spare prefix> --regions <r1,r2,...> --image <git shard image>`. Use the
   script names from the tfvars: a spare is named `<spare prefix>-<region>` (default `graft-spare`), so the tfvars'
   spare entries must use the same prefix. On a mode install, `sites add` creates no bucket. It finds the Terraform
   bucket and checks its location, and it refuses a missing or misplaced bucket. To fix one, change the site's entry
   in Terraform. Both commands are safe to rerun: a script that already matches is left alone, so rerun one that
   failed on a latency probe or a 5xx. Then write `sites.json`, every site and spare, from the `GRAFTYARD_SITES`
   variable of the last script added (the last spare): only the newly added scripts are deployed, so an earlier
   site's variable lacks the ones after it. Step 4 then gives every site the full list.

   ```
   curl -s -H "Authorization: Bearer $CLOUDFLARE_API_TOKEN" \
     "https://api.cloudflare.com/client/v4/accounts/$CLOUDFLARE_ACCOUNT_ID/workers/scripts/<last spare>/settings" |
     jq -r '.result.bindings[] | select(.name == "GRAFTYARD_SITES") | .text' >sites.json
   jq length sites.json     # three sites plus the spares
   ```
4. **Site scripts with the feed.** Run `node workers/site/deploy.mjs sites.json --anchor install.toml --image <image>
   --export-bucket <export bucket> --var GRAFTYARD_HOST=<host> --run-key <store id>/<prefix>run-service-key
   --ssh-off --pages <pages dataset>`, with `--ssh` instead of `--ssh-off` as the install uses SSH. For Actions ID tokens (`id-token: write`,
   cloud OIDC), first write both `ActionsOidcKey` slots with `node deploy/actions-oidc/oidckey.mjs <store id> A
   --sites sites.json --prefix <prefix>` and again with `B --active A`, then add `--oidc <store id>/<prefix>`; the
   binding is final once sealed, so an install that may ever want OIDC adds it now. `<prefix>` is your script prefix,
   such as `graft-`: the secrets are `<prefix>ACTIONS_OIDC_KEY_A` and `_B`, which the sites bind as
   `ACTIONS_OIDC_KEY_A` and `_B`, so each install in the account's one store owns its own pair
   (`decisions/OPEN-QUESTIONS.md`, C25). `oidckey.mjs` refuses a name another install's scripts bind. Terraform already created
   the buckets, queues and the `expire7` rule, so the deploy tool finds them. It builds the site again, so it can
   take a few minutes. `graft-ops` does not exist yet, so after step 6 run the same command again with `--ops
   <graft-ops>` added. Every variable and binding here is final once sealed; see "What the seal checks".
5. **Genesis.** Until step 6's second Terraform apply, nothing answers on the host, so every `--edge` until then is
   the edge script's own URL, `https://<edge>.<workers subdomain>.workers.dev` (the subdomain is in the dashboard
   under Workers, or `GET accounts/<id>/workers/subdomain`). The release key pair is drawn like the customer's.

   ```
   graftyard genesis --out genesis.unsigned --release-key release.pub     # BYOC adds --vendor-key vendor.pub
   graftyard sign genesis.unsigned --out genesis.signed --key customer.key
   node tests/m1/integ/deploy-edge.mjs sites.json <edge> --anchor install.toml --ssh-off --var HOST=<host>
   graftyard install --genesis genesis.signed --edge https://<edge>.<workers subdomain>.workers.dev
   node tests/m1/integ/deploy-edge.mjs sites.json <edge> --anchor install.toml --genesis-signed genesis.signed \
     --ssh-off --var HOST=<host> --var RUN_SERVICE_PUBLIC=<run-service public key, hex> \
     --export-bucket <export bucket> --pages <pages dataset> --traffic <traffic dataset> \
     --web <web build>                    # and again with --ops <graft-ops> after step 6
   ```

   `--pages` and `--traffic` name two Analytics Engine datasets, which Cloudflare creates on the first write. A dataset
   name may hold only letters, digits and `_`, so write your prefix with underscores (`graft_pages`, `graft_traffic`),
   and use the same `--pages` dataset on every site, `graft-front` and the executor file's `pages`, and the same
   `--traffic` dataset in its `traffic`. `--web` is the web app's build folder: in `web/`, `npm ci` then
   `VITE_MOCK_API=false npm run build` writes `web/dist/client` (`web/README.md`; about 8 MB, under 20 seconds). npm
   may warn that it blocked the install scripts of `esbuild` and `msw`; the build does not need them. Without
   `VITE_MOCK_API=false` the app answers from mock data in the browser instead of the install. Without `--web` the
   install serves the API, git and Actions, but `/`, `/login` and every web page answer 404 "Not Found", including the
   `/` a sign-in link lands on; `/login/oauth/link` itself is the edge's own page and works either way. All three are
   bindings, final once sealed.

   `install` takes about 15 minutes here and prints nothing until it has created each family's groups. It is safe to
   rerun, here and in step 8: if it ends with a 503 "no member leads" for a few ranges, or a call times out, wait a
   minute and run it again; it skips what committed. A self-hosted genesis names no vendor key (`Keys { vendor: None }`), and
   `genesis` refuses `--vendor-key`. A BYOC genesis needs `--vendor-key`. The drain and executor keys go into the
   account's one Secrets Store as `graftyard-<install>-drain-0` and `graftyard-<install>-executor-0`, `<install>`
   being install.toml's `install` in lower case, and no copy is kept. These two names carry the install id, not your
   prefix: remove them by that name at teardown.
6. **`graft-front`, `graft-ops` and Workflows.**
   - Write `graft-ops`' secrets into the store, each as step 0 wrote the run-service key:
     - `<prefix>deploy-token`: an account API token with only Workers Scripts Edit, Containers Edit and Secrets Store
       Edit, made in the dashboard (Manage Account, Account API Tokens) or with `POST accounts/<id>/tokens`. Name
       the token itself with your prefix too, so teardown finds it; the read token below is made the same way.
     - `<prefix>read-token`: an account API token with Workers R2 Storage Read, Account Analytics Read, Workers
       Scripts Read and Workers Containers Read. Without the last, the vCPU alarm's read pages a 403 every minute
       (OPEN-QUESTIONS F279).
     - `<prefix>wrap-key-a`, `SecretsWrapKey`'s slot A: `python3 -c 'import json, os; print(json.dumps({"slot": 0,
       "key": os.urandom(32).hex()}))' >wrap-a.json`, then that file on stdin.
     - `<prefix>mint-key`, `MintWrapKey`: `graftyard mint-key rotate --kid 1 --secret-out mint-key.secret` writes its
       text to `mint-key.secret` and the matching `PutVerifyingKey` request to `mint-key.request.json`. Store the
       first, and send the second with `graftyard import send mint-key.request.json --key customer.key --edge <edge
       URL>`. Installation tokens, a job's `GITHUB_TOKEN` among them, verify only once that request commits.
   - `node workers/workflows/deploy.mjs <workflows> sites.json --anchor install.toml`.
   - Write the executor file, every name your own. `scripts` names every site and spare as `site/<id>` (the ids in
     `sites.json`), plus `edge`, `front`, `ops` and `workflows`; `releases` is the Terraform release bucket:

     ```json
     {
       "sites": "sites.json",
       "anchor": "install.toml",
       "scripts": {"site/0": "<site a>", "site/1": "<site b>", "site/2": "<site c>", "site/3": "<spare>",
                   "edge": "<edge>", "front": "<graft-front>", "ops": "<graft-ops>", "workflows": "<workflows>"},
       "workflows": "<workflows>",
       "deploy_token": "<prefix>deploy-token",
       "read_token": "<prefix>read-token",
       "executor_key": "graftyard-<install>-executor-0",
       "drain_key": "graftyard-<install>-drain-0",
       "releases": "<release bucket>"
     }
     ```

     Paging adds `pages`, `pager_dest`, `traffic`, `vault_status` and `runners_status` (`docs/admin-guide.md`,
     "Paging and alerts"; `vault_status` is `{"url": "<the URL vault init prints>", "token": "<prefix>vault-status-token"}`,
     the token being the `--status-token-file` text written to the store under that name), and `Rotate` adds `slots`; choose them now, because the seal makes them final. Never set
     `gate`, `step_dwell_ms`, `first_day_ms` or `test_faults`: those are test-install overrides, and the seal refuses
     them.
   - `node workers/ops/deploy.mjs <graft-ops> <store id> <prefix>mint-key <prefix>wrap-key-a --executor
     executor.json`. Its usage line shows only the first three arguments; this form is the one to use. Wrangler sometimes exits with 10007 "does not exist" after the upload and before the cron is
     set: the command is safe to rerun, and afterwards `GET accounts/<id>/workers/scripts/<graft-ops>/schedules` must
     list `*/5 * * * *` (every minute with `pages`).
   - `node workers/front/deploy.mjs sites.json <graft-front> --edge <edge> --anchor install.toml [--mcp <graft-mcp>
     --mcp-host mcp.<host>]`, with no `--domain`.
   - Run step 4's site deploy and step 5's last edge deploy again, each with `--ops <graft-ops>` added.
   - Set `front_script` (and `mcp_script`) in the tfvars and apply again. Terraform then creates the host's and
     `mcp.<host>`'s Workers Custom Domains, and from here on every `--edge` is `https://<host>`. Check it with `curl
     https://<host>/api/v3/meta`.
7. **Operator-CLI resources.**
   - `graftyard oidc bic-rule --zone <zone id> --host <host>`, then `graftyard oidc check --edge https://<host>`. The
     rule takes a minute or so to apply, so a first check can still get Cloudflare's 403 page. A 503 from
     `actions-run-service` means the sites have no `ActionsOidcKey` (step 4's `--oidc`), not the rule.
   - For SSH, `graftyard ssh spectrum --account <install account> --zone <zone id> --hostname ssh.<host> --edge
     <edge>` (optional; Enterprise or the Spectrum add-on).
   - `graftyard vault init --account <vault account> --key customer.key --release r0 --release-key release.pub
     --bucket <prefix>vault --script <prefix>vault --edge https://<host> [--status-token-file <file>]`, which reads
     `CLOUDFLARE_VAULT_API_TOKEN`, with R0's folder from step 8 (its `vault/` modules). Its bucket and script default
     to `graft-vault`; name them with your prefix. `graft-ops` reads the vault's status only through its executor
     file's `vault_status`, which is final at the seal. For vault paging, run `vault init` before step 6's `graft-ops`
     deploy, or deploy `graft-ops` again with `vault_status` set before you build R0 and seal.
   - Hosted runners only: `graftyard runners init --account <runner account> ...` with `CLOUDFLARE_RUNNER_API_TOKEN`.
     Self-hosted runners need nothing here; a repository admin registers each with `graftyard runners register`
     (`docs/user-guide.md`, "Actions").
   - `graftyard admin name-install --login <login>`, then `graftyard import send name-install.json --key customer.key
     --edge https://<host>`: the install account's login, which SCIM's `{enterprise}` names.
   - `graftyard placement set default tri --sites A,B,C`, then the first site admin with `graftyard admin account`
     and `graftyard admin bootstrap`, each file sent with `graftyard import send` (`docs/admin-guide.md`, "The first
     site admin").
8. **R0.** R0 is the signed release folder of the very modules the deploy tools uploaded. Copy only the modules each
   tool deployed into a fresh folder per script, because `release build` lists every file in a folder and `install
   --release` refuses one that is not deployed (a `package.json` beside the build, say):

   ```
   mkdir -p b/site b/edge b/front b/ops b/workflows b/vault
   cp workers/site/build/index.js workers/site/build/index_bg.wasm b/site/
   cp /tmp/edge-prod-<edge>/index.js /tmp/edge-prod-<edge>/index_bg.wasm b/edge/    # deploy-edge.mjs's build
   cp workers/front/build/index.js workers/front/build/index_bg.wasm b/front/
   cp workers/ops/build/index.js workers/ops/build/index_bg.wasm b/ops/
   cp workers/workflows/entry.mjs workers/workflows/move.mjs b/workflows/
   cp workers/vault/build/index.js b/vault/entry.js; cp workers/vault/build/index_bg.wasm b/vault/
   graftyard release build --label r0 --key release.key --out r0 --formats workers/site/formats.txt \
     --build site=b/site --build edge=b/edge --build front=b/front --build ops=b/ops \
     --build workflows=b/workflows --build vault=b/vault
   graftyard install --genesis genesis.signed --edge https://<host> --release r0 --executor executor.json \
     --key customer.key
   ```

   Install reads every script's deployed modules back under the install's `CLOUDFLARE_API_TOKEN` and refuses unless
   each is R0's byte for byte, naming the module, then records R0 and every site's `SiteRelease`, so `FormatsEnable`
   needs no roll first (`decisions/DECISIONS.md`, "`install-release`"). It must run before the first intent. A
   refusal naming a module means a deploy ran after the build you copied: copy again from the same build. The same
   `r0` folder serves `vault init` in step 7; run step 8's copy and `release build` before it.
9. **`graftyard seal --executor executor.json`.** It refuses before the genesis commits. It also refuses unless the
   executor file names every site's script, as install.toml records them, plus the edge, front, ops and workflows
   scripts. Then it reads every site's, the edge's and `graft-ops`' settings and refuses, naming each gap, unless each
   holds what "What the seal checks" lists. Pass `--no-actions` for an install that will never run Actions. After
   sealing, `workers/*/deploy.mjs` and `deploy-edge.mjs` refuse this install's `--anchor`, and so does `sites add`.
10. **Formats.** Until this step only pushes and clones work (`docs/admin-guide.md`, "Enabling a format"):

    ```
    graftyard vault token --key customer.key --holder operator --days 1 --out operator.token
    graftyard release enable-formats --formats r0/formats.txt --token-file operator.token \
      --release-key release.key --key customer.key --edge https://<host>
    ```

    It is safe to rerun and skips what is on. A write that needs a format just enabled can answer a retryable 503 for
    about 20 seconds after the commit, and a new edge isolate's first requests can too, until its view loads
    (OPEN-QUESTIONS F247); retry it.

### What the seal checks

Nothing adds or changes a binding or a variable after the seal (OPEN-QUESTIONS F337): `graft-ops` uploads each new
version with the deployed version's settings. `graftyard seal` refuses unless every one of these holds
(`cli/src/genesis.rs`, `SEALED_NEEDS`):

| Script | Needs | Why its default is wrong |
| --- | --- | --- |
| Every site, spares too | `GRAFTYARD_HOST` = install.toml's host | Unset, it is `graftyard.dev`: the Actions OAuth audience, run-service URLs, webhook payloads and emails name it |
| Every site | `OPS` (`--ops`) | Hook secrets unwrap through `graft-ops`; without it no webhook is signed |
| Every site | `RUN_SERVICE_KEY` (`--run-key`), unless `--no-actions` | Actions runner and job tokens are signed with it |
| Edge | `HOST` = install.toml's host | `deploy-edge.mjs` sets the `workers.dev` name, so routes, SAML, the OIDC issuer and runner URLs name the wrong host |
| Edge | `OPS` (`--ops`) | Installation-token minting, hook-secret wraps, LDAP and Actions secrets |
| Edge | `EXPORT` (`--export-bucket`) | The vault pulls the change feed through it |
| Edge | `RUN_SERVICE_PUBLIC`, unless `--no-actions` | Runner tokens are verified with it |
| `graft-ops` | `WORKFLOWS`, `DRAIN_KEY`, `SECRETS_WRAP_KEY_A`, `READ_TOKEN` (or its slots) | Member replacement, site-day drains, `/wrap` and `/unwrap`, and the daily jobs |
| `graft-ops` | No `GATE`, `STEP_DWELL_MS` or `FIRST_DAY_MS` | Test-install overrides that product builds read: `GATE=pass` passes every gate for good |

Feature flags that default to off (Actions triggers and caches, activity, App hooks, audit, GC and others) are not
checked and need no variable: each turns on once a `FormatsEnable` committed every format it writes
(`decisions/DECISIONS.md`, "`flags-follow-enabled`"). Enable 16.3 and 17.3 (audit) with `release entry --entries`,
which checks that the edge's release reads them first. Four switches write no format, so only a variable at install
turns them on: the sites' `GRAFTYARD_ARTIFACTS_V4` and `GRAFTYARD_INLINE_GC`, and the edge's `GRAFTYARD_ARTIFACTS`
and `GRAFTYARD_MIGRATIONS` (F337 (c)).

The seal does not check these options either, because each is the operator's choice. Each one is still final once
sealed, so choose at install: the pager's `PAGES`, `TRAFFIC` and `PAGER_DEST` bindings, `graft-ops`'s `slots` for
`Rotate`, the web assets (`--web`), a Business or Enterprise zone's `PLAN` and `EDGE_CAP_BYTES`, the edge's
`SSH_CAP_BYTES` (one push through the SSH front, 2 GB unless set), the shard container's `SHARD_INSTANCE`
(OPEN-QUESTIONS F337 (c)), and the sites' `SHARD_WARM_HOURS`: how long a git cache shard stays up after its last
client request, 1 h unless set, up to 24 (K15). A day spares the first fetch after a quiet hour its cold start and
rehydrate, at about twice the container bill (`scripts/cost.py --lever warm-day`).

## Importing from GHES

`graftyard import ghes <archive>` writes the import's request files stage by stage (`cli/src/import.rs`;
`design/SHARED.md`, `rest:migrations`). Send each with `graftyard import send <file> --key <customer key>`, which
signs it on your machine and commits it through the edge's import route, the files its steps name first
(`decisions/DECISIONS.md`, "`import-route`"). Sign and send each file within 24 hours; a rerun after a failure joins
the requests already committed. Record the claims' answers from `claims.sent.json` as the `--claimed` file, and
the repository's id from the accounts stage's create as `--repo`. An attachment whose file the archive lacks is
left out and listed with the record that named it; pass `--strict` to refuse the import instead. Its third stage also writes `reissue.json`: each imported user's login, account id, whether the import created the
account, and the emails the archive holds. The archive carries no working secret, so after the import, send every
user in that file the re-issue notice. Tell them that PATs, OAuth grants, webhook and Actions secrets and runner
registrations did not come over, and that they sign in with the same login. Send it from your own mail; the
install sends no notice itself.

## Teardown

A test install is removed in this order, and the zone stays:

1. `terraform state rm cloudflare_zone.install`, so `destroy` leaves the zone.
2. Remove each `PrSync` queue's consumer, then delete the scripts and the `GitShard` container applications. A
   queue that still has a consumer refuses its delete, and a script that consumes a queue refuses its own (10064).
3. Empty the export bucket, which the feed has written to, and then run `terraform destroy`.
4. In the vault account: clear the lock rules, empty the bucket, and delete the bucket, then the vault script.
5. On a zone where Email Routing or Email Sending was set up (M7-WP9), remove their locked MX, DKIM and SPF records,
   which the DNS API will not delete: one `DELETE zones/<zone>/email/routing/dns` per subdomain they were added for,
   each with body `{"name": "<subdomain>"}`, then one with no body for the apex records Routing adds by itself (its
   MX, DKIM and SPF on the zone name, which a body naming the zone refuses as "Subdomain not found"). The bare
   `DELETE` alone disables Routing but leaves the subdomains' records; the per-subdomain ones alone leave the apex's
   and Routing enabled (`tests/m7/results/m7-wp9-bf81.md`, `tests/m7/results/m7-wp9-f215.md`).

## After the seal

Every new version, including a secret, variable, binding or container change, ships through a signed intent:
`graftyard release roll`, which `graft-ops` executes as site days (`design/DESIGN.md`, "Install operations", Tools
and Site day). A new site needs an intent too, not `sites add`. Terraform stays the owner of what it created: apply
it again to change a bucket, queue, custom domain or rate rule.

Not in this module:

- Paging. `graftyard alerts init --dest <destination JSON> --store <store id>` tests the destination and writes it as
  `PAGER_DEST`; `graft-ops`'s pager sends every `PAGE` there once its executor file binds `pages` and `pager_dest`
  (`docs/admin-guide.md`, "Paging and alerts").
- The vault account's bucket, which `graftyard vault init` creates.
- Containers and scripts. No Terraform resource covers them.
- The Actions OIDC rule, which `oidc bic-rule` owns. It sits in `http_config_settings`, a phase this module leaves
  alone.

The two default rate rules, `/api/graftyard/v1/release/` and the sign-in paths `/login/` and `/_t/ui/login/`, are
guesses (`decisions/OPEN-QUESTIONS.md`, F238). A Pro zone allows two rules, each counted by IP per data center over at
most 60 s.
