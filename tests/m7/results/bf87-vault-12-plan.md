# BF-87 vault row 12: confirmation row for `vault-snapshot-bursts`

**Plan: one row of 3 hours on graft-m2b from main with `vault-snapshot-bursts` merged, with the same harness, `TO_HARD`, a fresh vault bucket `graft-m2b-vault12` and a new row repository `m2b/bf87i`, plus a burst of 30 chains forced to owe snapshots 60 minutes into the vault's run. Verdict: the try rule by the full count over the whole window, from the vault's first pass to teardown, and clause 1. Expected cost: $1.50 to $2.00. Stop: $3.00.** The row waits for the lead's GO after the merge.

vault11 failed the try rule twice. Its first lap kept three chains at exactly 10 passes, and its later burst kept 23 chains at 10 or more, the worst at 16 (`tests/m7/results/bf87-vault-11.md`). The second came from the install's own backfill at 08:31Z, so another row may not meet it by chance. vault12 forces it.

## What the row runs

- **Harness:** `tests/m7/wp15/bf87v.sh` with `RUN=vault12 VAULT=graft-m2b-vault12 NAME=bf87i HARD_MIN=180 STOP=3 TO_HARD=1 BF87_EVERY_MS=1800000 BF87_CRUFT_MS=1800000`, plus the burst's two variables below. This is vault11's command with a new bucket and row repository. `SNAP_REPOS` stays unset, so the row snapshots only the repository it creates.
- **The row repository is new.** The row creates `m2b/bf87i` and writes its id to `~/.graft-vault12/row.env`, as row 9 did. `repo:65564` to `repo:65567` (`m2b/bf87e` to `bf87h`) stay untouched: they are F355's evidence.
- **The windows are vault11's.** `every_ms` and cruft keep are 1,800,000, and pushes are at most 72 MiB (`big.jsonl`).
- **The burst:** `BURST_REPOS` is set to the 30 chains below with `BURST_MIN=60`. Once, 60 minutes after the vault's release, `bf87v.sh` runs `bf87.mjs burst`, which forces both tiers of each chain through `/_bed/snap_force` without waiting. Each chain's two `Archived` commit within a minute or two, so the vault comes to owe 30 small snapshot chains at once, as on vault11. vault11's vault started 50 minutes into the row, and its first lap ended 10 minutes after its first pass. At 60 minutes the first lap is long over, and about 70 minutes remain to the hard stop, as on vault11, whose burst drained in under 40.

Each force answer goes to `burst.jsonl`, and the first answer that is not 2xx stops the burst but not the row. The path ran at $0 on tests/f276bed's local install (the site's and the edge's test-faults builds of main `04e631e0`). `bf87.mjs burst` with `BURST_REPOS=65536,999999` got 200 for both tiers of `repo:65536`, then a 500 for the missing `repo:999999`, which stopped the burst. Within 12 s, `repo:65536`'s core and metadata tiers each gained a snapshot at index 9, its applied index when forced.

**The seed checks that the row repository can be fetched (F355).** After its three pushes, `bf87.mjs seed` clones the repository fresh and requires `main` at the last push. It tries 6 times, 15 s apart, and otherwise fails the seed, so the row ends before the edge day and the vault, as vault11's first start did. On the local install the check passed. With the clone pointed at a missing repository, it failed the seed after 85 s.

The 30 chains are the 25 that went 8 or more passes untried in vault11's later burst, plus the 5 lowest of its first lap: 65537, 65539, 65540, 65545, 65546, 65554, 65561, 65562, 131296, 131392, 131393, 131396, 131401, 131402, 131406, 131408, 131410, 131412, 131414, 131415, 327700, 9043968, 9043969, 9043970, 16318466, 16318470, 17170432, 17432576, 17432577 and 17629184. Every one is small. `repo:65536`, whose two 2.43 GB copies held a slot through vault11's burst, is left out because the install's own backfill already owes it. `repo:65564` to `repo:65567` are left out as F355's.

## The verdict

| Clause | Pass line |
| --- | --- |
| Try rule (the verdict) | Every turn owed at a working pass's start is tried within 10 working passes, by `trygap.py` over the whole window from the vault's first pass to the last pass before teardown, with no re-windowing. The burst's 30 chains count like any other |
| 1 (the verdict) | Every invocation ends `ok`, none `exceededCpu` or `exception`, by `vlog-events.jsonl` |
| Restore plan (information) | Holds every chain, with none stuck |
| CPU (information) | Max CPU per invocation, against the native worst case of 10.8 s (16.9 s with vault11's largest residual) in `decisions/DECISIONS.md`, "`vault-snapshot-bursts`" |

The native model passes the burst shape in 4 passes, and the first lap of a new vault reaches every owed chain (`workers/vault/tests/vault.rs`, `a_burst_of_owed_snapshot_chains_and_networks_goes_round_within_10_passes` and `a_new_vault_reaches_every_owed_snapshot_chain_in_its_first_lap`).

## Cost

vault11 cost $1.71 over 3 hours 10 minutes, with its vault account at $0.01. vault12 runs as long, and the 60 forced snapshots are short jobs on the leaders of chains the install already holds, so the expected cost is $1.50 to $2.00. The row stops at $3.00 by `bf87v.sh`'s spend check, and the teardown hand-off (`tests/m7/wp15/teardown.sh`) takes the shards and the vault's cron down on any exit.

## Order

1. The lead merges `m7-vault-firstlap`.
2. The lead's GO for vault12.
3. The row runs as the orb service `vault12` from main. Results go to `tests/m7/results/bf87-vault-12.md` and raw logs to `tests/m7/raw/vault12/`, scrubbed as vault11's.
