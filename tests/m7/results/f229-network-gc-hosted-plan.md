# M7-WP12: F229's network GC hosted (plan, 2026-12-05)

F229 is merged (main `b9392f70`; `decisions/DECISIONS.md`, "`network-gc`"). Its guards are native, Go and plant tests
only: no network `Collect`, `Seen`, confirming run or rescue has run on a real install. This plan runs them once on
`graft-m2b`. **GO** from the lead, 2026-12-05 (T-01a17bda): $1 stop, new image `f229`, the `gcWindows` hook, an edge
day for the guard line, run alone (B0-02 has no graft-m2b row ready), and the teardown below. Scripts:
`tests/m7/wp12/f229row.sh` (days, revert, sweep) and `tests/m7/wp12/f229.mjs` (the row's phases).

## What the row proves

The pass line is all of these, each read back from state, not from a reply alone:

| # | Line | Pass |
| --- | --- | --- |
| 1 | The network run | The root `m2b/f229` commits a `GcEvent::Network` naming fork `f229f/f229` in `members`, with a non-empty `expire` (the `gc_network` and `gc_net_expired` rows, read through `/_bed/identity` `ranges`) |
| 2 | The three-step race, hosted | Fork branch `x` held blob X (in a stored fork pack `F`); `x` is deleted; the root's expiring run reads the fork after the delete; push P (a commit on X, thin against it) validates on a shard that still holds X and commits on the fork after the run. P commits (it validated against a disk that held X, and its `walked` is at or past the run, or it is refused 503 and retried after the rehydrate: either is a pass; a commit with X missing from every disk is the fail) |
| 3 | No object lost | After the row, a fresh clone of `f229f/f229` pinned to each of shards 0, 1 and 2, and unpinned, has P's tip and X (`git cat-file -e`), and `git fsck --connectivity-only` passes on each |
| 4 | The confirming run | The fork gets a `Seen` at or past the expiring run (its `gc_root_seen` row), then the root commits a second network run with `confirms` naming the first (`gc_confirmed`), and that run's live pack holds X (its `.idx` names X's id) |
| 5 | The sweeper waits | The packs the expiring run consumed (the root's and the members') stay in every content bucket until the confirming run, then until its keep ends, and leave only after it (`sweeplog.py`, bucket listings each watch tick). A pack an earlier unheld run already replaced, such as `F` once the fork's own run covered it, is freed by that run's keep and may go before the confirming run: its objects are in that run's packs (`GcRead::deletable`, `held`; the lead's ruling of 2026-12-06 after run 4c) |
| 6 | The rescue, if it fires | Any shard catch-up that logs a rescue (`ShardIo::rescue`, `rescue` in the catch-up line) ends with P ingested and no `rescue missed`; the pager's webhook bin receives no `PAGE shard network` line |
| 6b | The young member | A second fork `m2b/f229g`, created 4 minutes before the earliest expiring run, has a `gc_start` inside the root's `ref_log_keep_ms`: the root's site logs `expiry withheld: repo:<f229g> is young` and commits no expiring run until that fork's start plus the window (`sweeplog.py --grep "is young"`); the native case is `the_planner_withholds_expiry_while_a_member_s_gc_start_is_young` |
| 7 | The fork guard | A fork push with `walked` forced to 0 (the test-faults edge's `x-graft-test-walked`) is refused `GcBehind` 503; the same push with no override commits |

Fail lines: a `PAGE ... rescue missed`; X or P missing from any pinned shard or the unpinned clone after the row; `F`
deleted before the confirming run committed; a network run on the fork chain (`NotRoot` is the guard); a committed
fork push walked below the expiring run.

Line 2 is the hard one to stage, because the race needs P's validate before the run and its commit after. The member's
`hold_deps_ms` cannot be aimed at one git push, so the test-faults edge gains `x-graft-push-hold-ms: N` with the bed
token: a receive-pack waits N ms after its validate (with `walked` set) and before its commit send. `f229.mjs race`
starts a held P every 20 s from 4 minutes before the earliest expiring run until two pushes after it, each held 150 s,
and records the root's `expired` before each push and after its answer. A push with no expiring run before and one
after is the raced case: it passes if it commits (its disk held X and `walked` was at or past the run) or answers 503.

## How the windows shrink (test-faults only)

No product constant changes. The test-faults site build already has the window hook: `{"gcWindows": ..}` on
`/bench_seed`, recorded as `GcEvent::Windows` (`REPO_FORMAT_GC_GUARD`), each window above 0 and at most its constant
(`gc::Windows::check`). The row sets, on **both** chains (root and fork; the fork's `ref_log_keep_ms` gates `TooYoung`):

| Window | Product | Row |
| --- | --- | --- |
| `ref_log_keep_ms` (`RESTORE_WINDOW`, 35 days) | 35 d | 10 min |
| `cruft_keep_ms` (14 days) | 14 d | 10 min |
| `consumed_keep_ms` (`CONSUMED_KEEP`, 7 days) | 7 d | 10 min |
| `every_ms` (daily) | 1 d | 2 min |

This is the same hook and the same values BF-84 and both GC-on rows used (`tests/m7/results/gcon.md`). The windows
read from the chain's own fold, so the root's govern the run's expiry and keep, and the fork's govern only
`TooYoung`. `GRAFTYARD_GC_CHAINS=<root id>,<fork id>` limits GC to the row's two chains, as before.

Timeline from the site day, about 70 minutes of GC and 30 of setup and teardown:
- t0: `Start` on both chains (the first GC step after `GRAFTYARD_GC=1`); windows set.
- t0 + 2 min: run 1 writes cruft holding nothing yet.
- Branch `x` with X pushed (a stored pack: 1,000 random 2 KiB blobs, as BF-84's `doomed`, so `F` is over
  `INLINE_MAX`), then `x` deleted.
- Next run: X is in the new cruft generation.
- t0 + 12 min (cruft 10 min old, both `ref_log` windows passed): the expiring network run. P is staged around it.
- `Seen` and the confirming run follow within one or two `every_ms` (2 to 4 min).
- t0 + 25 to 40 min: the sweeper deletes the expiring run's packs (window passed and confirmed). The watch keeps
  listing buckets every 2 minutes from t0 to the end.

## Install and days

**Install: graft-m2b**, alone. The sites start on `48afe63b` (F280's rerun), the edge on `ce30b589`. In order:
1. `f229row.sh state`: saves the edge's version and bindings and the sites' versions, the row's start cost and time.
2. `image`: `graft-m1-site-gitshard-git:f229` from this tree's `containers/git`, for the rescue routes.
3. **Site day 1** from this tree, test-faults, every live var, the `f229` image, no GC variable: it ships F229's
   shards and members and records the build for `readers.py`.
4. **Edge day**: this tree's test-faults edge (it carries `x-graft-test-walked` and `x-graft-push-hold-ms`), every live
   var kept, `FORMATS_ENABLED` plus 18.16, 16.4, 33.1 and 32.34, which F280's rollback took off. 32.60 is written only by
   site members, so it is not added. `readers.py check` first.
5. `f229.mjs setup`: the root `m2b/f229` and the fork `m2b/f229f`, whose ids GC is limited to.
6. **Site day 2** (`--skip-build`) adding `GRAFTYARD_GC=1`, `GRAFTYARD_ROLLUP=1`, `GRAFTYARD_GC_EXPIRE=1`,
   `GRAFTYARD_GC_EXPIRE_NETWORK=1` and `GRAFTYARD_GC_CHAINS=<root>,<fork>`. Every site already runs the root-cursor
   shard (day 1), and the row's two chains are new, so the switch is safe here; on a product install it waits for a
   later day (`design/DESIGN.md`, Site day).
7. The row, unattended (`tests/m7/wp12/f229chain.sh`, a supervised orb service): `windows`, `doomed`, `race`, `guard`, then `state`, `heads` and `live` until the confirming run
   and the sweeper's deletes, then `verify`. A watch loop runs `state` and `heads` every 2 minutes.

**The chain tears itself down** on any non-zero step, the $1 stop or the wall (a watcher reads the spend every 3
minutes and ends the chain), a signal, or the end; a restart after a crash runs only the teardown. It never waits on
this thread (the lead's condition of 2026-12-05, after WP7's row billed 10 idle hours).

**Teardown (the lead's ruling, 2026-12-05).** The sites are **not** rolled back: `48afe63b` predates 32.60, and a
rollback to a release that cannot read committed history is what the executor refuses (BF-7). Instead:
- `siteoff`: a site day from this tree with every GC variable dropped, the `f229` image kept, as gcon2 ended;
- `revert`: the edge rolled back to its saved version, its bindings read back against the saved ones;
- `sweep`: every shard container torn down;
- site a's next `*/15` sweep of the root's network read from Workers Logs (`sweeplog.py --net <root>`): no error;
- the results record that graft-m2b's sites now run this tree, not `48afe63b`, so the next row there starts from it.

Pager: no ops day; line 6 reads the sites' `rescue missed` lines from Workers Logs instead of a webhook bin.

## Two fixes found building the row

Both are on this branch and checked natively before any day:
- **The network run never expired.** `gc_plan` withholds expiry from a root whose network lists a fork (so the
  single-chain fallback expires nothing), and the site's `network_step` took those empty inputs, so line 1 could never
  pass. `network_step` now plans expiry again from the root's fold (`workers/site/src/archive.rs`).
- **A quiet root never confirmed.** `gc::plan` skips a run whose roots and packs did not change; after an expiring
  network run on a quiet root that skipped the confirming run forever, so the consumed packs stayed held. It now runs
  while an expiring network run is unconfirmed (`crates/git/src/gc.rs`; `network_gc.rs`; plant362 mutant 51). The
  forced pass cannot skip the gate: with an idle fork and no `Seen`, the planner sends `Seen`, a run proposed anyway is
  refused `NotSeen`, the next pass confirms, and a confirmed quiet root waits again
  (`a_quiet_root_s_forced_pass_waits_for_the_idle_fork_s_seen_then_stops`).
- **The planner keeps every member's `gc_start` wait.** `network_step`'s expiry is withheld while any member's GC
  started less than the root's `ref_log_keep_ms` ago (`gc::young_member`, the planner's copy of `decide`'s
  `TooYoung`), so a fork younger than the root holds expiry off rather than costing a refused run each pass.
  `GRAFTYARD_GC_CHAINS` now also admits every fork of a listed root, since the row forks mid-run.

## Cost

From the two GC-on rows on the same install with the same windows and a similar run length:

| Item | gcon (111 min) | gcon2 (81 min) | This row (about 100 min) |
| --- | --- | --- | --- |
| Containers | $0.18 | $0.11 | about $0.15 |
| Everything else (DO requests, R2, Workers) | $0.13 | $0.06 | about $0.10 |
| **Total** | **$0.31** | **$0.17** | **about $0.25** |

Two shards hold the network (root and fork share it), so container time is about gcon2's. A shared site day costs
nothing extra for the day itself. **Stop: $1**, read from `tests/fanout/m2bcost.py` each watch tick; at the stop the
row tears down at once. Every row stops at $10; this one is far under.

## Risks

- The interleaving in line 2 may come out in the order where P commits before the run: then the run reads P and
  keeps X, which is correct but proves less. The row retries the race up to three times on new branches and
  reports each order it got.
- A shared site day means the other row's variables ride along; `GRAFTYARD_GC_CHAINS` keeps GC off every other chain.
- `answers_cut`'s window with 10-minute windows (gcon's finding 1) can miss a late sweep; it does not touch any
  line here, which reads packs, not caches.

`NotRoot` (merged `a4cc3134`): a network run on any chain but its network's root is refused.
