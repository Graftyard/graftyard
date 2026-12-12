# BF-87's vault: why a pass's copy budget can't carry vault12's burst ($0 analysis)

**Answer: no scheduler rule inside a 20 s pass meets the try rule against vault12's shape, so a fourth row on the current design isn't worth running.** A pass's copies get the 20 s budget minus a feed step that costs about 3.3 s per 8.4 MB feed object. On vault12 that left a median of 10.7 s, and the 7.5 s floor in 22 of 61 passes. Each copy then takes 1.5 to 5 s of Worker round trips. That is about 22 copy starts a pass after the burst, against 74 owed turns. The fairness model never charged copies any time, which is why it passed. With copy round trips at vault12's measured 1.5 s, the current code fails 840 of 10,000 seeds and the named burst case. The table is below. What does pass is a copy window of about 30 s a pass, which a 20 s pass budget can't give. It needs either a larger budget, which runs into the cron's 30 s default CPU limit by way of the feed, or copies split from the feed into an invocation of their own. That is a design change for Ben.

The lead asked for this before any further hosted vault row: vault10, 11 and 12 all failed the try rule. vault12's limit was the pass budget, not the snapshot slots (`tests/m7/results/bf87-vault-12.md`). This note answers the lead's five questions in order. Every figure comes from vault12's own raw files (`tests/m7/raw/vault12/`) or from native runs. Nothing here touched an account.

## 1. The feed step costs about 3.3 s per object, every pass

The feed step isn't the 12 minutes of failed writes catching up. It costs the same before the burst as after it.

- **Every feed object is about 8.4 MB.** All 239 feed objects the vault wrote from 15:00 to 16:34Z were 8.39 to 8.50 MB, `OBJECT_BYTES_MAX` (8 MiB) of entries plus the header: 2 to 3 objects a minute (`vault-final.json`'s listing). vault10 and vault11 were the same: 305 and 303 of their objects were over 8 MB. The row's own 72 MiB pushes (`big.jsonl`) and the install's backfill move inline entries through the feed, so the feed runs at its size cap.
- **On the Worker that costs about 3.3 s an object.** Over 55 working passes with no slow edge page, the feed step took a median of 3.3 s per object (p90 4.2 s). The edge's own wall time for a batches page was a median of 1.1 s (308 pages, the edge's Workers Logs, `/export/batches`). The rest is the vault's create-only put of each object and its state write.
- **Natively it costs 0.2 s.** On vault12's own feed object (8,414,348 bytes, 691 rows over 18 chains) and its 12.7 MB state at 16:33:56Z, a release build took 56 ms to check the frames' SHA-256, 60 ms to decode, 25 ms to absorb, 95 ms to decode the state and 70 ms to encode it. So the 3.3 s is I/O, not CPU: each invocation's CPU was 5 to 8 s for 25 to 40 s of wall time.
- **A pass reads every object since the last one: 3 objects in a minute, about 10 s.** The feed step's median was 9.3 s over the whole row. With the lease, state read and fill steps it left the copies a median of 10.7 s of the 20 s budget. 22 of 61 working passes ran at the 7.5 s floor (`copy_budget_ms`).
- **After the outage it was the same rate, longer.** The 16:17:23Z pass read the 20 objects written during the 12 minutes of R2 errors in 39.6 s, 2.0 s an object. The next three read 10, 6 and 8 objects. Two of those had one edge page take 27 s and 62 s (16:20:44 and 16:23:24Z), as did three before the burst (15:20:57, 15:25:21 and 15:33:52Z, 36 to 64 s).
- **The five slow pages are the edge in Asia reading an 8.4 MB object from an `enam` export bucket.** Each was one batches page holding one object, served with 137 to 206 ms of CPU, so the time was spent waiting on R2. Every one ran in an Asian colo: three in SIN, one in NRT, one in HKG (the edge's Workers Logs, `cf.colo`). Asian colos served 40 of the row's 308 batches pages. Every page over 20 s was among them, and none of the 268 pages in IAD, LAX, LIS or MXP took over 6.2 s. The export bucket is created with `locationHint: enam` (`tests/m7/wp15/bf87row.sh`). The vault's cron ran in whatever colo picked it up, and the edge ran where the vault's request entered, so a cross-Pacific `get` of an 8 MB object sometimes took a minute [inference: from where they ran and their CPU; no R2-side timing was logged]. The same colos' other pages took 0.5 to 8.7 s, so it is a tail, not every read. This is the vault's request path, not git's, and it adds to the feed step, not to the budget's split.

## 2. The 2.43 GB copy cost the burst nothing

`repo:65536`'s resumed copy ran in all 13 working passes after the outage and moved 296 to 759 MiB (`edge-reads.jsonl`, its reads' `from`). But it never kept a small snapshot from starting. Over those 13 passes, `skips=` counts 0 passed over for a slot rule, 14 for the flight and 712 never reached before the budget ran out. So making a resumed large copy give way to small ones in a floor pass changes nothing for vault12.

