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
    Storage Edit, Queues Edit, Zone WAF Edit and Workers Routes Edit. `graft-ops` later stores a token with only the
    first three.
  - `CLOUDFLARE_VAULT_API_TOKEN` on the vault account, and `CLOUDFLARE_RUNNER_API_TOKEN` on the runner account.
- The customer key pair (`openssl genpkey -algorithm ed25519`), kept offline. Self-hosted also signs releases, so it
  holds the release key too. BYOC gets the vendor's release and intent public keys.
- Terraform 1.7 or later, Node with Wrangler (`npx --prefix tests/m0 wrangler`), and `cargo build --release -p
  graftyard`.

## Steps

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
   three sites, then `sites add-spare --regions ...`. Use the script names from the tfvars. On a mode install,
   `sites add` creates no bucket. It finds the Terraform bucket and checks its location, and it refuses a missing or
   misplaced bucket. To fix one, change the site's entry in Terraform. Write `sites.json` from a site's
   `GRAFTYARD_SITES` variable, as `tests/m1/integ/throwaway.sh` does.
4. **Site scripts with the feed.** Run `node workers/site/deploy.mjs sites.json --anchor install.toml --image <image>
   --export-bucket <export bucket> --ops <graft-ops> --var GRAFTYARD_HOST=<host> --run-key <store id>/<run-service
   key>`, adding `--ssh` and `--oidc` as the install uses them. Terraform already created the buckets, queues and the
   `expire7` rule, so the deploy tool finds them. `--ops` binds once `graft-ops` exists, so this runs again after
   step 6. Every variable and binding here is final once sealed; see "What the seal checks".
5. **Genesis.**

   ```
   graftyard genesis --out genesis.unsigned --release-key release.pub     # BYOC adds --vendor-key vendor.pub
   graftyard sign genesis.unsigned --out genesis.signed --key customer.key
   node tests/m1/integ/deploy-edge.mjs sites.json <edge> --anchor install.toml --var HOST=<host>
   graftyard install --genesis genesis.signed --edge https://<host>
   node tests/m1/integ/deploy-edge.mjs sites.json <edge> --anchor install.toml --genesis-signed genesis.signed \
     --var HOST=<host> --var RUN_SERVICE_PUBLIC=<run-service public key, hex> --export-bucket <export bucket> \
     --ops <graft-ops>      # once graft-ops exists (step 6)
   ```

   A self-hosted genesis names no vendor key (`Keys { vendor: None }`), and `genesis` refuses `--vendor-key`. A
   BYOC genesis needs `--vendor-key`. The drain and executor keys go into the account's one Secrets Store as
   `graftyard-<install>-drain-0` and `graftyard-<install>-executor-0`, and no copy is
   kept.
6. **`graft-front`, `graft-ops` and Workflows.**
   - `node workers/workflows/deploy.mjs <workflows> sites.json --anchor install.toml`.
   - `node workers/ops/deploy.mjs <graft-ops> <store id> <MintWrapKey> <SecretsWrapKey slot A> --executor
     executor.json`. Write the deploy and read tokens, the executor and drain keys and the wrap key's slot A into
     the store first, with Wrangler, value on stdin. The read token holds Workers R2 Storage Read, Account Analytics
     Read, Workers Scripts Read and Workers Containers Read; without the last, the vCPU alarm's read pages a 403 every
     minute (OPEN-QUESTIONS F279). The executor file's `scripts` names every site as `site/<id>`,
     plus `edge`, `front`, `ops` and `workflows`; `workflows` also names the Workflows script on its own, so it binds;
     `drain_key` and `read_token` (or `slots`) name their secrets; `releases` is the Terraform release bucket. It sets
     no `gate`, `step_dwell_ms` or `first_day_ms`: those are test-install overrides, and the seal refuses them.
   - `node workers/front/deploy.mjs sites.json <graft-front> --edge <edge> --anchor install.toml [--mcp <graft-mcp>
     --mcp-host mcp.<host>]`, with no `--domain`.
   - Set `front_script` (and `mcp_script`) in the tfvars and apply again. Terraform then creates the host's and
     `mcp.<host>`'s Workers Custom Domains.
