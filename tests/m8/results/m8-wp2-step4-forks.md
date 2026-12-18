# M8-WP2 hosted step 4: the fork format day on graft-m2b

**F332 and F324 close.** No shard ran under a fork's own id. On the ordinary path, where the edge finishes the fork in
band, the fork's first ready read was right. On the path where the edge dies after the commit point, every request
answered a retryable 503 for 61 s until the `Audit` consumer finished the fork, and nothing committed. The lead's
ruling (b) accepted that window, with `Retry-After` on the git read too (below).

Step 4 of `tests/m8/results/m8-wp2-hosted-plan.md` ran on 2026-12-18 from 11:52 to 12:13Z under the lead's GO, with
a $1.50 stop. It cost $0.06 on graft-m2b (`spend` in `tests/m8/raw/step4/sweep.log`). It made no Terraform or zone
call. The day script is `tests/m8/wp2/step4.sh` (from `f229row.sh`), and the row is `tests/m8/wp2/forkrow.mjs` under
`tests/fanout/costrow.sh` (`ROW=cmd`). Raw output is in `tests/m8/raw/step4/`.

## What ran

| Step | Result |
| --- | --- |
| Site day from main `4c3b99710`, test-faults, the live vars (`GRAFTYARD_AUDIT`, `SHARD_INSTANCE=standard-4`), the sites' image `9f9e94b8…` unchanged | Sites a, b and c at `76bfb690`, `c1607fe6` and `7bfba64c`, 11:58:35 to 11:58:52Z; meta 200 |
| Edge day: `readers.py` passes on all three sites for 18.16, 16.4, 33.1, 32.34, 18.25 and 32.62; `FORMATS_ENABLED` adds those six | Edge `eef143d4` at 12:04:46Z. Only `FORMATS_ENABLED` changed. `SLO_STREAM` was left out, as on every m2b edge day since gcon2, because its stream is gone |
| Fork row, `m2b/s4x` (repo 65572) and two forks | 12:07:01 to 12:09:02Z, $0.01, swept |
| Edge rolled back to `ce30b589` | Bindings the same as before the row |
| Sweep | No shard container running |

The sites stay on `4c3b99710`. Entries written under 32.62 stay, and only a build with its reader reads them.

## F332: no shard named for a fork's own id (pass)

Fork B (`s4xb`, 65574) was made the ordinary way. A `git ls-remote` started 0.4 s after its 202 and listed `main`.
Fork A's early read answered 500 before reaching any shard (below). The container list after both read
`git#0#net:65572`, `git#1#net:65572` and `git#2#net:65572`, the root's network only, with none for 65573 or 65574
[measured, `forkrow.jsonl`]. The sweep tore down those three by name, and the recheck found none running.

## F324: writes are refused, but the pending read is not served before the finisher's `Names` row

Fork A (`s4xa`, 65573) was created with `x-graft-kill: after_fork`, so the edge stopped after the commit point
(`CreateForkPending`, Authz 0x12.25) and only the `Audit` consumer could finish it, as in `tests/f324bed`.
- The `PATCH` 6.5 s after the 202 answered **503**, not 404. Nothing committed, because the fork's chain had no group
  until 12:08:29Z (fork log index 2). The early write is refused, so the hazard the lead's probe found cannot happen.
- Every `GET /repos/m2b/s4xa` from 9.6 s to 61.5 s after the 202 answered **503** (eight reads), and so did every
  `/branches`. The edge logged `repo:65573: 0 of 3 joined ... names:631: no group` for each. The first 200 came 71 s
  after the 202, once the consumer had finished the fork. It read `fork: true` with parent `m2b/s4x`, as did every
  read after. A `PATCH` then took 200 [measured, `edge-logs.txt`, `forkrow-reads.json`].
- Fork B, with the in-band finish, read ready on its first `GET`, 10.2 s after the 202: 200, `fork: true`, parent
  `m2b/s4x`, one branch. This is the read that answered `fork: false` in F324's original rows [measured, 1 of 1].

**Why the pending read failed.** `names:631` is the `Names` shard of repository 65573. Before the finisher's first
step writes the fork's `RepoOwnerIn` row there, the edge cannot resolve the repository's record, so it never reaches
the owner's `ForkPending` row that `with_fork_fields` renders from. `tests/f324bed/drive.mjs` commits `RepoOwnerIn`
itself before its pending `GET` ("the finisher's steps before its first touch, as the operator"), so the bed never ran
this window [measured from the logs and the code]. On the ordinary path the edge starts the finish in band, and the
window is the few seconds before `RepoOwnerIn` commits [inference: fork B's first read at 10 s was already finished].

**The lead's ruling (b), 2026-12-18.** Accept the retryable 503 in that window: no wrong `fork: false` read and no
early commit happened hosted, and the other fix, resolving a repository with no `Names` row through the owner's
`Authz`, would add a second resolve path for a crash case alone. REST's 503 already carried `Retry-After: 5`
(`api::unavailable`). The git read answered a bare 500 (`fork A first read` in `forkrow.jsonl`). It now answers 503
with `Retry-After: 5` (`git_failed` in `workers/edge/src/lib.rs`, the native test
`a_git_read_of_a_chain_with_no_group_is_a_retryable_503`). That change rides the next edge day. The ruling is recorded
as `fork-pending`'s amendment in `decisions/DECISIONS.md`. Its flip is a hosted window over 5 minutes, or a client that
treats the 503 as final.
