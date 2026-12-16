# BF-62 on graft-m7full18: k stepped to 7, but the leader's site got no pool shards and one pool shard ran slow

graft-m7full18 (2026-12-16, main `12be8825` with `fanout-queue`, STOP $160) ran 240 clients at 50 commands a second
with the group fronts on. Placement found site 0 slow and moved home and leader to site 2. The load ran 86 minutes on
one term. `fanout-queue` worked: k stepped from 1 to 2 at 15:55 on site a's queue, at CPU 0.61, and reached 7 by
16:26. The git path still slowed: `PATCH git/refs` p50 rose from 4.2 s at 15:45 to 10.1 s, and the rolling guard
stopped the load at 17:00:06Z on "PATCH git/refs p50 10.1 s in 10 min", with 0 leader changes and 95.2% answered.
Two findings: site c, the leader's site and the config's home, held no pool shards
because the owner's record still said home 0 and so named sites 0 and 1 as the network's warm sites (open, for the
lead's ruling); and one pool shard (`git#0#pool:4`) ran its validates on for callers that had given up (F367, fixed at
$0 by `forward-ends`). The chain tore down with an empty read-back at
17:14:25Z; spend was $81.55 at the last read before teardown and $82.99 at the last prefix read during it.

Clocks: chain steps, marks and the polls are on the orb's clock. Site logs are on Cloudflare's clock, about 80 s
behind the orb's (the guard's mark at 17:00:06Z names a member-clock window ending 16:58:47Z).

## The row

| Step | Orb clock |
| --- | --- |
| Chain start, main `12be8825` | 14:04:49Z |
| `users` done, seed rows start | 15:17:45Z |
| Seed end, 2,340,000 rows, about 7.02 GB a member, digests equal | 15:32:58Z |
| Placement: site 0 slow (p50 3,972 ms); home and leader moved to site 2 | 15:33:28Z |
| Load start, at $23.49, 240 of 240 clients | 15:34:09Z |
| First k step, 1 to 2 on both warm sites | 15:55:42Z |
| GUARD: PATCH git/refs p50 10,052 ms over 4,315, answered 95.2% of 56,059, 0 leader changes | 17:00:06Z |
| Load exit 10 | 17:08:40Z |
| Teardown done, empty read-back | 17:14:25Z |

The load step's own count at its exit: 251,702 commands, $57.74 of load, $0.2294 per 1,000 commands. 30,431 merges
answered 409 "Base branch was modified", which the load counts as answered. 6,741 calls timed out at the client
(ref 1,759, tree 1,729, patch 1,721, commit 1,532). 1,988 calls answered 503, 1,983 of them the group front's shed.

## `fanout-queue` stepped k, and only sites a and b got pool shards

From the 1-minute shard poll (`/_bed/shard_status` on each site's first shard): k, that shard's queue, its CPU p99,
and the pool shards its site's ledger holds for the network.

| Minute (orb) | Site a: k, queue, CPU, pool | Site b | Site c (home, leader) |
| --- | --- | --- | --- |
| 15:45 | 1, 8, 0.59, 0 | 1, 8, 0.57, 0 | 1, 0, 0.68, 0 |
| 15:52 | 1, 120, 0.58, 0 | 1, 14, 0.58, 0 | 1, 2, 0.85, 0 |
| 15:54 | 1, 414, 0.61, 0 | 1, 15, 0.61, 0 | 1, 14, 0.84, 0 |
| 15:55 | 1 to 2, 472, 0.61, 1 | 1 to 2, 13, 0.59, 1 | 1 to 2, 3, 0.86, 0 |
| 15:59 | 3, 12, 0.60, 2 | 3, 3, 0.61, 2 | 3, 7, 0.88, 0 |
| 16:06 | 5, 3, 0.65, 4 | 5, 0, 0.61, 4 | 5, 18, 0.90, 0 |
| 16:26 | 7, 4, 0.74, 6 | 7, 3, 0.69, 6 | 7, 7, 0.92, 0 |
| 16:53 | 7, 10, 0.86, 6 | 7, 8, 0.72, 6 | 7, 16, 0.97, 0 |

The queue line held: site a's queue crossed 64 a shard at 15:52 and k stepped at 15:55, and the queue fell to 12 by
15:59. The flip check of `fanout-queue` passed: the queue fell when k stepped.

Site c never held a pool shard. Its first shard ran at CPU p99 0.84 to 0.97 from 15:52 to the end and took every
validate the edge sent it, while sites a and b split their validates over 7 shards each.

## Why site c got no pool shards: the record and the config name different homes

The placement gate moves a group by `/move` with the new home (`MoveStep::Home`), which commits the group's raft
config and leaves the owner's record in `Names` at home 0. Every reader of warm sites reads the record: the edge's
validate order (`validate_sites` on `repo.placed()`) and fanout's grant (`Grant::of`, from the record the member
joined with, which is the same record). Both agree: the warm sites are home 0 and site 1, so k and the pool shards go
there, as the design says. Site c is not a warm site under the record, so it holds k = 1 by design and takes the
validates that reach the third site in the order (hedges and failover). The gate's config-only move put the leader
on a site the record does not warm. What ran site c's first shard at CPU p99 0.84 to 0.97 (the leader's own merges, or
the third-site validates) is [unverified]: the row logged neither by site.

