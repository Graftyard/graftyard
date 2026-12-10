# BF-87 vault row 9: a plan that can pass clause 2

**Recommendation: fix the vault's overlapping passes first, at $0, then run one row of about 4 hours on a fresh vault with GC windows that leave packs alive longer than a turn takes. Expected cost: $2.50 to $3.00, stop at $4.00.** Keeping one vault running across rows (option a) costs more and does not fix the cause. A row repository with fewer promotions (option b) is part of this plan, but it does not help alone.

Vault8 failed clause 2 for two reasons (`tests/m7/results/bf87-vault-8.md`). Overlapping passes lost their state writes, so 163 of 267 passes copied for nothing. And under the test windows the row repository's packs were deleted before their turn came. This plan fixes the first in code and the second in the row's windows. It then sets clause 2's pass line so the row can be judged in hours.

## The vault's passes must not overlap

From the 11h hour on, the vault's invocations ran 64 to 94 s (median wall time) against a cron that fires every minute, so almost every invocation overlapped the next. The two then race on `state/vault`'s etag, and the loser's final write fails (`lost`). Its copies are in the bucket, but its state drops them, so the next pass redoes them. A product vault with a large backlog meets the same race, so this is a product bug, not a test artifact.

Proposed fix, $0, under `workers/vault/` (needs vaultbed, plus native tests and clippy):

1. **A lease in `state/vault`.** A pass that finds the state leased to another invocation, with the lease not expired, ends at once and writes nothing. The lease is the invocation's start time plus `POLL_FOR_MS` plus a margin. It is taken with the same compare-and-swap as the state write. That turns overlaps into no-ops instead of races.
2. **Wall time bounded under the cron's period.** An invocation starts no pass once a pass could not end before about 55 s. Today the loop polls until `POLL_FOR_MS` (45 s) and a pass then runs on past it; vault8's invocations ran a median 94 s in the last hour. Where those seconds go (the copies' 20 s budget, the state's encode, the feed writes) is not measured, so the fix logs each pass's wall time by step first [inference].
3. **A smaller state.** Each owed pack's checksum is held as 32 JSON integers, about 110 of the 200 bytes an owed copy takes in the 18 MB state; as hex it takes 66, so the state shrinks by about a quarter [inference: from the state's layout]. This is a format change for `state/vault`, so the decoder must still read the old form.

A test drives two passes through the same state at once, the second starting mid-pass, and fails unless the copies of both are recorded and none is redone. Today it would fail.

I need the lead's ruling on 1 and 2, which change the vault's behaviour (they would go in `decisions/DECISIONS.md` as a new entry). 3 is optional for this row.

## The windows must let a turn reach a pack before GC deletes it

Under vault8's windows (`every_ms` 120,000, cruft keep 600,000), each GC run on `repo:65563` wrote a 680 MB live pack every 13 minutes, and the next run made it cruft. The network's turn came every few minutes, but its queue started with 82 packs GC had already deleted, each a 404, so no live pack was reached in time. On a product install GC runs every 24 hours, so this is the bed's doing.

For row 9:

- **A fresh row repository, created in the row.** A new network has no owed packs from earlier rows, so its turn reaches its own packs first. `m2b/bf87d` carries 82 dead packs from earlier rows.
- **`every_ms` 1,800,000 (30 minutes), cruft keep 1,800,000.** A pack then lives at least an hour after the run that made it cruft. With overlaps fixed, a pass tries about 22 copies (vault8's kept passes: median 22.5), so its 45 turns take about 2 passes, and a network's next copy comes within a few minutes. `ref_log` keep and the consumed keep stay at 600,000 and 300,000, so the doomed entries still come due within the row.
- **The row repository's history stays small.** Pushes of at most 72 MiB, as `big.jsonl`, so each GC live pack is under 100 MB.

## Clause 2's line for this row

"The backlog drains turn by turn" needs a measurable line in hours, since the install's own backlog (about 90,000 copies) takes days at any rate the vault can reach. Proposed line, for the lead to approve:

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

1. At $0: build the lease and the wall-time bound in `workers/vault/`, with the test above, then vaultbed, native tests and clippy. Push to a branch for the lead to merge.
2. The lead's GO for row 9: `vault9`, a fresh vault bucket `graft-m2b-vault9` and a fresh row repository, the windows above, `HARD_MIN` 300, stop $4.00. The row runs from main with the fix and the teardown hand-off (`tests/m7/wp15/teardown.sh`).
3. The row ends when clause 2's line is met and the restore plan holds the row repository with none stuck, or at the stop.
