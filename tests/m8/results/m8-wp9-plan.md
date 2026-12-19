# M8-WP9: the production install, costed plan

**Plan only. Nothing runs until the operator approves it.** The plan builds a production install of Graftyard on new Cloudflare accounts, with its vault and two lifeboats, and serves it on `graftyard.dev`. It then moves `ssh.graftyard.dev` off graft-m3f (R35), runs the install's first site day for LR-9, runs LR-5's restore drill from the install's vault, and tears down graft-m3f's SSH pieces.

**Cost.**

- **Running cost:** about $124 to $270 a month, from `scripts/cost.py`, plus two lifeboat hosts outside Cloudflare.
- **One-time:** about $15 of usage, $25 of Pro overlap and about $15 a year for a validation domain.

**What the operator must do before step 1:**

- Create three Cloudflare accounts and pay for their plans.
- Move `graftyard.dev`'s registration and zone into the install account.
- Buy one small domain for the lifeboat's certificate.
- Provide two lifeboat hosts and a pager destination.
- Generate and hold the customer key.

## The zone has to move, because both domains sit in the test account

`graftyard.dev` and `graftyard.com` are both zones in the shared test account "Graftyard", which every test install uses (graft-m2b, graft-m3f, graft-m4a). Both are registered at Cloudflare Registrar, and both are on Pro, billed monthly at $25 [measured, 2026-12-19: the zones, registrar and subscription APIs, and RDAP].

`graftyard.dev`'s state today:

- One Spectrum app: `ssh.graftyard.dev`, `tcp/22`, with a Worker origin (graft-m3f's edge).
- No DNS records of its own, and no Worker custom domains.
- DNSSEC off, Email Routing off.

`graftyard.com` holds the marketing site (`graftyard-site`).

The install's host must sit on a zone in the install's own account:

- A Worker custom domain cannot be created "on a zone you do not own" [doc: https://developers.cloudflare.com/workers/configuration/routing/custom-domains].
- The Spectrum app's origin is a Worker by its tag (`cli/src/ssh.rs`, `origin_worker_id`), so the app belongs in the account that runs the edge [inference].

So **production on `graftyard.dev` means moving the zone** [doc: https://developers.cloudflare.com/fundamentals/manage-domains/move-domain/]:

1. Add the zone to the new account and choose Pro. The new zone stays Pending, and the old zone keeps serving.
2. Move the registration with Cloudflare Registrar's inter-account move. The new account must accept it within 5 days, and the registration is then transfer-locked for 30 days [doc: https://developers.cloudflare.com/registrar/account-options/inter-account-transfer/].
3. Once the new zone is Active, cancel Pro on the old zone. The old zone reads "Moved" for 7 days and is then deleted.

Test installs lose `graftyard.dev` after the move. None uses a custom hostname on it today. A test row that needs a custom hostname or a Spectrum app moves to `graftyard.com`, which is Pro in the test account and has no Spectrum app.

**Fallback:** put production on a new domain and leave `graftyard.dev` to the tests. That does not meet R35 as written, since R35 names `ssh.graftyard.dev`.

## Running cost: $124 to $270 a month

`scripts/cost.py` prices the install as designed (`design`: three sites, two warm copies, vault account, runner account). Its smallest tier is 50 developers:

| Workload | Per month | With SSH (`--ssh-option`) |
| --- | --- | --- |
| 50 developers (`python3 scripts/cost.py`, `--detail small design`) | $237 | $270 |
| 5 developers: the same model with the small tier's sizes divided by ten [inference] | $124 | $146 |

At either size, most of the bill is fixed cost:

| Line (50 developers, `design`) | Per month |
| --- | --- |
| Two warm `standard-2` shards, memory and disk, never asleep | $166 |
| Pro on `graftyard.dev` | $25 |
| Workers Paid on the install and runner accounts | $10 |
| Vault account: plan, locked copy and writes | $6 |
| R2, Durable Objects, email, and one site loss a year amortized | $30 |
| SSH: three SSH front containers and Spectrum data over 5 GB | $33 |

**The model does not say how many developers the production install serves.** I priced it at the vendor's own use, which is a few developers plus agents. It drops the runner account ($5) if hosted runners stay off. It leaves out the agents account (`scripts/cost_agents.py` adds $23 at 50 developers) unless the operator wants Graftyard-run agents in production.

**Measured against an idle install:** graft-m3f costs $0.49 to $0.52 a day by its script prefix (2026-12-13 to 12-16, `tests/fanout/acctcost.py`), about $15 a month, with no load and its shards stopped between rows. The model's always-warm shards ($79 to $166) are its largest uncertainty. A light install that lets idle shards stop would run nearer $60 to $80 a month [inference].

**Outside `scripts/cost.py`:** two lifeboat hosts with flush-honoring disks, at least 65,536 open files and 3× the repository bytes free (`docs/admin-guide.md`, "The lifeboat"). Each is a small VM, $0 to $10 a month depending on the provider [guess].

## One-time cost: about $15 of usage, plus $25 and a domain

| Item | Estimate | Source |
| --- | --- | --- |
| `graftyard install`'s 4,096 groups | about $2 | `docs/admin-guide.md`, "What you need"; graft-m7r's precreate was $1.48 (F306) |
| Site deploys, smoke pushes, first day idle | about $2 | m3f's site days, $0.09 to $0.58 |
| First site day (one site's `SiteDay`, about 12 h of dwells) | about $2 | idle run cost |
| LR-5 drill: a restore install in the test account, torn down after | about $3 to $4 | graft-m7r's destination, $2.6 to $2.7 |
| Pro on both zones while the new one goes Active | up to $25 | the overlap month |
| A domain for the lifeboat's validation zone | about $10 to $15 a year | registrar list price [guess] |
| **Total** | **about $15 of usage, $25, and the domain** | |

## What the operator creates and pays for

| Item | Plan | Why |
| --- | --- | --- |
| Install account, e.g. "Graftyard Production" | Workers Paid ($5), Containers and R2 on, a container vCPU quota request filed on day 0 | `docs/admin-guide.md`, "What you need" |
| Vault account | Workers Paid ($5) | Required in every mode; its token must not reach the install's operators |
| Runner account | Workers Paid ($5), optional | Only for hosted Actions runners |
| Validation-zone account, with a new small domain as its zone | Free | R50: the lifeboat's `_acme-challenge` CNAME target and its DNS token |
| `graftyard.dev`: zone added to the install account on Pro ($25), then the registrar move accepted | Pro | The section above |
| Two lifeboat hosts | Outside Cloudflare | `docs/admin-guide.md`, "The lifeboat" |
| A pager destination outside the install account (PagerDuty, Slack or a webhook) and a heartbeat monitor | | F394: a `workers.dev` destination in the install's own account gets 404 |
| API tokens for the three accounts, with the permissions `deploy/install/README.md` lists, given to the thread as Amp secrets | | Never pasted into the thread |
| The customer key and the release key, generated and held offline by the operator | | See below |

**Mode and keys.** I recommend self-hosted mode (`Keys { vendor: None }`), since the vendor is the operator here. The operator holds `customer.key` offline and signs six things this plan prepares:

1. The genesis.
2. The `PutVerifyingKey` and first-admin requests.
3. R0's install.
4. Each format enable.
5. The roll's intents.
6. The drill's restore genesis and manifest.

Letting the thread hold the key as a secret is quicker but weaker, and I do not recommend it for production.

## Steps, in order, each with a stop

Usage stops are read with `tests/fanout/acctcost.py` on the install account by prefix, plus the vault account whole. Every step stops at its stop, reverts what it can, and reports before the next step starts.

| # | Step | Expected | Stop |
| --- | --- | --- | --- |
| 0 | **Operator:** accounts, tokens, quota request, keys, pager, hosts, and the zone added Pending on the install account | $0 usage | none |
| 1 | Build R0 from the main commit chosen that day: site, edge, front, ops, workflows and vault builds, and images pushed to the install account's registry. `graftyard release build` signs the folder | $0 | none |
| 2 | Install on `workers.dev`, admin guide steps 0 to 10. Terraform for buckets and queues, `init --mode self-hosted`, three sites in enam, weur and apac plus spares, genesis, install, `graft-ops` with pages, alerts and the vault, `vault init` with its status token, `name-install`, the first site admin, R0 recorded, seal, `enable-formats`. Production flags: no `test-faults`, `--pages`, `--ssh` with new host keys (`deploy/ssh-front/hostkeys.mjs`), `--email` only if the operator wants mail. Smoke on `workers.dev`: push, clone, PR, merge, a token, a page reaching the destination, and the vault's `/status` under a minute old | about $4 | $8, or 6 h |
| 3 | 24 h idle soak: `graft-ops` and the vault's crons, no page except the expected first-round ones. The read goes in the results file | about $1 to $2 | $5 for the day |
| 4 | **Zone and SSH cutover**, in a window the operator picks. Terraform's second apply adopts the zone, Pro's rate rules and the custom domain on `graftyard.dev`. The operator moves the registration. Once the zone is Active, `graftyard ssh spectrum --hostname ssh.graftyard.dev` creates the app on the new edge. Both zones answer while the `.dev` NS records propagate (up to 48 h), and graft-m3f's SSH stays up for that time. Check with stock OpenSSH and git, as on 2026-11-20 (`tests/m6/raw/cutover/e2e-m3fcut.log`): a key added, a repository created, a clone, push and fetch over SSH, read back over HTTPS, and the key deleted and refused. **SSH users see a host-key change**: m3f's private host keys live only in its Secrets Store and cannot be read back, so production's new fingerprints are published at `/api/graftyard/v1/meta/ssh` | $25 Pro, under $1 of usage | $2 of usage. If the zone is not Active 2 h after the move, stop and report: the old zone keeps serving until it reads "Moved" |
| 5 | **First site day, for LR-9.** R1 from main signed and put in the release bucket, then `graftyard release roll` through site a's `SiteDay` (drain, 1%, 10%, 50%, 100%, undrain, about 12 h with 2 h dwells). `graft-ops`' own gates roll back a breach. LR-9 is read once that day ends: it serves `ssh.graftyard.dev`, and the drill (step 7) passes | about $2 | $5 for the day. A rollback stops the step |
| 6 | **Lifeboats**, two hosts. R50 first: the validation zone, its DNS token and one Let's Encrypt staging order through `acme::order`, then the real certificate. Then `lifeboat init`, `feed.json` with an export-bucket read token, `lifeboat bundle`, `start.sh`, `enroll` one developer, and a clone through the lifeboat read back against the install | $0 on Cloudflare | none on Cloudflare; host bills only |
| 7 | **LR-5's drill**, 24 h or more after step 3, so the vault holds a day. A drill install (`graft-m8drill`) in the test account, never the production account: `genesis --restore-from vault:<vault account> --cutoff <a minute ago>`, `restore plan`, `restore apply`. Passes when every chain reaches its index byte for byte, leads and takes a write, as `tests/restorebed` checks it. Torn down after, then read back | about $3 to $4 | $8, or 4 h |
| 8 | **graft-m3f's SSH teardown**, 7 days after step 4 with no SSH session left on m3f's fronts (Workers Logs `ssh-hops`): its `-sshfront` container applications, the `SSH_HOST_KEY_A` and `_B` secrets, and its edge's `--ssh`. Read back: no `-sshfront` application, and no Spectrum app left in the test account | $0 | none |

**About 4 days of calendar time after step 0**, mostly dwells and soaks: step 2 on day 1, step 3 on day 2, steps 4 and 5 on days 2 to 3, step 7 on day 3 or 4, step 8 on day 10. Step 6 runs whenever the hosts are ready.

## What graft-m3f keeps or loses

Step 8 removes only what serves SSH. After step 4 no Spectrum app in the test account names graft-m3f's edge, so `workers/site/sshguard.mjs` stops requiring `--ssh` on its site and edge days.

**Choice for the operator:** keep graft-m3f as a test install (about $15 a month idle, measured), or tear it down whole as graft-m7r was (`tests/m7/wp7/teardown.sh`'s order: shards, queue consumers, scripts, container applications, buckets emptied and deleted, queues, secrets, tokens, images, then a read-back by prefix). A whole teardown ends F331's and F358's leftover repositories with it. M8-WP2 and WP4 ran their last m3f rows on 2026-12-18 and 12-19, and LR-5's first half on 12-19. No open package names graft-m3f after WP9.

## Decisions this plan needs

1. **Approve the plan,** including the zone move of `graftyard.dev`, or choose the fallback (production on a new domain).
2. **The install's host:** `graftyard.dev` itself, or a name under it such as `git.graftyard.dev`. SSH is `ssh.graftyard.dev` either way.
3. **Who holds the customer key:** the operator offline (recommended), or the thread as a secret.
4. **Hosted runners and Graftyard-run agents in production:** off (recommended at launch), or on with their accounts.
5. **graft-m3f after step 8:** keep it as a test install, or tear it down whole.
