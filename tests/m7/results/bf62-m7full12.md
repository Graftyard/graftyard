# BF-62 on graft-m7full12: the group front shed at its 256-handler bound from the load's first minute

graft-m7full12 (2026-12-15, main `1e7d9cde`, STOP $160) seeded, moved home and leader to its fastest site, and started
all 240 clients. The early abort fired at 20:08:45Z, 10 minutes in, at 81.7% answered: 8,050 of 43,923 calls were
503s, 8,026 of them shed. Every shed came from site c's group front, which held 256 open `/front/commit` handlers at
its `inbound-bound` limit of 256 from 19:59 on. The leader behind it never shed and never filled its admission queue.
The chain tore down with an empty read-back at 20:23:26Z, $28.20 at the last read before teardown.

## The row

| Step | Orb clock |
| --- | --- |
| Chain start | 18:42:50Z |
| `users` done, 960 joined (2,763 s) | 19:43:51Z |
| Seed end, 2,340,000 rows, about 7.02 GB a member, digests equal | 19:56:38Z |
| Placement: p50s 3,257 / 3,315 / 2,632 ms; home and leader moved from site 0 to site 2 (term 3) | 19:57:15Z |
| Load start, at $23.58, 240 of 240 clients | 19:58:08Z |
| First front shed (site c) | 19:59 |
| ABORT: answered 81.7% at 10 minutes | 20:08:45Z |
| Load step exit 10 | 20:14:43Z |
| Teardown done, empty read-back | 20:23:26Z |

## comment-by-id held: SQL reads per event stayed flat

The leader's `/stats` (abpoll, every 10 s with `reset=1`), by minute:

| Minute | Commits in the minute's polls | SQL reads / event | Memo hits / event | Full / event |
| --- | --- | --- | --- | --- |
| 20:00 | 3,501 | 13.5 | 17.2 | 0 |
| 20:01 | 3,659 | 11.7 | 15.6 | 0 |
| 20:02 | 3,667 | 13.9 | 19.2 | 0 |
| 20:03 | 3,808 | 12.5 | 17.8 | 0 |
| 20:04 | 3,173 | 13.2 | 18.2 | 0 |
| 20:05 | 5,060 | 12.9 | 17.7 | 0 |
| 20:06 | 4,670 | 12.9 | 18.3 | 0 |
| 20:07 | 4,543 | 12.9 | 18.7 | 0 |
| 20:08 | 4,496 | 12.2 | 16.6 | 0 |

graft-m7full7's climbed from 18 to 101 over the same span.

## The front's calls took about 2.7 s, so 256 handlers were not enough

| | graft-m7full7, 03:04 to 03:10 | graft-m7full12, 19:59 to 20:07 |
| --- | --- | --- |
| Leader site | site 1 (weur) | site 2 (apac) |
| Leader commit p50 | 950 to 990 ms | 1,130 to 1,880 ms |
| Leader queue p50 | 750 to 770 ms | 820 to 1,650 ms |
| Leader apply per entry p50 | 182 to 209 ms | 214 to 226 ms |
| Leader entries a minute | 227 to 239 | 139 to 202 |
| Leader `/commit_many` wall p50 | 915 to 985 ms | 971 to 1,028 ms |
| Front `/front/commit` wall p50 | 1,030 to 1,275 ms | 2,017 to 3,158 ms |
| Front sheds a minute | none | 407 to 1,981 |

The leader holds a `/commit` up to COMMIT_HOLD (1 s). With commit p50 under it, most commands come back done in the
hold, and the front's call ends with the `/commit_many`. With commit p50 over it, most come back `admitted` and the
front holds each call until its ticket resolves through the held `/outcome` loop. graft-m7full7's own front did the
same once its leader slowed: from 03:11 its commit p50 rose to 1,288 to 2,267 ms and its front's wall p50 to 2,266
to 3,087 ms.

The front's bound is `inbound_limit(drain)`, `max(256, 2 s × drain)`. Here the drain was about 80 to 90 calls a
second, so it stayed at the 256 floor, below the 220 to 280 handlers that drain at 2.7 s needs. The leader's own
`clientBound.open` stayed at 12 to 18, its admission queue at 0 to 31 and `pressure` false. It shed nothing.

## What is open

The front sheds calls that the leader has room for. Its bound assumes a call ends within COMMIT_RECEIPT (2 s) at the
drain, which holds for a member's handler but not for a front call that waits for an `admitted` ticket. The site
c leader's slower apply put commit p50 past COMMIT_HOLD, which this row's settings could not change.
