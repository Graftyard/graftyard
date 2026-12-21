# M8-WP7: the SLO soak, costed plan

**Plan only. Nothing runs until the operator approves it.** I recommend running LR-7 on the production install, `graft-prod`, for 3 days starting once its first site day (M8-WP9 step 5) has ended. The cost is about $8 to $14 a day of added load on top of production's own $4 to $9, so about $25 to $45 for the soak. A separate test install costs about the same, but measures an install nobody will run. Three things must hold first, and they are listed below.

**What LR-7 measures.** Three days or more of steady mixed load, read from `SLO_STREAM` with `graftyard slo query`. Reads, writes and web pages must each stay inside their SLO budget (`design/DESIGN.md`, "Downtime", SLOs). The same window also settles R41: one day of a loaded install's `site_health` with no fault, read for each observer's burn.

## How a 3-day window is judged

A minute is bad when more than 5% of a journey's requests return 5xx (`crates/release/src/traffic.rs`, `bad`; `cli/src/alerts.rs`, `bad_minutes`). The budgets are monthly, so a 3-day window gets 3/30.4 of each, and only whole minutes count:

| Journey | Target | Monthly budget | 3 days, prorated | Pass at |
| --- | --- | --- | --- | --- |
| Reads: git fetch, REST and GraphQL reads | 99.99% | 4.3 min | 0.42 min | **0 bad minutes** |
| Writes: push, merge, REST writes, leases, tasks | 99.95% | 21.6 min | 2.13 min | **at most 2** |
| Web pages | 99.9% | 43.2 min | 4.26 min | **at most 4** |

The 90% rule does not loosen this: reads allow no whole minute in 3 days. A provider-wide event inside the window, like the ones in "Downtime" that "break every target in its month", fails the row, and the row is run again. The plan does not exclude such an event after the fact.

**Each journey needs enough requests a minute.** With fewer than 20 requests in a minute, one 5xx makes it bad. The load therefore sends at least 60 requests a minute on each journey, so one stray 5xx in a minute stays under 5%.

## SLO_STREAM does not count two of the design's journeys

`design/DESIGN.md`'s web line also names "Actions job start" and "webhook first attempt", and the admin guide says the SLO query covers Actions job starts. The edge's `journey` (`crates/release/src/traffic.rs`) classes only edge requests: reads, writes and other GETs as web. A job start is a runner acquire, and a webhook is a queue consumer's delivery, so neither is in the stream [code read]. This is recorded as F409 (`decisions/OPEN-QUESTIONS.md`).

Job starts now reach the stream: the edge classes a runner's `acquirejob` as `job-start` in the web journey (F409, fixed at $0, 2026-12-19). For this soak both are also read from the load's own records. Job start uses each CI push against its job's first `started_at` (`tests/m8/wp7/soak.mjs`, the job reader; a job not started 300 s after its push [guess] is bad). Webhook first attempt uses each delivery's first attempt from the hook's deliveries list, and a sink Worker counts what arrived. Both are judged by the web budget's minute rule. A stream row for first attempts, from the delivery consumer, is $0 work for later.

## Why production, after its first site day

| | `graft-prod` after WP9 step 5 | A separate test install, `graft-m8soak` |
| --- | --- | --- |
| Production-shaped | Yes: three sites, `graft-ops` paging Ben's destination, the vault, the real host and SSH | A copy, unless built with every one of those |
| `SLO_STREAM` | Production's own, needed anyway | Its own stream, sink and pipeline |
| Real traffic | Ben's and early users', mixed in | None |
| Added cost a day | about $8 to $14 of load | about $9 to $16: idle install plus the same load |
| One-time cost | $0 | about $4 to $6 install, about $1 teardown |
| What it proves | the install that launches | an install that will be torn down |
| Risk | test data and load on production | none to production |

**The risks of running on production, and how each is held:**

1. **Test data stays in production.** Repositories, users and comments become production history, in the vault, which never deletes `entries/` or `feed/` objects. A site admin's delete is a 90-day tombstone with no purge (F406). The load therefore uses one org, `graftyard-soak`, with 3 repositories and 20 users, all named as test data. After the soak the repositories are purged with the admin purge route and the users are deleted. Their identity rows stay as tombstones, which Ben accepts or refuses.
2. **The load hides a real outage, or causes one.** The load is about 0.1% of the 2,000-developer tier's mean and far below what BF-62 drove on one group. It runs in its own org's chains, so no customer group carries it. The driver stops itself on any page from `graft-ops`, and the lead decides whether to resume.
3. **The soak spends production's budget.** It is read on its own: the load Worker under the `graft-m8soak` prefix, and production's spend by `graft-prod`. Both count toward the account's $180 stop and $200 limit.
4. **A site day inside the window.** None is planned. If one has to run, it runs, because a drained site day under load is what the write budget is meant to absorb. The window is still read as one.

The prefix guard does not stop a load client that only sends requests, and it should not. Production's teardown guard is unaffected, because the load client lives under `graft-m8soak`, which the guard allows.