Modelled anyway (`FX_YIELD`: in a floor pass, a resumed copy of more than one part doesn't start while a small snapshot waits), it makes things worse. With copy round trips at 1.5 s it fails 1,352 of 10,000 seeds, where the current code fails 840. Most of its failures are the large copy itself, which doesn't move for 6 passes. In the named burst case 460 copies are left after 30 passes, where the current code fails at 11 passes untried. Moving the large copy to the end of a floor pass's queue (`FX_LAST`) fails the same way: 130 of the first 1,000 seeds. The model is right not to give way.

## 3. The model now charges copies their round trips, and the current code fails

The fairness model (`fairness_seed`) already ran half of a burst seed's passes at the floor, after a 25 s feed. What it left out is that copies take time. A pack copy opened, read and put in no model time, and a snapshot copy listed and read in none, so a 7.5 s floor fit 40 copies. On the Worker a small pack copy takes about 1.5 s from read to read (median over 1,189 consecutive reads of one network in a pass) and a small snapshot copy 2.2 s (p90 5.5 s, 173 copies), with 6 in flight.

`Vault::io_tick` now charges each copy's open, its create-only put and a snapshot's listing that much model time. `fairness_seed` takes it from `VAULT_IO_TICK`, and a normal pass's feed step from `VAULT_FEED_MS`. Both default to 0, which leaves the committed test as it was.

Seeds 0 to 9,999 of `the_copy_scheduler_tries_every_owed_turn_within_10_passes`. Main is the current code (`vault-snapshot-bursts`), and "before" is main before it (`8b93d0dd`). `VAULT_FEED_MS=10000` puts vault12's median feed step on every pass the draw doesn't already put at the floor. The scratch knobs `FX_*` change the pass in the test build only and are not committed:

| Model | Code | Seeds failing | What fails |
| --- | --- | --- | --- |
| No copy time (as committed) | main | 0 | |
| No copy time | before | 9 | networks |
| Copy round trips 1.5 s | main | **840** | snapshot chains, all 840 |
| Copy round trips 1.5 s | before | 155 | networks, all 155 |
| Copy round trips 1.5 s, feed step 10 s | main | **1,811** | snapshot chains |
| Copy round trips 1.5 s, feed step 10 s | before | 1,240 | networks 1,221, chains 19 |
| 1.5 s, a large copy gives way in a floor pass (`FX_YIELD`) | main | 1,352 | the large copy stalls 6 passes: 1,222; chains 130 |
| 1.5 s, a 20 s copy floor (`FX_FLOOR=20000`) | main | 27 | chains |
| 1.5 s, a 30 s copy floor | main | **0** | |
| 1.5 s, feed step 10 s, a 30 s copy floor | main | **0** | |
| 1.5 s, a 40 s pass budget (`FX_BUDGET=40000`) | main | 8 | chains |

The named burst case (`a_burst_of_owed_snapshot_chains_and_networks_goes_round_within_10_passes`) with copy round trips at 1.5 s fails on main at 11 passes untried (`repo:900629`, pass 19). With the large copy giving way, it leaves 460 copies after 30 passes. With a 40 s budget it leaves 138. With a 30 s copy floor it passes.

So the model was missing copy time. Once copies cost their round trips, main fails the burst shape, and what it fails on changes: `vault-snapshot-bursts` traded network failures for snapshot-chain failures. Only a copy window of about 30 s a pass closes it.

Calibration. In vault12's working passes the copies took 9.7 s and tried a median of 38. That is 1.75 s per tried copy at 6 in flight, so `VAULT_IO_TICK=1500` with the model's 1 s per uploaded part is close to the Worker [inference]. At 750 ms the current code fails 5 of the first 1,000 seeds; at 1,500 ms, 840 of 10,000.

## 4. Harness fixes, so the next row can be judged

On branch `m7-vault-budget` (`tests/m7/wp15/bf87v.sh`, `tests/m7/wp15/bf87sample.py`):

- **`TO_HARD` turns `EARLY_STOP` off.** The vault6 early stop ("$1.50 spent before the row repository's backfill started") now applies only without `TO_HARD`.
- **The sampler is part of the row.** `bf87sample.py` reads `state/vault` every 120 s from the vault's start and writes `samples.jsonl` in trygap.py's format (`owed_turns`, `snaps`). `bf87v.sh` starts it after `row vault`. It stops the row before the push phase if no sample arrives in 120 s, and stops it later if none arrives for 10 minutes. The teardown kills it. A 25 s run against `graft-m2b-vault12` wrote 4 samples.
- **trygap.py's other two inputs are in the raw directory at teardown.** The teardown writes `vlog-events.jsonl` (the vault's events, scrubbed) and `edge-reads.jsonl` (`bf87reads.py`, the edge's copy reads refetched over the whole row), so `trygap.py edge-reads.jsonl vlog-events.jsonl samples.jsonl <first pass ms>` runs on the raw files alone. On vault12's window `bf87reads.py` returns the same 3,251 reads as the fetch used for its results.
- **R2 provider errors get their own log.** Every fifth watch, each failed pass line naming an R2 error code (`(100xx)`) goes once to `r2-errors.log`, and `row.log` gets the running count. On vault12's events this picks out 14 lines: 10001 once, and 10043 13 times. The try rule still counts working passes only.

## 5. Another row isn't worth it without a design change

The arithmetic, from vault12:

- **Copies per pass.** Before the burst, a working pass tried a median of 40 copies. After the outage it tried 18 (mean 21.5), with 2.3 snapshot copies stored per pass. A lap of the burst's 30 chains therefore takes about 13 passes, the 10 to 12 the row measured before its early stop.
- **The window.** At 1.75 s a copy and 6 in flight, a 20 s pass minus a 9.3 s feed step (3 objects) and about 2 s of state leaves 8.7 s, about 30 copies. The floor gives 26. 74 owed turns, with copies of 1.5 to 5 s each, don't go round in 10 passes at that rate. In the model, the window that passes is 30 s: `FX_FLOOR=30000` fails 0 of 10,000, and 0 with a 10 s feed step on every pass as well.
- **More budget in the same invocation runs into CPU.** A pass's CPU on vault12 reached 15.4 s (16:17:23Z) inside 77.5 s of wall time. The cron's CPU limit is 30 s (`research/cloudflare.md`, Duration and CPU). A 40 s budget nearly passes the model (`FX_BUDGET=40000`: 8 of 10,000, and the named case still leaves 138 copies). Because the feed step is charged to the same budget, it still eats into the copies' time, and two such passes leave no margin in one invocation. `decisions/DECISIONS.md`, "`vault-snapshot-bursts`", CPU, fits about 297 ms per feed object and 54 ms per copy finished, so 20 feed objects and 80 copies come to about 10 s before the state's share. Raising `limits.cpu_ms` is the flip line that entry and the F242 decision already name.

So the choice for Ben is one of these:

1. **Split the feed from the copies.** The cron's invocation runs the feed and the fills. The copies run in an invocation of their own (a second cron, or a queue consumer the first sends to), so the feed step never spends the copies' time. That invocation needs about 30 s of copy time, not 20 s: a 20 s copy window still fails 27 of 10,000 seeds. Its CPU stays low, because copies wait on I/O; at the fit's 54 ms a copy, 80 copies are about 4.3 s [inference]. This is a new trigger on the vault Worker, so it needs its failure-mode rows. The vault is in the customer's own account, so it also needs a row in "Deployment modes".
2. **Keep one invocation and raise the vault's CPU limit** (`limits.cpu_ms`, up to 5 minutes on a paid plan, the flip line of F242's decision), with `PASS_BUDGET_MS` at 40 s. It is smaller, but it stays one failure domain whose feed step still grows with the feed. It also needs a vault-account plan that allows the limit.
3. **Accept the try rule at the burst's shape as a gap.** In vault12, 7 of the burst's 30 chains went 10 or more passes, so the burst met the rule for 77% of its chains. That is under `FRAME.md`'s 90%, so the 90% rule doesn't cover it, and it would need its own operator decision.

