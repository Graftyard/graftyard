# M8-WP6: the 2,000-developer scale run, costed plan

**Plan only. Nothing runs until the operator approves it.** The plan has three parts. Part 0 makes `scripts/cost.py` price the git cache shards the way the code runs them, at $0, because today the model and the code disagree on the largest line of the bill. Part 1 is a 2-hour calibration at the 300-developer mix, about $10 to $15. Part 2 is LR-6 itself: a 6-hour peak window at the 2,000-developer mix on a fresh test install, about $120 to $200 with a $200 stop. Part 2 needs Ben to raise the cap for one row, as he did for BF-62's full rows.

**What LR-6 measures.** Commit and read latency against the design's lines, and the bill for the run's whole span against `scripts/cost.py` applied to the run's own measured quantities, within a margin Ben sets. This plan proposes ±25%.

## The model and the code disagree on git cache shards

`scripts/cost.py` prices 25 `standard-4` shards per site at 2,000 developers, 50 of them warm. That costs $3,942 a month of container memory, 42% of the tier's $9,350. The code does not run a pool of 25:

- Every caller names a network's shard as `git#<site>#net:<network>` (`crates/git/src/shard.rs`, `first_shard_name`; the edge's `shard_at` in `workers/edge/src/lib.rs`), so each network that serves a request gets its own container. `decisions/DECISIONS.md` already says so, in "The hosted half's inputs are counted in the site's registry objects": shards "run one object per network". `SHARDS = [2, 5, 25]` and `may_start` appear only in tests [code read].
- A shard stays warm `WARM_FOR` (24 h) after its last client request, renewed hourly under a 6 h `INACTIVITY` (`crates/git/src/shard.rs`). So one fetch keeps a container up for 24 to 30 h.

At `standard-4` (4 vCPU, 12 GiB, 20 GB) a warm container costs $2.71 a day, or $0.113 an hour, without allowances [computed from `research/prices.json`]. The container memory line therefore follows the number of networks used each day:

| Networks used in a day, home site only | Container memory and disk a day | Against `cost.py`'s 50 warm |
| --- | --- | --- |
| 50 | $136 | equal |
| 200 [guess] | $542 | 4x |
| 1,000 [guess] | $2,710 | 20x |

A second warm site adds more only where a client request reaches it, because a leader's `warm` call never starts a stopped shard (`Serve::Skip`). How many networks a 2,000-developer company uses each day is unknown. `cost.py` has no network count, and G1's working set is a guess.

This is recorded as K14 (`decisions/OPEN-QUESTIONS.md`). Until it is settled, LR-6 cannot pass on its bill line: either the model or the code changes first. Part 0 does that at $0.

## Part 0, at $0: make the model and the run agree

1. **The lead decides K14**, with one of:
   - **(a)** `cost.py` prices containers as the code runs them: networks used per day [guess, stated per tier] × warm hours × the tier's instance. That is cheap to build, but the large tier's total rises, likely by several thousand dollars a month.
   - **(b)** The code goes back to the design: a network maps by rendezvous to one of `count` shards per site, each shard holding an LRU of networks, as "Git cache shards (derived)" in `design/DESIGN.md` describes and `cost.py` prices. This is a site and edge change, with every shard caller, the fan-out ledger and the image day redone, so it needs a bed run and a hosted check of its own.
   - **(c)** A shorter `WARM_FOR` or a smaller `SHARD_INSTANCE` for networks under some size. It narrows the gap without removing it.

   I recommend (a) now, so the run measures what ships and the model tells the truth, and (b) as a later cost lever.
2. **Build LR-6's driver** on BF-62's load client (`tests/m7/wp4/load/cal.mjs`, `drive.mjs`), which runs on Cloudflare (FRAME.md, 2026-11-20). It has to add the read kinds the 2,000-developer mix needs: REST and GraphQL reads, `info/refs` and `upload-pack` fetches, shallow CI clones, and pushes from B0-33 and B0-34's harnesses (`tests/fanout/b033.sh`, `b034.sh`). The mix comes from `cost.workload("large")` at a peak factor of 3 (`ACTIVITY` spread over 8 working hours [guess]). The chain, stop and teardown come from `tests/m7/wp4/run7.sh` with `P=graft-m8scale`.
3. **Run the driver in a local bed** with `STUB=1`, as `run7.sh` does, and check that the chain's stop and `down` tear everything down.

| Kind | 2,000-developer mean (`cost.workload`) | Peak ×3, sent in Part 2 |
| --- | --- | --- |
| API reads (REST, GraphQL, web) | 57.9/s | 174/s |
| Metadata writes (comments, reviews, issue and PR edits) | 0.46/s | 1.4/s |
| Pushes | 0.19/s | 0.56/s |
| CI jobs, each a shallow clone | 0.69/s | 2.1/s |
| Developer fetches | 0.35/s | 1.0/s |
| Repository chain entries | 0.84/s | 2.5/s |

The design's monorepo line, 33 ref reads/s and about 200 API reads/s on one leader (`design/DESIGN.md`, "Scale"), runs as one network inside the mix.

