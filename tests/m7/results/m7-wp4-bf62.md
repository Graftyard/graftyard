# M7-WP4: BF-62 scaled split on graft-m7w4 (2026-12-03): blocked before the split

This row was to run BF-62, BF-9's split half and LF-17's hosted line as a scaled split on a fresh install, with the
lead's GO (T-01a17bda, option (b)). The install was `graft-m7w4`: three sites (`graft-m7w4-site-{a,b,c}` in enam, weur
and apac), built from main `518e8a0b`. Every resource used the `graft-m7w4` prefix. The stop was $10 above the
install's spend at start ($0), and the load would have stopped at $9.

**Result: not run. The row stopped before the split, at $1.50.** Once `m7w/bf62` was seeded to about 422 MB per member
(below `CHILD_GROUP_AT`, as the scaled row planned), every REST write the load needed and the activity feed answered
503 "the repository is too large for this edge's tier read". The REST reads also answered 503. The failure is in the
edge's whole-tier read, not in the split: no `MetaSplit` was recorded, so no split ran. BF-62's "no metadata write
gets 503" would fail on the unsplit group before the split began, so a loaded split under these routes cannot pass at
this scale or at `CHILD_GROUP_AT`. Everything was then torn down, and the meter read idle.

## Steps

All times are UTC.

| Step | Time | Result |
| --- | --- | --- |
| Builds from `518e8a0b` | before 19:20 | The CLI; the site with `test-faults`; the git image `graft-m7w4-gitshard`, pushed and pinned by digest |
| `init`, `sites add` a, b, c | 19:20 to 19:42 | Site c's first two tries were refused at the latency check's `join` with a workers.dev 404 and rolled back cleanly; see "Fix" below |
| `apps init` (`--secret-prefix graft-m7w4-`) | 19:43 | The two Apps' keys, the MCP client secret and the sealing key, in the account's store under the prefix |
| Site day | 19:44 to 19:47 | `--test-faults --insights <store>/graft-m7w4-INSIGHTS_APP_KEY_A --edge-origin <edge> --var GRAFTYARD_SPLIT_KEEP=1 --var GRAFTYARD_LAST_PUSH=1` |
| Genesis, edge, `BED_TOKEN`, `install --genesis` | 19:47 to 19:53 | Edge with `--test-faults` and the 69-format list of graft-m7r plus 32.48 and 32.54 (70 formats; F124: formats through the edge's var). The `Release` group committed the genesis at index 3. The install's `Tokens` precreate loop was stopped, as on graft-m7r: shards are created on first use |
| Apps claims and registration | 19:54 | `graftyard-mcp` App 65536 and `graftyard-insights` App 131072, all seven commands `ok` through `/_bed/identity` |
| Tools edge, hook sink | 19:55 to 19:57 | `graft-m7w4-tools-edge` (raw member calls) and `graft-m7w4-hooksink` (`tests/m7/wp4/hooksink`) |
| Seed (`tests/m7/wp4/seed.mjs`) | 19:58 to 20:03 | User `m7w` (7400001) with a PAT. `m7w/bf62` (`repo:196608`). Agent refs `graftyard/a1/work`, `a2/work` (both `src/core/engine.rs`) and `a3/work` (`docs/guide.md`), with PRs #1 to #3. A hook on issues, issue_comment and pull_request. `graftyard-insights` installed on the repository (installation 7490001). Issues #4 to #200 |
| `graft-m7w4-ops`, mint key kid 1, edge with `--ops` | 20:05 to 20:07 | Installation tokens need `graft-ops` behind the edge's `OPS` binding; without it the insights consumer's `access_tokens` answered 503 "Binding `OPS` is undefined" |
| Insights, before the seed | 20:08 | PRs #1 and #2 carried `overlap:1`, #3 none. The new heads of a1 had `graftyard/overlap` ("1 overlapping ref(s), worst conflict") and `graftyard/provenance` check runs |
| Comment seed (`tests/m7/wp4/seedrows.mjs`) | 20:09 to 20:11 | 140,000 comment rows of 1,800 bytes by `/bench_seed`, on each member's current voter (site 1's had been replaced, `#5#f1`): 422,010,880, 421,965,824 and 421,965,824 bytes, metadata digests equal |
| `before` line (`tests/m7/wp4/row.mjs before`) | 20:13 | 100 of 100 bodies read by key through the leader. The feed answered 503, and labels and `/overlaps` read empty |
| Probes | 20:14 to 20:38 | Below |
| Teardown | 20:38 to 20:41 | Below |

## The blocker

From 20:13, after the seed, these answered 503 through the edge on every try (the last set at 20:37 to 20:38):

| Request | Status | Message |
| --- | --- | --- |
| `POST /repos/m7w/bf62/issues/5/comments` | 503 | the repository is too large for this edge's tier read |
| `POST /repos/m7w/bf62/issues` | 503 | the repository is too large for this edge's tier read |
| `POST /repos/m7w/bf62/releases` | 503 | the repository is too large for this edge's tier read |
| `POST /repos/m7w/bf62/git/refs` | 503 | the repository is too large for this edge's tier read |
| `GET /api/graftyard/v1/repos/m7w/bf62/activity` | 503 | the repository is too large for this edge's tier read |
| `GET /repos/m7w/bf62/issues/5`, `issues/1/labels`, `commits/{sha}/check-runs`, `/overlaps` | 503 | the repository's tier rows did not answer; retry (`#1#f2: not leader`, `every member asked shed the read: overloaded`, or `the leader answered no member's read index: overloaded`) |

A git push still landed (`graftyard/a3/work` at 20:21). The members were healthy by their own reading: applied
indexes within 2 of each other, `sqliteFull` 0 on all three, and no split state.

**Cause [code read, main `518e8a0b`].**
- **The writes and the feed.** These read the whole tiers (`Rows::All` in `workers/edge/src/api.rs`, `read_repo`; the
  feed through `api::read`). `TierRows::dump` stops at `ROWS_MAX` (50,000 rows) or `ROWS_BYTES_MAX` (8 MiB), and the
  edge answers an incomplete read 503 at `if !rows.complete` (`api.rs`, "the repository is too large for this edge's
  tier read"). 140,000 comments of 1,800 bytes are over both limits.
  - `command-rows` narrowed only lease, task, check-run, status and label-create commands
    (`decisions/DECISIONS.md`, "`command-rows`").
  - The other REST writes, a release and a merge read the whole tiers or a merge's rows, as F107 records
    (`decisions/OPEN-QUESTIONS.md`).
  - A comment, an issue, a release and a ref create are each one of those writes.
- **The narrow reads.** These went through the spread read and met overloaded members. The site scripts logged
  `memory access out of bounds` 120 times from 20:13:36Z to 20:37:26Z, on `/read`, `/raft` and `/entries` and on
  alarms, mostly site a's member. They also logged "Cannot invoke closure from previous WASM instance". No invocation
  ended `exceededMemory`.
  - The groups stayed leaderless: every `/status` read `role: follower` with `leader: null`.
  - The reason is not measured; F65's member memory bound is a candidate, not shown by any trace (F276).

Recorded as F275 (the whole-tier 503s, fixed by F107) and F276 (the traps and the leaderless group) in
`decisions/OPEN-QUESTIONS.md`. The lead's ruling (2026-12-03): BF-62 waits for F107, owned by this package's thread, and
reruns on a fresh graft-m7w4 with the same $10 stop; no partial that skips the comment-delivery line.

**What it means for BF-62.**
- **The pass line can't hold on these routes.** "No metadata write gets 503" can't hold on any repository whose
  metadata tier is over `ROWS_BYTES_MAX`, about 4,700 comments of 1,800 bytes. That covers every repository near
  `CHILD_GROUP_AT`, split or not, because:
  - the split keeps every row on the parent (only text moves to the child);
  - the slim shrinks the text but not the row count;
  - so the `ROWS_MAX` row bound still refuses a parent over 50,000 rows.
- **The narrowing comes first.** BF-62's load (comments, PR opens, merges, releases with tags) needs F107's narrowing
  (the plan's rows recorded on the member) before any hosted run can pass.
- **The earlier splits saw none of this.** B0-30's smokes and runs (`tests/am1/results/b030-split.md`) drove pushes
  and `/bench_seed` records, never these API writes, so they never met it.

## What did work

- A fresh product-style install of three sites, the insights consumer with its own `graft-ops`, and clusters and check
  runs on pre-seed agent refs, from main `518e8a0b`.
- `/bench_seed` to 422 MB on all three members, with equal digests, in under two minutes.

## Fix made for this row

`graftyard sites add`'s latency probe now waits for five of the probe Worker's own 401s in a row, up to 180 s
(`cli/src/sites.rs`, `Probe::start`). On site c, the probe answered its first 401 and then the platform's workers.dev
404 for a few seconds. The `join` landed on the 404, and `sites add` rolled the site back, twice. A standalone probe
Worker reproduced the flap: `404 404 401 404 401 401 ...`. With the fix, site c's third try joined (rtt 2 -> 0 243 ms,
2 -> 1 172 ms, 0 -> 1 85 ms, 0 -> 2 204 ms).

## Teardown

1. `tests/fanout/teardown.py --sweep`: no shard container left running.
2. The three `PrSync` queue consumers were deleted.
3. The scripts were deleted with `?force=true`: `graft-m7w4-edge`, `-tools-edge`, `-hooksink`, `-ops` and
   `-site-{a,b,c}`.
4. The three `gitshard` container applications were deleted.
5. The pack buckets were emptied (11, 9 and 4 objects) and deleted.
6. The three queues were deleted.
7. The five Secrets Store secrets were deleted: `graft-m7w4-MCP_APP_KEY_A`, `-MCP_CLIENT_SECRET_A`,
   `-INSIGHTS_APP_KEY_A`, `-MCP_SEAL_KEY_A` and `-mint-wrap-key`.

The read-back at 20:41:00Z found no script, container application, bucket (listed with `per_page=1000`), queue,
secret or Durable Object namespace with the `graft-m7w4` prefix.

## Spend

`PREFIX=graft-m7w4 tests/fanout/acctcost.py` from 19:20:15Z:

| Read | `graft-m7w4` |
| --- | --- |
| 19:20:15Z, start | $0 |
| 20:08:56Z, seeded, before the comment rows | $0.11 |
| 20:32:08Z | $1.47 |
| 20:39:31Z, before teardown | $1.50 |
| 20:41:10Z, after teardown | $0 (the meter prices by live script and namespace) |
| 20:41:10Z to 20:56:24Z, idle meter | $0; no container usage rows for the three deleted applications and no `graft-m7w4` Worker invocations in the window (GraphQL `containersUsageAdaptiveGroups`, `workersInvocationsAdaptive`); no `graft-m7w4` container application listed |

The meter prices only namespaces and applications that still exist, so after teardown it reads $0. The figure to
count for the row is the last reading before teardown, $1.50.

## Drivers

Under `tests/m7/wp4/`, all self-contained: no other install's files, and no token written to a log (`lib.mjs`, `scan`).

- `bed.mjs`: request files through `/_bed/identity`.
- `seed.mjs`: the user, the repository, the agent refs and PRs, the hook, the insights install and the issues.
- `push.mjs`: a new head on an agent ref.
- `seedrows.mjs`: the comment seed on each member's current voter.
- `row.mjs`: the `before`, `split` and `after` lines. Only `before` ran in the first run; all three ran in the rerun.
- `f275.mjs`: F275's routes, each tried in a row with its status and time (rerun).
- `f276.mjs`: each voter's role, applied index and memory every 5 s (rerun).
- `lib.mjs`: shared helpers.
- `hooksink/`: a hook receiver that records each delivery in arrival order.

# Rerun after F107 (2026-12-04): fails, $1.75, torn down

The lead's GO (T-01a17bda, 2026-12-04): the same row on a fresh graft-m7w4 from main `73ed50e5` (F107 merged as
`8452aaad`), the same $10 stop, the prefix `graft-m7w4-` read every 30 minutes; record which of F275's routes answer
and how fast; if F276's traps show, capture one trapping member's reads and memory, stop that clause, and carry on.

**Result: BF-62 fails.** F107 works: on the seeded ~422 MB tier the four writes F275 named answered 201, and no write
answered "too large for this edge's tier read". But site a's member of `repo:196608` went into a trap loop 12 s after
the seed ended and stayed in it for the rest of the row, so the group lost its leader every few seconds. Under the split's
load every metadata write answered 503: 2,980 of 2,980 in 11 minutes, by "not leader", "every member asked shed the
read: overloaded" or "the leader answered no member's read index". The split recorded `MetaSplit` and `MetaSeed` and
created the child, but never reached `MetaDropped`. The load was stopped at 03:30:14Z, and the install was torn down.

## Steps (rerun)

| Step | Time (UTC) | Result |
| --- | --- | --- |
| Builds from `73ed50e5` | 02:10 to 02:22 | CLI; site with `test-faults`; image `graft-m7w4-gitshard:73ed50e5`, pinned by digest |
| Row start | 02:12:10 | $0 on `graft-m7w4-` |
| `init`, `sites add` a, b, c | 02:16 to 02:25 | All three on the first try (the probe fix held); rtt 0 -> 1 100 ms, 0 -> 2 192 ms |
| `apps init`, site day, genesis, edge, `install --genesis` | 02:25 to 02:33 | Same flags and 70-format list as the first run; genesis `e457e9c8…` at `Release` index 3; precreate loop stopped |
| Apps claims and registration, tools edge, hook sink | 02:33 to 02:34 | App 65536 and 131072, seven commands `ok` |
| Mint key kid 1, `graft-m7w4-ops`, edge with `--ops` | 02:34 to 02:36 | Before the seed this time, so the insights consumer has tokens when the agent refs land |
| Seed, agent heads `pre1` | 02:36 to 02:41 | Same as the first run; PRs #1 and #2 `overlap:1`, #3 none |
| F275 probe `small` | 02:41 | Every route 200 or 201 (table below) |
| Comment seed | 02:41:20 to 02:42:43 | 140,000 rows; 422,055,936, 422,002,688 and 422,002,688 bytes; digests equal |
| F275 probes `seeded`, `seeded2` | 02:43 to 02:50 | Below |
| F276 trace | 02:50 to 03:00 | Below; the clause stopped there |
| `before` | 03:18:31 | 100 of 100 bodies; feed 200 with a cursor; clusters empty (labels and `/overlaps` answered 503); `sqliteFull` 0 on all three |
| `split` | 03:18:49 to 03:30:14 | `splitAt` 421,801,408 on each member, `force` on the leader; `MetaSplit` and `MetaSeed` at 03:19:39; load stopped by hand at 03:30:14 |
| F275 probe `quiet` | 03:31 to 03:39 | Writes and narrow reads still 503 with no load |
| `after` | 03:40 | Stopped at LF-17's clone: 503 "the repository's access rows did not answer" |
| Teardown | 03:42 to 03:49 | Below |

## F275's routes on the ~422 MB tier

Each route tried in a row through the edge as m7w (`tests/m7/wp4/f275.mjs`); times are wall times from the orb.

| Route | Small repository (02:41) | Seeded, group led (02:43 to 02:46) | Seeded, member trapping (02:46 to 02:50, and 03:31 to 03:39) |
| --- | --- | --- | --- |
| `POST issues/{n}/comments` | 3 of 3 201, median 1.3 s | **5 of 5 201**, median 5.4 s, max 13.8 s | 0 of 10: 503 not leader / overloaded |
| `POST issues` | 3 of 3 201, 1.1 s | **5 of 5 201**, 6.7 s, max 13.4 s | 0 of 10: 503 |
| `POST releases` | 3 of 3 201, 1.1 s | **5 of 5 201**, 3.0 s, max 7.0 s | 0 of 10: 503 |
| `POST git/refs` | 3 of 3 201, 1.2 s | not measured (the driver sent no sha: 4 x 422, then 503) | 0 of 10: 503 not leader |
| `GET git/ref/{ref}` | not probed | not probed | 0 of 10: **503 "too large for this edge's tier read"** |
| `GET .../activity` | 3 of 3 200, 1.2 s | 4 of 5 200, 1.7 s | 10 of 10 200, 2.1 to 2.3 s |
| `GET issues/{n}`, `issues/{n}/labels`, `check-runs`, `/overlaps` | 200, 0.3 s | 3 of 5 each, 0.35 to 1.1 s | 0: 503 leader / overload |

No write answered "too large": F107 removed F275's cause on every route it names. One whole-tier route is left: `GET
git/ref/{ref}` (and so any client that reads a ref through REST) still reads `Rows::All` and answers 503 at this size; it is
a read, not one of BF-62's writes, and `row.mjs` now reads `main`'s sha through `git ls-remote`.

## F276: the trapping member

Site a's member `repo:196608#1#f0` (the group's home and usual leader) [measured, Workers Logs and `/stats`]:

- **The first error** is at 02:42:55.502Z, 12 s after the seed's last `/bench_seed` and before any probe: "Cannot invoke
  closure from previous WASM instance" on `/status`. 70 ms earlier the member logged "names no release seq", which a
  member logs once per Wasm instance (`host::this_release`), so a new instance had just started. At 02:42:56 the first
  `memory access out of bounds` follows on `/entries`. In the 80 s before it the member's events all ended `ok` (no
  exception, `exceededMemory` or `exceededCpu`), and no panic was logged in the whole row.
- **The traps** are in callbacks, not in a request's own code: `worker::delay::Delay`'s poll closure (a timer) and
  `js_sys::futures::queue::Queue`'s closure (a promise's continuation), each reached through
  `wasm_bindgen::convert::closures::invoke`.
- **The loop.** Each trap marks a critical error, and the next call logs "Reinitializing Wasm application"
  (workers-rs's reinit). Closures left over from the replaced instance then fire into the new one and trap again.
  "Reinitializing" counts on site a: 13 from 02:47, 56 from 02:50, 19 from 03:10, 266 from 03:20 (under the split's load),
  89 from 03:30. `memory access out of bounds`: 100 from 02:43:45 to 02:50:24 (the query's cap), 38 from 03:18 to 03:26,
  15 from 03:30 to 03:36. Sites b and c logged 1 to 9 in the same windows.
- **Memory is not the cause.** Through 48 samples from 02:51 to 02:56 the trapping member read `wasmMemMb` 2.8 and
  `heapPeak` 0.47 to 0.75 MB (wasm memory only grows, so no instance grew past 2.8 MB), and `heapPeak` fell between
  samples 26 times, each a new instance. Its
  followers read `wasmMemMb` 113 MB (site b) and 179 MB (site c), with 32 MB of dump cache (`memSplit.fold.caches.dumps`)
  and no restart from memory. F65's member memory bound does not explain the trapping member.
- **What it does to the group.** The member leads for a few seconds after each reinit, then loses it: `/status` flips
  leader and follower between 5 s samples, and the edge's reads find "not leader" or no read index.

Why a new instance started at 02:42:55, and why closures of the old one were still pending, is not in the logs. A
candidate is the workers-rs reinit itself: it replaces the instance while timers and promise continuations of the old
one are still queued in the same isolate, and each of those traps or throws on its next call, which marks the new
instance critical in turn [inference]; nothing yet shows what started the first one. The trace is in
`tests/m7/raw/bf62/f276.jsonl`, the route probes in `f275.jsonl` and the row's lines in `bf62.jsonl`.

## Split line (rerun)

`MetaSplit` and `MetaSeed` committed at 03:19:39Z: the child `repo-meta:196608` was created, seeded from snapshot
`…/00000000000000000000-00000000000000000004-c6c2e53e…`. The parent members also started 69 multipart uploads of a
metadata snapshot through index 2804 (43 in site a's bucket, 26 in site b's), from 03:19:24 to 03:22:23, and none
completed. In 11 minutes the split never reached `childLoaded` or `MetaDropped`, and the slim never began. `sqliteFull`
read 0 throughout.

Load: `RATE` 300, `IN_FLIGHT` 64. Counts at 03:29:55Z: comments 1,620, issues 100, refs 357, commits 340, PRs 333,
releases 230: **every one 503** (2,980 of 2,980). Spend reads at 03:24:43 and 03:29:55: $1.61 and $1.66.

`after`: not reached beyond its first step. The bodies and feed reads were not recorded, because the line stopped at
LF-17's clone (503 "the repository's access rows did not answer").

## Teardown (rerun)

1. `tests/fanout/teardown.py --sweep`: two shard containers torn down, none left running.
2. Three queue consumers, seven scripts (`edge`, `tools-edge`, `hooksink`, `ops`, `site-{a,b,c}`, deleted with `?force=true`),
   three container applications, three queues and five Secrets Store secrets were deleted.
3. Buckets: site c's emptied (4) and deleted. Sites a and b answered 10008 "not empty" with no object listed: the split's
   69 open multipart uploads. Each was aborted over R2's S3 API (43 and 26, all `ok`), and both buckets were then deleted.
   The buckets' default lifecycle rule would have aborted them only after 7 days.
4. Both image tags were deleted from the registry (`73ed50e5`, and the first run's `518e8a0b`, which that teardown left).

Read-back at 03:48:35Z: no script, container application, bucket, queue, secret or Durable Object namespace with the
`graft-m7w4-` prefix, and no `graft-m7w4` image.

## Spend (rerun)

`PREFIX=graft-m7w4- tests/fanout/acctcost.py` from 02:12:10Z:

| Read | `graft-m7w4-` |
| --- | --- |
| 02:12:10Z, start | $0 |
| 02:38:02Z, seeded | $0.01 |
| 02:58:26Z, after the comment seed | $1.50 |
| 03:15:31Z | $1.55 |
| 03:38:28Z, load stopped | $1.72 |
| 03:42:49Z, before teardown | **$1.75** |
| 03:48:37Z, after teardown | $0 (the meter prices live scripts and namespaces only) |
| 03:48:35Z to 04:03:40Z, idle meter | No `graft-m7w4-` Worker or Durable Object invocation and no container usage row for an application not listed (GraphQL `workersInvocationsAdaptive`, `durableObjectsInvocationsAdaptiveGroups`, `containersUsageAdaptiveGroups`; `tests/m7/raw/bf62/idle.json`); no `graft-m7w4` container application listed; the prefix read $0 over the window |

The row's figure is $1.75. Both runs together: $3.25 of the two $10 stops.

## What it means for BF-62

- F107 did what F275 asked: at ~422 MB the writes no longer read the whole tiers, and they answer while the group is led.
- BF-62 cannot pass until F276 is fixed. A member at this size goes into a reinit loop after the seed, with no load and
  no split, and the loop takes the group's leader with it. This is the second run in a row to show it, on a fresh
  install from a newer main.
- `GET git/ref/{ref}` is a whole-tier read F107 does not cover (F275).

# Third run, after F276's reset fix (2026-12-04): stopped before the split, $1.48; F276's trigger traced

The lead's GO (T-01a17bda, 2026-12-04): a fresh graft-m7w4 from main `7a35071d`, which carries F276's reset fix
(`decisions/DECISIONS.md`, "`abort-at-entry`"), with the same $10 stop. It measures three things: F276 (no reinit
loop), F275 (`git/ref` answers 200, not "too large"), and F302 (the first write after the seed).

**Result: stopped before the split, $1.42, and then traced at the lead's GO, +$0.06.** The reset fix holds: no member
trapped. But site a's member kept being terminated, each termination failed every request it had in flight, and the
group's writes answered 503. A hosted trace on the same build named the trigger: whole-table SQL scans run each
terminated instance out of Wasm memory (below, "F276's trigger"). The split was not run, because it would fail on that.
The install was handed to M7-WP6 at 09:36:30Z for its edge rows, under the lead's bounds.

## Steps (third run)

| Step | Time (UTC) | Result |
| --- | --- | --- |
| Builds from `7a35071d` | 08:29 to 08:41 | CLI; site with `test-faults`; image `graft-m7w4-gitshard:7a35071d`, pinned by digest |
| Row start | 08:29:11 | $0 on `graft-m7w4-` |
| `init`, `sites add` a, b, c | 08:41 to 08:44 | All three on the first try; rtt 0 -> 1 88 ms, 0 -> 2 208 ms |
| `apps init`, site day, genesis, edge, `install --genesis` | 08:44 to 08:52 | Same flags and 70-format list as the rerun; genesis `9a02f1ed…` at `Release` index 3; precreate loop stopped |
| Apps, tools edge, hook sink, mint key, `graft-m7w4-ops`, edge with `--ops` | 08:52 to 08:54 | App 65536 and 131072; `PutVerifyingKey` ok |
| Seed, agent heads `pre1` | 08:54 to 08:56 | Same as the rerun |
| F275 probe `small` | 08:56 | Every route 200 or 201, `GET git/ref` included (0.3 s) |
| Comment seed | 08:57:03 to 08:58:05 | 140,000 rows; 422,031,360, 421,978,112 and 421,978,112 bytes; digests equal |
| F276 poll (`f276.mjs`, every 5 s) | 08:56:58 to 09:24 | `tests/m7/raw/bf62r3/f276-poll.jsonl` |
| Three writes, twice; F275 probe `seeded` (stopped at its `ls-remote`) | 09:03, 09:13, 09:19 | Below |
| Report to the lead; GO for one trace | 09:24 to 09:28 | |
| Site day with the trace glue | 09:31:37 | The same bundle, rewritten by `tests/f276bed/glue.mjs` (no `INJECT`, no `FIX`), checked first in the local bed |
| Trace: the same probe as before (three writes and the 5 s poll) | 09:32 to 09:35 | 111 terminations logged, then stopped |
| Handover to M7-WP6 | 09:36:30 | $1.48 |

## F276 under the reset fix

Workers Logs for the three site scripts, 08:45 to 09:24Z, before the trace:

| | Site a | Site b | Site c |
| --- | --- | --- | --- |
| Our handler's line ("instance terminated") | 187 | 7 | 8 |
| "Reinitializing" (a new instance at the next entry) | 187 | 7 | 8 |
| "Module terminated" (an export call between the two) | 358 | 6 | 4 |
| `memory access out of bounds`, `null function`, `unreachable` | 0 | 0 | 0 |
| "previous WASM instance" (old closures refused in JS) | 1,918 | 11 | 22 |
| "Promise will never complete" (requests in flight at a termination) | 145 | 35 | 11 |

The fix does what `abort-at-entry` says: there is no trap and no old pointer runs against new memory, which is what the
rerun's loop was. But the terminations it handles keep coming. Every one on site a is the leader of `repo:196608`,
and they came only while something read the group:
- the first at 08:57:35, during the seed;
- 105 from 09:00 to 09:05, after three writes and the 5 s poll;
- none from 09:05 to 09:14, when the group was idle;
- again with the F275 probe and three more writes.

Each termination fails every request then in flight on that member, so the group answers 503 while they repeat. The
group stayed in term 2 throughout; the leader is lost and found again. Writes:

| When | Writes | Statuses |
| --- | --- | --- |
| 09:03 | 3 comments | 201 in 15.0 s, 4.5 s and 2.0 s |
| 09:19 | 3 comments | 503 ("every member asked shed the read" / "not leader") |
| 09:32 (trace) | 3 comments | 503, about 25 s each |

## F276's trigger

The trace rewrote the site's glue (`tests/f276bed/glue.mjs`, the lead's ask). At each error that terminates an
instance it logs the stack, the Wasm memory size and the object entries in flight with their ages. It ran on the same
build, on all three sites, under the same probe [measured: `tests/m7/raw/bf62r3/trace.jsonl`, 111 lines, 09:32:13 to
09:35:35Z]:

- **All 111 are `Error: Critical error`, inside one SQL cursor read.** wasm-bindgen's `__wbindgen_rethrow_critical`
  is reached from `js_sys::Uint8Array::copy_to`, in `worker::sql::SqlCursorRawIterator::next`, under
  `TierSql::stored_prefix`. That is a `prefix(table, &[])` scan: a whole-table read with an empty prefix.
- **There are two callers, both of which read every `NAMING` table**:
  - `hookseq::directory` (94): `graftyard_api::hosted::accounts`, run for each event's hook delivery;
  - `family::named_accounts` (17): `TierSql::named`, building the `NamedIndex` again, for a narrow `/read`.

  Both reach `comment`, which holds 140,000 rows of 1,800 bytes, about 252 MB.
- **Wasm memory was 129.1 to 129.3 MiB at every one of them.** It is the same size each time, because each new
  instance starts again and grows to the same point. Workers allow 128 MB per isolate [doc: `research/cloudflare.md`].
  So the failing step is the copy of one more row into Wasm memory that cannot grow [inference: the error is the JS
  exception wasm-bindgen rethrows as critical; the runtime's own message is not in the log].
- **In flight:** from 1 to 92 entries at a time, almost all `fetch /read` (5,348 counted over the 111), plus `/raft`
  (165). Old reads pile up across terminations because each new instance starts the same scan again.
- 109 of the 111 were on site a, then the leader. Sites b and c each had one, at 09:32:36 and 09:32:38: two reads
  routed to them while the leader was failing.

So: a read that needs the accounts a repository names (a narrow `/read` after the cached `NamedIndex` went stale with
the instance, and each hook delivery's directory) scans the whole `comment` table into Wasm memory. At ~422 MB a member,
that alone passes 128 MB. The terminated instance takes the leader and every request in flight with it. The next
instance has an empty `NamedIndex` and memo, so the next such read scans again: the loop F276 named, minus the traps.

The first rerun's trap loop had the same shape: the member never grew past 2.8 MB between samples, because each
instance died young [inference: those samples came from instances already reset, not from the scan].

## Proposed fix (not built)

Neither scan has to hold the table:

1. **Stream the scans that only count.** `NamedIndex::build` and `hosted::accounts` need one `AccountId` per row, not
   the rows. They should read each `NAMING` table through a cursor that decodes and drops one row at a time, or read
   pages of a fixed number of rows by key. Then Wasm memory holds a page, not the table. For `comment`, the author could also
   come from SQL: a stored `author` column, or `named` kept in a table that `apply` writes, which `TierSql::named`
   reads without rebuilding.
2. **Make `hookseq::directory` use the tier's `NamedIndex` (`TierSql::named`, as `family::named_accounts` does)**
   instead of `hosted::accounts`, so a hook delivery never scans.
3. **Keep the `NamedIndex` across instances.** Store it in the member's SQLite at each `applied`, with its index. A new instance then
   reads it once instead of scanning. This also covers F276's own trigger: a reset no longer costs a whole-tier rebuild.

Option 1 alone stops the termination. Options 2 and 3 take the scan off the hot paths. A native test: a `TierSql`-style
store whose `prefix` panics past N rows must still answer `named` and `directory` for a fold with more than N comment
rows. The bed check: `tests/f276bed` at 451 MB with the trace glue, where a narrow `/read` after a reset logs no
termination.

`hosted::accounts` is also called by the edge (`workers/edge/src/api.rs`) over a whole-tier read the member already
sent, and by tests. Those are outside this bug.

## F302: explained

Site a's leader was terminated at 08:57:35, during `seedrows.mjs`'s release. The new instance came up as a follower
with no leader (`leader: null`, term 2) and stayed so until 09:03. Sites b and c still named site 0 leader and had
heard no `/campaign`, so none started an election [measured: `f276-poll.jsonl`, 08:57:32 to 09:03:35]. The first write
then took 15.0 s and the next two 4.5 s and 2.0 s. The bed's idle followers are the same thing: an instance reset that
drops the leader's in-memory role while the followers' timers see no lapse. The trigger is F276's scan [inference: the
reset at 08:57:35 logged no trace line, because the glue was not yet on]. Fixing the scan removes this instance of
F302. A leader reset for any other reason would leave the group the same way until a request arrives.

## F275 on the third run

0 "too large" answers on any site or the edge, 08:45 to 09:35Z. `GET git/ref/{ref}` answered 200 in 0.3 s on the small
repository. On the seeded tier it answered 503 while the leader was being terminated ("not leader", "shed"), never
"too large", so F275's narrow read holds there.

## Spend (third run)

`PREFIX=graft-m7w4- tests/fanout/acctcost.py 2026-12-04T08:29:11Z` (`tests/m7/raw/bf62r3/spend.jsonl`):

| Read | `graft-m7w4-` |
| --- | --- |
| 08:29:11Z, start | $0 |
| 08:57:11Z, seeded | $0 |
| 09:13:52Z | $1.40 |
| 09:21:04Z, before the trace | $1.42 |
| 09:36:30Z, handover to M7-WP6 | **$1.48** |

The row's figure is $1.48: $1.42 for the row, $0.06 for the trace. M7-WP6 counts its own $1 stop from $1.48.
Teardown: below, once M7-WP6 hands the install back.

## Teardown (third run)

M7-WP6 handed the install back at 09:51:36Z. Its rows moved the meter from $1.49 to $1.57: two edge days, its `m7x`
accounts and repositories, and migration objects in the buckets.

| Step | Result |
| --- | --- |
| 09:51:53Z, before teardown | `prefix_usd` **$1.58**: $1.48 for this row and its trace, about $0.10 for M7-WP6 |
| `teardown.py --sweep` | 7 torn down, no shard container left, exit 0 |
| Deleted | 3 queue consumers; 7 scripts with `force=true` (edge, tools-edge, hooksink, ops, site-a, site-b, site-c); 3 container applications; 3 buckets after emptying them (37, 48 and 58 objects, no multipart upload open); 3 queues; 5 secrets; image `graft-m7w4-gitshard:7a35071d` |
| 09:54:20Z, read-back | No script, container application, bucket, queue, secret or Durable Object namespace with the prefix; the image list holds none for `m7w4` |
| 09:54:20Z to 10:09:20Z, idle meter | No `graft-m7w4-` Worker or Durable Object invocation and no container usage row for an application not listed (GraphQL `workersInvocationsAdaptive`, `durableObjectsInvocationsAdaptiveGroups`, `containersUsageAdaptiveGroups`; `tests/m7/raw/bf62r3/idle.json`); no `graft-m7w4` container application listed; the prefix read $0 over the window |

The third run's figure stays $1.48. The three runs together: $4.73 of three $10 stops.

## Fourth run (2026-12-04, main `c329dfa6`): F276 fixed hosted; BF-62 fails on F310

**Result: FAIL on BF-62's "no metadata write gets 503", from a new cause, F310.** F276's scan fix holds hosted, and
the split ran to its slim end under load for the first time. Under the split's load, 28,910 of 43,258 answers
(66.8%) were 503, almost all "the repository's tier rows did not answer; retry (repo:196608: every member asked shed
the read: overloaded)": the followers shed narrow reads on `ANSWER_BYTES_MAX` while whole-tier dumps of about 32 MB
held it. The lead's ruling: a FAIL on that line, not a 90% pass. $2.67 at handover to M7-WP6.

### Steps (fourth run)

| Step | Time (UTC) | Result |
| --- | --- | --- |
| Builds from `c329dfa6` | 10:46 to 10:58 | CLI; site with `test-faults`; image `graft-m7w4-gitshard:c329dfa6`, the same digest as the third run's |
| Row start | 10:46:16 | $0 on `graft-m7w4-` |
| `init`, `sites add` a, b, c | 10:58 to 11:03 | Site c's first try was refused at the latency probe's `join` with workers.dev's 1104 "Script not found" and rolled back cleanly; the retry passed. rtt 0 -> 1 93 ms, 0 -> 2 274 ms |
| `apps init`, site day, genesis, edge, `install --genesis` | 11:03 to 11:10 | Same flags and 70-format list as the third run; genesis `11d13b97…` at `Release` index 3; precreate loop stopped |
| Apps, tools edge, hook sink, mint key, `graft-m7w4-ops`, edge with `--ops` | 11:07 to 11:11 | App 65536 and 131072; `PutVerifyingKey` ok |
| Seed, agent heads `pre1`, F275 probe `small` | 11:11 to 11:16 | Every route 200 or 201 |
| Comment seed, F276 poll (`f276.mjs`, 5 s) | 11:16:12 to 11:17:21 | 140,000 rows; 422,010,880, 421,957,632 and 421,957,632 bytes; digests equal (`tests/m7/raw/bf62r4/seedrows.json`) |
| Three writes; F275 probe `seeded` | 11:18 | Comments 201 (3.8, 0.9, 0.8 s); every route of `seeded` 200 or 201 on the ~422 MB tier |
| `before` | 11:19:21 | 100 of 100 bodies; feed 200 with a cursor; clusters PRs #1 and #2 `overlap:1`, #3 none, `/overlaps` both; `sqliteFull` 0 on all three |
| `split` | 11:19:28 to 11:47:16 | `splitAt` 421,281,216 on each member, `force` on the leader; seed and `MetaSplit` at 11:19:30; slim from 11:20:37, done at 11:47:06 (27.6 min) |
| `after` | 11:50 to 11:53 | Below |
| F307 (`f307.mjs`) and F310's route map (`f310.mjs`) | 11:56 to 12:06 | Below |
| Handover to M7-WP6 | 12:12:49 | $2.67 |

The supervised service that ran `row.mjs split` restarted it after it exited at its slim end, so nine more
`split` lines (each a `splitAt` and `force` on a split already done, 64 comments, no new split) ran from 11:47:19 to
11:49:44 before it was stopped. `tests/m7/raw/bf62r4/bf62.jsonl` keeps the row's lines and drops those nine.

### F276 on the fourth run

Site a led term 2 from the seed to the handover, through the seed, `before`, the split and `after`: no leader change
and no reset of its instance (`heapPeak` never fell in 245 polls), at most 66.8 MiB of Wasm memory
(`tests/m7/raw/bf62r4/poll.jsonl`). The third run's leader was terminated 187 times under three writes. The
followers did reset, under the split's load; that is F310, below.

### Split line (fourth run)

`row.mjs split` sent 30,581 commands in 27.8 min (18.3 a second against the 300 asked: `IN_FLIGHT` 64 at 3 to 8 s an
answer); the load ran to the slim end, under the $9 stop (`tests/m7/raw/bf62r4/bf62.jsonl`, the `summary` line):

| Kind | 2xx | 503 | Other |
| --- | --- | --- | --- |
| comment | 7,591 | 13,890 | 9 no answer |
| ref | 2,527 | 3,483 | 1 no answer |
| commit (tree, commit, ref update) | 0 | 6,006 | 5 no answer |
| pr | 796 | 3,793 | 1,422 422 (head branch not created: its commit 503'd) |
| release | 1,342 | 1,708 | |
| issue | 70 | 30 | |
| merge | 187 | | 391 409 (base moved); 7 no answer |

By message: 28,431 "every member asked shed the read: overloaded", 245 "too large for this edge's tier read", 197 "a
member's tier rows did not parse: overloaded", 34 "the leader answered no member's read index", 3 others.

### `after` (fourth run)

| Line | Result |
| --- | --- |
| 100 seeded bodies by key | 100 of 100 equal |
| Feed cursor from `before` | **410** "The cursor is older than the activity feed keeps", with `oldest_cursor` at index 7,329; the `before` cursor was at index 885. Not `FEED_RING`: the group held about 7,400 entries in all, under its 10,000. The ring is kept in memory and starts empty at boot (`workers/site/src/feed.rs`), and the member that answered had last booted at about index 7,329, one of the followers F310's dumps reset 47 and 48 times; a fresh poll answered 200 with a cursor. So the 410 is a symptom of F310 [inference: which member served the poll is not logged; only a member that booted near 7,329 answers that oldest cursor] |
| Hook deliveries | **Pass.** `pairs.json` held 0 pairs: `row.mjs` keeps a pair only when the issue's open and its first comment both answered. From the sink's own log: 70 issues opened under the split, 52 with a comment delivered, every one of them after the open, 0 out of order; 9,477 deliveries, 9,477 distinct GUIDs, no sequence gap. The other 18 have no comment to deliver: `GET issues/{n}` answered `comments: 0` for each of the 18 and the comment count matched the deliveries for each of the 52, so their comment writes were among the 503s (`tests/m7/raw/bf62r4/hooks.json`) |
| Clusters | Unchanged: PRs #1 and #2 `overlap:1`, #3 none; `/overlaps` the same two refs |
| LF-17 | The `after-slim` head on `graftyard/a1/work` (`c19cbb24…`, pushed 11:50:37) became PR #1's head; `/overlaps` for a1 answered a2 `conflict` at its `pre1` head. No `graftyard/overlap` check run on the new head within 180 s, nor at 12:20 (`check-runs` 200, empty); the `pre1` heads of PRs #2 and #3 have both check runs (11:15:56, 11:15:57). F312: the insights consumer did run on that install; its verdict commits were refused. From 11:59:56 site a's leader logged "insights 196608: insights POST: 503 ... the repository is too large for this edge's tier read" 300 times to 12:19:57 (Workers Logs), because `POST /api/graftyard/v1/repos/{o}/{r}/insights` reads both whole tiers (`agents::insights`, `api::read`). None of the 1,000-odd PRs the load opened under the split got a check run either |
| `sqliteFull` | 0, 0, 0 |
| Split state | Slim done on all three members (table 5, `last` empty); 433.8, 431.7 and 431.7 MB |

### F310: whole-tier reads crowd narrow reads out of a follower's answer budget

The 503s are follower sheds on `ANSWER_BYTES_MAX` (16 MB of distinct answer bytes streaming at once,
`workers/site/src/member.rs`). At 11:31 (`/stats`): site b's follower had shed 3,200 reads on `answerBytes` and site
c's 1,474, both 0 on every other gate, while their `readsBy` showed `rows:index:f` (a packed whole-tier dump, by
read-index) 627 and 236 times beside `rows.access:index:f` 3,395 and 1,295. Each follower's cached dump of the 433 MB
repository is 32,286,673 bytes (`memSplit.fold.caches.dumps`): a dump is not cut at `ROWS_BYTES_MAX` on the member,
only on the edge (`TierRows::dump`'s `Budget::READ` stops at 8 MiB of row bytes, and its packing makes 32 MB of it).
So one dump streaming to one edge puts a follower at twice `ANSWER_BYTES_MAX`, and every other read is shed until it
finishes; the edge then answers 503 "too large" or "did not parse" for the dump itself (245 and 197 answers).

The same dumps reset the followers: 48 and 47 new instances on sites b and c in the 22 minutes of load (a fall in
`heapPeak`), at 146 to 215 MiB of Wasm memory with 32.2 MB of answers in flight ("mem high" lines), and 11 and 6 of
those were "graftyard member storage write failed" aborts in Workers Logs; Durable Object invocations on b and c show
224 and 149 `internalError` (`durableObjectsInvocationsAdaptiveGroups`, 11:19 to 11:48). Site a, which serves no
read-index dump as leader (`tier-off-leader`), never reset.

**Which routes read whole tiers** (`tests/m7/wp4/f310.mjs`, after the load, one request at a time, 3 each; `whole` is
how many of the 3 moved a voter's `rows` count; `tests/m7/raw/bf62r4/f310.jsonl`):

| Route | Answers | Whole-tier reads |
| --- | --- | --- |
| `POST git/trees` | 503, 503, 503 | 3 of 3 (2 to 3 dumps each) |
| `POST git/commits` | 503, 503, 503 | 3 of 3 (4 to 5 each: its tree, then itself) |
| `PATCH git/refs/{ref}` | 200, 200, 200 | 3 of 3 |
| `POST pulls` | 201, 201, 201 | 2 of 3 |
| `POST releases` | 201, 201, 201 | 2 of 3 |
| `POST issues/{n}/comments`, `POST issues`, `POST git/refs`, `GET issues/{n}` | 200 or 201 | 1 of 3 each |
| `GET git/ref/{ref}` | 200, 200, 200 | 0 of 3 |

The git data API's writes (`POST git/blobs|trees|commits|tags`, format 32.44) are not in `narrow::rest_write_serves`,
so `rest_repo` reads them with `Rows::All`; their reply renders from the git cache's answer and the repository view
(`git_objects::written`), and the commit goes through `commit_objects` as a `Push`. `PATCH git/refs/{ref}` is in
`rest_write_serves` but `agents::write_ref` reads again through `validate` and the agent rows. The single dumps on
comments, issues and releases are the edge's other reads of the request (an `issues/{n}` read through the leader is
`rows.api`; a 1-in-3 dump on a route the member answers narrowly comes from a second reader in the same request,
`read_logins` or the agent's push context) [inference: the map counts reads per member, not per caller]. In the
split's mix, about 20% of commands were the git data API's tree, commit and ref update and 10% PR creates
(`row.mjs`), so most dumps came from those [inference from the mix and the map].

### F307 on the fourth run

`f307.mjs`, three rounds of `/abort` on the leader (site a), 2 s, then three comments (`tests/m7/raw/bf62r4/f307.jsonl`):

| Round | Leader after 2 s | Comments (status, ms) |
| --- | --- | --- |
| 0, 12:03:26 | none in 30 s | 201 2,391; 503 7,911; 201 2,352 |
| 1, 12:04:45 | none in 30 s | 201 4,827; 201 3,068; 201 2,203 |
| 2, 12:05:59 | none in 30 s | 201 4,405; 201 961; 201 901 |

Every round left the group leaderless until the first write arrived (F302: the reset leader comes back a follower and
no voter campaigns), so each first comment's time includes that election as well as the new instance's index build.
Against the warm comment before the reset (0.8 to 0.9 s), a first write after a reset cost 2.4 to 4.8 s and the
second 1.0 to 7.9 s. The election and the cold build are not split in this measurement [unverified]: F307's hosted
number is at most 2.4 to 4.8 s for the first write, against 4.9 s in the bed.

### Spend (fourth run)

`PREFIX=graft-m7w4- tests/fanout/acctcost.py 2026-12-04T10:46:16Z` (`tests/m7/raw/bf62r4/spend.jsonl`):

| Read | `graft-m7w4-` |
| --- | --- |
| 10:46:16Z, start | $0 |
| 11:16:11Z, before the seed | $0.05 |
| 11:24:33Z, split | $1.50 |
| 11:47:16Z, slim end | about $2.40 |
| 12:12:48Z, handover to M7-WP6 | **$2.67** |

M7-WP6 counts its $2 stop from $2.67. Teardown: below, once M7-WP6 hands the install back.

## Teardown (fourth run)

M7-WP6 handed the install back at 12:44:31Z, with its sites and edge back on this run's `c329dfa6` lines and its one
Secrets Store entry (`graft-m7w4-run-service-key`) already deleted at 12:39Z. It reported `prefix_usd` $2.91 at
12:44:45Z, about $0.24 for its row (BF-65, 22 of 22). Its `m7y` accounts and `m7yo/tool` (repo:524288) went with the
install's members and buckets.

| Step | Result |
| --- | --- |
| 12:45:41Z, before teardown | `prefix_usd` **$2.91**: $2.67 for this row, about $0.24 for M7-WP6 |
| `teardown.py --sweep` | 4 torn down, no shard container left, exit 0 |
| Deleted | 3 queue consumers; 7 scripts with `force=true` (edge, tools-edge, hooksink, ops, site-a, site-b, site-c); 3 container applications; 3 buckets after emptying them (29, 21 and 14 objects); 3 queues; 5 secrets (no `graft-m7w4-run-service-key` was left to delete; `graft-m4a-run-service-key` untouched); image `graft-m7w4-gitshard:c329dfa6` |
| 12:48:18Z, read-back | No script, container application, bucket, queue, secret or Durable Object namespace with the prefix; the image list holds none for `m7w4` |
| 12:48:18Z to 13:03:18Z, idle meter | No `graft-m7w4-` Worker or Durable Object invocation (`tests/m7/raw/bf62r4/idle.json`). **One container still ran:** site-b's gitshard application `5fc2f80b…`, deleted at 12:47, kept logging 0.63 CPU-s and 6 GiB allocated a minute through at least 13:08, 8.3 CPU-s in the window, about $0.055 an hour at `acctcost.py`'s rates. The containers API and `wrangler containers` answer `APPLICATION_NOT_FOUND` for it, so nothing on the account can stop it; sites a and c's containers stopped with their applications |

The fourth run's figure is $2.67; the four runs together, $7.40 of four $10 stops. The orphaned container is not
under the prefix meter once its application is gone (`acctcost.py` names usage by listed application), so the idle
meter does not count it. Reported to the lead at 13:12Z: it needs Cloudflare support or its own stop (a container's
`sleepAfter` does not run once its Durable Object namespace is gone) [inference: why it outlived its application is not
known; run 3's teardown, in the same order, left no such container].

### The orphaned site-b container, read every 30 minutes

The lead's ruling (2026-12-04): read its usage at $0 about every 30 minutes, count it toward graft-m7w4 by hand since
`acctcost.py` misses it, and ask for a Cloudflare ticket if it still runs at 16:00Z. Ticket details: application
`5fc2f80b-6267-4c1e-bd6d-77d5ef701e94`, instance `ecf7f59fd84a490ef46acac6a0d95412acc904893ffe431aed4d97edd498c10d`,
placement `fbdebe6c-1942-42c1-953b-a9452c1954be` at lhr19 (WEUR). The instance's previous placement (`4eae0cef…`, the
same instance and location) ran from 11:15Z and stopped at 12:45Z, and `fbdebe6c` started in the minute of the
teardown, so the deletion looks to have moved the instance, not stopped it [inference from the per-minute
`containersUsageAdaptiveGroups` rows]. The scripts were deleted at 12:46:43 to 12:46:46Z (audit log); the application's
delete answered `success: true` just after, with no audit-log line.

| Read at | Last 15-minute bucket with usage | Rate | Since 12:46Z |
| --- | --- | --- | --- |
| 13:16Z | 13:15Z, `fbdebe6c` | 0.63 CPU-s and 6 GiB a minute | about $0.03 |
| 14:07Z | 14:00Z, `fbdebe6c` | 0.64 CPU-s and 6 GiB a minute | $0.077 |

## F310's bed (2026-12-04, branch `f310-fix`, $0)

`tests/f276bed/f310.mjs` on the F276 bed's state (three members of repo:65536 at about 450 MB, local workerd, test
builds): each route of the mix sent three times alone with its reads counted by kind (the route map), then 60 s of 32
requests in flight (comment, issue create, `GET issues/1`, `GET git/ref`, `POST git/trees`, `POST git/blobs`, `PATCH
git/refs`) beside four loops sending whole-tier dumps by read-index straight to the two followers, as a route that still
reads whole tiers would. The bed has no git cache shard, so a git data API write ends at the shard (503 "this object has
no container") and a `PATCH` at validate (422): only the reads in front of them count. Raw: `tests/m7/raw/f310bed/`.

| | Before (the F276 bed's build of 2026-12-04 04:35Z) | `f310-fix` |
| --- | --- | --- |
| A follower's dump on the wire | 32,142,628 bytes | 8,386,612 bytes (`ROWS_BYTES_MAX` 8,388,608) |
| Route map: dumps per 3 requests | `POST git/trees` 3, `POST git/blobs` 3; every other route 0 | 0 on every route |
| Narrow reads shed under the load (comment, issue, `GET issues/1`, `git/ref`) | **211** (comment 58 of 59, issue 54 of 54) | **0** (comment 61 of 61 201, issue 61 of 61 201) |
| Followers' `answerBytes` sheds | 1,042 and 1,042 | 0 and 0 |
| Dumps sent to followers: served, declined `notLeader` | 4, 0 | 2, 34 |
| Followers' peak wasm memory (`memHigh`), answers in flight at it | 163.6 and 163.7 MiB, 32.1 MB | **52.8 and 53.2 MiB**, 8.4 MB |

The before build is not main less this fix (it predates c329dfa6, and its edge did not enable 32.44, so its git data API
writes read their dump and then answered 503), but it reads the same state with the same dump path. The fix passes the
lead's bed line: 0 narrow reads shed and no follower over about 70 MiB. With one dump allowed, a dump the follower
already streams declines the next; local workerd held each dump about 0.4 s, so most dump loops met one in flight.

## Fifth run (2026-12-04, main `320e568b`): F310 and F312 hold hosted; BF-62 fails on two new causes

**Result: FAIL on two BF-62 lines, each from a new cause; F310 and F312 pass hosted.** Under the split's load, 18,987
of 19,132 answers were the write's own answer (2xx, or the 409 and 422 a moved base and a branch not created give), and
0 were the follower sheds of the fourth run (28,910 there). 145 merges answered 503 from the git cache container
(F315, below). The pre-split feed cursor got 410 because its serving follower became the leader (F316, below).
LF-17's check run appeared on the `after-slim` head. $3.72 on the prefix meter at 15:56Z, plus about $0.09 for the
orphaned container in the same window.

### Steps (fifth run)

| Step | Time (UTC) | Result |
| --- | --- | --- |
| Builds from `320e568b` | 14:24 to 14:36 | CLI; site with `test-faults`; image `graft-m7w4-gitshard:320e568b` |
| Row start | 14:24:15 | $0 on `graft-m7w4-` |
| `init`, `sites add` a, b, c | 14:36 to 14:41 | The first `init`'s site a failed three times (a settings 404 just after its deploy, then the bucket's 409 on retry) after b and c had been recorded; b's and c's scripts, container applications and buckets were deleted and `init` ran again. Then a, b, c added as ids 0, 1, 2 (rtt 2 -> 0 186 ms, 2 -> 1 171 ms) |
| `apps init`, site day, genesis, edge, `install --genesis` | 14:42 to 14:47 | Same flags and 70-format list as the fourth run; genesis `e0fc6b0a…` at `Release` index 3; precreate loop stopped |
| Apps, tools edge, hook sink, mint key, `graft-m7w4-ops`, edge with `--ops` | 14:50 to 14:55 | App 65536 and 131072, all seven commands `ok`; `PutVerifyingKey` ok |
| Seed, agent heads `pre1`, F275 probe `small` | 14:55 to 15:01 | Every route 200 or 201 |
| Comment seed, F276 poll (`f276.mjs`, 1,500 s) | 15:02:13 to 15:03:11 | 140,000 rows; 422,051,840, 421,998,592 and 421,998,592 bytes; digests equal (`tests/m7/raw/bf62r5/seedrows.json`) |
| F275 probe `seeded` | 15:03:40, 15:04:18 | The first try's `ls-remote` answered 503 "the leader answered no member's read index: overloaded (unanswered)" during an election (below; `f275-seeded-try1.log`); the second, every route 200 or 201 |
| `before` | 15:05:03 | 100 of 100 bodies; feed 200 with a cursor at index 973; clusters PRs #1 and #2 `overlap:1`, #3 none |
| `split` | 15:05:10 to 15:35:51 | `splitAt` 421,305,792 on each member, `force` on the leader (site b); slim from 15:06:27, done at 15:35:35 (30.4 min). The service was stopped at the summary line, so no restart ran |
| `after` | 15:37:11 | Below |
| F310's route map (`f310.mjs 3`) | 15:45 to 15:47 | Below |

### Leaders (fifth run)

From the F276 poll (`tests/m7/raw/bf62r5/poll.jsonl`, every 5 s to 15:27): site a led term 2 through the seed; at
15:03:43 the group had no leader, and site b led term 3 from 15:03:56; at 15:08:52, under the split's load, site a led
term 4 to the end. No member's instance reset (`heapPeak` never fell, 262 polls each), at most 66.9, 97.8 and
80.7 MiB of Wasm memory on sites a, b and c, and 0 shed reads on every member.

**The two moves, traced at $0** (the lead, 2026-12-04; Workers Logs of the three site scripts, 15:02:40 to 15:04:10 and
15:08:20 to 15:09:05, with the F276 poll):

1. **15:03:10 to 15:03:56, site a to site b.** At 15:03:10, as `seedrows.mjs` released each member's snapshot hold,
   site a's member of repo:196608 came back a follower with `leader: null` in term 2, and so did b and c; its
   `/stats` `inbound` counts started again from zero (`raft` 271 to none, `bench_seed` 16 to 1), so its object
   restarted; what restarted it is not in the logs (no exception, abort or trap line from 15:02:40) [unverified]. No voter campaigned for 33
   s, F302's case (`decisions/OPEN-QUESTIONS.md`), until the F275 probe's `ls-remote` at 15:03:40 reached the group
   (its first try 503'd for that reason). Site a led again at 15:03:49; each site script logged its once-per-isolate
   release line for several member objects from 15:03:48 to 15:03:51, so new isolates served them [inference]. Its first
   AppendEntries to sites b and c met members loading their 422 MB folds: `/raft` calls on b and c took 2,993 to
   3,046 ms (15:03:52 to 15:03:54), past `CALL_DEADLINE` (1 s). At 15:03:55.055 site a logged `StepDown { why:
   CommitErrors { calls: [(SiteId(1), 6, 3), (SiteId(2), 6, 3)] }, to: Some(SiteId(1)) }` and `TransferStarted { to:
   SiteId(1), why: StepDown }`: 3 of 6 calls to each failed in the 10 s window, and a leader that had committed two
   entries is not busy (`HOLD_ENTRIES` 5, `step-busy`), so it moved. Site b led term 3 from 15:03:56.
2. **15:08:52, site b to site a.** Site b logged `TransferStarted { to: SiteId(0), why: Home }` (15:08:55.578 on its
   clock): site a is the group's `home`, recovered and caught up, and the transfer back waits for a quiet leader
   (`home-quiet`, at most `HOME_DEFER_MAX` 600 s). This is the designed move, and the one that made the cursor's
   follower the leader (F316).

So move 1 is F302 (a restarted leader object, then nobody campaigns) followed by a STEP_DOWN on cold followers'
first calls, and move 2 is `home` by design. Neither is F315 or F316's cause; move 2 is F316's trigger.

### Split line (fifth run)

`row.mjs split` sent 19,132 commands in 30.7 min (10.4 a second), to the slim end, under the $9 stop
(`tests/m7/raw/bf62r5/bf62.jsonl`, the `summary` line):

| Kind | 2xx | 503 | Other |
| --- | --- | --- | --- |
| comment | 13,500 | 0 | 2 no answer (client) |
| ref | 3,720 | 0 | |
| commit (tree, commit, ref update) | 3,720 | 0 | |
| pr | 2,984 | 0 | 736 422 (a head branch whose load write had not landed) |
| release | 1,910 | 0 | |
| issue | 100 | 0 | |
| merge | 319 | **145** | 1,772 409 (base moved) |

Every 503 is a merge's, and every one is the git cache's answer to `merge_plan` (`workers/edge/src/api.rs`): 31 "the
git cache: 503 {"warming":true}" (14 from 15:19 to 15:20, the rest from 15:30), and 114 "the git cache: 422 Error:
There are more than 4096 concurrent connections inbound to the container, surpassing the limit", all from 15:30 to
15:35. Site a's Workers Logs for 15:31 to 15:33 show its `GitShard` object's `POST https://shard/validate` calls, 152
canceled and 72 errors in two minutes. The container behind the leader's site took the load's pushes' validates, its
catch-ups and the merges' plans at once [inference: the load opens about 1.6 PR branches a second, each with a
commit, and the 4096-connection count is the container runtime's, not ours].

### `after` (fifth run)

| Line | Result |
| --- | --- |
| 100 seeded bodies by key | 100 of 100 equal |
| Feed cursor from `before` | **410**, `oldest_cursor` at index 8,836; the `before` cursor was at index 973. `feed.gone` (each voter's `/status`): site a, now the leader, boot `2762049…`, ring floor 973 through 8,836; sites b and c, followers, floors 8,836 through 8,836. So the cursor is still in the ring of the member that issued it (site a, a follower at `before`), and that member leads now, so it serves no poll (`feed_role`); the other two rings started at their first poll, this one (`Ring::start`, LM-1 round 7), so each answers 410, and the edge returns 410 when every member it tried does (`graftyard_git::feed::route`). No member restarted. Two more polls at 15:44 gave 410 and 503 (the 503: a read index during the same answer) |
| Hook deliveries | **Pass.** 100 pairs (issue opened, then its first comment), 100 in order, 0 bad |
| Clusters | Unchanged: PRs #1 and #2 `overlap:1`, #3 none; `/overlaps` the same two refs |
| LF-17 | **Pass.** The `after-slim` head `50428762…` on `graftyard/a1/work` (pushed 15:36:56) got its `graftyard/overlap` check run, `neutral`, "1 overlapping ref(s), worst conflict"; `/overlaps` for a1 answered a2 `conflict` at its `pre1` head (F312 holds). The load's own PRs are on `load/` branches with no `path_set` row, so they get no insights job (`insights::jobs`) |
| `sqliteFull` | 0, 0, 0 |
| Split state | Slim done on all three members (table 5, `last` empty); 458.8, 456.9 and 455.9 MB |

### F310's route map (fifth run)

`f310.mjs 3` after the load (`tests/m7/raw/bf62r5/f310.jsonl`): every route answered 200 or 201 three times, and none
moved a voter's whole-tier `rows` count: `POST issues/{n}/comments`, `POST issues`, `POST releases`, `POST git/refs`,
`POST git/trees`, `POST git/commits`, `PATCH git/refs/{ref}`, `POST pulls`, `GET issues/{n}` and `GET git/ref/{ref}`,
each 0 of 3. In the fourth run `POST git/trees` and `POST git/commits` read 2 to 5 dumps each and answered 503 every time.

### BF-62 by line (fifth run)

| Line | Result |
| --- | --- |
| Zero `SQLITE_FULL` | Pass (0, 0, 0) |
| No metadata write gets 503 | **Fail**: 145 merges of 2,236 (6.5% of merges, 0.76% of the load) answered 503 from the git cache container (F315). Every other write kind had 0 |
| `MetaHalf` within 60 s, none lost or doubled | Not measured by `row.mjs`, as in the earlier runs |
| Comment never delivered before its issue, 100 of 100 | Pass (100 of 100) |
| Pre-split feed cursors continue with no 410 | **Fail**: 410 after the cursor's follower became the leader (F316) |

**F315, the merge 503s.** `merge_plan` asks the leader's site's git cache shard; under the load that container
passed its runtime's 4,096 inbound connections and answered `warming` while catching up. A merge's command is not sent,
so nothing is half-written; the client gets 503 with `Retry-After`. Not F310: no read was shed.

**F316, the feed 410.** A follower's ring starts at its first poll, so a cursor lives only on the follower that
served it, and a leader change that makes that follower the leader leaves no member able to continue it. The design's
ring rule (`design/AGENT-LAYER.md`, "Activity feed": "An install or a first poll ... restarts the ring") allows the 410,
but BF-62's line does not. The fourth run's 410 had a different cause (resets from F310's dumps).

### F315's trace and bed (after the fifth run, $0)

Site a's Workers Logs for 15:31 to 15:33 (`GitShard` fetch events, 403 of them on the network's first shard):

| Route | Outcome | Count | Wall p50 | Wall max |
| --- | --- | --- | --- | --- |
| `/validate` | ok | 141 | 176 ms | 896 ms |
| `/validate` | canceled | 156 | 8,671 ms | 17,033 ms |
| `/merge` | ok | 55 | 1,847 ms | 4,294 ms |
| `/catchup` | ok | 17 | 1,037 ms | 5,830 ms |

At most 13 `/merge` calls were in flight on one object at once (from wall times). The 4,096-connection error also
failed 13 shard catch-ups, 6 compose steps and 3 warms. So the connections were not merges: the canceled validates
(callers the edge's hedge or a pool forward gave up) each held their container call while the container queued them,
because nothing ended it.

`tests/connbed/run.sh` (local workerd 1.20261023, the site's own test-faults build, a stand-in container port that
holds every call and counts the open ones): 20 calls to one shard object, each given up at 1,500 ms, all 20 reaching
the container first (peak 20).

| Build | The edge aborts its call | Open at the container 2 s later |
| --- | --- | --- |
| main (`7c669e91`), no flag | no | 20 of 20 |
| main (`7c669e91`), no flag | yes | 20 of 20 |
| `f315-f316`, no flag | yes | 20 of 20 |
| `f315-f316`, `enable_request_signal` | no | 0 of 20 |
| `f315-f316`, `enable_request_signal` | yes | 0 of 20 |

In smaller beds of the same shape: a dropped stub fetch alone never fired the shard's signal, nor did a client
leaving an edge that awaited the shard (0 of 10); the request's own signal set on the fetch fired 10 of 10 times and
left all 10 connections open, while `AbortSignal.any` of it closed them; unread 70 KB 409 bodies held 40 of 40
connections until the isolate collected them, about 5 s, and cancelled held none. With the flag, workerd logs each
given-up call as "Uncaught Error: AbortError: The client has disconnected", the abort ending the call.

### Spend (fifth run)

`PREFIX=graft-m7w4- tests/fanout/acctcost.py 2026-12-04T14:24:15Z` (`tests/m7/raw/bf62r5/spend.jsonl`):

| Read | `graft-m7w4-` |
| --- | --- |
| 14:24:15Z, start | $0 |
| 15:01:39Z, before the comment seed | $0.07 |
| 15:10:21Z, split (the row's own read) | $1.70 |
| 15:35:35Z, slim end | about $3.10 |
| 15:56:53Z, after `after` and the route map | **$3.72** |

The orphaned site-b container from the fourth run is not under the prefix meter; it cost about $0.09 from 14:24Z to
15:56Z and $0.17 since 12:46Z (`tests/m7/raw/bf62r5/orphan.txt`). Five runs: $7.40 + $3.72 = $11.12 on the prefix,
plus the orphan.

### The orphaned site-b container (readings to 15:50Z)

| Read at | Last 15-minute bucket with usage | Rate | Since 12:46Z |
| --- | --- | --- | --- |
| 14:17Z | 14:15Z, `fbdebe6c` | 0.64 CPU-s and 6 GiB a minute | $0.087 |
| 15:02Z | 14:45Z, `fbdebe6c` | 0.65 CPU-s and 6 GiB a minute | $0.129 |
| 15:20Z | 15:15Z, `fbdebe6c` | the same | $0.147 |
| 15:50Z | 15:45Z, `fbdebe6c` | the same | $0.174 |

## Sixth run (2026-12-04, main `4e52e2b0`): F315 and F316 hold hosted; every measured BF-62 line passes

**Correction (2026-12-06, `decisions/DECISIONS.md`, "`seed-after-split`").** This run's split held under load (no
`SQLITE_FULL`, no metadata 503, deliveries in order) but moved none of the seeded rows. `MetaSeed` named the metadata
snapshot at index 4, taken before `seedrows.mjs` wrote the 140,000 rows (`written` 839), so the child restored a
tier without them, and the slim, which empties only rows written at or before the seed, emptied none. The members grew
from about 422 MB to 464 to 467 MB through the split. BF-62's half-move clause (`MetaHalf`) was never exercised. Read
"PASS" below as the load lines only, not as a split that freed storage. See "Run 7", "`metaHalf`: the cause".

**Result: PASS on the four BF-62 lines `row.mjs` measures; the `MetaHalf` line is still not measured.** Under the
split's load, 18,826 commands in 23.9 min, 0 answered 503 (145 merges did in the fifth run), and `merge_plan`'s git cache
logged no 4,096-connection error. The pre-split feed cursor continued (200, cursor returned, no 410). Every voter's
`/status` counted `missPolls` 0 during the row. $3.41 on the prefix meter at 21:33:36Z, torn down by 21:42:33Z.

### Steps (sixth run)

| Step | Time (UTC) | Result |
| --- | --- | --- |
| Builds from `4e52e2b0` | 20:23 to 20:35 | CLI; site with `test-faults`; image `graft-m7w4-gitshard:4e52e2b0` (new digest: `containers/git/server/compose.go` changed since the fifth run) |
| Row start | 20:23:13 | $0 on `graft-m7w4-` |
| `init`, `sites add` a, then b and c | 20:31 to 20:39 | Site a added alone first, so a, b, c are ids 0, 1, 2 with no retry (the fifth run's id-order unwind avoided); rtt 0 -> 1 103 ms, 0 -> 2 153 ms |
| `apps init`, site day, genesis, edge, `install --genesis` | 20:39 to 20:46 | The site day's scripts carry `enable_request_signal` (F315), compat date 2026-10-01; genesis `18f605ee…` at `Release` index 3; precreate loop stopped |
| Apps, tools edge, hook sink, mint key, `graft-m7w4-ops`, edge with `--ops` | 20:46 to 20:48 | App 65536 and 131072, all seven commands `ok`; `PutVerifyingKey` ok |
| Seed, agent heads `pre1`, F275 probe `small` | 20:48 to 20:52 | Every route 200 or 201 |
| Comment seed, F276 poll (`f276.mjs`, 1,500 s) | 20:53:00 to 20:53:55 | 140,000 rows; 422,047,744, 421,994,496 and 421,994,496 bytes; digests equal (`tests/m7/raw/bf62r6/seedrows.json`). Site a led throughout the poll |
| F275 probe `seeded` | 20:55, 20:56 | Every route 200 or 201 five times (the first try was cut by a local 35 s timeout, not by the install) |
| `before` | 20:56:47 | 100 of 100 bodies; feed 200 with a cursor at index 959; clusters PRs #1 and #2 `overlap:1`, #3 none |
| `split` | 20:56:57 to 21:20:54 | `splitAt` 421,338,560 on each member, `force` on the leader (site a); slim from 20:58:14, done at 21:20:34 (22.3 min); the service stopped at the summary line |
| `after` | 21:21:53 | Below |
| F310's route map (`f310.mjs 3`) | 21:30 to 21:32 | Below |
| Teardown | 21:33 to 21:42 | Below |

### Split line (sixth run)

`row.mjs split` sent 18,826 commands in 23.9 min (13.1 a second), to the slim end, under the $9 stop
(`tests/m7/raw/bf62r6/bf62.jsonl`, the `summary` line):

| Kind | 2xx | 503 | Other |
| --- | --- | --- | --- |
| comment | 13,277 | 0 | 9 no answer (client) |
| ref | 3,660 | 0 | |
| commit (tree, commit, ref update) | 3,658 | 0 | 2 no answer (client) |
| pr | 2,831 | 0 | 829 422 (a head branch whose load write had not landed, as in the fifth run) |
| release | 1,880 | 0 | |
| issue | 100 | 0 | |
| merge | 345 | **0** | 1,787 409 (base moved), 1 no answer (client) |

**F315 hosted.** Site a's `GitShard` fetch events for 21:16 to 21:18, the load's busiest minutes on the leader's site
(Workers Logs, 35,003 events): `/validate` 607 ok (p50 184 ms) and 677 canceled (p50 2.9 s), `/merge` 339 ok and 3
canceled, `/objects` 232 ok, `/catchup` 44 ok, and no event naming the container's concurrent-connection limit or
`warming`. The canceled calls are the given-up calls F315 ends with their caller; in the fifth run the same kind
stayed open and the container reached 4,096 connections at about minute 25.

### `after` (sixth run)

| Line | Result |
| --- | --- |
| 100 seeded bodies by key | 100 of 100 equal |
| Feed cursor from `before` | **200**, cursor returned, no 410. `feed.rings`: site a (leader) `polls` 0; site b (follower) `polls` 15, ring floor 839 through 8,920, which holds the cursor's index 959; site c `polls` 0. `missPolls` 0 on every voter, so no poll needed the leader fallback (`feed-ring-miss`) |
| Hook deliveries | **Pass.** 100 pairs, 100 in order, 0 bad |
| Clusters | Unchanged: PRs #1 and #2 `overlap:1`, #3 none |
| LF-17 | **Pass.** The `after-slim` head `227033bd…` on `graftyard/a1/work` got its `graftyard/overlap` check run, `neutral`, "1 overlapping ref(s), worst conflict"; `/overlaps` for a1 answered a2 `conflict` at its `pre1` head |
| `sqliteFull` | 0, 0, 0 |
| Split state | Slim done on all three members (table 5, `last` empty); 467.1, 463.7 and 463.6 MB |

The feed answered 0 events past index 959 because the load's commands make no `ActivityEvent` (no lease, task,
agent push, verdict or agent PR between `before` and `after`); the `after-slim` push came after the read.

### After the row: the group idles and every member restarts

From 21:22:58 every voter's ring read floor = through = 8,929 (`tests/m7/raw/bf62r6/feed-idle.txt`), and the same
`before` cursor got 410 from 21:23. Each `/status` read 50 s or more apart from 21:28 showed a new `boot` on all three
members, with `leader: null` in term 2 until the next write (the F302 state: no member campaigns while idle). Site b's
Workers Logs for 21:21 to 21:26 hold no error or exceeded-limit event, only three `canceled` invocations [inference:
idle object restarts, since the boot changes only when the object restarts; why each restart drops the leader role is
F302, not fixed by the lead's ruling]. Each member's ring is keyed by object and boot (`feed-per-member`), so a restart
clears it, and a cursor from before the restart gets 410 by the ring rule in `design/AGENT-LAYER.md`, "Activity feed".
F310's route map then ran first on the idle group: its first `POST issues/{n}/comments` answered 503 after 4.9 s ("the
repository's tier rows did not answer; retry (repo:196608: every member asked shed the read: overloaded)"), while the
group had no leader; its next two and every other route answered 200 or 201. Neither falls inside the row's window,
and BF-62's lines pass as measured, but a client polling the feed across an idle minute loses its cursor.

### F310's route map (sixth run)

`f310.mjs 3` after the load (`tests/m7/raw/bf62r6/f310.jsonl`): every route answered 200 or 201 three times except the
first comment above, and none moved a voter's whole-tier `rows` count (0 of 3 each).

### BF-62 by line (sixth run)

| Line | Result |
| --- | --- |
| Zero `SQLITE_FULL` | Pass (0, 0, 0) |
| No metadata write gets 503 | **Pass** (0 of 18,826) |
| `MetaHalf` within 60 s, none lost or doubled | Not measured by `row.mjs`, as in every run; and not exercised: the seed at index 4 held none of the seeded rows, so none moved (correction above) |
| Comment never delivered before its issue, 100 of 100 | Pass (100 of 100) |
| Pre-split feed cursors continue with no 410 | **Pass** (200 at `after`, from the cursor's own follower's ring) |

### Spend (sixth run)

`PREFIX=graft-m7w4- tests/fanout/acctcost.py 2026-12-04T20:23:13Z` (`tests/m7/raw/bf62r6/spend.jsonl`):

| Read | `graft-m7w4-` |
| --- | --- |
| 20:23:13Z, start | $0 |
| 20:52:50Z, before the comment seed | $0.06 |
| 21:02:05Z, split (the row's own read) | $1.76 |
| 21:17:26Z, split (the row's own read) | $2.97 |
| 21:29:32Z, after `after` | $3.38 |
| 21:33:36Z, before teardown | **$3.41** |

The prefix meter names usage by listed application and script, so it reads $0 once they are deleted (21:43:34Z). Six
runs: $11.12 + $3.41 = $14.53 on the prefix, plus the fourth run's orphan ($0.354).

## Teardown (sixth run)

| Step | Result |
| --- | --- |
| 21:33:36Z, before teardown | `prefix_usd` **$3.41** |
| `teardown.py --sweep` | 15 torn down, all 200, no shard container running, exit 0 |
| Workers Logs saved first | `~/.cache/m7w4c/logs/`: the idle window on each site, site a's load minutes, the route map's edge minute |
| Deleted (21:36:40Z) | 3 queue consumers; 7 scripts with `force=true` (edge, hooksink, ops, site-a, site-b, site-c, tools-edge); 3 container applications |
| Buckets | Emptied (28, 27 and 5 objects); no open multipart upload on any of the three; deleted |
| Queues, secrets | One queue DELETE hung over 4 minutes with no answer; the script was stopped, and the queue it was on was gone at the read-back. The other two queues and the 5 secrets (`MCP_APP_KEY_A`, `MCP_CLIENT_SECRET_A`, `INSIGHTS_APP_KEY_A`, `MCP_SEAL_KEY_A`, `mint-wrap-key`) were deleted one by one, all `success` |
| Durable Object namespaces, image | Namespaces gone with their scripts; image `graft-m7w4-gitshard:4e52e2b0` deleted |
| 21:42:33Z, read-back | No script, container application, bucket, queue, secret or Durable Object namespace with the prefix; the image list holds none for `m7w4` |
| 22:06:43Z, container usage by application | Sites a, b and c's gitshard applications (`dda1385b`, `d5203fb7`, `78df766f`, deleted 21:36:40Z) have usage through the 21:30Z bucket (113.0, 109.1 and 23.0 GiB-min) and none in the 21:45Z or 22:00Z buckets: no container of this run outlived its application, unlike the fourth run's site b. Usage in those buckets belongs only to applications outside the prefix |

## The idle restarts after the sixth run, traced ($0)

The lead's ruling of 2026-12-04: find what a restart is, what wakes the members, and why the first read after an idle
spell sheds, before any fix. Read from the three site scripts' saved Workers Logs (every event, 21:21 to 21:26 and
21:30:20 to 21:31:10) and the edge's 503 line, then reproduced in local workerd (`tests/idlebed`). Nothing hosted ran.

### What a restart is: an idle eviction, woken by the reads that saw it

No event in the window ends `exceededMemory`, `exceededCpu`, in an exception or with a deploy; every outcome is `ok`,
except three `canceled` alarms of other objects on site b [measured]. Sites b and c's repository members (`72d4be14…`,
`4e0a464e…`) took their last request at 21:24:06 and then nothing for 374 s; site a's (`84ee3c9d…`) took alarms about
every 2 s until 21:25:04 and then nothing for 316 s. The next event on all three was one of the four `/status` reads my
probes sent at 21:30:21 [measured]. A restore draws a new `boot`, and `boots` stayed `[0, 0]`, because a boot more than
`BOOT_IDLE` (5 s) after `saved_at` is an idle eviction and is not counted (`design/DESIGN.md`, Shape, `boots`). So the
"restart about once a minute" was the cadence of my own `/status` reads, each waking an evicted object. No self-armed
alarm and no reconnect woke the members in the silent spans, and site a's 2 s alarms stopped on their own.

### Why the feed cursor got 410

A member's feed ring lives in memory, keyed by object and boot (`workers/site/src/feed.rs`, `of`; `feed-per-member`),
and a new boot starts it at the first poll (`Ring::start`). Site b's ring held the cursor at 21:21:53 (floor 839) and
read floor = through = 8,929 at 21:22:58, the first poll after its restart at 21:22:55 (the isolate's first-log line)
[measured]. Any eviction of the member that holds a cursor loses it, and a follower of an idle group is evicted within
seconds of its last request. BF-62's line passed only because `after` polled within 80 s of the load. The ring rule
(`design/AGENT-LAYER.md`, "Activity feed": "An install or a first poll ... restarts the ring") allows this 410, so
it is a design gap, not a code bug.

### Why the first write after the idle spell got 503

The edge's line for `POST issues/4/comments` at 21:31:00: `spread: "shed"`, members `repo:196608#1#f1` and `#f2`, each
`ms: 2000`, `shed: false`: neither follower answered its read-index `/read` inside `FOLLOWER_CALL` (2 s), so the write's
tier read failed "every member asked shed the read" (`graftyard_lookup::spread_verdict`) [measured]. On the members,
site b's `/read` ran 4,421 ms wall with 2,614 ms CPU and site c's 1,999 ms wall with 1,611 ms CPU; after the load, no
other `/read` on them took over 500 ms of CPU except site c's first one after the load (1,473 ms at 21:21:34)
[measured]. Site a had resumed its term by 21:31:04 (`/commit`), so the leader was not the cause.

The cost is the account index's rebuild. The write's read is a narrow write answer
(`graftyard_api::narrow::write_answer`), which calls `named_accounts` for its login picks; that reads each tier's kept
`NamedIndex` (`workers/site/src/tier.rs`, `TierSql::named`), held in memory only, so a new boot finds it empty and
`NamedIndex::build` scans every `NAMING` table, `comment`'s 140,000 rows among them. F276 put this index in so the scan
would not run per hook delivery; it still runs once per boot, and an idle group's members boot on every wake.

The bed (`tests/idlebed`, F276's bed at about 422 MB, the site's own build of `cfc6dfb3`, with a log line around
`NamedIndex::build` added for the run and removed after):

| Read on each follower | Site 1 | Site 2 |
| --- | --- | --- |
| First narrow write read of a boot (three boots each) | 2,009 to 2,245 ms | 1,952 to 2,302 ms |
| The same read again, same boot | 97 to 571 ms | 113 to 457 ms |
| Access rows alone, first of a boot (no account index) | 202 ms | 118 ms |
| `NamedIndex::build` of the metadata tier, logged | 1,523 and 1,529 ms | 1,538 and 1,456 ms |
| `NamedIndex::build` of the core tier, logged | 0 ms | 0 ms |

So on a woken follower the first write read spends about 1.5 s scanning the metadata tier, and with the read itself
it passes 2 s, as hosted [measured, local workerd; hosted CPU was 1.6 to 2.6 s]. Every repository write and every
narrow API read that needs logins (`narrow::answer`, `command_rows`) and every hook directory
(`hookseq::directory`) pays it once per boot. The scan grows with the tier: this is 140,000 comments.

Site a's first `/entries` after its own restore (2,586 ms CPU, 21:30:48) is a log read, not this index, and did not
shed anything; it is noted, not traced.

### What a fix would change (not built)

The 503 and the 410 have one trigger, a woken member, and separate causes:

1. **The account index.** Persist `NamedIndex` with the tier (a table of account and count, written in the same
   transaction as the rows that change it), so a boot reads it instead of scanning; or build it on the alarm after a
   restore, off the read path, and let a read before then answer `whole: true` for its picks. The first moves the
   cost to every apply that touches a `NAMING` row; the second leaves the first read slower but never past 2 s.
2. **The feed ring.** A ring that dies with the boot cannot keep a cursor across an idle eviction on any member. The
   edge's ring-miss fallback (`feed-ring-miss`) ends at the leader, whose ring is also in memory. Either the ring
   restarts from the member's applied log back to its floor on the first poll after a boot (the events are a fold
   of the log the member still holds), or the design's 410 rule names an idle eviction and BF-62's line is read
   against it. Which one is the lead's call; the first changes `Ring::start` and costs a log scan of up to
   `FEED_RING` entries per boot of a polled member.

### Fix (a): the account index stored with the tier ($0, 2026-12-05)

The lead's GO for (a). Each tier keeps its `NamedIndex` in `<t>__named` beside its rows (`workers/site/src/tier.rs`,
`NamedKeep`; `decisions/DECISIONS.md`, "`named-stored`"): one row per named account with its count, written by `seal`
in the same transaction as the rows that moved it, and a mark row naming the tier's `applied` when they were stored.
A boot whose tier stands at the mark reads the copy; any write the copy did not follow deletes the mark in its own
transaction, and a tier past the mark (a release that kept no copy wrote it) builds from the rows as before.

The bed: F276's bed, seeded fresh to 451 MB a member (150,000 comment rows), the site's own build of this branch
(`test-faults`) against the same bed on the build without the fix (`cfc6dfb3`'s, kept from the trace). Each trial
resets both followers, waits until each new boot names the leader (git advertisements only, which build no index),
then times each follower's first `write: true` narrow write read of the boot (`/read` with `index: true`, the read the
edge sends for `POST issues/{n}/comments`). The harness waits for the leader because a reset follower knows no leader
until a request wakes the group (F302's leaderless state), and a read before that answers `notLeader` without
building anything; those are not counted.

| First narrow write read of a boot | Site 1 | Site 2 |
| --- | --- | --- |
| Without the fix, 4 boots each | 1,729 to 1,818 ms | 1,616 to 1,890 ms |
| With the fix, 21 boots each | 77 to 128 ms | 73 to 190 ms |
| The same read warm, same boot (either build) | 63 to 292 ms | 60 to 152 ms |
| First read after a whole reload, no copy stored yet (builds and stores) | 1,728 and 1,733 ms | 2,306 and 1,785 ms |

So with the copy a woken follower's first write read is at the warm figure, about 1.9 s under `FOLLOWER_CALL`; the
scan runs once, on the first read after the copy is missing, and stores it [measured, local workerd]. A whole reload
of the scripts resets every member and the copy is then read, as the 21 boots after it show; the first-read rows
above are the build that first stored it.

Not measured in the bed: a write that lands between storing the copy and the next boot through the edge. The bed's
REST writes answered 503 "too large for this edge's tier read" on both builds, because the edge's narrow write read
met followers that knew no leader (`notLeader`) and fell back to a whole-tier read; that is F302's leaderless state,
not this change. 200 rows written through `/bench_seed` between storing and a boot (`graftyard_fold::seed`, which tells
the store of each row as `apply` does, so the copy followed them) left the next boot's read at 106 and 175 ms with
`write: true`; those rows name no author, so they moved no count, and the bed does not show a count moving between
boots. The native test does: `a_boot_reads_the_stored_named_accounts_only_while_they_follow_the_rows` in
`workers/site/src/tier.rs` moves counts across boots, lands a write while the index is not kept and a row restored
without `apply`, and checks each next boot against a scan of its rows.

### (c), the feed ring rebuilt after a boot: measured, not built ($0, 2026-12-05)

The lead's GO for (c), then its narrowing: measure a cold rebuild natively at 1,000, 9,000 and 30,000 log entries with
0 and 500 leases, and rebuild from a fold of current leases plus the log since the floor; stop above 5 s of CPU.

**Cost.** A scratch benchmark (not kept) built a repository fold over in-memory tiers with N live leases, encoded a log
of comment entries (1,800-byte bodies, about BF-62's) as a member stores them, then rebuilt a ring the way (c) would:
decode the last `FEED_RING.0` entries, `Ring::skip` at the window's floor with the current core tier, then
`Ring::feed` each entry with the current tiers. Native is x86-64 release; V8 is the same code built for
`wasm32-wasip1` and run in Node's V8, the engine workerd runs.

| Leases | Log entries | Window fed | Native decode + feed | V8 (wasm) decode + feed |
| --- | --- | --- | --- | --- |
| 0 | 1,000 | 1,000 | 2 ms | 6 ms |
| 0 | 9,000 | 9,000 | 35 ms | 129 ms |
| 0 | 30,000 | 10,000 | 41 ms | 147 ms |
| 500 | 1,000 | 1,000 | 357 ms | 444 ms |
| 500 | 9,000 | 9,000 | 3,245 ms | 3,837 ms |
| 500 | 30,000 | 10,000 | 3,579 ms | 4,249 ms |
| 4,000 (`LEASES_PER_REPO`) | 9,000 | 9,000 | 28,663 ms | not run |

Decoding is cheap (17 ms for 10,000 entries, 22 ms for all 30,000 in V8). The feed is the cost: `Ring::feed` rebuilds
the live-lease set (`LeaseView::live`, every lease row and its `holds` check) once per entry, so a rebuild costs about
0.4 ms per entry at 500 leases and scales with window times leases [measured]. These are in-memory tiers: a member
reads the lease rows through SQLite (`TierSql`, with the read memo in front), which this does not count, and LM-1's
hosted first poll took 15 to 46 s for about 1,070 entries at 500 leases before round 7's scan fix and the memo
(`decisions/DECISIONS.md`, "LM-1 round 7: a member's ring starts at its first poll"). Under 5 s at 500 leases, then,
but in one synchronous turn of about 4 s in V8, which is what put LM-1's isolate-mates into "Requests queued for too
long", and 28.7 s at the per-repository cap.

**Correctness.** A scratch test (not kept) on `lease_gates.rs`'s real members fed one ring live and rebuilt others
from the same log, and compared their events:

| Case | Live ring | Rebuilt with current leases | Rebuilt with the leases at the floor |
| --- | --- | --- | --- |
| Lease acquired before the floor, released in the window | `Released` | missing | `Released` |
| Lease acquired in the window, renewed, released after its first `expires` passed | `Released` at the release | `Expired` one entry early | `Expired` one entry early |
| Acquire, release, renew and expiry all inside the window | all four | the same | the same |

So a fold of current leases does not recover the named gap: a released lease's row is gone from the current tier, and
a `LeaseRelease` names only ids, so the rebuild cannot say what was released, nor its paths, which a poll's filter
reads. The floor's lease set recovers it, but no member holds the core tier as it stood at the floor. A rebuild also
reads each entry's live set from the current tier, so a renewal inside the window is not seen at the entries before
the end, and a lease looks expired at its first `expires`. And a lease acquired before the floor that expires inside
the window leaves no event and no row, so no rebuild from the log can report its `Expired` [read from the code:
`lease::prune` deletes it in `on_entry` with no event].

A rebuilt ring would serve such a cursor with a hold that silently skips those lease events, which the design's ring
rule exists to prevent (it answers 410 rather than skip). Not built; the lead's call is in "Next".

### The stored feed ring: built ($0, 2026-12-05)

The lead's GO for option 1: store each member's ring beside its tiers, from the same `ActivityEvent`s the live ring
computes, in the transaction of the input that fed it (`decisions/DECISIONS.md`, "`feed-ring-stored`").

**What is stored.** `workers/site/src/feedrows.rs`: `feed_ring` (one row per entry the ring holds, its events in the
crate's codec), `feed_live` (the ring's live lease set), `feed_owner` (the owner's `Authz` it judged with) and
`feed_mark` (its first index and `RING_FORMAT`). `Ring::take_rows` returns what changed since the last store;
`Repo::stepped` adds it to the input's statements, so it commits with the entries' tier rows. A boot serves the stored
ring only when its rows run unbroken to the member's applied index (`Ring::restore`).

**Where `Expired` comes from.** Only `Ring::feed`, once per applied entry: no alarm, timer or read emits one, and
`lease::prune` runs in `on_entry`, inside an entry. So every `Expired` reaches the stored rows with the entry that
produced it. One for a holder who lost access depends on the owner's `Authz` the member last read (a poll refreshes it
each minute, outside the log), so two members may report it at different entries; that was already so, and the stored
owner keeps a restored ring judging as the live one would [read from the code].

**Native test.** `crates/git/tests/lease_gates.rs`, `a_cursor_held_across_an_eviction_gets_the_live_rings_events`, on
real members: one ring fed live, one stored after every input and restored from its rows five times, a cursor held
from the ring's start. Byte-equal JSON of `past(cursor, paths)` for no filter and for each case's path:

| Case | Live ring | Ring restored from stored rows |
| --- | --- | --- |
| Lease acquired before the floor, released in the window | `Released` | `Released` |
| Lease acquired in the window, renewed, released after its first `expires` | `Acquired`, `Released` | `Acquired`, `Released` |
| Lease acquired before the floor, expires in the window | `Expired` | `Expired` |

A stored ring one entry behind or past the applied index, or with a hole, is refused; the 7-day window trims the stored
rows with the ring. The test fails with `restore` ignoring the stored live set, and with `take_rows` dropping changed
leases (both mutants run, both fail). `workers/site/src/feedrows.rs`'s test runs the member's own statements in SQLite.

**Rows written** (`bash tests/entryrows/run.sh`, local workerd's `rows_written()`, the member's own statements):

| Case | Rows |
| --- | --- |
| Feed ring: an entry on a full ring (its row, and the trim of the oldest) | 2 |
| Feed ring: an entry that acquires or ends a lease | 3 |
| Feed ring: a restart over a full stored ring (every row deleted, the mark, the owner, 2 leases) | 10,007 |
| Feed ring: an owner read that changed the owner | 2 |
| `named-stored`: an entry on a member that keeps the index (both tiers' marks) | 2 |
| `named-stored`: an entry whose rows start or stop naming an account (`Comment`, `PrOpened`, ...) | 3 |
| `named-stored`: `Assigned`, `Imported` | 4 |

`scripts/cost.py` now prices both (`NAMED_ROWS`, `NAMED_ROWS_KIND`, `FEED_ENTRY_ROWS`, `FEED_LEASE_ROWS`): the base
$9,333 → $9,348 at 2,000 developers (rows written $420 → $435), and the agent layer $3,101 → $3,191, its feed line
$342 → $384 with the stored rings on both followers as an upper bound.

## Run 7 plan (not run; needs the lead's GO)

**What it checks.** BF-62's lines as in the sixth run, from a main that holds branch `idle-restarts`, plus three reads
the sixth run could not make:

1. `metaHalf` (G12's stand-in): `row.mjs after` reads the 100 sampled slimmed rows straight from the child; pass when
   all 100 equal their bytes before the split, none missing or answered twice, within 60 s.
2. The stored ring across an idle eviction (`feed-ring-stored`): after `after`, the load stays off and every voter's
   `/status` is read every 6 min for 30 min with the `before` cursor polled once each time (`?cursor=<before>&wait=0`).
   Pass when every poll answers 200 and a voter shows a new `boot` with its ring's `floor` and `through` unchanged
   (so the boot served the stored ring). A 410 after a new boot fails the fix.
3. The first write after the idle window (`named-stored`): one `POST issues/{n}/comments`; pass at 201 in under 2 s.
   The followers' leaderless spell after a reset is its own finding (F302) and may still send the read to whole tiers;
   the line records it either way.

**Steps.** As the sixth run (`tests/m7/results/m7-wp4-bf62.md`, "Steps (sixth run)"): builds from the merged main,
`init`, sites a then b and c, apps, site day with `GRAFTYARD_SPLIT_KEEP=1` and 32.54 enabled, seed, `seedrows.mjs` to
about 420 MB, `before`, `split` at `RATE=300` with `STOP_LOAD=9`, `after`, the idle window, the write, F310's route
map, then `teardown.py --sweep` with Workers Logs saved first and the read-back.

**Expected cost.** The sixth run spent $3.41 on the prefix meter over 70 minutes, most of it during the 24-minute split
load. The 30-minute idle window adds Durable Object storage and the containers' idle minutes until teardown: about
$0.50 to $1.00 [inference from the sixth run's meter reads between 21:17 and 21:33Z, $0.44 in 16 min with the load
stopped]. **Expected $4 to $5; stop at $10** (`STOP_LOAD=9` stops the load, and the operator tears down at $9 on the
meter whatever the line).

## Run 7 (2026-12-05, graft-m7w7, branch `idle-restarts` at `087d377a`)

**Correction (2026-12-06).** Like the sixth run, this run's split held under load but moved none of the seeded rows:
the seed was the index-4 snapshot, older than every seeded row (`written` 820), so the child held none of them and
the slim emptied none; the members grew from 422 MB to 452 to 456 MB. The half-move clause was never exercised. The
`metaHalf` fail below is that cause, not a lost row ("`metaHalf`: the cause", at the end of this section).

Run by `tests/m7/wp4/run7.sh chain` as an orb service, 18:18:49Z to 19:48:58Z, with the chain's own stop (the prefix
read before each step and every 2 minutes, $9.5) and its teardown trap, both proven first at $0 with stub steps
(a failing step, SIGTERM, a service stop, a read over the stop, an unreadable read, a step past its time, ROW_MAX, and
a SIGKILL then restart). Every step exited 0; no stop tripped. Raw: `tests/m7/raw/bf62r7/`.

| Line | Result | Measured |
|---|---|---|
| Seed | as the sixth run | 140,000 rows, 422 MB per member, digests equal |
| `split` | **pass** on load, **no move** | 16,367 commands in 23.1 min (11.8/s); 0 `SQLITE_FULL`; 0 metadata 503s. 4 merges answered 503 "the git cache: warming" at 18:58:08Z (a merge's git half, not a metadata write); 1,682 merges 409 and 508 PR opens 422, as before |
| `after`: bodies | **pass** | 100 of 100 equal through the parent |
| `after`: feed | **pass** | `before` cursor 200 |
| `after`: deliveries | **pass** | 100 of 100 in order |
| `after`: clusters, LF-17 | **pass** | unchanged; `graftyard/overlap` neutral, verdict `conflict` on the `after-slim` head |
| `after`: `metaHalf` (G12's stand-in) | **fail** | site 0's `repo-meta:196608` answered the `rows.child` read with all 100 keys missing (0 equal, 0 differing, 0 twice) for 63.6 s. The child never held them: its seed was the index-4 snapshot (below) |
| `idle` (stored ring) | **pass** | 6 polls of the `before` cursor over 30 min, all 200, 0 410s. Every voter came back on a new boot at each 6-minute read; site 1, the follower holding the ring, kept floor 826 with through 8,531 → 8,552 across five boots. Sites 0 and 2 held no ring (floor 0, never polled) |
| F302's leaderless spell | recorded | no leader at the reads of minutes 6.2, 12.1, 18.1 and 24.1; site 0 led again at 30.1 after the reads woke the group |
| `write` (first write after 5 min idle) | **fail** at the 2 s line | 201 in 5,364 ms; site 0 led after it, 738 ms later |
| F310's route map | as the sixth run | 10 routes, 30 of 30 2xx, 0 of 3 whole-tier reads on each |

**Teardown.** Workers Logs saved first (235,333 events over four scripts; 88 minute windows at the query's 2,000 cap,
2 failed), `teardown.py --sweep` (6 shards, all 200, none left), then 3 consumers, 7 scripts, 3 container
applications, 3 buckets (44 objects), 3 queues, 5 secrets and the image deleted. Read-back at 19:48:56Z: no scripts,
containers, buckets, queues, secrets or Durable Object namespaces under `graft-m7w7-`.

**Cost.** $3.35 on the prefix meter at the last read before teardown (19:47:22Z), against the $4 to $5 expected.

**What is left.** `metaHalf`: why the child answers no sampled row ($0, in a bed). The first write: 5.4 s after five
idle minutes against the 2 s line; the `named-stored` index answers a woken follower in 73 to 190 ms in the bed, so the
rest is the group's election or the edge's read while leaderless (F302), not yet split by a trace.

### `metaHalf`: the cause ($0, 2026-12-06)

The split's `MetaSeed` named `snapshot/repo:196608/metadata/00000000000000000000-00000000000000000004-…` in both runs
[measured: each run's first split `step` line, `state.seed`, in `tests/m7/raw/bf62r6/bf62.jsonl` and
`tests/m7/raw/bf62r7/bf62.jsonl`]. That is the tier's first snapshot, due as soon as `applied` passed 0. `plan` took
the newest committed metadata snapshot, as DESIGN said. `seedrows.mjs` writes its rows outside the log, stamped
`written` 839 and 820, so no log bytes accrued and no later snapshot came due; `row.mjs split`'s forced snapshot had
not committed when the alarm, 2 s after the `force`, chose the seed. The child restored a tier with no seeded rows.
`slim` empties only rows written at or before the seed (4), so it emptied none, and every text stayed on the parent:
bodies read 100 of 100 equal through the parent, the child answered 100 of 100 missing, and the members grew instead
of shrinking. Nothing was lost.

The rule was wrong for any tier whose newest snapshot is old, not only for a bench seed: hosted, a snapshot can be up
to a day old, and the slim then frees only what it covers. Fixed on `idle-restarts` (`decisions/DECISIONS.md`,
"`seed-after-split`"): a seed must be a snapshot at or after `MetaSplit`; until one commits the writer snapshots at
once and the leader waits, logging `split seed waits: ...` every 10 alarm passes, never falling back.
`crates/git/tests/split.rs` `a_seed_covers_every_row_written_before_the_split` and
`a_seed_that_waits_logs_and_keeps_waiting` fail on the old `plan`;
`a_committed_seed_older_than_its_split_still_verifies_and_replays` shows the two committed old seeds still verify
and replay. Plant 462, 3 of 3.

### The first write's 5.4 s, split ($0, 2026-12-06, from run 7's Workers Logs)

Every member call of the write carries the edge request's trace id (`dd55c17a…`), so its timeline reads straight
from the saved logs (`~/.cache/m7w7/logs`, not committed: 235,333 events). Times are 19:43 UTC, in seconds.

| Span | From | To | ms | What |
| --- | --- | --- | --- | --- |
| Edge request | 39.288 | 44.391 | 5,103 | `POST issues/4/comments`, 201; the driver saw 5,364 with the client's round trip |
| Gate and boot | 39.288 | 39.70 | ~410 | the edge's `tokens`, `names` and `release` rows from the registry; each member instance starts (all three were evicted: the first lines of each site's isolate) |
| No leader | 39.70 | 43.76 | ~4,060 | the edge's spread reads, `member/read` on each site, 18 in all (site a 11, b 3, c 4); the longest are site a's two of 2,042 and 2,053 ms (FOLLOWER_CALL is 2,000 ms) and site b's of 3,140 ms. Meanwhile `member/raft` calls between the members run 0.7 to 3.1 s each from 40.09: the group re-forming in term 2 with no election (term 2 before and after, site 0 leading after, `row.mjs write`'s `voters`) |
| The commit | 43.760 | 44.070 | 310 | `member/commit` on site a, the leader once again |
| Reply | 44.07 | 44.39 | ~320 | the reply's rows and render |

So about 80% of the write (4.1 of 5.1 s) is the edge reading while the group has no leader, not the commit and not an
election: no new term was started. The reads' answers are not in the logs (a REST reply on a test edge did not carry
`x-graft-spread`), so which of the 18 answered `notLeader` and which timed out at FOLLOWER_CALL is an inference from
their walls [inference: two of 2,042 and 2,053 ms are FOLLOWER_CALL timeouts; sub-second ones are `notLeader`]. It
matches the bed's separate finding in F302: a woken group's followers name no leader for 1 to 9 s while the leader
keeps its term. Not fixed here (F302 stays not ordered). To make the next run name each try, a test edge's REST
replies now carry `x-graft-spread` as a push's do, and `row.mjs write` records it with `server-timing`.

## Run 8 plan (run on 2026-12-06 under the lead's GO; results in "Run 8")

**What it checks.** The one clause runs 6 and 7 never exercised: the split moving the seeded text, now that the seed
must cover it (`seed-after-split`). Plus the lines run 7 failed or could not split, on the same harness
(`tests/m7/wp4/run7.sh` with `P=graft-m7w8`, from `idle-restarts` merged to a main that holds it):

1. **The move.** In `split`, each step line's `state.seed[0]` is at or after `MetaSplit`'s index (not 4), and
   `split seed waits` appears in no member's `/stats` alarms past 10 minutes. After the slim, each member's `dbBytes`
   is below its `before` size (run 7: 422 → 455 MB). B0-30's smoke of the same seed, whose split covered its rows, went from 421 MB to
   9.5 to 10.2 MB (`tests/am1/results/b030-split.md`, the 421 MB smoke); pass at under half the `before` size, since
   this row's load writes beside the slim.
2. **`metaHalf`.** All 100 sampled rows read from the child equal their `before` bytes, none missing or twice, within
   60 s (run 7: 100 missing).
3. **The load lines, under a split that moves.** 0 `SQLITE_FULL`, 0 metadata 503s, deliveries 100 of 100 in order, the
   `before` cursor 200, while the child restores about 420 MB, which run 7 never made it do.
4. **Idle and the first write, as run 7,** with the stricter `idle` pass (every ring holder back on a new boot with its
   ring) and `write` recording `x-graft-spread`, so the leaderless reads name their answers.

**Changes from run 7.** `P=graft-m7w8`, a fresh prefix. Nothing else in the steps; the chain now stops its own orb
service when it ends, so the supervisor does not restart it.

**Expected cost.** Run 7 spent $3.35. The forced seed snapshot of about 420 MB and three child members restoring it
(about 4 to 5 minutes each, at the 256 MB in 160 s of `tests/am1/results/b030-split.md`, "MetaSeed, child restore")
add Durable Object rows written and R2 reads, about $0.50 to $1.50 [inference]. **Expected $4 to $5.50; the chain
stops at $9.5, the row at $10.**

## Run 8 (2026-12-06, graft-m7w8, main `1c72d519` with run 8's harness)

Run by `tests/m7/wp4/run7.sh chain` as an orb service, 04:51:41Z to 06:37:44Z, under the lead's GO (STOP 9.5, row
$10, expected $4 to $5.50). Every step exited 0, no stop tripped, and the chain stopped its own service. The working
tree was the harness commit before its rebase onto `1c72d519`, so `prep` tagged the image `graft-m7w8-gitshard:f7bd1326`.
That commit differs from the rebased harness `cba9de8f` only in DESIGN.md text, which no build input reads. Raw:
`tests/m7/raw/bf62r8/`.

**The harness's load bug.** The seed gate added for this run declared `let seed` in `row.mjs`'s `split` block, which
hid `lib.mjs`'s `seed`. So `seed.issues` was undefined, and the load's comments on seeded issues (70% of the mix) went
to `POST /issues/NaN/comments` and got 404: 16,272 of them. The edge's Workers Logs show those NaN URLs [measured,
05:30:00 to 05:30:20Z, 137 of 137 comment POSTs]. Comments posted directly to seeded issues 5, 6, 50, 100, 150 and 199
during the load all got 201, so the split did not cause them. The rest of the mix ran as written. Below, the NaN 404s
are left out of every count, error and pass. Fixed after the row: the local is `gate`, and
`tests/m7/wp4/shadow.test.mjs`, which `run7.sh prep` now runs before any spend, fails when a driver declares a local
with the same name as one it imports. It fails on `cba9de8f` (naming `row.mjs: seed`) and passes on the fix.

| Line | Result | Measured |
|---|---|---|
| The seed | **pass** | `seedGate`: the seed `snapshot/…-00000000000000000864-…` at index 864, above every member's applied index read before `splitAt` (862), 65 s after `force`. Runs 6 and 7 seeded at index 4 |
| 1. The move | **pass** | each member's SQLite after the slim against its `before` size: 422.4 → 68.7, 422.4 → 66.0, 422.4 → 65.9 MB, all under half. The slim ran 34.3 min to `done` at table 5. B0-30's smoke left 9.5 to 10.2 MB; this row's load wrote about 7,000 commands' rows beside the slim, which no slim empties |
| 2. `metaHalf` (G12's stand-in) | **pass** | the child `repo-meta:196608` on site 0 answered all 100 sampled rows equal to their `before` bytes, none missing, differing or twice, in 1,090 ms (run 7: 100 missing) |
| 3. The load, under a split that moves | **partial** | see below |
| `after`: bodies, feed, deliveries, clusters, LF-17 | **pass** | 100 of 100 bodies equal through the parent; the `before` cursor 200; 100 of 100 deliveries in order; clusters unchanged; `graftyard/overlap` neutral and verdict `conflict` on the `after-slim` head |
| 4a. `idle` (the stricter pass) | **fail**, ring kept | 6 polls of the `before` cursor over 30 min: 4 got 200 and none got 410. Site 1, the only ring holder, came back on a new boot with its ring (floor 861, through 8,444 → 8,447). The minute-12 poll got 429 "Too many activity polls", and the minute-24 poll failed in the orb's own fetch, never reaching the edge (below) |
| F302's leaderless spell | recorded | no leader at the reads of minutes 6.1, 18.2, 24.1 and 30.1; site 1 led at term 3 at minute 12.1 |
| 4b. `write` (first write after 5 min idle) | **fail** at the 2 s line | 201 in 5,096 ms (run 7: 5,364). `x-graft-spread` names the wait: the `repo:196608` read took 3,329 ms, all three members answered `nl` (no leader; 210, 653 and 453 ms), then the edge waited 2,013 ms for a leader. Site 0 led at term 4 after it |
| F310's route map | as runs 6 and 7 | 10 routes, 30 of 30 2xx, 0 of 3 whole-tier reads on each |

**The load line (partial).** The load ran 34.6 min, from the seed gate to the slim's end. Leaving out the 16,272 NaN
404s and the 2 comment calls that failed in the orb, it ran 6,960 load commands (3.4/s): 100 issue opens each with
a comment, 4,540 branch commands (a ref, a git data commit, a PR open and, for half of them, a merge: 3,479 PRs opened
and 2,594 merges) and 2,320 releases. Run 7 ran 16,367 in 23.1 min (11.8/s), 11,477 of them comments on seeded
issues. So the row reached about 28% of run 7's command rate and none of its seeded-issue comments. At that
rate: 0 `SQLITE_FULL` on every member, 0 metadata 503s, and 100 of 100 deliveries in order. 118 merges got 503 "the
git cache: 503 {"warming":true}", all from 05:36:40 to 05:38:25Z, each after 15.3 to 16.1 s [measured, the edge's
Workers Logs]. That is the merge's git half on the leader site's git cache while the shards rewarmed (each site logged
`shard warm` and `catchup?warm=1` at 05:36:34Z), not a metadata write; run 7 had 4 of the same. As before, 2,013
merges got 409 and 1,061 PR opens got 422.

**The idle 429.** The edge logged the minute-12 poll at 06:08:25Z, 429 after 4,147 ms. The group had just elected
(term 2 to term 3, site 1 the new leader): sites 1 and 2's `/raft` and `/feed` calls in that window took about 3.1 s
and 0.7 to 1.3 s. The edge answers a poll 429 when no member holds it within its deadline and the cached members are
stale (`workers/edge/src/agents.rs`, the leader's ring-miss arm). So this 429 is "no member answered in time during an
election", not the poll limit [inference from the walls; no line names which arm answered]. The minute-24 poll's
"fetch failed" has no edge event at all; it failed in the orb.

**Teardown.** Workers Logs saved first (site a 102,034 events, site b 84,524, site c 83,452, edge 51,830; 118 minute
windows at the query's 2,000 cap, 0 failed). Then the scripts, 3 container applications, 3 buckets (56 objects; two
aborted uploads), 3 queues, 5 secrets and the image were deleted. Read-back at 06:37:43Z: no scripts, containers,
buckets, queues, secrets or Durable Object namespaces under `graft-m7w8-`.

**Cost.** $5.79 on the prefix meter at the last read before teardown (06:35:59Z), against the $4 to $5.50 expected.
Durable Object rows were $5.07 of it. The split step cost $4.77 on the meter (run 7: $3.10 for the same step): the
seed snapshot, three child restores and the slim's deletes on top of the load, $1.83 of it in the first 4 minutes.

**What is left.** The load line under a split that moves, at the full mix (the proposal below, the lead's decision).
The first write: 5.1 s, all of it the woken group naming no leader (F302, not ordered). The idle line's two failed
polls: one during an election, one in the orb.

### Run 8b proposal (run on 2026-12-06 under the lead's GO; results in "Run 8b")

**What it checks.** Only the load line under a split that moves, at run 7's full mix (70% comments on seeded issues)
with the fixed harness. The window that matters is from `MetaSeed` to `MetaDropped`: the child's three members restoring
the 420 MB seed while the parent takes the load. In run 8 that window was about 2 min (the step lines at 0.1 and
2.2 min: `dropped` true by 2.2 min). The slim after it ran 32 more minutes, under run 8's partial load at 3.4/s.

**How.** The same chain on a fresh `graft-m7w9`, with `row.mjs split` stopping the load at `MetaDropped` plus
5 minutes (a new `LOAD_UNTIL=dropped`, about 10 lines), then reading the load line's checks at once: `SQLITE_FULL` on
each member, the 503s by kind, the 100 delivery pairs and the `before` cursor. Then `down`, without waiting for the
slim. The move, `metaHalf`, `idle` and `write` are skipped: they do not depend on the mix, and run 8 measured them.

**Expected cost.** Run 8 spent $0.62 before the split and $1.83 in the split's first 4 minutes (the seed snapshot and
the child restores, which this row repeats), then about $0.09 a minute under load to the slim's end. Here about 7
minutes of load at the full mix (3.5 times run 8's rate), then teardown: about $3 to $4 [inference from run 8's meter].
**Expected $3 to $4; the chain stops at $9.5, the row at $10.**

## Run 8b (2026-12-06, graft-m7w9, main `8ee62ddf` with `cdb5c332`)

Run by `tests/m7/wp4/run7.sh chain` as an orb service, 07:06:57Z to 07:43:32Z, under the lead's GO (STOP 9.5, row
$10, expected $3 to $4). The steps ran prep to `before`, then `split` with `LOAD_UNTIL=dropped` (the load stops 5
minutes after `MetaDropped`), then `after` with `LOAD_ONLY=1` (the load line's checks only), then `down`. There was no
idle and no write. Every step exited 0, no stop tripped, and the chain stopped its own service. Image
`graft-m7w9-gitshard:cdb5c332`. Raw: `tests/m7/raw/bf62r8b/`.

**The split under the full mix.** The seed gate passed: the seed at index 829, above every member's applied index
before `splitAt` (827), 60 s after `force`. The child's three members restored the 422 MB seed and the parent
recorded `MetaDropped` 1.3 minutes into the load. The load ran on for 5 more minutes. At `after` the members stood at
339 MB (from 422 MB), with the slim still running; the move itself was scored in run 8.

| Line | Result | Measured |
|---|---|---|
| Load rate | **pass** | 7,134 commands in 6.5 min, 18.2/s, against run 7's 16,367 in 23.1 min (11.8/s). Comments on seeded issues: 5,104 answered 201, none 404 (run 8: 16,272 to issue `NaN`) |
| `SQLITE_FULL` | **pass** | 0 on every member, at every step line and at `after` |
| Metadata 503s | **pass** | 0 503s of any kind. No merge answered "warming" either: no git cache 503 window this run (run 8: 118 from 05:36:40 to 05:38:25Z) |
| Deliveries | **pass** | 100 of 100 issue-then-comment pairs in order |
| `after`: bodies, feed, clusters | **pass** | 100 of 100 bodies equal through the parent; the `before` cursor 200; clusters unchanged |

The other answers are the mix's own, as in every run: 619 merges 409 ("Base branch was modified") and 331 PR opens 422
("Validation Failed"). 5 commands (4 releases, 1 merge) got status 0, a fetch that failed in the orb. The edge's
Workers Logs for the load's minutes hold no 5xx and no request whose outcome was other than `ok`.

**Teardown.** Workers Logs saved first (site a 30,699 events, site b 21,570, site c 21,406, edge 14,220; 33 minute
windows at the query's 2,000 cap, 0 failed). Then every resource under the prefix was deleted, and the image. Read-back
at 07:43:30Z: no scripts, containers, buckets, queues, secrets or Durable Object namespaces under `graft-m7w9-`.

**Cost.** $1.31 on the prefix meter at the last read before teardown (07:42:01Z), against the $3 to $4 expected. The
meter lags by minutes, so the row's last minutes may not all be in it [inference]. Run 8's $1.83 in its split's first
4 minutes, on which the estimate rested, was mostly the slim's deletes over the whole 422 MB, which here stopped
minutes into the slim.

**BF-62 by line, runs 8 and 8b together.** The move and `metaHalf` pass (run 8). The load line under a split that
moves passes (run 8b). Idle and the first write fail on F302 (run 8), which the lead ruled no further row changes;
F302's fix design follows.

## F302's fix design (plan for the lead, not built; $0, 2026-12-06)

**The state.** An idle group's members are all evicted. Each new boot builds its member with `leader: None`
(`Member::build`), so a woken follower answers every read-index read `notLeader` naming none. The last leader keeps
`led_term` and resumes it on its first write or read-index read in one round, with no election (F173,
`one_request_elects_an_idle_group_whose_leader_restarted`). That test restarts only the leader, though; F302 is all
three.

**What run 8 measured.**
- **The first write (201 in 5,096 ms).** `x-graft-spread` reads `3329 repo:196608 F1:210:nl F2:653:nl F0:453:nl
  leader:2013`. The edge's spread pass asked all three members in turn and each answered `nl` (1,316 ms). Then the
  `Spread::Leader` call took 2,013 ms. After it, site 0 led at term 4, while site 1 had led at term 3, so this write
  elected a new term instead of resuming site 1's. `resolve;dur=825, auth;dur=1020` also show a cold edge isolate
  with no cached leader.
- **The idle 429 (minute 12, 06:08:25Z, 4,147 ms).** The group had elected at term 3 (site 1). Sites 0 and 2 held
  empty rings (floor 0), so the `before` cursor was below their floor and each answered a ring miss (`member/feed` 67
  and 1,082 ms). Site 1, now leading, answered `notServing`. Every other answer was a miss, so the edge asked the
  leader with `ring_miss` (site 1's second `member/feed`, 1,250 ms), and the reply was not `hold`. The leader arm in
  `workers/edge/src/agents.rs` answers everything but `hold`, `tooMany` and `gone` with 429. Which `admit` site 1 sent
  is not logged [inference: `lagging`, because a just-elected leader's ring has not been fed its own `Noop`, or
  `notServing`].

**Fix 1: stop spreading while the group names no leader (the edge, `graftyard_lookup`).**
- **Change.** In a read-index spread pass, a `notLeader` that names no leader and carries a term at or above the
  isolate's known term ends the pass at once with `Spread::Leader`, instead of asking the next member.
- **Why that is safe.** Every member of a group that names no leader answers the same way until an election or a
  resume. The other members' answers add nothing and cost up to FOLLOWER_CALL each.
- **What stays.** A miss, `overloaded` or `leaderUnanswered` keeps today's rules (F165, F173). A `notLeader` that
  names a leader keeps today's path.
- **Saves.** About 1.1 s of the first write's 1.3 s spread.
- **Proof at $0.** A `spread_verdict` / `spread_pass` unit test where the first answer is `nl` with no leader, and
  the verdict is `Leader` after one try.

**Fix 2: an idle group's first write resumes `led_term` instead of electing (the member and the edge).**
- **Withdrawn (the lead, 2026-12-06).** The cause below was wrong: run 8's write resumed `led_term` and elected
  nothing ("Run 8's first write, read again", below). Not built. `commit_hedged`'s `leaderless()` path stays a note.
- **The cause [inference].** Run 8's write went to a new term because the edge had no cached leader and every
  follower named none. So `call_opt`'s leaderless walk reported `suspect` to a voter whose promise had lapsed, and
  that voter campaigned. The member that held `led_term` (site 1) was never asked first.
- **Change.** A woken follower's `NotLeader` names its `promised_to`, persisted in its row, as a new `hint` field.
  `leader` stays None, so nothing treats the hint as a known leader. The edge's lookup asks the hinted member first,
  before any `suspect`. If that member holds `led_term` at the hint's term, it resumes in one round (F173) and no
  term starts.
- **Wire.** The field is optional: an old edge ignores it, and a new edge without it walks as today. The site half
  ships only through a site day.
- **Saves.** The election, about 2 s in run 8 (`leader:2013`). It leaves the resume round (310 ms in run 7's split).
- **Proof at $0.** A `crates/raft/tests/leadership.rs` case where all three members restart after ELECTION_AFTER x 3
  and one write goes through the hinted member: same term, a leader within one round, and no `suspect`. Then the edge
  half in `tests/f276bed` with all three members evicted. The bed reproduces the woken group's leaderless window
  (F302's bed finding).

**Fix 3: no 429 for a poll just after an election (the edge's feed route and the member's ring).**
- **Change.**
  1. On the ring-miss fallback, the leader arm treats `lagging` as "ask again once after one round" (`FEED_BATCH`,
     at most the poll's deadline), not as 429.
  2. A leader feeds its ring with the entries it applies, as followers do, so its first poll after an election
     stands at its own `Noop`.
- **What stays.** A `notServing` from the leader on that arm stays 429, because the group has no ring holder then.
- **Proof at $0.** Native `feed::route` and member-feed tests: a leader just elected, holding a ring stored at the
  previous term's last entry, answers `hold` for a ring-miss poll once its `Noop` applies.
- **First step.** Log `admit` on the edge's ring-miss arm on test installs, so the next hosted row names which
  answer it was.

**What none of the three change.**
- No GHES 3.22 response body or status for a client that does not opt in: only latency and fewer 503s and 429s.
- No `decide` refusal, no format version, no new failure domain.
- Fix 2's `NotLeader.hint` is a member-to-edge field, not a log entry. I'll ask you before taking a format version if
  the review finds one is needed.

**Expected effect [inference].** The first write after idle drops from 5.1 s to about 0.6 to 1.0 s: one `nl` try,
the hinted member's resume round, and the commit. That is under the 2 s line only if Fix 2's resume holds hosted.
The idle 429 goes away for a poll that arrives within one round of an election.

**Order.** Fix 1 first: edge only, smallest, measurable on the next row's `x-graft-spread`. Then Fix 3's logging and
fix. Then Fix 2, whose site half needs a site day. Each comes with its native test, a plant, and edgeboot.

## Run 8's first write, read again ($0, 2026-12-06)

The plan's fix 2 rested on an inference: that run 8's first write started a new term. Run 8's saved Workers Logs
(`~/.cache/m7w8/logs`, not committed) say otherwise. Times are 06:31 UTC, in seconds; a handler's start is its
`timestamp` less `wallTimeMs`.

| When | Where | What |
| --- | --- | --- |
| 35.33 to 36.55 | site c `repo:196608#1#f2` | the spread's `/read`, `nl` (each woken member's first input) |
| 35.78 to 36.23 | site a `#1#f0` | the spread's `/read`, `nl` |
| 36.28 to 36.45 | site a | the leader walk's first ask, `nl` (177 ms) |
| 36.67 to 38.60 | site b `#2#f1` | the leader walk's second ask: site b held `led_term` 3 and resumed it on this read (1,930 ms) |
| 36.69, 36.72 | sites a, c | the resume's appends arrive; their handlers' walls (2,051 and 2,052 ms) end at the leader's next round, 38.74 and 38.78 |
| 38.58 to 38.85 | site b | the edge's `/commit` |
| 39.44 | site b | `TransferStarted { to: SiteId(0), why: Home }`: term 4 is this home transfer, after the commit |

No `/suspect` or `/campaign` reached any of the three members from 06:30 to 06:33 [measured]. So nothing elected,
and fix 2 would have saved only site a's 177 ms `nl`.

**A `/raft` wall is not the answer's time.** A member's ticker runs ACTIVE_FOR_MS (3 s) after its last input, and the
invocation's wall counts it, as `tests/m6/results/m6-wp2.md` found for `/read`. Of the 2,283 member `/raft` invocations
of 1.4 s or more on the three sites in run 8, 2,161 ran 3.0 s or more with no other input to their member inside them,
and 94 of the other 122 ended within 15 ms of their member's next input [measured]. So the followers' 2 s walls above
say only when the leader's next round arrived; what the leader waited on for 1.9 s is not in the logs [unverified].

### The woken followers' 2 s, traced in the bed

F276's bed (`tests/f276bed`, three site scripts and an edge in local workerd) on main `4dc57a08`'s site and edge
builds (test-faults), with `repo:65536` at 451 MB a member from the idle bed's state. Each trial resets all three
members, waits 3 to 30 s, sends `POST issues/4/comments` through the edge, then a second at once, and reads each
member's `/trace` from the first write on. A cold trial restarts workerd instead. Both writes answer 503 "too large
for this edge's tier read" in the bed, after the resume and the narrow read (F302's bed finding of 2026-12-05 in
`decisions/OPEN-QUESTIONS.md`).

| Trial | Write 1 | Write 2 | Leader's resume appends answered (`AppendEnded`) | Follower `/raft` handlers | Output-gate wait (`RaftCall` `gate_ms`) | Storage syncs |
| --- | --- | --- | --- | --- | --- | --- |
| reset, 3 s gap (×3) | 1,109 to 2,482 ms | 378 to 942 ms | 190 to 240 ms (two trials traced) | 1 to 64 ms | 0 | 13 to 143 ms |
| reset, 10 s gap | 1,912 ms | 929 ms | | 24 to 87 ms | 0 | 21 to 128 ms |
| reset, 30 s gap (×2) | 1,592 to 4,419 ms | 527 to 617 ms | | 20 to 152 ms | 0 | 14 to 173 ms |
| workerd restarted | 2,807 ms | 739 ms | | 2 to 87 ms | 0 | 14 to 124 ms |

So in the bed a woken group's resume round is about 250 ms, with no output-gate or storage cost near 2 s, and the
second write is two to five times faster than the first [measured]. Write 1's extra is the spread's `nl` reads, the
`Elect` probe that resumes the leader, and a second pass. The 1.9 s hosted is therefore in what the bed does not
have: the network between sites, or a woken object's first storage or stub calls on Cloudflare [inference]. A bed
cannot split it further.

**For run 9.** `row.mjs write` now reads each voter's `/trace` right after the write and records `split`: the leader's
`AppendIssued` and `AppendEnded` per peer, every `Sync` and `Confirm`, and each `/raft` handler's own time (raw rows in
`write-trace.json`). The idle reads and the write record each voter's `ledTerm` (the lead's ruling 3), so a minute-12
election shows whether the old leader still held its term.

## Run 9 (2026-12-06, graft-m7w10, main `1f999c95`)

Run by `tests/m7/wp4/run7.sh chain` as an orb service, 11:30:27Z to 12:25:20Z, under the lead's GO: the steps were
prep through `before`, then `idle`, `write`, `f310` and `down`, with no split or load. STOP was 2, and the lead's limit
was to stop and report past $2. Every step exited 0, no stop tripped, and the chain stopped its own service. The prefix
is graft-m7w10 because graft-m7w9 was run 8b's. Raw: `tests/m7/raw/bf62r9/`. `write-trace.json` holds each voter's
`/trace` rows from just after the write.

| Line | Result | Measured |
|---|---|---|
| `before` | **pass** | 100 bodies; the `before` cursor 200. `repo:196608` held about 422 MB on each member |
| `idle` | **pass** | 6 polls of the `before` cursor over 30 min: 6 got 200, with none 410 or 429. Site 1, the ring holder, came back at minute 6.1 on a new boot with its ring (floor 839) |
| `ledTerm` at each idle read | term 2 throughout | site 0 held `ledTerm` 2 at all six reads and led at minutes 0 and 30.1. No member led at 6.1, 12.1, 18.1 or 24.1. Sites 1 and 2 had `ledTerm` null |
| The minute-12 election (run 8) | **did not recur** | term 2 from the first read to after the write; no member campaigned |
| `write` (first write after 5 min idle) | **fail** at the 2 s line | 201 in 4,090 ms (run 8: 5,096; run 7: 5,364). Site 0 led at term 2 after it (`leaderWaitMs` 829) |
| F310's route map | as runs 6 to 8 | 10 routes, 30 of 30 2xx, 0 of 3 whole-tier reads on each |
| Spend | $0.33 | the prefix's last read before teardown (account $0.56). The reads moved between $0.09 and $0.52 over the last 15 minutes as the analytics caught up; the highest was $0.52 |
| Teardown | clean | the read-back of graft-m7w10 listed no scripts, containers, buckets, queues, secrets or Durable Object namespaces; the image `graft-m7w10-gitshard:1f999c95` was deleted |

### Where the first write's 4.1 s went

The edge's `server-timing` for the write is `auth` 1,669, `resolve` 2,040 (the two run in parallel), `authz` 262,
`tier` 1,307, and a total of 3,817 ms. `x-graft-spread` breaks `tier` down as `1307 repo:196608 F2:681:nl leader:626`.
Site 2's woken follower answered `nl` in 681 ms, and then the leader read took 626 ms. Run 8's `tier` was 3,329 ms:
three `nl` answers and a 2,013 ms wait for a leader.

The `split` from each voter's trace, with times from site 0's first row:

| | Site 0 (leader, `ledTerm` 2) | Site 1 | Site 2 |
|---|---|---|---|
| Resume round (entry 862) issued | +32 ms to both peers, 0 ms queued | | |
| Its answer (`AppendEnded`) | 233 ms (site 1), 283 ms (site 2) | | |
| Every `AppendEnded` (9) | site 1: 105 to 233 ms; site 2: 278 to 338 ms | | |
| `/raft` handler (`CallLeft`) | | 0 ms (×7) | 0 to 1 ms (×6) |
| Storage syncs = confirms | 13 to 50 ms (11) | 9 to 32 ms (8) | 41 to 94 ms (6) |
| Applied | 862 to 866 | 862 to 866 | 862 to 865 |

So the hosted resume costs what the bed's does: the leader's first round was answered in 233 ms at site 1 and 283 ms
at site 2. The followers handled each append in 0 to 1 ms and synced in 9 to 94 ms, so the time is in the call
between sites. Site 0's placement probes read 75 to 92 ms to site 1 and 161 to 217 ms to site 2, and later rounds were
answered in 105 to 148 ms and 278 to 338 ms [measured]. Run 8's 1.9 s resume did not recur. This run's `write-trace.json` cannot say whether run 8's came from an
election wait or a slow first wake, since run 8 had no trace [unverified].

About 2.0 s of the 4.1 s is now `auth` and `resolve`, before the repository group is read. Over that time the
Workers Logs show `/read` calls on woken small groups on site a: `names:580` and `tokens:613` from +505 and +546 ms,
and `names:277` from +998 ms (681 ms wall), plus `/raft` rounds on their followers on sites b and c. The calls carry
the write's trace id. A member's wall includes the ticker's ACTIVE_FOR_MS, as "Run 8's first write, read again"
found. `names:580` and `tokens:613` show 2,023 and 2,025 ms walls, against an `auth` of 1,669 ms. So the walls do
not split `auth` or `resolve`, and `x-graft-spread` does not carry those reads [unverified]. Run 8's `auth` and
`resolve` were 1,020 and 825 ms.

**Recommendation.** Do not fix the repository group's resume: it costs about 0.3 s hosted. The next step is to
measure, at $0: give the edge's `auth` and `resolve` lookups the same `x-graft-spread` entries `authz` and `tier`
carry. Then a run names which woken group and which answer hold the 2 s. After that measurement, two fixes are open:

1. The spread-to-leader overlap. It is now measured at 681 ms, the woken follower's `nl` in this write.
2. Waking the identity and name groups with the repository group.

The overlap alone leaves the write near 3.4 s, so it does not meet the 2 s line by itself [inference from the stage
times].

## The edge's `auth` and `resolve` after idle, split ($0, 2026-12-06)

Run 9's first write spent about 2.0 s in `auth` (1,669 ms) and `resolve` (2,040 ms), which run in parallel before the
repository read. The lead's GO of 2026-12-06 asked for two things. The first was `x-graft-spread` entries for those
reads. The second was a bed measurement of a woken `Tokens` or `Names` group's first `/read`, to show whether its
cost is member code or hosted only.

**The header.** A test edge's `x-graft-spread` now names every system leader read (`system_read`, through
`graftyard_lookup::call_opt_traced`), in the form `<ms> <chain> <tries> call:<end>`. Each try is the spread's
`try_line`: `F0:612:ok` means site 0's member answered with a value in 612 ms, and `nl` means it answered
`notLeader`. `end` is `ok`, `none` (no group) or `err`. This covers `authenticate`'s `Tokens` and account reads,
`resolve`'s login, `Placement` and repository reads, and `rate`'s reads. A product edge records nothing:
`Timing::spread_trace` is `None` without `test-faults`, and no response changes. Native test:
`a_traced_leader_read_names_each_post_and_its_answer` in `crates/lookup`.

**The bed.** The bed is the idle bed (`tests/idlebed`, F276's three site scripts and one edge in local workerd), on
this branch's site and edge builds, with `repo:65536` at about 422 MB a member. The trial is
`tests/idlebed/sysgroups.mjs`: it resets every member of `tokens:2050`, `names:174` (the owner's account) and
`names:438` (the login), waits, then sends `POST issues/4/comments` through the edge twice. Every write answers 503
"too large for this edge's tier read" after the repository read, as F302's bed finding of 2026-12-05 says. The stages
before it are the product's. Raw: `tests/m7/raw/idlesys/`.

| Trial | Write 1 total | `auth` | `resolve` | System leader reads in `x-graft-spread` | Write 2 `auth` / `resolve` |
| --- | --- | --- | --- | --- | --- |
| warm groups, 2 s gap (×3) | 729 to 1,938 ms | 45 to 618 | 47 to 707 | 43 to 636 ms each, all `ok` at the first member | |
| groups reset, 3 s gap (×3) | 1,351 to 2,404 ms | 539 to 1,055 | 553 to 1,214 | first wave 538 to 1,055 ms, then `names:24` 114 to 567 ms | 52 to 123 / 54 to 126 |
| groups reset, 10 s gap | 3,362 ms | 1,420 | 1,467 | first wave 1,418 to 1,420, `names:24` 783 | |
| groups reset, 30 s gap | 4,227 ms | 1,607 | 1,799 | first wave 1,606 to 1,608, `names:24` 811 | |
| workerd restarted (×2) | 4,068 and 5,952 ms | 1,600 and 4,503 | 1,550 and 4,460 | first wave 832 to 4,098 ms | 76 to 123 / 77 to 126 |

Every system read went to site 0's member first and was answered there (`F0:…:ok`). No read walked and none answered
`nl`, so leader lookup is not the cost. The cost is what the leader does before it answers.

A woken leader's own trace, from plain `/read` calls straight to `tokens:2050`'s site-0 member, after a reset with
followers also reset (3 trials):
- The first read took 270 to 501 ms and the second 56 to 114 ms. With nothing reset the reads took 49 to 69 ms.
- The first read's time is one read round. The woken leader issued an append to each follower at once (0 to 1 ms
  queued), and they were answered (`AppendEnded`) in 155 to 341 ms.
- Each follower's handler took 0 to 1 ms after its body arrived. The body arrived 67 to 200 ms after the leader issued
  it, which is the woken follower object starting in workerd. Syncs took 13 to 108 ms.
- A leader that is not reset but has sat idle pays the same round once its lease lapses. Reads after 8, 12, 20 and
  12 s idle took 419, 63, 285 and 274 ms, against 47 to 59 ms after 2 and 5 s (`LEASE` is 9 s) [measured].

So in the bed, member code costs little: 0 to 1 ms in handlers and 13 to 108 ms in syncs. The time is one quorum
round per woken group, the followers' object start, and this one workerd's four reads on one site-0 isolate at once
(the 10 and 30 s gaps), which hosted sites do not share [inference]. Hosted, one round to the nearer follower took
233 ms in run 9's repository resume.

**Run 9's `auth`, read with this.** Run 9's Workers Logs for the write (trace `049c734f…`) give this order:
- From +117 to +380 ms: `registry/row`, `registry/release_copy` and `member/view` calls only. That is
  `system_record`'s cold path, reading member registry rows and refreshing the `Release` view, so the edge's isolate
  held no genesis yet.
- From +505 and +546 ms: the first member reads, `names:580` (the login, `resolve`) and `tokens:613` (`auth`), in
  parallel.
- From +998 ms: `names:277` (account 7400001), which both `auth`'s account row and `resolve`'s `Placement` read.
  The token's account is unknown on a new isolate until the token row answers.

That gives auth ≈ 0.5 s cold record + one woken read + one more woken read, in series. [The stage boundaries are
measured. That the edge isolate was new is an inference from the cold path. The split between the two member reads
is not measured, because run 9's header did not carry them; run 10 will.]

**Proposal.** No fix yet. The cost sits in three places, and only run 10's header can size each one hosted:
1. The cold isolate's system records, about 0.5 s. A candidate fix is to accept the signed genesis binding before
   the first read, so `system_record` skips the registry path [unverified that it can].
2. Two serial woken reads on the critical path (token, then account), each one quorum round plus an object wake.
3. The repository read's woken follower answering `nl`, 681 ms.

The spread-to-leader overlap removes only item 3. Waking the identity and names groups "alongside the repository
spread" helps nothing here, since those reads come before the repository read. Waking the repository and `Authz`
groups early, alongside `auth`, would help, but on a new isolate the edge knows neither group until `resolve` answers.
I propose run 10 as run 9 (idle, then write), on this branch, to put each `auth` and `resolve` read's ms in the
header. Then pick among item 1, the overlap, and an early wake on a warm isolate.

## Run 10 (2026-12-06, graft-m7w11, main `78bbd029`)

The chain was run 9's, from main `78bbd029`, whose test edge names each system leader read in `x-graft-spread`. It
ran under the lead's GO (STOP 1.5) from 13:41:25Z to 14:34:03Z. Every step exited 0, and the chain stopped its own
service. Raw: `tests/m7/raw/bf62r10/`.

| Line | Result | Measured |
|---|---|---|
| `before` | **pass** | 100 bodies; the `before` cursor 200 |
| `idle` | **pass** | 6 of 6 polls 200, with none 410 or 429; site 1, the ring holder, kept its ring. Site 0 held `ledTerm` 2 at every read and led at minutes 0 and 30.1; no member led at 6.1 to 24.1; term 2 throughout, no election |
| `write` | **fail** at the 2 s line | 201 in 3,307 ms (run 9: 4,090; run 8: 5,096). Site 0 led at term 2 after it |
| F310's route map | as runs 6 to 9 | 10 routes, 30 of 30 2xx, 0 of 3 whole-tier reads |
| Spend | $0.08 | the prefix's last read before teardown (the highest read was $0.22) |
| Teardown | clean | the read-back of graft-m7w11 lists no scripts, containers, buckets, queues, secrets or Durable Object namespaces; the image `graft-m7w11-gitshard:78bbd029` was deleted |

**The write's header.** `server-timing`: `auth` 792, `resolve` 1,329 (the two run in parallel), `authz` 420, `tier`
1,286, total 3,115 ms. `x-graft-spread`, in the order the reads ended:

```
499 names:580 F0:499:ok call:ok; 646 names:277 F0:646:ok call:ok; 646 names:277 F0:646:ok call:ok;
792 tokens:2471 F0:792:ok call:ok; 1329 authz:7400001 F1:187:nl F2:567:nl leader:575;
398 names:24 F0:398:ok call:ok; 420 authz:7400001 F2:420:ok use;
1286 repo:196608 F2:519:nl F1:466:nl leader:301; 1518 authz:1 F1:520:nl F2:538:nl leader:460
```

What the header shows:
- **Every system read went to its leader first and was answered `ok`.** `names:580` (login) took 499 ms,
  `names:277` (account and `Placement`) 646, and `tokens:2471` 792. Each is one woken leader's read round, as in
  the bed.
- **`auth` is the token read** (792 ms), alongside the account read. This edge isolate had already seen the token, so
  it read both at once.
- **`resolve` (1,329 ms) is the owner's `Authz` spread, started on this isolate's held guess at the request's
  start.** Its woken followers answered `nl` in 187 and 567 ms, then the leader read took 575 ms. The fresh login
  and `Placement` reads beside it started at once on the same guess (499 and 646 ms, `chained`) and ended first
  [inference: the isolate served this owner's activity polls before the idle window, so it held the login and
  `Placement` answers, and the write's member reads all started from +106 to +290 ms in its Workers Logs].
  (Corrected 2026-12-06: an earlier version of this paragraph had them in series, 1,145 ms. `names:277` appears
  twice at 646 ms because `auth`'s account read and `resolve`'s `Placement` read both start at 0.)
- **`tier` (1,286 ms) is the repository spread.** It got two `nl` answers (519 and 466 ms), then a 301 ms leader
  read. The pass asked both followers before the leader because this isolate held a cached leader; see "Run 10's
  tier pass, traced" below.
- **`authz:1`** (the install account, 1,518 ms) ran beside the tier read and is on no stage's critical path
  [inference from the stage sums].

**(a), (b) and (c) against these numbers.**
- **(a) The cold registry path saves 0 ms in this write.** The edge isolate held its genesis: the write's Workers Logs
  show its first member `/read` at +106 ms, with no registry or `release_copy` read from the edge before it. Run 9's
  first member read came at +505 ms, after registry reads, so its cold path cost about 0.4 s [inference: two runs
  compared]. A product edge carries `GRAFTYARD_GENESIS_SIGNED` and never takes this path. This row's harness
  (`tests/m7/wp4/run7.sh`, the `genesis` and `ops` edge deploys) passes `--anchor` without `--genesis-signed`, so only
  a new edge isolate in this row pays it.
- **(b) and (c)** are sized in "Plan for (b) and (c)" below (corrected 2026-12-06: an earlier version here took the
  login and `Placement` reads as serial, 1,145 ms, and so undercounted (b)).

(a) matters only for a new edge isolate, and the product already avoids it.

## Run 10's tier pass, traced ($0, 2026-12-06)

The lead asked why fix 1 (`spread-leaderless-end`) did not end `tier`'s pass after its first `nl`
(`1286 repo:196608 F2:519:nl F1:466:nl leader:301`). **It is by design, not a bug.**

The edge isolate that served the write was warm, and it already held site 0 as `repo:196608`'s leader from requests
before the idle window. Two rules follow from that:
1. `timed_spread_order` leaves the cached leader out of a spread pass, so the pass asked only the two followers.
2. `leaderless_at_known_term` ends a pass only while the isolate holds no leader. This is "What it beat (2)" in
   `decisions/DECISIONS.md`, "`spread-leaderless-end`": one evicted follower knows no leader while its peers do, and
   the read should go to a peer, not to the leader.

So the pass asked F2, which answered `nl` naming no leader, then F1, which did the same. The verdict was
`Spread::Leader`, and the read went to the cached leader. The native test already pins this branch
(`a_leaderless_answer_at_the_known_term_ends_the_pass_but_a_named_or_stale_one_asks_on`, the "isolate that holds
leader 2" case).

The voters' traces (`tests/m7/raw/bf62r10/write-trace.json`) confirm it:
- Site 0's first input was a plain read sent as `SentBy::Leader`, `call_opt`'s post to the cached leader. Site 0 had
  no read-index read in that pass.
- Sites 1 and 2 each began with one spread read-index read.

Run 9's isolate was new and held no leader, so the same rule ended its pass at the first `nl`
(`1307 repo:196608 F2:681:nl leader:626`).

The cost of this design in run 10 is the second follower's `nl`, 466 ms: every follower was evicted, not one. Plan
(b) below starts the leader read at the start of a pass on a group this isolate has not heard from lately, whether
or not a leader is cached, so it covers this case without changing fix 1's rule.

## Plan for (b) and (c) ($0, not built; for the lead's GO, 2026-12-06)

**What the two would save, from run 10's per-try times [inference].** Run 10's write took 3,307 ms at the client
and 3,115 ms at the edge.
- Stages: front (`auth` beside `resolve`) 1,329 ms, `authz` 420, `tier` 1,286, and about 80 ms of plan, commit and
  render.
- On this warm isolate, `resolve`'s three reads all started at 0 on its held guess (`chained`). `resolve`'s 1,329 ms
  is the owner's `Authz` spread, `F1:187:nl F2:567:nl leader:575`. The login (499 ms) and `Placement` (646 ms) reads
  ended first.

| | Front | `authz` | `tier` | Write at the client |
|---|---|---|---|---|
| Run 10 | 1,329 | 420 | 1,286 | 3,307 ms |
| (b) alone | 792 (`auth`'s token read now sets it; `Authz` about 575) | 420 | about 300 to 650 | about 1.8 to 2.1 s |
| (c) alone | 1,329 | 420 | about 420 (followers already know the leader) | about 2.4 s |
| (b) and (c) | 792 | 420 | about 120 to 420 | about 1.6 to 1.9 s |

This corrects "either alone leaves about 2.1 to 2.3 s" in my run 10 report: (b) alone may reach the line, (c)
alone does not, and the two together are the margin.

**The idle gate, which both use.** `Known` gains `heard_at`: when this isolate last had any answer from the chain's
members. A group is *cold* to this isolate when that is more than `WAKE_AFTER` ago (`raft::LEASE`, 9 s), or never.
- Past a leader's lease, any leader read needs a read round anyway. In the idle bed, a leader read after 8 to 20 s
  idle took 274 to 419 ms, against 47 to 59 ms after 2 to 5 s [measured, "The edge's `auth` and `resolve` after
  idle, split"].
- A group under load is heard by every isolate that serves it many times a second, so neither change adds a read
  there. That keeps F65's reads off the leader (`design/DESIGN.md`, "Follower read") whole on loaded groups.

**(b) The overlap** (`crates/lookup/src/lib.rs`, `spread_pass`).
- When a pass is for a read the leader serves (`leader_ok`), and the group is cold to this isolate, the pass sends
  the leader read (`io.leader`, `call_opt`) at the pass's start, beside its first member read. It takes the first
  usable answer of the two.
- A follower's value still wins if it comes first. The leader read is dropped once a member answers. If the leader
  read answered first, the member reads still run to the end of their calls; their answers are dropped.
- Never for a whole-tier dump or `ls-refs` (`leader_never_serves`). Never on a warm group. Never past the first pass,
  so a retry for a shed read (`retry_shed`) is unchanged.
- Fix 1's rule stays as it is, for warm groups.
- Cost: at most one more leader read per spread read on a cold group, so one per idle group per isolate per 9 s.

**(c) The early Repo wake.**
- Where, on the edge:
  - In `workers/edge/src/api.rs`'s REST path, where `auth`, `resolve` and a REST merge's `ahead` already start
    together (`join3`).
  - At the GraphQL mutation's `auth` and `find` join.
  - In `workers/edge/src/lib.rs`'s git path, at the receive-pack `both` join.
- The guess is `held_repo(owner, name)`: the isolate's login, `Placement` and `Authz` entries at any age, as a REST
  merge's `merge_guess` uses, without the data-center link match.
- When the guess exists, `c.write` is set and the repository group is cold, the edge starts
  `graftyard_lookup::wake(b, chain, record)` under `ctx.wait_until`, so the request never waits on it.
- `wake` posts one `{"q": {"probe": true}}` `/read` to the cached leader, or to the record's home member when none is
  cached, with `FOLLOWER_CALL` as its deadline. It drops the answer.
- `wake` does not use `call_opt`: it takes no lookup mark, walks no voters, sends no `suspect` report and never
  creates a group.
- The member side is unchanged. A leader read resumes a member holding `led_term` (`lead_or_resume`). The resume
  writes its no-op entries and sends the round that tells the followers the leader. The request's own tier read would
  do exactly this about 1.2 s later; the wake only moves it earlier.

**When the guess is wrong.** The guess only addresses the wake; it never answers anything. The request's `resolve`
still reads fresh, and its tier read uses the repository `resolve` names.
- **A renamed or transferred repository:** the probe reaches a group that exists. A probe is a read, commits nothing
  and changes no fold. At most it resumes that group's leader with no-op entries, as any read of that repository
  would.
- **A deleted, retired or never-created group:** its members answer not joined, and `wake` stops there. It never calls
  `ensure_group` or `create`.
- **A moved placement:** the old record's members are retired or not joined. Same as the case above.
- **A probe to a member that is not the leader:** it answers `notLeader`, and `wake` stops. No election starts,
  because `wake` reports nothing.

The wake needs no Cloudflare API call: it is one Durable Object fetch through the site's binding, as every member read
is. It adds no failure domain. No GHES response changes, because the wake's answer is never used and (b) only changes
which member answers first. Both answer at or above the read's floor, so a client sees the same bytes.

**Design sections it touches.**
- `design/DESIGN.md`, "Shape", "Follower read": the overlap rule beside fix 1's sentence, and the wake beside the
  REST write's "reads its token and `o/r` at once".
- `design/DESIGN.md`, "Commit and read paths", journey 1, step 1: the push's parallel reads.
- Two new `decisions/DECISIONS.md` entries: `spread-cold-overlap` and `write-wake-ahead`, each with a flip. For (b):
  a row where the overlap's leader reads show up on a loaded group's leader (its `reads_by` plain count rises with no
  idle). For (c): a row where wakes resume a group the request then did not read.
- The F302 row in `decisions/OPEN-QUESTIONS.md`.
- No `design/AGENT-LAYER.md` change, no format version, no R number.

**Tests and plants.**
- (b): native tests over `spread_pass`'s `PassIo`. On a cold group, the leader is asked at the start and its answer
  is used when it comes first. On a warm group, nothing changes (fix 1's cases as they are). A dump never overlaps.
- (c): the wake decision as a pure function over (`held_repo`'s guess, `c.write`, `heard_at`, now), with tests for
  each arm, and one test that `wake` posts once and never creates.
- One plant file with about six mutants: overlap on a warm group, overlap on a dump, no overlap when cold, wake on a
  read-class request, wake on a warm group, and a wake that walks or creates. The plant numbers need your
  allocation.
- Both edgeboots, cargo test and clippy for `graftyard-lookup` and `graftyard-edge`, then run 11 to measure.

**The floor that remains.** With (b) and (c), the write is set by its first reads.
- The token read (792 ms) and the account read (646 ms): each is one woken system leader's read round. Run 10's
  token, login and `Placement` reads all started at 0, so they are not in series. The "1,145 ms floor of two
  woken `Names` leaders in series" in my run 10 report was wrong.
- Cutting below that needs one of three things:
  - A resumed leader serving reads with no round. Unsafe: its lease is not confirmed.
  - Keeping system groups awake with no traffic. That costs Durable Object duration on every install.
  - Longer token caching for writes. That changes revocation's 10 s bound in `design/SHARED.md`, "Token revocation".
- None of these is for BF-62. Under load these groups are warm, and with (b) and (c) the idle write is projected under
  2 s anyway [inference]. **Out of scope for BF-62.**

## (b) and (c), built ($0, 2026-12-06, branch `f302-wake-overlap`)

Built as planned, with these differences from the plan above:
- The cold gate is its own per-isolate map (`graftyard_lookup::answered`, `cold`), not a `Known` field. Any status
  under 500 to a lookup post or a spread read counts; a thrown fetch or a 5xx does not.
- (b) runs in `overlap_pass`, beside `spread_pass` rather than inside it, with `spread_pass`'s `to_leader` off. It
  overlaps the whole first pass, not only the first member read. A test edge's `x-graft-spread` shows
  `<chain> overlap leader:ok` when the leader read served the pass.
- (c)'s guess for receive-pack is `held_repo`, else the data center's link guess the push already takes. The wake
  goes out only while the group is cold, and only a served probe makes the group warm.

**Native results.** Run 10's `tier` shape: the leader is cached, both followers answer `nl` at 500 ms, and the leader
answers at 300 ms. The read is served at 300 ms on a cold group, against 1,300 ms on a warm one
(`a_cold_groups_read_sends_the_leader_read_beside_its_members_and_a_warm_one_does_not`). Plant 466 catches 7 of 7.
Run 11 measures both hosted.

**Checks.** Both edgeboots PASS. As first built, unboxed, every request on the head edge trapped `unreachable` in
local workerd, the token discovery route included, while the base edge served; boxing `overlap_pass` in
`spread_once` fixed it [measured; that it was the stack, as mt16's was, is an inference]. `BASE=0e87f23c bash
tests/plaindiff/run.sh`: 47 request pairs, 47 identical, 0 differences. `diff.mjs` now masks `x-graft-spread`, a
test install's per-request trace of each pass's ms and randomly picked member, which no product edge sends; before
the mask, 43 pairs differed in that header alone.

## Run 11 (2026-12-06, graft-m7w12, main `f1947dfb`)

Run 10's chain, from main `f1947dfb` (`spread-cold-overlap` and `write-wake-ahead`), under the lead's GO (STOP 1.5,
flag at $1). The ops step's edge carried `GRAFTYARD_GENESIS_SIGNED` (its deploy log lists the binding). The run went
from 16:59:30Z to 18:06:22Z on the orb's clock, which ran about 68 s ahead of Cloudflare's; every step exited 0, and
the chain stopped its own service. Raw: `tests/m7/raw/bf62r11/`.

| Line | Result | Measured |
|---|---|---|
| `before` | **pass** | 100 bodies; the `before` cursor 200 |
| `idle` | **pass** | 6 of 6 polls 200, with none 410 or 429; site 1, the ring holder, kept its ring. Site 0 led at minutes 0 and 6.1 and held `ledTerm` 2 at every read; no member led at 12.1 to 30.1; term 2 throughout, no election |
| `write` | **fail** at the 2 s line | 201 in 2,738 ms at the client, 2,290 at the edge (run 10: 3,307 and 3,115). Site 0 led at term 2 after it |
| F310's route map | as runs 6 to 10 | 10 routes, 30 of 30 2xx, 0 of 3 whole-tier reads |
| Spend | $0.08 | the highest read and the last before teardown |
| Teardown | clean | the read-back of graft-m7w12 lists no scripts, containers, buckets, queues, secrets or Durable Object namespaces; the image `graft-m7w12-gitshard:f1947dfb` was deleted |

**The write's header.** `server-timing`: `auth` 561, `resolve` 997 (the two run in parallel), `tier` 277, `authz`
909 (the two run in parallel), total 2,290 ms. `x-graft-spread`, in the order the reads ended:

```
355 tokens:644 F0:355:ok call:ok; 206 names:277 F0:206:ok call:ok; 710 names:580 F0:710:ok call:ok;
61 names:277 F0:61:ok call:ok; 226 authz:7400001 overlap leader:ok; 157 repo:196608 F2:157:nl leader;
201 authz:1 overlap leader:ok; 224 names:24 F0:224:ok call:ok; 277 repo:196608 overlap leader:ok;
909 authz:7400001 F1:596:nl F2:313:ok use
```

What the header shows:
- **The overlap fired on all three cold spreads.** `tier`: the leader read served the pass at 277 ms, while the member
  pass had one `nl` (F2, 157 ms) and was waiting on the leader read already in flight (run 10: 1,286 ms). `resolve`'s
  owner `Authz` and the install's `authz:1`: the leader answered at 226 and 201 ms, before any member, so the member
  passes were dropped and logged no tries (run 10: 1,329 and 1,518 ms).
- **This edge isolate held nothing for the owner or the token.** `auth` read the token (355 ms) and then the account
  (206 ms) in series, and `resolve` read the login (710), `Placement` (61) and `Authz` (226) in series: 997 ms, which
  is their sum. On run 10 the isolate held the owner's entries, so the three started at once. A new isolate after the
  5-minute gap fits both [inference: the edge's Workers Logs show nothing from 17:55:41Z, the idle line's last poll,
  to the write].
- **`authz` (909 ms) is now the largest stage.** It is the write's second read of the owner's `Authz`, after
  `resolve`'s. That group was warm by then (its leader answered at 226 ms), so it did not overlap: F1, still evicted,
  answered `nl` in 596 ms, then F2 served it in 313 ms (run 10: F2 alone, 420 ms).
- About 450 ms of the client's 2,738 is outside the edge (run 10: about 190).

**The wake did not fire.** No repository voter's trace has a `SentBy` wake row from any isolate. The write's isolate
reached the repository group first at about +1,195 ms, the overlap's leader read on site 0 (a `walk`, since this
isolate cached no leader for the group), then at +1,216 ms its spread read on site 2. Its commit reached site 0 at
+2,081 ms. These times are measured from the edge request's start, taken as the Workers Logs timestamp less its
2,475 ms wall. With no held login, `Placement` and `Authz` entries, `held_repo` has no guess, and `wake_ahead`
does nothing, as designed [inference from the serial `resolve`; `held_repo`'s result is not logged].

**What would take the write under 2 s.** The edge's 2,290 ms is `resolve` 997, then `authz` 909 beside `tier` 277,
then about 380 ms of plan, commit and render. A new isolate pays the serial `auth` and `resolve`, and neither (b) nor
(c) helps it. The largest stage left is the second owner-`Authz` read, which follows a leader answer on a group whose
followers are still evicted. Two options, neither built [inference]:
1. Keep a group cold until a follower or learner serves a value, not until any member answers, so that read also
   overlaps: about 909 down to the leader's read time, around 300 ms.
2. Let the write's `authz` stage take the fresh `Authz` read `resolve` made in the same request: about 909 ms saved.

## Run 12 (2026-12-06, graft-m7w13, main `239c9243`)

Run 11's chain, from main `239c9243` (`write-authz-once`), under the lead's GO (STOP 1.5, flag at $1). The first
attempt (service `run12`) stopped at the `tools` step at about 19:24Z: wrangler's read-back of the new tools edge
answered 10007 ("This Worker does not exist"), the transient seen in `tests/m7/results/m7-wp7-restore-time.md`. It tore
itself down at $0 with an empty read-back (`tests/m7/raw/bf62r12/try1.txt`). The retry (service `run12b`, same prefix)
went from 19:25:52Z to 20:18:42Z on the orb's clock, about 68 s ahead of Cloudflare's; every step exited 0, and the
chain stopped its own service. The ops step's edge carried `GRAFTYARD_GENESIS_SIGNED`. Raw: `tests/m7/raw/bf62r12/`.

| Line | Result | Measured |
|---|---|---|
| `before` | **pass** | 100 bodies; the `before` cursor 200 |
| `idle` | **pass** | 6 of 6 polls 200, with none 410 or 429; site 1, the ring holder, kept its ring. Site 0 led at minute 0; no member led at 6.1 to 30.1; term 2 throughout, no election |
| `write` | **fail** at the 2 s line | 201 in 4,168 ms at the client, 3,912 at the edge (run 11: 2,738 and 2,290). Workers Logs: wall 4,128 ms, CPU 180 ms. Site 0 led at term 2 after it, `leaderWaitMs` 843 |
| F310's route map | as runs 6 to 11 | 10 routes, 30 of 30 2xx, 0 of 3 whole-tier reads |
| Spend | $0.08 | the highest read and the last before teardown |
| Teardown | clean | the read-back of graft-m7w13 lists no scripts, containers, buckets, queues, secrets or Durable Object namespaces; the image `graft-m7w13-gitshard:239c9243` was deleted |

**The write's header.** `server-timing`: `auth` 1,697, `resolve` 2,257 (the two run in parallel), `authz` 0, `tier`
1,153, `logins` 0, `rcread` 6, total 3,912 ms. `x-graft-spread`, in the order the reads ended:

```
899 names:580 F0:899:ok call:ok; 1169 tokens:2737 F0:1169:ok call:ok; 677 names:277 F0:677:ok call:ok;
528 names:277 F0:78:ok call:ok; 134 authz:7400001 F2:134:nl leader; 681 authz:7400001 overlap leader:ok;
104 authz:1 F0:104:nl leader; 342 authz:1 overlap leader:ok; 569 names:24 F0:569:ok call:ok;
1153 repo:196608 overlap leader:ok
```

What the header shows:
- **`write-authz-once` worked.** The `authz` stage took `resolve`'s fold and read nothing (0 ms; run 11: 909).
- **`resolve` was 2,257 ms (run 11: 997), serial as on run 11.** The isolate was new again and held no guess: the login
  (899 ms; run 11: 710), then `Placement` (677; run 11: 61), then the owner's whole `Authz` fold from the overlap's
  leader read (681; run 11's name read: 226). 899 + 677 + 681 = 2,257.
- **`auth` was 1,697 ms:** the token (1,169; run 11: 355), then the account (528; run 11: 206).
- **`tier` was 1,153 ms** on the overlap's leader read (run 11: 277).
- **Every woken read was about 1.3 to 3 times run 11's**, on the same groups and the same steps. So the fold read's
  own cost cannot be split from this run's slower rounds: 681 ms against 226 is its upper bound [inference].
- About 256 ms of the client's 4,168 is outside the edge (run 11: about 450).
- The wake was not traced on this run.

**What is left.** The authz stage is gone, as projected, but the write went from 2,290 to 3,912 at the edge because
each serial read on a new isolate after idle took longer. The floor left is that serial chain, token then account
beside login then `Placement` then `Authz`, then `tier`, each a woken leader read; the overlap, the wake and
`write-authz-once` remove none of it on a new isolate [inference]. Run-to-run spread is as large as any saving built so
far: run 11's and run 12's same reads differ by up to 616 ms (`Placement`) and 876 ms (`tier`). The next step is the
lead's call.

## BF-62 gate verdict ($0, 2026-12-06, the lead's request)

One line per clause of BUILD-PLAN's BF-62 row (M7-WP4, "Acceptance"), from the hosted runs since F310's fix. Runs 9 to
12 ran no split (`before`, `idle`, `write` only), so they count only for the cursor line. The edge's 5xx answers in
runs 7 to 12, read from each run's saved Workers Logs, are in `tests/m7/raw/bf62-verdict/edge-5xx.txt`.

**Verdict: not passed as written.** Three clauses pass. "No metadata write gets 503" passes only if two kinds of 503
are not counted as metadata writes; that is the lead's call. `MetaHalf` is not met. And the measurement itself ran
smaller and slower than the row names.

| Clause | Verdict | Runs | Measured | Raw |
|---|---|---|---|---|
| The measurement: a member reaches `CHILD_GROUP_AT` under 300 commands/s | **not met** as written; run at the scaled row the lead chose (option (b), 2026-12-03) | 6, 7, 8, 8b | No member reached `CHILD_GROUP_AT` (8 GiB): each was seeded to about 422 MB with `/bench_seed`, and `splitAt` (its smallest member less 1 MB) forced the split. The load asked `RATE` 300 but reached 13.1, 11.8, 3.4 (run 8's harness bug) and 18.2 commands/s, held by `IN_FLIGHT` 64 at 3 to 8 s an answer. The mix had comments, PR opens, merges and releases with tags | `bf62r{6,7,8,8b}/bf62.jsonl`, `split` lines (`splitAt`, `summary`) |
| Zero `SQLITE_FULL` | **met** at the scaled row | 6, 7, 8, 8b | 0 on every member, at every `split` step line and at `after`. At 422 MB this does not test the 10 GB limit that `CHILD_GROUP_AT` sits under | `bf62r{6,7,8,8b}/bf62.jsonl` (`sqliteFull`) |
| No metadata write gets 503 | **met on the row's count only**; not met if merges and insights posts count | 6, 7, 8, 8b for the load; 7 to 12 for the edge logs | `row.mjs` counted every load answer. Under the split's load, no comment, issue, PR open, ref, git data or release write got 503 in any run: 0 of 18,826 (run 6), 0 of 16,367 (7), 0 of 6,960 (8, leaving out the `NaN` 404s) and 0 of 7,134 (8b). Not counted by the row: **122 merges got 503** "the git cache: 503 {warming:true}" (4 in run 7, 118 in run 8, each after 15.2 to 16.1 s). They came from the git cache's shard rewarm, before the merge's commit [inference from the message; no read checked those pull requests stayed open]. Earlier sections call these "not a metadata write" because the merge failed in its git half. A merge is still a write the row's load sends, so whether it counts is the lead's call. And **the `graftyard-insights` App's `POST .../insights` got 503 eight times** (`IssueOp::PutInsight`, a write to both tiers): 2, 3, 1, 3 and 2 in runs 7, 8, 8b, 9 and 10, none in 11 or 12. Each came before the run's first load comment reached the edge, so before any split's load (runs 9 and 10 ran no split), with "the repository's tier rows did not answer; retry (... every member asked shed the read: overloaded)". The App's later posts in each run answered 201 or 200. Run 8 also had one read 503, `GET issues/5`, during the load. Edge logs are complete in runs 9 to 12 but capped at 2,000 events in 12, 6 and 6 load minutes in runs 7, 8 and 8b, so those lists may miss events outside the row's own count | `bf62r{6,7,8,8b}/bf62.jsonl` (`summary`: `counts`, `s503`); `bf62-verdict/edge-5xx.txt` |
| Every both-tier entry has its `MetaHalf` within 60 s, zero lost or doubled | **not met** | 8 only (8b skipped it, and runs 6 and 7 moved nothing) | The split as built has no `MetaHalf` (G12, open; the clause's text is the operator's). G12's stand-in passed once: in run 8, 100 of 100 sampled rows read from the child equal to their bytes before the split, none missing, differing or twice, in 1,090 ms. That is a sample, not "every". The 100 keys are 0.07% of the 140,000 seeded rows, from the `comment` table only. Those rows were written by `/bench_seed` outside the log, so **the sample holds no row written by a committed entry**. Rows written by the load after the seed stay on the parent, as designed. The closest thing to "every" is the child's restore check: `FrameCheck::finish` (`crates/fold/src/snapshot.rs`) refuses a seed whose row count or digest differs from the snapshot's trailer, and the parent records `MetaDropped` only after the child's leader is loaded. In run 8 the one restore line in the logs (site c) reads 140,623 rows, 256,033,906 bytes, 179 s. So the child holds the seed's rows exactly [measured for that member; for the other two, inferred from the code]. Nothing hosted checks that each slimmed parent row has its child row | `bf62r8/bf62.jsonl` (`after`: `metaHalf`, `split`) |
| A comment on #n is never delivered before #n opened, 100 of 100 | **met** | 6, 7, 8, 8b | 100 of 100 issue-then-comment pairs in order at the hook sink in each run | `bf62r{6,7,8,8b}/bf62.jsonl` (`after`: `deliveries`) |
| Pre-split feed cursors continue with no 410 | **met**, for the one cursor measured | `after` in 6, 7, 8, 8b; idle in 7, 8 (and 9 to 12, with no split) | The `before` cursor answered 200 at `after` in every run. Idle polls: 6 of 6 got 200 in run 7; in run 8, 4 got 200, one got 429 during an election and one failed in the orb, and none got 410; 6 of 6 got 200 in each of runs 9 to 12. Run 6's cursor got 410 after its row, before `feed-ring-stored` (F302, F316). The row opens one cursor, so "cursors" is one cursor | `bf62r{6,7,8,8b,9,10,11,12}/bf62.jsonl` (`after`: `feed`; `idle`) |

**The first write after idle is not a BF-62 clause.** Its 2 s line came from run 7's plan for F302 ("Read again on
BF-62's rerun"). The lead's ruling (2026-12-06): it is F302's latency question, left open with runs 9 to 12's 4.1,
3.3, 2.7 and 4.2 s and three options for a later latency package: a parallel `resolve` keyed by the token's account,
a warm isolate, or accept. No more F302 builds or rows for now.

**What would close the open lines** [inference, not planned]:
- `MetaHalf`: G12's ruling, then a check of every moved row instead of 100. Either the parent counts fill misses over
  a whole-table read, or a full compare of the child against the snapshot runs on each member, with seed rows written
  through entries.
- The 503 line: the lead's reading of the merges' git-cache 503s and of the insights App's pre-split 503s.
- The measurement: whether the scaled row (422 MB, a forced `splitAt`, at most 18.2/s) stands for `CHILD_GROUP_AT`
  at 300/s, which no hosted run has reached.

## BF-62 after the verdict: three plans and two traces ($0, 2026-12-06, the lead's rulings)

The lead's rulings: the scaled row does not stand in for the measurement; merges and `PutInsight` are metadata
writes, so their 503s count; and G12's reading is the operator's. Nothing below is built, and no hosted row runs
until the lead says GO. New raw files are in `tests/m7/raw/bf62-verdict/`: `insights-503.txt`, `merge-warming.txt`
and `r8b-comment-walls.tsv`.

### 1. The full-size row: plan and cost

**What limits the rate today.** `row.mjs split` keeps at most `IN_FLIGHT` 64 commands open, so by Little's law it
sends about 64 divided by the mean time of one `one(i)`. A branch step is four or five calls in a row: ref, git
data commit, `PATCH` ref, PR open and, often, a merge. Runs 4 and 8b settled at 18.3 and 18.2 a second, about 3.5 s
for each `one(i)`. A comment alone took 1,382 ms at the edge at p50 in run 8b, 1,737 at p90 and 2,307 at p99, with
12 ms of edge CPU at p50 (3,286 timed calls in `r8b-comment-walls.tsv`). So the driver is the limit, not the edge's
CPU [inference].

**Can it reach 300 a second?** Not with this driver. Three things stand in the way:
- **In-flight count.** 300 a second at 1.4 to 3.5 s a command needs about 420 to 1,050 commands open. That fits a
  Worker load client of the Load34 kind (`tests/am1/load34/`, which drove B0-33's 252 a second), not one orb process
  [inference].
- **Admission.** `DEMOTE_PER_MIN` (60) moves an actor's commands to the Agent class after 60 writes a minute on one
  group (`crates/raft/src/admit.rs`). The load writes as one user, so above 1 a second every command is Agent
  class, fair-queued as one actor under `AGENT_SHARE`. To stay Human at 300 a second, the load needs at least 300
  actors, for example 300 tokens of 300 seeded users [inference from the constants]. B0-33 admitted about 250 agent
  commands a second, but from 5,000 agents [measured, `build/BUILD-PLAN.md`, B0-33].
- **The group itself.** It is unmeasured for API writes on a 7 GB tier. B0-02 carried 300 to 330 pushes a second
  with commit p99 249 to 579 ms (`m0-carried-8`). BF-20 carried 300 a second on a 3.99 GB tier in 1 of 3 runs
  without a snapshot and 4 of 4 with one (`tests/m2/results/m2-wp1.md`). Whether 300 REST writes a second, each
  with its narrow reads, hold a leader on a 7 GB tier has not been measured [unverified].

**The row as written, read against the code.** `SPLIT_AT` (7 GiB) is where the split starts, below `CHILD_GROUP_AT`
(8 GiB), the size no member may pass (`crates/git/src/split.rs`). So "a member reaches `CHILD_GROUP_AT` under 300
commands/s" can only mean: a member grows past `SPLIT_AT` on its own under that load, the split runs under it, and
no member reaches 8 GiB. That reading is an interpretation; the lead can confirm it.

**Plan.**
- **$0 first.**
  - A load client that holds about 1,000 commands open.
  - A seed that mints 300 user tokens, plus `seedrows.mjs` to about 7.0 GB a member. It is resumable already, and it
    is about 2.33 M rows at run 8's 3,000 B a member row.
  - The whole-table `MetaHalf` check (plan 4 below).
  - Each proven in a local bed.
- **Calibration row** (needs GO, at most $10):
  - A fresh small install, with no 7 GB seed.
  - BF-62's mix through the new client at 50, 100, 200 and 300 a second, one minute each.
  - It records the achieved rate, p50 and p99, 503s and 429s by class, and leader changes.
  - Cost: about 39,000 commands at run 7's measured $189 per million (below), plus about $0.50 of install: about $8.
  - It decides whether the full row can reach 300 a second before anyone spends on it.
- **Full-size row** (needs GO, and the operator above $10):
  - Seed to about 7.0 GB a member. Start the load at 300 a second, with no `splitAt`, so the leader crosses
    `SPLIT_AT` on its own. About 0.5 GB at the roughly 2 KB a command run 7 grew (members 422 to 452–456 MB over
    16,367 commands) is about 250,000 commands, about 14 minutes [inference].
  - Keep the load through `MetaSplit`, the seed and the child's restore, until `MetaDropped` plus 5 minutes. The
    restore is about 4.25 GB of snapshot a member. Run 8's restore went at 256 MB in 179 s, so about 50 minutes.
  - Stop the load. Let the slim run unloaded, about 10 h at run 8's 68 rows a second (140,000 rows in 34.3 minutes),
    against B0-30's estimate of 12 h for 4.95 M rows.
  - Then `after`, the whole-table `MetaHalf` check, and teardown.

**Cost** (`scripts/cost.py` for the model, measured meters for the rest; rows written $1.00 a million):

| Phase | Basis | Low | High |
|---|---|---|---|
| Install, site day, seed tooling | runs 9 to 12: about $0.05 to the seed | $1 | $1 |
| Seed to 7.0 GB a member | run 8: $0.58 for 0.42 GB (do_rows 0.07 → 0.64 at 05:21:01Z), $1.38 a GB; B0-30's third run: $12.75 for 4.02 GB, $3.17 a GB | $10 | $22 |
| Load at 300/s for about 1.3 h | low: `cost.py`'s `kind_rows`, about 19 rows a command a member, about 60 with three members, $65 an hour; high: run 7's meter, $3.10 for 16,367 commands ($189 a million, about 190 rows a command with PrSync, check runs, feed rings and merges), $204 an hour | $85 | $265 |
| Child restore, about 4.25 GB × 3 | run 8: $1.83 for 0.256 GB × 3; B0-30: $29.72 for 3.24 GB × 3 | $30 | $39 |
| Slim, about 2.33 M rows | B0-30 smoke 1: $20.04 for 6.38 M rows, $3.14 a million | $7 | $10 |
| About 10 h idle while it slims | run 8's idle window: $0.32 in 30 minutes | $6 | $7 |
| `MetaHalf` check and teardown | rows read at $0.001 a million | $1 | $1 |
| **Total** | | **about $140** | **about $345** |

Storage (about 34 GB of member SQLite for half a day) is under $0.20. Every figure crosses the $10 row limit, so the
row is the operator's. The high end also crosses the $200 daily account limit (`FRAME.md`, "Operator decision,
2026-11-16"), so it would span two UTC days or need a raised limit. The load is most of the spread, and the
calibration row narrows it: it measures $ a command at the real mix and rate.

### 2. The insights `PutInsight` 503s: traced

All eight came in the `seed` step, before `seedrows`. Run 9's are typical (`insights-503.txt`):
- At 11:43:46Z, two local `/read`s of `repo:196608` got no answer in 2,000 ms.
- At 11:43:47Z the site logged `insights POST: 503 ... every member asked shed the read: overloaded`.
- At 11:43:48Z f1 logged three `sync slow: 2291ms; 1 statements, 38 B`.
- At 11:43:49Z the edge answered 503 after 12,801 ms.
- The leader logged `StepDown { CommitErrors }` at 11:43:52Z and 11:44:12Z, and the App's next post answered 201 at
  11:44:21Z.

**What sheds.** The followers, on a read-index read they could not apply within `FOLLOWER_WAIT` (1 s): `read_wait`
answers plain `overloaded` (`workers/site/src/member.rs`). Their storage syncs took about 2 s for 38-byte writes:
F174's `sync slow` line, logged at 1 s or more. So they were behind the leader's index for longer than the wait. The
edge's `read_spread` saw every member shed, asked again within `SHED_RETRY_FOR` (2 s), and answered 503 with
`Retry-After: 1` (`api::read_failed`). Which shed reason each member gave is not logged per read; follower lateness
is an inference from the `sync slow` lines and the missed local reads at the same seconds.

**Correction to the premise.** Runs 11 and 12 did run the seed, as every run did (`marks.log`), and their followers
stalled the same way:

| Run | `sync slow` lines in the seed step | median ms | max ms | `StepDown` | insights 503s | after the seed step, to teardown |
|---|---|---|---|---|---|---|
| 7 | 41 | 2,116 | 2,345 | 0 | 2 | 2 lines |
| 8 | 24 | 2,169 | 2,227 | 4 | 3 | 13 lines |
| 8b | 8 | 2,048 | 2,312 | 1 | 1 | 0 |
| 9 | 48 | 2,174 | 2,864 | 4 | 3 | 0 |
| 10 | 28 | 2,117 | 3,510 | 1 | 2 | 0 |
| 11 | 43 | 2,059 | 2,502 | 1 | 0 | 0 |
| 12 | 28 | 2,102 | 2,519 | 3 | 0 | 0 |

In runs 11 and 12 the App's three posts landed between stalls; run 12's first took 13,449 ms and still answered 201.
`named-stored` neither caused nor fixed this. The stalls come only while the seed pushes into a group whose members
are minutes old, and almost never after. Why a fresh member's syncs take 2 s is not traced: it may be new Durable
Object storage warming up [guess]. No verdict was lost: the consumer arms `RETRY_MS` on an error and the next post
landed 201 or 200 in each run.

**Should a write ever see that answer?** By design, yes: since `shed-retry-2s` a write whose read every member shed
answers 503 with `Retry-After`, to bound retry storms (B0-33 m51 and m56). Under BF-62's row it counts. Options,
none built, all the lead's call [inference]:
- (a) When every member's shed was "behind" rather than a cap (`READS_MAX`, `ANSWER_BYTES_MAX`, `HEAVY_READS`), a
  write's read goes to the leader, which was not the member stalling here.
  - The members' `overloaded` answer would carry the reason, an edge-to-site field that no GHES response shows.
  - A real overload still sheds.
  - Cost: leader reads during follower stalls.
- (b) Trace F174 on followers first: why do a fresh group's syncs take 2 s?
- (c) Count only the split's window for BF-62.

### 3. The merges' `warming` 503s: tied to G39

Run 8's 118 came from 05:36:40 to 05:38:25Z (`merge-warming.txt`).
- **The merges waited out `MERGE_WAIT`.** Of the 23 `/merge` calls logged on the leader site's first git shard (site a, the
  object that runs merges) in that window, 19 took 14,970 to 15,017 ms of wall and 0 to 4 ms of CPU: 15 s, then
  `warming`. One took 13,495 ms; the others took about 5 s, and one of those was cancelled.
- **The shard was catching up the network log in small, slow pieces.**
  - Before the window (05:35:29 to 05:35:40Z): pieces of 1 to 6 entries, each 0.9 to 2.0 s, of which `make_room`
    was 0.5 to 1.1 s.
  - In it: pieces of 6 and 8 entries at 2.3 and 5.1 s.
  - Its keep-warm `catchup` call at 05:37:35Z took 15,660 ms.
  - Its `/validate` calls at 05:35:29 to 05:35:40Z took 5 to 16.7 s, many cancelled.
- **The pool shards lagged too.** Run 7's 4 merges at 18:58:18Z fall among `behind: true` pieces of 31 to 63
  entries on the pool shards.

This is G39's mechanism: a merge needs its head ingested, in order, by a home shard whose catch-up has fallen
behind the network's pack rate. Each branch step in BF-62's mix writes git data and so adds packs. G39's built
levers (`catchup-lag`) held B0-32's merges, but here one piece's `make_room` alone took 0.5 to 1.5 s, against about
16 ms a pack on m3fmA. Why `make_room` is that slow on this shard is not traced [unverified].

About 17 merges were in flight (about 1.1 a second, each held 15 s), under F315's cap of 26, so the cap's wait was
probably not the cause [inference]. Site a's Workers Logs hit the 2,000-event cap at 05:36, 05:37 and 05:38Z, so
the lists are partial.

**What would let a merge wait for or avoid the rewarm** [inference, none built]:
- **Find why `make_room` takes 0.5 to 1.5 s a piece.** It is the largest stage here. Run it in the bed with BF-62's
  git data mix: $0, and the first step.
- **Have a merge wait for the piece that brings its head, past `MERGE_WAIT`, inside the edge's write budget.** It
  still waits as long, but answers 200, not 503. The merge request would hold up to the client's timeout.
- **Run the merge on a caught-up shard.** Here the pool shards were behind too, so it would not have helped.
- **G39's priced head-from-validate lever** [unverified], which covers about 1 in 4 merges.

### 4. `MetaHalf`: a whole-table check (plan only)

The clause asks for every moved row, not 100. Either reading of G12 needs the same check: every parent row the
slim slimmed has exactly one child row, and filling the parent's row from it gives back the row as it was at the
seed. The child's side is already proved whole on each member that restored. `FrameCheck::finish` refuses a
restore whose row count or digest differs from the snapshot's trailer, and `childLoaded` is set only after it. What
no hosted check covers is the parent's side.

**The check.**
- **Where it runs.** A test-faults `/bench_seed {"halfcheck": {"table", "after", "n"}}` on each parent member.
- **The walk.** It pages through `SLIM_TABLES`' first `SLIM_KEEP` tables (`issue`, `comment`, `review`, `release`,
  `agent_task_meta`) in key order, about 2,000 rows a call. It reads each page's slimmed keys from the child through
  the fill path the member's reads use (`split::fetch`), then counts four things:
  - `slimmed`, and `filled` (the fill equals the child's row);
  - `missing` (no child row) and `twice` (a key answered twice);
  - `differ` (the filled row is not the child's);
  - `late` (a slimmed row written after the seed index p, which the slim must never touch).
- **The driver** pages each member to the end. Pass: `missing`, `twice`, `differ` and `late` all 0 on all three
  members, with `slimmed` equal to the rows written at or before p and not rewritten since.
- **The 60 s.** While the slim runs, a sampler reads 100 random already-slimmed rows through the API every 60 s. Each
  must read its text from the child within 60 s of its `MetaSlim` entry's commit, from the parent's log times.

**Rows from committed entries, not only `/bench_seed`.** After the bench seed and before `MetaSplit`, the driver
writes through the API:
- about 20,000 comments and 200 issues, with reviews, releases and agent tasks, so every slimmed table holds
  committed rows;
- then, after the seed index, edits of 1,000 of them and deletes of 1,000.

The check then also shows three things: an edited row is never slimmed and reads its new text; a deleted row stays
deleted, with the child's old row not read back; and the committed rows are slimmed and filled like the seeded ones.

**Cost and order.** Reads only: about 2.33 M rows × 3 members × 2 sides, about 14 M rows, $0.014, plus about 3,500
calls. It needs one new test-faults route and driver code: a site change, so it ships by a site day. Natively, a
`crates/git/tests/split.rs` case can run the same walk over a split parent with committed, edited and deleted rows
($0). Then it can run in `tests/f276bed` at 451 MB ($0). Hosted, it can ride the full-size row, about $1, or a
scaled row: this clause does not depend on size, so a scaled row could carry it, if the lead allows that for this
clause alone.

## BF-62's $0 pieces (2026-12-06, branch `bf62-client`, the lead's GO)

### The Worker load client

`tests/m7/wp4/load/` sends BF-62's mix from Cloudflare, as Load34 sent B0-34's:

- **Clients.** `cal.mjs` runs N Durable Object clients. Each is started by its alarm and keeps at most `SLOTS` (6)
  fetches waiting for headers. Each sends `rate / N` commands a second in each rate step, evenly spaced from a random
  phase. A command past `maxInFlight` is not sent; it counts as `skipped`, so the table shows offered and sent rates
  apart. Samples go to R2 as gzip chunks.
- **Users.** Each client sends as its share of the users, round robin. With 900 users over 300 clients, at 300
  commands a second, a user writes about 39 times a minute at the mix's most writes per command (1.95). That is
  under `DEMOTE_PER_MIN` (60), so every command stays Human. `drive.mjs` refuses a plan at 50 or more in the client
  with the fewest users.
- **The mix.** It is `row.mjs` `one(i)`'s (`plan.mjs` `kindOf`). Each client takes its kind from its own count,
  stepping through the 100-command cycle by 37, from its own offset. So the fleet sends the whole mix from its first
  second, and a minute of one client's commands holds each kind in its share. In order, the 20 branch steps (about 6
  writes each) would fall together, and a 2-user client at 1 command a second would pass 60 writes a minute for each
  user. With the global index alone, a fleet of 100 or 200 clients would have sent each client one kind only.
- **`users.mjs`.** It makes each user and PAT through `/_bed/identity`, as `seed.mjs` makes `m7w`. Then it invites
  each user as a `push` collaborator, accepts as the user, and checks `write` through `collaborators/{u}/permission`.
  It resumes from `users.json` (0600).
- **`drive.mjs`.** It deploys `<prefix>-load` and starts the clients. Every 10 s it reads their progress and the
  voters' roles, and every 60 s the prefix's spend; it stops the load at `STOP_LOAD`. It collects the chunks, forgets
  the run (the spec held the tokens), and prints a table per step: offered, sent and answered a second, 503, 429 and
  other 5xx, and each call kind's p50 and p99. It prices a command from the spend before and 5 minutes after the
  load. A line holding any token throws.

Checks:
- `node --test tests/m7/wp4/load/cal.test.mjs`: 4 of 4.
  - The mix's counts per 10,000 equal `row.mjs`'s: 7,000/1,000/500/500/1,000, and with the issue cap of 100,
    7,000/100/1,400/500/1,000.
  - The rate steps' boundaries and the users' split are checked.
  - The real client runs in local workerd against a fake edge: each step's fleet rate within 15% of the plan,
    nothing skipped, every request under one of 40 users with none past twice the mean, a branch step's calls in
    order, the table's 503 count the edge's, and no token in R2.
- `tests/m7/wp4/shadow.test.mjs` now reads `load/` too. A redeclared import planted in `drive.mjs` fails it.

**Local bed** (`bed.sh`: coldwrite's three site scripts and edge, test-faults, with BF-62's 70 formats):
- `users.mjs` joined 24 users to `cw/r` (24 of 24 with `write`).
- The client then ran 6 clients at 4 and 8 commands a second with `MIX=nogit`; the bed has no git cache, so the
  branch steps are sent as comments.
- Every comment and issue answered 201, and 0 calls answered 5xx. Releases answered 422 because the bed's
  repository has no `main`.
- The bed is the limit, not the client. A comment took 24 s at p50 with three sites on 4 CPUs, so the clients held
  their 72 slots and skipped 115 of the second step's sends. The client counted that as skipped, and 0 requests were
  cut at the tail.
- The bed proves the wiring, not a rate.

### The whole-table `MetaHalf` check

`graftyard_git::split::check_page` counts one page of a `SLIM_KEEP` table on a parent: `rows`, `slimmed`, `filled`,
`missing`, `twice`, `differ`, `kept`. A pass has `missing`, `twice`, `differ` and `kept` at 0.

Two corrections to plan 4, found by the native case:
- **`late` cannot be told from the written index.** The slim rewrites each row it slims, so every slimmed row's index
  is its `MetaSlim` entry's, after the seed. A row written after the seed and slimmed is told apart only by the
  child lacking it, so it counts in `missing`.
- **`differ` compares identity, not text.** The parent holds no text of a slimmed row, so the check confirms the
  child's row is the same row (author, target, creation) and that the fill leaves nothing slimmed. Text equality
  stays with the sampled bodies read before the split (`row.mjs` `bodies`).
- **`kept` is added.** It counts a row last written at or before the seed that still holds its text once the pass is
  done: a row the slim skipped.

**Native case** (`crates/git/tests/split.rs`,
`the_whole_table_check_counts_every_moved_row_and_each_planted_fault`): a parent with 552 comments committed before
the seed, one edited and one deleted after it, and a comment and an issue written after it.
- The check finds 552 rows, 550 slimmed and 550 filled, and passes. The edited row keeps its new text. The deleted
  row is not looked at.
- Each planted fault counts exactly once: a child row gone (`missing`), a key answered twice (`twice`), a child row
  of another author (`differ`), a row written after the seed and marked slimmed (`missing`), and a row the slim
  skipped (`kept`).
- `cargo gc test -p graftyard-git --test split`: 21 of 21.

**The route.** `/bench_seed {"halfcheck": {"table", "after", "n"}}` (test-faults) runs on a parent member. It reads
up to `n` rows of its own metadata tier with their written index. It asks the child for the slimmed keys through
`read_spread` of `repo-meta:<id>`, as `split::fetch` does, but uncached, so a key answered twice is seen. It answers
the counts and the next key. A driver pages each member to each table's end. It is not yet run in a bed: `f276bed`
splits nothing on its own, and running it there needs the split steps driven through to `MetaDropped`.

## Calibration row, first try (2026-12-06, graft-m7cal, branch `bf62-client` at `721e810f`, the lead's GO)

**Stopped in its users step before any load; $0.01 on the prefix meter, torn down by the chain.** The chain ran
`prep` to `seed` (22:55:58 to 23:18:23Z) and then `cal`, whose first part joins the load's users.

- **Where it stopped.** `users.mjs` made 284 users and joined 270 of 900 in 7 minutes, 24 at once. At 23:25:38Z its
  check of `cal-u218`'s permission got 503, "the repository's tier rows did not answer; retry (repo:196608: every
  member asked shed the read: overloaded)", after its 8 retries. The step failed, and the chain tore down.
- **The 503s.** The edge's Workers Logs show 961 of them from 23:17 to 23:24Z, 84 to 120 a minute, all on
  the users step's own reads and writes:
  - 261 `GET /user/repository_invitations`;
  - 260 `GET collaborators/{u}/permission`;
  - 180 `PATCH /user/repository_invitations/{id}`;
  - 26 `PUT collaborators/{u}`.
  The sites logged no `sync slow` line and no `StepDown`.
  - Each join reads the repository's access rows three times, as owner and as invitee. At 24 joins at once that is
    more full reads than the members answer, so they shed. This is the shedding `shed-retry-2s` meant [inference: the
    reads' counts per member were not logged].
- **The meter counted it.** Every resource was under the prefix: the scripts `graft-m7cal-edge`, `-hooksink`, `-ops`,
  `-site-a`, `-site-b`, `-site-c` and `-tools-edge`, three container applications, and the buckets
  `graft-m7cal-site-{a,b,c}-packs`. The prefix read $0.00 to $0.01 from 22:55:58Z through the teardown, since no load
  ran. Run 12's prefix read $0.06 for its install-to-seed steps.
- **Teardown read-back:** `{"scripts":[],"containers":[],"buckets":[],"queues":[],"secrets":[],"do":[]}`.

**The fix ($0).**
- `users.mjs` runs 8 joins at once, not 24.
- It waits out a 503's `Retry-After`, for up to about 4 minutes, as a client is meant to.
- It checks `write` on a sample of about 20 users one at a time, after the joins, not on every join.
- `run7.sh` runs the users as their own `users` step, with its own `step_max` (90 minutes), so a slow seed is not
  inside the load's time.
- Each join's three reads are seed work, not BF-62's load: the load itself reads as each user, which the client sends
  at the plan's rate.

**The seed's 503s, kept for trace (b)** (`tests/m7/raw/bf62-cal/seed-503.txt`, from the edge's Workers Logs): 961
answers from 23:17 to 23:24Z, 83 to 120 a minute.
- By route: 261 `GET /user/repository_invitations`, 260 `GET collaborators/{u}/permission`, 180 `PATCH
  /user/repository_invitations/{id}` and 26 `PUT collaborators/{u}`.
- By reason: 492 "every member asked shed the read: overloaded" and 235 "every member declined a read the leader
  never serves: overloaded (tierOff)". The edge logged a reason for 727 of the 961.
- In the same window the three sites logged no `sync slow` line and no `StepDown`.

So this is `overloaded` shedding at about 24 concurrent joins with no follower lag beside it. It weakens trace (b)'s
premise that a shed read means a follower behind `FOLLOWER_WAIT`. Which gate fired on which member is not in the
logs: the members' `shedBy` counters were not read in this row. The rerun reads each voter's `shedBy` before and
after its `users` step, and at each load step's end.

**Per-step 503s in `cal`.** The client counts each call's first answer, never retried. Every 5xx and 429 is recorded
by step, call, status and reason (`plan.mjs` `shedReason`: `shed`, `tierOff`, `unanswered`, `noLeader`, `warming`,
`admission`, `timeout`, `other`). `drive.mjs` prints a `refused` line per step: 503s and 429s, the 503s a second, and
each voter's sheds by gate in the step.

## Calibration row, rerun (2026-12-07, graft-m7cal, branch `bf62-client` at `6efd6c9c`, the lead's GO)

**The users step passed; `cal` stopped in 10 s on a harness bug before any load. $2.09 on the prefix meter at
`cal`'s start, torn down by the chain** (`tests/m7/raw/bf62-cal2/`: `marks.log`, `spend.log`, `down.txt`,
`shedby-manual.jsonl`).

- **Steps.** `prep` to `seed` ran 01:43:20 to 01:55:16Z. `users` joined all 900 users in 2,616 s (01:55:16 to
  02:38:57Z, 8 at once, about 25 every 65 to 85 s). `cal` began at 02:38:57Z and exited 1 at 02:39:07Z.
- **Why `cal` stopped.** `run7.sh` ran `drive.mjs deploy "$P" "$K"`, which wrote `load.token` to `$K`, and then
  `drive.mjs run "$K/row"`, which reads `$K/row/load.token`: ENOENT. The load Worker was deployed and its bucket
  made; no command was sent. Fixed: both now take one directory (`run7.sh`, `cal`). The bed (`load/bed.sh`) passes
  one directory to both, so `cal.test.mjs` could not see it.
- **Spend.** The prefix read $0.00 through `seed`, then rose about $0.10 every 2 minutes during `users`, to $2.09 at
  02:38:57Z: about **$2.32 per 1,000 joined users** [measured, prefix meter], almost all Durable Object rows (the
  window's account meter: do_rows $1.67, do_duration $0.54, do_requests $0.31, containers $0.19).
- **Teardown read-back:** `{"scripts":[],"containers":[],"buckets":[],"queues":[],"secrets":[],"do":[]}`. A check of
  the account's container applications and scripts after it found none named `graft-m7cal-*`.
- **Sheds during `users`** [measured, voters' `/stats?summary=1` every minute]: site 0 (leader) shed 0 reads; sites 1
  and 2 (followers) shed 269 and 245, every one by the `rebuild` gate; no other gate fired; the term stayed 2. The
  why is in "Trace (b)" below. The chain's own before and after reads (`shedby.jsonl`) read null: the chain ran a
  copy of `run7.sh` taken before the `/stats` fix.
- **Per-step 503 table:** none; no load step ran.

**A third row** (not run; needs the lead's GO). The same chain from `prep`, with the fix.
- With `CAL_USERS` 600, `users` would cost about $1.40. Each of the 300 clients then has 2 users, 30 writes a minute
  each at the 300/s step, under the client's refusal at 50.
- `cal`'s four 45 s steps send at most 29,250 commands, about $5.50 at run 7's $189 a million.
- Install and teardown add about $0.30.
- That totals about $7.20 under `STOP=8`. With 900 users it would be about $7.90, too near the stop.

## Trace (b): why the followers shed the seed's reads ($0, 2026-12-07)

**Which gate, on which member** [measured, the rerun's voters' `/stats?summary=1` during its `users` step, 02:05 to
02:20Z, `tests/m7/raw/bf62-cal2/shedby-manual.jsonl`; the counts below are 02:20Z's, mid-step, and the step ended at 269 and 245]:

| Site | Role | `rows:index` reads | Shed, all by `rebuild` | Other gates | Dumps refused (`leaderRefused`) |
|---|---|---|---|---|---|
| 0 | leader | 7 | 0 | 0 | 7 |
| 1 | follower | 954 | 134 | 0 | 0 |
| 2 | follower | 870 | 121 | 0 | 0 |

No `late`, `forgot`, `unanswered`, `readsMax`, `answerBytes` or `heavyReads` shed on any member, and the term did not
change. So the seed's sheds are not followers behind `FOLLOWER_WAIT`, and not a cap.

**Why** [inference from code, consistent with the counts]:
- The join's three reads are whole-tier dumps. `GET /user/repository_invitations` and its `PATCH` read through
  `api::read_for_invitee`, and `GET collaborators/{u}/permission` and `PUT collaborators/{u}` through `read_found`
  with `Rows::All`, because `collab::repo_route` is not among the tails `rest_serves` or `rest_write_serves` names. Each
  is `{"rows": true}`, which `leader_never_serves` keeps off the leader.
- A voting follower rebuilds a repository's dump at most once per `DUMP_EVERY_MS` (1 s, `family::dump_wait`). A dump
  read whose rebuild is not due, and whose cached dump does not cover its floor, answers `ReadBody::Shed`. Only a
  learner's or a narrow read waits for the rebuild (`member::waits_for_rebuild`); a voter's dump is shed, counted as
  `shed_by[3]`, `rebuild`. Each join writes, so the floor moves past the cached dump about every join.
- A follower also streams at most `FOLLOWER_DUMPS` (1) dump at once (F310); a second one answers `notLeader`. When
  both followers declined that way and the leader declined as it always does, the edge's verdict is `TierOff`. That
  is the first try's 235 `tierOff` 503s; the 492 plain "shed" ones are the `rebuild` gate on both followers.
- With 8 joins at once and 3 dumps a join, both followers see about one dump read every 0.1 to 0.2 s against one
  rebuild a second each, so about 1 in 7 sheds (255 of 1,824 here) and the edge retries within `SHED_RETRY_FOR` (2 s).

**What this means for BF-62.** The load's own commands are narrow (`Rows::Write`, `Rows::Command`, `Rows::Merge`, or
`rest_narrow`), so this gate does not touch them; it touches the collaborator and invitation routes, which BF-62's mix
does not send. Options, none built, the lead's call:
- Give `collab::repo_route`'s reads the access rows alone (`{"rows": {"access": true}}`), as `rest_command` does for
  a check run. Its replies render from the directory's access rows; the `permission` route also reads the login. It
  would end the dump for every join.
- Let a voter's dump wait for its rebuild, as a learner's does. That trades the shed for up to 1 s on a thread that
  answers AppendEntries, which is why `DUMP_EVERY_MS` exists (`family::DUMP_EVERY_MS`, lm1-memory).
- Keep it: the seed waits out `Retry-After` and finishes (the rerun's seed is at the rate the table below shows).

The insights 503s of "BF-62 after the verdict", 2, are a different mechanism: they came with `sync slow` lines and
`StepDown`, so a follower behind. Trace (b)'s other question, why a fresh member's syncs take 2 s, is still open.

## Trace: why `make_room` takes 0.5 to 1.5 s a piece ($0, 2026-12-07)

**Why each piece pays it** [inference from code]: `catchup::apply_page` asks `ShardIo::make_room` when the run's room
budget is 0 or short, and then keeps `ROOM_EVERY` (256 MiB) of budget for the run's later pieces (`catchup-lag`). The
budget lives in the `Run`, and `Jobs::start` (`workers/site/src/shard.rs`) makes a new `Run::default()` for each run. Run 8's pieces before
the warming window were each a whole run (1 to 6 entries, `behind false`, `merge-warming.txt`), so each started with
no budget and called `make_room` once: the budget saved nothing.

**Why one call is slow** [measured locally, inference for the hosted shard]: `ShardHost::make_room` is a `GET /repos`
to the container, whose `handleRepos` walks every file of every network's bare repository twice (`dirBytes` on the
repository and on `objects/pack`), then evicts. With no eviction, the walk is the cost. In a scratch Go test against
`handleRepos` on this orb (4 vCPU, deleted after):

| Repository | Idle | 16 busy goroutines on 4 vCPU |
|---|---|---|
| 1,500 pack files | 5 to 8 ms | not run |
| 12,000 pack files and 5,000 loose refs | 53 to 69 ms | 493 to 559 ms |
| 30,000 pack files | 121 to 134 ms | not run |

During run 8's window that shard ran many validates at once (5 to 16.7 s each), so its vCPUs were busy. The walk
grows with the files on the disk and slows about ninefold under that contention, which fits 0.5 to 1.1 s
[inference: the hosted shard's file count and CPU at 05:35Z were not read].

**Options**, none built, the lead's call:
- Keep the room budget per network across runs (beside `RUNS`), so a shard walks the disk once per 256 MiB written,
  not once per run. Smallest change; the budget then covers its purpose.
- Have the container keep each repository's size as it writes (ingest, repack, evict) instead of walking it.
- Measure first: the f276bed with BF-62's git mix, reading `/repos`'s time and the pack count per piece.

## `halfcheck` in a local bed ($0, 2026-12-07)

The whole-table check run over a real split, on the site's own build (test-faults, `bf62-client`) in local workerd.
- **The bed:** tests/coldwrite's three site scripts and one edge, BF-62's 70 formats, `GRAFTYARD_SPLIT_KEEP=1` on each
  site, and f276bed's `site.mjs` and `seedrows.mjs`. The scratch driver was deleted after the run.
- **Before the split:** `seedrows.mjs` put 20,000 comment rows of 1,800 bytes on each member, about 62 MB, with equal
  digests. One issue and three comments then went through the edge.
- **The split:** `splitAt` was the smallest member less 1 MB, then `force` on the leader. `MetaSplit` committed at
  index 15, the seed at 15, `MetaDropped` within 2 minutes, and the slim ended at 5.4 minutes. After the seed, an
  issue and a comment went through the edge.
- **The check:** `/bench_seed {"halfcheck": {table, after, n: 2000}}` paged each `SLIM_KEEP` table to its end on
  every member. Every page passed.

| Member | Table | Pages | Rows | Slimmed | Filled | Missing | Twice | Differ | Kept | Time |
|---|---|---|---|---|---|---|---|---|---|---|
| 0, leader | comment | 11 | 20,004 | 20,003 | 20,003 | 0 | 0 | 0 | 0 | 10.8 s |
| 0, leader | issue | 1 | 2 | 1 | 1 | 0 | 0 | 0 | 0 | 0.7 s |
| 1, follower | comment | 11 | 20,004 | 20,003 | 20,003 | 0 | 0 | 0 | 0 | 9.8 s |
| 1, follower | issue | 1 | 2 | 1 | 1 | 0 | 0 | 0 | 0 | 0.2 s |
| 2, follower | comment | 11 | 20,004 | 20,003 | 20,003 | 0 | 0 | 0 | 0 | 9.8 s |
| 2, follower | issue | 1 | 2 | 1 | 1 | 0 | 0 | 0 | 0 | 0.2 s |

`review`, `release` and `agent_task_meta` held no rows. The comment and the issue written after the seed are the
row in each table that is not slimmed: the slim left them, as it must. Each planted fault is counted in the native
case, not here.

**What it costs on the full row** [inference]: about 1 s per 2,000-row page here, so BF-62's seeded comments, about
230,000 rows at 422 MB, are about 2 minutes a member, inside G12's 60 s only if the pages run in parallel per table
range. G12's 60 s bounds when a moved row reads the same from the child, not how long the check takes, so the
check runs after the slim and its time is not the gate's.

## Calibration row, third try (2026-12-07, graft-m7cal, branch `bf62-client` at `fda1fdb1`, the lead's GO)

**The row ran all four steps and tore down clean. About $3.7 for the row, under the $7 load stop and the $8 STOP.**
The install answered BF-62's mix at about 95 commands a second at most: the 200/s and 300/s steps were held by the
client's in-flight cap, not sent (`tests/m7/raw/bf62-cal3/`: `cal.jsonl`, `cal-samples.json.gz`, `marks.log`,
`spend.log`, `down.txt`).

- **Steps.** `prep` to `seed` ran 03:14:51 to 03:26:40Z. `users` joined 720 users in 2,120 s. `cal` started at
  04:02:04Z, the load ran 04:02:48 to 04:06:33Z, and `down` started at 04:18:58Z.
- **Fit.** The prefix read $0.68 before the load. The four steps at $189 a million came to $4.68, so the projection was
  $5.36 under $7, and no step was dropped.
- **Settings.** 240 clients, 3 users each (48.8 writes a minute per user at 300/s), at most 12 commands in flight a
  client. The leader stayed at site 0 at term 2 for the whole load.

**Per step** [measured; each command counted at its first answer, never retried; a command is placed in the step it
started in]:

| Step | Offered/s | Sent/s | 2xx/s | Skipped at the cap | Calls | 503 | Of them `unanswered` | Of them `shed` | 429 | Timeouts (0) |
|---|---|---|---|---|---|---|---|---|---|---|
| 50/s × 45 s | 50.2 | 50.2 | 46.4 | 0 | 3,520 | 3 | 3 | 0 | 0 | 0 |
| 100/s × 45 s | 87.2 | 87.2 | 76.5 | 1 | 6,258 | 250 | 205 | 45 | 0 | 173 |
| 200/s × 45 s | 174.2 | 94.7 | 94.7 | 3,580 | 5,935 | 0 | 0 | 0 | 0 | 0 |
| 300/s × 30 s | 292.1 | 22.3 | 22.3 | 8,094 | 820 | 0 | 0 | 0 | 0 | 0 |

- **Which calls got 503.** In step 1: comment 102, tree 46, ref 37, commit 27, release 17, patch 14, pr 6, issue 1.
  In step 0, 3 pr. `unanswered` is "the leader answered no member's read index" (F173). `shed` is "every member asked
  shed the read".
- **A labelling bug, now fixed.** The client's `refused` table put all 253 under `shed`, because `shedReason` tested
  for `overloaded`, which both messages name, before `unanswered`. The split above is from each call's error message.
- **Members' gates** (`shedBy` differences at each step's end, read up to 10 s late). Followers 1 and 2 shed 312 and
  322 by `unanswered` by step 2's end, then 1,225 and 1,291 by `unanswered` plus 23 and 49 by `readsMax` by step 3's.
  The leader shed nothing. No `rebuild` sheds: F333's gate does not touch the load.
- **Where it saturates: the branch steps' git data calls.** Median `ref` was 2.9 s at 50/s, 11.9 s at 100/s, 71 s at
  200/s and 100 s at 300/s; `tree` reached 99 s at 200/s. 173 `PATCH` refs timed out at the client's 120 s. Comments
  and releases stayed at 2 to 4 s at 50/s and 200/s, and about 10 s at 100/s. At the 2-minute tail cut 1,680 commands
  were still in flight. So the limit is the git data path, not the members' writes [inference: no shard trace was
  read in this row].
- **Mix artifacts, not install refusals:** 136 PR opens answered 422 "Validation Failed", and 89 merges answered 409
  "Base branch was modified". Both are in the client's own branch steps. Not traced.

**Cost.**

| Part | $ | Basis |
|---|---|---|
| Install to seed | about 0.00 | prefix meter through `seed` |
| 720 users | 0.67 | prefix at `cal`'s start: about $0.93 per 1,000 users (the rerun's 900 cost $2.09: its sheds and retries) |
| The load | about 2.8 to 3.0 | prefix $0.68 → $3.45 at 04:20:05Z, the last read before the teardown removed the names; the account meter grew $0.21 more by 04:33Z, an upper bound on the rest |
| **Row** | **about 3.7** | |

- **$ per 1,000 commands.** About $0.22 to $0.25: $2.77 over 12,795 commands sent (11,115 recorded and 1,680 cut at
  the tail) or over the 11,115 recorded. That is $217 to $249 a million, against run 7's $189.
- **Per step** (`stepUsd`, each step's own meter window): $0.155, $0.107, $0.054 and $0.030 per 1,000. These are not
  comparable across steps. The work a step started posted to the meter after its window (the meter rose from $0.81
  at 04:06Z to $3.45 at 04:20Z), and the upper steps finished less of their work in their windows. Only the whole
  load's figure is used below.

**The firmer full-row cost.** The plan ("1. The full-size row: plan and cost") priced the load at 300/s for about
1.3 h. This row says the mix is answered at about 95/s, so the load is counted in commands:
- The leader's 0.5 GB of growth to `SPLIT_AT` is about 250,000 commands: 44 minutes at 95/s, not 14.
- Holding the load through the restore to `MetaDropped` plus 5 minutes is about 55 minutes more.
- That is about 565,000 commands. At $217 to $249 a million, about $123 to $141.

| Phase | Low | High |
|---|---|---|
| Install, site day, seed tooling, about 720 users | $2 | $2 |
| Seed to 7.0 GB a member | $10 | $22 |
| Load, about 565,000 commands at 95/s | $123 | $141 |
| Child restore | $30 | $39 |
| Slim | $7 | $10 |
| Idle while it slims | $6 | $7 |
| `MetaHalf` check and teardown | $1 | $1 |
| **Total** | **about $180** | **about $220** |

This replaces "about $140 to $345". Two caveats [inference]:
- 95/s was measured on a fresh member of a few MB. A 7 GB member may answer slower.
- The full row cannot offer 300/s and have it answered with this mix on this design. Whether BF-62's 300/s still
  stands is the lead's and the operator's call.

**Teardown.**
- The first `down` failed: emptying the load's bucket, about 2,000 sample chunks one `DELETE` at a time, ran out its
  600 s.
- The chain's trap ran `down` again, which emptied the 296 left, deleted the bucket, and read back
  `{"scripts":[],"containers":[],"buckets":[],"queues":[],"secrets":[],"do":[]}`. A check of the account after it
  found no container application or script named `graft-m7cal-*`.
- Fixed at $0: the client's `/forget`, which the driver calls once it has collected a run, now deletes that run's
  chunks too (`cal.test.mjs` checks the bucket is empty after it).

## Git data trace: where the calibration row's ~95/s comes from ($0, 2026-12-07, the operator's choice (a))

**Answer.** The mix's limit is one container: the git cache shard that every git data write tries first, site b's
for network 196608, on `standard-2` (1 vCPU, 4 validate slots). The third row set no `SHARD_INSTANCE`, unlike every
B0 row. That container took git data writes (ref, tree, commit, `PATCH` ref) at about 11 to 27 a second. Each write
is one `/validate`, and each validate grows slower with the network's refs, which the load adds and never deletes.
Past about 20 writes a second its queue grew without bound: a human validate waits for a slot with no deadline.
"About 95/s" is not a steady rate. It is the client's 2,880 in-flight slots filling with branch steps that waited
70 to 100 s each, while comments and releases ran in the slots left. What the mix holds steady on this install lies
between 50/s (step 0: 46.4/s answered, `ref` p50 2.9 s) and 100/s (step 1, already diverging) [inference]. Raws:
`tests/m7/raw/bf62-trace/` (`gittrace.txt` from `tests/m7/wp4/gittrace.py`, over the row's saved Workers Logs, which
stop at 2,000 events a minute a script; `shardcap.jsonl` from `tests/m7/wp4/shardcap.py`).

**Where a git data write waits** [measured, Workers Logs]:
- Every validate in the load was network 196608's. Site b's shard got the first tries (`wait=15`), site c's the
  second (`wait=60`) and site a's (the leader's site) only a few third tries.
- Shard `/validate` wall p50 on b went from 52 ms (minute 1) to 24 s, 94 s, 96 s and 103 s. On c, the hedge's second
  tries were nearly all `canceled`: b had answered first.
- The wait is in the container, not in catch-up. 155 of b's 200s came after more than 60 s on a call with
  `wait=15&next=1`, and a catch-up wait answers `warming` once `wait` runs out. Every slow write reported
  `v_lock_wait` 0. The shard object's own CPU stayed at 60 to 150 ms a minute, and the edge's at 25 to 80 ms a call.
- The 42 edge lines kept for writes over 20 s all read `validate_tries` 3, `validate_hedge` 1. Their `v_walk` (ref
  writes) was p50 268 ms, max 473 ms, against 18 to 48 ms in the load's first minute. Their `v_index` (tree and
  commit) was p50 14 ms. So the container's own work per call grew about tenfold, and the rest of each 60 to 100 s
  was the admission queue.
- `/objects` (the object writes behind `POST git/trees` and `git/commits`) stayed at 0.2 to 3 s, and catch-up pieces
  stayed at 0.1 to 2 s with 1 to 47 entries. Neither limited the load.
- The load created 2,227 branches in 4.5 min (`gittrace.txt`, part 1). The mix makes 20% branch steps once each
  client's one issue is open (`plan.mjs` `kindOf`), and none is ever deleted.

**Why each validate grows.** A REST ref write's validate is detail only: `behind` and `details`
(`containers/git/server/main.go`) run `rev-list` with every ref the network holds on stdin as `--not`. Its cost is
linear in the ref count, and a commit-graph makes it cheaper. The commit-graph is written only after a repack. A
repack starts only through `maintBegin`, which holds it while the container's CPU p99 is over `fanoutUp` (0.75), for
up to `cpuDeferMax` (12 min). So under load the graph never caught up with the new refs [inference from code; the
row logged no container stderr]. The container's own server, run natively on this orb (`shardcap.py`; ops/s alone,
best of 4 or 8 in flight) [measured, orb CPU, not a Containers vCPU]:

| CPUs | Refs | Commit-graph | Ref write validate/s | Tree or commit validate/s |
|---|---|---|---|---|
| 1 | 0 | no | 127 | 172 |
| 1 | 1,500 | no / yes | 47 / 87 | 127 / 124 |
| 1 | 3,000 | no / yes | 29 / 62 | 103 / 99 |
| 1 | 10,000 | no | 10 | 48 |
| 4 | 3,000 | no / yes | 97 / 192 | 159 / 242 |
| 4 | 10,000 | no / yes | 35 / 94 | 163 / 164 |
| 4 | 30,000 | yes | 35 | 72 |

A catch-up's `POST /refs` of one ref ran at 21 to 24 a second whatever the concurrency: the additive writers
exclude one another. Each piece applies all of its refs in one call, so this did not bind.

**Which cap binds.**
- **The container's validate CPU binds.** It is 1 vCPU with `validateSlots` 4, and each call's cost rises with refs.
- **The client's `IN_FLIGHT` does not.** It is the symptom: 12 × 240 slots held branch steps that waited on the
  container.
- **F315's merge cap does not.** Merges ran at 0.1 to 0.2 a second.
- **Durable Object serialization does not.** The shard object spent tens of ms of CPU a minute and never waited on
  `jobs.turn`.

**More shards or a higher k.** `fanout_k` stayed 1: one `/fanout` call at the load's start, and k steps only after
`FANOUT_UP_FOR` (180 s) over 0.75. A pool shard takes only a push with a pack trailer, so ref writes, half the git
data writes and the dearer half, stay on the first shard whatever k is. A higher k would move tree and commit
validates only, and each pool shard ingests every pack and holds the same refs [inference]. More sites do not help:
the hedge already starts every site's shard after 1 s, and the home answers first.

**The lever, its cost, and 300/s.**
- **First: `SHARD_INSTANCE=standard-4`,** journey 9's tier size, which every B0 row ran on. It is a site day variable,
  with no code. Locally, 4 CPUs give 3.4 times one CPU's ref write validates at 3,000 refs (97 against 29). Cost:
  Containers bill vCPU on use, so the same work costs about the same, and memory goes from 6 to 12 GiB:
  `cf.containers.memory` × 6 GiB × 3,600 s ≈ $0.054 more an hour a running first shard. That is about $0.6 more for
  the full row's three first shards over 3.5 h, against the $180 to $220 above [inference: arithmetic on
  `research/prices.json`].
- **Second, at $0 in code: keep the commit-graph current under load.** Write it with `--split` on its own schedule,
  not behind the repack's CPU hold. Locally it doubles ref write validates at 1,500 to 10,000 refs (47 → 87, 29 → 62,
  35 → 94). Not built.
- **Neither reaches 300/s on the full row with this mix** [inference]. At 300/s, 20% branch steps are 60 a second:
  about 120 ref write validates and 120 tree or commit validates a second on one container, before catch-up and
  `/objects`. With 4 CPUs and the graph, that is about 1.1 of the container at 3,000 refs (120/192 + 120/242) and
  about 2.0 at 10,000. The full row's 44 minutes of load create about 160,000 branches at 60 a second, where a ref
  write validate runs at about 35 a second or fewer.
- **What would reach 300/s.** The ref count has to stop growing, or a ref write's validate has to stop scaling with
  it. The first is a mix change for the lead and the operator: delete each branch step's ref after its merge or close,
  as a GHES flow does. That would keep refs near the branch steps in flight, about 1,000 [inference]. The second is a
  container design change: a narrower `--not` set for a detail-only ref write. Neither is built.

**B0-33 and m3fmA.** This ceiling did not limit them, so nothing they measured needs fixing again [inference from
their recorded setup]:
- Both ran `SHARD_INSTANCE=standard-4` (graft-m2b's site days, `tests/am1/results/b029-m2b.md`;
  graft-m3f's, `tests/am1/results/lm1-rows-m3f.md`).
- Their validates were agent pushes, which have no hedge and a 2 s slot bound, on networks of about 500 agent refs.
  B0-33 h1A's quick validates had `v_walk` p50 65 ms (`tests/am1/results/g40-slot.md`), against 268 ms here.
- What their rows recorded as their limits were other causes: G39's catch-up rate, at 11.8 to 18 packs a second, and
  the leader host (A44).

## `named-refs`: a REST ref write's validate stops scaling with the ref count ($0, 2026-12-07, the lead's ruling 3(a))

**Rulings recorded here** (T-01a17bda, 2026-12-07, after the git data trace):
- **Instance size.** The full row and every calibration row from the fourth on run `SHARD_INSTANCE=standard-4`, the size every B0 row ran. The third row ran `standard-2`, the wrong install shape.
- **The mix deletes a merged branch step's head branch.** This is a deliberate harness choice, not a gate change. It works the way GitHub's "automatically delete head branches" does. BF-62's mix names comments, PR opens, merges and releases with tags, and says nothing about keeping branches. The client (`tests/m7/wp4/load/cal.mjs`, `deleteMerged`) sends `DELETE git/refs/heads/<b>` after each merge that answers 200, sampled as `unref`. It is on by default from the fourth row; `DELETE_MERGED=0` keeps branches, as the first three rows did. That adds 0.15 writes a command, 2.10 in all (`plan.mjs`, `writesPerCommand`). A branch step that is not merged keeps its ref, as on GitHub, so refs still grow by about 5% of branch steps [inference: 5 of 20 branch steps in the mix have no merge].

**The change** (`containers/git/server/main.go`; `decisions/DECISIONS.md`, "`named-refs`"):
- A detail-only validate, which a REST ref write sends, reads only its updates' refs and HEAD (`snapshotNamed`), not every ref the network holds.
- A pack validate with no tips and no updates, which `POST git/trees` and `git/commits` send, reads no refs.
- A push's validate is unchanged: its connectivity check still reads every ref.

**Correctness, before the measurement.** `TestNamedSnapshotAnswersAsTheFullOne` checks the named snapshot against the full snapshot on one repository with 300 extra branches and a fork's namespace, across ten writes: a create at HEAD's tip, at a commit no ref names, and at another branch's tip; a fast-forward and a non-fast-forward; a name with refs below it; two updates; a fork's write; a root write to a fork's ref; and a fork-mode write with `basehead`.
- The fast-forward, the merge base and the paths are equal for every write.
- The new commits hold the full snapshot's commits, in order, and may add commits another branch reaches. That is the design's own definition (`design/DESIGN.md`, Shape, `GitCacheShard::validate`).
- A write the full snapshot holds for a catch-up is held.
- Through `/validate`, a fast-forward and a non-fast-forward answer as before, and a missing object is 422.

**What the client sees.** A REST ref write's response is the edge's `git-ref`, rendered from the fold, so its bytes do not change.
- The two 422s it can give, "Object does not exist" and "Update is not a fast forward", read only the object's existence and the fast-forward check, which this leaves alone.
- The oracle has no ref-write fixture to diff against. The oracle test `rest_git_objects_render_githubs_values_from_raw_objects` covers the git object reads and the ref reads on the fold, none of which this changes.

**Checks.**
- `go test` in `containers/git/server`: all pass.
- `tests/namedrefs/plant.py`: 5 of 5 caught.
- `check_plants`: 3,911 mutants, 0 drifted.
- `cal.test.mjs`: 6 of 6, including deletes equal to merges, and it fails with the delete off. `stub.sh` passes.
- Not run: edgeboot and cargo. No edge-linked crate or Rust file changed.

**Before and after** (`tests/m7/wp4/shardcap.py`, the container's own server on the orb, each op alone for 10 s: 4 in flight on 1 CPU, 8 on 4 CPUs; ops a second; raws `tests/m7/raw/bf62-trace/named.jsonl`) [measured]:

| CPUs | Op | 0 refs | 3,000 | 10,000 | 50,000 |
|---|---|---|---|---|---|
| 1 | ref write, before → after | 124 → 113 | 28.5 → 113 | 9.8 → 109 | 1.9 → 108 |
| 1 | tree or commit, before → after | 169 → 188 | 104 → 187 | 50.4 → 188 | 14.0 → 182 |
| 4 | ref write, before → after | 329 → 316 | 96.2 → 297 | 35.1 → 314 | 6.9 → 314 |
| 4 | tree or commit, before → after | 295 → 309 | 245 → 291 | 164 → 314 | 51.5 → 311 |

- Both ops are now flat in the ref count.
- At 0 refs a ref write is 4 to 9% slower: it runs `for-each-ref` on its names and `rev-parse HEAD`, two processes where the full snapshot ran one.
- At the third row's scale (about 2,000 refs, 1 CPU), a ref write goes from about 35 a second to about 112 [inference: between the 0 and 3,000 points].

**Ruling 3(b), the commit-graph under load: not built.** (a) leaves it nothing to do on BF-62's mix: no op the mix sends reads more than a few refs now. Only a git push's validate still walks every ref, with `--not --all` for its connectivity, and the design keeps that flat with a commit-graph at each delta-searching repack (`hot-shards-4`). The B0 rows measured pushes there. If a hosted row shows push validates slowing with refs under load, (b) is the lever.

**What it means for 300/s** [inference]. On `standard-4` with the new mix, BF-62's 60 branch steps a second at 300/s send about 120 ref writes (POST and `PATCH`) and 120 tree or commit validates a second. Against the table's 4-CPU figures that is about 0.4 + 0.4 of one container. The 45 deletes a second commit with no validate (`api::delete_ref`), so they add nothing on the container. So the first shard is no longer the limit the third row hit. Whether 300/s holds end to end is the fourth calibration row's question.

## Calibration row, fourth try (2026-12-07, graft-m7cal, branch `bf62-cal4`, the lead's GO)

**The row ran all four steps and tore down clean. It cost about $3.45 against the $7 load stop and the $8 STOP. The
first shard's validates held: first-try wall p50 stayed between 44 and 271 ms in every step, against 17.9 and 42.2 s
in the third row's top two steps. The limit moved to the repository's group. Its leader changed nine times in four
minutes (terms 2 to 11), and the install answered 45.8 commands a second at 50/s and 54.6 at 100/s, with 1,854 503s
in the 100/s step.** Raws: `tests/m7/raw/bf62-cal4/` (`cal.jsonl`, `cal-samples.json.gz`, `valsteps.txt`,
`imagecheck.txt`, `marks.log`, `spend.log`, `shedby.jsonl`, `down.txt`; the first start in `try1/`).

- **Terms.** Fresh prefix, `SHARD_INSTANCE=standard-4` (the site day printed it for all three sites), deleteMerged
  on, 960 users (39.4 writes a minute each at 300/s), 240 clients with 12 in flight each, steps 50:45, 100:45,
  200:45 and 300:30. STOP 8, a load stop of 7 that counted prefix spend, ROW_MAX 3 h, and teardown on any exit.
- **First start.** It stopped at `ops` at 08:38Z: wrangler uploaded `graft-m7cal-ops`, then read it back as 10007
  (run 12's transient). The trap tore down at $0 with an empty read-back. `run7.sh` now retries the ops, tools and
  load deploys once (`890b9a3f`). The second start began at 08:44:26Z.
- **Steps.** `prep` to `seed` took 08:44 to 08:56Z, the build being cached. `users` joined 960 users in 2,670 s.
  `imagecheck` passed at 09:40:33Z, `cal` ran 09:40:39 to 09:56:20Z (the load from 09:41:20Z on Cloudflare's
  clock), and `down` finished at 10:03:21Z.
- **Image check** [measured, `imagecheck.txt`]. Built, pinned and running were the same digest,
  `sha256:aa9daf8d260693a5a340859c9f6f384b62746d5c9ffeb89878fd70cb38cfb180`, and the one shard,
  `git#0#net:196608`, ran 4 vCPU. The image was built from `bec158a4`, which carries `snapshotNamed`; the later
  commits on the branch touch only scripts.
- **Fit.** The prefix read $2.16 before the load. At $189 a million the four steps projected $6.84, under $7, so
  all four ran.

**Per step** [measured; each command counted at its first answer, never retried, and placed in the step it started in]:

| Step | Offered/s | Sent/s | 2xx/s | Skipped at the cap | Calls | 503 | `unanswered` | `shed` | `noLeader` | Other 503 | Timeouts |
|---|---|---|---|---|---|---|---|---|---|---|---|
| 50/s × 45 s | 49.8 | 49.8 | 45.8 | 0 | 3,507 | 0 | 0 | 0 | 0 | 0 | 0 |
| 100/s × 45 s | 97.3 | 97.3 | 54.6 | 0 | 5,670 | 1,854 | 519 | 559 | 362 | 414 | 0 |
| 200/s × 45 s | 197.4 | 59.1 | 12.6 | 6,227 | 3,211 | 1,963 | 675 | 462 | 144 | 682 | 1 |
| 300/s × 30 s | 298.8 | 24.7 | 14.0 | 8,223 | 1,194 | 216 | 213 | 3 | 0 | 0 | 0 |

- "Other 503" is mostly `no outcome: ... not leader` and `no outcome: ... missed` on comments.
- **Branch steps at 50/s.** `ref` p50 2.4 s and p99 4.5 s, against 2.9 s p50 in the third row. Every ref, tree,
  commit and `PATCH` answered 2xx. 14 merges deleted their branches (`unref` 204). PR opens answered 422 121 times
  and merges answered 409 57 times, as in the third row; both are the mix's own.
- **Elections** (the client's `watch` lines, every 11 to 20 s). Term 2 held through the 50/s step and into 100/s.
  Terms then went 3, 4, ... 11 between about 09:43:25 and 09:45:45Z, with readings where no member led, while the
  in-flight count sat at the 2,880 cap. Site 0 led again at term 11 once the tail drained.
- **Members' gates** (`shedBy` at each step's end): nothing until step 2. Then the followers shed by `unanswered`
  (871 and 834) and by `forgot` (177 and 200). By step 3, each member, the leader included, had shed by `forgot`,
  `unanswered` and `readsMax`, and site 1 also by `answerBytes`.

**The first shard's `/validate` wall** [measured, `valsteps.txt`: every `/validate` event, read from Workers Logs
10 s at a time with a trigger filter, none capped; a first try is `wait=15`]:

| Step | Fourth row, first tries: n, p50, p99 (ms) | Third row, first tries on its first shard (site b, standard-2) |
|---|---|---|
| 50/s | 904, 44, 649 (all on site a) | 230, 44, 622 |
| 100/s | 1,580, 247, 2,505 (site a 1,478: 271, 2,505) | 879, 445, 6,250 |
| 200/s | 238, 60, 4,848 (site a 159: 80, 4,476) | 302, 17,889, 38,179 |
| 300/s | 120, 42, 4,085 (site a 100: 46, 4,085) | 129, 42,238, 64,885 |
| After the steps | 1,114, 637, 3,178 | 2,455, 66,000 or more |

- The edge sent first tries to site a's shard this time. In the third row it sent them to site b's.
- In the top two steps, few validates ran because few branch steps were sent, and 376 and 50 of their refs got 503
  from the group first [inference]. So the 200/s and 300/s rows show the shard under light load, not at that rate. The 100/s step is the
  real comparison: 1,580 first tries at p50 247 ms and p99 2.5 s, against 879 at 445 ms and 6.3 s on standard-2.

**Why the group's leader moved.** Traced in "Leader churn trace" below. One correction: the 3.1 s member walls
quoted here before were other groups' members answering their leaders' empty `/raft` rounds, which also show 3.1 s
before and after the load. They were not the repository group's.

**Cost.**

| Part | $ | Basis |
|---|---|---|
| First start (stopped at `ops`) | about 0.00 | its spend log read $0 throughout |
| Install to seed | about 0.00 | prefix meter at `users` |
| 960 users | 2.16 | prefix at `cal`'s start: $2.25 per 1,000 users, against the third row's $0.93 |
| The load | about 1.1 to 1.3 | prefix $2.16 → $3.26 at the client's end and $3.45 at the last read before the teardown |
| **Row** | **about 3.45** | The account meter over the same window read $4.39, an upper bound that includes other prefixes |

- **$ per 1,000 commands.** $0.11 to $0.13 over the 10,016 commands sent, or $0.20 to $0.23 over the 5,505 that got
  a 2xx. At 50/s, where nearly every command was answered, the step's own meter window read $0.098 per 1,000.
- **Users cost more than twice as much per user** as in the third row. Not traced. The likeliest reason is the join's
  whole-tier reads (F333) on standard-4 shards, which took longer to warm [guess].

**The full row's rate and cost.**
- Rate: the mix is answered steadily at about 46 a second, the 50/s step with no refusal. At 100/s the group's
  leadership churned. So the full row's load runs at 50/s [inference: one step of 45 s, on a fresh member].
- Commands: the 250,000 to reach `SPLIT_AT` take about 90 minutes at 46/s. The 55-minute hold through the restore
  adds about 150,000 to 165,000 more. That is about 400,000 to 415,000 commands over about 2.4 h of load.
- Cost: at $110 to $130 a million (this row, per command sent), the load costs about $44 to $54.

| Phase | Low | High |
|---|---|---|
| Install, site day, seed tooling, about 960 users | $2 | $3 |
| Seed to 7.0 GB a member | $10 | $22 |
| Load, about 400,000 to 415,000 commands at 46/s | $44 | $54 |
| Child restore | $30 | $39 |
| Slim | $7 | $10 |
| Idle while it slims | $6 | $7 |
| `MetaHalf` check and teardown | $1 | $1 |
| **Total** | **about $100** | **about $136** |

This replaces "about $180 to $220". The caveats from the third row still apply: a 7 GB member may answer more
slowly, and 300/s is not reached with this mix. The limit is now the group under concurrency, not the shard.

**Teardown.** `down` saved the logs, swept the shards ("no shard container running"), emptied and deleted the
load bucket and the three pack buckets, deleted the image, and read back
`{"scripts":[],"containers":[],"buckets":[],"queues":[],"secrets":[],"do":[]}`. A later check of the account found
no container application or script named `graft-m7cal*`, and the prefix meter reads $0.01 since then.

## Leader churn trace: why `repo:196608` went from term 2 to 11 ($0, 2026-12-07, the lead's ask)

**Answer.** The terms did not change on election timeouts, and heartbeats did not starve on CPU. Every member, the
leader included, stayed under about 0.5 s of CPU a second. Each leader stopped appending for 1.5 to 10 s at a time
while it worked through `/commit` waits of 2 to 5 s, its own alarm work of up to 11.6 s, and slow storage syncs.
Followers that saw no progress for `CALL_DEADLINE` (1 s) took the edge's `suspect` reports from two colos, so they
withheld their promises and a new term started. One leader stepped down on `STEP_DOWN`'s `CommitErrors` rule. Two
transfers went home. Two members were reset: site c's on a failed storage write, twice, and site b's on its memory
limit while it led. So the churn is the gray-leader rules working as designed against a leader that really was
stalled. It is not a bug in the election code. What stalled the leaders is the alarm's work and the commit backlog
at 2,880 commands in flight, plus two resets that no rule should cause [measured, except where marked].

**Sources.** I read all of the three members' own Workers Logs (`repo:196608#1#f0`, `#f1` and `#f2`) through a
query on their Durable Object ids, 5 s at a time: 114,461 events with 8 capped windows. I also read every
`/raft`, `/commit`, `/suspect`, `/read` and `/outcome` event through trigger-filtered queries. The site-wide logs
saved at teardown were sampled and did not settle this. Derived files: `tests/m7/raw/bf62-cal4/churn-timeline.txt`
(each member's calls per 5 s, with count, wall p50 and max, and CPU) and `churn-lines.txt` (every alarm, step-down,
reset and slow-sync line the three members logged). The raw member logs stay out of the repository at 130 MB.
Times are seconds from the load's start, 09:41:20.458Z. Sites a, b and c are 0, 1 and 2, and site a is the home.

**Who led, and why each term ended.** The `/raft` direction gives the leader. The terms come from the client's
`watch` lines and the members' `NotLeader` lines. The two agree.

| Term | Leader | Tenure (s) | Followers' `/raft` wall n, p50, p99 ms | Leader `/commit` n, p50, p99 ms | Leader CPU ms/s | Longest gap between appends (s) | How it ended |
|---|---|---|---|---|---|---|---|
| 2 | a | 0 to 45 (50/s) | 332, 24, 130 | 3,199, 879, 1,219 | 353 | 1.0 | held |
| 2 | a | 45 to 87 | 337, 18, 273 | 4,034, 2,294, 6,547 | 369 | 3.0 | Followers withheld after `suspect` reports from about 80 s (a's alarm ran 76.4 to 86.0 s, 9.6 s). b won term 3 |
| 3 | b | 87 to 100 | 66, 13, 98 | 794, 2,192, 3,965 | 274 | 6.2 | b's alarm ran 86.4 to 98.0 s (11.6 s: `insights` 5.4 s, `repo_audit` 3.7 s), and no appends went out 91.0 to 97.2 s. c won term 4 |
| 4 | c | 100 to 118 | 46, 137, 2,165 | 1,450, 1,084, 3,848 | 167 | 6.1 | Started `TransferStarted { to: 0, why: Home }` at 117.3 s, then failed a storage write at 118.7 s and reset (717 calls aborted) |
| 5 | a | 118 to 138 | 100, 24, 1,292 | 812, 1,291, 7,162 | 230 | 7.2 | a's sync took 2,518 ms at 129.7 s, and no appends went out 122.0 to 129.2 s. b won term 6 |
| 6 | b | 138 to 150 | 78, 17, 433 | 1,055, 4,590, 5,244 | 134 | 2.6 | b's isolate passed its memory limit and reset at 138.6 s while leading, and again at 149.4 s (661 calls `exceededMemory`). Its `mem high` at 86.4 s counted 15.7 MB of read answers held |
| 7 | c | 150 to 156 | 9, 13, 138 | 436, 408, 597 | 14 | 1.5 | Short. No line names why [inference: a won the next term on `suspect` reports] |
| 8 | a | 156 to 176 | 91, 8, 336 | 962, 692, 6,091 | 174 | 6.8 | a's alarm ran an 11.0 s alarm at 170.4 s. c won term 9 |
| 9 | c | 176 to 192 | 242, 15, 165 | 998, 3,270, 11,717 | 139 | 2.1 | `StepDown { why: CommitErrors { (0, 50, 3), (1, 50, 3) } }` at 189.6 s: 3 of 50 calls to each follower failed in 10 s, above 5%. c then failed a storage write at 192.1 s and reset (491 aborted) |
| 10 | b | 192 to 222 | 111, 56, 803 | 2,555, 2,207, 3,722 | 268 | 10.2 | No appends went out 205 to 215 s. `TransferStarted { to: 0, why: Home }` at 219.5 s |
| 11 | a | 222 to the end | 160, 49, 1,039 | 1,317, 798, 1,295 | 302 | 2.5 | Held through the tail |

Each tenure's term is assigned in order [inference]. There are nine leader changes and nine term increments, so
every term had one leader, unless a term passed with none. The members' `NotLeader` lines agree: term 4 with no
leader yet at 97.4 s, term 6 at 131.8 s and term 11 at 220.2 s, each just before the next leader's appends. The
client's `watch` lines carry the orb's clock, which ran about 70 s ahead (term 3 at 09:43:56 by it, 87 s or 09:42:47Z here), so they give only the order.

**Answers to the three questions.**
1. **Why terms went 2 to 11.** Each of the nine changes, by the term it ended:
   - Terms 2, 3, 5, 7 and 8 [inference from the order of the lines]: the followers withheld promises on `suspect`
     reports while the leader made no progress for 1 s or more (`election.rs`, `on_suspect`, the `late` rule).
     `/suspect` calls went from none to 200 to 2,100 per 10 s at each gap [measured]. Term 7 logged no line at all.
   - Term 9: the leader stepped down on `STEP_DOWN`'s `CommitErrors` rule, then reset on a failed storage write.
   - Terms 4 and 10: the leader started a transfer home (`TransferStarted … Home`). Term 4's leader also reset on a
     failed storage write 1.4 s later.
   - Term 6: the leader's isolate passed its memory limit and reset.
   No member campaigned on its own: `/campaign` was never called, and `keep led` never logged.
2. **The leader's `/raft` and `/commit` wall and CPU before each change.** See the table. In the minute before the
   first change (term 2, 45 to 87 s), the leader's `/commit` p50 went from 0.9 s to 2.3 s and its p99 from 1.2 s to
   6.5 s. The followers' `/raft` stayed at a p50 of 18 ms, and the leader's CPU stayed at 0.37 s a second. What
   grew were the gaps between appends, from at most 1.0 s to 3.0 s. Every gap of 1.6 s or more after 60 s fell
   inside a's alarms, which ran 63.4 to 73.6 s and 76.4 to 86.0 s (`split` 1.8 s, `prsync` 1.8 s, `merge_queue`
   1.6 s, `load` 1.2 s, then `activity` 2.9 s, `email` 2.3 s, `insights` 2.2 s). The leaders after
   it had gaps of 6 to 10 s that lined up with alarms of 9.6 to 11.6 s, a 2.5 s sync, or a reset.
3. **The 3.1 s member wall on b and c is neither cause nor effect.** Those events were other groups' members on b
   and c answering empty `/raft` rounds from their leaders on a. They wait about 3.1 s for the next round, which is
   how the host's tick runs (`ACTIVE_FOR_MS` 3 s). They show 3.1 s before the load too: 2,857 such events before it
   and 2,536 after. The quote in the fourth row's section was wrong, and that section now says so.

**What the trace does not settle.**
- **Why each alarm took 9.6 to 11.6 s.** The alarm logs the time per step (`insights`, `repo_audit`, `activity`,
  `email`, `split`, `prsync`) but not whether a step held the input gate or only awaited I/O. If a step awaits I/O,
  appends can interleave. They did not here, so at least one step blocks the member [inference]. This is the
  lever: a leader under load should not run 10 s of alarm work between rounds.
- **Why site c's storage write failed twice.** `commit_tx`'s error text is not in the log line (`Host::fail` logs
  only "graftyard member storage write failed").
- **What filled site b's isolate.** `mem high` logged at 16 MB counted, against the 128 MB limit, so most of the
  memory is not in the counted parts.

**A second calibration-sized row to settle these.** Not run, and it needs the lead's GO. Same terms as the fourth
row, with logging added at $0:
- each alarm step's synchronous CPU and its awaited time;
- `commit_tx`'s error text in the `storage write failed` line;
- `/stats` `memHigh` at each step's end, and the wasm heap size on reset;
- per input, the time from arrival to the start of `step`.
Expected cost: about $3.5, the same as the fourth row ($2.2 for 960 users and about $1.2 for the load), under an $8
STOP. With 600 users and steps of 50 and 100/s only it would be about $2. The 100/s step reproduces the churn.

**Users step: $2.25 per 1,000 users against $0.93. Not settled.** [measured, `spend.jsonl` against the users log]
- The third row reached $0.80 at 650 users. This row reached $0.80 at 375 users.
- Most of the difference is Durable Object rows written: `do_rows` was $1.64 of this row's $2.16. It shows from
  about the 125th user on.
- Nothing on the join's path changed between the two builds. `fda1fdb1` to `bec158a4` changed only `crates/git`'s
  orphans, the container and the load client [measured, `git diff --stat`].
- Before guessing at the cause, I would compare the two rows' rows written per join from `/stats`. The second row
  above could log that at no extra cost.
- The users' share is $2 to $3 of the $100 to $136 estimate, so the estimate moves little.

## F334 instrumentation ($0, 2026-12-07, branch `f334-instr`, the lead's ask)

What the second calibration-sized row asked for, in the product's own logging (no `test-faults` needed):

- **Each repository alarm step's awaits** (`crate::alarm_steps::AlarmSteps::run`). A deployed Worker's clock moves only
  on I/O [doc, Workers, "Performance and timers"], so no clock in the member reads a step's CPU; the invocation's
  CPU stays Workers Logs' `cpuTimeMs`. What the clock does read: per step, its awaits, the time from each poll that
  left it pending to the poll that resumed it (`awaited`, and the `longest`), and the wait for the zero timer that
  ends it (`end`: its last turn's CPU and the turns queued ahead). With them, the inputs the member stepped during
  the step, the rows `commit_tx` wrote in the isolate during it, and the counted bytes and wasm memory at its end.
  A step with 0 inputs while the load ran held the member; one with inputs did not. The line is the existing
  `alarm steps over 100ms` (and F109's `alarm slow over 500ms`), each timed step now followed by
  `[awaits N awaited Nms longest Nms end Nms inputs N rows N mem N.NMB wasm N.NMB]`.
- **`commit_tx`'s error in the fail line.** `Host::fail` logs
  `member <group> storage write failed (<input|deferred|fault>, wasm N.NMB): <error>` before the abort, whose reason
  is unchanged.
- **Arrival to step, per input** (`Host::reached_step`). Every member call now carries its sender's own clock as it
  left (`x-graft-sent`, which only test installs sent before); an edge request's clock stamp stands in for it.
  `/raft`, `/commit` and `/commit_many` record `[transit, to step]`; `/stats` `inputWait` gives each route's p50,
  p99 and max and the count of CALL_DEADLINE or more, and a `slow input` line names one such input at most once a
  CALL_DEADLINE, with the count it skipped.
- **Rows written per join.** `/stats` `rowsBy`: each statement kind's runs and SQLite rows written in this member's
  input transactions this boot (kept across `?reset`), their sum, and the isolate's rows from every `commit_tx`.
  `run7.sh users` records it per voter before and after, beside `shedBy`, so the step's `do_rows` divides by joins.

`/stats` `memHigh` stays a test-install counter; the alarm line's `mem` is the same counted bytes, read at each step's
end, in every build.

## F334 reproduction, first try (2026-12-07, graft-m7cal, main `2bf22aea`, the lead's GO)

**Stopped before any load, torn down clean.** The chain ran prep to users as planned: 600 users joined in 1,949 s.
At `cal`, the load client's `/start` answered 500 `internal error` on all four tries (14:02:06 to 14:03:20Z), so no
command was sent and no 50/s or 100/s step ran. The EXIT trap tore down; the read-back is empty (scripts, containers,
buckets, queues, secrets, Durable Objects) [measured, `down.out`].

**Why `/start` failed** [measured, Workers Logs of `graft-m7cal-load`]: `/start` sends all 240 clients' `begin` at
once (`Promise.all`), and one refusal fails the whole `/start`. The four tries logged only 9, 8, 18 and 20 of their
240 begins, of which 5, 8, 2 and 1 ended `canceled`; the fourth row's identical call (960 users) logged 267 begins,
all `ok`. Why the begins failed on a fresh namespace is not settled [unverified: no error text beyond the reference].
Fixed
at $0: `/start` now begins the clients 24 at a time, tries each up to 5 times, and names any that never started
(`cal.mjs`, `START_PAR`, `START_TRIES`); `cal.test.mjs` passes (6 of 6, with the workerd run).

**What the users step showed** (the F334 lines, live during setup) [measured]:
- **Rows per join** (`rowsBy`, `users-before` to `users-after`): the leader wrote 484,240 rows for 600 joins, 807 a
  join; each follower about 254,000, 424 a join, about 1,650 a join over the group. The leader's input
  transactions ran 32,990 request inserts for 600 joins, 55 commands a join. Of its rows, `c_consumer_cursor` took
  55,886 (27,943 runs). By statement: request 98,970; `c__digest` and `m__digest` 65,826 each; `c_consumer_cursor`
  55,886; `c__fold`, `c__named`, `m__fold`, `m__named` and `raft_state` 32,913 each; `log` 14,283. So most of a
  join's commands are not the join's own. That about 47 a join are consumer-cursor commits from the leader's alarm
  work is an [inference] from the cursor rows; the users step's cost question is now read against it.
- **Alarm steps:** 2 lines on the leader `repo:196608`, both with inputs flowing: `snap 4536ms [awaits 20 awaited
  4536ms longest 711ms end 0ms inputs 52 rows 44]` and `load 856ms [awaits 10 ... inputs 14]`. No step held the
  member at this load.
- **Slow inputs:** 17 `/raft` inputs with transit 1.0 to 12.2 s and to-step 0 to 51 ms, on system chains and the
  repository's followers; one `tokens:680` leader logged `sync slow: 4664ms` and both its followers then logged
  transit 3.8 s. So a late append here waited before the follower's handler, never inside it.
- **Write failures:** none.

**Cost:** $0.23 on the prefix's meter at its last read during the row (14:07Z; do_rows $0.17, containers $0.09,
do_duration $0.06). The account's whole window from 13:10Z was $0.93, other threads' installs included.

## F334 reproduction, second try (2026-12-07, graft-m7cal, main `a71cdcf0`, the lead's GO)

**Ran both steps and tore down clean; the churn did not reproduce.** `/start` began all 240 clients with no failed
begin (the new response named none). 50/s: 2,259 commands, 46.3 answered a second, no 503. 100/s: 4,371 commands,
97.1 sent and 80.6 answered a second, 333 503s (295 `merge` "the git cache: warming", 31 unanswered, 7 shed). The
group stayed in term 2 throughout, and the leader never changed [measured, `cal.jsonl` `summary.terms`]. Read-back
after teardown is empty; the last read before it was $0.21.

**Alarm steps do not hold the leader at 100/s** [measured, `alarm steps over` lines of `repo:196608#1#f0`]:
- In the 100/s step, 6 lines name 24 steps of 100 ms or more, 16.8 s in all (one alarm 6,805 ms: `hookseq 3993ms`,
  `merge_queue 752ms`, and so on). Every one reads `awaits 0 awaited 0ms` and `end` equal to the step's ms, and the
  member stepped 2,132 inputs during them (`hookseq 3993ms` alone: 608).
- So each step's own body returns at once (the work runs in tasks it spawns), and the step's ms is its end's zero
  timer waiting behind other turns, which here are the inputs. The alarm's CPU in the leader's per-object events
  was 0 to 15 ms per 10 s during the step, against 2.5 to 3.9 s per 10 s for the object as a whole.
- This also reads the fourth row's step times (`activity 2896ms`, `email 2302ms`, ...) differently: `mark` timed the
  same zero timer, so they were queue time, not work the step did [inference: those lines had no `awaits`].

**Follower transit against toStep** [measured, `slow input` lines on `repo:196608`'s followers]:
- 50/s: 7 slow inputs, transit p50 1.04 s, max 1.17 s, to step 0 ms.
- 100/s: 66 slow inputs (39 lines plus 27 they skipped), transit p50 2.7 s, p90 6.3 s, max 9.8 s; to step p50 0 ms,
  max 103 ms. The 45 s after the load: 103 more, transit p50 2.7 s, max 7.2 s.
- Both followers show the same transit at the same moment (15:25:17Z: b 9,580 ms, c 9,753 ms; 15:25:44Z: b 3,191, c
  3,432), so the wait is on the shared sender, the leader, not in either follower's handler.
- It does not follow the leader's `sync()` alone: the leader logged `sync slow` (1 s or more) twice, 1,015 ms at
  15:25:28Z (1,907 statements, 132 KB) and 1,383 ms at 15:26:06Z, while transit stayed at 1 to 10 s throughout. What
  holds a stamped send for seconds (the output gate behind several unconfirmed transactions, or the fetch queue) is
  not measured: the stamp is taken just before the fetch, so transit holds the output gate, the network and the
  callee's input gate together [unverified which].
- **Write failures:** none. No reset, no `mem high`.

**Rows per join** (users step, `rowsBy`): the leader 498,067 rows for 600 joins, 830 a join; the followers 409 and 411.
The leader ran 32,221 commands (54 a join), 27,287 of them consumer-cursor commits (85%). The first try read 807 and
55 a join.

**Cost:** $0.21 on the prefix at the last read before teardown; the load's own window read $0.03 (6,630 commands).

**The 100/s step's `git cache: warming` 503s.** 295 of its 333 503s were `merge` calls the git cache shard refused
while warming (`cal.jsonl` `summary.errors`). They count against the row's answered rate as churn 503s do: of the
97.1 commands a second sent, 80.6 were answered, and the warming refusals are most of the gap [measured].

## F334 send-side instrumentation ($0, 2026-12-07, branch `f334-send`, the lead's ruling 1)

To split the 2.7 s p50 leader-side transit, every member call now also sends:
- `x-graft-queued`: when the sender queued the call (`Host::call`), so `x-graft-sent` minus it is the time the call
  waited between being built and its fetch being issued (the encode and the task's turn);
- `x-graft-gate`: the sender's transactions not yet seen confirmed as the fetch was issued, and the oldest one's age
  (`Host::unconfirmed_txs`; a transaction is seen confirmed once a `sync()` that began after it ends). These are the
  writes the output gate holds that fetch behind.

The callee records both beside transit and to-step (`/stats` `inputWait`: `senderQueued`, `senderGateTxs`,
`senderGateOldest`), and the `slow input` line names them: `transit 2412ms (sender: queued 650ms before its fetch,
gate 3 tx, oldest 2100ms), to step 3ms`. Transit with a short queue wait and an empty gate is the network or the
callee's input gate; transit that tracks the gate's oldest age is the output gate.

## F334 row (3): the fourth row's shape with the send-side headers (2026-12-07, graft-m7cal, main `882b3e7c`, the lead's GO)

960 users, 50:45, 100:45, 200:45 and 300:30 per second, standard-4, deleteMerged on, STOP 8, CAL_STOP_LOAD 7, torn
down on exit. Raw: `tests/m7/raw/bf62-f334c/` (`cal.jsonl`, the samples, `shedby.jsonl`, every `repo:196608` line in
`lines.jsonl`, and `poll.jsonl.gz`: each voter's role, term and `/stats?summary=1&reset=1` raft `inputWait` every
10 s, so each read covers the 10 s before it). The orb's clock ran 64 s ahead of Cloudflare's; every time below is
Cloudflare's, and the steps are the load samples' own: 50/s 17:33:31Z, 100/s 17:34:16Z, 200/s 17:35:01Z, 300/s
17:35:46Z to 17:36:16Z.

**The first try stopped at `install`** (try5c): the genesis POST answered an empty 404, and the edge's Workers Logs
hold no POST in that minute, only `/_bed/fault` and `/api/v3/meta` (200) [measured]. It was torn down at $0 with an
empty read-back, and the second try, from the same commit, installed at once [measured]. Not explained [unverified].

**The churn reproduced.** The group went from term 2 to term 10 [measured, the poll and `summary.terms`]:

| Step | Terms | Logged causes |
| --- | --- | --- |
| 50/s | 2 | none |
| 100/s | 2, 3 | 17:34:38Z site a `StepDown { CommitErrors { (1, 7, 3), (2, 6, 3) } }` |
| 200/s | 4, 5, 6 | none logged (no line names a withhold) |
| 300/s | 6, 7, 8 | 17:35:59Z site c reset: "isolate exceeded its memory limit" at wasm 70.7 MB |
| tail | 8, 9, 10 | site a `StepDown CommitErrors` at 17:36:12Z and 17:36:21Z; site b `TransferStarted { to: 0, why: Home }` at 17:36:35Z |

**Transit split** [measured, the followers' `slow input raft` lines: inputs that took 1 s or more; ms]:

| Step | Inputs | Transit p50/p90/max | Gate oldest p50/p90/max | Remainder p50/p90/max |
| --- | --- | --- | --- | --- |
| 50/s | 39 | 1,430 / 3,114 / 3,481 | 113 / 1,000 / 1,923 | 1,230 / 2,753 / 3,477 |
| 100/s | 45 | 2,733 / 4,356 / 6,581 | 657 / 4,655 / 6,387 | 1,003 / 4,271 / 5,760 |
| 200/s | 24 | 3,171 / 11,203 / 11,456 | 1,823 / 5,739 / 7,566 | 1,740 / 8,493 / 11,418 |
| 300/s | 25 | 2,460 / 5,724 / 8,043 | 998 / 6,537 / 7,646 | 1,474 / 4,726 / 6,430 |
| tail | 38 | 1,851 / 3,545 / 9,476 | 346 / 1,325 / 2,639 | 1,546 / 3,476 / 9,476 |

The remainder is transit less the gate's oldest age, floored at 0. `queued` was 0 ms on every input in every step,
in the lines and in every 10 s read. Over all of each follower's raft inputs (the poll), the median 10 s p50 of
transit was 992, 2,082, 2,512 and 2,711 ms by step, of the gate's oldest age 310, 450, 2,351 and 6,416 ms, and of the
gate's count 44, 59, 845 and 1,522 transactions.

- **Neither the sender's queue nor its output gate tracks transit; the remainder does.** During the churn (17:34:46Z
  to 17:37:05Z, 104 slow inputs) transit's correlation with the gate's oldest age is 0.02, with the gate's count
  0.16, and with the remainder 0.88. The gate's oldest age covers at least the whole transit on only 24 of the load's
  133 slow inputs, and 38% of the churn's summed transit [measured].
- **The remainder is on the sender's side.** In 51 pairs of one sender's call, the same gate value reaching both
  followers, transit differed by p50 100 ms and at most 951 ms, against a pair's transit p50 of 2,658 ms [measured].
  So neither follower's input gate holds it.
- **Even the calm step has it:** at 50/s, with no term change, 39 inputs took 1.4 to 3.5 s and their gate was small.
- **What is left for the remainder** [inference; not yet split]:
  - (a) The runtime's fetch queue. An invocation may have six fetches waiting for response headers, and a seventh
    waits (`developers.cloudflare.com/workers/platform/limits`, "Simultaneous open connections"). A follower's raft
    answer comes back only after its own step and sync, and the leader has calls open to two followers plus reads
    and edges.
  - (b) The network.
  - (c) The sender's clock. `Date.now()` advances only at I/O (`developers.cloudflare.com/workers/runtime-apis/performance`),
    so `SENT` is the sender's last I/O time. A long synchronous stretch before the fetch reads as transit, and the
    same rule makes `queued` and the gate's ages lower bounds: 7 inputs carried 500 or more unconfirmed transactions
    whose oldest read under 200 ms.

**503s by reason** [measured, `cal.jsonl` `refused`]. "Tier rows did not answer" (the leader answered or every member
was asked) made up most of them, then "no outcome: … missed" and "no leader". `merge` answered 503 only 3 times,
all at 50/s, and no "git cache: warming" error is among the summary's errors this time.

| Step | Sent/s | Answered/s | 503s | Unanswered | Shed | Other | No leader |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 50/s | 50.3 | 46.0 | 60 | 28 | 18 | 9 | 5 |
| 100/s | 96.0 | 42.6 | 2,342 | 1,131 | 836 | 297 | 78 |
| 200/s | 55.4 (6,393 skipped) | 9.6 | 1,983 | 983 | 851 | 149 | 0 |
| 300/s | 88.7 (6,288 skipped) | 37.6 | 1,318 | 518 | 800 | 0 | 0 |

At 200/s the followers' sheds were site 2's `unanswered` 1,822, `forgot` 968, `readsMax` 392 and `late` 66, and site
0's `forgot` 387 and `unanswered` 238 [measured, `gates`].

**Alarm lines** [measured, `alarm steps over` and `alarm slow over` on `repo:196608`]:

| Step | Runs over 500 ms (max) | Steps of 100 ms or more | Their ms | Awaits (ms) | Inputs stepped during them |
| --- | --- | --- | --- | --- | --- |
| 50/s | 1 (2,927) | 5 | 2,811 | 0 (0) | 348 |
| 100/s | 4 (11,607) | 22 | 25,437 | 1 (0) | 3,513 |
| 200/s | 2 (11,640) | 11 | 12,099 | 2 (82) | 3,111 |
| 300/s | 2 (9,363) | 10 | 17,459 | 1 (0) | 5,796 |

As in the second try, the steps await nothing and the member steps inputs throughout them, so a step's ms is the
zero timer queued behind inputs. The longest were `hookseq` 4,071, `repo_audit` 5,230, `load` 6,506 (site c, 661
inputs, `mem 16.9MB` four seconds before its reset) and `merge_queue` 6,097 ms.

**Write failures and resets** [measured]:
- One write failed: site c's input transaction at 17:35:59Z, when its isolate went over the memory limit and was
  reset at wasm 70.7 MB.
- The leader logged `sync slow` six times, from 1,055 to 2,736 ms, on transactions of 9 to 1,855 statements (up to
  120 KB).

**Cost** [measured]:
- The last read before teardown was $3.0: $0.83 before the load, $0.82 for the load, 11,740 commands.
- The read-back after teardown was empty on both tries, and the first try cost $0.

## F334 remainder split ($0, 2026-12-07, branch `f334-split`, the lead's rulings 1 and 2)

**Suspect (a), the six-connection queue, does not hold member calls in local workerd** [measured, workerd
1.20261023.1 under wrangler dev; the bed was a scratch Worker of two Durable Object classes and a local HTTP server that
answers after 1 s]:
- The caller object issued 12 or 14 plain `fetch()` calls at once. The first 7 ended at 1.01 s and the rest at 2.02 s,
  so the runtime held the calls past six [measured]. The six of the limit plus one more ran together, which is close
  to the documented limit (`developers.cloudflare.com/workers/platform/limits`, "Simultaneous open connections").
- 24 stub fetches to 24 objects of a bound class, each answering after 1 s, all ended between 1.005 and 1.049 s;
  24 to one object ended between 1.003 and 1.046 s. With 8 plain fetches and 4 stub fetches mixed, only the eleventh
  plain-or-stub call waited: 11 ended at 1.0 s and one at 2.0 s.
- So a stub fetch does not wait behind six others, and stub fetches do not push a plain fetch into the queue unless
  six plain ones already wait. graft-m7cal's sites link by binding (`SiteLink::Binding`, `sites.json`), so every
  member call there is a stub fetch.
- Only the ring link (`SiteLink::Https`) and the `insights`, `hookseq` and `search` outbound calls use plain
  `fetch()`; none of them run on a member's append path. On this evidence (a) does not explain the remainder unless
  Cloudflare's runtime counts stub fetches where local workerd does not [unverified on Cloudflare].

**Row (3)'s callee logs already split part of it** [measured, every `/raft` event of `repo:196608`'s followers in the
row's saved Workers Logs, 3,249 events]:
- Each event carries its request's headers and wall time. Its timestamp less its wall less `x-graft-sent` is the
  sender's `SENT` to the callee's handler start, in the callee's clock.
- Before the load, at idle and through `users`, that was p50 130 ms, p90 187 ms (3,225 calls).
- Through the load the saved logs hold only 24 of the followers' `/raft` events, because Workers Logs keeps 2,000 a
  minute and the `/read`, `/commit` and `/suspect` events filled it. Those 24 read -717 to 2,211 ms, p50 815 ms. A
  negative value cannot be network time; it is a sender clock behind the callee's, which is what a `SENT` frozen at
  the sender's last I/O reads [inference].
- `x-graft-queued` equals `x-graft-sent` on all 25,926 member `/raft` calls in the logs: no await separates the
  queuing from the stamp, so `queued` was 0 by construction, and the sender's clock did not move between them.

**What this branch adds**, on test installs, to split the rest on the next row:
- `x-graft-turn`: before reading `SENT`, `call_peer` awaits a zero timer and sends its wait. The clock then reads a
  fresh I/O time, so `SENT` is when the fetch left, and `turn` is the turns queued ahead of it. `queued` now ends
  where the turn began.
- `x-graft-open`, as `binding,ring`: the sender's other member and registry calls whose response had not arrived as
  this one left (`graftyard_lookup::ring::open_calls`, every `Link` call in the isolate).
- `/stats` `inputWait` adds `senderTurn` and `senderOpen`. The `slow input` line reads, for example,
  `transit 2412ms (sender: queued 250ms before its fetch, gate 3 tx, oldest 2100ms, turn 400ms, open 5+2)`.
- Product builds send `open` but take no zero timer, so the send timing of a product build does not change.

How the next row reads them:
- A large `turn` with a small transit: the sender's own turn queue held the send, and the old `SENT` hid it.
- A large transit with a small `turn` and `open` under 6: the network or the callee's input gate.
- A large transit with `open` at 6 or more: the connection queue after all.

**Site c's reset at wasm 70.7 MB is part of F334, not a separate question** [measured, unless marked]:
- **Timing.** Site c became leader of term 7 at about 17:35:56Z, during the churn, and was reset at 17:35:59Z with
  "Durable Object's isolate exceeded its memory limit and was reset". It is the same shape as the fourth row's site b,
  which was reset twice while leading, at term 6.
- **Wasm memory.** The alarm line just before it shows wasm memory going from 56.8 to 70.7 MB during the 6.5 s `load`
  step, while the member stepped 2,211 inputs. The counted bytes (call bodies, read answers, learner holds, the log)
  were 0.9 MB at the step's end, 16.9 MB at the `split` step's end before it, and no `mem high` line was logged.
- **Open requests.** From the object's Workers Logs events (start = timestamp less wall), it held up to 978 open
  requests at 17:35:48Z: 396 `/commit`, 357 `/read`, 174 `/outcome_by_request` and 41 `/suspect`. Before the reset it
  still held 283 `/commit` (17:35:55Z) and 339 requests in all (17:35:58Z). 101 `/commit` handlers ended `canceled`
  after 6 to 10 s, and the 41 requests open at the reset ended `aborted`.
- **What held the memory** [inference]: 128 MB less 70.7 MB of wasm is JavaScript heap. Nothing measures it, but the
  only thing that grew is the requests open against a member that had just taken the lead, since edges retry 503s
  onto whichever member leads.
- **Cause, so the same entry:** the churn's own backlog, at the member that becomes leader. This is part of F334, and
  no F335 is taken.
- **What would split it:** a count of the open handlers and their bytes in the `mem high` line.

**The install retry** (the lead's ruling): run7.sh's `install` step tries once more, after 20 s, when the edge answers
an empty 404. It retries on that answer only, and takes the CLI's "already installed" as success. A stub run of the
loop took the retry on the 404 and passed on the second answer. The first-try 404 itself is in "F334 row (3)" above
and is not chased further unless it recurs.

## F334 row (4): turn, gate and open split at 100/s (2026-12-07, graft-m7cal, branch `f334-row4`, the lead's GO)

960 users, `CAL_STEPS=50:45,100:90`, standard-4, STOP 8, CAL_STOP_LOAD 7, torn down on exit. The build is main
`48b44b99` plus `f334-row4`: the slow-input line at most once a 100 ms per member with a count of the lines it
skipped, and an `open high N` line with the open handlers by route at 200 and each 200 more. Raw:
`tests/m7/raw/bf62-f334d/` (`cal.jsonl`, the samples, `shedby.jsonl`, `spend.log`, `marks.log`, the read-back in
`down.txt`, every `repo:196608` line in `lines.jsonl`, and `poll.jsonl.gz`: each voter's role, term and raft
`inputWait` every 10 s). Every time is Cloudflare's (the orb ran about 63 s ahead): 50/s 20:25:45Z, 100/s 20:26:30Z
to 20:28:00Z.

**Terms** [measured, `summary.terms` 2, 3, 4, all in the 100/s step]:
- Site a stepped down on commit errors at 20:27:18Z.
- Site b led term 3 and stepped down on commit errors at 20:27:32Z and 20:27:44Z.
- Site a led term 4 from about 20:27:55Z.

**Transit split** [measured, the followers' slow-input lines of 1 s or more]. Total is `turn` plus transit (the old
transit); rest is transit less the gate's oldest unconfirmed transaction, floored at 0. Values are p50/p90/max in ms;
each correlation is against total.

| Window | Lines (skipped) | Total | Turn | Gate oldest | Open binding | Rest |
| --- | --- | --- | --- | --- | --- | --- |
| 100/s calm, 20:26:30 to 20:27:20Z | 81 (39) | 3168/3760/4388 (0.89 transit) | 112/1139/2164 (0.69) | 685/2001/2558 (0.44) | 185/536/1088 (0.37) | 1808/3477/4022 (0.41) |
| 100/s churn, 20:27:20 to 20:28:00Z | 119 (159) | 1997/4292/12444 (0.97 transit) | 0/0/2214 (0.31) | 1726/8334/10586 (-0.02) | 528/1188/2040 (0.16) | 342/2430/12232 (0.65) |
| Tail, after 20:28:00Z | 84 | 1554/3378/4252 | 0/244/1112 (0.64) | 299/1632/2390 (0.46) | | 1186/2882/3877 (0.74) |

- `open` ring was 0 on every line; the sites link by binding.
- At 50/s only 2 lines reached 1 s; the poll read follower transit p50 336 to 633 ms and turn 0.
- Where one call reached both followers (61 pairs), their transits differed by p50 111 ms, p90 190 ms, max 236 ms.

**Neither open nor the gate tracks transit** [measured, 100/s]:
- Transit p50 by open binding calls: 0 to 100 open 2842 ms, 100 to 300 2582 ms, 300 to 600 2907 ms, 600 and more
  2489 ms. Binding calls reached 2,040 open, far past six, with transit flat; this matches "F334 remainder split":
  stub fetches are not held by the six-connection limit, now on Cloudflare too.
- Transit p50 by gate oldest: 0 to 500 ms 2812 ms, 500 to 2000 ms 2842 ms, 2000 ms and more 2410 ms.
- So in the churn neither turn, gate nor open tracks transit; the rest does (0.65).

**Where the rest sits** [inference, not yet measured]: the delay is after the fetch is issued, on the leader's side,
since both followers see the same transit within about 0.1 s. The candidate is the leader's own backlog of open
inbound handlers. Site a's `open high` lines read 600 at 20:26:41Z, 1,400 at 20:26:54Z (`/outcome` 780, `/commit` 580,
`/outcome_by_request` 31, `/raft` 8) and 800 at 20:27:14Z [measured]; whether transit follows that count call by call
is not logged [unverified].

**503s** [measured, `summary.errors` and `shedby.jsonl`]:
- 50/s: none.
- 100/s: 941 in all: 440 unanswered, 295 shed, 206 `merge` "the git cache: warming".
- The 100/s rate: sent 83.6/s, answered 64.5/s, 1,363 skipped.
- Follower sheds: site 1 216 unanswered, site 2 283 unanswered.

**Resets** [measured]: none. No "storage write failed" and no "exceeded its memory limit" line in the load window.
- Followers logged `open high 200: /read 200` repeatedly.
- Site b, as the new leader, logged `/commit 289, /read 111` at 20:27:24Z; site a logged `/commit 399` at 20:27:48Z.
- Alarm slow lines reached 8154 ms; `sync` slow lines were 1745 ms (1,500 statements) at 20:26:46Z and two of 1000 ms.

**Cost** [measured, `spend.log`, `down.txt`]:
- $3.77 at the last read before teardown; $2.32 before the load; the load $1.12 for 9,763 commands.
- The read-back after teardown is empty, and no graft-m7cal script remains.
- The `users` step cost about $2.3, against $0.75 in row (3); the spend jumped between 20:03 and 20:12Z (do_rows
  $0.35 to $1.37). `repo:196608`'s rows written during `users` match row (3) (leader 832k against 810k), so the extra
  is not that chain [measured]. What wrote the rest is not known: the saved logs keep 2,000 events a minute
  [unverified].

**Next, at $0:** each member call also carries its sender's open inbound handlers (for example `x-graft-inbound`),
so the slow-input line can test the leader's inbound backlog against transit call by call.

## F334 row (5): the leader's inbound backlog against transit (2026-12-07, graft-m7cal, branch `f334-inbound`, the lead's GO)

960 users, `CAL_STEPS=50:45,100:90`, standard-4, STOP 6, CAL_STOP_LOAD 5, torn down on exit. The build is main
`5cfde584` plus `f334-inbound`:
- each member call carries `x-graft-inbound`, the sender's own open handlers as it left;
- the slow-input line ends with the callee's own open handlers (`N open here`);
- `/stats` `inputWait` adds `senderInbound` and `hereOpen`;
- `run7.sh logs` saves Durable Object usage by class and minute before the teardown (`tests/m7/wp4/docost.py`).

Raw: `tests/m7/raw/bf62-f334e/`. It holds the same files as row (4), plus `docost.jsonl` and `docost.txt`. Every time
below is Cloudflare's (the orb ran 63 s ahead), and t is seconds from the first load sample at 23:20:14Z: 50/s from
t 0, 100/s from t 45 to t 135.

**Terms** [measured, `summary.terms` 2 to 7, the poll]:
- Site a led term 2 until about t 110.
- After that, terms 3 to 7 came about one every 10 s: sites b, c, a, c, and then b.
- Site a, leading term 5, was reset at 23:22:49Z (t 155) with "exceeded its memory limit". Its wasm memory had reached
  116.9 MB at 23:21:49Z, and its `open high` lines peaked at 1,400 (`/outcome` 817, `/commit` 583) at 23:21:38Z.
- One "storage write failed" followed at 23:22:54Z.

**Before the churn, transit follows the leader's inbound backlog** [measured]:
- **The poll.** It covers every follower `/raft` input over 22 windows of 10 s in term 2. Follower transit p50 rose
  from 90 ms, with the leader at 3 open handlers, to 2,869 ms with the leader at 1,226. The correlation of transit
  p50 with `senderInbound` p50 is 0.91, and with the follower's own open handlers 0.86.
- **The slow-input lines** in the 100/s step before the churn (t 45 to 103, 83 lines, all of them 1 s or more). Transit
  p50 by the sender's inbound handlers: 200 to 600 handlers 1,416 ms; 600 to 1,000 handlers 2,503 ms; 1,000 and more
  2,852 ms. Over those lines, turn, gate oldest and open calls correlate with transit at 0.19, 0.06 and 0.18.
- **The followers' saved `/raft` events**, which carry every header (no 1 s floor):
  - At idle: 3,564 calls, transit p50 97 ms, inbound 0 to 2.
  - In the 100/s step before the churn: only 7 calls, because Workers Logs keeps 2,000 events a minute and that step
    filled it. Those 7 read inbound 600 to 971 and transit 1.8 to 2.7 s.
- **What this does not show** [unverified]: whether the backlog itself delays the sends, or whether both follow one
  saturated isolate. The leader held up to 1,400 open handlers, and an isolate that runs that many handlers also runs
  its sends late.

**In the churn, the backlog does not explain transit** [measured, t 103 to 135, 67 slow-input lines plus 91 skipped]:
- Transit's correlation with inbound is -0.12, with turn -0.06, and with gate oldest -0.06. Calls sent with fewer
  than 200 inbound handlers still had transit p50 3,065 ms.
- The new leader of term 4 (site c, t 123 to 125) logged 9 sends with only 15 to 28 inbound handlers each. Their turn
  was 1.7 to 2.9 s and their transit 2.6 to 4.0 s, and turn plus transit was 5.3 to 5.5 s on every one of them. The
  sender held 368 to 390 unconfirmed transactions, the oldest 1.7 s old.
- So all 9 sends were queued during one stall of about 5 s and arrived together [inference]. Whether the output gate
  behind that leader's storage confirms or something else in its isolate held them is not split [unverified].

**503s** [measured]:
- 50/s: none.
- 100/s: 2,573 in all. By reason: 1,414 unanswered, 348 no leader, 310 shed, 500 other (226 of the other are
  `no outcome: ... missed`), and 1 tierOff. No `merge` warming this time.
- The 100/s rate: sent 83.3/s, answered 50.1/s, 1,396 skipped.
- Follower sheds: site 1 19 unanswered; site 2 97 unanswered and 79 late.

**The `users` step's cost is not an extra; row (3)'s meter lagged** [measured, unless marked]:
- **What `users` cost in every 960-user row:** try4b $2.16, row (4) $2.30, row (5) $2.21. A 900-user try cost $2.09.
- **Row (3)'s $0.75 was a lag.** Its meter read $0.09 at 17:30Z, two minutes before its load. It then rose to $2.87
  by 17:38Z, while its load cost $0.82. So about $1.3 of the `users` step arrived on the meter after the load had
  begun [inference: the account's analytics reported late].
- **What `users` buys** (row (5), 22:33 to 23:19Z, `docost.jsonl`, priced as `acctcost.py` prices it): $2.40 in
  Durable Objects.
  - Rows written: 1.57 M, $1.57. Duration $0.52, requests $0.30, reads $0.006.
  - By class: Member $2.18 (site b $0.91, site a $0.75, site c $0.52), Registry $0.21.
  - The rows come from about 4,000 small Member objects, at 1 to 100 rows each per 10 minutes (the users' own groups).
    The chain's three voters wrote 39k of 357k in the first 10 minutes. The rate held at $0.05 to $0.06 a minute for
    all 46 minutes.
- So a row of this shape costs $3.6 to $3.8, not about $3: about $2.2 for `users` and $1.1 for the load.

**Cost** [measured]:
- $3.62 at the last read before teardown; $2.27 before the load; the load $1.13 for 9,742 commands.
- The read-back after teardown is empty.

## F334 row (6): the inbound bound at 100/s (2026-12-08, graft-m7cal, main `ccffe43b` plus `8a116544`, the lead's GO)

960 users, `CAL_STEPS=50:45,100:90`, standard-4, STOP 6, CAL_STOP_LOAD 5, torn down on exit. The build is main
`ccffe43b` (`inbound-bound` built, `decisions/DECISIONS.md`) plus `8a116544`, which only moves a test-faults function
above a test module. run7's edge-first check passed twice on the deployed edge, inside `install` and after `ops`.
Raw: `tests/m7/raw/bf62-f334f/`:
- `poll.jsonl.gz`: each voter's `/stats?summary=1` every 10 s, with `clientBound` and wasm;
- `lines.jsonl`: the sites' log lines from 03:51:30 to 03:55:30Z, read by message, so the 2,000 events a minute that
  capped `run7.sh logs` did not drop them;
- the rest as in row (5).

Every time below is Cloudflare's, about 63 s behind the orb's (the poll's and `watch`'s). By the load's own samples,
50/s ran from 03:51:13Z and 100/s from 03:51:58 to 03:53:43Z.

**The group held term 2 through both steps, and no member reset** [measured]:
- The poll and the load's `watch` read term 2 on every sample. The summary's `terms` is `[2]`.
- No `exceeded`, `storage write failed` or memory reset in any site's log. Site b's `aborted` outcomes are the
  users' own groups' `/retire`s before the load. Rows (3) to (5) changed term 5 to 9 times at this rate.

**The bound held the leader's new commands to its limit, but not its open handlers; the peak wasm was 94.9 MB** [measured]:
- The leader (site a) shed from 03:52:04Z, 6 s into 100/s, by its first `inbound shed` line: 264 client handlers at
  limit 256. It shed nothing at 50/s.
- At 100/s the limit followed the drain from 256 to 592 (drain 103 to 296 client calls a second). At each 10 s sample
  the open client handlers read 212 to 611, at most 23 over the limit (279 at 256, 611 at 592, 356 at 333).
- The bound caps what it admits, not what is open. `/outcome`, `/outcome_by_request` and `/raft` count but are never
  refused, and the limit falls as the drain falls, so the open count passes it. The 10 s peaks (`high`) read 288 to
  832, and 832 (03:52:55Z) is over INBOUND_MAX (640). So INBOUND_MAX does not bound the leader's memory by itself
  [measured: peak 832 against 640]. It held memory on this row; a slower drain could leave more open.
- The `open high` lines peaked at 800 (`/outcome` 401, `/commit` 398), against row (5)'s 1,400. `/outcome` is not
  refused, and at 03:52:12Z it was 293 of 400 open.
- Wasm: the leader 94.9 MB at 03:53:15Z, the followers 38.2 and 39.8 MB. Row (5)'s leader reached 116.9 MB and was
  reset. 94.9 MB is under the design's "near 100 MB" with 832 client handlers at the peak, about 68 KB a handler over
  the followers' 38 MB [inference], inside the design's 100 KB.
- The followers never reached their limit (open at most 121, limit 256) and shed nothing.

**Sheds against what the clients saw** [measured]:
- The leader's `clientBound.shed` counter: 29,085 in all, every one at site a. Its log lines name 26,579 (64 of 65
  lines are `/commit`, 1 `/read`). The rest fell between the last line and the step's end.
- The clients saw, at 100/s: 3,838 503s and no 429 (11,778 calls). By text:
  - 3,126 "the group's leader shed the command; retry" (`api::commit_failed`, `Retry-After: 1`);
  - 684 "the repository's group has no leader; retry";
  - 33 shed tier reads.
- At 50/s, 5 503s, all shed tier reads, none from the bound.
- **The "no leader" 503s are the bound's too, under the wrong text** [measured: the edge's log for each names a
  `git/refs` POST or PATCH; the term never changed]. `agents::write_ref` and `api::delete_ref` answered every
  `CommitFail` but a refusal as "no leader", Retry-After 5, so a ref write's exhausted shed fell through. Fixed on
  `f334-bound-row`: both now answer `commit_failed`'s shapes.
- So about 3,810 of the 3,838 503s were the bound's, each after four resends to the same leader. No client was an
  Agent, so none got 429.
- 29,085 sheds for about 3,810 client 503s is about 7.6 sheds per failed write: the 4 resends, and each successful
  write after one to three sheds [inference].
- Offered 98.7/s, answered 53.6/s. Row (5) answered 50.1/s with 2,573 503s and 1,396 skipped; this row skipped none.
- 3,838 503s in 90 s is 4.3% of the calls at 100/s, so the design's second flip (more than 1% refused while the
  leader stays under 80 MB and 500 ms of transit) does not apply: its wasm was over 80 MB and its transit over 1 s.

**Follower transit did not fall: the design's first flip is met** [measured]:
- The flip: "if the row after the build holds the leader's open client handlers under the limit and follower transit
  still passes `CALL_DEADLINE` at p50, the backlog was not what delayed the sends".
- At 50/s, follower transit p50 was 369 to 495 ms.
- At 100/s it was 1,330 to 2,985 ms on every 10 s sample after 03:52:05Z, with the leader under its limit. It fell
  to 501 to 623 ms within 10 s of the load's end.
- Transit p50 against the leader's client-handler peak, over 15 samples: correlation 0.92. So transit follows the
  leader's load. With the bound shedding, it stays past `CALL_DEADLINE` at 212 to 611 client handlers open. Row (5)
  read 2.9 s at 1,226.
- The slow-input lines (197 from both followers, all at 1 s or more; transit p50 1,943 ms, max 4,012 ms) correlate
  with the sender's `inbound` at 0.56, its worst loop lag at 0.56, its zero-timer turn at 0.41, its gate's oldest
  transaction at 0.24, and its oldest pending `sync()` at -0.03.

**No churn-phase stall recurred, but the split already reads the slow sends** [measured]:
- With no term change there was no new-leader stall to split.
- **Storage:** only 10 of 197 slow sends had a `sync()` pending as they left, at most 1,281 ms. The last finished
  `sync()` took 47 ms at p50 (max 1,182 ms). The leader logged two `confirm slow` lines (03:52:55 and 03:53:12Z, the
  second 1,564 statements, 74,303 B) and one `sync slow` of 1,182 ms.
- **The isolate:** 50 of 197 slow sends left with the leader's worst loop lag of the last second at 500 ms or more, up
  to 3,077 ms. The worst transit (3.9 to 4.0 s, both followers, 03:53:20Z) left at a lag of 674 ms with 0 ticks in the
  ms since the last send. The leader's alarm logged `family` steps of 1.4 to 4.7 s from 03:52:20 to 03:53:09Z; the
  second reproduction read such steps as queue time behind other turns, not alarm work.
- So the leader's slow sends read as a busy isolate, not storage. Its loop lags and goes ticks without waking, while
  its confirms stay quick [inference from the headers; `x-graft-cpu` counts ticker wakes, not CPU].

**Cost** [measured]:
- $3.99 at the last read before teardown (04:11:49Z): $2.22 before the load, the load $0.99 for 11,129 commands.
- Durable Objects by class (`docost.txt`): $3.66, Member $3.22.
- The read-back after teardown is empty.

## F334 leader drain: where the leader's time goes per command (row (6), $0, 2026-12-08, the lead's ask)

**Answer.** The row (6) leader drained 72 answered write calls a second at 50/s and 83 at 100/s, so doubling the
offered load added 15%. It was not short of CPU: 271 and 336 ms of CPU a second, about a third of one core. The extra
load went into calls held open. The leader's mean open client handlers rose from about 50 to about 380, and follower
transit rose with them, at 102 ms + 4.7 ms per open handler (r 0.97). Entries fell from about 4.6 a second to 1 to 2,
each carrying more commands [measured]. So the drain at 100/s is set by the round, which grows with what the leader
holds open, not by work per command [inference]. Raw: `tests/m7/raw/bf62-f334f/leader-events.jsonl.gz` (every
Workers Logs invocation of the leader's object from 03:50:50 to 03:54:00Z, with its `webhooks cursor` lines, pulled by
`tests/m7/wp4/doev.py` after teardown). Split: `tests/m7/wp4/drain.py`.

**Workers Logs kept every invocation; the first pull deduplicated them away** [measured]:
- `doev.py` first kept one event per `$metadata.id`, which is not unique per event, and kept 5,501 of the leader's
  44,916 invocations from 03:51:58 to 03:53:43Z. Keyed by request id, event type and timestamp, the pull matches a
  Workers Logs `sum` over the same window: 35,841 ms of CPU both ways.
- Against the member's own counters, the events hold 32,004 client `/commit`s for 36,423 admitted or shed, and 3,187
  `/raft`s for 3,071, within the 10 s poll windows' alignment.
- Workers Logs keeps each invocation's `cpuTimeMs` and `wallTimeMs`, readable after teardown. Nothing in the isolate
  reads CPU (`decisions/DECISIONS.md`, "`inbound-bound`", As built).

**By route, per answered write call** (`drain.py`; 50/s from 03:51:13Z, 100/s from 03:51:58 to 03:53:28Z, before the
load's tail) [measured]:

| Route | 50/s: CPU ms a call | Share | Mean open | 100/s: CPU ms a call | Share | Mean open |
| --- | --- | --- | --- | --- | --- | --- |
| client `/commit` (admitted and shed) | 1.79 | 48% | 49 | 2.29 | 57% | 147 |
| `/raft` (follower replies) | 0.97 | 26% | 1 | 0.78 | 19% | 3 |
| `/outcome`, `/outcome_by_request` | 0.07 | 2% | 0 | 0.46 | 11% | 227 |
| reads (`/read`, `/entries`) | 0.75 | 20% | 1 | 0.28 | 6% | 0 |
| alarm (the consumers) | 0.14 | 4% | 1 | 0.14 | 3% | 1 |
| member `/commit` (other site scripts) | 0.01 | 0% | 0 | 0.04 | 1% | 0 |
| all | 3.75 | | about 52 | 4.04 | | about 380 |

- Answered write calls: 72.3 a second at 50/s (49.2 harness commands), 83.1 at 100/s (56.0). Each call is one member
  command, about 1.5 a harness command.
- A shed `/commit` cost 0.02 ms of CPU, so 3.9 sheds per answered call at 100/s added under 2% of the leader's CPU.
- `/outcome` calls rose from 0.05 to 1.08 per answered call. They are commands held past `COMMIT_HOLD`, so they follow
  the round.
- The leader's CPU per second: p50 288 and p90 381 ms at 50/s; p50 324 and p90 591 ms at 100/s, at most 928 ms.
  Invocations of 50 ms or more carried 5% of it at 50/s and 55% at 100/s, the longest 656 ms (a client `/commit`).
- The hook cursor's read index moved 4.6 entries a second at 50/s, and 1.1 at 100/s while its lag grew from 2.3 to
  21.9 s, so 1.1 is a floor. A follower's `/raft` inputs fell from 4.3 to 5.0 a second to 0.9 to 2.0 in six of nine
  10 s samples at 100/s.

**By step, what the data settles and what it does not**:
- **Append and confirm** are not the limit: the last finished `sync()` was p50 47 ms, and 10 of 197 slow sends had one
  pending ("F334 row (6)").
- **The outcome fan-out** is the held calls: 11% of CPU and 60% of the open handlers at 100/s, almost none at 50/s.
- **Consumer cursor commits** are not a route: the leader's consumers commit through `activity::commit_here` and
  `hookseq::commit_cursor`, an input in its own isolate, so their CPU falls in whatever invocation runs them. In
  `users` the leader took 0.85 cursor commands an entry (43,907 for 51,880 entries, `shedby.jsonl`). At that ratio,
  1.1 to 4.6 entries a second is about 1 to 4 cursor commands a second, 2 to 5% of the commands at 72 to 83 calls a
  second [inference]. The alarm that runs the consumers is 3 to 4% of CPU [measured].
- **Reads served** are 6% of CPU at 100/s.
- **Decide** runs inside the `/commit` and `/raft` inputs that cut an entry. No per-step timing was polled, so decide,
  render and apply are not split from each other [unverified].

**What limits the drain** [inference unless marked]:
- Not CPU: a third of a core, and the CPU per call rose 8% when the offered load doubled.
- The round: entries a second fell by half or more while commands an entry rose, and the answered rate barely moved.
- The round follows the open handlers: transit = 102 ms + 4.74 ms × the leader's open inbound handlers, r 0.97 over
  600 follower samples; against the output gate's oldest transaction, r 0.10 [measured].
- That is a correlation. Both follow the offered load, so whether the held calls slow the sends, or a third cause slows
  both, this row does not settle. The loop lagged up to 3 s with CPU at a third of a core, so what holds the turns is
  not CPU that Workers bills.

## F334 row (7): the work split, and a leader that drained 152 calls a second (2026-12-08, graft-m7cal, branch `f334-ab` `8ef60df3`, the lead's GO)

**Answer.** The A/B half did not run. Before the load, `fitSteps` priced the three planned steps at USD_PER_M ($189 a
million) and projected $5.99 against CAL_STOP_LOAD 5.2, so it kept `50:45,100:90` and dropped the hold step
(`cal.jsonl`'s `fit`). The poll's knob stayed `hold=off` through the load, so whether the held calls slow the round is
still open. The row did split the leader's CPU per call into its member work: at 100/s, rendering replies is about 20%,
applying entries about 10%, deciding commands about 6%, and the rest, about 60%, is request handling with no member
work in it [measured]. The same build drained 152 answered write calls a second at 100/s, against row (6)'s 83, on 364
ms of CPU a second (2.40 ms a call) [measured]. Raw: `tests/m7/raw/bf62-f334g/`. Split: `tests/m7/wp4/drain.py` and
`tests/m7/wp4/worksplit.py`.

960 users, `CAL_STEPS=50:45,100:90,100:90` (kept `50:45,100:90`), standard-4, STOP 6, CAL_STOP_LOAD 5.2, torn down on
exit. The build is main `fdbbac7f` plus `8ef60df3` (the work lines and the knob, test installs). The row's last read
was $4.11 at 10:11:28Z, and teardown read back nothing left. The load cost $1.27, $114 a million commands. Times
below are Cloudflare's, 61.7 s behind the orb's by the tools edge's `Date` header. By the load's samples, 50/s ran
from 09:52:05Z and 100/s from 09:52:50 to 09:54:20Z. The group held term 2 and no voter reset.

- `poll.jsonl.gz`: `abpoll.mjs`'s 10 s reads of every voter's `/stats?summary=1&reset=1`, with the round's
  percentiles, its clock offset and its switch time;
- `leader-events.jsonl.gz`: every Workers Logs invocation of the leader's object (site a) from 09:51:30 to
  09:55:40Z, 50,249 events with none capped (`doev.py`, 500 ms windows), with its `work` and `webhooks cursor` lines;
  request ids are replaced by numbers that keep the join;
- the rest as in row (6), except `lines.jsonl`, which this row did not pull.

**Where a call's CPU goes, by the member work its invocation did** (`worksplit.py`, which classes each invocation by
its `work` lines) [measured]:

| Class | 50/s: ms a call | Share | 100/s: ms a call | Share | Unit cost at 100/s |
| --- | --- | --- | --- | --- | --- |
| Client `/commit`, no member work (admit, hold, shed, reply) | 0.81 | 29% | 0.88 | 36% | 0.6 ms an invocation |
| Apply (an entry, with its resolves and renders) | 0.50 | 18% | 0.37 | 16% | 35 ms an entry of 84 events |
| Render only | 0.24 | 8% | 0.34 | 14% | 0.56 ms a reply |
| `/outcome` waits, no member work | 0.02 | 1% | 0.31 | 13% | 0.35 ms an invocation |
| Reads | 0.60 | 21% | 0.19 | 8% | |
| `/raft`, no member work | 0.41 | 14% | 0.16 | 7% | |
| Decide (an entry appended) | 0.15 | 5% | 0.10 | 4% | 0.18 ms a command, 130 an entry |
| The consumers' alarm and the rest | 0.11 | 4% | 0.05 | 3% | |
| All | 2.82 | | 2.40 | | |

- A least-squares fit of each invocation's CPU on its route and its counts prices one reply rendered at 0.45 to 0.51
  ms, wherever it ran, and one command decided at 0.17 to 0.19 ms. Renders are 0.9 a call, so rendering is 15 to 19%
  of the leader's CPU, deciding 6%, and resolving tickets 6 to 7%. Applying the statements, the rest of an apply
  invocation, is about 10% [inference: the apply class less its renders].
- At 100/s, 41% of the CPU ran in invocations of 50 ms or more, the longest 238 ms. 79% of the render-only class's CPU
  ran in them, as each held reply's render runs when its entry applies. None ran at 50/s.

**The commit wait is the queue, and the queue follows the dependency reads** [measured unless marked]:
- At 100/s the leader's `commitMs` p50 rose from 731 ms to 3.2 to 4.8 s. `queueMs` (admission to the append of the
  entry carrying the command) was 75 to 96% of it, p50 1.7 to 4.6 s. `roundMs` (append to apply) rose only from 200
  to 390 to 480 ms, and `confirmMs` stayed at 23 to 117 ms.
- `heldAtAppend` read 2 from 09:53:14Z on, so the leader held two frozen batches behind the entry in flight.
  `cycleMs` (append to append) rose from 235 to 420 to 736 ms.
- `depsMs` `all` p50 rose from 130 to 295 ms at 50/s, then to 1.0 to 1.7 s at 100/s. Its `names` and `tokens` reads,
  about one a command, reached p50 1,000 ms, which is DEP_HEDGE. `authz` stayed at 25 to 180 ms.
- Over the 15 leader samples under load, the cycle tracks `deps:all` at r 0.88. `deps:all` tracks the leader's open
  client handlers at r 0.94, so this row cannot say which drives which. A cycle that stays read-bound with two batches
  held is `read-ahead`'s first flip (`decisions/DECISIONS.md`) [inference: the samples' p50s, not one entry's trace].
- Follower transit p50 = 77 ms + 1.99 ms × the leader's open inbound handlers (r 0.83, 52 samples); row (6) read 102
  ms + 4.74 ms.

**The same build drained 1.8 times row (6)'s rate, and this row does not say why** [measured]:
- 100/s: 151.8 answered write calls a second (89.9 harness commands), against row (6)'s 83.1 (56.0). 10 s windows
  peaked at 176.6, on 470 ms of CPU a second. The leader shed 9,757 new commands against row (6)'s 29,085, and the
  clients saw 720 503s against 3,838.
- Offered calls at 100/s were 172 a second against row (6)'s 131, from the same driver and step. Answered and retried
  calls both count, so fewer sheds mean fewer retries [inference]. What shed less is not split [unverified].
- The leader's wasm peaked at 109.6 MB at 09:54:25Z, over the design's "near 100 MB", with no reset. Its open client
  handlers peaked at 791 (`high`) against row (6)'s 832.

**The drain after levers 1 and 2** [inference from the measured split]:
- This row's 100/s calls are 1.69 a harness command (151.8 for 89.9). At 2.40 ms a call, 70% of the one thread
  answers about 290 calls a second, about 170 harness commands.
- Lever 1 (no held calls): the `/outcome` waits (0.31 ms, 13%) go. A held reply is still rendered when its entry
  applies, so its render stays. About 2.1 ms a call: about 335 calls or 200 harness commands a second.
- Lever 2 (decide, apply and render, 0.81 ms a call, 34%): halved on top of lever 1, about 1.7 ms a call, so about
  415 calls or 245 harness commands a second.
- 300 harness commands a second (about 510 calls) needs about 1.4 ms a call. Below that, the request path itself
  bounds it: a client `/commit` invocation with no member work in it averages 0.6 ms, 0.88 ms a call.
- These figures are a fast host's. Row (6)'s host is the typical one, and the ceilings redone for it are in "F334 rows
  (6) and (7)" below.

## F334 rows (6) and (7): row (7)'s 1.8 times was its host, amplified by the bound (2026-12-08, $0, the lead's ask)

**Answer.** Row (7)'s leader ran on a host about 25% faster per invocation, and the inbound bound turned that CPU gap
into a 1.8 times drain gap. Row (6) is the typical row: its leader's host is at the median of ten installs, and row
(7)'s is the fastest of them [measured; "typical" is an inference from ten installs]. Both rows ran the same code, on
the same site, at the same offered load, and `drain.py` reads both the same way. The work lines only add CPU in row
(7). At 50/s, where neither leader shed, both answered about 72 calls a second. Row (6)'s leader spent 3.75 ms of CPU
a call and row (7)'s 2.82, 1.33 times less on every route [measured]. At 100/s the slower leader drained less in the
step's first seconds, so the bound's limit (two seconds of the drain) sat at its floor of 256 and shed. A shed command
stops the harness's chained calls, and the drain fell further. Row (7)'s leader reached a drain of 212 by its first
sample, so its limit rose to 425 to 640 and it shed a third as much.

**Each check the lead named** [measured unless marked]:

| Check | Row (6) | Row (7) | Reads as |
| --- | --- | --- | --- |
| Leader placement | site a (`enam`), one object, one script version, no reset | site a (`enam`), one object, one script version, one isolate (its `work` numbers run 1 to 20,813 without a restart), no reset | Same site. The colo is in neither row's data: GraphQL drops a deleted namespace's rows. The rerun records it (`abpoll.mjs`, `colos`) |
| Host speed: site a's members' mean CPU per invocation over `users` (the same workload), against the median of ten installs (`tests/m7/raw/bf62-f334g/hostspeed.tsv`; median of `/ping`, `/read`, `/raft`, alarm and `/join`) | index 0.96 (`/read` 4.88 ms, `/join` 36.7) | index 0.78 (`/read` 3.33, `/join` 29.2), the fastest of ten; the next is 0.82 | Row (7)'s site a ran about 22% faster per invocation. Row (7)'s sites b and c ran 1.5 and 1.05 times row (6)'s CPU, so this is the host, not the build |
| Leader CPU per answered call at 50/s (no sheds in either) | 3.75 ms (271 ms a second for 72.3 calls) | 2.82 ms (201 for 71.3) | 1.33 times on every route: `/raft` 1.61 against 1.12 ms, client `/commit` 1.86 against 1.27, alarm 2.70 against 1.97 |
| Command mix sent, a second | 50/s: comment 35.0, branch 5.4, release 5.0, issue 4.6. 100/s: 69.1, 19.3, 9.9, 0.4 | 50/s: 35.1, 5.4, 5.1, 4.6. 100/s: 69.0, 19.4, 9.8, 0.4 | The same. Client reads at the leader: 5.6 and 6.2 a second at 50/s, 2.4 and 4.6 at 100/s |
| Sheds | leader 29,085; clients 3,838 503s, 3,824 of 8,871 commands (43%) | leader 9,808; clients 720 (8%) | 3 times as many in row (6) |
| The bound at its first sample in 100/s | open 279, limit 256, drain 114 | open 252, limit 425, drain 212 | Row (7) never sat at the floor; its limit followed a drain 1.4 to 1.9 times row (6)'s |
| Work moved off the leader | alarm 0.14 ms a call at 100/s, `/outcome` 0.46 | alarm 0.05, `/outcome` 0.31 | None: the same routes ran on the leader. Row (6)'s 4.04 ms also carries 3.9 sheds a call, under 2% of its CPU |
| `drain.py` | 03:51:13, then 03:51:58 to 03:53:28Z; offset 63 s | 09:52:05, then 09:52:50 to 09:54:20Z; offset 61.7 s (`abpoll.mjs`'s `Date` read) | The same reading: answered calls from the load's samples (2xx and 4xx), CPU from `doev.py`'s pull, both on Cloudflare's clock. Row (7)'s poll rows without a voter are skipped, which changes nothing in row (6) |

- Harness commands answered at 100/s: 56.0 a second in row (6), 89.9 in row (7), 1.6 times. Answered calls rose more
  (83.1 against 151.8) because a shed command stops its chain: a `branch` shed at `ref` sends no `tree`, `commit`,
  `patch`, `pr` or `merge`.
- The rest of the gap after host speed is the bound's feedback [inference]. The limit is two seconds of the drain over
  the ten seconds before, so a leader that answers less in the ramp's first seconds holds a lower limit, sheds more,
  and answers less. Row (6)'s limit sat at 256 to 348 for most of the step; row (7)'s at 425 to 640.
- Neither leader was short of billed CPU (0.34 and 0.36 of a core at 100/s). A faster host also shortens unbilled
  turns and waits, which this data cannot split [unverified].

**What follows** [inference]:
- A typical leader's CPU per call at 100/s is row (7)'s 2.40 ms times 1.25 to 1.33, about 3.0 to 3.2 ms. At 70% of
  the thread, that caps one leader at about 225 calls a second today (about 130 harness commands), about 255 (150)
  after lever 1, and about 320 (190) after lever 2. These are ceilings: neither leader was CPU-bound, and the drain
  stopped first at the cycle and the bound.
- 300 harness commands a second (about 510 calls) needs about 1.4 ms a call on a typical host. The bare request path
  alone is about 1.15 ms there.
- On a typical host, the bound's floor and hold decide how hard a slow start sheds. The A/B step reads the hold
  against that baseline.

## F334 row (8): the hold sheds, it does not shorten the round (2026-12-08, graft-m7cal, branch `f334-ab` `25e083b4`, the lead's GO)

**Answer.** Cutting the inbound bound's hold from 2 s to 0.5 s (floor 32) brought the round, the dependency reads and
follower transit back to their 50/s values. It did that by shedding. The leader then held about 57 calls open,
answered 27.6 harness commands a second against 77.8 at the 2 s hold, and refused 73% of commands against 22%
[measured]. So the round grows with what the leader admits, and a shorter hold sheds instead of raising the drain. By
Little's law the open calls are the drain times the commit time, so a hold under the commit time can only shed
[inference]. The control step put the hold back at 2 s with the `work` lines off. It drained 77.9 harness commands a
second, with the round, reads and transit near the 2 s step's, so the instruments cost the drain nothing measurable
[measured]. This meets `leader-drain`'s first flip: lever 1 needs another cause, and the dependency reads are the
lead candidate. Raw: `tests/m7/raw/bf62-f334h/`. Table: `tests/m7/wp4/abstep.py`.

960 users, `CAL_STEPS=50:45,100:90,100:90,100:60`, `USD_PER_M=120`, CAL_STOP_LOAD 5.8, `CAL_ALL_STEPS=1` (all four
steps kept, projected $5.31), standard-4, STOP 6, torn down on exit at 13:27:47Z with an empty read-back. The prefix
read $5.52 at 13:25:48Z. The load cost $2.64, $101 a million commands. The build is main `00606341` plus `25e083b4`.
The group held term 2 and no voter reset. 239 of 240 load clients reported; one was lost, so the driver waited out its
10 minutes. The poll's `colos` placed the leader (site a, `enam`) in ATL and its followers in CDG (site b) and SIN
(site c). Site a's host-speed index over `users` was 0.87 (`tests/m7/raw/bf62-f334g/hostspeed.tsv`), between row
(6)'s 0.97 and row (7)'s 0.79. Times are Cloudflare's, 61.2 s behind the orb's.

| Step | 50/s | 100/s, hold 2 s | 100/s, hold 0.5 s, floor 32 | 100/s control, `work` off |
| --- | --- | --- | --- | --- |
| Window (Z) | 12:51:30 to 12:52:05 | 12:52:15 to 12:53:35 | 12:53:50 to 12:55:05 | 12:55:15 to 12:56:05 |
| Harness commands answered a second | 49.7 | 77.8 | 27.6 | 77.9 |
| Write calls answered a second | 75.1 | 132.8 | 38.9 | 116.1 |
| Commands answered 503 | 0% | 22% | 73% | 20% |
| Leader's open client and `/outcome` handlers (mean) | 63 | 420 | 57 | 328 |
| `commitMs` p50 (ms, the median of the 10 s polls) | 760 | 3,369 | 777 | 2,301 |
| `queueMs` p50 | 546 | 2,469 | 578 | 1,962 |
| `roundMs` p50 | 181 | 384 | 170 | 334 |
| `cycleMs` p50 | 241 | 507 | 291 | 538 |
| `deps:all` p50 | 289 | 1,047 | 290 | 875 |
| Entries a second | 3.8 | 1.6 | 3.3 | 1.8 |
| Commands an entry, p50 and max (the leader's `work` lines) | 18.5, 56 | 70, 275 | 9, 128 | lines off |
| Follower transit p50 | 292 | 2,070 | 224 | 1,571 |
| Leader CPU a second; a call | 256 ms; 3.41 ms | 391 ms; 2.95 ms | 215 ms; 5.53 ms | 413 ms; 3.55 ms |

- Over all four steps, follower transit = 143 ms + 4.34 ms × the leader's open inbound handlers (r 0.92, 112
  samples), and r 0.15 against the output gate's oldest transaction (`drain.py`) [measured], as in row (6).
- At hold 0.5 s each answered call carried 10 sheds: 462 client `/commit`s a second at 4.0 ms of CPU each. So the
  leader's CPU a call rose while its CPU a second fell. That is the clients' retries, not member work [measured].
- At hold 2 s the `work` lines put rendering replies at 21% of the leader's CPU (0.69 to 0.82 ms a reply), deciding
  at 9% (0.30 to 0.38 ms a command), and applying an entry at 48 ms for 84 events (`worksplit.py`) [measured], as row
  (7) found. Invocations of 50 ms or more were 48% of the CPU.
- The followers' CPU stayed at 212 to 289 ms a second in every step (`follower-b-events.jsonl.gz`,
  `follower-c-events.jsonl.gz`, 29,453 and 27,054 events, none capped) [measured].
- The leader's wasm peaked at 110.1 MB at 12:53:57Z, with no reset.

**The typical drain** [inference from three rows of one build]: at 100/s the answered harness commands follow the
host-speed index: 56 a second at 0.97 (row (6)), 78 at 0.87 (row (8)) and 90 at 0.79 (row (7)). A host at the
ten-install median (1.0) drains about 50 to 60 harness commands a second of this mix, about 85 write calls. At 50/s
all three rows answered 49.7 to 50.2 a second with no 503 (`abstep.py`).

## BF-62's 300 commands a second: what one leader carries, and options for the gate ($0, 2026-12-08, the lead's ask)

**Recommendation: (d). Gate BF-62 at 50 commands a second offered of this mix, about 1.8 times the design's load
model, and keep its five lines.** BF-62 gates the metadata split, and its 300 a second came from B0-02, a throughput
gate that passed on bench commands. One leader on a typical host answers this mix at about 50 to 60 commands a second
today. Its CPU would cap it near 130 today and 190 after both levers, and the read-bound cycle stops it well before
that. No rate near 300 is reachable on this design for this mix [inference]. The full row at 50/s costs about $96 to
$124, which no option fits under the $40 a UTC day cap. It needs a one-row exception from the operator, and the gate
text is the operator's to change.

**Why B0-02 measured 573 commands a second and this harness 50 to 90** [measured unless marked]:
- B0-02 sent 1 KB values to one group from a bench client, with no `deps`, a trivial `decide` and no rendered reply.
  It passed 280 to 308 a second at commit p99 249 to 579 ms, on rounds of p50 109 to 174 ms with 32 to 62 commands an
  entry, about one entry a round (`tests/m0/results/carried-8.md`). At 1,000 offered it carried 573 a second at 441
  commands an entry, p99 2,460 ms (`tests/m0/results/m0-wp2.md`).
- A harness command is one or more REST calls through the edge: about 1.5 to 1.7 write calls each, since a branch
  step chains `tree`, `ref`, `commit`, `patch`, `pr` and `merge`, each waiting for the one before. Each call brings
  its actor's `Names` and `Tokens` reads through `fresh`, a real `decide`, fold rows on every member, and a
  GitHub-shaped reply rendered on the leader.
- So the cycle is read-bound, not round-bound. At 100/s an entry waits for `deps:all` at p50 0.9 to 1.0 s against a
  round of 330 to 380 ms. The leader appends 1.6 to 1.8 entries a second, where B0-02 appended about 6. That is
  `read-ahead`'s first flip (`decisions/DECISIONS.md`) [inference: polled p50s, not one entry's trace].
- For (b), 573 is the commit path's rate with nothing to read. BF-62's rate has to be stated in this mix's commands
  on a typical host, where it is about a tenth of that.

**The options** [build and proof costs are guesses unless marked]:

| Option | What it gates | Reachable? | Build | Hosted proof | Full row (all phases) |
| --- | --- | --- | --- | --- | --- |
| (a) Several leaders for one group's writes | Rejected | No: it breaks "one entry in flight per group" (`design/DESIGN.md`, "Invariants") | | | |
| (a') The metadata child group (`repo-meta:<id>`) decides comments with its own leader | Comments (70% of this mix, about 45% of its calls) on a split repository's child; opens, PRs, refs and merges stay on the parent | Only after `MetaSplit`, so not for the load that reaches the split, which is what BF-62 measures. Issue and PR numbers share one sequence, so opens stay on the parent. About 1.5 to 2 times this mix's drain at most [inference] | A design change: today the child decides nothing (`design/DESIGN.md`, "Every table and column `decide` reads stays"). The child decides, takes `deps` from the parent, consumers and the feed read two logs in one order, and `RepoReset` and restore span both. A format version and an R number. About 3 to 6 weeks | BF-62, BF-63 and the consumer-order rows again, about $50 to $150 | Still under 300/s |
| (b) The rate one leader reaches after levers 1 and 2 | The split at about 150 to 190 commands a second (the CPU ceilings) | Not shown: row (8) rules the hold out as lever 1, and the read-bound cycle, the first limit, has no fix built. Lever 2 (decide, apply and render, 36 to 39% of CPU) is about 2 weeks | Levers about 2 weeks; the cycle unknown | 2 to 3 calibration rows at $5 to $6 each, $15 to $20 | Load about 750,000 to 880,000 commands, $75 to $89; row about $131 to $171. May fail on a typical host |
| (c) The design's load model, 27.6 commands a second (journey 9, 500 agents; DESIGN, "Agent fleet") | The split under the modelled monorepo load | Yes | $0 | $0 more | Load about 340,000 commands over 3.4 h, $34; row about $90 to $116 |
| **(d) 50 a second offered of this mix, about 1.8 times the model** | **The split under 1.8 times the modelled load** | **Yes: rows (6) to (8), on hosts at index 0.79 to 0.97, answered 49.7 to 50.2 a second at 50/s with no 503** | **$0** | **$0 more** | **About $96 to $124** |

- Under (c) or (d), B0-02's 300 a second stays the commit path's throughput gate. The single-leader drain on a
  typical host goes into `design/DESIGN.md`'s capacity table as a measurement, not a gate. (d) keeps BF-62's other
  five lines.
- The full row at 50/s, from "The full row's rate and cost" above with this row's $101 a million: install and users
  $2 to $3, seed to 7.0 GB $10 to $22, load (about 400,000 to 415,000 commands, 2.4 h) $40 to $42, child restore $30
  to $39, slim $7 to $10, idle while it slims $6 to $7, check and teardown $1. About $96 to $124 in all.
- No option fits $40 a UTC day. The load and the restore alone are $70 to $81 within about 3 hours. Splitting the row
  across days leaves its shards up between them, at about $0.5 an hour (`FRAME.md`, B0-24a's d6 row). It needs the
  operator to raise the cap for this one row, as was done for graft-m6a's $70 and B0-24a's $20: a stop of about $130
  on one install, started around 20:00Z so that most of it falls in one UTC day.
- (c) and (d) differ only in margin. (d) is the rate all three rows ran with no refusal, and the rate the full-row
  plan already uses.

## One leader's speed on BF-62's mix: the read trace and the plan ($0, 2026-12-08, the lead's ask after the operator's 50/s ruling)

**Answer.** The read-bound-cycle inference is half right. Read-ahead works: at 100/s it holds its cap of three
batches, so in 9 of 13 polls the round is at least a third of the batch's reads, and the cycle runs at about 1.4
times the round [measured]. What read-ahead cannot fix is that a batch's reads cost about 8.7 ms each, one after
another, and a batch makes about two reads per command [measured]. So the read time grows with the entry. Dividing
it by three caps one leader near 3 / (1.4 × 2 × 8.7 ms), about 123 write calls a second [inference]. Row (8)'s
leader drained 116 to 133 at 100/s, near it. If the 8.7 ms is the leader's own time, it scales with host speed: about
10 ms on a median host (row (8)'s index is 0.87), a ceiling near 105 calls, about where a typical host's 85 to 100
calls (50 to 60 harness commands) sit, and well under its CPU ceiling of about 225 [inference]. Where the 8.7 ms
goes, the leader's isolate or the callees, is not settled by logs that exist. The first step of the plan below
settles it with one row. Raw: `tests/m7/raw/bf62-f334h/dep-reads.jsonl.gz`, read by `tests/m7/wp4/depreads.py`.

**What was traced** [measured unless marked]. Row (8)'s leader isolate sent 68,497 dependency reads in the five
minutes of load (12:51:20 to 12:56:20Z) to 1,422 distinct `Names` and `Tokens` shard leaders, as their own Workers
Logs record them. Each read carries the leader isolate's `x-graft-sent-by` and its clock at the post
(`x-graft-clock`), so the reads of one `DepsWanted` share a stamp (p50 30 reads, up to 710).
- **Two reads a command.** Each harness actor is a distinct user, so each command names its own `Names` and `Tokens`
  shard, and a batch dedupes only within itself. Over the 28 leader polls, reads per batch divided by commands per
  entry is p50 1.97 (1.7 to 2.6).
- **The read time follows the read count.** `deps:all` p50 = −70 + 8.7 ms × the batch's reads (r 0.91, 28 polls).
  At the callees, one batch's reads begin 23 + 7.4 ms × reads after its first (r 0.79, 751 batches). A batch of 140
  reads begins its last read about 1 s after its first.
- **The first read leaves late, and later under load.** A batch's first read reaches its callee 341 + 4.6 ms × the
  leader's open client handlers after the stamp (r 0.75): about 0.5 s at 50/s, 3 s at hold 2 s. The callees' own
  timing does not follow the leader's load (r 0.13). So the delay is on the leader's side [inference: the stamp is
  `Date.now()`, which a busy turn freezes, so part of it may be clock, not wait].
- **Read-ahead is at its cap.** At 100/s (13 polls), held at append is 2 behind the batch being decided (READ_AHEAD
  3), and `deps:all` / round is p50 2.7. The cycle is 1.4 times max(round, deps / 3) (r 0.93 against both), so
  read-ahead keeps the cycle at the round's scale. It cannot stop the reads from growing with the entry: a slower
  cycle makes larger entries, which make more reads.
- **A callee's wall is not its answer time.** Its `wallTimeMs` runs past its reply: the followers' `/raft`
  invocations log p50 3.1 s of wall for rounds of p50 170 ms. So this trace times when reads start, not when they
  answer. About 6% of reads overlap an earlier read on the same object, which is about the hedge's share.

**Why READ_AHEAD 3 does not help more** [inference]. It divides a batch's read time by three, and that is exactly
the 3 in the ceiling above. It does not change the 8.7 ms per read or the two reads per command, and the batch, and
so its reads, grows as the cycle slows. At 50/s the reads fit inside the round (deps / round 1.6, one batch held),
so it was never the limit there.

**The plan, in order.** Each hosted step is a calibration row on graft-m7cal: row (8)'s shape, $5 to $6 at
50:45,100:90, about $6 to $7 with 150 and 200/s steps added. Each row needs the lead's GO and stops at $10. Agent
times and gains are guesses from this data. Gains are harness commands answered a second on a typical host (index
1.0) at 100, 150 and 200 offered. Today that is about 55, then fewer: above 100/s the bound sheds more.

| Step | What | Agent time | Rows | 100/s | 150/s | 200/s |
| --- | --- | --- | --- | --- | --- | --- |
| 1. The single-entry trace | Test installs: `read_deps` stamps each post after a zero timer and logs each read's chain, post and answer time with its `DepsWanted` id; the poll pulls `/deps_log` and the trace ring's `Cut` rows. One entry's timeline: cut, ask, each read out and back, decide, append, commit. It decides whether the 8.7 ms is the leader issuing reads or the shard leaders answering them. `workers/site` and `crates/lookup` only | 0.5 to 1 day | 1, $5 to $6 | (none) | (none) | (none) |
| (ii-a) The read fix, if the leader serializes its posts | Issue a batch's reads at once, and answer each on arrival | 1 to 3 days | 1, $6 to $7 | 85 to 100 | 110 to 130 | 120 to 130 (CPU) |
| (ii-b) The read fix, if the shard leaders are slow | Keep a read's callee answering from its lease: a lapsed lease costs a round on an idle shard group. Or read through the shard's member on the repository leader's site | 1 to 2 weeks | 1 to 2, $6 to $13 | 80 to 95 | 100 to 120 | 110 to 125 |
| (ii-c) READ_AHEAD 3 to 6 (`crates/raft`, after the lead reads this) | Doubles the read ceiling and freezes commands a round or two sooner. With the 2,000-seed simulator sweep | 1 to 2 days | 1, $6 to $7 | 70 to 85 | 80 to 100 | 80 to 100 |
| (i) Lever 2 | Decide, apply and render, about 36% of the leader's CPU at 100/s, cut about half: render from the `Acked` events at the edge or once per entry, and apply's 48 ms an entry | 1.5 to 2 weeks | 2, $12 to $14 | 55 to 65 | 55 to 65 | 55 to 65 |
| (i) + (ii) | The CPU ceiling about 160, with the reads out of the way | (sum) | (sum) | 95 to 100 | 130 to 145 | 150 to 160 |
| (iii) The isolate itself | The round (115 + 1.0 ms × open handlers, r 0.75), the reads' late start and follower transit (143 + 4.3 ms × open) all grow with what the leader isolate holds open. Hold `/outcome` waits and client admission in a per-group front object, so the leader isolate steps raft and decides only. Not a format change; a new Durable Object class, with its failure rows | 4 to 6 weeks | 3 to 4, $20 to $25 | 100 | 140 to 150 | 170 to 190 (with (i) and (ii)) |

- (i) alone buys about nothing at these rates. CPU is not today's limit, and cutting it 15 to 20% does not move the
  read ceiling [inference]. It matters only once (ii) lifts the reads.
- 150 a second needs (ii) and (i). 200 needs (iii) as well, and no step reaches 300 [inference].
- None of these changes a GHES response, a format version or an invariant. (ii-a) and (ii-b) keep one `fresh` read
  per chain per batch, asked after the batch's commands were admitted.

## F334 single-entry trace: the reads wait on the leader's way out, not at the shards (2026-12-08, graft-m7cal, main `550a529e`, the lead's GO)

**Answer.** The 8.7 ms a read is spent between the leader issuing a read and its shard leader starting on it. Every
batch's reads leave `read_deps` in one turn (91 of 91 batches under load). Yet a batch's first read reaches its callee
p50 1.75 s after that turn, against 31 ms idle, and the rest follow one about every 12 ms. The shard leaders then answer
in p50 0 ms from handler start to reply [measured]. So plan (ii-b), "the shard leaders are slow", is ruled out. The
time is on the leader's side. But (ii-a) as written, "issue a batch's reads at once", is already what the code does,
so that fix would change nothing. The reads queue in the leader isolate's outbound path under its inbound load, the
same path whose `/raft` transit grows with its open handlers ("F334 leader drain") [inference: this row does not
time the sends below `stub.fetch`].

**The row.** A fresh graft-m7cal from main `550a529e` (`f334-trace`'s lines), row (8)'s chain and shape (960 users,
standard-4, `CAL_STEPS=50:45,100:90`, CAL_STOP_LOAD 5.8, STOP 9.5). It cost $3.14 at the last read before teardown
(load $0.70) and was torn down on exit at 20:42:42Z with an empty read-back. `tests/m7/wp4/entrypoll.mjs` pulled
every voter's `/deps_log` and `Cut`, `AppendQueued` and `Applied` rows every 5 s: 2,256 traced entries, 2,207 of
them from term 2's leader on site a, and no failed pull. Raw: `tests/m7/raw/bf62-f334i/` (`entry.jsonl.gz`, the 10 s
`/stats` poll `abpoll.jsonl.gz`, `cal-lines.jsonl`, `marks.log`), read by `tests/m7/wp4/entrytrace.py`.
- At 50/s the clients got 44.8 answers a second with 120 503s. At 100/s they got 10.1 a second with 7,610 503s
  (5,504 shed), and the group churned from term 2 to term 10, as row (3) did. This row was sized to trace reads, so
  the 100/s step adds only 20 term-2 entries.

**One batch's reads, by phase** [measured; "first arrival" is the callee's clock less the leader's, two machines'
`Date.now()`, and it is 31 ms idle, so their skew is small].

| | Idle, before load | 50/s | 100/s |
| --- | --- | --- | --- |
| Entries traced | 325 | 69 | 20 |
| Reads a batch, p50 (max) | 3 (3) | 69 (349) | 107 (240) |
| First read reaches its callee, after the issuing turn, p50 | 31 ms | 1,752 ms | 1,728 ms |
| First to last arrival, p50 | 9 ms | 771 ms | 1,503 ms |
| Between arrivals in a batch, p50 | | 11.6 ms | |
| Callee handler start to reply, p50 of each batch's slowest | 0 ms | 127 ms | 148 ms |
| Issue to the batch's last answer (`deps:all`), p50 | | 945 ms | 1,950 ms |
| Reads hedged (second request won) | 4% (0%) | 28% (13%) | 42% (25%) |

- **Against the batch's reads** (all 2,256 traced batches, `entrytrace.py`'s fits): arrival spread grows 17.1 ms a
  read (r 0.79), answer spread 19.1 ms (r 0.78), issue to last answer 19.8 ms (r 0.74). Callee time grows 0.06 ms a
  read (r 0.08), and the leader's own time from the ask to its posts is 0 at every size.
- **The callees are idle.** Each read goes to its own `Names` or `Tokens` shard. Across all of one 50/s window's
  batches, a median of 3 reads were open at any callee at once, and never more than 20.
- **The arrivals follow issue order loosely.** A read's arrival offset grows about 14 ms with each place in the
  issue order over the first 40. 38% of adjacent pairs arrive out of order.
- **Hedges add to the queue they wait in.** Under load, 28 to 42% of reads sent a second request after their chain's
  delay, into the same leader's way out.

**What it means for the plan** [inference]. The ceiling of about 123 write calls a second stands, and its cause moves.
No change to how `read_deps` issues its reads can shorten a wait that starts after it issues them. A change on the
shard side cannot either. What can help is the leader isolate sending fewer requests, or not carrying its inbound
load. Candidates in order of cost:
- Holding back a dependency read's hedge while the leader's way out is backed up. Its second request joins the same
  queue as its first. This is $0 and cuts a fifth to a third of the reads under load. Its effect on the cycle is a
  guess.
- Fewer reads a command. Today each actor's `Names` and `Tokens` shards are read for every command, and "read once
  per entry through `fresh`" rules out caching them across entries.
- Plan (iii), the per-group front object that takes the client handlers off the leader isolate, which is what this
  queue follows.

## F334 next steps: the dependency-read hedge hold, the per-group front, and fewer reads a command ($0, 2026-12-08, the lead's rulings)

**(a) is built** (`decisions/DECISIONS.md`, "`dep-hedge-hold`"; branch `f334-hedge-hold`): a dependency read's second
request waits while another read the isolate sent no later is also past its own delay. Its calibration row, the trace
row's shape, judges it on cycle time and hedge share at 50 and 100/s.

### (c) The per-group front object: a plan

**What it is.** A new Durable Object class, `GroupFront`, one per hot repository group per site, named from the
group's chain and placed beside its leader's site. The edge sends a repository's client commands to the front, never
to the leader. The front holds what today fills the leader's isolate: the client's open `/commit` and `/outcome`
handlers, `inbound-bound`'s admission, the held `COMMIT_HOLD` waits, and the 2xx render. It forwards admitted commands to the
leader in batches as member calls (`/commit_many`, which exists) and waits for each outcome by `RequestId`
(`outcome_by_request`, which exists). The leader isolate keeps Raft, the cut, the dependency reads, `decide`, apply and
its consumers' alarm. The trace says the leader's outbound queue follows its open client handlers. Row (6) measured
follower transit at 102 ms + 4.74 ms an open handler (r 0.97), and this row's first dependency read left p50 1.75 s
late. The front takes those handlers off the leader [inference: the queue follows what the isolate holds open, not
its CPU].

**Against the invariants** (AGENTS.md):
- **One entry in flight** is unchanged. The front never appends or decides. The leader still admits, cuts and appends
  one entry at a time, and a follower still verifies k+1 after it applies k.
- **`decide` is pure on the fold, the entry's earlier commands and deps read once through `fresh`** is unchanged. The
  front forwards commands whole, and the leader still reads each dependency after the batch's commands were admitted
  at the leader. A front's own admission is not the leader's: a command counts as admitted when the leader takes it,
  so a revocation acknowledged before that binds it, as now. A command the front holds for a while lengthens the time
  before its read but cannot use an earlier read.
- **`Acked` only inside `outcome`**: the front renders a 2xx only from an outcome the leader returned under the same
  `RequestId`. It holds no `Acked` of its own, so the type rule moves across the call as `outcome_by_request` already
  carries it for the edge.
- **A command in flight at one leader**: the front sends each `RequestId` to one leader at a time and re-sends under the
  same id after `NotLeader`, as the edge does now.
- **GHES responses** do not change: the render moves, its bytes do not. The byte-diff rows run on it.

**Failure-mode rows it adds** (`design/DESIGN.md`, "Failure modes", component `chain groups`, and "Deployment
modes"):
- *instance*: a front resets. Its open client calls fail, and the edge re-sends them under the same `RequestId`
  through `outcome_by_request`, as for a leader reset. No command is lost: one admitted at the leader is answered
  there, and one not yet sent is re-sent.
- *data-center* and *region*: a front on a lost site. The edge falls back to the leader itself, which is today's
  path, so a group whose front is gone runs as now.
- *provider-wide*: as chain groups; the front adds no store.
- *control-plane*: a new class is a migration on every site script, so it ships on site days like any class.
- *bad-deploy*: a front of a bad release. Fronts are per site script, so one site's fronts fail, and the edge falls
  back to the leader. A front that renders wrong bytes is the risk that matters, and the byte-diff rows catch it.
- *bad-config*: a front placed far from its leader adds one cross-region hop to every command. Place it on the leader's
  site, and move it when the leader moves.
- *noisy-tenant*: the front now holds a hot group's client backlog, so its isolate, not the leader's, is reset on the
  memory limit. `inbound-bound` moves to the front with its limits.
- Deployment modes: the same class in all three; a workerd lifeboat runs it in-process.

**Agent work** [guess]: 4 to 6 weeks, as plan (iii) estimated. About 1 week for the class, routing and fallback;
2 weeks to move admission, the held waits and the render out of `Member` and keep `inbound-bound`'s shapes; 1 week for
the design edits, the failure rows and the native and simulator tests (a front reset mid-batch, a leader change under
a front, the edge falling back); and 1 to 2 weeks of local beds and two hosted rows.

**The row that proves 200/s.** BF-62's mix on graft-m7cal at 50, 100, 150 and 200/s, 90 s each, 960 users,
standard-4, (i) and (a) in, `CAL_ALL_STEPS=1`. It passes when term 2 holds through 200/s, clients get 200 commands a
second at 95% or better with no 503 from the bound, and the leader's first dependency read leaves within 100 ms of its
issue at every step (this row: 1.75 s at 50/s). 3 to 4 rows at $20 to $25 in all; the proving row alone about $8.

### (b) Fewer `Names` or `Tokens` reads a command, inside the current rules

Within the rules, (b) can drop duplicate reads inside one batch, and that is already done. It cannot drop a read
because an earlier command in the entry carries the actor's rows. Each command's `deps()` names its actor's `Names`
shard (the `Account` row) and its credential's `Tokens` shard (`credential_chains`), and `read_deps` reads each
distinct chain once for the batch, so two commands by one actor already cost one read of each. BF-62's mix gives each
command a distinct user, which is where its two reads a command come from. A command's own earlier commands in the
entry do not hold those rows: the entry's earlier commands are repository commands, and the actor's token and account
live on the `Tokens` and `Names` groups. The rule that makes the read bind ("read once per entry through `fresh`",
`decisions/DECISIONS.md`, "`read-ahead`", What it beat) is what lets a revocation acknowledged before the read refuse
the command (`design/SHARED.md`, Revocation; journey 4). Taking the rows from the edge's authentication, or from an
earlier entry, would be a cache, which that rule forbids and BF-2, BF-15 and BF-27 test. So (b) needs a design change,
not a build: for example, a `Tokens` shard that pushes revocations to the leaders that read it, so a leader may decide
on a row it read within one revocation window. That is an operator decision, since it changes the revocation bound
`design/SHARED.md` states for writes ("refused at once").

## F334 hedge-hold row: hedges fall to under 1%, the reads' wait does not (2026-12-08, graft-m7cal, branch `f334-hedge-hold` `a8c886bf`, the lead's GO)

**Answer.** The hold works as designed and leaves the read time where it was. Hedged reads fell from 27.6% to 0.3% at
50/s and from 42.4% to 0.1% at 100/s, at most one an entry [measured]. The first read of a batch still reached its
shard leader p50 1.56 s after issue at 50/s (the trace: 1.75 s), and `deps:all` stayed at p50 0.90 s (0.95 s). So the
second requests were not what held the reads up; the leader's way out holds them with or without them [inference]. The
hold is kept for the calls it saves, about 1,500 a minute at 50/s, under its flip line (`decisions/DECISIONS.md`,
"`dep-hedge-hold`"). The group held term 2 through both steps this time (the trace row churned to term 10), which
may be the hold or this host [unverified: one row each].

**The row.** A fresh graft-m7cal from `a8c886bf` (main `19189d71` plus the hold), the trace row's shape (960 users,
standard-4, `CAL_STEPS=50:45,100:90`, CAL_STOP_LOAD 4.0, STOP 4.5). It cost $3.22 at the last read before teardown
(load $0.74) and was torn down on exit at 22:50:48Z with an empty read-back. `entrypoll.mjs` and `abpoll.mjs` ran
beside it. Raw: `tests/m7/raw/bf62-f334i/` (the trace) and `tests/m7/raw/bf62-f334j/` (this row).

**Against the trace row, term 2's leader** [measured; read by `tests/m7/wp4/entrytrace.py` and the polls].

| | Trace, 50/s | Hold, 50/s | Trace, 100/s | Hold, 100/s |
| --- | --- | --- | --- | --- |
| Entries traced (terms) | 69 (2) | 53 (2) | 22 (2 to 7) | 51 (2) |
| Reads an entry, p50 | 69 | 76 | 92 | 133 |
| Reads hedged (second won) | 1,529 of 5,536, 27.6% (730) | 14 of 4,798, 0.3% (4) | 924 of 2,178, 42.4% (548) | 8 of 6,370, 0.1% (2) |
| Hedges an entry, p50 / p90 / max | 0 / 83 / 183 | 0 / 1 / 1 | 3 / 157 / 181 | 0 / 1 / 1 |
| First read reaches its callee, after issue, p50 | 1,752 ms | 1,556 ms | 1,906 ms | 1,612 ms |
| First to last arrival, p50 (a read) | 771 ms (12.3) | 716 ms (11.8) | 1,384 ms (12.0) | 2,165 ms (19.5) |
| Issue to last answer (`deps:all`), p50 | 945 ms | 900 ms | 2,497 ms | 2,100 ms |
| Slowest callee in a batch, p50 | 127 ms | 126 ms | 147 ms | 163 ms |
| Append to append, p50 | 479 ms | 400 ms | 1,658 ms | 745 ms |
| Clients answered a second (503s) | 44.8 (120) | 42.5 (318) | 10.1 (7,610) | 27.6 (6,356) |

- **One hedge per backlog, as expected.** The oldest overdue read of a burst has no earlier overdue read and hedges, so
  an entry sends at most one second request: never more than one in 104 entries.
- **The read wait is unchanged per read.** At 50/s the first arrival, the spread per read and `deps:all` are within
  about 10% of the trace's. At 100/s the entries are larger (133 reads against 92), and `deps:all` grows with them as
  before.
- **The cycle at 100/s held.** Term 2 led all 90 s at 5 to 9 entries per 10 s and 279 to 572 commands per 10 s,
  against the trace's 1 to 5 entries and a churn after 20 s. Term 3 began 12 s after the load ended. The 503s at 100/s
  are the inbound bound's shed (6,307 of 6,356), as in rows (6) to (8).

**What it means** [inference]. The hold removes the leader's own duplicate calls and nothing else. The wait before a
read reaches its shard is set by the leader isolate's outbound path and its inbound load, so plan (iii), the
per-group front, remains the change that can move it. Plan (b) needs the revocation-bound decision.

## BF-62's full row: the driver and its local bed ($0, 2026-12-09, branch `bf62-full`, the lead's ask)

**The full row's driver runs end to end in a local bed, with no `splitAt` override at the hosted row and no `force`.**
On the site's and the edge's own builds (test-faults), the leader crossed its split size under the Worker load
client's load on its own. The load held through `MetaSplit`, the seed and the child's restore, and stopped 1.1 minutes
after `MetaDropped` (the bed's `AFTER_MIN` 1). The unloaded slim ran to its end. Then the whole-table `MetaHalf` check
paged every `SLIM_KEEP` table on all three members: at 451 MB a member, 451,626 slimmed rows, all filled, with 0
missing, twice, differ and kept. A run at 62 MB passed the same way. Nothing hosted ran, and nothing was spent.

**What was built** (`tests/m7/wp4/`):
- `load/drive.mjs` UNTIL=dropped. Each 10 s it reads the parent leader's split state, records when it first sees
  `MetaSplit`, the seed and `MetaDropped`, and stops the clients AFTER_MIN (5) after `MetaDropped` (`plan.mjs`
  `untilDropped`). STEPS is then one long step at 50/s, a bound only. A load that ends without `MetaDropped`, on its
  bound or its stop, exits 9 and the chain tears down. Stage `load` runs to the seed and stage `restore` from it.
  STAGE_PAGE pages the lead once a stage's spend passes 150% of its plan's high, as a `PAGE` mark in `marks.log`.
- `load/cal.mjs`, for a 2.4 h load. While a run lasts, each client's alarm fires every minute and restarts the run
  from its stored spec if the object was reset. The restart is a new boot with its own chunk keys and command
  numbers. A stop is kept in storage, so the watchdog never restarts a stopped run. Clients save samples every
  FLUSH_S (300 on the row). Each client records its opened issues with their first comments, so `after` checks
  delivery order as before. The driver collects 16 clients' chunks at once.
- `row.mjs slim`. It watches the unloaded slim every 10 minutes: the leader's cursor, its share of the seeded rows,
  and the prefix's spend since the line began. It pages once when the projected stage spend passes $17 (the plan's
  high for the slim and idle), before the pass runs on, and again past $25.5 spent. It exits 5 after 14 h.
- `row.mjs halfcheck`. The committed whole-table driver: each `SLIM_KEEP` table paged to its end on every member
  through `/bench_seed {"halfcheck"}`. It passes only when every page passed on a done pass, and each member filled
  at least every seeded comment. Otherwise it exits 6.
- `run7.sh`:
  - New steps: `load` (the client at LOAD_RATE 50 under UNTIL=dropped), `slim` and `halfcheck`.
  - `seedrows` takes SEED_TARGET.
  - STEP_MAX overrides `step_max` per step, and STEP_PAGE pages the lead when a step's own spend passes its
    figure.
  - A $0 stub chain proved both. A stub step paged at $0.80 against $0.50, was killed at its 45 s STEP_MAX
    (exit 7), and the chain tore down an empty prefix (exit 0).
- `lib.mjs` MEMBER_FRONT sends member calls to a local bed's `/m`, so the bed runs the row's own drivers.
- `load/fullbed.sh` is the bed: tests/f276bed's members on coldwrite's three site scripts and edge, BF-62's 70
  formats, `GRAFTYARD_SPLIT_KEEP=1` on each site, and 24 users. It runs on tmpfs (below).
- `node --test tests/m7/wp4/load/cal.test.mjs` passes 8 of 8. The two new cases:
  - The load stops at exactly 5 minutes after `MetaDropped`, not a millisecond before, even when a later read
    fails. A failed read moves no mark. `MetaSplit` alone stays stage `load`.
  - The slim's share and projection: a key past the seeded rows counts as the whole table, and nothing is
    projected below 5%.

**The bed on the orb's disk cannot carry the load.** At 451 MB and at 62 MB, 8 and 2 commands a second got 503 on
almost every write. The followers shed reads as `forgot` and `unanswered`, the leader's commits took 10 to 32 s,
and its size did not move in 9 minutes. The cause is the disk, not the size. Each member's 36-byte storage sync took
about 1 s (46 `sync slow` lines), the disk sat at 22% iowait, and a bare `fsync` took 24 ms. On tmpfs the same bed
reached the load in under 3 minutes instead of 15, and the load ran with no 503 after its first minute. So
`fullbed.sh` runs on `/dev/shm`. Earlier beds on disk (`bed.sh`, the `halfcheck` bed) ran without a seed under
load, or at lighter load.

**The run at 62 MB a member** (`B=/dev/shm/...`, TARGET 60 MB, RATE 4, `splitAt` 0.5 MB above the largest member;
raw: `tests/m7/raw/bf62-fullbed/b60/`):

| Mark | Minute of load | Leader's SQLite |
|---|---|---|
| Load starts | 0 | 62,312,448 |
| `MetaSplit` (crossed on its own) | 2.5 | 63,033,344 |
| Seed | 3.6 | 63,352,832 |
| `MetaDropped` | 4.6 | 60,805,120 |
| Load stopped | 5.7 (1.1 after `MetaDropped`) | |
| Slim done (unloaded) | +1.0 | 5,169,152 |

- The load sent 1,362 commands: 1,219 comments and 6 issues answered 201, and 137 releases answered 422 because the
  bed's repository has no `main`. 0 got 503 by the client's count, and 0 were cut at the tail.
- 6 issue pairs went to `pairs.json`. The bed has no hook sink, so `after` did not run.
- `halfcheck` passed on all three members. Each `comment` table took 11 pages and about 22 s: 21,225 rows, 20,539
  slimmed and filled. Each `issue` table: 14 rows, 6 slimmed and filled. `review`, `release` and
  `agent_task_meta` held no rows. Every member filled the 20,000 seeded comments and 539 from the load before the
  seed. The 686 rows a member wrote after the seed were not slimmed, as designed.

**The run at 451 MB a member**, the size the plan named (TARGET 451 MB, RATE 4, `splitAt` 0.5 MB above the largest
member; raw: `tests/m7/raw/bf62-fullbed/b451/`):

| Mark | Minute of load | Leader's SQLite |
|---|---|---|
| Load starts | 0 | 451,678,208 |
| `MetaSplit` (crossed on its own) | 2.6 | 452,472,832 |
| Seed | 3.5 | 452,743,168 |
| `MetaDropped` | 4.6 | 452,947,968 |
| Load stopped | 5.7 (1.1 after `MetaDropped`) | 438,235,136 |
| Slim done (unloaded) | +15.1 | 13,332,480 |

- The load ran 343 s at 4.0 a second, with none skipped. 1,226 comments and 6 issues answered 201, 138 releases
  answered 422 (no `main`), and 0 answered 503, 429 or 5xx. A comment took 235 ms at p50 and 3,067 ms at p99.
- The slim took 15.1 minutes unloaded, about 10,000 rows a minute. The leader went from 453 MB to 13 MB.
- `halfcheck` passed on all three members in 2 min 51 s, in 240 pages. Each `comment` table took 76 pages: 151,232
  rows, 150,536 slimmed and filled, 0 missing, twice, differ or kept. Each `issue` table: 14 rows, 6 slimmed and
  filled. In all: 451,626 slimmed rows, all filled.
- 46 calls answered 503 at the edge outside the load: during the users step, which retries them. The client's own
  table, which counts every load call at its first answer, has none.
- At about 1.1 s a 2,000-row page here, the full row's 2.33 M seeded rows are about 1,170 pages a member, about
  21 minutes with the members at once [inference].

**The feed clause: a follower, not the idle cursor** (the lead's ruling, 2026-12-09). BF-62's "pre-split feed
cursors continue with no 410" means a consumer that keeps reading across the split keeps its place. It does not mean
the ring holds the cursor for a reader that never comes back.
- **Why the idle cursor gets 410.** The ring keeps the last 10,000 entries (`FEED_RING`, `crates/git/src/feed.rs`
  `ring_floor`). The full row writes far more between `before` and `after` [inference from the constants]:
  - the 2.4 h load at 1.6 to 4.6 entries a second (the calibration rows), about 14,000 to 40,000 entries;
  - the slim, about 70 seeded rows an entry (`SLIM_BYTES` 128 KiB of 1,800-byte rows), about 56,000 entries for
    3.9 M rows. Run 8 went from index 861 to 8,437 slimming only 140,000 rows.
- **`row.mjs follow`** polls from `before`'s cursor every 10 minutes, through the load, the split, the restore, the
  slim and the check, until `after` stops it. Each poll moves the cursor to the answer's and logs its status and the
  entries it moved past. A 5xx or 429 keeps the cursor and polls again within a minute.
- **Pages:** on a 410, or when one poll finds more than 5,000 entries since the last one (half the ring). The second
  would mean the poll spacing, not the split, nearly caused a 410.
- **Pass:** no poll got 410, at least one answered 200, and no poll moved more than 5,000 entries.
- **`after`** stops the follower first and reports its summary as `follow`. Its own read of the cursor left idle
  since `before` is **informational, labelled as ring retention** (FEED_RING 10,000, `ring_floor`). A 410 there is
  not the split failing.
- `run7.sh follow` starts it after `before`, apart from the chain, and `down` stops it on any exit. The start
  command now runs `… before follow imagecheck load slim halfcheck after down`.

**The follower in the bed** (451 MB a member, the same run as above with FOLLOW_EVERY 1 minute; raw:
`tests/m7/raw/bf62-fullbed/follow/`). It polled from `before`'s cursor, before the load, until after `halfcheck`:
26 polls in 24.5 minutes, all 200. It went from index 62 to 3,301 with no 410 and no page, and moved at most 248
entries between polls.

| Polls | Minutes | Through | Entries a poll |
|---|---|---|---|
| 1 to 3 | 0 to 2 | the load (`MetaSplit` at 2.6) | 0 to 218 |
| 4 to 7 | 3 to 6 | the seed (3.6), `MetaDropped` (4.7), the load's stop (5.7) | 179 to 248 |
| 8 to 22 | 7 to 21 | the unloaded slim (15.1 minutes) | 75 to 197 |
| 23 to 26 | 22 to 24.5 | `halfcheck`, then the stop | 0 |

- `halfcheck` passed again: 451,629 slimmed rows filled, with 0 missing, twice, differ or kept.
- **The chain.** A $0 stub chain (`follow stub-ok stub-fail`) started the follower apart from the chain, ran on, failed,
  and its teardown's `down` stopped the follower ("follower stopped"), leaving no follower process.
- **The page path.** A one-off follower with FOLLOW_PAGE 100, started from the stale `before` cursor against the
  same bed, moved 2,655 entries in one poll. It paged, wrote a `PAGE: follow:` mark, and reported `pass: false`.
- **The row's 10-minute spacing stays inside half the ring** [inference]:
  - during the load, 1.6 to 4.6 entries a second is 960 to 2,760 entries a poll;
  - during the slim, about 56,000 entries over about 10 h is about 930 a poll.
  A poll past 5,000 would mean the group appended faster than the calibration rows measured, and it pages.


**What the bed does not prove.** It has no meter, so the stage pages are proven by the native cases and the stub
chain. It has no git cache shard, so branch steps go as comments. One workerd proves the wiring, not the hosted
row's 50/s, which three calibration rows measured.

**The hosted row's start command** (on the lead's GO only; fresh prefix `graft-m7full`, which nothing under that name
holds in the account or on the orb):

```
amp orb service start m7full --command 'cd <repo> && P=graft-m7full SERVICE=m7full STOP=130 SHARD_INSTANCE=standard-4 \
  SEED_TARGET=7000000000 LOAD_RATE=50 LOAD_STOP=115 CAL_USERS=960 ROW_MAX=72000 \
  STEP_MAX=seedrows=18000,users=5400,load=12600,slim=50400,halfcheck=5400,before=1800,after=1800 \
  STEP_PAGE=build=1.5,users=4.5,seedrows=33,halfcheck=1.5 \
  bash tests/m7/wp4/run7.sh chain prep build push init sites appsinit siteday genesis install apps tools mint ops \
    seed pre1 users seedrows before follow imagecheck load slim halfcheck after down'
```

- **Stops:**
  - The chain's STOP of $130 on the prefix kills the row and tears down. So do any non-zero exit, a step past its
    STEP_MAX, and ROW_MAX (20 h: the plan's about 17.5 h, with the slim's 10 h as an estimate).
  - The load's own stop is $115 since the row's start, leaving room for the drain and teardown.
- **Pages,** at 150% of each stage's plan high, as `PAGE` marks in `marks.log`, which the check-ins forward to the
  lead:
  - per step: users $4.5, seed $33, check $1.5;
  - per stage in `load`: load $50 (about 250,000 commands to the seed at $101 to $130 a million, $25 to $33) and
    restore $89 (the restore's $30 to $39 plus about 160,000 commands held through it, $16 to $21);
  - the slim's projection past $17, and its spend past $25.5.
- **Steps the row drops:** `split`, whose `splitAt` and `force` the full row must not use, and `idle`, `write` and
  `f310`, which earlier rows measured.
- **The 7.0 GB seed** is about 3.9 M rows at 1,800 bytes, under `SPLIT_AT` (7.52 GB) by about 0.5 GB, which the load
  crosses. Earlier seeds went at about 3.0 to 3.8 s a 10,000-row batch (runs 8 and 13), about 3.3 h for 390
  batches. Its STEP_MAX is 5 h.
- **`after`** checks the bodies, the follower's summary (above), deliveries in order (from the client's `pairs.json`), LF-17's line,
  and that each member is under half its size before the split. Its 100-row `metaHalf` sample remains beside the
  whole-table check.

## BF-62's full row on graft-m7full: stopped in the load, the leader churns at 50/s on a 7 GB member (2026-12-11, main `dc88261c`, the operator's GO)

**Result: fail, stopped by the lead's ruling at 00:51Z and torn down clean, $30.94 on the prefix.** The seed reached
7.02 GB a member (2.34 M rows) in 26 minutes, far ahead of plan. The load then ran 24.5 minutes at 50/s of BF-62's
mix. In that time the group's leader went from term 4 to term 54, every member leading in turn. 59,097 of 72,952
calls (81%) were answered 503, and the client's committed rate was 0.9 commands a second against 50 offered. The
leader's SQLite grew from 7,018 MB to 7,036 MB (about 1 MB a minute), so `SPLIT_AT` (7,516 MB) was about 8 hours away
at that rate, and no split, restore, slim or half-check ran. The gate is 50/s of the mix up to a natural split, and
the 50/s half already fails. A forced split under this leader would not meet it, so the lead chose to stop
(T-01a17bda, option 1). The release-POST 422 the lead asked to watch did not occur (0 of 6,896); 98 PR 422s and 79
401s did (below). Raw: `tests/m7/raw/bf62-full/`.

**What this row proves.** At 50/s of BF-62's mix, a 7 GB repository group's leader does not hold leadership: it sheds
most commands at its inbound bound, its followers stop seeing progress for a second or more at a time, and leadership
moves about every 30 seconds. The split rate (about 5.5 MB a minute of growth, 0.5 GB in about 90 minutes) cannot be
reached with this mix on a member of this size. The same churn appeared at 100/s on a 0.45 GB member in the fourth
calibration row ("Leader churn trace"); at 7 GB it starts at 50/s.

### Timeline and spend

| Step | Time (UTC) | Result |
|---|---|---|
| Prep through seed | 23:00 to 23:13 | 13 minutes, against 16 planned |
| Users, 960 | 23:13 to 00:00 | 46.5 minutes |
| Seedrows to 7.0 GB | 00:00 to 00:26 | 2.34 M rows, 7,018 / 7,016 / 7,016 MB; about $21 of `do_rows` |
| Before, follow, imagecheck | 00:26 to 00:27 | Pass |
| Load, 50/s, 240 clients, 960 users | 00:27:08 to 00:51:40 | 72,952 calls, 59,097 answered 503, 13,795 answered 2xx; terms 4 to 54 |
| Evidence capture | 00:47 to 00:51 | Workers Logs of the four scripts from 00:26, member `/status` and `/stats?summary=1`, the clients' live progress |
| `/stop`, then SIGTERM to the chain | 00:51:40, 00:54:05 | 240 of 240 clients stopped; `down` ran from the EXIT trap |
| `down` | 00:54 to 01:01:08 | Read-back `{"scripts":[],"containers":[],"buckets":[],"queues":[],"secrets":[],"do":[]}`, exit 0 |

The prefix's meter read **$30.94** at its last read before teardown (the meter drops a deleted application's rows,
so later reads under-count). The load stage cost $6.61 of it in 24.5 minutes.

### The load's answers

From the client's `step` line (`cal.jsonl`), by call:

| Call | n | 2xx | 503 | Other |
|---|---|---|---|---|
| comment | 48,454 | 8,485 | 39,922 | 47 × 401 |
| ref (branch step) | 13,549 | 2,278 | 11,252 | 19 × 401 |
| release | 6,896 | 1,156 | 5,730 | 10 × 401; **0 × 422** |
| tree | 2,278 | 823 | 1,452 | 3 × 401 |
| commit, patch, pr, merge, issue | 1,767 | 921 | 733 | 98 × 422 (pr), 15 × 409 (merge) |

The 503s by reason: shed at the leader's inbound bound 53,723, tier rows unanswered 4,911, no leader 121, other 342.
p50 of a comment was 6.7 s and p99 62 s. The edge answered 2,901 writes in the load's first full minute and 3 to 1,600
in each minute after 00:30 (`edge.jsonl`, by minute).

### Why the leader steps down (from the captured logs)

Per-term timeline (`terms.tsv`, from the driver's 10 s reads of each member's role; 48 terms in 24.5 minutes). The
first ten:

| Term | Leader | First seen | Last seen | Commands in flight at first sight |
|---|---|---|---|---|
| 4 | a | 00:27:38 | 00:31:10 | 0 |
| 5 | b | 00:31:22 | 00:31:22 | 759 |
| 6 | none | 00:31:45 | 00:31:45 | 772 |
| 7 | b | 00:31:58 | 00:32:11 | 907 |
| 8 | c | 00:32:24 | 00:32:48 | 528 |
| 9 | a | 00:33:01 | 00:33:51 | 703 |
| 11 | c | 00:34:06 | 00:34:18 | 610 |
| 12 | none | 00:34:31 | 00:34:31 | 761 |
| 13 | b | 00:34:48 | 00:34:48 | 835 |
| 14 | none | 00:35:08 | 00:35:08 | 1,033 |

What ended the terms, from each member's own lines (`member-lines.txt`) and its request events
(`member-minutes.tsv`):
- **Three were the leader's own `STEP_DOWN` on `CommitErrors`** (00:40:19 c, 00:40:39 b, 00:42:49 a): 3 of 5 to 50
  calls to each follower failed in its 10 s window, above 5%.
- **The rest were the followers withholding on `suspect` reports.** The edge sends a `suspect` report to both
  followers each time a command's receipt misses CALL_DEADLINE (1 s). `/suspect` went from none to 300 a member in
  10 s at each change, the first at 00:30:00 to 00:30:40, when the first leader (a) handed over to b. No member
  campaigned on its own.
- **No CPU, memory or eviction event on a leader.** No `exceededCpu` or `exceededMemory` outcome on any member. The
  leaders used 0.3 to 3.5 s of CPU a minute (`member-minutes.tsv`, `cpu_s`), well under one core. One member object on
  site a that is not a voter of this group reset once on a storage error ("Internal error in Durable Object storage
  caused object to be reset", 00:37:29, 19 lines from one event).
- **The leader's input queue is the bottleneck, not its CPU.** Every leader sat at its client bound: `inbound shed
  /commit: 256 client handlers open at limit 256` (77 lines, each summing up to 600 sheds), `open high 200` with
  `/outcome` and `/commit` holding the slots. The leader's `/commit` handler wall reached p99 3.4 to 7.5 s and the
  edge's `/outcome` wait 9.9 to 14.8 s, while its CPU per `/commit` stayed at p99 26 ms. `slow input raft: transit
  4,240 ms … gate 396 tx, oldest 3,960 ms` (528 lines on site a): a follower's `/raft` call waited 4 s behind the
  leader's open transactions. So appends left the leader late, the followers saw no progress for over a second, and
  the edge's missed receipts turned that into `suspect` reports from two colos.
- **Alarms add to it but are not the trigger.** 84 alarms on the three voters ran 1 s or more (p50 2.6 s, max 8.8 s);
  the `snap` step is most of them (`alarm steps over 100ms: snap 1,506 ms [awaits 11 …]`). Of the 34 leader changes
  seen by `/commit` owner in 10 s buckets, 16 had the outgoing leader in an alarm of 1 s or more in that or the two
  buckets before; 18 did not.
- **The dependency reads are slow behind the same queue.** On the last leader (a), each command's `Tokens` and
  `Names` reads took p50 1.6 to 1.7 s and p99 18 to 19 s (`depsMs`), and 371 gave no fold (`depFails`: names 180,
  tokens 191).

Per-member size and latency at the stop (`members-live.jsonl`, `member-minutes.tsv`):

| Member | Role at 00:51 | SQLite | `/commit` p50 / p99 (wall ms) | `/read` p50 / p99 | CPU per `/commit` p99 | Leader `commitMs` p50 / p99 |
|---|---|---|---|---|---|---|
| a, `repo:196608#1#f0` | leader, term 52 | 7,036 MB | 3 / 7,348 | 295 / 2,950 | 26 ms | 7.5 s / 36.4 s |
| b, `repo:196608#4#f1` | follower | 7,016 MB | 0 / 1,481 | 481 / 1,540 | 13 ms | 12.2 s (n 120) |
| c, `repo:196608#1#f2` | follower | 7,016 MB | 2 / 1,827 | 614 / 1,166 | 2 ms | 18.4 s / 36.9 s |

### The 401s are a wrong answer

79 writes from valid PATs were answered 401 "Bad credentials" (`edge-401.txt`: ray, route, wall and the member's
refusal for each). Every one came from the load client, whose 960 tokens all answered 2xx on other calls in the same
minutes. The cause is in the code path, and the logs show it on 57 of them:
- `decide` fails closed on a dependency the leader could not read: the host leaves an unread chain out of `deps`
  (`workers/site/src/host.rs`, `read_deps`), and `check_credential` then refuses
  `CredentialRefusal::NotRead(chain)` (`crates/identity/src/credential.rs`).
- Every renderer maps any `Unauthorized(_)` to 401 "Bad credentials": `crates/api/src/release.rs`, `rest.rs`,
  `repos.rs` and the others for issue commands, `RefusedWire::of` (`crates/git/src/group.rs`) to status 401 for a
  push, which `ref_refused` (`workers/edge/src/agents.rs`) renders 401.
- The logs: 41 refused `Unauthorized(NotRead(Names(..)))` and 16 `Unauthorized(NotRead(Tokens(..)))`, with walls of 26
  to 50 s. The other 22, all ref writes, log no refusal line because the push path does not log one; their walls
  (38 to 40 s) and the leader's 371 `depFails` match the same cause [inference].

So a shed or timed-out credential read on the leader is answered as if the token were bad. A client that believes it
drops a working token. It should be 503 with Retry-After, as a shed write is. This is a product bug on its own,
separate from the churn (F-row to be assigned by the lead).

### Cause analysis ($0)

**The leader churns because its appends wait behind its own client transactions, not on CPU, memory or the
network.** The chain, from the captured logs [measured unless marked]:
1. At 50/s each command holds a leader handler for seconds. Its dependency reads (the caller's `Tokens` and `Names`
   shards) take p50 1.6 to 1.7 s and p99 18 to 19 s (`depsMs`), and the leader's commit cycle p99 is 28.6 s
   (`cycleMs`). By Little's law, 50/s × about 7 s is about 350 handlers open, over the inbound bound's floor of 256
   (`INBOUND_FLOOR`, `workers/site/src/openbytes.rs`), so the bound sheds (53,723 shed 503s).
2. The open handlers hold the member's input gate: `slow input raft: transit 4,240 ms … gate 396 tx, oldest
   3,960 ms`. A `/raft` round to the followers leaves only after them, so the followers see no progress for over
   CALL_DEADLINE (1 s).
3. The edge's receipts miss CALL_DEADLINE for the same reason, and each miss sends a `suspect` report to both
   followers. With no progress for 1 s and reports from two colos, the followers withhold their promises
   (`on_suspect`'s `late` rule, `crates/raft/src/member/election.rs`), and the next member wins. It inherits the
   same queue of retries and goes the same way 10 to 60 s later. Three leaders stepped down on their own
   `CommitErrors` first, for the same reason.
4. The `snap` alarm adds 1.5 to 6.2 s gaps on the members (84 alarms of 1 s or more), and in 16 of the 34 changes the
   outgoing leader was in one, but 18 changes had none [measured]. So it amplifies the churn and does not cause it.

**Why at 7 GB and not on the earlier rows at 50/s [inference].** The fourth calibration row held 50/s on a 0.45 GB
member with no refusal, and the same churn appeared there only at 100/s. At 7 GB each command's storage work is
slower: the leader's confirms took p99 1.6 s (`confirmMs`, max 4.4 s) and its applies p99 4.4 s (`applyMs`); this row has no
like-for-like reading on a small member to compare with [unverified]. That lengthens each handler's hold enough to push 50/s over the bound. The dependency
reads' wait is F334's open finding ("the reads wait on the leader's way out, not at the shards"), and it grows the
same way.

**The bed does not reproduce it at 1.5 GB, and cannot reach 7 GB on this orb.** `fullbed.sh` at 1.53 GB a member
(510,000 seeded rows), 12/s and 48 users, ran 9.4 minutes of load (`tests/m7/raw/bf62-full/bed-1.5g/`): terms 2 to 4,
two changes in all (one `StepDown { why: LoopLag }` right after a 2.7 s alarm, one transfer home), and no 503 at all.
The bed needs three members on tmpfs, and the orb's 7.9 GB `/dev/shm` holds about 2 GB each, so a 7 GB member cannot
be seeded here. Its leader grew 4.7 MB in 9.4 minutes with every command answered, about 700 bytes a command on the
bed's `nogit` mix [measured]; the hosted plan assumed about 2 KB a command. If the hosted mix grows a 7 GB member at
anything like that rate, 0.5 GB to `SPLIT_AT` takes about 4 hours at 50/s even with no churn [inference].

**The smallest fixes, each still to be proved:**
- **The churn:** bound the leader's client handlers so its appends never wait a full CALL_DEADLINE behind them. Today
  the bound is `max(INBOUND_FLOOR 256, drain × COMMIT_RECEIPT)`. A floor tied to what the leader drains in under
  1 s (here about 50) keeps the gate short, so the followers see progress and nobody withholds. The edge then
  answers the excess 503 sooner. That fixes leadership and not throughput, so BF-62's 50/s still fails until a
  command's hold falls, which is F334's dependency-read wait plus the 7 GB apply and confirm times.
- **The split rate:** whether 50/s of this mix can grow a 7 GB member to `SPLIT_AT` in the plan's 90 minutes at all,
  given the bed's about 700 bytes a command. A gate that needs the split could set its threshold from a measured
  growth rate, or seed closer to `SPLIT_AT`.
- **The 401s:** render `CredentialRefusal::NotRead(_)` as 503 with `Retry-After`, as a shed write is, in the
  renderers that now map every `Unauthorized(_)` to 401 (`crates/api/src/*.rs`, `RefusedWire::of`). `decide` stays
  unchanged and fails closed. A real bad token still gets GHES's 401 "Bad credentials" bytes, and only a refusal for
  an unread dependency changes. Its test: a command whose `Tokens` dep is left out renders 503, and one with a
  revoked token still renders 401.

Any rerun goes back to the operator.

## F354 in the bed: the hosted churn reproduced at 4/s, and fix 1 holds leadership only where storage is not saturated ($0, 2026-12-11, branch `f354-bed`, the lead's GO)

**Result.** The bed shows the 7 GB churn with the hosted mechanism, and fix 1 (the leader's client bound at 0.8 s of its
drain) is not enough on its own. With a stand-in for the 7 GB member's storage and dependency reads, a scaled 4/s
load moved leadership up to 8 times in 5 minutes through followers' withheld promises, as on graft-m7full. With no
stand-in the same load held one term with no 503. The fix keeps the leader's appends off its client transactions
(follower transit p50 9 to 27 ms), but leadership still moved in every arm where the stand-in saturated the disk,
now through the leader's own `STEP_DOWN` on `CommitErrors` and `Confirm` instead of withheld promises, and it sheds
more. So 50/s on 7 GB needs the hold per command cut, not only a lower bound. Raw: `tests/m7/raw/bf62-f354bed/`
(`arms.jsonl` is one summary line per arm from `summ.py`).

### The bed and the stand-in

- The bed is `tests/m7/wp4/load/fullbed.sh` (KEEP=1), three sites and the edge in one local workerd: 451 MB a member,
  480 users, 240 clients and BF-62's mix. `COLOS=LAX,ORD` gives each request a random colo, so the edge's `suspect`
  reports name two colos, as the hosted edge's do. Without it every bed request is LAX and no follower can withhold
  (SUSPECT needs two colos).
- **The bed's ceiling is the workerd main thread, at about 4/s.** At 50/s it held about 2,850 commands in flight and
  answered 0.8 a second; at 8/s it moved leadership 10 times with 49% 503s. Either way the one thread that runs every
  site and the edge was at a full core [measured: `/proc` per thread, 10 s samples]. Hosted members used 0.3 to 3.5 s
  of CPU a minute, so churn above 4/s here is CPU starvation, not F354. Every arm below logs the main thread
  (`cpumain.txt`), and an arm at 95% or more is read as starvation.
- **The 7 GB stand-in** (`/stats?disk=`, test installs, `workers/site/src/faults.rs`, `Disk`) adds waits, not CPU:
  - storage: one disk with group commit. A transaction confirms `c` ms plus 1 ms a statement after the sync before it,
    every send and reply waits for the confirms before it (the output gate), and an input that applies entries adds a
    lognormal apply delay (`a`, p50-p99) on the same disk;
  - dependency reads: each command's batch waits for the gate, then one lognormal delay (`d`, p50-p99), as graft-m7full's
    reads waited on the leader's way out.
  - "Hosted" means graft-m7full's leader: confirm p50 61 / p99 1,592 ms over p99 1,475 statements, apply age p50 514 /
    p99 4,419 ms, dependency reads p50 1.6 to 1.9 / p99 18 to 27 s.
  - Two settings: **cal** `c30+1000, a80-700, d1700-19000` (deps as hosted, storage below saturation at 4/s) and **sat**
    `c40+1000, a500-4400, d1700-19000` (apply as hosted, which saturates the stand-in's one disk at 4/s, since every
    input that applies pays it serially).
- Fix 1 is the bound's hold and floor scaled by 4/50 through the test knob: (b) is today's bound (`hold=2000`, floor 256
  scaled to 20), (c) is fix 1 (`hold=800`, floor 64 scaled to 4), and "floor 256" is today's floor unscaled. The second
  build under test (arms `p` on) also had fix 1 as code (below); the knob overrides it on every voter.

### The arms

Each arm is 5 minutes of load at the rate shown. "Transit" is a follower's `/raft` input from the leader's fetch to its
handler, p50 / p99, and "slow" the inputs of CALL_DEADLINE (1 s) or more (`/stats` `inputWait`). "Reports" are `/suspect`
reports the followers stepped, and "withheld" those that started a pre-vote, from each member's election trace.

| Arm | Rate | Bound | Terms | 503 share | Answered/s | Follower transit p50 / p99, slow | Reports, withheld | Leader deps / cycle p50 (s) | Main thread p50 / max |
|---|---|---|---|---|---|---|---|---|---|
| (a) `p` no stand-in | 4/s | today | 67, 0 changes | 0% | 3.60 | 2 to 4 / 27 to 41 ms, 0 | 0, 0 | 0.008 / 0.27 | 92% / 99% |
| (b) `q` cal | 4/s | today | 67 to 68, 1 change | 46% | 1.75 | 19 to 28 / 356 to 705 ms, 2 | 20, 0 | 2.3 / 1.5 | 86% / 96% |
| (c) `r` cal | 4/s | fix 1 | 68 to 69, 1 change | 76% | 0.56 | 9 to 27 / 212 to 235 ms, 0 | 11, 0 | 2.1 / 2.3 | 79% / 93% |
| (b) `s` cal | 4/s | floor 256 | 69 to 77, 8 changes | 31% | 2.42 | 21 to 40 ms / 4.5 to 10.2 s, 502 | 354, 26 | 4.9 / 4.3 | **97% / 99%** |
| (b) `v` cal | 2/s | floor 256 | 77 to 78, 1 change | 0% | 1.78 | 6 to 27 / 327 to 465 ms, 0 | 3, 0 | 2.0 / 1.6 | 50% / 76% |
| (b) `y` cal | 2/s | today (10) | 83, 0 changes | 34% | 1.14 | 13 to 28 / 211 to 273 ms, 0 | 24, 0 | 2.3 / 2.2 | 54% / 73% |
| (c) `z` cal | 2/s | fix 1 (3) | 83, 0 changes | 72% | 0.36 | 13 to 28 / 146 to 353 ms, 0 | 24, 0 | 1.8 / 2.0 | 47% / 67% |
| (b) `w` sat | 4/s | today | 78 to 80, 2 changes | 52% | 1.57 | 72 to 101 ms / 5.0 to 7.6 s, 563 | 117, 2 | 2.6 / 1.3 | 84% / 95% |
| (c) `x` sat | 4/s | fix 1 | 81 to 83, 2 changes | 78% | 0.51 | 38 to 45 ms / 2.4 to 3.4 s, 121 | 42, 1 | 2.4 / 2.4 | 78% / 93% |

The control is clean (condition 2): (a) held one term with no 503, as the stand-in-free 4/s control before it did (`e`,
term 54, 0 503s). Its main thread ran at 92% p50, about the same as (b) and (c), so the gap between (a) and the rest is
the stand-in's waits, not CPU [inference: the injected delays are timers, and (b), (c), `w` and `x` ran at or below (a)'s
CPU]. `s` is starvation by condition 1 (97% p50), so its 8 changes are not evidence; `v` reran it at 2/s.

An earlier build of the stand-in drew one delay per dependency read and serialized every confirm with its fixed
cost, so a batch's `all` was the slowest of dozens of draws and the disk saturated at any setting. Its arms (`g` to
`l`, raw `g-b-disk-floor20` to `l-c-c1ms-fix1`) churned 5 times at today's bound and 4 with fix 1, with the same
mechanism as `w` and `x`. They are kept as raw and not counted.

### (b) shows the hosted mechanism, at saturation

In `w` (sat, today's bound), condition 3's three signs appear together, as on graft-m7full:
- **The leader's appends wait behind its own client transactions.** Follower `/raft` transit p99 was 5.0 to 7.6 s with
  563 inputs over CALL_DEADLINE, and the sender's gate at those sends held p50 22 to 51 unconfirmed transactions, the
  oldest p50 1.3 to 1.7 s. The slow-input lines (here from the first stand-in's arm `g`; `w`'s were lost to a bed
  restart) have the hosted shape: `slow input raft: transit 3463ms (sender:
  queued 1ms before its fetch, gate 120 tx, oldest 5063ms ...)`, against graft-m7full's `transit 4,240 ms … gate 396 tx,
  oldest 3,960 ms`.
- **The followers withhold.** 117 suspect reports from two colos reached them, and 2 started a pre-vote.
- **The leaders step down.** The leaders of `w` and `x` also logged their own `STEP_DOWN` on `CommitErrors` and on
  `Confirm` (p99 1.7 to 3.7 s), as graft-m7full's three `CommitErrors` step-downs. Which of the two ended each term is
  not split [unverified].

Below saturation the mechanism does not start. In `q` (cal, today's bound at 4/s) follower transit stayed under 0.7 s
with 2 slow inputs, 20 reports withheld nothing, and the one change was a `STEP_DOWN` on `LoopLag` (a 2 s loop lag
on the bed's shared thread). At 2/s, `y` held one term and `v`'s one change was a `CommitErrors` step-down at the load's
start, both with transit p99 under 0.5 s and no slow input. With dependency reads at the
hosted 1.7 s but storage under the disk's capacity, the leader's appends do not queue a second behind its transactions
at either bound.

### (c): fix 1 holds the appends, not leadership

- **What it does.** The leader holds 0.8 s of its drain, so it sheds early: 76 to 78% of commands at 4/s against 46 to 52%
  at today's bound, and 72% at 2/s against 34%. Follower transit falls: in `x`, p99 2.4 to 3.4 s with 121 slow inputs,
  against `w`'s 5.0 to 7.6 s and 563. In `r` it stays at 212 to 235 ms with no slow input. The followers withheld once in
  `x` against twice in `w`.
- **What it does not do.** Under the saturated stand-in, leadership still moved twice in `x`, as in `w`. Its leaders
  stepped down on `CommitErrors` and `Confirm`, because the disk, not the client queue, held each transaction's confirm
  for seconds, so the appends behind it waited however few client calls were open. In `r` the one change was a
  `Confirm` step-down (p99 1,163 ms, 6 of 6 slow).
- **Throughput.** It answered 0.51 commands a second at 4/s offered under sat and 0.56 under cal, against today's bound's
  1.57 and 1.75: about a third. At 2/s (`z`) it answered 0.36 against `y`'s 1.14.

**What that implies for 50/s hosted [inference from a scaled bed].** The bed is scaled 12.5 times down in rate with
the hold per command as hosted, so its shares carry over, not its rates. If they do, fix 1 at 50/s on 7 GB would answer
about 13 to 14% of offered commands (`x` 0.51 and `r` 0.56 of 4), about 6 to 7 a second. The bed's today-bound arms
answered 39 to 44%, while graft-m7full answered 19% of calls 2xx (13,795 of 72,952), so the bed is kinder than the
hosted row and the share is rough. Either way fix 1 sheds more and still moves leadership while storage holds the
leader's confirms for seconds. These figures come from a 451 MB member with injected waits at 4/s, not from a 7 GB
member at 50/s.

### What 50/s on 7 GB needs beyond fix 1

Little's law sets the bar: a command holds a leader handler for its dependency reads, its wait in the queue, and its
entry's confirm and round. At 50/s, a hold of H seconds keeps 50 × H handlers open, and fix 1 allows about 0.8 s of
drain (40 at 50/s). So every command must finish in about 0.8 s at the leader, against graft-m7full's `commitMs` p50 7.5 s.
From (b) and graft-m7full:
- **Dependency reads (F334): the largest term.** The bed's leader read p50 2.0 to 2.6 s with the hosted wait, and
  graft-m7full's p50 1.9 s, p99 27 s. They are the whole budget alone. The bed's cycle tracked them: with reads at 8 ms
  ((a)) the cycle p50 was 0.27 s; with reads at 2 s ((b), (c)) it was 1.5 to 2.4 s. They need to fall to about 0.3 s p50
  (the 50/s calibration rows' 0.9 to 1.0 s is already too slow) and their p99 under CALL_DEADLINE. F334's per-group
  front (plan (iii)) or fewer reads a command is that work; no bound reaches it.
- **Confirm and apply time.** The leader's confirm (graft-m7full p50 61 / p99 1,592 ms over p99 1,475 statements) holds
  every append behind it. The bed tips from holding to churning when the apply stand-in fills the disk (`w` against
  `q`). At 50/s the leader's storage must take under 20 ms a command on average (1/50 s), or the disk saturates and the
  `Confirm` and `CommitErrors` step-downs return. graft-m7full's leader batched about 56 commands an entry (252
  entries for 14,184 commands), and its confirm grew with the statements an entry wrote, p50 61 ms at 10 statements to
  p99 1,592 ms at 1,475 [measured], about 1 ms a statement [inference]. A full 56-command entry at about 1,475 statements is then
  about 1.5 s, 27 ms a command: about 1.3 times the budget before any apply work. So fewer statements a command, or a
  confirm that does not grow with them, is the lever [inference]. The sat arms charge graft-m7full's apply age (p50 514
  ms) as disk time, but that age includes the commit round, so sat overstates apply and is an upper bound.
- **Then fix 1 holds leadership.** With the per-command hold under about 0.8 s and storage below saturation, the bed's
  arms at that point (`q`, `r`, `y`, `z`) held the appends under 0.7 s, and the bound only trims the tail. Below that,
  it moves the loss from churn to 503s.

**For the BF-62 rerun:** not now. A hosted rerun after fix 1 alone would, by this bed, still move leadership on 7 GB and
answer a smaller share. It is worth Ben's spend once the dependency reads are under about 0.3 s p50 (F334) and the 7 GB
leader's storage is under about 20 ms a command, or, sooner, as a hosted check of fix 1's share and step-downs at 50/s
with the follower transit logged [inference].

### Fix 1 is built and held

The lead held fix 1 (thread T-01a17bda, 2026-12-11): in this bed it answered about a third of today's bound (0.51
against 1.57, 0.56 against 1.75 commands a second) while leadership still moved, and it would tighten every
production leader on its next site day for no gain until F334's reads fall. It is on branch `f354-fix1`: while a member
leads, its client bound is `min(INBOUND_MAX, max(64, 0.8 s × drain))`, a follower keeps `max(256, 2 s × drain)`, and the
host sets the role after each step. That branch carries its test, `tests/m0carried/plant357.py` mutants 9 to 11, the
design edit and the decision entry `leader-inbound`, so design and code land together. It is adopted only once a bed
with fast dependency reads shows it holding leadership with answered commands no lower than today's bound.

## F0 to F3 and the search cut: fast reads alone hold leadership at 4/s, fix 1 still sheds, and the cut takes 2.3 statements off a command ($0, 2026-12-11, branch `f354-search`, the lead's GO)

**Result.** With the stand-in's dependency reads at what F334's design should deliver (`d300-900`), today's bound held
one term at 4/s with no 503 and every comment and issue answered (F1). Fix 1 on the same reads shed 27% (F2), so it
does not meet its flip. Storage at 0.7 ms a statement (F3) also held, with 1% 503s. The search cut (`decisions/
DECISIONS.md`, "`search-diff`") took the leader's statements from 14.2 to 11.9 an answered command on BF-62's mix
(FTS5 from 3.95 to 1.11) [measured, scaled]. Raw: `tests/m7/raw/bf62-f354bed/` (`F0-cal-today` to `P-new2`,
`arms.jsonl`, `priced.jsonl`).

### The arms

Same bed as "F354 in the bed" (451 MB a member, 480 users, 240 clients, BF-62's mix with `MIX=nogit`, `COLOS=LAX,ORD`, 5
minutes at 4/s, the workerd main thread logged), rebuilt from main `e09decb0` and seeded once for all arms. The
`release` step answers 422 on this bed (no tag target), as in every earlier arm, so "answered" below counts the
comment and issue steps, 1,080 of the 1,200 offered. "Transit" is follower `/raft` transit p50 / p99.

| Arm | Stand-in (`disk=`) | Bound | Terms | Answered (2xx of 1,080) | 503 | Leader deps p50 / p99 (s) | Cycle p50 (s) | Transit p50 / p99 (ms), slow | Main thread p50 / max |
|---|---|---|---|---|---|---|---|---|---|
| F0 | `c30+1000,a80-700,d1700-19000` | today | 2, 0 changes | 674 (62%) | 406 | 1.90 / 19.6 | 1.18 | 11 to 28 / 346 to 1,065, 5 | 76% / 93% |
| F1 | `c30+1000,a80-700,d300-900` | today | 2, 0 changes | **1,080 (100%)** | 0 | **0.54** / 1.29 | 0.40 | 16 to 34 / 701 to 719, 9 | 82% / 88% |
| F1b | `c30+1000,a80-700,d150-450` | today | 2, 0 changes | 1,078 (100%) | 2 | 0.39 / 1.25 | 0.42 | 9 to 32 / 754 to 822, 18 | 81% / 94% |
| F2 | `c30+1000,a80-700,d300-900` | fix 1 | 2, 0 changes | 756 (70%) | 324 | 0.47 / 1.18 | 0.42 | 9 to 33 / 503 to 702, 5 | 78% / 93% |
| F3 | `c30+700,a80-700,d300-900` | today | 2, 0 changes | 1,070 (99%) | 10 | 0.55 / 1.74 | 0.46 | 11 to 31 / 594 to 596, 4 | 83% / 93% |

The watch's summary lists F0 and F1b with one change each; both are its first poll moving from no leader seen to
the leader of term 2, not an election. No arm saw a suspect report or a pre-vote.

### F1 and F3 against their pass lines

The lead's lines: one term, follower transit p99 under 1 s, at least 90% of commands answered, leader all-reads
`depsMs` p50 at most 0.35 s.
- **F1 passes three of four.** One term, transit p99 701 to 719 ms, 100% answered. Its `depsMs` p50 is 0.54 s, over
  0.35 s. That line tests the stand-in, not the leader: the stand-in draws one lognormal delay per batch from p50 300
  ms, and the leader's `depsMs` adds the output gate the batch waits behind first (`workers/site/src/faults.rs`,
  `Disk`). F1b set the draw at p50 150 ms to land the measure near the line: `depsMs` p50 0.39 s, with the same
  answers and transit. So a leader whose reads take about 0.3 s answers everything at 4/s on this bed [measured,
  scaled]; F1's `depsMs` miss is the stand-in's calibration, not a leader failure [inference].
- **F3 passes three of four** on the same terms: one term, transit p99 under 0.6 s, 99% answered, `depsMs` p50 0.55 s.
- **No starvation.** Main thread p50 76 to 83% in every arm, under the 95% line "F354 in the bed" set.

So "fast reads alone hold leadership at 4/s" holds: F1 did what F0 could not, on the same storage. F1 did not fail,
so the lead's stop condition does not apply.

### F2: fix 1 does not meet its flip

Fix 1's flip is "holding leadership with answered commands no lower than today's bound". F2 held leadership but
answered 756 against F1's 1,080 (70%), and 503'd 324 (27%), with leader `depsMs` p50 0.47 s. On fast reads the bound
sheds commands today's bound answers, so fix 1 stays held.

### The search cut, priced

Two arms on F1's knobs, each with every voter's `rowsBy` read before and after (`price.sh`, `price.py`): P-old2 on
main's search code and P-new2 with the cut, both on a build whose `commit_tx` clears its counts on an empty flush (see
below). Per answered command, on the leader:

| Statements a command | P-old2 (main) | P-new2 (cut) |
|---|---|---|
| All | 14.24 | 11.94 |
| `DELETE m_comment_fts` | 1.00 | 0 |
| `DELETE m_issue_fts` | 0.98 | 0 |
| `INSERT m_issue_fts` | 0.98 | 0.11 |
| `INSERT m_comment_fts` | 1.00 | 1.00 |
| FTS5 together | 3.95 (28%) | 1.11 (9%) |
| Every other kind | 10.29 | 10.83 |

The 0.11 issue inserts left are the new issues: the `issue` step opens one and comments on it. The other kinds differ
with the batching: P-new2's leader wrote 555 entries against P-old2's 472, so more `raft_state`, digest and fold rows.
P-old2's figures are site 1's, which applied all 472 of the arm's entries, as a follower until 200 s and as leader
after (`feed_ring`, a follower's feed, left out); site 0's counts restarted when it lost leadership. Each follower
wrote the same as its leader (P-new2 12.06 and 12.08).

**In milliseconds.** At the stand-in's 1 ms a statement, the cut takes about 2.8 ms off each command's storage on this
mix, 14.2 to 11.9 ms [inference from the statement counts]. The bed's mix has no git steps (`MIX=nogit`), so its
statements a command are not the hosted ones: graft-m7full's leader wrote about 26 a command (1,475 for about 56).
The two kinds the cut removes were 25% of the hosted `bigTx` (280 `m_issue_fts` and 228 empty `m_comment_fts`
deletes of 2,067), the basis of the design's 27 to about 20 ms a command [inference]. This bed confirms what the cut
removes per comment and per issue change; it does not measure the hosted total. P-new2 held one term and answered
1,070 of 1,080 (99%). P-old2 answered 1,019 (94%) and moved leadership once at 200 s, with its main thread at 96 to 99%
around the change (p50 90%, max 99%); by the 95% line that is starvation, so neither its change nor its 5% 503s count
against main's code.

**`rowsBy` counted transactions again (fixed).** The first two priced arms gave 95 statements a command, about six
times the true count. `Host::flush` reads `txn::last_written()` after every flush, and `commit_tx` returned early on an
empty statement list without clearing it, so each empty flush counted the transaction before it again: one probe
comment counted 57 times on the idle bed. `commit_tx` now clears first; one probe then counts once
(`workers/site/src/txn.rs`). Every `rowsBy` figure before this fix, including "Rows per join" above, over-counts by
the empty flushes between transactions [inference: the counts are of the right kinds, scaled].
