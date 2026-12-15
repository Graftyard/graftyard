# BF-62 on graft-m7full6: the leader's own host set its rate, and the early abort stopped it at 10 minutes

graft-m7full6 (2026-12-15, main `7baa51ee`, STOP $160) stopped at its 10-minute check when the clients' answered
share was 88.4%, under the early abort's 90%. Every failure was a shed 503 at the repository group's leader
(`the group's leader shed the command; retry (group front: overloaded)`). Site 0 led the whole load at term 2 with no
step-down, and the placement gate moved nothing: no site was over twice the others' median. The chain tore down with
an empty read-back at 01:44:51Z, $28.03 at the last read before teardown.

## The row

| Step | Orb clock |
| --- | --- |
| Chain start | 00:03:05Z |
| Site day done | 00:08Z |
| `users` done, 960 joined in 2,553 s | 00:58:28Z |
| Seed end: 2,340,000 rows, about 7.02 GB a member | 01:18:45Z |
| Placement: p50s 3,916 / 3,196 / 5,327 ms, no move | 01:18:53Z |
| Load start, at $23.84 | 01:19:37Z |
| ABORT: answered 88.4% | 01:30:18Z |
| Load step exit 10 | 01:36:00Z |
| Teardown done, empty read-back | 01:44:51Z |

## The leader's rate followed its host, on all three rows

Each row's leader over its first six load minutes (the abpoll polls, every 10 s), against its site's `/bench_seed`
batch p50 from the seed:

| Row | Leader | Its seed p50 | Fastest site's | Commands a minute | Apply p50 | Round p50 | Admission capacity | Answered at 10 min |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| graft-m7full4 | site 0 | 2,883 ms | 2,515 ms | 1,005 | 221 ms | 212 ms | 1,025 | 92.7% |
| graft-m7full6 | site 0 | 3,916 ms | 3,196 ms | 809 | 250 ms | 252 ms | 884 | 88.4% |
| graft-m7full5 | site 0 | 9,301 ms | 2,586 ms | 605 | 283 ms | 321 ms | 671 | 75.0% |

The member code is the same on all three mains (nothing under `workers/site`, `crates/raft`, `crates/git` or
`crates/release` changed between `21508d83` and `7baa51ee`), and so are the commands an entry carries (26 to 27). The
leader's apply time per entry tracks the seed rate of the host it runs on.

## Not the edge's validate change

- **A slow validate holds no admission slot.** A push validates (`store.place_teed`) before it asks for admission
  (`admission(c, ...)`, after `place`), so a validate's time is not leader time.
- **The git writes were not slower.** The clients' per-minute p50s for ref, tree, commit and patch were within
  about 0.5 s of graft-m7full4's in every minute from 0 to 6; branch commands ran 21 to 25 s against graft-m7full4's
  16 to 34 s. The edge's sampled validates show no growth in 3-try validates (2 to 3 a minute out of a handful).
- **The losses are comments too.** Comments, which validate nothing, lost the same share as git writes (2,191 of
  18,310 shed).

## Not maintenance

No site's validate container logged a repack, a multi-pack-index write or a forced maintenance in the load's ten
minutes (`validate-site-{a,b,c}`: shard catch-up lines only).

## What follows

The placement gate's line moves from twice the others' median to 15% over the fastest site (`placement-gate`,
amended, in `decisions/DECISIONS.md`): it would have moved graft-m7full5 and graft-m7full6 and left graft-m7full4.
