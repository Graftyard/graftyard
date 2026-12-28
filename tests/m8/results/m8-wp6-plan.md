# M8-WP6: the 2,000-developer scale run, costed plan

**Plan only. Nothing runs until the operator approves it.** Part 2 as approved is above its stop; "Part 2 under $200" below gives the shapes that fit and recommends one. The plan has three parts. Part 0 makes `scripts/cost.py` price the git cache shards the way the code runs them, at $0, because today the model and the code disagree on the largest line of the bill. Part 1 is a 2-hour calibration at the 300-developer mix, about $10 to $15. Part 2 is LR-6 itself: a 6-hour peak window at the 2,000-developer mix on a fresh test install, about $120 to $200 with a $200 stop. Part 2 needs Ben to raise the cap for one row, as he did for BF-62's full rows.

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

This is recorded as K14 (`decisions/OPEN-QUESTIONS.md`). LR-6 could not pass its bill line until the model or the code changed, so Part 0 changes the model at $0.

## Part 0, at $0: make the model and the run agree

1. **K14 is ruled (a)** (lead, 2026-12-19): `cost.py` prices containers as the code runs them, networks used per day (0.1 per developer [guess], with a range table in `docs/legal/pricing.md`) × warm hours × the tier's instance. The rendezvous pool of "Git cache shards (derived)" stays a later cost lever.
2. **K15 shortens the warm window** (lead, 2026-12-19, `Open: M8-WP6`, built): a shard with no client request for an hour stops (`WARM_FOR`), and a site day's `SHARD_WARM_HOURS=24` keeps the old day. `cost.py` now prices the hour as the default: $227, $1,712 and $17,601 a month at the three tiers, and $38,231 at 2,000 with the flag (`--lever warm-day`). LR-6 measures the bill at that default and the cold-start p99 of a lapsed network's next request: Part 2's seed leaves some networks quiet past the hour before the window and reads their first fetch.
3. **LR-6's driver is built** on BF-62's load client, which runs on Cloudflare (FRAME.md, 2026-11-20). `MIX=scale` (`tests/m7/wp4/load/plan.mjs`, `scaleKind`) sends `cost.workload("large")`'s mix per thousand requests: 584 REST reads, 194 GraphQL reads, 194 web pages, 8 comments, 3 pushes, 11 shallow CI clones and 6 developer fetches. Fetches and clones are v2 `ls-refs` and `upload-pack` over smart HTTP. A push is a real `receive-pack` of a 40 KB commit to a `scale/` branch, built with `tests/am1/rest/wire.mjs`, and the driver deletes the branch afterwards. `run7.sh`'s `scale` step ramps the rate (`SCALE_STEPS`, default 26/s for 2 hours), with the same chain stop, `ISSUE_CAP=0` and teardown as BF-62 and `P=graft-m8scale`.
4. **The driver passes its local bed** (`tests/m7/wp4/load/stub.sh` with `SCALE=1`): a workerd scale run sends every kind, deletes every branch it pushes, and the chain's stop and `down` tear everything down.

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

**Ran 2026-12-20, $12.29** (`tests/m8/results/m8-wp6-part1.md`). Its rates put Part 2 at $350 to $476, not the $127 to $204 below. Member Durable Object duration, which the table below leaves out, comes to about $190 to $230 of that (K16).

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

**Calendar.** Part 0's driver is built; K15's 1-hour lapse is the rest of its $0 work. Part 1 runs on day 1 after that and Part 2 on day 2. Usage reads come within minutes. The invoice for the month comes in early January, and K2 (container egress past an allowance) is settled only from it, if Part 2 passes 1 TB of container egress in a region.

## Shrink levers

| Lever | Saves | Costs |
| --- | --- | --- |
| A 2-hour peak window, not 6 hours | about $60 to $100 | fewer steady minutes behind each p99 |
| N = 30 networks, not 100 | about $60 of containers | the container line is checked at a smaller count only |
| CI clones served from the clone cache only (warm before the window) | up to $25 of egress | K2 stays open |
| Reuse a standing install (graft-m4a or graft-m2b) | $4 to $6 of install | their history and leftover networks pollute the bill read |
| Stop at Part 1 and scale its per-unit rates | about $110 to $190 | LR-6 is not met as written: the 2,000-developer tier itself never runs |

