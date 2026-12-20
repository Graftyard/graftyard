# M8-WP9: the production install, costed plan

**Plan only. Nothing runs until the operator approves it.** The plan builds Graftyard's production install, `graft-prod`, in the existing Cloudflare account "Graftyard", beside the test installs, as Ben decided on 2026-12-19 (`FRAME.md`, "Operator decision, 2026-12-19, the production install shares the test account"). Its vault goes in the existing vault account, and two lifeboats run outside Cloudflare. It serves `git.graftyard.dev` on the zone that stays where it is, moves `ssh.graftyard.dev`'s Spectrum origin from graft-m3f's edge to production's (R35), runs the install's first site day for LR-9 and LR-5's restore drill from its vault, then tears graft-m3f down whole.

**Cost.**

- **Running cost:** about $105 to $265 a month of added usage, from `scripts/cost.py`, plus two lifeboat hosts outside Cloudflare. The account's plans and the zone's Pro are already paid.
- **One-time:** about $15 of usage, plus about $15 a year for the lifeboat's validation domain.

**What Ben still has to provide before step 1:**

1. **The lifeboat's validation zone and domain:** a new small domain on a Free zone in a separate account, and a DNS Write token for that zone only (R50).
2. **Two lifeboat hosts** outside Cloudflare.
3. **A pager destination** outside the test account (PagerDuty, Slack or a webhook) and a heartbeat monitor.
4. **The key ceremony:** generate `customer.key` and the release key offline, hold them, and sign the six things this plan prepares.

## Sharing the account changes four things

The zone, the vault account and the account's plans already exist. What sharing adds is risk to production from test rows. Ben accepted that risk, and the lead set four guardrails against it:

| Guardrail | How it holds | State |
| --- | --- | --- |
| Every teardown and sweep refuses the production prefix | `tests/fanout/prodguard.py` refuses `graft-prod`, any prefix that covers it (`graft-`, `graft`, an empty one), production's hosts and the fixed-name secrets it binds | Built at $0, below |
| A test row's container load leaves production's quota room | Production reserves 24 vCPU of the account's 15,000; test rows peak far below the rest | Checked, below |
| Production's spend counts toward the account's $180 stop and $200 limit | Production's watchdog reads its own prefix and the whole account each round | In step 3 |
| No test row deploys to production's scripts, host or Spectrum app | The guard runs at the top of every hosted driver that takes its prefix from the environment. `f309.sh` refuses `ssh.graftyard.dev` except against its drill's stub API | Built at $0, below |

**Rate limiting moves to the host.** A Pro zone allows two rate limiting rules, `deploy/install/` takes the zone's `http_ratelimit` entrypoint whole, and production uses both rules (F370). After step 4 no test install on `graftyard.dev` can run Terraform's rate rules. Test rows that need them move to `graftyard.com`, which is Pro in the same account and has no entrypoint today [measured, 2026-12-19: the entrypoint read answers not found on both zones].

**The Spectrum app stays one app.** `graftyard.dev`'s plan allows one `tcp/22` app (F309), and it stays production's. A test row that needs SSH uses `graftyard.com`'s one app, as `m7p.sh` uses its own hostname today.

### The prefix guard

Every script that deletes by name prefix runs the guard before any API call: `tests/m7/wp7/teardown.sh` (and through it every restore pair, LR-4 and LR-8 teardown), `tests/m8/lr8/teardown.sh` and its watchdog, and `tests/fanout/teardown.py` (every `--sweep`, `rows.sh` and `costrow.sh` included). The hosted drivers that take `P` or `INSTALL` from the environment run it too: `run7.sh`, `wp17/run.sh`, `m7t.sh`, `m7b.sh`, `m7p.sh`, `f309.sh`, `f309b.sh`, `bf64.sh` and `oraclebed/lr4.sh`. M0's `wp7.ts delete` no longer deletes the app on `ssh.graftyard.dev`.

