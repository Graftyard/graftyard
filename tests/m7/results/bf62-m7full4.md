# BF-62 on graft-m7full4: the guard stopped the load on validate-hedge amplification over unindexed packs

graft-m7full4 (2026-12-14, main `21508d83`, the operator's approval at a $140 stop) stopped 25 minutes into its 50 a
second load when the rolling guard saw `PATCH git/refs` p50 10.1 s over 4,592 writes. Leadership was not the cause: 0
leader changes in the guard's window, 97% of 58,459 calls answered, confirm p50 46 ms. The git cache shards' validate
queues were. Two faults fed each other, and both are fixed at $0 on branch `bf62-hedge`: a site's validates slowed
because its packs had no multi-pack-index (`midx-adopt`, `maint-yield`'s pack ceiling), and the edge's hedge then put
every slow validate into all three sites' queues (`validate-hedge`, amended). The chain tore down with an empty
read-back at 05:35:05Z, $36.27 spent.

## The row

| Step | Orb clock (about 90 s ahead of Cloudflare) |
| --- | --- |
| Chain start | 03:29:05Z |
| Site day done (image `sha256:db5d60c3…`) | 03:50:39Z |
| Seed end: 2,340,000 rows, about 7.02 GB a member | 04:56:41Z |
| Load start, at $23.11 | 04:57:24Z |
| 10-minute check: answered 92.7%, leaders 0@2 | 05:07Z |
| GUARD | 05:22:42Z |
| Load step exit 10, after the meter's 300 s lag | 05:30:24Z |
| Teardown done, empty read-back | 05:35:05Z |

Spend from the chain start: $36.27 (DO rows 27.71, DO duration 5.36, DO requests 1.88, containers 1.13, Workers 0.18).
The load itself cost $11.86 over 69,351 commands, $0.171 a thousand.

The load's step table: 139,623 calls and 8,206 503s, of which 5,903 were sheds, 2,218 `warming` and 85 unanswered. Git
writes by kind, p50 ms over the whole load: tree 3,287, commit 3,644, ref 3,946, patch 4,771, merge 5,286.

## The hedge fed on itself

The edge samples one request in 100 into `apiTiming`. Its 537 git writes with `validate_tries`:

| 5 min from | Writes | 3 tries | Total p50 / p90 ms | Sites' validate queues |
| --- | --- | --- | --- | --- |
| 04:55 | 37 | 5% | 2,545 / 3,475 | |
| 05:00 | 122 | 19% | 3,220 / 4,911 | |
| 05:05 | 102 | 31% | 3,586 / 7,652 | |
| 05:10 | 126 | 47% | 3,785 / 5,564 | 14 / 20 / 6 (05:11) |
| 05:15 | 93 | 68% | 5,850 / 24,935 | 329 / 338 / 339 (05:19) |
| 05:20 | 57 | 67% | 39,941 / 78,391 | 529 / 526 / 523 (05:20) |

No write had two tries: each hedge started every site left. The container's own work stayed small throughout
(`v_lock_wait` 0, `v_walk` p50 1 to 14 ms, `v_index` p50 0 to 11 ms), so the seconds were spent waiting for a slot. Site
0's shard held 2,155 packs at 05:11 with its repack deferred 635 s, repacked to 942, then grew again. All three queues
drained to 0 once the clients stopped. `validate-hedge`'s flip line, `validate_tries` over 1 on more than 10% of human
pushes outside a kill, was met by 05:00.

## Pack count slows a validate once no index covers the packs

`tests/m7/wp4/refbed/loadbed.py` runs the real shard server on 3 vCPU with 15,000 refs and BF-62's validate mix (detail
validates at 15 a second, 3-object pack validates at 15, a catch-up every 2 s, an advertisement every 5 s), repack
held, for 2 minutes. Only the seeded pack count changes:

| Seeded packs | Multi-pack-index | Detail validate p50 / p90 ms | Pack validate p50 ms | Queue max |
| --- | --- | --- | --- | --- |
| 222 | none | 64 / 107 | 18 | 3 |
| 1,155 | none | 116 / 188 | 33 | 4 |
| 2,501 | none | 512 / 8,281 | 173 | 236 |
| 3,001 | none | 3,684 / 17,472 | 3,426 | 449 |
| 2,501 | over all | 46 / 76 | 18 | 2 |

One detail validate at a time over 4,668 packs took 261 ms with no index and 30 ms with one. So the count that matters
is packs outside the multi-pack-index.

## Why no index covered site 0's packs

The shard writes a multi-pack-index every 50 ingests, but a pack the shard had already validated, which the next
catch-up adopts, was not counted. On BF-62's mix nearly every pack a catch-up brings home was validated there. With the
catch-up at the row's rate (every 0.3 s, 23 detail and 15 pack validates a second) and the repack held, over 10 minutes:

| Server | Packs at the end | Index covers | Detail validate p50 at 2 / 5 / 9 min |
| --- | --- | --- | --- |
| main | about 5,500 | none | 0.4 s / 55 s / 192 s |
| adopted packs counted (`midx-adopt`) | 8,830 | 8,805 | 2.3 s / 0.07 s / 11.5 s |

With the fix the index followed the packs, but validates still rose past about 8,000 packs: lookups stay flat, the
walk over packs does not. So the repack has to run as well, and `maint-yield` let client CPU hold it up to 12 minutes.
Past 751 unkept packs a repack now starts whatever holds it.

## The fixes (branch `bf62-hedge`)

- **`validate-hedge`, amended.** A hedge starts one more site, not every site left, and that try gets its own hedge.
  Each edge isolate allows at most 10 hedges among its last 100 human validates; past that a slow try keeps its whole
  wait. A try past the hedge marks its shard cold either way, and only an answer within the hedge warms it. Agents,
  the last-site rule and streamed packs are unchanged. mt16's straddler still decides at 1,250 ms;
  mt17's (home dead, site b slow) at 2,300 ms instead of 1,300.
- **`midx-adopt`.** An adopted pack counts toward the multi-pack-index.
- **`maint-yield`, amended.** Past `maintPackMax` (751) unkept packs a repack starts whatever holds it, and a hold does
  not stop it.

The edge change ships on the site day with the container image, as every row's does.

## The full-rate bed: queues stay flat with the bounded hedge

`tests/m7/wp4/refbed/hedgebed.py` runs three real shard servers, each on its own vCPU, and sends REST ref writes' detail
validates at 30 a second for 4 minutes, the hosted row's git write rate (tree, commit, ref and patch together about 30
a second). Each validate is sent the way the edge's `hedged` sends it, and the bed keeps the edge's cold marks (a site
passed by a hedge is asked last for 30 s). Site 0, the home, holds 2,500 packs with no multi-pack-index, as
graft-m7full4's site 0 did; sites 1 and 2 hold 220.

