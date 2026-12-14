# BF-62 on graft-m7full5: a slow member led the load, and the early abort stopped it at 10 minutes

graft-m7full5 (2026-12-14, main `60d2401b`, STOP $160 with the salvage at $152) stopped at its 10-minute check when
the clients' answered share was 75.0%, under the early abort's 90%. It was not graft-m7full4's cause: the validate
queues were 0 on every site and 0 to 4% of sampled git writes were hedged. The repository group's leader shed
commands at its admission (`the group's leader shed the command; retry (group front: overloaded)`), and that leader
was site 0, which had also seeded at a third of the other sites' rate. The chain tore down with an empty read-back
at 20:18:38Z, $27.60 spent at the last read before teardown.

## The row

| Step | Orb clock |
| --- | --- |
| Chain start | 18:13:36Z |
| Site day done | 18:19Z |
| `users` done, 960 joined in 2,774 s | 19:15:45Z |
| Seed end: 2,340,000 rows, about 7.02 GB a member | 19:51:44Z |
| Load start, at $23.57 | 19:52:25Z |
| Leadership: site 1 at term 4, then site 0 at term 5 | 19:54:46Z |
| ABORT: answered 75.0% | 20:03:20Z |
| Load step exit 10 | 20:09:06Z |
| Teardown done, empty read-back | 20:18:38Z |

## Site 0 was slow from the seed on

`/bench_seed` batch p50, ms: site 0 9,281, site 1 3,329, site 2 2,584 (graft-m7full4: 2,879, 2,514 and 3,026). Site 0
filled 6 minutes after the others, so seedrows' final digests were taken at different points (`equal: false`); read
afterwards, sites 0 and 1 held the same metadata digest at index 5,090.

As leader, site 0 committed 419 to 642 commands a minute (graft-m7full4's leader: about 1,000 at the same offered
rate), with commit p50 1.1 to 1.7 s, queue p50 0.7 to 1.2 s and admission capacity 175 to 950 (graft-m7full4: 0.7
to 0.95 s, 0.57 to 0.75 s and 650 to 1,900).

## The edge's sampled git writes

| Window | Leader | Writes | 5xx | Share |
| --- | --- | --- | --- | --- |
| 19:53:19 to 19:54:46 | site 1, term 4 | 2,359 | 160 | 6.8% |
| 19:54:46 to 20:00:00 | site 0, term 5 | 6,056 | 1,139 | 18.8% |
| 20:00:00 to 20:03:20 | site 0, term 5 | 1,112 | 448 | 40.3% |

Workers Logs keeps a few seconds of each minute, so each window is a sample. Site 1's window held about 17 s of
load, the load's first seconds, which are never its worst: it says a fast leader started better, not that it
holds 50 a second for 10 minutes.

## What follows

The chain now runs a placement gate before the load (`placement-gate` in `decisions/DECISIONS.md`): a slow home or
leader hands both to the fastest site by the planned move.
