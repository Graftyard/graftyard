# M7-WP15: BF-87's vault side, confirmation row for `vault-snapshot-bursts` on graft-m2b (vault12)

vault12 was the confirmation row for `vault-snapshot-bursts`, run under the lead's GO (T-01a17bda) from `dddf28e6` (merged as main `c81894af`). The restart began at 14:20:58Z with the new row repository `m2b/bf87j` (`repo:65569`) and the new vault bucket `graft-m2b-vault12`. The vault's first pass ran at 15:05:06Z. The burst forced 60 snapshots on 30 chains from 15:59:31 to 16:00:27Z, every one answered 200. The first start, which ended in its push phase, is recorded in `tests/m7/raw/vault12-abort/ABORT.md`.

**Result: the try rule fails, so the confirmation row failed, and BF-87 doesn't close on vault12.** Seven of the burst's chains were still owed at the last state read before teardown (16:33:56Z) and had gone 10 to 12 working passes untried. `repo:65545`, `65546`, `65554`, `65561`, `65562` and `131392` reached 12, and `repo:131393` reached 11, from 16:19:13Z to 16:33:42Z. These are lower bounds, because the row ended there. Clause 1 passes: 94 invocations, every one `ok`.

- **The row ended 46 minutes early.** At 16:34:03Z, `bf87v.sh`'s vault6 early stop fired: "$1.54 spent before repo:65569's backfill started". That rule (`EARLY_STOP`, default $1.50) still applied, and neither the plan nor the command turned it off. So the row ran 34 minutes past the burst, not the 70 the plan meant.
- **The vault's R2 writes failed for 12 minutes, starting the minute the burst landed.** Thirteen passes from 16:00:30 to 16:12:09Z failed on R2 `put` (error 10043, "Please look at https://www.cloudflarestatus.com"). The next working pass, at 16:17:23Z, read 20 feed objects. That gave the row's max CPU, 15.4 s.
- **After that the passes ran at the copy floor.** Each of the 13 working passes from 16:17:23Z stopped on `budget`. Most had the 7.5 s floor after a feed step of 7 to 102 s. Each finished 0 to 7 snapshot copies, and `repo:65536`'s 2.43 GB metadata copy took one of them in every pass. The skip counts were `skips=0..5/0/38..76`. No copy was passed over for a slot rule. Many owed copies were never reached before the budget ran out [measured: the pass lines]. So in this row the limit was the budget, not the slots that `vault-snapshot-bursts` changed [inference].

Cost: **$1.58** for the row (graft-m2b $1.57, vault account $0.01), read at the sweep (`sweep.log`), against the $3.00 stop. By the lead's ruling this counts from 13:09:15Z, so it includes the first start's $0.38. `graft-m2b-vault12` stays under its five 35-day locks.