Each refusal exits 3 and names the name. `GRAFTYARD_TEARDOWN_PRODUCTION=graft-prod` is the operator's override, for a failed production install before it serves anyone.

`tests/fanout/test_prodguard.py` runs 19 guarded invocations with production's names, a fake account, and `curl`, `npx`, `wrangler`, `node` and `jq` stubbed to record any call. Each must exit 3 with no call recorded. It also checks that the test installs' names (`graft-m2b`, `graft-m8lr9`, `graft-m7r-src`, `graft-agents-m4a`) pass. Taking the guard out of `run7.sh` fails the test, because `run7.sh down` then reached the stubbed `curl`.

Scripts with a fixed test prefix written into them (`graft-m2b`, `graft-m4a`, `graft-agents-m4a`) cannot be pointed at production, so they carry no guard.

### Shared fixed-name secrets

The account's one Secrets Store already holds 22 of its 100 secrets. Production adds about 13, with up to 26 during a rotation (C25), so it fits.

Most of production's secrets take its prefix, and the guard covers them. Three names do not:

- **`PAGER_DEST`**: `graftyard alerts init` has no name flag, so production's `alerts init` owns this name, and the guard refuses it as a teardown's `EXTRA_SECRETS`. No test install binds it today.
- **`SSH_HOST_KEY_A` and `_B`**: graft-m3f's three sites bind them now, and their slot A is the key `ssh.graftyard.dev`'s users trust. Production binds the same two secrets with `--ssh <store>` (below). R60's `hostkeys.mjs` guard already refuses a write while another install's script binds a slot. The prefix guard now refuses either name too.

### The shared container quota has room

The account's limit is 15,000 vCPU [measured, `GET /containers/usage`, 2026-12-19]. Production's start cap at the 50-developer tier is 8 shards a site (1 shard plus the hot pool of 7) on `standard-2`, three sites, plus three `basic` SSH fronts: **24.75 vCPU reserved, 0.17%** [`scripts/cost.py`, `shards`]. Always warm, it holds two `standard-2` shards (2 vCPU) and three fronts (0.75).

On the test side, the account's busiest hour of the last 30 days averaged 587 GiB of container memory (2026-11-25 04Z), about 98 `standard-2`-sized instances [measured, `containersUsageAdaptiveGroups` by hour, 2026-11-19 to 12-19]. At 1 vCPU each that is under 1% of the limit, and the usage read was 12.5 vCPU at the time of the check.

`graft-ops`' 70% alarm, at 10,500 vCPU, reads the whole account (F279). Production's alarm therefore pages on test load as well, and only a test row near 10,000 vCPU, such as LR-6's 2,000-developer run at 384 vCPU per install, comes anywhere close. No quota request is needed.

The registry holds 24 images, under its 50 GB. Production adds two (git shard and SSH front) and their N-1 copies.

## Running cost: $105 to $265 a month of added usage

`scripts/cost.py` prices a standalone install as designed: three sites, two warm copies, and the vault and runner accounts. In the shared account four of its lines are already paid or off:

| Line (`design`, 50 developers) | Standalone | In the shared account |
| --- | --- | --- |
| Pro on the zone | $25 | already paid |
| Workers Paid, install account | $5 | already paid |
| Workers Paid, vault account (inside the vault line) | $5 | already paid |
| Runner account | $5 | off at launch |

Removing those four lines also removes the allowances they bring. The test installs use those allowances already, so production's usage is priced from the first unit:

| Workload, SSH on | Standalone (`cost.py --ssh-option`) | Added in the shared account, no allowances |
| --- | --- | --- |
| 50 developers | $270 | **$265** ($8.70 a day) |
| 5 developers (the small tier's sizes divided by ten) [inference] | $146 | **$116** ($3.80 a day) |

Most of it is the two always-warm `standard-2` shards and the three SSH fronts: $99 to $177 of memory and $7 to $11 of disk a month. Next come the vault's locked copy and writes ($3 to $4 beyond its plan) and Spectrum's SSH data over Pro's 5 GB ($0 to $11).

**Measured against an idle install:** graft-m3f costs $0.49 to $0.52 a day by its prefix (2026-12-13 to 12-16, `tests/fanout/acctcost.py`), about $15 a month, with its shards stopped between rows and its three SSH fronts up. A light install that lets idle shards stop runs near $45 to $60 a month [inference]. The model's always-warm shards are its largest uncertainty, and the 24 h soak in step 3 measures them.

Agents (`scripts/cost_agents.py`, $23 at 50 developers) and hosted runners stay off at launch, so neither line counts.

**Against the account's caps:** at $3.80 to $8.70 a day, production uses 2% to 4% of the $200 daily limit and of the $180 stop, which every test row's `costok.sh` reads on the whole account. Test rows keep their current room.

**Outside `scripts/cost.py`:** the two lifeboat hosts, at $0 to $10 a month each [guess], and the validation domain, at about $10 to $15 a year [guess].

## One-time cost: about $15 of usage

| Item | Estimate | Source |
| --- | --- | --- |
| `graftyard install`'s 4,096 groups | about $2 | `docs/admin-guide.md`, "What you need"; graft-m7r's precreate cost $1.48 (F306) |
| Site deploys, smoke pushes, first day idle | about $2 | m3f's site days cost $0.09 to $0.58 each |
| Step 4's SSH checks, including the 150 MB push | under $1 | one push and its validate on a warm shard [inference] |
| First site day (one site's `SiteDay`, about 12 h of dwells) | about $2 | idle run cost |
| LR-5 drill: a restore install under its own test prefix, torn down after | about $3 to $4 | graft-m7r's destination cost $2.6 to $2.7 |
| graft-m3f's whole teardown | about $0 | deletes only |
| **Total** | **about $15** | |

No Pro overlap and no new-account fees.

## What the operator creates and pays for

| Item | Why |
| --- | --- |
| The validation zone: a new small domain on Free, in an account separate from "Graftyard", and a DNS Write token for that zone only, given to the thread as an Amp secret | R50: the lifeboat's `_acme-challenge` CNAME target |
| Two lifeboat hosts, each with flush-honoring disks, at least 65,536 open files and 3× the repository bytes free | `docs/admin-guide.md`, "The lifeboat" |
| A pager destination outside the test account, plus a heartbeat monitor | F394: a `workers.dev` destination in the install's own account gets 404 |
| The key ceremony: `customer.key` and the release key, generated and held offline | Below |

The thread uses the account and vault tokens it already holds (`CLOUDFLARE_API_TOKEN`, `CLOUDFLARE_VAULT_API_TOKEN`). Production's own read and deploy tokens are minted under the `graft-prod` prefix in step 2. No new account, no zone or registrar move, no Pro, and no quota request.

**Mode and keys.** I recommend self-hosted mode (`Keys { vendor: None }`), since the vendor is the operator here. Ben holds `customer.key` offline and signs six things this plan prepares:

1. The genesis.
2. The `PutVerifyingKey` and first-admin requests.
3. R0's install.
4. Each format enable.
5. The roll's intents.
6. The drill's restore genesis and manifest.

The thread prepares each unsigned file, and Ben signs it on his own machine and returns the signed file. Letting the thread hold the key as a secret is quicker but weaker, and I do not recommend it for production.

## Steps, in order, each with a stop

Production's spend is read with `tests/fanout/acctcost.py` by the `graft-prod` prefix, on the install account and the vault account. Every step stops at its stop, reverts what it can, and reports before the next step starts.

| # | Step | Expected | Stop |
| --- | --- | --- | --- |
| 0 | **Ben:** validation zone and its token, pager destination and heartbeat, lifeboat hosts, and the offline keys | $0 | none |
| 1 | Build R0 from the main commit chosen that day: site, edge, front, ops, workflows and vault builds, and images `graft-prod-gitshard` and `graft-prod-sshfront` pushed to the account's registry. `graftyard release build` signs the folder | $0 | none |
| 2 | Install on `workers.dev`, admin guide steps 0 to 10, every name under `graft-prod`. Terraform for buckets and queues, `init --mode self-hosted` with `vault_account` the existing vault account, three sites in enam, weur and apac plus spares, genesis, install, `graft-ops` with pages, alerts and the vault, `vault init` with its status token, `name-install`, the first site admin, R0 recorded, seal, `enable-formats`. Production flags: no `test-faults`, `--pages`, `--ssh <store>` binding the store's existing `SSH_HOST_KEY_A` and `_B` (below), `--email` with mail on `mail.graftyard.dev` and replies on `reply.graftyard.dev` (the lead's decision, 2026-12-20). Every setting the seal makes final is in `m8-wp9-commands.md`, "Step 2's sealed settings", each with its reason: set are the sites' `GRAFTYARD_INLINE_GC=1` and `GRAFTYARD_ARTIFACTS_V4=1`, the edge's `GRAFTYARD_ARTIFACTS=1`, `GRAFTYARD_MIGRATIONS=1`, `PLAN=pro`, `EDGE_CAP_BYTES=90000000`, `--web`, `--traffic` and `--slo-stream`, the sites' `--oidc`, both `InsightsAppKey` slots (`--insights` and `--insights-b`), and `graft-ops`' `slots` and both `SecretsWrapKey` slots; left off, because no document promises them, are `SSH_CAP_BYTES` (2 GB default), `SHARD_INSTANCE`, `SHARD_WARM_HOURS`, `AUDIT_STREAM`, `RATE_LIMITS`, `PUSH_CAPS`, `MANAGED` and MCP; the format-tied switches, BF-73's `GRAFTYARD_OIDC_CLAIMS` among them, stay unset and turn on from the `Release` view when `enable-formats` enables their formats. Smoke on `workers.dev`: push, clone, PR, merge, a token, a page reaching the destination, and the vault's `/status` under a minute old | about $4 | $8, or 6 h |
| 3 | 24 h idle soak: `graft-ops` and the vault's crons, no page except the expected first-round ones. A watchdog service reads `graft-prod`'s spend and the account's every 2 minutes, warns at production's $8 a day, and pages if the account nears its $180 stop. The read goes in the results file | about $2 to $4 | $10 for the day |
| 4 | **Host and SSH cutover**, in a window Ben picks. Terraform's second apply adds the custom domains `git.graftyard.dev` and `mcp.git.graftyard.dev` to `graft-prod-front` and takes the zone's rate rules (the entrypoint is empty today). Then `graftyard ssh spectrum --hostname ssh.graftyard.dev --edge graft-prod-edge` rewrites the one app's Worker origin in place, the PUT that F309's window drilled (`tests/m7/wp7/f309.sh`), with graft-m3f's origin recorded first for the revert. Check with stock OpenSSH and git, as on 2026-11-20 (`tests/m6/raw/cutover/e2e-m3fcut.log`): a key added, a repository created, a clone, push and fetch over SSH, read back over HTTPS, and the key deleted and refused. Then one SSH push of about 150 MB of random data, over Pro's 100 MB body limit, must land through Spectrum and the site's `SshOutbound`, with its ref read back over HTTPS, while the same size over HTTPS is refused at `EDGE_CAP_BYTES` (`decisions/DECISIONS.md`, "`ssh-cap`"; F402; main `ca4eace4`). That push is the hosted run `ssh-cap`'s Flip names. **The host key does not change:** production's fronts serve the same `SSH_HOST_KEY_A` slot that graft-m3f's fronts serve today (`SHA256:TMEOnXhy…`), so no SSH user sees a warning | under $1 | $2. Any failed check reverts the app to graft-m3f's edge with the same PUT, retried until a GET shows it |
| 5 | **First site day, for LR-9.** R1 from main signed and put in the release bucket, then `graftyard release roll` through site a's `SiteDay` (drain, 1%, 10%, 50%, 100%, undrain, about 12 h with 2 h dwells). `graft-ops`' own gates roll back a breach. LR-9 is read once that day ends: it serves `ssh.graftyard.dev`, and the drill (step 7) passes. The day also runs `pager-ledger`'s first-deploy checklist (`build/BUILD-PLAN.md`, M8-WP9), and enables the formats and switches listed beside it: F404's `LOG_KEEP` rule and F62 group 9's memberships, and F406's account purge, `FormatsEnable` with 0x12.36, 0x14.17, 0x10.8 and 0x11.9 (its three bed cases passed on main `e4062c69`, so R1 is built from that commit or later; then an admin `{"early": true}` delete of a throwaway account, read back) | about $2 | $5 for the day. A rollback stops the step |
| 6 | **Lifeboats**, two hosts. R50 first: the validation zone, its DNS token and one Let's Encrypt staging order through `acme::order`, then the real certificate. Then `lifeboat init`, `feed.json` with an export-bucket read token, `lifeboat bundle`, `start.sh`, `enroll` one developer, and a clone through the lifeboat read back against the install | $0 on Cloudflare | none on Cloudflare; host bills only |
| 7 | **LR-5's drill**, 24 h or more after step 3, so the vault holds a day. A drill install under its own test prefix (`graft-m8drill`), never `graft-prod`, so its teardown passes the guard: `genesis --restore-from vault:<vault account> --cutoff <a minute ago>`, `restore plan`, `restore apply`. Passes when every chain reaches its index byte for byte, leads and takes a write, as `tests/restorebed` checks it. Torn down after, then read back | about $3 to $4 | $8, or 4 h |
| 8 | **graft-m3f's whole teardown**, 7 days after step 4 with no SSH session left on m3f's fronts (Workers Logs `ssh-hops`). In `tests/m7/wp7/teardown.sh`'s order (shards, queue consumers, scripts, container applications, buckets emptied and deleted, queues), then its prefixed secrets, tokens and images, then a read-back by prefix. **Kept:** `SSH_HOST_KEY_A` and `_B`, which production now binds; the guard refuses both names. The teardown ends F331's and F358's leftover repositories with it | $0 | A read-back that names a `graft-prod` resource, or either host-key secret missing, stops it |

**About 4 days of calendar time after step 0**, mostly dwells and soaks: step 2 on day 1, step 3 on day 2, steps 4 and 5 on days 2 to 3, step 7 on day 3 or 4, step 8 on day 10. Step 6 runs whenever the hosts are ready.

### Why production binds graft-m3f's host-key secrets

`workers/site/deploy.mjs --ssh <store>` binds the store's `SSH_HOST_KEY_A` and `_B` by those names, with no prefix (R60). The account has one store, and graft-m3f's two slots are already in it.

Binding the same secrets is the only way production can serve SSH from that store without a code change. It also keeps the fingerprints that `ssh.graftyard.dev`'s users already trust.

`hostkeys.mjs` would refuse to write a new slot while graft-m3f's scripts bind it, and drawing new keys would change the host key under every user. After step 8 production is the only binder, so a later rotation goes through `hostkeys.mjs` and `Rotate { SshHostKeys }` as usual.

## What graft-m3f loses

All of it, in step 8, as Ben chose. After step 4 no Spectrum app names graft-m3f's edge, so its site and edge days no longer need `--ssh` (`workers/site/sshguard.mjs`).

M8-WP2 and WP4 ran their last m3f rows on 2026-12-18 and 12-19, and LR-5's first half ran there on 12-19. No open package names graft-m3f after WP9.

## Decisions this plan needs

1. **Approve the plan**, including step 4's in-place origin change and step 8's whole teardown of graft-m3f.
2. **Ben's four items** above, before step 1.
