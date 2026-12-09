# M7-WP15: BF-87's vault side, rerun on graft-m2b

The vault-only rerun (plan `tests/m7/results/bf87-vault-rerun-plan.md`) ran on 2026-12-09 from 03:03Z to 04:09Z under the lead's GO (T-01a17bda) with a $2 stop. It ran from `7bef24808`, whose vault and edge code equal main `97b6b9c6`.

**Result: F242 holds (clause 1 passes). The vault then hit a new bug that makes clauses 4 and 5 fail, and clauses 2 and 3 got no answer.**

The new bug: the entries endpoint answers a whole page 410 `INLINE_GONE` when any entry in the page has lost its inline pack. The vault's backfill reads that 410 as "the range was archived and dropped". It drops the backfill, owes a snapshot, and absorbs the chain's deferred rows without the chain's GC state, which is the same end state F241 set out to prevent. On the row chain `m2b/bf87b`, the backfill's page from entry 8 holds entry 12. Entry 12 is a seed push whose inline pack the install had already collected.

Separately, from 03:49 the passes copied no pack, and no copy ever suspended. The pack backlog rose throughout, so the row was torn down at 04:01 once clauses 4 and 5 could no longer change.

Cost: **$0.52** for the row. graft-m2b's day total went from $0.15 at the start to $0.67 after teardown, and the vault account's stayed at $0.00 (`row.log`, `spend-*.log`). The vault bucket holds 348 objects (0.74 GB) under 35-day locks.

Scripts:
- `tests/m7/wp15/bf87v.sh` ran the whole row as the orb service `bf87v`, with teardown in an EXIT trap.
- It drives `tests/m7/wp15/bf87row.sh` (`RUN=bf87v`, plus the new steps `site1b`, `running` and `vaultcronoff`) and `tests/m7/wp15/bf87.mjs` (new phases `seed` and `past`).
- `tests/m7/wp15/bf87vlog.py` reads the vault's Workers Logs.

Raw logs are in `tests/m7/raw/bf87v/`, scrubbed of both accounts, the workers subdomain and home paths.

## The days

| Step | At (UTC) | What happened |
| --- | --- | --- |
| State | 03:03 | Edge `ce30b589`; sites a `8bf1408a`, b `45d40742`, c `04e13791`, each with `GRAFTYARD_AUDIT` and `SHARD_INSTANCE` only; no export bucket (`state.log`) |
| Image | 03:03 | `graft-m1-site-gitshard-git:bf87` from `containers/git` at `7bef24808`, digest `9f9e94b8c08a…` (`image.log`) |
| Reaper | 03:03 | `teardown.py --all-nets` every minute, keeping the row network 65561, inside the row script (`reaper.log`) |
| Export bucket | 03:04 | `graft-m2b-export` created (`exportbucket.log`) |
| Site 1 | 03:04 | `GRAFTYARD_GC=1`, `GRAFTYARD_ROLLUP=1`, `GRAFTYARD_INLINE_GC=1`, `GRAFTYARD_GC_CHAINS=65561`, **no feed** (`site1.log`) |
| Seed | 03:05 | Windows on `m2b/bf87b` (`repo:65561`): cruft and `ref_log` 10 min, consumed 5 min, a run every 2 min. GC `Start` at index 11. Three pushes on `main` (`windows.jsonl`, `started.jsonl`, `seed.jsonl`) |
| Past `Start` | 03:18 | Ticks until the chain's first stored index was 22, past `Start` at 11 (`past.jsonl`) |
| Site 1b | 03:18 | The same variables plus the export bucket: the feed starts past the chain's `Start` (`site1b.log`) |
| Edge | 03:19 | `ce30b589` to `ebb61b2c`, with `EXPORT` added and `SLO_STREAM` left out, as on BF-87 (`edge.log`) |
| Vault | 03:24 | `graftyard vault init` with the test-faults vault build: `graft-m2b-vault2` (ENAM), pull cron every minute. Lock rules: 4, not 5 (below) (`vault-2.log`) |
| Push, site 2 | 03:25 | 10 pushes of 10 random 2 KiB blobs on `doomed`, inline at entries 43 to 52 (about 21 KB each), then `GRAFTYARD_GC_EXPIRE=1` (`push.jsonl`, `site2.log`) |
| Cut | 03:38 | `doomed` force-pushed away (`cut.jsonl`) |
| Gone | 03:46 | No inline key left in any bucket; the entries endpoint answers 410 `INLINE_GONE` for the doomed entries 43 to 52 and for the seed's inline entries 31, 33 and 34 (`watch.jsonl`) |
| Teardown | 04:01 | Started once clauses 4 and 5 could not change (`row.log`) |

The first lock rules came from a `target/release/graftyard` built from an older checkout, whose `LOCKED` predates F230's `stripped/` prefix. The CLI was rebuilt from this tree. The fifth rule was added through the R2 lock API at about 03:34, before any object existed under `stripped/`, with the same id and age that `vault init` writes. The bucket now reads back 5 rules of 35 days (`readback.log`).

## Vault clauses