## Part 2 under $200 (2026-12-20, $0)

**Recommendation: option F. Run the full 2,000-developer tier at 180 requests/s for a 3-hour window over 30 networks, with the seed packed into 1 hour. Estimate: $81 to $101 with K16's fix, and $147 to $179 if the fix saves nothing on Cloudflare.** It is the only shape that stays under the $200 stop at both ends without changing what LR-6 measures. The approved shape (option A) still comes to $208 to $298 with the fix. **The operator approved F (2026-12-21, `FRAME.md`, "Operator decision, 2026-12-21, scale run shape F; production with no lifeboats").** It runs after graft-prod's first site day, on a UTC day of its own, at the lead's GO; G runs instead, under the same stops, if production's analytics show K16's fix saved nothing.

Every figure below comes from `tests/m8/wp6/estimate.py tests/m8/wp6/part1-rates.json`. The rates are Part 1's: member $4.80 an hour, of which $3.65 is duration; registries $0.74; the load client $0.41; the edge and other Workers $0.13; a `standard-3` network $0.0742 an hour. Shape settings come from the environment: `NETS`, `WINDOW_H`, `SEED_H`, `RATE`, `USERS`. `DURATION_CUT` divides only the duration part of the member line.

The duration cut is bounded two ways. A cut of 10 is the bed's per-commit figure (`m8-wp6-k16.md`). A cut of 1 is Part 1's build, in case the fix saves nothing on Cloudflare. The scale install builds from main, so it carries the fix.

| Option | Shape | With the fix (cut 10) | Fix saves nothing (cut 1) | Containers | Reads LR-6? |
| --- | --- | --- | --- | --- | --- |
| A, approved | N = 100, 6 h window, 2 h seed | $219 to $322 | $351 to $477 | $90 to $181 | Yes, but over the stop |
| B, shorter warm time | A with the seed packed into 1 h | $208 to $298 | $339 to $454 | $79 to $158 | Yes, but over the stop |
| C, fewer networks | N = 30, 6 h, 1 h seed | $152 to $187 | $284 to $343 | $24 to $48 | Yes. Over the stop without the fix |
| D, shorter window | N = 100, 3 h, 1 h seed | $113 to $164 | $179 to $242 | $45 to $90 | Yes. Over the stop without the fix |
| E, half the developers | 1,000 users at 90/s, N = 100, 6 h, 1 h seed | $144 to $229 | $209 to $307 | $79 to $158 | No: the 2,000 tier never runs |
| **F, fewer networks and a shorter window** | **N = 30, 3 h, 1 h seed** | **$81 to $101** | **$147 to $179** | **$14 to $27** | **Yes** |
| G, F shorter still | N = 30, 2 h, 1 h seed | $58 to $72 | $102 to $124 | $10 to $20 | Thin: about 1.5 h steady |

**Why the container line moves only with networks and hours.** Each network that serves a request keeps its own container warm until an hour after its last request (K15). `SHARD_WARM_HOURS` can only lengthen that, since its floor is 1 hour. So during the window every used network is warm whatever the setting, and the warm window saves only the gap between the seed and the window (option B, about $11 to $23). Fewer developers active at once (E) cuts members and registries, not containers, because every network still gets read. It also stops being the 2,000-developer run LR-6 names.

**Why F still reads LR-6 honestly.**

- **Load.** The tier and its peak are unchanged: 2,000 users with their own tokens, `cost.workload("large")`'s mix at 3× the mean, 180 requests/s. LR-6's latency lines are judged at that rate.
- **Networks.** 30 networks still hold the write repository, the linux monorepo and 28 small networks, and `netOf` (`tests/m7/wp4/load/plan.mjs`) still sends them 10%, 25% and 65% of the load. The write repository and the monorepo carry the same load as at N = 100, so the commit, merge and monorepo read lines are unchanged. Each small network carries about 3.5 times more.
- **Window.** 3 hours leaves about 2.5 steady hours after the ramp: about 1.6 M requests, about 18,000 writes, and about 1,600 merges with `MERGES=1`. Each p99 rests on thousands of samples. Part 1 settled within 15 minutes.
- **Bill.** LR-6 compares the measured bill with `cost.py`'s formulas applied to the run's own requests, rows and container hours (`costlines.py`), not with a monthly total. So 30 networks and 3 hours test the same formulas at a smaller container count. The container line was within 0.9× in Part 1.
- **What it does not show.** The container line at 100 or 200 networks. That scales linearly per network-hour, which Part 1 already measured.

