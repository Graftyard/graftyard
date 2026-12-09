# BF-89, `RestoredTo` and `ResetTo` hosted: the plan

Status: **a plan at $0; GO given (below), nothing spent yet.** Both repairs are built natively on branch `m7-wp17`
(`decisions/DECISIONS.md`, "`restored-to`" and "`reset-to`"). This row runs them on a real install, through the real
path: customer-signed `Release` entries made by `graftyard admin repo-restore` and `graftyard admin repo-reset`, then
`graft-ops` turning each into the repository leader's `/repair` or `/repo_reset`, with no test-faults stand-in for
either repair.

## The gate

`build/BUILD-PLAN.md`, BF-89:

1. **Restore.** On a repository with GC windows shortened through the test-faults GC hook, a branch deleted and
   another force-pushed after t. `repo-restore --refs` both `--to t`: the `RestoredTo` commits within 2 minutes of the
   `RepoRestore` entry, both refs read their targets at t on every voter, every object they reach is fetchable by
   `git clone`, the push webhooks fire once per moved ref, and a second `graft-ops` run answers `Done` without a second
   entry.
2. **Reset.** On the same repository, issues and comments opened before and after t2, a push after t2. `repo-reset
   --to t2`: the `Prepare` commits, all three voters report `ready` with equal digests, and the `To` commits. Then on
   every voter both tiers' content digests equal a refold at t2 (the deep fold audit's refold), the next issue number
   continues past the undone ones, search no longer finds the undone issue, and refs read their values at t2.
3. **A voter that did not prepare.** One voter is replaced through the member's test-install `/replace` (BF-11's
   stand-in for `ReplaceMember`) after the `Prepare` and before the `To`, so it holds no prepared tables: the `To` commits on the other two, the replaced
   voter refuses it with "not prepared for this reset" with no page, prepares on its own alarm, and applies it.
4. **Room.** A second reset with the test-faults `splitAt` knob set just above one voter's SQLite: that voter answers
   `refused: Room`, `graft-ops` pages once, and no voter drops a tier.

## Where

