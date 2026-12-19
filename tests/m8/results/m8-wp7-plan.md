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

For this soak both are read from the load's own records instead. Job start uses each run's commit time against its job's start, as BF-54 read it. Webhook first attempt uses each delivery's first attempt status from the delivery log. Both are judged against the web budget's minute rule. Adding them to the stream is $0 work for later.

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

1. **Test data stays in production.** Repositories, users and comments become production history, in the vault, which never deletes `entries/` or `feed/` objects, and on any lifeboat. A site admin's delete is a 90-day tombstone with no purge (F406). The load therefore uses one org, `graftyard-soak`, with 3 repositories and 20 users, all named as test data. After the soak the repositories are purged with the admin purge route and the users are deleted. Their identity rows stay as tombstones, which Ben accepts or refuses.
2. **The load hides a real outage, or causes one.** The load is about 0.1% of the 2,000-developer tier's mean and far below what BF-62 drove on one group. It runs in its own org's chains, so no customer group carries it. The driver stops itself on any page from `graft-ops`, and the lead decides whether to resume.
3. **The soak spends production's budget.** It is read on its own: the load Worker under the `graft-m8soak` prefix, and production's spend by `graft-prod`. Both count toward the account's $180 stop and $200 limit.
4. **A site day inside the window.** None is planned. If one has to run, it runs, because a drained site day under load is what the write budget is meant to absorb. The window is still read as one.

The prefix guard does not stop a load client that only sends requests, and it should not. Production's teardown guard is unaffected, because the load client lives under `graft-m8soak`, which the guard allows.

## What has to hold first

1. **WP9 is approved and run through step 5.**
2. **Production binds `SLO_STREAM`.** WP9 step 2 must create production's Basin stream, sink and pipeline (`tests/m7/wp12/gcon.sh` shows how) and deploy the edge with `--slo-stream <id>`. The m2b edge days have left it out since gcon2. Without it there is nothing to read.
3. **The load client survives 3 days.** BF-62's client (`tests/m7/wp4/load/cal.mjs`, `drive.mjs`) has run 108 minutes at most. For the soak it runs as a Worker with a Durable Object alarm loop, at a fixed rate. The orb only reads its progress. That loop is built and run for 30 minutes in a local bed at $0 first [unverified until then].

## The load

| Journey | Rate | Kinds |
| --- | --- | --- |
| Reads | 2/s | REST repo reads, GraphQL, `info/refs`, a shallow clone every 30 s |
| Writes | 1/s | comments, issue edits, a push every minute, a PR merge every 10 minutes |
| Web | 1/s | `graft-front` pages: repository, PR list, PR view |
| Actions | 1 job every 10 minutes | a one-step workflow on a self-hosted runner, as BM-7's row runs it, kept on a host that stays up 3 days (a WP9 lifeboat host or the orb as a service) [unverified: the runner has not run 3 days] |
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
| 0 | $0: the load Worker's alarm loop, a webhook sink, the job and delivery readers, and F409's two journeys read from the load's records, run in a local bed for 30 minutes | $0 | none |
| 1 | Seed `graftyard-soak` on production: 20 users, 3 repositories, a self-hosted runner | under $1 | $3 |
| 2 | 1 hour at full rate; check that each journey gets 60 or more requests a minute in the SLO table and that the Basin totals match Analytics Engine's within 2% (F291's check) | about $0.5 | $2 |
| 3 | **The soak**: 72 hours from a 00:00Z start, so `slo query --since` reads whole days. A watchdog reads both prefixes every 10 minutes, and the account's spend | $25 to $45 | $20 a day on `graft-m8soak`; any page from `graft-ops`; the account at $160 |
| 4 | Read: `graftyard slo query --since <day 1>` for each day and for the whole window; job start and webhook first-attempt minutes; each observer's `site_health` burn for R41 | $0 | none |
| 5 | Clean up: stop the load, purge the 3 repositories, delete the 20 users, delete the load Worker and the sink under `graft-m8soak`, and read back | $0 | none |

**Calendar.** Step 0 takes 1 to 2 days of $0 work and can start now. Steps 1 and 2 run on the day after WP9 step 5, and the soak then runs 3 days. In WP9's calendar the soak runs on about days 4 to 7, beside step 7's drill, which runs on its own prefix and does not touch production.

## Shrink levers

- **Half the write rate** (0.5/s, still 30 a minute). Saves about $3 to $5 a day. One 5xx then makes 3.3% of a minute, still under 5%, but two in a minute make it bad.
- **No pushes or clones.** Saves the $2.7 a day of git cache, but leaves git fetch and push, the read and write journeys' heaviest kinds, unmeasured. Not recommended.
- **A separate install instead of production.** About the same cost. It removes the test-data risk, but loses what LR-7 is for.

## Decisions this plan needs

1. **Production or a separate install.** I recommend production after WP9 step 5.
2. **Test data in production:** accept that the soak org's identity rows stay as tombstones (F406).
3. **Approve the soak** at a $20 a day stop on `graft-m8soak`, 3 days, above the $10 row cap.
4. **F409:** read job start and webhook first attempt from the load's records for this soak, as above, and add them to the stream later.
