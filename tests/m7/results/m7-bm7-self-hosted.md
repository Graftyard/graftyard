# BM-7's self-hosted row, option (A), on graft-m7h (2026-12-08)

A self-hosted install went from Terraform through `graftyard seal`. After the seal, `graft-ops` alone rolled a signed
release onto every script, `FormatsEnable 20.2` reached the edge with no deploy, and the HTTPS and `gh` journeys
passed. The Actions job did not run: the sites had no run-service key, and nothing can add a binding after the seal
(F337). Row 2 bound it and failed on the sites' host. The seal now refuses an install missing anything a sealed install
can never gain (`decisions/DECISIONS.md`, "`seal-actions-bindings`"). On row 3 the seal passed first time and one
Actions job ended `Success` on an unmodified runner ("Actions rerun", below). Spend: $2.79 for row 1, $1.85 for row 2
and $1.61 for row 3 on the `graft-m7h` prefix, $6.25 of the day's $8 stop. Row 1's roll used `GATE=pass` and 60 s
dwells, so a sealed install still cannot roll (R47, `tests/m7/results/m7-r47-sealed-plan.md`).

This is the row `tests/m7/results/m7-bm7-self-hosted-plan.md` planned, under the lead's GO of 2026-12-08 (T-01a17bda).
It covers the gaps that `tests/m7/results/m7-bm7-audit.md`, "1b" and "1c", found in BM-7's self-hosted clause.
Every phase ran through `tests/m7/hosted/bm7sh.sh`, and its logs are in `tests/m7/raw/bm7sh/`. All times are UTC.

## Result by step

| Step | Time | Result |
| --- | --- | --- |
| `start` | 17:36:56Z | The product tree matched origin/main `4bfab027d`, and nothing named `graft-m7h` existed in the three accounts. The zone had no `http_ratelimit` entrypoint (10003) |
| `tf` | 17:37 to 17:38 | 1 imported (the zone), 13 added: three site buckets in ENAM, WEUR and APAC, the export and release buckets, queues, and the two rate rules (entrypoint `3f29270a`) |
| `init` | 17:38 to 17:43 | `init --mode self-hosted` with the vault and runner accounts. Sites a and b were added. Site c failed twice on the latency probe; see "Site c's join" |
| `sites` | 17:43 to 17:45 | The site day, exit 0 |
| `genesis` | 17:45 to 18:07 | `genesis --offline-keys` named no vendor key. The genesis committed at `Release` index 3, and all 1,024 `Names` shard groups started. 6 of 192 `Tokens` ranges did not; see "Tokens precreate" |
| `ops` | 18:20 to 18:24 | `Keys` with the row's executor and drain keys (index 7). The deploy token was minted into the store, then Workflows, `graft-ops` with its every-minute cron, `graft-front`, the sites bound to `graft-ops`, and the edge |
| `front` | 18:24 to 18:28 | Terraform with `front_script` added `git-m7h.graftyard.dev` as `graft-front`'s custom domain. The first run added nothing; see "Script fixes" |
| `vault` | 18:30 | `vault init` in the vault account, with 5 lock rules of 35 days and an install-scoped export token |
| `seal` | 18:31 to 18:32 | `sealed = true`. Every site, edge, Workflows, ops and front deploy tool and `sites add` refused with "this install is sealed", and no script got a new version |
| `bundles`, `put` | 18:32 | R1 `ecb6b749` was built from the same tree (test-faults builds; `formats.txt` holds 55 formats with 20.2), signed and verified, and put in the release bucket |
| `roll` | 18:33 to 20:46 | See "The roll" |
| `seed` | 18:55 | Owner `m7ho`, writer `m7hw`, org `m7horg`, team `writers` with push, and `m7horg/app` with `main` protected (the `ci` check and one review) |
| `before`, `enable`, `after` | 18:56, 19:53 | See "F247" |
| `git` | 19:54 | A stock `git clone`, a `git push` and a second clone through the custom domain |
| `j2` | 19:54 | Journey 2 with `gh`: every check passed |
| `j4` | 19:55 | Journey 4 over HTTPS: every check passed |
| `actions` | 19:55 | **Not run (F337).** Runner registration answered 503 "Binding `RUN_SERVICE_KEY` is undefined" |
| `tags` | 20:47 | See "The roll" |
| `revoke`, `teardown` | 20:47 to 20:52 | See "Teardown and spend" |