| Hedge rule | Home | Client p50 / p90 / p99 ms | Over 1 try | Home queue max | Queues after |
| --- | --- | --- | --- | --- | --- |
| Main: every site left at 1 s | 2,500 packs, no index | 21 / 28 / 1,021 | 3.5% (all 3 tries) | 31 | 0 / 0 / 0 |
| One site, budget, no cold mark past it | 2,500 packs, no index | 185,667 / 300,121 / 300,127 | 42.9% | 3,751 | 3,681 / 0 / 0 |
| One site, budget, late answers warm the home | 2,500 packs, no index | 51 / 104,291 / 136,561 | 9.7% | 1,038 | 900 / 0 / 0 |
| **One site, budget, cold mark held (the branch)** | 2,500 packs, no index | **21 / 27 / 2,944** | **1.1%** | **30** | **0 / 0 / 0** |
| **The branch, with `midx-adopt`'s index** | 2,500 packs, indexed | **18 / 21 / 26** | **0%** | **1** | **0 / 0 / 0** |

The second and third rows are the first two versions of the bounded hedge, which this bed rejected: once the budget
was spent, nothing moved later validates off the slow home, so they queued there. The branch marks the passed shard cold
whatever the budget says, and only an answer within the hedge warms it again (`validate_seen`).

This bed reproduces the slow home, not the hosted cascade: its other two sites have CPU to spare, so main's hedge also
stays flat here. Hosted, all three sites shared the load's CPU, and each hedged copy made the others slow too. The
branch sends at most one copy, on at most 10% of an isolate's validates.

`loadbed.py` with the catch-up at the row's rate and the repack on (not held) kept the home under 50 packs for 10
minutes: its client CPU p99 stayed 0.2 to 0.5, under `FANOUT_UP`, so `maint-yield` never deferred it and the pack
ceiling never had to act. The ceiling is proven by `TestARepackPastThePackCeilingStartsWhateverHoldsIt`.