The lead's ruling (2026-12-08): one row with BF-63, on **graft-m7q** (idle), not graft-m7cal, which is WP4's. A fresh
install from `tests/m7/wp4/run7.sh`'s chain (`prep build push init sites appsinit siteday genesis install apps tools
mint ops seed`) under the `graft-m7q` prefix, as the BF-63 plan's steps (`tests/m7/results/m7-wp4-bf63-hosted-plan.md`)
run first and BF-89's after. The site day sets `GRAFTYARD_GC=1`, `GRAFTYARD_ROLLUP=1` and `GRAFTYARD_SPLIT_KEEP=1`;
`formats.txt` holds 32.64 to 32.66 beside WP4's list, with a `FormatsEnable` for each in `Release`. Before every reset
the driver checks that GC's `Start` is at or below `to`. If the site day touches the zone, check WP3's `tf.hold` first.
It starts once the leaderless-after-`To` finding is fixed and `m7-wp17` is merged; the same steps pass first in
`tests/f276bed` at $0 (`tests/f276bed/BF63.md`) with no campaign workaround.

## Cost and stop

| Part | Estimate | Basis |
| --- | --- | --- |
| Install, `prep` through `seed`, small seed | $1.0 to $1.5 | BF-62's fresh installs, $1.50 to $1.75 seeded to 422 MB (`m7-wp4-bf62.md`) [measured] |
| The four parts, about 60 minutes, three standard-4 shards up | $0.5 to $1.5 | BF-63 plan's same estimate for two splits and two resets [inference] |
| Load: a few hundred commands | under $0.10 | $0.10 per 1,000 commands, row (8) [measured] |
| **Row alone** | **about $2 to $3** | [inference]; shared with BF-63 it adds about $0.5 to $1 |

**Stop: $6** for the combined BF-63 and BF-89 row on the `graft-m7q` prefix (`STOP=6`), with `down` on any non-zero
exit, a step past its limit, or 4 hours of wall clock.

## Status

GO (the lead, 2026-12-08), combined with BF-63 on graft-m7q at a $6 stop, once the leaderless-after-`To` finding is
fixed and the branch is merged.

## The driver and its chain

`tests/m7/wp17/bf89.mjs` runs both rows' steps in one pass, on the bed (`BED=<dir>`) or hosted (`ROW=<dir>`):
`hook` before the seed rows, then `t0 restore split1 reset-below check-below split2 reset-above check-above replaced
room logs`. `tests/m7/wp17/run.sh` is the hosted chain under the `graft-m7q` prefix: run7.sh's install steps, plus
`anchor` (the bed's `Keys`, `ReleaseUploaded`, `SiteRelease` and `FormatsEnable` 32.65 and 32.66), `ops` (graft-ops
with `--executor` on a 1-minute cron, its log tailed for the driver), and a chain loop with the $6 stop and `down` on
every other way out. graft-ops runs on its own cron; no step calls `/repair` or `/repo_reset` itself.

The knobs, as the lead ruled (2026-12-08):

| Part | Knob | What it stands in for |
| --- | --- | --- |
| split1, split2 | `/bench_seed {"splitAt"}` on every voter, 1 MB under the smallest | SPLIT_AT's 7 GiB |
| room | `splitAt` on one follower, 1 byte over its SQLite | a member whose SQLite has no room to stage `to` |
| replaced | the leader's test-install `/replace {"site"}` between the `Prepare` and the `To` | BF-11's stand-in; **not the `ReplaceMember` intent**, since graft-m7q has no spare site |
| t0 | `/bench_seed {"force": t}`, a snapshot of each tier after the seed rows | none: the seed rows come from no entry |

The gaps, by ruling: GC's windows are the defaults, not shortened through the test-faults GC hook (no restore here
needs them); `logs` is the deep fold audit on the parent and the child plus every voter's committed `/log` digests
compared at each shared index, not a native verify-replay. Two more, from the bed: the push webhooks are read from the
receiver (the bed's listener, the hosted hook sink, whose rows now carry `ref`), since the deliveries API reads both
whole tiers and answers 503 past ROWS_BYTES_MAX; and search is read as `total_count` on a public repository, since a
private repository's search reach is the edge's whole-tier `read_core` (both F310's class, at 20 MB of seed rows).

## The bed's dry run passed every step, at $0

On `tests/f276bed` (`BF89=1 TARGET=20000000`, 2026-12-09 01:45Z to 03:28Z), the driver's steps on `repo:65536`:

| Step | Result |
| --- | --- |
| restore | `RepoRestore` entry 9, `Restored` to 64 after 5,083 ms; both refs at t on all 3 voters; clone and fsck ok; a second graft-ops run answers `Done` 64; one `RestoredTo`; push hooks exactly `bf89-gone` and `bf89-keep`; no repository page |
| split1 | 111 writes, 0 503s, 6.4 min; seed 100 after `MetaSplit`; child loaded on all voters |
| reset-below, check-below | entry 10, `to` 64, `To` at 631, prepared digests equal on 3; both tiers equal at 642; kept comment and issue 200, undone 404; next issue 27 past 25; search kept 1, undone 0; refs at t; audit 3 voters per tier, no mismatch, `alarm: false`; parent unsplit |
| split2 | 180 writes, 0 503s, 26.9 min (the parent's slim took 19 of them); child reseeded at 649, loaded on all voters; child `Split` entries at 3 and 8 |
| reset-above, check-above | entry 11, `to` 1309, `To` at 1337; both tiers equal on 3; next issue 66 past 65; search kept 1, undone 0; refs at t; audit at 1353 `alarm: false`; parent still split, child seeds equal |
| replaced | entry 14, `to` 1423, site 1's voter replaced (`#5` to `#6`) between `Prepare` and `To`; `To` at 1435 on the other two, no page; the new voter logged "not prepared for this reset" once and applied 1440 within 30 s; check as above, audit at 1446 `alarm: false` |
| room | entry 16 on site 2 with `splitAt` 1 byte over its SQLite: one `Room` page, no repeat page on the next run, every voter's tiers kept and equal at 1534 |
| logs | deep audit matches each fold's own digests on the parent (1534) and the child (22); every voter's `/log` digests equal at every shared index |

Three things the dry run changed:

- **Room refused once and then prepared anyway (fixed in the site).** `crate::load`'s room check wrote the `refused:Room`
  row and then ended the job, and ending a reset job drops the reset's prepared tables and its row. With no row, the
  next alarm started the prepare again, so the refusal logged 718 times, `graft-ops` read `preparing` and never paged,
  and a later run (with the knob cleared) recorded the `To`. The row is now written after the job ends.
- **A slow `Prepare` hides `to` from the log line.** When the `Prepare`'s commit outlasts lookup's CALL (3.5 s), the
  call is sent again and graft-ops logs the leader's prep state, not `preparing <to>`. The driver then takes `to` as
  the leader's own rule does: the last committed entry at or before t.
- **An idle child has no leader.** Its group has no leader-only work and the parent's writes do not reach it, so the
  driver asks a child voter to `/campaign` before reading it, as a lookup finding no leader would. The hosted tools
  edge's `/member` passes the path through.

Rerunning a step after a failure needs fresh issue titles, since search also finds the issue an earlier attempt kept;
the driver adds a per-run word to each title.

## Six hosted starts: the sixth ran every step and failed `room` on its page count

The lead's GO (2026-12-09, from main `119ec684`) ran on graft-m7q. Each start failed on a different cause, tore down
from the EXIT trap, and read back nothing left under the prefix (scripts, containers, buckets, queues, secrets,
Durable Object namespaces). The lead ruled no sixth start until the chain passes anchor, ops and restore at $0.

