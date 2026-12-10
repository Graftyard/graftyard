# BF-87 vault row 9: a plan that can pass clause 2

**The lead took plan (c) on 2026-12-10: the vault's overlapping passes are fixed at $0 (`decisions/DECISIONS.md`, "`vault-lease`"), then one row of about 4 hours runs on a fresh vault with GC windows that leave packs alive longer than a turn takes. Expected cost: $2.50 to $3.00, stop at $4.00.** Its GO comes from the lead once the fix is merged. Keeping one vault running across rows (option a) costs more and does not fix the cause. A row repository with fewer promotions (option b) is part of this plan, but it does not help alone.

Vault8 failed clause 2 for two reasons (`tests/m7/results/bf87-vault-8.md`). Overlapping passes lost their state writes, so 163 of 267 passes copied for nothing. And under the test windows the row repository's packs were deleted before their turn came. This plan fixes the first in code and the second in the row's windows. It then sets clause 2's pass line so the row can be judged in hours.

## The vault's passes must not overlap

From the 11h hour on, the vault's invocations ran 64 to 94 s (median wall time) against a cron that fires every minute, so almost every invocation overlapped the next. The two then race on `state/vault`'s etag, and the loser's final write fails (`lost`). Its copies are in the bucket, but its state drops them, so the next pass redoes them. A product vault with a large backlog meets the same race, so this is a product bug, not a test artifact.

The fix, built at $0 on the lead's ruling (`decisions/DECISIONS.md`, "`vault-lease`"):

1. **A lease in `state/vault`.** An invocation's first pass takes it on the state's etag before any other work; a pass that finds another invocation's live lease ends at once and writes nothing (`leased`). The last pass frees it; a lease past `LEASE_MS` (240 s from its invocation's start, 1.8 times vault8's longest invocation of 133 s) is taken over.
2. **Wall time bounded under the cron's period.** An invocation starts a pass only if one as long as its longest so far ends by 55 s. Each pass line logs its time by step (`step_ms=`), so row 9 shows where vault8's 94 s went.
3. **Hex checksums: held** on the lead's ruling, as `decisions/OPEN-QUESTIONS.md`, F350: 24% of the state, a format change with a dual decoder, and not needed to stop the loss.

`workers/vault/tests/vault.rs`, `an_overlapped_pass_writes_nothing_and_the_first_pass_keeps_its_copies`, fails on main as vault8 did and passes with the lease.

## The windows must let a turn reach a pack before GC deletes it

Under vault8's windows (`every_ms` 120,000, cruft keep 600,000), each GC run on `repo:65563` wrote a 680 MB live pack every 13 minutes, and the next run made it cruft. The network's turn came every few minutes, but its queue started with 82 packs GC had already deleted, each a 404, so no live pack was reached in time. On a product install GC runs every 24 hours, so this is the bed's doing.

For row 9:

- **A fresh row repository, created in the row.** A new network has no owed packs from earlier rows, so its turn reaches its own packs first. `m2b/bf87d` carries 82 dead packs from earlier rows.
- **`every_ms` 1,800,000 (30 minutes), cruft keep 1,800,000.** A pack then lives at least an hour after the run that made it cruft. With overlaps fixed, a pass tries about 22 copies (vault8's kept passes: median 22.5), so its 45 turns take about 2 passes, and a network's next copy comes within a few minutes. `ref_log` keep and the consumed keep stay at 600,000 and 300,000, so the doomed entries still come due within the row.
- **The row repository's history stays small.** Pushes of at most 72 MiB, as `big.jsonl`, so each GC live pack is under 100 MB.

## Clause 2's line for this row

"The backlog drains turn by turn" needs a measurable line in hours, since the install's own backlog (about 90,000 copies) takes days at any rate the vault can reach. The lead approved this line on 2026-12-10, and it is in `tests/m7/results/bf87-vault-rerun-plan.md`, clause 2, beside vault8's:

- **The row repository's network drains.** Its owed copies reach 0 at least once after the last GC run of the row, and no copy of it is missed except one the install answered 404 for, whose deletion the edge's logs confirm.
- **Every turn moves.** In the row's last 2 hours, every network with an owed copy gets at least one copy tried each 10 passes.
- **Kept passes.** No pass logs `lost` (with the lease, an overlapped invocation ends at once).

## Options weighed

| Option | Fixes overlaps | Fixes dead packs first in the turn | Time to judge clause 2 | Cost |
| --- | --- | --- | --- | --- |
| (a) One vault kept running across rows | No | No: the dead packs stay owed until probed | Days: about 90,000 owed at under 1,700 an hour | About $0.62 an hour on graft-m2b plus the vault account, so $15 a day, past the $10 row stop |
| (b) A row repository whose GC windows make few promotions | No | Yes, for a new repository | Hours, but lost passes still redo copies | $2.50 to $3.00 |
| **(c) The overlap fix at $0, then (b) on a fresh vault** | **Yes** | **Yes** | **About 4 hours** | **$2.50 to $3.00; stop $4.00** |
| (d) A row-scoped vault: a test-faults filter that copies only the row's networks | No | Yes | About 2 hours | $1.50 to $2.00, but a filter a product vault never has, so it proves less |

Costs come from vault8: $2.93 over 4.75 hours, of which the vault account was $0.08, so about $0.62 an hour almost all on graft-m2b's sites, edge and shards.

## Order

1. Done at $0: the lease and the wall-time bound in `workers/vault/`, with the tests above, vaultbed, native tests and clippy, on a branch for the lead to merge.
2. The lead's GO for row 9: `vault9`, a fresh vault bucket `graft-m2b-vault9` and a fresh row repository, the windows above, `HARD_MIN` 300, stop $4.00. The row runs from main with the fix and the teardown hand-off (`tests/m7/wp15/teardown.sh`).
3. The row ends when clause 2's line is met and the restore plan holds the row repository with none stuck, or at the stop.