**Fits the day.** With the fix working, F's $81 to $101 plus production's $4 to $9 fits the account's $180 a UTC day with room to spare. If the fix saves nothing, F's $147 to $179 plus production comes to $151 to $188, so the account stop could end the row in its last half hour. graft-prod's first site day reads member duration per request from Analytics (the lead, 2026-12-20), which settles which case holds before F runs. If the fix saves nothing, run G ($102 to $124) instead, with no lift. The chain keeps its $200 prefix stop, and the row starts at 00:30Z.

**Settings for F.** `NETS_N=30`, `SCALE_STEPS` ramping to 180/s with 3 h at 180, `SCALE_MERGES=1`, and `SHARD_INSTANCE=standard-4`. The order stays `nets`, `users`, `cold`, `scale`: the seed's networks lapse during `users` (K15), and `cold` reads their first fetch, so the seed bills about an hour of containers. Everything else stays as in Part 2.

**One command starts it** (`tests/m8/wp6/part2.sh`, $0 until it runs), from a worktree at main:

```
amp orb service start m8scale2 --command 'bash tests/m8/wp6/part2.sh'            # F
amp orb service start m8scale2 --command 'SHAPE=G bash tests/m8/wp6/part2.sh'    # G
```

It waits for the next 00:30Z, then runs `run7.sh`'s self-tearing chain from `prep` to `down` under `graft-m8scale`, in fresh state directories (`~/.graft-m8scale-p2`, `~/.cache/m8scale-p2`). Part 1's are left alone: its `start.iso` would date the meter from Part 1's day, and its lock would end the chain at once.

| Setting | Value | Why |
| --- | --- | --- |
| `STOP` | $200 | the approved prefix stop, read before each step and every 2 minutes |
| `ACCT_STOP` | $172 | $8 under the account's $180: a read lags by minutes, the row bills up to about $35 an hour, and `down` spends about $1 |
| `SCALE_STOP`, `SCALE_USD_PER_M` | $185, $68.5 | the load's own stop under `STOP` so the drain and teardown fit; Part 1's rate a million commands, the no-fix case |
| `SCALE_STEPS` | F `60:600,120:600,180:9600`; G `…,180:6000` | a 20-minute ramp, then 180/s to 3 h (F) or 2 h (G) |
| `NETS_N`, `CAL_USERS`, `CAL_PAR`, `CAL_N` | 30, 2,000, 8, 240 | 2,000 users take about 96 minutes, past the seed's 1-hour warm window |
| `STEP_MAX`, `ROW_MAX` | `users=9000`, 10 h | the row ends by 10:30Z, inside the UTC day |
| `LINUX_BARE`, `LINUX_PLAN`, `GIT_BARE` | `~/m8seed/` | the torvalds/linux and git/git clones and the 5 GB plan, already on the orb |

`down`, on any exit, reads the prefix's spend by component into `by.jsonl`, writes the spend ledger (so `ACCT_STOP` and later account reads still see the row after its teardown), deletes every resource under the prefix and reads it back. A $0 run with `STUB=1 NOW=1` and stub steps (`stub-slim` at a $999 spend) stopped at the $200 line during the step and ran `down` against the empty prefix.

## Before Part 2 runs (written 2026-12-28 from M8-WP6's thread, which is archived)

Part 2 waits on `graft-prod`'s first site day (M8-WP9 step 5), which waits on Ben's step 0 (`FRAME.md`, "Operator decision, 2026-12-26, production's step 0 deferred; Ben keeps the key ceremony"). Nothing below is decided by a new ruling; each item is a fact or setting the thread held that the sections above leave out. A fresh owner starts here.

