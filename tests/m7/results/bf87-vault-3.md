# M7-WP15: BF-87's vault side, third rerun on graft-m2b (bf87x)

The third vault-only rerun ran on 2026-12-09 from 10:24Z to 12:07Z with a $2 stop, under the lead's GO (T-01a17bda). It ran from main `b21188aa`, which carries F340's copy share, plus the row script changes this report commits: three large pushes, `restore plan` before teardown, and `r2.py pull`. The vault was `graft-m2b-vault4` and the row repository `m2b/bf87d` (`repo:65563`).

**Result: F340's share held, but copies still fell behind. At 11:16:38Z a duplicate export object stopped the vault, and the lead stopped the row at 12:01Z.**

- **The share held.** Every pass with copies owed gave them 7 to 9.9 s, except 5 of 27 passes, which got 2.7 to 3.4 s or 0. On bf87w, 74 of 121 passes gave copies 0 ms.
- **Copies are the limit now.** A pass finished 2.8 copies on average, about 0.41 copies per second of copy budget. Each copy waits about 2.5 s on its reads and part uploads, so serial copies can't keep pace with the backfill.
- **Clause 3 got no answer.** No copy suspended, because copies finished one at a time and never reached the large packs.
- **F341 stopped the vault.** The install's export feed wrote one batch twice. Every pass after 11:16:38Z failed at the feed, before any backfill or copy.

Cost: **$0.98** for the row. graft-m2b's day total went from $2.00 to $2.98, and the vault account's stayed at $0.01 (`row.log`, `spend-*.log`). `graft-m2b-vault4` holds 243 objects (761 MB) under 35-day locks.

The row ran as the orb service `bf87x`: `tests/m7/wp15/bf87v.sh` with `RUN=bf87x VAULT=graft-m2b-vault4 NAME=bf87d`. The lead's STOP came at 12:01Z. A TERM to the script ran its teardown trap, and the service was stopped after `teardown done`. Raw logs are in `tests/m7/raw/bf87x/`, scrubbed of both accounts, the workers subdomain and home paths. `vlog-events.jsonl` holds every vault event, and `copy-series.tsv` holds the per-pass series.

## The days

| Step | At (UTC) | What happened |
| --- | --- | --- |
| State, image, export bucket, site 1 | 10:24 to 10:26 | GC on for `repo:65563`, no feed (`site1.log`) |
| Seed | 10:26 | Windows (10 min, consumed 5 min, a run every 2 min); `Start` at index 7; three pushes (`windows.jsonl`, `started.jsonl`, `seed.jsonl`) |
| Large pushes | 10:26 to 10:28 | Three pushes of 72 MiB of random bytes on `big`, 29 to 31 s each. They landed as stored packs of 75.5 MB at entries 13, 15 and 18, under the edge's 80,000,000-byte cap (`big.jsonl`) |
| Past `Start` | 10:37 | The chain's first stored index reached 13 (`past.jsonl`) |
| Site 1b, edge, vault | 10:37 to 10:40 | Feed on. `vault init` set 5 lock rules, `stripped/` among them, and the row checked them before going on (`vault-2.log`) |
| Push, site 2 | 10:40 to 10:42 | 10 doomed pushes, inline at entries 25 to 51 (`push.jsonl`, `site2.log`) |
| Share | 10:49 to 11:16 | 27 passes with copies owed, each with `copy_share_ms=10000` (`copy-series.tsv`) |
| Cut | 10:51 | `doomed` force-pushed away (`cut.jsonl`) |
| F341 | 11:16:38 | Every pass from here fails at the feed object `29946916.0` (`vlog-events.jsonl`) |
| Stop, teardown | 12:01 to 12:07 | The lead's STOP; the trap's restore plan, teardown and read-back (`row.log`) |

## Vault clauses

| Clause | Result | Measured |
| --- | --- | --- |
| 1. Every invocation finishes inside its budget | **pass** | 81 invocations from 10:45 to 12:04, every one `ok`. CPU median 0.44 s, p90 1.92 s, max 3.60 s; wall time up to 45 s (`vlog-final.json`, `vlog-events.jsonl`) |
| 2. The backlog drains turn by turn | **fail** | 75 copies finished out of 76 tried across 27 passes: 39 packs (20.7 MB, the largest 12 MB) and 36 snapshots. Owed copies rose from 440 to 31,859, and to 32,348 by the last sample. The table below has the rates |
| 3. A resumed copy matches the source | **no answer** | `copying` was null at every sample. The three 75.5 MB packs were never owed: they wait on `repo:65563`'s backfill, which never started (`next` 1 of 64), behind 24 others. Network 131296 owes 58 packs of 106 to 207 MB, but its turn never reached them |
| 4. The chain's GC state comes from the backfill | **no answer** | `repo:65563`'s backfill never started before F341 stopped the vault |
| 5. The strip | **no answer** | Same: no `stripped/` object |
| 6. The extras stay down | **pass** | The reaper tore down 17 old-network shards in 3 rounds (11:31 to 11:34). `running` was above 0 for at most 2 samples in a row, never 5, and the sweep at teardown found none (`reaper.log`, `sweep.log`) |

## Clause 2: one copy at a time finishes 0.41 copies a second

