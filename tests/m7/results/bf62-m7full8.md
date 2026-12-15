# BF-62 on graft-m7full8: the load client did not start, so no load ran

graft-m7full8 (2026-12-15, main `289af3f8`, STOP $160, the first row with `comment-by-id`) seeded and placed as
planned, then its load client's `/start` answered 500: clients 9 and 151 of 240 refused all five tries of their
`begin` ("internal error; reference = ..."). `drive.mjs` exited 1 and no command was sent, so this row says nothing
about the leader. The chain tore down with an empty read-back at 17:23:04Z, $25.88 at the last read before teardown.
The same refusal stopped the F334 row's first try on 2026-12-07 (`tests/m7/results/m7-wp4-bf62.md`).

## The row

| Step | Orb clock |
| --- | --- |
| Chain start | 15:45:47Z |
| Site day | 15:58:27Z |
| `users` done, 960 joined | 16:58:16Z |
| Seed end, about 7.02 GB a member | 17:11:46Z |
| Placement: p50s 3,509 / 3,337 / 2,557 ms; home and leader moved from site 0 to site 2 (term 3) | 17:12:01Z |
| Load start, at $23.62 | 17:12:42Z |
| `/start` 500: 2 of 240 clients did not start; load exit 1 | 17:13:38Z |
| Teardown done, empty read-back | 17:23:04Z |

## What follows

`start-retry` (`decisions/DECISIONS.md`): a client whose object refuses its `begin` tries three fresh objects, and the
load runs when at least 98% of its clients started, each sending a larger share so the fleet still offers 50 a second.
graft-m7full9 runs on it.
