# M7-WP15: BF-87's vault side, seventh rerun on graft-m2b (vault7)

vault7 ran on 2026-12-10 from 05:36Z to 09:15Z, under the lead's GO (T-01a17bda): a $2 stop, raised to $3.50 at 06:45Z, and HARD_MIN 360. It ran from `m7-vault7b`: `958c30e6`, which ends the row only once the row repositories' network packs are copied too, and from 06:51Z `b4c053eb`, which lets a running row take a raised stop from `$W/stop`. Both sit on main `25ebde50`, which scopes clause 2's drain to the row's own copies. The vault was `graft-m2b-vault7`, a new bucket. The row repository was `m2b/bf87d` (`repo:65563`), with `SNAP_REPOS=65561,65562,65563`. The lead ended the row at 08:57Z (ruling (a)), once the feed had stalled.

**Result: the vault side ran clean, and the install's change feed stalled. From 08:45:48Z every feed round failed for the 19 repository chains with inline GC, because their leaders had archived past the feed's cursor (F347, built at $0 on this branch). Those entries never reached the vault, so clause 2's row copies could not finish, and the row ended on the lead's ruling. F345 held objects whole on hosted, and the old networks' shards woke hourly for empty promotions (F346).**

- **Clause 1 passes.** 197 invocations, every one `ok`; max CPU 13.2 s; wasm memory peaked at 81 MB.
- **The walk took 51 minutes and the copies ran faster than on vault6.** The walk read the chain list from 05:53 to about 06:44Z (vault6: 95 minutes). Copies ran about 1,650 to 2,100 an hour against vault6's 1,600: 5,958 copies in 217 passes, median 34 a pass against vault6's 28.
- **F347 stopped the feed for 19 chains.** From 08:30Z rounds alternated with "planned=19 read=0: every source failed", and from 08:45:48Z every round failed. The members answered `/log_rows` 200, but their pages started past the cursor and the round read only the pages' rows.
- **F345 held objects whole on hosted.** From 08:03Z the strip step counted `held_whole` and `no_snapshot`, 7 rising to 21. The vault held `repo:65561`'s snapshot to 3, `repo:65562`'s to 9 and `repo:65563`'s to 7 and 374, against stripped entries up to 74, 83 and 284, so nothing was stripped past a snapshot.
- **The restore plan: 4,013 chains, 2 stuck, 93 of 95 repositories restored.** vault6 had 3 stuck and 92. `repo:65563` now restores from its snapshot at 374 to 390. `repo:65561` (entry 74) and `repo:65562` (entry 83) are stuck as on vault6. The install wrote their forced snapshots at 176 and 204, but the feed carried neither chain past 159 and 188, so the vault never learned those snapshots.

Cost: **$2.16** for the row, from graft-m2b's ($2.14) and the vault account's ($0.02) usage since 05:36Z, read at `teardown done`. The STOP fired at 09:01:36Z at $2.04. `graft-m2b-vault7` is locked to about 2027-01-14.

The row ran as the orb service `vault7`: `tests/m7/wp15/bf87v.sh` with `RUN=vault7 VAULT=graft-m2b-vault7 NAME=bf87d HARD_MIN=360 SNAP_REPOS=65561,65562,65563`. Raw logs are in `tests/m7/raw/vault7/`, scrubbed of both accounts, the workers subdomain, home paths and the owner's token. The restore plan's 19 MB JSON is summarized in `restore-plan-summary.json`.

## The clauses

| Clause | Result | Evidence |
| --- | --- | --- |
| 1. Every invocation finishes inside its budget | **pass** | 197 invocations from 05:52 to 09:07, every one `ok`, none `exceededCpu` or `exception`; max CPU 13.2 s, `wasm_mb` at most 81. Five passes logged a failed copy (three R2 internal errors on `uploadPart`, `put` and `completeMultipartUpload`, and one `uploadPart` on an upload R2 no longer knew); each copy stayed owed |
| 2. The backlog drains turn by turn | **fail, blocked on F347** | No two passes in a row went without a copy, except during the walk's first minutes (at most 3, while the walk and first objects ran and `held=11` had no copy time yet). The row's own copies: `repo:65561`'s and `repo:65562`'s networks owe nothing, but `repo:65563`'s network still owes 47 packs (4.76 GB, the largest 227 MB), none started, since the copy turn stood at network 131410. The row's later snapshots were never owed, because the feed never carried the entries that name them (F347). The drain numbers are below |
| 3. A resumed copy matches the source | **partial** | Two 2.43 GB snapshots of `repo:65536` (to 1436 and 5540) copied over many passes, 290 parts each, and are in the vault at their full length (`vaultsnap.log`); a third (to 5762) was at part 66 at the stop. The vault checks each against its key's digest before it completes; the row did not read them back. No `repo:65563` pack was copied, so the 75.5 MB packs of `big.jsonl` give no answer |
| 4. The chain's GC state comes from the backfill | **pass for what the feed carried** | `repo:65563`'s backfill ran from 1 to 368 and ended. `state/vault` holds its `windows` and `inlined` rows for 379, 380 and 381, the first three doomed entries; `deferred` names no chain. The other ten doomed entries (395 to 404) are past the feed's cursor of 390, so the vault never saw them (F347) |
| 5. The strip | **no answer, blocked on F347** | 28 objects under `stripped/` (`repo:65541`, `repo:65560` and 22 ranges of `repo:65563` from 4 to 286), each after its probes saw 410 `INLINE_GONE`. The doomed entries answered 410 from 06:33:50 (`watch.jsonl`). 379 to 381 are still under `inlined`, waiting for the `Promoted` that covers them, which is past the feed's stall at 390, so their strip never came due. 395 to 404 never reached the vault. `restore plan` starts `repo:65563` from its snapshot at 374, past every stripped entry |
| 6. The extras stay down | **pass** | `running` was above 2 at 4 of 150 samples, each at a burst (06:32, 07:32, 08:32), and `high` never passed 2. The reaper tore the shards down each time, and the sweep at teardown found none running (`reaper.log`, `sweep.log`) |