Across the 27 passes with copies owed, the copies had 184 s of budget, a mean of 6.8 s a pass. In that time they tried 76 copies and finished 75: **2.8 copies a pass, 0.41 copies a second of copy budget.** Over the same 27 minutes the feed and the backfills named about 1,160 new copies a minute (440 to 31,859).

| Pass | Tried | Packs | Snapshots | Backfilled | Copy budget (ms) | Owed |
| --- | --- | --- | --- | --- | --- | --- |
| 10:49:51 | 7 | 7 | 0 | 83 | 9,630 | 440 |
| 10:52:51 | 4 | 1 | 3 | 200 | 9,124 | 6,262 |
| 10:55:52 | 3 | 0 | 3 | 209 | 9,602 | 10,833 |
| 10:58:54 | 3 | 0 | 3 | 404 | 9,079 | 15,110 |
| 11:02:54 | 3 | 0 | 3 | 39 | 9,898 | 18,916 |
| 11:06:53 | 3 | 0 | 3 | 106 | 8,801 | 22,867 |
| 11:10:52 | 4 | 2 | 1 | 39 | 8,952 | 27,895 |
| 11:12:51 | 4 | 4 | 0 | 0 | 9,218 | 29,889 |
| 11:15:51 | 9 | 9 | 0 | 32 | 9,344 | 31,859 |

(One row in three, plus the first and last. `copy-series.tsv` has every pass.)

Bytes don't set the rate. The 39 packs total 20.7 MB, most of them under 2 KB, and one snapshot (a core and a metadata object) took about 3 s. A copy waits on its listing, a HEAD, its read, the upload's start, its part and its completion, one after another. The CPU stayed low: median 0.44 s an invocation. So the copies wait on I/O, and several in flight share the same time. That fix is `vault-copy-parallel` (`decisions/DECISIONS.md`), built at $0 on `m7-copy-parallel`.

## F341: the export feed wrote one batch twice

The vault refused feed object `29946916.0` with "repo:131296: entries 5075..+24 where the feed needs 5099..=5098". The export bucket held two objects with the same batch:

- `export/000029946915/0000000002`, written at 11:16:14;
- `export/000029946916/0000000000`, written at 11:16:31.

Both name the same 11 chains and ranges, for example `repo:131296` 5075 to 5098. Only the minute differs, and the next object, `29946916.1`, starts at 5099. Rounds on graft-m2b took about 18 s each, but `round_due` lets a new claim start 9 s after the last. A second round read `export-state` before the first wrote it, planned the same batch, and landed in the next minute. Its create-only put used a new key, so nothing refused it. The lead confirmed this in the code and filed it as F341, owned by WP14: a lease on the round claim, plus readers that skip an object entirely at or below their cursors.

The vault's `check_object` refusal is correct for its rule ("once carried, a chain never skips an index"). After the refusal it never moved past the duplicate, so every later pass failed.

## The restore plan

`graftyard restore plan --cutoff <12:02Z> --dir` ran over a pull of the vault bucket: 204 objects, 740 MB, in about 30 s (`restore-plan.log`, `restore-plan.json`). It exited 0. It restores 3 chains to the cutoff: `authz:1` to 7, `ids` to 9 and `names:0` to 8, each from entry 1, with 24 rows and 0 stuck. Its newest row is from 03:31Z, 8.5 h before the cutoff.

The other 63 repository chains the feed carried are left out, because the restore keeps a repository only when a `Names` `RepoOwner` row in the plan names its owner (`cli/src/restore.rs`, `read_plan`). `names:0` holds only its 8 entries from after the feed started, and every repository on graft-m2b was created before that, so no row names them. Its backfill never ran before F341. This is what the plan should report for a vault whose `Names` backfill is still owed, but a restore from it would have no repositories. Once the backfill fills `names:0`'s history, those repositories are kept.

## Teardown and read-back

The trap tore the row down from 12:01 to 12:07:
- the vault cron cleared and the vault snapshot taken;
- the restore plan;
- site off (sites a, b and c with `GRAFTYARD_AUDIT` and `SHARD_INSTANCE` only);
- the edge rolled back to `ce30b589`;
- the vault Worker deleted;
- the export bucket emptied (251 objects) and deleted;
- the sweep, with no shard container running.

The orb service was stopped after `teardown done`, and no orb service for the row runs. The read-back at 12:07 (`readback.log`):

- **Install:** scripts `graft-m2b-edge`, `-ops`, `-site-a`, `-b`, `-c` and `-tools-edge`. Buckets: the three site pack buckets. Queues: the three `prsync` queues.
- **Vault account:** no script. Buckets: `graft-m2b-vault` and `graft-m2b-vault2` (locked to about 2027-01-12 and 2027-01-13), `graft-m2b-vault3` (to about 2027-01-13), and `graft-m2b-vault4`, which holds 243 objects and 761 MB under its 5 rules of 35 days, so it is locked to about 2027-01-13. Delete each then with `r2.py <bucket> lock-clear`, `empty`, then `bucket-delete`.
- **Repository:** `m2b/bf87d` (`repo:65563`) stays on graft-m2b.

## Next

The next vault rerun runs from main once F341 and `vault-copy-parallel` have both merged, with the same $2 plan and `graft-m2b-vault5` (the lead's GO of 2026-12-09).