## Part 1: calibration at 300 developers, about $10 to $15

The same driver and chain at the medium mix (`cost.workload("medium")`, ×3: 26 reads/s, 0.2 writes/s) for 2 hours on `graft-m8scale` at `SHARD_INSTANCE=standard-3`. It measures:

- each kind's cost per thousand;
- container hours per network used;
- the load client's own Workers cost.

Part 2's estimate is then recomputed from those rates before it runs. Stop: $15 on the prefix, which needs approval above the $10 row cap.

## Part 2: LR-6, a 6-hour peak window at 2,000 developers

**The install.** `graft-m8scale`: a fresh three-site test install in the shared account, the tier's `SHARD_INSTANCE=standard-4`, no SSH and no agents. Production (`graft-prod`) is never touched: `tests/fanout/prodguard.py` refuses its prefix in every teardown and driver. The scale run's container peak, at most about 4 vCPU per network used, stays far below the account's 15,000 vCPU beside production's 24.75.

**The seed.** 2,000 users and their tokens (`users.mjs`), one org, and N networks. The working set is scaled, not copied: one 5 GB torvalds/linux monorepo (B0-34's seed) plus N − 1 small networks from git/git. N is the decision that sets the container line. The plan uses N = 100 [guess], and Part 1's rates rescale the line for any other N.

**The bill.** Read by prefix for the whole span, from the first deploy to the read-back after teardown, with `PREFIX=graft-m8scale python3 tests/fanout/acctcost.py`. That read is compared line by line with `cost.py`'s formulas applied to the run's measured quantities: requests, rows written, container hours, GB stored and GB out. Prorating the monthly total by hours does not work, because a 6-hour peak window is not a quarter of a day. Run 7 of BF-62 shows how (`tests/m7/results/m7-wp4-bf62.md`, "The full row's rate and cost").

**Latency lines** (`build/BUILD-PLAN.md`, B0-29; `design/DESIGN.md`, "Scale"):

- commit p99 ≤ 800 ms;
- merge p99 ≤ 2 s;
- API read p99 ≤ 2 s with at least 99% served;
- learner read p99 ≤ 1 s.

Each is read over the steady part of the window. The 90% rule applies (FRAME.md, 2026-11-16).

| Phase | Low | High | Source |
| --- | --- | --- | --- |
| Install, site day, 2,000 users | $4 | $6 | precreate $1.48 (F306); BF-62's 960 users in $2 to $3 |
| Seed: linux 5 GB plus 99 small networks | $5 | $12 | B0-34's seeds; R2 Class A and container time [inference] |
| Containers, 100 networks warm for the window and 2 h of seed (8 h × 100 × $0.113) | $90 | $90 | computed; the sweep at `down` stops them |
| Requests, rows and R2 at 3× the 2,000-developer mean for 6 h | $25 | $60 | `cost.py`'s variable lines, $3.9/h at the mean [computed]; BF-62's $101 to $130 a million writes for the write share |
| Load clients on Cloudflare | $3 | $10 | BF-62's client inside its per-command rate [inference] |
| CI checkout bytes out of containers | $0 | $25 | 80 MB × 2.1/s for 6 h is about 3.6 TB; most is clone-cache R2, which has free egress. Container egress over 1 TB costs $0.025/GB |
| Teardown and read-back | $0 | $1 | deletes |
| **Total** | **about $127** | **about $204** | |

**Stops.**

- The chain's own STOP of $200 on the prefix, read every 2 minutes, kills the load and runs `down`, as `run7.sh` does.
- ROW_MAX of 10 hours.
- The load ends early if commit p99 passes 5 s for 5 minutes, because the row has then failed.
- `costok.sh`'s account read still stops everything at the account's $180, which now includes production's $4 to $9 a day.

The row starts at 00:30Z so it falls in one UTC day. On that day no other row runs above $10.

**Calendar.** Part 0 takes 2 to 3 days of $0 work after the lead decides K14. Part 1 runs on day 1 after that and Part 2 on day 2. Usage reads come within minutes. The invoice for the month comes in early January, and K2 (container egress past an allowance) is settled only from it, if Part 2 passes 1 TB of container egress in a region.

## Shrink levers

| Lever | Saves | Costs |
| --- | --- | --- |
| A 2-hour peak window, not 6 hours | about $60 to $100 | fewer steady minutes behind each p99 |
| N = 30 networks, not 100 | about $60 of containers | the container line is checked at a smaller count only |
| CI clones served from the clone cache only (warm before the window) | up to $25 of egress | K2 stays open |
| Reuse a standing install (graft-m4a or graft-m2b) | $4 to $6 of install | their history and leftover networks pollute the bill read |
| Stop at Part 1 and scale its per-unit rates | about $110 to $190 | LR-6 is not met as written: the 2,000-developer tier itself never runs |

## Decisions this plan needs

1. **K14:** (a), (b) or (c) above. I recommend (a) before the run.
2. **N**, the number of networks the run uses, and the margin on the bill (±25% proposed).
3. **Approve Part 1** at a $15 stop and **Part 2** at a $200 stop on one UTC day, above the $10 row and $40 install caps.
