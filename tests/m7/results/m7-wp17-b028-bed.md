# M7-WP17: B0-28 on Rust, in the anchored F276 bed

Branch `b028-bed`, 2026-12-18, $0. This runs the row "B0-28 on Rust" (`build/BUILD-PLAN.md`, M7-WP17, "Acceptance") on
the product's own site, edge and graft-ops builds (test-faults, from this branch, which is `origin/main` 6d704990 plus
the fix below), in local workerd under a real trust anchor. The bed is `tests/f276bed/anchor.sh` with `B028=1`, and the
driver is `tests/f276bed/b028.mjs` (`tests/f276bed/BF63.md`, "B0-28 on the bed"). M0-WP8's TypeScript run is
`tests/m0/results/m0-wp8.md`.

## Result: PASS, after one product fix

Both refs returned to their day-0 targets on every voter. Every object they reach was read back through the edge, and
every truncated range is covered by committed `Archived` records whose keys are in two site buckets with their digests.
No refusal, no missing object, and no truncation past an uncovered range.

The first restore attempt on this bed could not have passed: `/repair` answered
`{"failed":"codec version 252, this release reads 1"}`. That is a product bug, now fixed on this branch with a
regression test (see "The bug").

| Measure | Value |
| --- | --- |
| Span | Day -3 to day 30 (one day = 75 s), 34 scaled days in 43 min (setup 10:11:58Z, restore 10:55:20Z); days 2, 3 and 25 skipped (bed restarts) |
| Entries committed on `repo:65536` | 208 at the check (the restore's `RestoredTo` at 208); `to` = 55 |
| Pushes | 44 pushes through the edge: 8 stored packs (1.2 MB blob each) and 36 inline, 0 retried. The repository also holds the commits of two aborted starts (before the state moved to tmpfs) and a probe branch made and deleted before `setup`, which started from the refs they left |
| Day-0 targets (t = 1797588945333, index 55) | `feature` 7d34514c, `release` 82f27533 |
| Day 1 | `feature` deleted; `release` force-pushed to an unrelated root, 2ee00613, then pushed on from there every fourth day |
| Refs before the restore (all 3 voters) | `feature` absent, `release` 0af97ff4 |
| Refs after the restore (all 3 voters) | `feature` 7d34514c, `release` 82f27533 |
| Restore | `graftyard admin repo-restore` 201 (`Release` entry 9). graft-ops' first run logged `Restored { entry: 9, repo: RepoId(DbId(65536)), to: Index(55) }`, 715 ms after the post; its second run answered the same index. 0 refusals |
| Objects the targets reach | 18 (5 commits, 9 trees, 4 blobs). A bare clone through the edge reaches the same 18; `git fsck --full --strict` clean; each object read back by `cat-file --batch` with its SHA-1 recomputed: 18 read, 0 missing, 0 bad |
| Shards | `git fsck --strict` clean on all three sites' disks |
| `Archived` (archive ranges) | 34 at the restore, 36 at the second check, contiguous 1 to 136 with no gap; the same keys on every voter; each in two of the three buckets with its SHA-256; each read whole by the product's reader (b030 `verify`: digest, contiguous indexes, `prev` chain). The range holding `to` is 52 to 55, format 2 (stripped), in buckets 0 and 1 |
| `Archived` (snapshots) | 70 committed snapshot keys (both tiers), each in two buckets |
| Truncation (stored log's first row) | at the restore: 128, 128, 128 (sites 0, 1, 2); at the second check: 136, 136, 136. All past `to` = 55, and all inside the committed ranges |
| `/status` `base` | at the restore: 101 (leader, site 0), 128, 128. A leader's in-memory log base moves only when it installs or restarts, so the stored log is the measure |
| GC | 16 `Collect`s, 0 expired: the deleted and force-pushed values stayed GC roots through `ref_log` (as in M0-WP8). `ref_log`'s shortened window pruned moves at indexes up to 33 by the restore and 42 by the second check (35 scaled days old; up to 33 is before this run's setup at 40), all below `to`, so `targets_at` 55 held |
| Sweeper | 24 consumed packs and 3 markers deleted on site 0 before the second check, which still read all 18 objects |
| Pages | 2 `PAGE shard network 65536: rescue missed: ... entries 86..=86 have bases no pack provides` (day 8); 2 `PAGE graft-ops vcpu: ... READ_TOKEN` (the bed has no read token, as BF-89's bed). None about the restore |

The check ran twice: right after the restore (`pass: true`) and again after the sweeper deleted the consumed packs
(`pass: true`). The JSON lines are in the bed's `b028.jsonl` (not committed; the bed directory is scratch).

## The bug: `RestoredTo` could not read a stripped archive

`workers/site/src/repair.rs`, `index_at`, finds `to`. For a t inside an archived range, it reads that range's archive
object and decodes every row as a stored `LogEntry` (`codec::from_bytes`). On a chain with GC on, at a site with
`GRAFTYARD_INLINE_GC` (`decisions/DECISIONS.md`, "`inline-gc`"), archives are `ARCHIVE_FORMAT_STRIPPED`. Each row then
begins with the entry's 32-byte digest, so the first byte is not the codec version. Every restore whose t fell in such
a range therefore answered `failed`, which graft-ops logs as an error and retries forever. The product never restores
past the cruft keep (14 days) on such an install. That is B0-28's whole case: day 0 restored on day 30.

- **Evidence.** On this bed, before the fix, `/repair` with t = 1 (archive 1-1, stripped) answered
  `{"failed":"codec version 252, this release reads 1"}`. b030's `at` read, which goes through
  `graftyard_git::inline::archived_entry`, answered index 1 for the same t.
- **Fix** (commit 3eada8e44). `index_at` reads rows through `graftyard_git::inline::archived_entry`, as
  `crate::load` and `crate::b030` already do, in a new `archive_entries`.
- **Regression test.** `repair::tests::index_at_reads_a_stripped_archive_as_a_stored_one` builds both archive formats
  with `archive_object_in` and requires the same indexes and times from each. With the old decoding it fails with
  "codec version 19, this release reads 1"; with the fix it passes (`cargo gc test -p graftyard-site --lib
  repair::tests`).
- The same rows also feed `reset_route`'s `index_at`, so `ResetTo` had the same failure.

## What was scaled, and what the bed changed

- **Time [scaled].** One day is 75 s of wall time, and nothing is clock-skewed. Through the test-faults GC window hook
  (`/bench_seed {"gcWindows"}`, `GcEvent::Windows`, recorded at index 40) the chain's windows are the design's days at
  that scale: `cruft_keep_ms` 1,050,000 (14 days), `ref_log_keep_ms` 2,625,000 (35, RESTORE_WINDOW), `consumed_keep_ms`
  525,000 (7), `every_ms` 75,000 (GC daily). `ref_log`'s window also bounds `RestoredTo`'s `Window` refusal.
- **The 30-day log rule [scaled by the product].** With `GRAFTYARD_INLINE_GC`, a chain with GC on keeps entries for its
  cruft keep, not `LOG_KEEP` (`log_archive::View::keep`), so the shortened window aged the day-0 entry out of every
  log. It was archived in 52-55 and truncated on every voter by day 15. `LOG_MAX_BYTES` and `ARCHIVE_RANGE_MAX` are the
  product's; `archiveCap` was not used.
- **Snapshots [driven].** The design snapshots at least once a calendar day (`snapshot_due`), and a scaled day is not a
  calendar day. So the driver forced a snapshot of each tier daily (`/bench_seed {"force": t}`) on a follower,
  alternating between the two, as M0-WP8's runner did.
- **The sweeper [driven].** Each site's pack sweeper ran every third day through `/_bed/sweep`, standing in for its
  Cron Trigger. Archiving, promotion, GC and truncation ran on the members' own alarms, and graft-ops ran once per
  `GET /ops`, as on the BF-63 bed.
- **Scale.** 208 entries and 18 objects reached at `to`, against M0-WP8's 278 entries and 397 objects. The packs here
  are real git packs (`index-pack` on the shards, `fsck --strict`), which M0-WP8 modeled.
- **Bed switches (`B028=1`).** The sites' `GRAFTYARD_GC_EXPIRE` and `GRAFTYARD_INLINE_GC`, and 32.53 in the edge's
  `FORMATS_ENABLED`.
- **The sites' `SITE` binding (every anchored bed run).** Before this change no site bound itself, so a promotion's or
  a GC run's `in_band` call failed with "Binding `SITE` is undefined". Ranges that name a pack were never promoted or
  archived, and no `Collect` committed. `anchor.sh` now binds each site to itself, as `workers/site/deploy.mjs` does.
- **Disk.** On this orb's root disk, pushes took 15 to 30 s and the members shed reads `overloaded`, so the bed's
  `state` and shard data moved to tmpfs (`/tmp/b028bed`, symlinked). Two bed restarts kept every object's storage:
  one to add the `SITE` binding at day 3, and one after the orb's tool executor was replaced at day 24, which killed
  workerd. They account for the skipped days.

## Not shown

- **The "rescue missed" page.** On day 8 the shards at sites 0 and 2 could not resolve entry 86's pack (`release-d8`,
  inline) against their disks, after GC's first two `Collect`s (77 and 81). Each dropped its cursor, paged, and rehydrated, and
  every later catch-up was clean. The same message without the rescue prefix appeared once at entry 36, before the
  `SITE` binding, so before any `Collect`. The cause was not investigated. It did not touch the restore or the objects
  (every shard's fsck is clean, every object reads), but a page in a healthy run is worth a look under M7-WP12's GC.
- **Expiry.** No cruft expired (16 `Collect`s, 0 expired), because every deleted object stayed a root through
  `ref_log`, as in M0-WP8's main run. M0-WP8's `noreflog` control, where GC deletes the objects and the restore
  refuses `Missing`, is not repeated here; the native tests cover the refusal (`tests/m0carried/plant471.py`).
- **Follower offline across a truncation (InstallSnapshot).** Not exercised: no voter fell behind the leader's base.
- **Real calendar effects** (Cron Triggers, R2 lifecycle, a calendar-day snapshot) are as in M0-WP8's "What limits
  the result".

## Commands

From a worktree of this branch, with tests/m0's wrangler linked. This is what the run did: the bed was made on disk,
then its state and shard data moved to tmpfs. `anchor.sh` removes `$B/state` at start, so the move comes after it.

```
B=$HOME/bedtmp/b028; F=http://127.0.0.1:8821
B=$B B028=1 TARGET=0 P=8821 SP=8860 bash tests/f276bed/anchor.sh
kill -- -$(cat $B/dev.pid); kill $(cat $B/shard.pids); mkdir -p /tmp/b028bed
for d in state data0 data1 data2; do mv $B/$d /tmp/b028bed/$d && ln -s /tmp/b028bed/$d $B/$d; done
: >$B/shard.pids; for s in 0 1 2; do GRAFT_DATA=$B/data$s GRAFT_LISTEN=127.0.0.1:$((8860+s)) setsid $B/shard-server \
  >>$B/shard$s.log 2>&1 </dev/null & echo $! >>$B/shard.pids; done
B=$B P=8821 bash tests/f276bed/anchor.sh restart
node tests/f276bed/b028.mjs $F $B setup
node tests/f276bed/b028.mjs $F $B days       # about 42 minutes
node tests/f276bed/b028.mjs $F $B restore,check
B=$B bash tests/f276bed/anchor.sh stop
```

A bed with `B` on tmpfs from the start (about 600 MB at the end of this run) should be equivalent; that was not run.
On this run the seed's group creation answered "created, but no member leads" three times under the other agent's
build load: each new `names:` group elected a leader only on a later call. So `seed.mjs` was finished by hand on the
live bed, with `CreateRepo` (committed on an earlier try as repo 65536) skipped. The site was rebuilt with the fix and
swapped in through `anchor.sh restart` before `setup`.

## Cost

$0: local workerd, local R2 and local shard-servers only, with no Cloudflare account calls.