## The roll: `graft-ops` alone moved every script to R1

`graftyard release roll` ran from 18:33Z. `graft-ops` took `ReleaseUploaded` at 18:38Z, five minutes after the put,
on its 5-minute executor cadence. Then came one intent at a time, each a signed `Release` entry:

| Intent | Started | Steps |
| --- | --- | --- |
| `SiteDay` site 0 | 18:38Z | drain, 1%, 10%, 50%, 100%, undrain, hold (60 s dwells) |
| `SiteDay` site 1 | 19:00Z | the same |
| `SiteDay` site 2 | 19:26Z | the same |
| `SiteDay` Workflows | 19:51Z | 1%, 10%, 50%, 100% |
| `EdgeRoll` | 20:11Z | 1%, 10%, 50%, 100% |
| `OpsRoll` | 20:31Z | 1%, 100%; the roll answered `done` at 20:46:22Z |

Each site day took about 22 to 25 minutes, and the whole roll took 2 h 13 min. No step was held for 30 minutes, so the
row did not stop. At the end every site, Workflows, the edge and `graft-ops` ran one version at 100% tagged
`1-ecb6b749dc53`, and the view's `site_release` read `ecb6b749` for sites 0, 1 and 2 (`tags.log`).

R1 has no `front/` folder, so the roll skips `FrontRoll`, and `graft-front` stays on its Wrangler version (the lead's
ruling).

## F247: a format enabled after the seal reaches the edge

- **Before** (18:56Z, sites on R0): `POST /api/v3/user/keys` answered 503 "SSH keys need record format 20.2, which
  FormatsEnable has not enabled".
- **`FormatsEnable 20.2`** (19:53:24Z), signed with the customer key and the release key, committed at `Release` index 57
  once every site reported R1 `ecb6b749`. The view then read `enabled: 1`.
- **After:** the first try at 19:53:33Z still answered 503. The second, 10 s later, answered 201, and `GET /user/keys`
  listed the key. This is F247's measured lag: about 20 s from the commit to the first 201, within the edge's view
  refresh (`POINTER_TTL` and the refresh beside a request, `edge-enabled-view`), with no deploy and no variable change.
- **The variable never changed** [measured]. The edge's live `FORMATS_ENABLED` lacked 20.2 after the commit (19:53Z,
  `after.log`) and at teardown (20:47Z, `tags.log`), although `graft-ops` ran the `EdgeRoll` after the commit. On a
  sealed install nothing refreshes it, so a cold isolate refuses 20.2 until its view loads. The question of what should
  refresh it is in OPEN-QUESTIONS F247.

## Journeys

| Journey | Checks | Result |
| --- | --- | --- |
| HTTPS git | clone `m7horg/app`, push `bm7sh-git`, a second clone sees head `9e98176d` | 3 of 3 pass |
| Journey 2 (`gh`) | writer clones and pushes; `gh pr create` #1; `gh pr merge` refused before the review and the check; `gh pr review --approve`; `POST /statuses` ci success; `gh pr merge --merge`; `gh pr view` MERGED; `gh pr list --state merged`; `main` is the merge commit | 10 of 10 pass |
| Journey 4 (HTTPS) | a late PAT clones and pushes; `DELETE /applications/{gh}/token`, then its push fails with "Authentication failed" and `GET /user` answers 401; the member removed from `m7horg`, then a live PAT's push fails with "not found"; the kept PAT still authenticates | 9 of 9 pass |
| Actions | one `workflow_dispatch` job on an unmodified `actions/runner` 2.338.2 in the orb | not run: 503 at registration (F337) |

Journey 4 is BM-3's, approved for this row by the lead. SSH is F309's line and does not run here.

## Actions: a sealed install without the run-service key can never run Actions (F337)

The row deployed the sites without `--run-key`, and the plan did not name it either. So no site bound
`RUN_SERVICE_KEY`, and the edge had no `RUN_SERVICE_PUBLIC`. Once sealed, nothing can add them: `graft-ops` uploads
each version with the deployed version's bindings (`ops::upload_metadata`), and no intent adds a binding. `Rotate` only
swaps slots a version already binds. This is the case `m7-byoc`'s Flip names.