## What has to hold first

1. **WP9 is approved and run through step 5.**
2. **Production binds `SLO_STREAM`.** WP9 step 2 must create production's Basin stream, sink and pipeline (`tests/m7/wp12/gcon.sh` shows how) and deploy the edge with `--slo-stream <id>`. The m2b edge days have left it out since gcon2. Without it there is nothing to read.
3. **The load client survives 3 days.** BF-62's client (`tests/m7/wp4/load/cal.mjs`, `drive.mjs`) has run 108 minutes at most, so the soak has its own: `tests/m8/wp7/soak.mjs`, one Durable Object whose alarm fires each minute, sends that minute's commands at the fixed rates and counts every answer into a per-minute SQLite row, so an object restarted mid-run resumes at the next minute from storage. Each alarm also runs the job and delivery readers, and the same Worker is the hook's sink, checking each delivery's signature. The orb only reads `/status`, which judges whole minutes. `tests/m8/wp7/bed.mjs` runs it for 30 minutes in local workerd against a fake edge with planted bad minutes and a workerd restart halfway, and passes only when the verdict names exactly the planted minutes (step 0 below). Step 1's tools are built too: `soakctl.mjs` deploys the Worker as `graft-m8soak-soak` (after `tests/fanout/prodguard.py` on the prefix) with its two secrets drawn once, starts, watches and deletes it; `seed.mjs` seeds the org through the product's own site-admin routes; and `soak.yml` is the workflow, whose job runs on one ephemeral runner a job, each registered with `graftyard runners register` (see "Step 1's tools" below).

## Step 1's tools

Step 1 runs three commands from the orb, and `tests/m8/wp7/soakbed.sh` runs the same three against a local install (migbed's: the site's and the edge's own builds, test-faults, in local workerd) at $0:

1. `node tests/m8/wp7/soakctl.mjs deploy <dir>` deploys `soak.mjs` as `graft-m8soak-soak` on workers.dev, with `TOKEN` and `SINK_KEY` drawn once into `<dir>` (0600) and put as secrets. It runs `tests/fanout/prodguard.py` on the prefix and the name first, so `PREFIX=graft-prod` stops before any call. `sink` prints the hook URL.
2. `node tests/m8/wp7/seed.mjs <edge> <site admin token file> <sink url> <dir>` seeds through the product's own routes as a site admin: `POST /admin/users` and an impersonation token for each user (`repo`, `workflow`, and `admin:org` for the org's admin), `POST /admin/organizations`, org and team membership, the repositories with `auto_init` and push for the team, the issues, the soak workflow (`soak.yml`: `on: push` to `soak-ci/**`, `runs-on: [self-hosted, soak]`), the PR the web pages show, and a hook to the sink with a fresh secret. It writes `<dir>/spec.json` (0600) and is resumable: a second run changes nothing.
3. `soakctl.mjs start`, then `watch`, which reads `/status` and the prefix's spend every 10 minutes and stops the soak at $20 a day on the prefix, after five failed spend reads, or on a page; `stop` and `down` delete the Worker and read back that it is gone.

The runner is ephemeral, one job a registration, so the soak host runs a loop: `graftyard runners register --repo graftyard-soak/s1 --labels self-hosted,soak --out <f>`, then `./run.sh --jitconfig "$(cat <f>)"`, then again. Each push carries the workflow in its tree, so a CI branch's commit names it.

**The dry run passed (2026-12-19), 18 of 18 checks** (`bash tests/m8/wp7/soakbed.sh`, about 20 minutes on reused builds). The seed made 4 users, 2 repositories, 6 issues, the PR and the hook in 12 s, and its second run changed nothing. The soak ran 10 minutes of 60 s at a quarter of the plan's rates (0.5 reads, 0.25 writes and 0.25 web pages a second), with CI every 2 minutes. It sent 300 reads and 172 writes, every one answered 2xx, and no journey had a bad minute. All 5 CI pushes started a run, each taken by a fresh runner registered with `graftyard runners register` and finished with success, and all 5 job starts were judged good. The deliveries reader counted 172 first attempts, none bad, and the sink received the same 172, every one signed. `watch` followed the soak to `done`; with the spend stub at $25 it stopped the soak and exited 2. `down` stopped it, and `PREFIX=graft-prod` was refused before any call. The 150 web pages answered 404, because the bed has no `graft-front`. A 404 is not a failed request, so the web journey proves only the client and the counting, not the pages, which production's front serves. The bed caught two client bugs that the fake edge accepted: the commits read now asks for `GET /commits/{main}` (the list route answered 404 on this install) and the branch delete is `DELETE /git/refs/heads/...`.