| Start | Failed at | Cause | Fix |
| --- | --- | --- | --- |
| 1 | `prep`, $0 | The chain's frozen copies found the repository from their own path in `$L` | `BF89_ROOT` and `RUN7_ROOT` pass the first call's root down |
| 2 | `anchor`, $0 | `release entry` requires `--prev`; no step records the genesis digest | A zero digest stands in; the 409 names the real one |
| 3 | `anchor` (`enable65`), $0 | `sign --prev` drops every earlier signature, so the rebound `FormatsEnable` lost the release key's half: 422 `WrongSigner` | The entry is built again for each prev and signed once |
| 4 | `restore`, $0.13 | t came from the orb's clock, 7.4 s behind Cloudflare (NTP inactive), so t fell before both branches existed; and graft-ops ran its executor every 5 minutes (270 s to `Restored`) | t is the leader's last committed entry plus 500 ms; `workers/ops/deploy.mjs` binds `OPS_EXEC_EVERY_MIN` (1) for any every-minute executor trigger |
| 5 | `restore`, $0.02 | Every check passed but the hook count: 4 push deliveries, not 2. The driver counted the sink's rows stamped at or after the orb's restore start, and the sink stamps on Cloudflare's clock, so `t0`'s own two pushes (bf89-keep's PATCH 1.1 s and bf89-gone's push 3.0 s after the orb's mark) counted as the restore's | The driver tells rows apart by the sink's own order (`seq`), after its deliveries are quiet for 15 s; no clock crosses machines |

Start 5's restore itself passed: `Restored` to 1358 in 60 s, refs at t on all 3 voters, clone and fsck ok, a second
run answers `Done` 1358, one `RestoredTo`, no repository page, and `bf89-gone` and `bf89-keep` each delivered once after
the restore.

**The $0 pass.** `tests/f276bed/anchor.sh` with `BF89_ANCHOR=run.sh` has the hosted chain's own `anchor` step post
`Keys` (after a 409, starting from no recorded prev), `ReleaseUploaded`, three `SiteRelease` and `FormatsEnable` 32.65
and 32.66 to the bed's edge: all 201. On that bed, `SINK_SKEW_MS=7400` stamps the listener's rows 7.4 s ahead, as the
hosted sink's were. Start 5's driver then fails `restore` exactly as hosted (hooks `[keep, gone, gone, keep]`); the
fixed driver passes it (`Restored` in 3.9 s, hooks `[gone, keep]`, refs at t on 3 voters, second run `Done`).
`run.sh`'s `ops` step deploys to Cloudflare and has no bed form: its `deploy.mjs` config was checked offline
(`* * * * *` gives `OPS_EXEC_EVERY_MIN` 1, `*/5` none), and the bed's graft-ops is the same build. Steps `prep`
through `seedrows` and `ops` passed hosted on start 5.

**The sixth start** (2026-12-09 06:05Z to 06:46Z, `m7-wp17` `fe990355c`, $1.61 at the last read before teardown;
read-back empty for every kind) passed every step through `replaced` and failed `room` on one check:

| Step | Result |
| --- | --- |
| restore | Pass: entry 9, `Restored` to 1326 in 65 s; refs at t on 3 voters; clone and fsck ok; second run `Done` 1326; one `RestoredTo` (1369); hooks exactly `bf89-gone`, `bf89-keep`; no repository page |
| split1 | Pass: 72 writes, 0 503s, 3.1 min |
| reset-below, check-below | Pass: entry 10, `to` 1326, `To` at 2280, prepared digests equal; tiers equal on 3; kept 200, undone 404; next issue 218 > 217; search 1/0; refs at t; audit at 2302 `alarm: false`; parent unsplit |
| split2 | Pass: 92 writes, 0 503s, 3.8 min; child reseeded; child `Split` entries at 3 and 8 |
| reset-above, check-above | Pass: entry 11, `to` 3413, `To` at 3455; next issue 239 > 238; search 1/0; refs at t; audit at 3482 `alarm: false` |
| replaced | Pass: entry 12, `to` 3500, `To` at 3530; site 1 replaced (`#1#f1` to `#2#f1`) between `Prepare` and `To`, no graft-ops page; the new voter applied 3533 within 64 s; audit at 3552 `alarm: false` |
| room | **Fail**: entry 13 on site 2 refused `Room` (the fix in 77910298 holds hosted), every voter's tiers kept and equal at 3577, but graft-ops paged at 06:40:25 and again at 06:41:25; `PagedBefore` from 06:42:25 on |
| logs | Not run |

**Why graft-ops paged twice.** `graftyard_release::ops::page` keeps the times it paged in `EXEC_PAGED`, a
`thread_local` of the `graft-ops` isolate (`workers/ops/src/exec.rs`), so "once" holds per isolate. The 06:41:25 Cron
run found the map empty, consistent with that run landing in a fresh isolate, and paged again; the runs after it
logged `PagedBefore`. On the bed one `wrangler dev` isolate serves every run, so it paged once. The gate line ("graft-ops
pages once") and `decisions/DECISIONS.md`, "`reset-to`", promise more than the pager's per-isolate bound gives: either
the line becomes "pages, at most once per isolate per `REPEAT_MS`", as `alarm-pages` already bounds the site's alarms,
or the executor's page times move to state that outlives an isolate.

**A second contradiction, seen in the Workers Logs.** At 06:36:51 the leader paged `PAGE member repo:196608#1#f0: site
1 refused entry 2280 and cannot follow: event 0: not prepared for this reset`: the replaced voter, joining after
three resets, replayed reset 10's `To` (2280) from below it, and a done reset is never prepared again (`reset_pending`
excludes it). It caught up by installing a later snapshot within 64 s, as `reset-to` says a member may. But `reset-to`
says that refusal "is a log line, not a page", while `alarm-pages` pages a leader's Raft `Refused` once per group and
refuser. The driver's `replaced` check reads graft-ops' pages only, so it did not see the site's.

**The lead's rulings, and the changes for a seventh start.** The six passing steps stand as hosted passes; the row is
not met. On the page count: Room pages once per isolate per `REPEAT_MS`, and the map stays in the isolate
(`decisions/DECISIONS.md`, "`reset-to`" and "`exec-pages`", which now records this start's recycle as [measured]). The
driver's `room` check is now a `Room` page, a `PagedBefore` for the reset after the first `Paged`, and so fewer pages
than executor runs; on start 6's `ops-tail.log` it reads 2 pages and 4 `PagedBefore` and passes. On the refusal: it
must not page. The site's `alarm_page` (`workers/site/src/host.rs`) matched "not prepared for this reset" only at the
start of the reason, and Raft's `verify` puts `event 0: ` ahead of it, so the exemption never held; it now matches the
reason anywhere, for the plain and the digests-differ forms. `a_refusal_and_an_own_defect_page_once_per_key` asserts
both with the hosted string and fails on the old match. The driver's `replaced` check now also reads the sites'
`PAGE member` lines for this repository's groups (the bed's dev.log from the step's start, or hosted the three site
scripts' Workers Logs through `tests/m7/wp4/logs.py`), and passes only with none.

**graft-ops' every-run `vcpu` page was the harness's, and now fails the step.** Every graft-ops run of start 6 paged
"vcpu: reading /containers/usage: READ_TOKEN: Binding `READ_TOKEN` is undefined" (30 lines in its tail): run.sh bound
no read token, and the driver ignored any page not about the repository. `ops` now mints `graft-m7q-read` with
WP12's four permissions (Workers R2 Storage Read, Account Analytics Read, Workers Scripts Read, Workers Containers Read;
tests/m7/wp12/gcon.sh, `tests/m7/results/gcon.md`), stores it as `graft-m7q-read-token` and binds it as `READ_TOKEN`;
`down` revokes it and reads back no token left. A $0 probe minted the same token under another name, read
`/containers/usage` with it (usage and maximum present) and revoked it. The driver now fails any step during which
graft-ops paged, reading OPS_LOG from where the last step stopped, except `room`'s own `Room` refusal and, on the bed
only (no read token there), the `vcpu` line above: on start 6's tail that check finds the 30 `vcpu` lines; on the bed's
rehearsal log, none but `Room`.

**The first seventh launch was stopped at `seed`, $0.** It started from 35905cb3d at 08:31:52Z, before the read-token
ruling arrived; it was stopped at 08:42:29Z to land that change. Its `down` was cut short by the service stop and run
again by hand: read-back empty for every kind at 08:47:15Z.

## The seventh start passed every step through `replaced` and failed `room`'s setup; no eighth start

From `m7-wp17` `1cff9430a` (the read token and the stray-page check), 2026-12-09 08:58Z to 09:43Z, $1.79 at the last
read before teardown. `down` ran from the EXIT trap; read-back empty for every kind (scripts, containers, buckets,
queues, secrets, Durable Object namespaces) and no `graft-m7q-read` token left. graft-ops' read token held: every run
logged `vcpu: 7.5 of 15000`, and no step saw a graft-ops page it did not expect.

| Step | Result |
| --- | --- |
| restore | Pass: entry 9, `Restored` to 1375 in 15 s; refs at t on 3 voters; clone ok; second run `Done` 1375; one `RestoredTo` (1416); hooks exactly `bf89-gone`, `bf89-keep`; no page |
| split1 | Pass: 97 writes, 0 503s, 4.0 min; child seeded at 1433, after the split; loaded on 3 voters |
| reset-below, check-below | Pass: entry 10, `to` 1375, `To` at 2550, prepared digests equal; tiers equal on 3 at 2553; kept 200, undone 404; next issue 223 > 222; search 1/0; refs at t; audit at 2571 `alarm: false` |
| split2 | Pass: 92 writes, 0 503s, 3.9 min; child reseeded at 2578 |
| reset-above, check-above | Pass: entry 11, `to` 3679, `To` at 3716; tiers equal on 3 at 3724; next issue 244 > 243; search 1/0; refs at t; audit at 3743 `alarm: false` |
| replaced | Pass: entry 12, `to` 3759, `To` at 3789; site 1 replaced (`#4#f1` to `#5#f1`); new voter at 3792; no graft-ops page and no site `PAGE member` line |
| room | **Fail**: entry 13 (`to` 3810) prepared on all 3 voters and applied its `To` at 3831; no `Room` refusal, so no page; tiers kept and equal at 3852 |
| logs | Not run |

**Why `room` did not refuse: the test seam lost its value, not the room check.** The step lowers site 2's `SPLIT_AT`
through `/bench_seed {"splitAt": n}`, which `crate::split::set_split_at` keeps in `SPLIT_AT_FOR`, a `thread_local` of
the member's isolate. Site C's Workers Logs for that member (`repo:196608#1#f2`): `bench_seed` at 09:31:22, then a
fresh isolate at 09:32:27 ("version tag ... names no release seq", the first line of a new isolate), then the reset's
prepare on its alarm at 09:32:29 and `reset_prep` ready at 09:32:32. The new isolate's map was empty, so `split_at`
answered `SPLIT_AT` and `stage_fits` passed. On the bed one `wrangler dev` isolate keeps the map, so the bed refused
`Room` as designed. This is the same isolate recycle that paged twice on start 6, now on a site member. The room
check in `crate::load` is not shown wrong; the hosted row cannot test it while the threshold lives in an isolate. A
hosted `Room` refusal needs the seam to outlive an isolate (in the member's storage) or a group whose SQLite really
is within `STAGE_SHARE` of `SPLIT_AT`.

## The `splitAt` seam now outlives an isolate (the lead's ruling after the seventh start)

The seven starts end the chain as written: every step but `room` and `logs` has hosted passes. The lead ruled on
`room`: the test-faults `SPLIT_AT` override lives in storage that outlives an isolate, not a real near-full group.
`crate::split::set_split_at` now writes it to the member's own `me` table (`split_at:<chain>`, deleted by `null`), and
`crate::split::split_at` reads that row; no isolate map is left. A product build compiles none of it.

**The bed proves it across a restart, and today's code fails the same sequence.** `tests/f276bed/anchor.sh restart`
kills `wrangler dev` and launches it again on the same persisted state, so every isolate's memory goes and every
object's storage stays. The driver's `room` with `ROOM_RESTART` set runs it between `/bench_seed {"splitAt"}` and the
reset. Both runs: a fresh bed (`BF89=1 TARGET=20000000`), then `t0,room,logs`.

| Site build | After the restart | `room` |
| --- | --- | --- |
| before the fix (main `b21188aa`'s site) | reset 9 prepared on all 3 voters (`ready` ×3) and applied its `To` at 98; no `Room` refusal, no page | **Fail**, as the seventh start |
| with the fix | site 2 logged "reset 9 refused: 18251012 bytes of snapshot on 32350208 bytes, SPLIT_AT 33963418"; graft-ops `Paged` once, then `PagedBefore`; every voter's tiers kept | **Pass**; `logs` passed (deep audit equal to the fold at 103, 103 shared log entries, none differ) |

`room` now sets `splitAt` 5% above the member's SQLite, not 1 byte: the reset still needs more than half that room
(an unsplit group's snapshots are most of its SQLite), and the room's few writes stay under it, so an unsplit group's
follower that becomes leader starts no split. `logs` audits the child only when the parent is split.

**The scoped row.** On graft-m7q, approved by the lead as a new row: setup through `seed`, then `hook seedrows t0 room
logs down`, at a $3 stop, with the 6 h teardown, the EXIT-trap read-back and the any-stray-page rule.

## The scoped row passed `room` and `logs` hosted

The lead's scoped row on graft-m7q, from `m7-wp17` `83888b3e6` (main `2dee65f8`'s site), 2026-12-09 10:50Z to 11:20Z,
STOP=3: setup through `seed`, then `hook seedrows t0 room logs down`. $0.26 at the last read before teardown. `down`
finished from the chain; read-back empty for every kind (scripts, containers, buckets, queues, secrets, Durable Object
namespaces) and no `graft-m7q-read` token left.

| Step | Result |
| --- | --- |
| t0 | Pass: issue 201, refs at t on 3 voters |
| room | **Pass**: entry 9 on site 2 refused `Room` (`splitAt` 5% over its SQLite, now in the member's storage); graft-ops `Paged` once, then `PagedBefore`, across 2 executor runs; every voter's tiers kept and equal at 1307 |
| logs | **Pass**: deep audit on the parent equal to the fold at 1307 (core and metadata); every voter's `/log` digests equal at all 1307 shared indexes. The group is unsplit, so no child audit |

No step saw a graft-ops page other than `room`'s own: every run logged `vcpu: n of 15000` until teardown. One
`vcpu` page came at 11:20:20, during `down` and after the last step: that run also logged "Durable Object Namespace
was deleted" for the reset, as teardown removed graft-ops' namespaces and secrets under it. It falls outside every
step's check and is teardown's, not the install's.

With the seven starts, every step of BF-89 and BF-63's chain now has a hosted pass: restore, both splits, three
resets with their checks, the replaced voter, `room` and `logs`.