**Pick F or G by a number.** After the first site day, read `graft-prod`'s member Durable Object duration per request from Analytics and divide Part 1's (3 to 4.4 s a request, `m8-wp6-k16.md`) by it. That quotient is `DURATION_CUT`. Run F if it is 2 or more, and G if it is under 2. At a cut of 2, `NETS=30 WINDOW_H=3 SEED_H=1 DURATION_CUT=2 python3 tests/m8/wp6/estimate.py tests/m8/wp6/part1-rates.json` gives F $111 to $135, which with production's $4 to $9 leaves the account's $180 a margin of $36 or more. At a cut of 1 F is $147 to $179 and could meet the account stop in its last half hour; G is $102 to $124.

**Stops as `part2.sh` sets them.** `STOP=200` on the prefix, `ACCT_STOP=172` on the account (a choice the thread made and the lead never ruled on; 175 was Part 1's), `SCALE_STOP=185` on the load. `SCALE_STOP` sits above `ACCT_STOP`, so in the no-fix case the account stop ends the chain before the load ends itself and the load's summary is lost; set `SCALE_STOP=160` in the command if the chosen shape's high estimate is within $20 of `ACCT_STOP`.

**The latency early stop above is not wired.** "Commit p99 passes 5 s for 5 minutes" is not implemented: `drive.mjs`'s `ABORT_AFTER_MIN` judges BF-62's guard, not a p99 line, and `part2.sh` leaves it unset as Part 1 did. Until it is built, a failing row runs to its window's end under the dollar stops.

**Proven only partly at $0.** The stub run (`STUB=1 NOW=1`) skipped `acct_over`, so the `ACCT_STOP` path has never fired; it rests on `run7.sh`'s code and BF-62's rows. It also never wrote `by.jsonl` or the ledger, which rest on Part 1's evidence. Its `down` sweep logged `FileNotFoundError` on a missing `bed.token` and still exited 0, so read `down`'s log, not only its exit code.

**The seed inputs are not in the repo.** `~/m8seed/linux.git` and `~/m8seed/git.git` are bare clones of torvalds/linux and git/git, and `~/m8seed/linux.plan` is `python3 tests/fanout/b034plan.py ~/m8seed/linux.git ~/m8seed/linux.plan` (about 5 GB of pushes in 60 MB steps). They lived on the WP6 thread's orb; a new orb rebuilds them before step 3 below, about an hour of clone time and $0.

**Launch, in order.**

1. Wait for the first site day and the lead's GO. No hosted run before both.
2. Choose F or G as above. Check that the next UTC day runs no other row above $10; the launcher does not check.
3. In a fresh worktree at origin/main with a clean tree, rebuild `~/m8seed` if it is missing.
4. `amp orb service start m8scale2 --command 'bash tests/m8/wp6/part2.sh'` (F), or with `SHAPE=G`. It waits for the next 00:30Z.
5. Watch `~/.cache/m8scale-p2/marks.log`. If the chain cannot stop service `m8scale2` itself, stop it by hand.
6. After `down`: read back the prefix empty, check `by.jsonl` and the ledger record, then write `tests/m8/results/m8-wp6-part2.md` and LR-6's row.

**A rerun needs new state directories.** After a finished row, `chain.lock` and `down.done` make the chain do nothing; set new `K` and `L` (for example `~/.graft-m8scale-p3`). Two ledger records for one prefix in one window now add up (`tests/fanout/spendledger.py`, `added`), so a same-day retry is counted whole.

**Accepted risks.** An orb pause during the 7 to 8 hour row kills the chain while the resources keep billing; the lead's 6-hourly watchdog tears a prefix down on its two-run rule. The `nets` step's duration was never measured, and the 96 minutes for `users` is extrapolated from Part 1's 300 users in 866 s.

## Decisions this plan needs

1. **N**, the number of networks the run uses, and the margin on the bill (±25% proposed).
2. **Approve Part 1** at a $15 stop and **Part 2** at a $200 stop on one UTC day, above the $10 row and $40 install caps.