The bed differs from production in four places: the site admin comes from `/_bed/identity` (production's comes from `graftyard admin account --site-admin`, which opsbed checks); the Worker runs in local workerd without `global_fetch_strictly_public` so it reaches loopback, and `soakctl.mjs` points at it with `LOCAL`; the runner reaches the install's name through a local HTTPS front (envbed's); and graft-ops is a stand-in that wraps the hook secret under a fixed test key. The bed's state must sit on tmpfs: on this orb's disk (about 19 kB/s of synced writes) a new group does not lead inside the lookup's 20 s, and `POST /admin/users` answers 503 with the login claimed.

## The load

| Journey | Rate | Kinds |
| --- | --- | --- |
| Reads | 2/s | REST repo reads, GraphQL, `info/refs`, a shallow clone every 30 s |
| Writes | 1/s | comments, issue edits, a push every minute, a PR merge every 10 minutes |
| Web | 1/s | `graft-front` pages: repository, PR list, PR view |
| Actions | 1 job every 10 minutes | a one-step workflow on a self-hosted runner, as BM-7's row runs it, kept up 3 days as an orb service, since `graft-prod` has no lifeboat host (`FRAME.md`, "Operator decision, 2026-12-21, scale run shape F; production with no lifeboats") [unverified: the runner has not run 3 days] |
| Webhooks | each event to a sink Worker under `graft-m8soak` | every push, issue and PR event |

## Cost

| Item | A day | Source |
| --- | --- | --- |
| Writes, about 86,000 a day | $5 to $9 | BF-62's $101 to $130 a million commands, on a quieter group [inference: the low end fits] |
| Reads and web, about 260,000 requests | $0.5 to $1.5 | Workers and DO requests, R2 Class B [computed from `research/prices.json`] |
| Git cache: the soak network warm on 2 sites, `standard-2` | $2.7 | $1.37 a container a day [computed]; one network per K14 |
| Load Worker, its Durable Objects and the webhook sink | $0.5 to $1 | BF-62's client, at a far lower rate [inference] |
| **Added load** | **about $8 to $14** | |
| Production's own spend | $4 to $9 | WP9 plan, "Running cost" |
| **Account spend for the soak** | **about $12 to $23 a day** | under the $40 a day LR-7 names |

Three days cost about $25 to $45 of added load, or $36 to $69 counting production's own spend, which is paid either way.

## Steps, each with a stop

| # | Step | Expected | Stop |
| --- | --- | --- | --- |
| 0 | $0, **done** (2026-12-19): the load Worker's alarm loop, the webhook sink, the job and delivery readers, run in a local bed for 30 minutes (`tests/m8/wp7/bed.mjs`). It sent each journey's rate every minute but the restart's, named exactly the planted bad minutes (read 3; web 4 from a first attempt and 17 from a late job; no write), judged all 15 CI pushes, matched the sink's 1,720 signed first attempts to the edge's, counted 1,780 attempts once, and resumed after a workerd restart at minute 15 | $0 | none |
| 1 | Seed `graftyard-soak` on production: 20 users, 3 repositories, a self-hosted runner ("Step 1's tools"; dry-run passed at $0) | under $1 | $3 |
| 2 | 1 hour at full rate; check that each journey gets 60 or more requests a minute in the SLO table, that the Basin totals match Analytics Engine's within 2% (F291's check), and that the web journey's three `graft-front` pages (repository, PR list, PR view) answer 2xx, which the local dry run could not show because its bed has no `graft-front` | about $0.5 | $2 |
| 3 | **The soak**: 72 hours from a 00:00Z start, so `slo query --since` reads whole days. A watchdog reads both prefixes every 10 minutes, and the account's spend | $25 to $45 | $20 a day on `graft-m8soak`; any page from `graft-ops`; the account at $160 |
| 4 | Read: `graftyard slo query --since <day 1>` for each day and for the whole window; job start and webhook first-attempt minutes; each observer's `site_health` burn for R41 | $0 | none |
| 5 | Clean up: stop the load, purge the 3 repositories, delete the 20 users, delete the load Worker and the sink under `graft-m8soak`, and read back | $0 | none |

**Calendar.** Step 0 and step 1's tools are done. Steps 1 and 2 run on the day after WP9 step 5, and the soak then runs 3 days. In WP9's calendar the soak runs on about days 4 to 7, beside step 7's drill, which runs on its own prefix and does not touch production.

## Shrink levers

- **Half the write rate** (0.5/s, still 30 a minute). Saves about $3 to $5 a day. One 5xx then makes 3.3% of a minute, still under 5%, but two in a minute make it bad.
- **No pushes or clones.** Saves the $2.7 a day of git cache, but leaves git fetch and push, the read and write journeys' heaviest kinds, unmeasured. Not recommended.
- **A separate install instead of production.** About the same cost. It removes the test-data risk, but loses what LR-7 is for.

## Decisions this plan needs

1. **Production or a separate install.** I recommend production after WP9 step 5.
2. **Test data in production:** accept that the soak org's identity rows stay as tombstones (F406).
3. **Approve the soak** at a $20 a day stop on `graft-m8soak`, 3 days, above the $10 row cap.
4. **F409:** job starts are in the stream now; webhook first attempts are read from the load's records for this soak, as above, and reach the stream later.