My recommendation is 1. The feed's size is set by the install, not the vault, and only a split keeps a long feed step from ever starving the copies again. Whichever Ben takes, the next row runs only after its 10k and named cases pass with `VAULT_IO_TICK=1500 VAULT_FEED_MS=10000` as the default model.

## Appendix: sizing option 1, copies in an invocation of their own

This sizing was done at $0 before Ben chose option (a) (`FRAME.md`, "Operator decision, 2026-12-11"). What was built is in `decisions/DECISIONS.md`, "`vault-copy-cron`", and its row plan in `tests/m7/results/bf87-vault-13-plan.md`. The built split keeps this shape, with two changes: the copy invocation's budget is a fixed 30 s, and `state/copy` keeps both the copies it finished (`done`) and the ones it gave up on (`missed`) until the feed invocation trims them.

**The trigger is a second cron on the same vault Worker.** One Worker can carry several Cron Triggers. Each one fires the same `scheduled()` handler, and `controller.cron` says which one fired [doc: https://developers.cloudflare.com/workers/runtime-apis/handlers/scheduled/, "Handle multiple cron triggers"]. Each firing is its own invocation with its own CPU limit [doc: `research/cloudflare.md`, Duration and CPU]. So the vault keeps `* * * * *` for the feed, fills, GC and strip, and gets a second expression for the copies. `*/1 * * * *` should work: it fires every minute too, and `controller.cron` matches the configured string character for character, so the handler can tell the two apart [inference: that Cloudflare accepts two expressions for the same minute is unchecked; an offset such as `30 seconds` is not expressible in cron, so if it refuses, the copies take a different minute pattern].

A queue consumer was the other candidate, and it loses. It adds a queue to the vault account, which is a store and so a new failure domain with its own eight rows. Its messages are at-least-once. And the copies need no message, because everything they need is already in the vault's state. The second cron adds no product, account or binding.

**The state splits into two objects, each with one writer.** The two invocations can't share one lease on `state/vault` and still run at the same time, because the lease would serialize them back into one. So the state splits by writer:

- `state/vault` stays the feed invocation's: cursors, fills, GC clocks, strip and windows. It still adds owed copies, as it does now (`take_object`, `absorb`, the backfill's 410 arm, `fork`).
- `state/copy` is new, unlocked, and belongs to the copy invocation. It holds `copying` (resumed uploads), `copy_turn`, `snap_turn`, `skipped`, and the set of copies finished since the feed invocation last read it. It has its own lease, in the same shape as `vault-lease`.

