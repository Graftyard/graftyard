# M7-WP15: BF-87's vault side, confirmation row for `vault-copy-cron` on graft-m2b (vault13)

**Result: the try rule passes, and so does clause 1.** By the full count over every working copy pass in the whole window (04:29:12 to 06:43:20Z, 134 copy passes), no owed turn went more than **2** working passes untried. The limit is 10. The worst were `chain:repo:9043970` and `net:9043970`, both burst chains. A stricter recount gives 3 at worst; it never resets a gap at a pass that tried every owed turn. Every one of the 278 invocations of both crons ended `ok`. vault10, 11 and 12 failed this clause on the single-invocation design. vault12's burst chains went 10 to 12 passes untried, and here the same 30-chain burst never went past 2.

vault13 was the confirmation row for `vault-copy-cron` (`decisions/DECISIONS.md`), run under the lead's GO (T-01a17bda) from main `c25067cd`. That is `4e258e76` with the sampler-guard fix, and the row's binaries were built from `4e258e76`. The plan is `tests/m7/results/bf87-vault-13-plan.md`. Its step 0, the cron probe, answered F359 yes (`decisions/OPEN-QUESTIONS.md`). The row ran as the orb service `vault13b`: `tests/m7/wp15/bf87v.sh` with `RUN=vault13 VAULT=graft-m2b-vault13 NAME=bf87l HARD_MIN=180 STOP=3 TO_HARD=1 FIRST_PASS_MIN=20 BF87_EVERY_MS=1800000 BF87_CRUFT_MS=1800000`, plus vault12's 30 `BURST_REPOS` and `BURST_MIN=60`. It ran to its hard stop at 06:43:31Z. Raw logs are in `tests/m7/raw/vault13/`, scrubbed of both accounts, the workers subdomain, home paths and the owner's token.

Cost: **$1.44** for the row (graft-m2b $1.41, vault account $0.03), read at teardown, against the $3.00 stop. With the first start's $0.37, the two starts cost $1.81.

## The first start was a harness stop, not a result

The first start (02:18 to 03:06Z, `tests/m7/raw/vault13-first/`, `m2b/bf87k` = `repo:65570`) ended at 03:03:30Z on "the state sampler wrote no sample in 120 s". It judged nothing. `vault init` had set both crons at 03:01:30Z. The guard (`43bdcf77`) expected a `state/vault` within 120 s, but a new vault's crons take minutes to start firing, and no vault invocation ran before the teardown (`vlog-final.json`: 0 events). The fix (`c25067cd`, `tests/m7/wp15/sampleguard.sh`) waits up to 20 minutes for the first pass, and keeps the 600 s stale rule after it. `tests/m7/wp15/sampleguard-test.sh` checks both cases against the old guard at $0. In this row the first pass came 6 minutes after `vault init` (04:22:58 to 04:29:12Z). The first start's teardown ran in full, and it cost $0.37 (graft-m2b, read at 03:42Z).

## The clauses