## The drain rate

| Phase | Passes | Copies a pass, median | Copies an hour |
| --- | --- | --- | --- |
| Walk (05:52 to 06:45) | 66 | 39 | about 2,100 |
| After the walk (06:45 to 09:07) | 143 | 33 (mean 28.3) | about 1,650 to 1,900 |

Owed copies rose from 10,403 at the first pass to a peak of 86,699, as the walk and the fills named the install's history, and fell to 85,602 by the last pass. At about 1,800 copies an hour, the 85,600 owed take about 48 hours once nothing new is named. 106 passes stopped on the copies' time budget and 108 on their turns. `missed_total` reached 241, each with its reason in the vault's log.

## F347: the archive step outran the feed

The members' archive step on a chain's leader archives a range once it is past its keep (`workers/site/src/archive.rs`, `crates/git/src/log_archive.rs`) and never reads the feed's cursor or `export_acked`. With the row's test windows (cruft keep 10 minutes), the leaders of the 19 inline-GC chains (65541 to 65563) archived past the cursor within the row. At 08:50Z the cursor and site a's newest archive object stood at, for example, `repo:65563` 390 and 510, `repo:65561` 159 and 190, and `repo:65541` 606 and 630. A member's `/log_rows` page from the cursor then starts past it and names the archive object, and the round read only the page's rows, so it counted the chain unread every round, for good.

On a product install the same happens to any chain whose feed falls a keep period behind it: 14 days of cruft keep with GC, 30 days of `LOG_KEEP` without [inference].

The fix, on the lead's ruling (`decisions/DECISIONS.md`, "`feed-archived-range`"): a round whose source's log starts past the cursor reads the range from that archive object, as the entries endpoint does. A stripped object's rows come back with each inline pack put back, or as `STRIPPED_ROW` where GC deleted it. The vault absorbs those rows (F339), but a lifeboat importer halts `Undecodable` on them (`crates/raft/src/import.rs`, `feed`), which `decisions/OPEN-QUESTIONS.md`, F347, keeps open.

## F346: the hourly shard bursts

About once an hour, at :31 to :33 (06:32, 07:32 and 08:32Z here, and on vault6 as well), idle repository leaders on site a run their alarm archive step and find a range due that no `Promoted` covers. Each promotes first with `POST /promote?wait=10&next=1&warm=start`, then `/validate?warm=start`, on each site in turn. `warm=start` starts a stopped shard, which then rehydrates. In the 08:31 burst, all 19 promotions were "0 packs, 32 B", on networks 65541, 65542, 65545, 65548, 65551, 65553, 65555, 65558 and 65560 to 65562 (`burst-0831.jsonl`); the 07:31 burst was the same (`burst-0731.jsonl`). The edge's export routes and the vault made no shard call. Why the step falls due hourly here is not established.

Clause 6 held through every burst, because the reaper tore the shards down within a minute. A product install pays the same rehydrate once per keep period for every idle network. The proposed fix, open in `decisions/OPEN-QUESTIONS.md`, F346: a promotion whose range names no pack calls no shard, and the site puts the constant 32-byte empty pack itself.

## The days

| Step | At (UTC) | What happened |
| --- | --- | --- |
| State, image, export bucket, site 1, big pushes, site 1b | 05:36 to 05:42 | GC on for the row repositories; three 72 MiB pushes (entries 382, 384, 387); the feed on |
| Snapshots, edge, vault, push, site 2 | 05:42 to 05:49 | Forced snapshots of 65561 (176) and 65562 (204, 205); the edge with `EXPORT`; `vault init`; 16 doomed entries (379 to 404); expiry on |
| Walk | 05:53 to about 06:44 | 192 slots |
| Fills and copies | 06:44 to 09:01 | `repo:65563`'s snapshot forced at 449 at 06:42; the bursts at 06:32, 07:32 and 08:32; the feed failing for 19 chains from 08:45:48 |
| End, teardown | 09:01 to 09:15 | The lead's stop; vault cron off, vault listing, restore plan, site off, edge back on `ce30b589`, vault Worker deleted, export bucket emptied and deleted, sweep |

## Teardown and read-back

The read-back at 09:15 (`readback.log`):

- **Install:** scripts `graft-m2b-edge`, `-ops`, `-site-a`, `-b`, `-c` and `-tools-edge`, with the edge on `ce30b589`. Buckets: the three site pack buckets. Queues: the three `prsync` queues. Sites a, b and c carry `GRAFTYARD_AUDIT` and `SHARD_INSTANCE` only.
- **Vault account:** no script. Buckets `graft-m2b-vault` to `graft-m2b-vault7` are all locked.
- **Repository:** `m2b/bf87d` (`repo:65563`) stays on graft-m2b.