Making the record say home 2 is not a fix on its own. On dfbed, a `MovePlacement` to home 2 committed in `Names`
without the move Workflow bumped the record to generation 2, and the lookup then joined a new, empty generation-2
group (`repo:65536#2#f0`) that never led, so no command reached the generation-1 group that held the data
[measured, local workerd, 2026-12-16]. The bed gate must not commit the record without a real move.

## Where a PATCH's time went

The edge's `apiTiming` (1 in 100 sampled, `~/.cache/m7full18/gitprobe/edge_at_1534_1616.jsonl`, 2,611 calls) split a
`PATCH git/refs` from 15:34 to 16:16: the tier read stayed about 0.5 s and the resolve about 0.4 s, while the
remainder (the validate's wait, admission and the commit) grew from 2.5 s to 6 s. The leader's commit p50 went from
1.15 s to 1.5 to 2.2 s. Validate walls grew on the shards: site c's first shard from 86 ms to 1.2 s, and site a's
`2f33` pool shard to p90 25 to 53 s.

The guard's rolling 10-minute `PATCH git/refs` p50:

| Orb clock | 15:45 | 15:55 | 16:05 | 16:15 | 16:25 | 16:35 | 16:45 | 16:55 | 17:00 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| p50 ms | 4,230 | 4,924 | 5,796 | 6,764 | 7,489 | 8,119 | 8,833 | 9,375 | 10,052 |
| answered % | 100 | 100 | 100 | 100 | 99.2 | 95.9 | 97.1 | 96.3 | 95.2 |

## One pool shard ran slow: `git#0#pool:4` (F367)

`git#0#pool:4` (`e9e2`, ord07, the same image and instance type as its siblings) started at 15:50:56Z and caught up
before it served. Its validate walls then went from 12 s to 137 s, and its pack validates ran p50 117 s, at about 3 a
second, while its siblings answered in 0.5 to 1 s. Its container CPU averaged 0.6 against 0.35 to 0.4 for the
siblings. `git#0#pool:7` (ord02) degraded the same way later. A pack validate waits outside the container's slot on a
missing base (the container answers 409 and releases it), so the catch-up wait does not explain the pack walls.

The cause was in the forward: a first shard forwarded a validate (and a predict) to a pool shard with a plain
`Request` that carried no signal. So when the edge's hedge or the client gave up, the pool shard's container call ran
on for nobody, the leak `container-calls-end` and `gone-validate` closed for the first shard's own calls. On a scratch
bed (local workerd: a front, a first object, a pool object and a held port), 10 of 10 given-up calls stayed open
without the signal, and 0 of 10 with the forward carrying `AbortSignal.any([req.signal])` [measured]. The fix
(`decisions/DECISIONS.md`, "`forward-ends`") forwards with the request's derived signal. That those abandoned calls
filled `pool:4`'s slots is [inference]: the row logs no per-call abort.

## What changes next

`forward-ends` (F367), and `/_bed/shard_status?pool=N` so the next row polls the pool shards beside the first shards.
F366 (a slow pool slot keeps its 1/k share) is recorded and not built. Site c's question waits for the lead's ruling:
the gate's home move and the record's warm sites disagree, and committing the record alone breaks the lookup.
