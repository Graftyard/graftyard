# M7-WP15: BF-87's vault side, eighth rerun on graft-m2b (vault8)

vault8 ran on 2026-12-10 from 10:06Z to 14:51Z under the lead's GO (T-01a17bda). It started with a $3.50 stop and a 16:06Z hard stop. At 13:10Z the lead raised them to $5.00 and 18:06Z, with a checkpoint at 14:30Z on `repo:65563`'s owed copies. It ran from `2a4ff2092`. The vault was `graft-m2b-vault8`, a new bucket. The row repository was `m2b/bf87d` (`repo:65563`), with `SNAP_REPOS=65561,65562,65563`. The row ended at the 14:37Z checkpoint, as ruled: the three row repositories still owed 21, 29 and 131 copies, and 131 was up from 127.

**Result: the feed now carries the inline-GC chains past their old cursors (F347's fix held on hosted), and the restore plan has no stuck chain for the first time: 4,016 chains, all 95 repositories restored. Clause 2 failed. The vault's passes overlap, and an overlapped pass loses its state write and its record of every copy it made. That cost 163 of 267 passes. The row repository's own packs also churn faster than the vault reaches them.**

- **Clause 1 passes, close to its limit.** All 265 invocations ended `ok`. Median CPU rose from 5.5 s in the first hour to 20.2 s in the last, as the vault's state grew to 18 MB. Max CPU was 30.8 s.
- **Clause 2 fails.** Owed copies rose from 9,031 to a peak of 90,627 and stood at 90,202 at the end. Passes that kept their state copied 1,213 objects in 4.3 hours, under 100 an hour after 12:00Z (below, "Overlapping passes lose their copies").
- **The restore plan: 0 stuck.** `repo:65561` restores from its snapshot at 201 to 231, `repo:65562` from 230 to 260, and `repo:65563` from 580 to 693. On vault7 the first two were stuck at entries 74 and 83. The owner row's shard `names:105` fills from 1 to 175.

Cost: **$2.93** for the row: graft-m2b $2.85 and the vault account $0.08 since 10:06Z, read at `teardown done`. `graft-m2b-vault8` is locked for 35 days.

The row ran as the orb service `vault8`: `tests/m7/wp15/bf87v.sh` with `RUN=vault8 VAULT=graft-m2b-vault8 NAME=bf87d SNAP_REPOS=65561,65562,65563`. Raw logs are in `tests/m7/raw/vault8/`, scrubbed of both accounts, the workers subdomain, home paths and the owner's token. The restore plan's 19 MB JSON is summarized in `restore-plan-summary.json`.

## The clauses

| Clause | Result | Evidence |
| --- | --- | --- |
| 1. Every invocation finishes inside its budget | **pass** | 265 invocations from 10:19 to 14:42, every one `ok` (`vlog-final.json`). CPU by hour, median and max: 10h 5.5 s and 15.0 s, 11h 11.8 and 18.2, 12h 18.2 and 28.5, 13h 19.3 and 28.1, 14h 20.2 and 30.8. The 30.8 s pass at 14:32:55 ended `ok`, so the platform did not hold it to 30 s. Two uploads failed with "multipart upload does not exist" (10024), and the last pass, during teardown, got a 503 |
| 2. The backlog drains turn by turn | **fail** | Owed copies: 9,031 at 10:21, 65,500 at 11:36, 90,627 at 13:44, and 90,202 at 14:37 (`vault-state.jsonl`). The row repositories owed 21, 29 and 131 at the checkpoint. 163 passes lost their state write, and those passes' copies count again as `existed` in later passes: 3,083 `existed` against 1,694 copied |
| 3. A resumed copy matches the source | **partial** | The 2.43 GB snapshot of `repo:65536` to 5540 was at part 245 of about 290 at the end. It resumed across passes, but it never completed, so it was never read back |
| 4. The chain's GC state comes from the backfill | **pass for what the feed carried** | `state/vault` holds `repo:65563`'s `windows`. `inlined` and `deferred` were empty at every sample. The doomed entries were 526 to 548 (`push.jsonl`), and the feed carried `repo:65563` to 693, past them |
| 5. The strip | **pass, with 64 left** | 56 objects under `stripped/feed/`, each removed from `feed/` after its probes (`vaultsnap.log`). 64 more were still waiting in `strip` at the end |
| 6. The extras stay down | **pass** | `running` was above 0 at 8 of 205 samples, and `high` never passed 2. The sweep at teardown found none running (`row.log`, `sweep.log`) |

## Overlapping passes lose their copies

The vault's cron fires every minute, and its invocations ran longer than that: median wall time 31 s in the 10h hour, then 64, 85, 89 and 94 s. So from 11h on, nearly every invocation overlapped the next. Each pass reads `state/vault`, writes it back after the feed's objects (`workers/vault/src/lib.rs`, the feed step), and writes it again at the end, each time compare-and-swap on its etag. When two passes overlap, the second one's feed write changes the etag under the first, the first's final write fails, and it logs `lost`. Its copies are in the bucket, but its state does not record them, so the next pass tries the same copies again and finds them `existed`.

The logs show this directly:

- **Every lost pass overlapped another invocation.** 163 passes logged `lost` and every one ran beside another invocation. Of the 96 that did not overlap, none lost. Lost passes per hour: 7, 33, 52, 47, 24.
- **The same copies repeated for 18 passes.** From 12:55 to 13:12 every pass tried 41, found 37 `existed` and missed 3, then lost its write.
- **Kept passes did all the draining.** They copied 675 objects in the 10h hour, 235 in the 11h, 53, 84 and 166 after that.

The wall time grows with the state. `state/vault` held 90,202 owed copies in 18 MB of JSON, each checksum written as 32 integers. A pass decodes it once and encodes it at every feed write and at its end. Median CPU tracked the owed count, from 5.5 s at 9,000 owed to 20.2 s at 90,000 [inference: from the two series; the row had no profile]. A larger backlog would push clause 1 past its limit too.

## Why repo:65563's owed copies grew from 127 to 131

Of the 131 packs `repo:65563`'s network owed at the end, 82 predate the row (12.75 GB) and 49 were made during it (14.0 GB), by their pack ids' times (`state.json`). From 11:55Z the network got a pair about every 13 minutes: a 32-byte empty promotion and a 679,721,542-byte pack. The pairs line up with GC runs at 13:07:30, 13:20:18, 13:33:23, 13:46:21, 13:59:27, 14:12:55 and 14:26:10 (`watch.jsonl`). Each run writes the network's live objects into one new pack. The row's windows set `every_ms` to 120,000 and the cruft keep to 600,000 (`windows.jsonl`), so a run comes due every time the shard wakes.

So the growth comes from GC's live packs, not mainly from archived ranges being promoted. A product install runs GC every 24 hours (`GC_EVERY_MS` in `crates/git/src/gc.rs`), so this is the test windows' doing.

The vault never reached those packs. A network's turn takes its oldest owed pack first, and the oldest were the 82 from before the row, which GC had long since deleted. During the row the vault tried 57 distinct packs of network 65563, 124 times, every one from December 9, and the edge answered 404 to every read (the edge's Workers Logs, the copies' `from=` reads). A 404 counts as missed and drops the copy, but a pass that lost its write lost the drop too, so the same pack was tried again: 2 to 5 times each. So the network's debt fell by at most one dead pack per kept turn, while each GC run added two. The run's own 680 MB packs sat at the back of the queue, and each became cruft at the next GC run, 13 minutes later, so they would have been deleted before their turn came [inference: none was tried].

`repo:65561` and `repo:65562` got only 32-byte empty promotions during the row, hourly at about :32. That is F346's pattern, since the row ran the code from before F346's fix. Their debt fell.

## Teardown on a stop

`amp orb service stop vault8` at 14:37:36Z cut the row's teardown after `vaultsnap`. The service's unit has `KillMode=control-group` and `TimeoutStopUSec=1min 30s`, so the stop sends TERM to every process in the service and kills them all 90 s later, and the service's own exit kills them too. The teardown ran as an EXIT trap in the same process, so it died there. It was resumed by hand at 14:39:57Z and reached `teardown done` at 14:51:26Z.

Its restore plan then failed: the vault's pull (3.7 GB) filled the orb's disk, so `restore-plan.log` and `owner-row.log` were empty. The plan was rerun at 14:53Z after teardown, with a cutoff of 14:55Z.

Both are fixed on this branch, at $0:

- `tests/m7/wp15/teardown.sh`: on EXIT, INT or TERM, a row claims its teardown (`$W/teardown.lock`) and hands it to a transient systemd unit of its own (`sudo -n systemd-run`), outside the service's group. That unit runs the script again in teardown mode, ignoring INT and TERM. A service restart sees the lock and starts no second row.
- `plan` in `bf87v.sh` checks the free disk first (8 GB by default) and logs a skip instead of filling the disk.
- `tests/m7/wp15/teardown-drill.sh` runs a fake row as an orb service, stops it with `amp orb service stop` 12 s in, and passes only if all 15 of its 10 s teardown steps log once each. Its run: **"drill passed: 15 steps, teardown done 150s after the stop"**, 60 s past the point where the old trap was killed.

## The day

| Step | At (UTC) | What happened |
| --- | --- | --- |
| State, image, export bucket, site 1, big pushes, site 1b | 10:06 to 10:12 | GC windows on for the row repositories; three 72 MiB pushes (entries 532 to 534); the feed on |
| Edge, vault, push, site 2 | 10:13 to 10:16 | The edge with `EXPORT`; `vault init`; 16 doomed entries (526 to 548); expiry on |
| Walk, fills and copies | 10:19 to 14:37 | Owed copies peaked at 90,627 by 13:44; passes overlapped from 11h; the GC pairs on 65563 every 13 minutes |
| Ruling | 13:10 | The stop raised to $5.00, the hard stop to 18:06, a checkpoint at 14:30 |
| Checkpoint, teardown | 14:37 to 14:51 | 21, 29 and 131 owed, so the row ended; the service stop cut the teardown, which was resumed by hand; the edge back on `ce30b589`, the vault Worker deleted, the export bucket deleted, sweep |
| Restore plan | 14:53 to 14:56 | Rerun after teardown: 0 stuck |

## Teardown and read-back

The read-back at 14:50 (`readback.log`):

- **Install:** scripts `graft-m2b-edge`, `-ops`, `-site-a`, `-b`, `-c` and `-tools-edge`, with the edge on `ce30b589`. Buckets: the three site pack buckets. Queues: the three `prsync` queues. Sites a, b and c carry `GRAFTYARD_AUDIT` and `SHARD_INSTANCE` only.
- **Vault account:** no script. Buckets `graft-m2b-vault` to `graft-m2b-vault8`, all locked. `graft-m2b-vault8` holds 2,860 objects: 59 under `entries/`, 740 `feed/`, 1,386 `pack/`, 617 `snapshot/`, 2 `state/` and 56 `stripped/`.
- **Repository:** `m2b/bf87d` (`repo:65563`) stays on graft-m2b.

The next row's plan is in `tests/m7/results/bf87-vault-9-plan.md`.
