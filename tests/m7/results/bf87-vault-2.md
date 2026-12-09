# M7-WP15: BF-87's vault side, second rerun on graft-m2b (bf87w)

The second vault-only rerun (plan `tests/m7/results/bf87-vault-rerun-plan.md`, "The second rerun, after F339") ran on 2026-12-09 from 06:23Z to 09:03Z, under the lead's GO (T-01a17bda) with a $2 stop. It ran from main `d4a180ac` plus `79a623d`, which changes only the row script.

**Result: F339 holds, and so does F242's budget. Clauses 1, 4, 5 and 6 pass. Clause 2 fails: the backlog never drained, because the backfills took nearly all of every pass's budget. Clause 3 got no answer, since no copy ever suspended.**

- **F339 worked.** The backfill of `m2b/bf87c` (`repo:65562`) read its collected inline entries stripped. No page answered 410 `INLINE_GONE`, and 77 rows came in stripped across six chains. The chain kept its windows, and all 10 doomed entries were tracked from first sight. Their `entries/` page was written again under `stripped/` at 08:02, with the 10 entries as `STRIPPED_ROW` rows and every other row byte for byte.
- **The pass line explains clause 2.** All 121 passes stopped on `copy_stop=budget`. In 74 of them the copies had 0 ms of budget left. Owed copies rose from 9,835 to 89,658 as the feed and 13,501 backfilled entries named graft-m2b's history, while the passes tried 161 copies.

Cost: **$1.17** for the row. graft-m2b's day total went from $0.77 to $1.93, and the vault account's from $0.00 to $0.01 (`row.log`, `spend-*.log`). The row ended at its 08:53 hard stop. graft-m2b-vault3 holds 1,413 objects (3.3 GB) under 35-day locks.

Scripts:
- `tests/m7/wp15/bf87v.sh` ran the row with `RUN=bf87w VAULT=graft-m2b-vault3 NAME=bf87c`, as the orb service `bf87w`.
- Its exit guard was in place, and the service was stopped once `teardown done` was logged.

Raw logs are in `tests/m7/raw/bf87w/`, scrubbed of both accounts, the workers subdomain and home paths. `vlog-events.jsonl` holds every vault event.

## The days

| Step | At (UTC) | What happened |
| --- | --- | --- |
| State, image, export bucket | 06:23 | Edge `ce30b589`; sites a `cfb66076`, b `5568e286`, c `4a8dd96b`; no shard running (`state.log`) |
| Site 1 | 06:25 | GC, roll-up and inline GC on for `GRAFTYARD_GC_CHAINS=65562`, no feed (`site1.log`) |
| Seed | 06:25 | Windows (10 min, consumed 5 min, a run every 2 min); `Start` at index 9; three pushes (`windows.jsonl`, `started.jsonl`, `seed.jsonl`) |
| Past `Start` | 06:37 | The chain's first stored index reached 20 (`past.jsonl`) |
| Site 1b, edge | 06:38 to 06:43 | Feed on; edge `01a16c4f` with `EXPORT` added and `SLO_STREAM` left out (`site1b.log`, `edge.log`) |
| Vault | 06:43 | `vault init` with the CLI rebuilt from the run's tree. Lock rules: 5, `stripped/` among them, which the row checked before going on (`vault-2.log`) |
| Push, site 2 | 06:44 | 10 doomed pushes, inline at entries 40 and 42 to 52; `GRAFTYARD_GC_EXPIRE=1` (`push.jsonl`, `site2.log`) |
| Cut | 06:54 | `doomed` force-pushed away (`cut.jsonl`) |
| Gone at the install | 07:01 | No inline key left; the entries endpoint answers 410 `INLINE_GONE` for every doomed entry (`watch.jsonl`) |
| Row chain's backfill | 07:07 to 07:50 | 1 to 52, owed since the feed first carried the chain at 53 (`vault-state.jsonl`) |
| Strip | 07:38 to 08:02 | The chain's 8 backfill pages written again under `stripped/`; `36-52`, holding the doomed entries, at 08:02 (`row.log`, "stripped:") |
| Hard stop, teardown | 08:53 to 09:03 | The trap's teardown and read-back (`row.log`, `readback.log`) |

## Vault clauses

