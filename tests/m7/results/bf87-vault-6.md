# M7-WP15: BF-87's vault side, sixth rerun on graft-m2b (vault6)

vault6 ran on 2026-12-09 from 20:51Z to 00:14Z with a $2 stop and HARD_MIN 360, under the lead's GO (T-01a17bda). It ran from `m7-vault6` (`8166dba6`): main `cb3e3e99`, which carries `vault-fill-parallel`, plus row-script changes only. The vault was `graft-m2b-vault6`, a new bucket. The row repository was `m2b/bf87d` (`repo:65563`) again, whose `RepoOwner` row lives on `names:105`. The row did not carry `vault-copy-put`.

**Result: `repo:65563`'s backfill ran and finished. The vault holds the chain from entry 1 to 251 with no gap, and the row ended early on that at 00:03Z. The restore plan still lists the chain stuck, for a new reason: entry 162 lost its inline packs to the row's own GC, and the vault holds no snapshot of the chain past it.**

- **Fills ran, and repository fills started 40 minutes after the walk.** The walk read 192 slots from 21:08 to 22:43Z. The fills then cleared about 500 `Tokens`, `Identity` and `Authz` chains by about 23:20Z and started the repository chains in id order. `repo:65563`'s backfill (1 to 225) started between 23:36 and 23:42Z and finished by 00:01Z; the feed carried the rest. Vault5 started 20 fills a pass and never reached it in 2.5 hours.
- **`names:105` came from the feed this time.** Its cursor reached 3 before the walk listed it, so it needed no fill (`owner-row.log`). The restore plan restores it from 1 to 3.
- **The restore plan: 4,012 chains, 3 stuck, 92 of 95 repositories restored.** Vault5's plan had 25 stuck and 70 restored. Every stuck chain is a row repository with GC on: `repo:65561` (entry 74), `repo:65562` (entry 83) and `repo:65563` (entry 162). In each, an entry's inline packs were collected and the vault holds only that chain's early snapshot (to 3, 9 and 7). This is the planner's `inline-gc` rule (`decisions/DECISIONS.md`, "`inline-gc`", Restore): such a chain starts from a snapshot past its last stripped entry, or is stuck. The vault owes no later snapshot of these chains, so I infer the install never wrote one. I did not check that at the install.
- **No `no entry 1` stuck chain is left.** Every repository the feed first carried past entry 1 was filled from entry 1.

Cost: **$1.57** for the row, from graft-m2b's and the vault account's usage since the row's start, 20:51Z. The failed first start (20:29Z, `tests/m7/raw/vault6-a`) cost $0.07 more, so $1.64 in all. The row passed $1.50 after `repo:65563`'s backfill had started, so the early stop did not apply. `graft-m2b-vault6` is locked to about 2027-01-14.

The row ran as the orb service `vault6`: `tests/m7/wp15/bf87v.sh` with `RUN=vault6 VAULT=graft-m2b-vault6 NAME=bf87d HARD_MIN=360`. Raw logs are in `tests/m7/raw/vault6/`, scrubbed of both accounts, the workers subdomain, home paths and the owner's token. The restore plan's 20 MB JSON is summarized in `restore-plan-summary.json`.

## Two starts

The first start (20:29Z) failed at the seed. Right after site 1's day the fetch of `m2b/bf87d`'s `main` failed, the seed went on from an empty history, and its push was refused as not a fast-forward. The trap tore it down by 20:35Z for $0.07. The seed now retries the fetch for 5 minutes and starts a new history only when the repository has no `main` (`tests/m7/wp15/bf87.mjs`). The failed seed log had the owner's token in it. It was redacted before its only commit, no pushed commit on any branch ever held it, and the row's scrub now covers it. The second start was the row, the last one the 2-fail rule allowed.

## The days

| Step | At (UTC) | What happened |
| --- | --- | --- |
| State, image, export bucket, site 1, seed | 20:51 to 20:54 | GC on for `repo:65563`, three seed pushes on the existing `main`; the large pushes refused (`big.jsonl`) |
| Site 1b, edge, vault, push, site 2 | 20:54 to 21:03 | Feed on; the edge with the `EXPORT` binding; `vault init`; 10 doomed pushes; expiry on |
| Walk | 21:08 to 22:43 | 192 slots, about 2 a minute in the time the copies' share and the feed left |
| Small fills | 22:43 to about 23:20 | `Tokens`, `Identity` and `Authz` chains, up to 6 pages in flight |
| Repository fills | about 23:20 to 00:03 | In id order; `repo:65563` from 23:36 to 23:42, done by 00:01 |
| End, teardown | 00:03 to 00:14 | The row repository's backfill done; site off, edge rolled back, vault Worker deleted, export bucket emptied and deleted, sweep |

The teardown's restore plan failed: the bucket pull hit a 429 from the R2 REST API (`vaultsnap.log`, `restore-plan.log`). `tests/m5/vaulthosted/r2.py` now backs off on 429 and 5xx, and the plan was rerun after teardown over the locked bucket at no Workers cost. It pulled 2,839 objects (3.4 GB).

## The vault

| Measure | Value |
| --- | --- |
| Invocations | 180 `ok`, 1 exception (out of memory at 00:06:53, after the row ended: an allocation failure growing a `Vec<u8>`, F344); max CPU 9.4 s |
| Passes | 210, about 1.2 a minute |
| Entries backfilled | 32,850 (12,927 while the walk ran, 19,923 after) |
| Stripped copies | 39 objects under `stripped/` |
| Owed copies | 10,798 at the first sample, about 86,900 at the end |
| Restore plan | 4,012 chains, 272,506 rows, 91,304 packs; 3 stuck; 92 of 95 repositories restored |

## The drain rate

The fills had not stopped when the row ended: 233 fills were still open, all repository and system chains behind `repo:65563`. So this row measures the copies' rate while fills run, not after.

| Phase | Passes | Copies finished a pass | Copies named a pass | Passes with no copy time |
| --- | --- | --- | --- | --- |
| Walk (21:08 to 22:43) | 118 | 22.1 | 659 | 25 |
| Fills (22:43 to 00:03) | 91 | 25.6 | 46 | 11 |

During fills, the copies got a median of 8.3 s a pass. 69 passes stopped on that budget and 19 on `COPIES_PER_PASS` (40). Owed copies stayed nearly flat, at about 85,300 to 87,200, because the repository fills still named about 46 copies a pass. At 25.6 a pass and 1.2 passes a minute, the 86,900 owed copies take about 47 hours. Once fills stop, the copies get the pass's whole budget after the feed, about 19 s, so I estimate 35 to 40 a pass, which is about 30 to 34 hours. Neither figure counts `vault-copy-put`, which this row did not carry.

## Teardown and read-back

The orb service was stopped after `teardown done`. The read-back at 00:14 (`readback.log`):

- **Install:** scripts `graft-m2b-edge`, `-ops`, `-site-a`, `-b`, `-c` and `-tools-edge`; the edge back on `ce30b589`. Buckets: the three site pack buckets. Queues: the three `prsync` queues. Sites a, b and c with `GRAFTYARD_AUDIT` and `SHARD_INSTANCE` only.
- **Vault account:** no script. Buckets `graft-m2b-vault` to `graft-m2b-vault6`, every one locked; `graft-m2b-vault6` to about 2027-01-14.
- **Repository:** `m2b/bf87d` (`repo:65563`) stays on graft-m2b with the row's seed, tick and doomed commits.
