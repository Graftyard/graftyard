# BF-87 vault row 13: confirmation row for `vault-copy-cron`

**Plan: a $0 cron probe on the vault account, then one row of 3 hours on graft-m2b from main with `vault-copy-cron` merged. It uses vault12's harness and burst, `TO_HARD`, a fresh vault bucket `graft-m2b-vault13` and a new row repository `m2b/bf87k`. Verdict: the try rule by the full count over the whole window, from the vault's first pass to teardown, counted over the copy invocation's passes, plus clause 1. Expected cost: $1.50 to $2.00. Stop: $3.00.** Both steps wait for the lead's GO after the merge.

vault10, 11 and 12 failed the try rule. The $0 analysis put the limit in the copies' share of one 20 s pass (`tests/m7/results/bf87-vault-budget.md`). `vault-copy-cron` gives the copies an invocation of their own with 30 s of copy time, which fails 0 of 10,000 model seeds at vault12's measured round trips (`decisions/DECISIONS.md`, "`vault-copy-cron`").

## Step 0: the cron probe ($0)

Cloudflare's docs show several crons on one Worker. They don't say whether the schedules API keeps `*/1 * * * *` apart from `* * * * *` or normalizes it (`decisions/OPEN-QUESTIONS.md`, the `vault-copy-cron` cron row). The row is worthless if it does, so the probe runs first, on the vault account:

1. Deploy a throwaway Worker `graft-cronprobe` whose `scheduled` logs `controller.cron`, with observability on.
2. `PUT .../workers/scripts/graft-cronprobe/schedules` with both expressions, then `GET` them back.
3. Read its Workers Logs after 3 minutes. Pass: the `GET` returns both strings unchanged, and each minute logs two invocations, one per string.
4. Delete the Worker.

Workers Paid already covers the vault account, and six invocations cost nothing. If the probe fails, `COPY_CRON` takes a pattern the API keeps apart, such as `0-59 * * * *`. That gets the same native checks and another probe before any row.

## What the row runs

- **Harness:** `tests/m7/wp15/bf87v.sh` with `RUN=vault13 VAULT=graft-m2b-vault13 NAME=bf87k HARD_MIN=180 STOP=3 TO_HARD=1 BF87_EVERY_MS=1800000 BF87_CRUFT_MS=1800000`, plus vault12's `BURST_REPOS` (its plan's 30 chains, `tests/m7/results/bf87-vault-12-plan.md`) and `BURST_MIN=60`. This is vault12's command with a new bucket and row repository. `TO_HARD` now also skips vault6's $1.50 early stop, which ended vault12 46 minutes early (`bf87v.sh`).
- **Both crons come from the product path.** The row's `vault` step runs `graftyard vault init`, which now sets `PULL_CRON` and `COPY_CRON`. The `vaultcronoff` teardown step clears every schedule with `[]`, so both go first.
- **The row repository is new.** The row creates `m2b/bf87k`. `repo:65564` to `repo:65569` (`m2b/bf87e` to `bf87j`) stay untouched: they are F355's evidence.
- **The judges read both invocations.** `bf87sample.py` takes the owed set as `state/vault`'s `copies` minus `state/copy`'s `done` and `missed`, and `copying` from `state/copy`. `bf87vlog.py` counts `kind=copy` pass lines apart from `kind=feed`. `trygap.py` judges the try rule over `kind=copy` passes when the log has them, and on vault11's raw data it gives the same output as before (worst 16).

## The verdict

| Clause | Pass line |
| --- | --- |
| Try rule (the verdict) | Every turn owed at a working copy pass's start is tried within 10 working copy passes, by `trygap.py` over the whole window from the vault's first pass to the last pass before teardown, with no re-windowing. The burst's 30 chains count like any other |
| 1 (the verdict) | Every invocation of either cron ends `ok`, none `exceededCpu` or `exception`, by `vlog-events.jsonl` |
| Restore plan (information) | Holds every chain, with none stuck |
| CPU (information) | Max CPU per invocation of each cron. The copy invocation's estimate is about 4.5 s for 80 copies [inference: `vault-snapshot-bursts`' CPU fit] |
| Status (information) | `GET /status` carries `copy_at` within `VAULT_STALE_MS` at every sample, and `graft-ops` pages nothing for the vault |

## Cost

vault12 cost $1.58 over about 3 hours 25 minutes, with its vault account at $0.01. The second cron adds one invocation a minute and a few R2 operations in the vault account, well under a cent for the row. Expected cost is $1.50 to $2.00. The row stops at $3.00 by `bf87v.sh`'s spend check, and the teardown hand-off (`tests/m7/wp15/teardown.sh`) takes the shards and both crons down on any exit.

## Order

1. The lead merges `m7-vault-copy-cron`.
2. The lead's GO for step 0 and the row.
3. Step 0 runs. If it fails, the row waits for the fallback pattern.
4. The row runs as the orb service `vault13` from main. Results go to `tests/m7/results/bf87-vault-13.md` and raw logs to `tests/m7/raw/vault13/`, scrubbed as vault12's.