| Clause | Result | Measured |
| --- | --- | --- |
| 1. Every invocation finishes inside its budget | **pass** | 125 invocations from 06:54 to 08:57, every one `ok`. CPU median 1.94 s, p90 3.49 s, max 10.15 s (the first invocation, reading 16 feed objects); wall time up to 73 s (`vlog-final.json`, `vlog-events.jsonl`) |
| 2. The backlog drains turn by turn | **fail** | Copies: 66 packs (76 MB, the largest 22 MB, over 3 upload parts), 88 snapshots and 7 missed, out of 161 tried. Every pass ended `copy_stop=budget`, and 74 of 121 began their copies with `copy_budget_ms=0`. At the end the vault owed 89,474 packs (20.6 GB) and 184 snapshots, and two backfills (`repo:65536` at 4,227 of 7,291, `repo:65539` at 3,610 of 3,641) |
| 3. A resumed copy matches the source | **no answer** | `copying` was null at every sample. Every copy that started finished inside its pass, so none suspended |
| 4. The chain's GC state comes from the backfill | **pass** | The feed first carried `repo:65562` at 53, past `Start` at 9. The backfill read 1 to 52 with `stripped=1`. The chain's `windows` appeared at 07:32, and the backfill ended and absorbed the deferred rows by 07:50. Every collected inline entry, the doomed 40 and 42 to 52 among them, got a strip row whose gone clock started at first sight. `gone_pages=0` throughout (`vault-state.jsonl`, `vlog-events.jsonl`) |
| 5. The strip | **pass** | `stripped/entries/repo:65562/…36-…52` at 08:02, a window after the vault first saw those entries. Its 17 rows equal the original page byte for byte, with entries 40 and 42 to 52 as `STRIPPED_ROW` rows, because the backfill already stored them stripped. The chain's 7 earlier pages followed the same path from 07:38. The originals stay under their lock, as the plan expected for a test-faults window |
| 6. The extras stay down | **pass** | The reaper tore down 28 old-network shards in 6 rounds (07:32, 07:33, 08:10, 08:25, 08:32, 08:33). `running` was above 0 for at most 2 samples in a row, never 5, and the sweep at teardown found none (`reaper.log`, `sweep.log`) |

`restore plan` on the vault was not run: the row's stop came first.

## Clause 2: the backfills take the copies' budget

A pass runs the feed, then up to 20 backfill pages, then copies, all against one 20 s budget (`workers/vault/src/lib.rs`, `pass_until`). graft-m2b owes the new vault about 17,000 backfilled entries across 24 chains. Each one names the packs and snapshots it holds, so the backfills add copies far faster than the leftover budget copies them:

- owed copies went from 9,835 at the first pass to 89,658 at the last;
- the copies got budget only once the small backfills ended, at most 13.5 s in a pass.

The design's promise for a vault started on an install with a long history (`design/DESIGN.md`, Install operations, Vault: "a copy of any size finishes over as many invocations as it takes") holds for each copy, but not for the backlog. At this rate, the backfills of `repo:65536` and `repo:65539` take several more hours before the copies get whole passes.

The fix needs a decision: give the copies a fixed share of each pass, or cap the backfill pages a pass reads by time as well as by count. It needs an F-number. Clause 3 waits on it, because a copy that suspends needs a pass whose budget runs out mid-copy, and today the backfills spend it first.

## Teardown and read-back

The trap tore the row down from 08:54 to 09:03:
- the vault cron cleared and the vault snapshot taken;
- site off (sites a `d8e818f8`, b and c, with `GRAFTYARD_AUDIT` and `SHARD_INSTANCE` only);
- the edge rolled back to `ce30b589`, with the same bindings as before the row (`revert.log`);
- the vault Worker deleted;
- the export bucket emptied and deleted;
- the sweep, with no shard container running.

The vault's passes between the cron clear and the Worker's delete failed: one on a snapshot listing that did not parse, likely because the edge was already rolled back to `ce30b589`, which predates F242's `list=1` read [inference], then three on 503 (the export bucket was gone). Both fall inside teardown, after the clauses were read.

The orb service was stopped after `teardown done`, and no orb service runs. The read-back at 09:03 (`readback.log`):

- **Install:** scripts `graft-m2b-edge`, `-ops`, `-site-a`, `-b`, `-c` and `-tools-edge`. Buckets: the three site pack buckets. Queues: the three `prsync` queues.
- **Vault account:** no script. Buckets: `graft-m2b-vault` (locked to 2027-01-12), `graft-m2b-vault2` (to about 2027-01-13) and `graft-m2b-vault3`. vault3 holds 1,413 objects and 3.3 GB under 5 rules of 35 days, so it is locked to about 2027-01-13. Delete it then with `r2.py graft-m2b-vault3 lock-clear`, `empty`, then `bucket-delete`.
- **Repository:** `m2b/bf87c` (`repo:65562`) stays on graft-m2b.