| Clause | Result | Measured |
| --- | --- | --- |
| 1. Every invocation finishes inside its budget | **pass** | 32 invocations from 03:31 to 04:02 all ended `ok`. CPU: median 1.49 s, p90 2.08 s, max 2.53 s. Wall time up to 71 s. 44 pass lines (`vlog-final.json`, `vlog-events.jsonl`). On BF-87, every invocation on the same install ended `exceededCpu` or `exception` from 13:56Z |
| 2. The backlog drains turn by turn | **no answer** | The vault read 81 feed objects and backfilled 6,982 entries, so owed copies rose from 465 (03:34) to 31,794 (04:02). Copies made: 23 packs (21 KB), 16 snapshots and 3 existing; 7 missed. After 03:49 each pass stored 1 to 3 small snapshots and no pack. Every pass ended `more`. Six backfills were left at teardown, `repo:65536` at 646 of 7,285 (`vault-state.jsonl`, `backfill-410.txt`) |
| 3. A resumed copy matches the source | **no answer** | `copying` was null at every sample, so no copy suspended or resumed. The largest pack copied is 8,158 bytes and the largest snapshot 2,129 bytes (`vaultsnap.log`) |
| 4. The chain's GC state comes from the backfill | **fail (new bug)** | As planned, the feed first carried `repo:65561` past `Start`, and the vault owed it a backfill of 1 to 55. The backfill stored 1 to 7 as five `entries/` pages, then read `entries?from=8&limit=48` and got 410 `INLINE_GONE` for entry 12. Read one at a time, entries 8 to 11 answer 200 and 12 to 14 answer 410. The vault dropped the backfill, owed snapshots at 3 and 55, and absorbed the deferred rows: its state for the chain has no `windows`, `started` or `inlined` (`backfill-410.txt`) |
| 5. The strip | **fail (follows from 4)** | The install side worked: every doomed entry answered 410 `INLINE_GONE` from 03:46:50. The vault had no `inlined` row for the chain, so it tracked none of them, and no `stripped/` object was written (`watch.jsonl`, `vaultsnap.log`) |
| 6. The extras stay down | **pass** | The reaper tore down 15 old-network shards once, at 03:32:50. No shard outside the row network ran at two samples in a row, and the sweep at teardown found none (`reaper.log`, `sweep.log`) |

As first written, the row script's `running` step counted the row network's own three shards (one per site, which the reaper keeps), so it read 3 from 03:27. At 03:31, before its 5-minute stop could fire, it was changed to count only shards outside the row network.

## The bug: a backfill page past a collected inline entry

BF-87's chain had no collected inline entry below the feed's first carry, so F241's tests and vaultbed never met this case. In this row, the seed pushes rode inline (entries 12 to 15, 21, 22 and others), and the install collected them under GC before the vault started. Any chain whose GC collects an inline entry before the vault backfills it hits the same path.

The endpoint answers the whole page 410 when any entry in it lost its inline pack (`crates/git/src/export.rs`, `INLINE_GONE`). The vault's backfill (`workers/vault/src/lib.rs`, `pass_until`, its `Got::Status(410)` arm) treats every 410 as an archived and dropped range, though the GC probes already tell `INLINE_GONE` apart. The fix goes in one of two places:
- in the vault: read up to the gone entry and take that entry as a `STRIPPED_ROW`;
- in the endpoint: serve such an entry stripped in a backfill read, rather than 410.

Which fix is smaller is a design decision.

The pack copies after 03:49 are a second question [inference]. Each pass spends most of its 20 s on up to 20 backfill pages before it reaches the copy turns, and wall times sat at 23 s to 36 s. The passes still stored snapshots in that time, so copies were not fully starved. Why no pack started, and no copy suspended, is not in the logs: the pass line does not say how many copies the turn loop tried or why it stopped.

## Teardown and read-back

The row script's EXIT trap tore the row down from 04:01 to 04:05:
- the vault cron cleared and the vault snapshot taken;
- site off, and the edge reverted;
- the vault Worker deleted;
- the export bucket emptied and deleted;
- the sweep.

The orb service then restarted the script at 04:05:29, which built the image again, created the export bucket again and started site 1 again. The service was stopped at 04:06, and its trap ran site off again. `exportoff` and `sweep` were then run by hand at 04:08 (`siteoff-2.log`, `exportoff-2.log`, `sweep-2.log`). `bf87v.sh` now refuses to start when `row.log` already records a finished teardown.

The read-back at 04:09 (`readback.log`):

- Install scripts are `graft-m2b-edge`, `-ops`, `-site-a`, `-b`, `-c` and `-tools-edge`, as before the row.
- Install buckets are the three site pack buckets only, so `graft-m2b-export` is gone. Queues are the three `prsync` queues.
- The edge is at `ce30b589`, the version from before the row, with 47 bindings, `SLO_STREAM` back and no `EXPORT`.
- Sites a `cfb66076`, b `5568e286` and c `4a8dd96b` carry `GRAFTYARD_AUDIT` and `SHARD_INSTANCE` only, with no `EXPORT`. These are new versions with the variables from before the row.
- No shard container and no orb service is running.
- The vault account has no script. It holds `graft-m2b-vault` (BF-87's, locked to 2027-01-12) and `graft-m2b-vault2`. vault2 holds 348 objects and 0.74 GB under 5 lock rules of 35 days, so it is locked until about 2027-01-13. Delete it then with `r2.py graft-m2b-vault2 lock-clear`, `empty`, then `bucket-delete`.
- The repository `m2b/bf87b` (`repo:65561`) stays on graft-m2b, as `m2b/bf87` did.