The hand-off between them works like this:

- `copies` stays in `state/vault`, owned by the feed invocation. On vault12 it was 99% of the 12.7 MB state.
- The copy invocation reads `state/vault` without a lease. A read of a whole object is never torn. It works from that snapshot and writes the copies it finished to `state/copy`.
- The feed invocation's next pass reads that finished set from `state/copy`, removes those copies from `copies`, and writes the trimmed set.

A copy made twice before the feed side trims it does no harm: copies are create-only and checked by HEAD (`taken`). Moving a network's copies at a `fork` stays on the feed side. At worst, a copy invocation working from an older snapshot copies a pack under its old network key, and the next read corrects it [inference: to be checked against `vault-worker`'s fork rule before building]. F350's hex checksums, which shrink `copies`, become more worth doing, because the copy invocation now decodes the 12.7 MB state every minute as well.

**Other code changes.**

- `PASS_BUDGET_MS` splits. The feed invocation keeps 20 s for the feed and fills. The copy invocation gets about 30 s of copy time, the line the model passes (`FX_FLOOR=30000`: 0 of 10,000 seeds). `COPY_FLOOR_MS` and `COPY_SHARE_MS` go, because nothing shares the copies' time any more.
- The copy invocation's CPU is about 4.5 s for 80 copies: the state's decode and encode (about 0.2 s natively, 0.3 s as wasm) plus about 54 ms per finished copy [inference: `vault-snapshot-bursts`' CPU fit].
- `VaultStatus` gains the copy invocation's own `at` and error, so `graft-ops` pages when either cron stops (`crates/release/src/status.rs`). `VAULT_STALE_MS` applies to each.
- `graftyard vault init` and `vault upgrade` set two schedules (`cli/src/vault.rs`, `PULL_CRON`, and its test).
- `tests/vaultbed/run.sh` drives `/_cron` and gains the second cron. `tests/m7/wp15/bf87vlog.py` and `trygap.py` tell the two invocations' lines apart by a field in the pass line.

**What stays the same.** `restore plan` reads only `networks` from `state/vault` (`cli/src/restore.rs`), so restore is unchanged. `lifeboat export` writes a `state/vault` with no copies owed (`cli/src/lifeboat.rs`), also unchanged. The lifeboat's own pass (`workers/lifeboat`) is a separate code path and isn't touched.

**Design sections and decisions it touches.**

- `design/DESIGN.md`, "Install operations", the **Vault** paragraph: the 20 s budget, the copy share, the lease sentence and the cron.
- `design/DESIGN.md`, "Failure modes", the nine `vault` rows. Three change: `instance` (two invocations, either of which can stop alone, and either stopping pages), `bad-config` (a vault missing one of its two crons) and `noisy-tenant` (the copies' rotation gets its own budget). The `data-center`, `region`, `provider-wide`, `control-plane` and `bad-deploy` rows don't change in substance: the Worker, bucket and account are the same.
- `design/DESIGN.md`, "Deployment modes": no new row. The vault row already requires a vault account in every mode, and the split adds no account, store, binding or product. The second cron isn't a new failure domain, so the existing `vault` rows meet `AGENTS.md`'s rule.
- `decisions/DECISIONS.md`: a new entry, `vault-copy-cron` or similar, that amends `vault-lease`, `vault-copy-share`, `vault-copy-floor` and `vault-snapshot-bursts`, with its own flip line.
- `decisions/OPEN-QUESTIONS.md`: the open BF-87 rows the split answers, and F350 if it is taken with it.

**Checks it needs before any hosted row.**

- The fairness model run as two invocations, with `VAULT_IO_TICK=1500 VAULT_FEED_MS=10000` as the default, failing 0 of 10,000 seeds.
- The named burst and first-lap cases.
- A new case where the feed invocation trims copies the copy invocation finished, with a feed round and a fork landing in between.
- The `vault-lease` cases for `state/copy`, and plants for the hand-off.
- `tests/vaultbed/run.sh` with both crons.
- Clippy, and the edgeboot rule if `crates/git/src/export.rs` changes, which it shouldn't.

**Estimate: about 3 to 4 agent-days to a merged branch with every native check green, then one hosted row.**

- About 1 day for the state split and the hand-off.
- About 1 day for the second cron, the status, the CLI and vaultbed.
- About 1 day for the model run as two invocations, with the 10k and the named cases.
- Up to 1 day for the design, decision and plant work, and review rounds.

The hand-off adds a second writer beside the lease, which is the risky part of the vault, so I would rather over-test it than shorten the estimate. The hosted confirmation row has vault12's shape and should cost the same, $1.50 to $2.00, and runs only after the lead's GO.