7. **Operator-CLI resources.**
   - `graftyard oidc bic-rule --zone <zone id> --host <host>`, then `graftyard oidc check --edge https://<host>`.
   - For SSH, `graftyard ssh spectrum --account <install account> --zone <zone id> --hostname ssh.<host> --edge
     <edge>` (optional; Enterprise or the Spectrum add-on).
   - `graftyard vault init --account <vault account> --key <customer key> --release <release folder> --release-key
     <release public key> --status-token-file <file>` with `CLOUDFLARE_VAULT_API_TOKEN`; the folder holds
     `release.json`, `release.sig` and the `vault/` modules it lists.
   - `graftyard runners init --account <runner account> ...` with `CLOUDFLARE_RUNNER_API_TOKEN`.
   - `graftyard admin name-install --login <login>`, then `graftyard import send name-install.json --key <customer
     key>`: the install account's login, which SCIM's `{enterprise}` names.
   - `graftyard placement set default tri --sites A,B,C`, then the first site admin with `graftyard admin account`
     and `graftyard admin bootstrap`, each file sent with `graftyard import send` (`docs/admin-guide.md`, "The first
     site admin").
8. **R0.** `graftyard install --genesis genesis.signed --edge https://<host> --release <R0 folder> --executor
   executor.json --key customer.key`, with the install's `CLOUDFLARE_API_TOKEN`. R0's folder is the signed release
   the deploy tools just deployed (`release.json`, `release.sig`, `formats.txt`, and `site/`, `edge/`, `front/`,
   `ops/`, `workflows/` as each tool's build wrote them; the tools upload unbundled, so the modules are those files).
   Install reads every script's deployed modules back and refuses unless each is R0's byte for byte, then records R0
   and every site's `SiteRelease`, so `FormatsEnable` needs no roll first (`decisions/DECISIONS.md`,
   "`install-release`"). It must run before the first intent.
9. **`graftyard seal --executor executor.json`.** It refuses before the genesis commits. It also refuses unless the
   executor file names every site's script, as install.toml records them, plus the edge, front, ops and workflows
   scripts. Then it reads every site's, the edge's and `graft-ops`' settings and refuses, naming each gap, unless each
   holds what "What the seal checks" lists. Pass `--no-actions` for an install that will never run Actions. After
   sealing, `workers/*/deploy.mjs` and `deploy-edge.mjs` refuse this install's `--anchor`, and so does `sites add`.
10. **Formats.** `graftyard release enable-formats --formats <R0 folder>/formats.txt --token-file <export token>
    --release-key release.key --key customer.key --edge https://<host>`. Until then only pushes and clones work
    (`docs/admin-guide.md`, "Enabling a format").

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
`Rotate`, the web assets (`--web`), a Business or Enterprise zone's `PLAN` and `EDGE_CAP_BYTES`, and the shard
container's `SHARD_INSTANCE` (OPEN-QUESTIONS F337 (c)).

## Importing from GHES

`graftyard import ghes <archive>` writes the import's request files stage by stage (`cli/src/import.rs`;
`design/SHARED.md`, `rest:migrations`). Send each with `graftyard import send <file> --key <customer key>`, which
signs it on your machine and commits it through the edge's import route, the files its steps name first
(`decisions/DECISIONS.md`, "`import-route`"). Sign and send each file within 24 hours; a rerun after a failure joins
the requests already committed. Record the claims' answers from `claims.json.sent.json` as the `--claimed` file, and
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

The two default rate rules, `/api/graftyard/v1/release/` and `/login/`, are guesses
(`decisions/OPEN-QUESTIONS.md`, F238). A Pro zone allows two rules, each counted by IP per data center over at most
60 s.
