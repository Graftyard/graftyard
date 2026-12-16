# BF-62 on graft-m7full14: the front held its calls 17 to 19 s reading older tickets eight at a time

graft-m7full14 (2026-12-15, main `284775c7`, STOP $160) ran with `front-bound`, so each front admits up to
INBOUND_MAX (640) open calls. It seeded, moved home and leader to its fastest site, and started all 240 clients. The
early abort fired at 23:23:39Z, 10 minutes in, at 73.0% answered: 10,461 of 38,728 calls failed. Every failure was
a shed from site c's group front, which sat at 640 open calls from 23:15 on. The leader behind it had room the whole
time. The chain tore down with an empty read-back at 23:37:17Z, $27.62 at the last read before teardown.

## The row

| Step | Orb clock |
| --- | --- |
| Chain start | 21:55:21Z |
| `users` done | 22:55:14Z |
| Seed end, 2,340,000 rows, about 7.02 GB a member, digests equal | 23:11:54Z |
| Placement: p50s 4,371 / 3,026 / 2,623 ms; home and leader moved to site 2 (term 3) | 23:12:12Z |
| Load start, at $23.82, 240 of 240 clients | 23:13:07Z |
| Site c's front at 640 open | 23:15:44Z |
| ABORT: answered 73.0% at 10 minutes | 23:23:39Z |
| Teardown done, empty read-back | 23:37:17Z |

The load step's own count, at its exit: 40,767 calls, 10,594 of them 503s, 26,078 commands, $3.46 of load.

## The front was full and the leader was not

Site c's front, from `/front/stats` every 30 s:

| Minute | Open peak | Shed so far | `wasmMemMb` peak |
| --- | --- | --- | --- |
| 23:15 | 639 | 2 | 16.78 |
| 23:16 | 640 | 1,249 | 17.04 |
| 23:17 | 640 | 2,594 | 17.04 |
| 23:18 | 640 | 4,062 | 17.04 |
| 23:19 | 637 | 5,267 | 17.04 |
| 23:20 | 640 | 6,692 | 17.04 |
| 23:21 | 639 | 7,882 | 17.04 |
| 23:22 | 640 | 9,375 | 17.17 |
| 23:23 | 628 | 10,591 | 17.17 |

At 640 open, 17.17 MB is about 24.8 KB a held call, within the front bed's 23 to 26 KB (`front-bound`). The front
drained 52 to 69 calls a second.

The leader on site 2, from its `/stats` every 10 s: 9 to 16 open client handlers, an admission queue of 0 to 72,
`pressure` false, commit p50 0.98 to 1.28 s. It shed nothing. Its SQL reads per event stayed flat at 11.7 to 15.8,
memo hits 15 to 19 and `full` 0, so `comment-by-id` held.

## Where a call's time went

Site c's front logs (test-faults lines, 76,788 in all), by load minute:

| Minute | `frontResidence` lines | Front admit to entry, p50 / p90 ms | Entry to commit p50 ms | `frontBatch` calls | Batch call p50 ms |
| --- | --- | --- | --- | --- | --- |
| 0 | 1,280 | 881 / 1,215 | 200 | 269 | 1,121 |
| 1 | 2,949 | 1,094 / 19,604 | 203 | 756 | 1,114 |
| 2 | 3,141 | 17,917 / 19,620 | 213 | 666 | 1,104 |
| 3 | 3,231 | 17,832 / 19,750 | 215 | 778 | 1,106 |
| 4 | 3,024 | 18,456 / 19,820 | 225 | 757 | 1,115 |
| 5 | 3,366 | 16,680 / 19,540 | 214 | 784 | 1,106 |
| 6 | 3,481 | 16,929 / 19,988 | 225 | 813 | 1,106 |
| 7 | 3,445 | 16,997 / 20,084 | 218 | 779 | 1,104 |
| 8 | 3,307 | 18,098 / 19,772 | 212 | 768 | 1,108 |

The entry and commit times are the ack's, and the ack names the commit index current when the reply was built: one
`commitAt` covered up to 66 distinct entries (5,127 to 5,193). So "admit to entry" is admit to the entry that was
committing when the front read the ticket, not the command's own entry. The replies were built tens of entries after
each command committed.

The 47 `frontOutcomes` lines show why. From the load's second minute, each held answer found 515 to 581 older tickets
waiting, and the next held answer came 16.4 to 18.6 s later: 250 to 267 ms for each serial round of OLDER_READS (8)
`/outcome` calls. That is about 32 tickets a second through one leader member's loop, whatever the leader's rate. The
`/commit_many` sends were not the problem: 6,369 of them, about four commands each, p50 1.1 s.

## What changed

`front-outcomes` (`decisions/DECISIONS.md`): the leader answers many tickets at `wait_ms: 0` in one `/outcomes`
handler, and the front reads its older tickets with one `/outcomes` a OUTCOMES_MAX (64), the calls at once, falling
back to the eight-at-a-time `/outcome` reads on a member without the route.