| Clause | Result | Evidence |
| --- | --- | --- |
| Try rule (the verdict) | **pass, worst 2** | `trygap.py` over `edge-reads.jsonl` (7,223 copy reads), `vlog-events.jsonl` and `samples.jsonl` (66 samples, the first at 04:31:00Z), from the vault's first pass to the last copy pass before teardown, no re-windowing: 134 working copy passes, 38 of them full, 187 turns, none at 8 or more. Run to the last pass before teardown's end (06:47:19Z) the result is the same. A stricter recount, which resets a gap only on a read or when the turn is not owed, gives 3 at worst over 159 turns (19 at 1, 114 at 2, 26 at 3) |
| 1. Every invocation finishes inside its budget (the verdict) | **pass** | 278 invocations from 04:29:12 to 06:47:19Z, 139 of each cron, every one `ok`, none `exceededCpu` or `exception` (`vlog-final.json`) |
| Restore plan (information) | **4,030 chains, one stuck: `repo:65570`** | `repo:65570` is the first start's row repository. Its entry 24 lost its inline packs to GC with no snapshot past it, which is F352's shape: the 30-minute test-faults windows ran GC on a repository no step wrote after its row stopped. The row repository `repo:65571` restores to index 108, and its owner row's shard `names:505` to 27. All 30 burst chains are held (`restore-plan-summary.json`) |
| CPU (information) | feed median 2.0 s, max 15.1 s; copy median 11.1 s, max 21.1 s | The copy invocation's CPU is higher than the 4.5 s estimate: 40 copies a pass at 30 s of copy time, against a 30 s CPU default. Its max, 21.1 s at 05:38:21Z, leaves 8.9 s of headroom |
| Status (information) | both statuses written | `state/status` and `state/status-copy` are in the vault at teardown, beside `state/vault` (16 MB) and `state/copy` (the teardown's listing of the bucket). Whether `graft-ops` paged was not read |
| The extras stay down (information) | `running=0` | at all 98 watches |

## What the copy invocation did

- **138 copy passes** stored 4,027 packs and 419 snapshots. 452 copies were missed (404 or 410 from the install), and 20 were already stored. Each pass tried a median of 40 copies on its 30 s budget (`copy_budget_ms` about 29.1 s). 96 passes stopped on `budget` and 42 on `turns`.
- **123 feed passes** read 461 feed objects, backfilled 307,474 entries, and trimmed 4,908 finished copies out of `copies`. The owed set grew from 9,432 to 85,468 as the install's backfill named more packs. The turns stayed bounded: 21 at the first sample, 65 at the most (06:06:35Z), and 36 at the end.
- **16 feed passes and no copy pass met a live lease.** One copy pass failed, at 04:57:57Z, on an R2 `head` internal error (10001). It freed its lease, and the next minute's pass ran.
- **The burst**: at 05:23:27 to 05:24:06Z the row forced 60 snapshots on vault12's 30 chains, every one answered 200 (`burst.jsonl`). The edge then served copy reads of all 30, and 25 of them were seen owed in a sample. `repo:9043970` was read 18 times after the burst, first at 05:27:51Z.

## The day

| Step | At (UTC) | What happened |
| --- | --- | --- |
| First start | 02:18 to 03:06 | Harness stop at 03:03:30, $0.37, teardown clean (`tests/m7/raw/vault13-first/`) |
| Sampler-guard fix | 03:41 | Merged as main `c25067cd` |
| State, image, export bucket, row repository | 03:43 | `m2b/bf87l` created as `repo:65571` |
| Seed and pushes | 03:49 to 03:51 | 3 seeds with a fresh-clone check, three 72 MiB pushes |
| Site 1b, edge, vault | 04:20 to 04:23 | `vault init` at 04:22:58, both crons |
| Vault's first pass | 04:29:12 | The try rule's window opens |
| First sample | 04:31:00 | 9,392 owed over 21 turns |
| Burst | 05:23:27 to 05:24:06 | 30 chains, 60 forces, all 200 |
| Hard stop | 06:43:31 | Teardown handed to `row-teardown-vault13-1797057811` |
| Teardown done | 07:07:24 | Every step exit 0 |

## Teardown and read-back

The teardown logged `teardown done` at 07:07:24Z, and every step exited 0. The restore-plan pull took 15 minutes because the vault held 3.8 GB of state, feed, entries, snapshots and stripped objects. The read-back (`readback.log`, `sweep.log`) shows:

- **Install:** the scripts `graft-m2b-edge`, `-ops`, `-site-a`, `-b`, `-c` and `-tools-edge`, with the edge back at version `ce30b589`. The sites carry `GRAFTYARD_AUDIT` and `SHARD_INSTANCE` only. The export bucket is emptied and deleted. The sweep tore down the row network's shards, and no shard container is running.
- **Vault account:** both crons cleared, and no vault script. `graft-m2b-vault13` stays under its five 35-day locks.
- **Repositories:** `m2b/bf87k` (`repo:65570`) and `m2b/bf87l` (`repo:65571`) stay on graft-m2b. `repo:65564` to `repo:65569` were left untouched.