The row ran as the orb service `vault12b`: `tests/m7/wp15/bf87v.sh` with `RUN=vault12 VAULT=graft-m2b-vault12 NAME=bf87j HARD_MIN=180 STOP=3 TO_HARD=1 BF87_EVERY_MS=1800000 BF87_CRUFT_MS=1800000`, plus `BURST_REPOS` (the plan's 30 chains) and `BURST_MIN=60`. Raw logs are in `tests/m7/raw/vault12/`. They are scrubbed of both accounts, the workers subdomain, home paths and the owner's token.

## Why trygap.py can't judge this row

vault12 ran no `state/vault` sampler; vault11's ran as a separate service. Without the owed sets, `trygap.py` can't tell an owed turn from one that isn't. Run against vault11 with its samples removed, it reports 89 passes for a chain where the true figure is 16. So the verdict here uses the one owed set the row kept: the harness's state read at 16:33:56Z (`state-final-snaps.json`, the snapshot copies owed per chain).

`judge.py` counts, for each burst chain owed at that read, its longest run of working passes from 16:19:13Z to 16:33:42Z with no edge read of the chain between passes (`edge-reads.jsonl`, refetched over the whole window after the row). The span starts at 16:19:13Z because the 16:17:23Z pass first read the feed past the burst, to minute 29950094 (16:14Z). Every pass in the span stopped on `budget`, so none tried every owed turn. A chain owed at 16:33:56Z with no read since 16:19Z was owed and untried at each pass in between, provided it was owed from 16:19Z. That assumption is an inference: the burst's `Archived` entries committed by 16:01Z, and the feed was past them by 16:17:23Z.

    cd tests/m7/raw/vault12
    python3 judge.py

## The clauses

| Clause | Result | Evidence |
| --- | --- | --- |
| Try rule (the verdict) | **fail** | Seven burst chains at 10 or more untried working passes from 16:19:13 to 16:33:42Z, the worst 12 (table below). The full count over the whole window can't be computed without samples (above), so these are lower bounds on a window that ended 46 minutes early |
| 1. Every invocation finishes inside its budget (the verdict) | **pass** | 94 invocations from 15:05:06 to 16:39:36Z, all `ok`, none `exceededCpu` or `exception` (`vlog-events.jsonl`, `vlog-final.json`). CPU median 2.6 s. The max was 15.4 s at 16:17:23Z, the first working pass after the R2 errors. That is inside the 16.9 s native worst case with vault11's largest residual, and over the 10.8 s without it. 16 pass lines failed: 1 at 15:35:15Z (R2 `put` 10001), 13 from 16:00:30 to 16:12:09Z (R2 `put` 10043), and 2 during teardown, the same two vault11 logged. Each of those invocations ended `ok`. 17 passes found another pass's lease, and none was lost |
| Restore plan (information) | **18 chains, none stuck** | Its only repository is `repo:131382`, because the vault's backfill never moved past entry 1 (`vault-state.jsonl`: `backfill {next: 1}` from 15:26Z to the end). It shows nothing about the row repository |
| CPU (information) | max 15.4 s | As in clause 1 |
| The extras stay down (information) | one watch at 4 | `running=4` at watch 26 (15:34:55Z), and 0 at the other 64 watches. The sweep found no shard container running (`sweep.log`) |

## The burst's chains

The table lists every burst chain owed at 16:33:56Z, with its longest untried run in the span and its last edge read before teardown (`judge.json`). The other 14 burst chains weren't owed at that read.

| Chain | Untried passes from 16:19:13Z | Last read before teardown |
| --- | --- | --- |
| `repo:65545` | 12 | 15:49:29Z |
| `repo:65546` | 12 | 15:50:20Z |
| `repo:65554` | 12 | 15:47:19Z |
| `repo:65561` | 12 | 15:39:19Z |
| `repo:65562` | 12 | 15:36:42Z |
| `repo:131392` | 12 | 16:16:52Z |
| `repo:131393` | 11 | 16:18:55Z |
| `repo:131396` | 10 | 16:21:09Z |
| `repo:17432576` | 9 | 16:31:21Z |
| `repo:17432577` | 9 | 16:31:24Z |
| `repo:17629184` | 9 | 16:31:24Z |
| `repo:131406` | 8 | 16:25:19Z |
| `repo:131415` | 8 | 16:25:18Z |
| `repo:17170432` | 8 | 16:30:30Z |
| `repo:16318466` | 6 | 16:27:31Z |
| `repo:16318470` | 6 | 16:28:28Z |

The rotation's reads show one lap of the snapshot chains in order. It went from `repo:131392` at 16:17Z, through the `131xxx`, `327700`, `9043968` to `9043970`, `16318xxx` and `17xxxxxx` chains, to `repo:17694720` at 16:33:42Z. Then it wrapped to `repo:65541` and `65542`. The 655xx burst chains sort just after those, so they were next when the row stopped. One lap of about 30 owed chains took more than 12 passes, at 0 to 7 snapshot copies per pass.

## The day

| Step | At (UTC) | What happened |
| --- | --- | --- |
| First start | 13:09 to 14:00 | Ended in its push phase, $0.38 (`tests/m7/raw/vault12-abort/ABORT.md`) |
| State, image, export bucket, row repository | 14:20 to 14:21 | `m2b/bf87j` created as `repo:65569` |
| Site 1, site 1b, edge, vault, site 2 | 14:21 to 15:01 | Vault deployed at 14:58:44Z |
| Vault's first pass | 15:05:06 | The try rule's window opens |
| Burst | 15:59:31 to 16:00:27 | 30 chains, 60 forces, all 200 (`burst.jsonl`) |
| R2 errors | 16:00:30 to 16:12:09 | 13 passes failed on R2 `put` |
| Burst read | 16:17:23 | First working pass after the errors, 20 feed objects |
| Early stop | 16:34:03 | "$1.54 spent before repo:65569's backfill started" |
| Teardown | 16:34:03 to 16:40:43 | Restore plan inside it, every step exit 0 |

## Teardown and read-back

The early stop handed the teardown to `row-teardown-vault12-1797006843`, which logged `teardown done` at 16:40:43Z. Every step exited 0. The read-back (`readback.log`) shows:

- **Install:** the scripts `graft-m2b-edge`, `-ops`, `-site-a`, `-b`, `-c` and `-tools-edge`, with the edge back at version `ce30b589`. The buckets are the three site pack buckets, and the queues are the three `prsync` queues. Sites a, b and c carry only `GRAFTYARD_AUDIT` and `SHARD_INSTANCE`.
- **Vault account:** no vault script. Buckets `graft-m2b-vault` to `graft-m2b-vault12` remain.
- **Repositories:** `m2b/bf87j` (`repo:65569`) stays on graft-m2b. `repo:65564` to `repo:65568` were left untouched.

## Next

The lead decides whether vault12 is BF-87's verdict, or whether another row runs with `EARLY_STOP` off and a sampler. Two findings should shape that call. First, after the burst the limit was the pass's copy budget at the floor, not the snapshot slots. Second, an R2 error window can open just as a burst lands. Nothing runs before the lead's GO.