The lead ruled it a design gap and closed it at the seal. `graftyard seal` now reads every site's and the edge's
bindings and refuses, naming each missing one, unless `--no-actions` is passed (OPEN-QUESTIONS F337;
`decisions/DECISIONS.md`, "`seal-actions-bindings`"). An intent that adds a binding after the seal is F337's flip.

Two of the lead's rulings also stand as gaps, not passes:

- The edge lists no 21.5, so a job would run without a job token. The job-token mint is not exercised on a sealed
  install.
- The bundles are test-faults builds, so `/_bed/identity` could seed the accounts (R14).

## Defaults a sealed install keeps: the audit

After row 2 failed on `GRAFTYARD_HOST`, the lead asked for every variable and binding the sites, edge, `graft-ops`,
Workflows and `graft-front` read through a default, and whether a self-hosted install on another host gets it wrong
($0, read from the code). The seal now refuses every row marked **seal** (`cli/src/genesis.rs`, `SEALED_NEEDS`;
`deploy/install/README.md`, "What the seal checks").

| Script | Setting | Default when unset | Wrong on a sealed self-hosted install? | Now |
| --- | --- | --- | --- | --- |
| site | `GRAFTYARD_HOST` | `graftyard.dev` (`hookseq.rs`, `api_host`) | Yes: the Actions OAuth audience, run-service URLs, webhook payloads and emails name it (row 2's 400) | **seal**: equals the host |
| site | `OPS` | none: hook secrets fail "no graft-ops binding" | Yes: no webhook is signed | **seal**: bound |
| site | `RUN_SERVICE_KEY` | none: Actions answers 503 | Yes, for Actions (row 1's 503) | **seal**: bound unless `--no-actions` |
| edge | `HOST` | `graftyard.dev`; `deploy-edge.mjs` always sets the `workers.dev` name | Yes: routing, SAML, the OIDC issuer, runner URLs and API `url` fields name the wrong host | **seal**: equals the host |
| edge | `OPS` | none: minting, hook wraps, LDAP and Actions secrets fail | Yes | **seal**: bound |
| edge | `EXPORT` | `export/batches` answers 503 | Yes: the vault, which self-hosted requires, pulls nothing | **seal**: bound |
| edge | `RUN_SERVICE_PUBLIC` | none: `/_services` answers 503 | Yes, for Actions | **seal**: bound unless `--no-actions` |
| ops | `WORKFLOWS` | "no WORKFLOWS binding" | Yes: member replacement and placement restore fail | **seal**: bound |
| ops | `DRAIN_KEY` | none: drain and undrain steps fail | Yes: no site day can run | **seal**: bound |
| ops | `SECRETS_WRAP_KEY_A` | none: `/wrap`, `/unwrap` and `/actions/*` answer 503 or 422 | Yes: hook, LDAP and Actions secrets | **seal**: bound |
| ops | `READ_TOKEN` (or slots) | the daily jobs page "read token" | Yes: bucket location and `place_learners` never run | **seal**: bound |
| ops | `GATE`, `STEP_DWELL_MS`, `FIRST_DAY_MS` | the real gate and the design's dwells | Product builds read them, and a test value would be carried forever (`GATE=pass` passes every gate) | **seal**: unset |
| ops | `GATE` unset | the real gate: `OpsRoll`, Workflows' site day and `ContainerDay` stay pending | Yes, and no value is right | F337 (b), R47 |
| site | about 25 feature flags (`GRAFTYARD_PUSH_TRIGGER`, `_PR_TRIGGER`, `_REUSABLE`, `_JOB_TOKENS`, `_ACTIONS_CACHE`, `_ARTIFACTS_V4`, `_ENVIRONMENTS`, `_DEPLOYMENTS`, `_ACTIVITY`, `_APP_HOOKS`, `_AUDIT`, `_GC*`, `_ROLLUP`, `_LAST_PUSH` and others) | off | Off for good: each turns on with its format by a site day. With `GRAFTYARD_AUDIT` off, a transfer or fork commits its name and never finishes | F337 (a) |
| edge | `GRAFTYARD_ARTIFACTS`, `GRAFTYARD_MIGRATIONS` | off: the routes answer 404 | Off for good, as above | F337 (a) |
| edge, site, ops | `PAGES`, `TRAFFIC`, `PAGER_DEST`, ops `slots`, web assets (`--web`) | no pages, no learners from traffic, no `Rotate` switch, no web app | Cannot be added later | F337 (c) |
| edge | `PLAN`, `EDGE_CAP_BYTES` | `pro` and 80 MB, which `deploy-edge.mjs` always sets | Yes on a Business or Enterprise zone: pushes stay capped | F337 (c) |
| site | `SHARD_INSTANCE` | `standard-2` | Fine at the 50-developer tier; larger tiers need a site day | F337 (c) |
| all | `SSH_*`, `ACTIONS_OIDC_KEY_*`, `EMAIL*`, `RING_KEY`, `GRAFTYARD_INSIGHTS`, `RATE_LIMITS`, `PUSH_CAPS`, `MANAGED`, cell variables | off | Options an install may leave off; some cannot be turned on later | Not checked |

No product build reads a test-faults variable: `GRAFTYARD_FAULTS`, `BED_*`, `FORCE_FORMAT*`, `LOGINS`,
`GRAFTYARD_CACHE_LIMIT`, the `OPS_*` overrides and the others sit behind `#[cfg(feature = "test-faults")]`. The
exceptions are `GATE`, `STEP_DWELL_MS` and `FIRST_DAY_MS`, which the seal now refuses. A test-faults build installed by
Wrangler stays until an `OpsRoll` or `EdgeRoll` replaces it. With `GATE` unset, an `OpsRoll` cannot finish (R47), so a
test-faults `graft-ops` could stay for good. Only `GRAFTYARD_HOST` and the edge's `HOST` default to a host name.

## Site c's join and the Tokens precreate

- **Site c's join.** The first `sites add` for site c failed on the latency probe with an HTTP 500 "Worker threw
  exception" page and rolled back cleanly. The second also hit a 500, on site 0's join after the commit. Rerunning the
  same command converged it: no script changed, and every pair was measured (`0 -> 1` 108 ms, `0 -> 2` 142 ms, `2 -> 0`
  250 ms, `2 -> 1` 151 ms; `init-sitec.log`). graft-m7s saw the same (F218, F267).
- **Tokens precreate.** `install` committed the genesis and created every `Names` group. 6 of 192 `Tokens` ranges
  answered 503 "created, but no member leads" for one shard each. The first rerun left 3 ranges, which failed on the
  orb's connection to the edge ("tls connection init failed", `install-rerun.log`). The second created all 3,072 `Tokens`
  groups (`install-rerun-2.log`). The edge's create is idempotent, so each rerun walks every range again.

## Script fixes during the row

- `front.applied` was tested with `-s`, but `touch` writes an empty file, so the first `front` apply left out
  `front_script`. It is tested with `-e` now.
- The orb's egress proxy answers 502 for every `graftyard.dev` host. The script reaches the install's host directly
  (`NO_PROXY`).
- `zone_ok` refuses Terraform while `~/.graft-m7h/tf.hold` exists. That file was on during the windows F309 (WP7) and
  graft-m7l (WP14) held on the zone.

## Teardown and spend

`revoke` (20:47Z): `graft-ops`' deploy token answered 200 before and 401 after, and the orb's copy was shredded.

`teardown` (20:48 to 20:52Z), in M7-WP1's order: the shard containers swept, queue consumers, 8 scripts, 3 container
applications, every bucket emptied, `terraform state rm cloudflare_zone.install`, then `terraform destroy` (13
destroyed). Then the Workflows, the vault account's bucket and script, the store secrets and the image. The read-back
was empty for scripts, containers, buckets, queues, Workflows, secrets and tokens, with no custom domain on the host.
The zone's `http_ratelimit` entrypoint was gone (10003), as before the row. The zone itself stayed.

Spend: **$2.79** on the `graft-m7h` prefix from 17:36:56Z, read at 20:46:53Z before the teardown. After the
teardown the prefix's figure drops (to $0.40 at 20:52Z), because the account's usage no longer names deleted scripts.
The account's whole day from 17:36:56Z was $8.04, most of it other rows' (`acctcost.py` puts $6.26 under no prefix).
Every `terraform` step ran outside the windows F309 (WP7) and graft-m7l (WP14) held on the zone.

## Actions rerun

### Row 2: the seal check passed hosted, and the job failed on the host

Row 2 ran from 20:52:58Z (logs in `tests/m7/raw/bm7sh-2/`), from 27a38968 (main db500271 plus F337's first check). It
was the same install as row 1 with no roll.

| Step | Time | Result |
| --- | --- | --- |
| `tf` | 21:18Z | 1 imported, 13 added. It waited on graft-m7l start 4's window |
| `init` | 21:19Z | All three sites joined on the first try. Main's join retry was new since row 1 |
| `genesis` | 21:21 to 21:41Z | Index 3 and every `Names` group. 1 of 192 `Tokens` ranges failed ("no member leads"); one rerun created all 3,072 |
| `ops`, `front`, `vault` | 21:41 to 21:45Z | As row 1. `git-m7h.graftyard.dev` answered 200 |
| `seal` (first) | 21:45:24Z | **Refused**: "graft-m7h-site-a has no RUN_SERVICE_KEY, graft-m7h-site-b ..., graft-m7h-site-c ..., graft-m7h-edge has no RUN_SERVICE_PUBLIC", with `sealed = false`. No deploy tool ran |
| `runkey` | 21:46Z | The run-service key went into the store. The sites were deployed with `--run-key` and the edge with `RUN_SERVICE_PUBLIC`, and all four read back |
| `seal` (second) | 21:47:36Z | Sealed. Every deploy tool and `sites add` refused, and no script got a new version |
| `seed` | 21:48Z | As row 1 |
| `actions` | 21:49Z | **Failed.** Registration answered 201, but the runner's OAuth exchange answered 400 `invalid_client` and the runner exited (`actions.log`). The sites had no `GRAFTYARD_HOST`, so the leader checked the assertion's audience against `https://graftyard.dev/_services/oauth/token`. The edge had handed the runner `https://git-m7h.graftyard.dev/_services/oauth/token` |
| `revoke`, `teardown` | 21:55 to 21:59Z | Token 401. Empty read-back, 13 destroyed, and no ratelimit entrypoint |

Row 2 spend was $1.85, read before its teardown. The lead ruled the host gap part of F337 and asked for the audit above
before row 3.

### Row 3: the Actions job ran on a correctly sealed install

Row 3 ran from 22:51:54Z (logs in `tests/m7/raw/bm7sh-3/`), with every script built from 94c6c7133, main with the full
seal check. It was the same install with no roll, under a $3 stop for the row and $8 for the day. This time `sites`
deployed the sites with `GRAFTYARD_HOST` and `--run-key` from the start, and the edge got `RUN_SERVICE_PUBLIC`.
`graft-ops`'s executor file set no gate or dwells and named the read token and wrap key slot A.

| Step | Time | Result |
| --- | --- | --- |
| `tf` | 22:52Z | 1 imported, 13 added (entrypoint `d3a73aa2`) |
| `init`, `sites` | 22:52 to 22:55Z | All three sites joined on the first try. A read-back of sites a and c showed `GRAFTYARD_HOST` = `git-m7h.graftyard.dev` and `RUN_SERVICE_KEY` bound |
| `genesis` | 22:55 to 23:15Z | Index 3, all 3,072 `Tokens` and 1,024 `Names` groups on the first pass |
| `ops`, `front`, `vault` | 23:15 to 23:21Z | Deploy and read tokens and wrap key A in the store. `git-m7h.graftyard.dev` answered 200 |
| `seal` | 23:20:54Z | **Sealed on the first try.** Every deploy tool and `sites add` refused, and no script got a new version |
| `seed` | 23:22Z | As row 1 |
| `actions` | 23:23:15 to 23:24:04Z | **Passed.** Registration 201, dispatch 201, and `First job` ended `Success` 29 s after dispatch, on an unmodified runner |
| `revoke`, `teardown` | 23:25 to 23:28Z | Deploy token 401 after revoke. Read token revoked, 13 destroyed, empty read-back for scripts, containers, buckets, queues, Workflows, secrets and tokens, and no ratelimit entrypoint |

Row 3 spend was $1.61, read before its teardown. The day was $6.25 of its $8 stop over the three rows.
