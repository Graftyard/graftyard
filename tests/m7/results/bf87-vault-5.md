# M7-WP15: BF-87's vault side, fifth rerun on graft-m2b (vault5)

vault5 ran on 2026-12-09 from 15:21Z to 18:01Z with a $2 stop, under the lead's GO (T-01a17bda). It ran from main `2dd34307`, which carries F341's repeat skip and F342's chain list, plus this report's row script changes. The vault was `graft-m2b-vault5`, a new bucket, and the row repository `m2b/bf87d` (`repo:65563`), reused because it is quiet. Its `RepoOwner` row lives on `names:105`.

**Result: F342 works hosted. `names:105` reached the vault through the walk, filled from entry 1 to its commit, so the restore plan holds `repo:65563`'s `RepoOwner` row. The plan still does not keep `repo:65563`: its own backfill never started before the hard stop.**

- **The walk.** The edge from `2dd34307` served `export/chains`; slots 0, 1, 2 and 64 answered 200 with a `Link` to the next under the row's token. The walk read all 192 slots between 15:39 and about 16:28 and opened 4,242 fills.
- **`names:105` came from the walk, not the feed.** `state/vault` at teardown: `listed["names:105"] = 44`, `backfill` none, and a feed cursor of 3, which the feed's later carries of the shard reached only after the walk's fill. The fill wrote one object, `entries/names:105/1-43`. In the restore plan `names:105` is restored from entry 1 to 43, not stuck (`owner-row.log`).
- **`repo:65563` is not in the restore plan.** The plan lists it stuck, "no entry 1 and no snapshot below the cutoff", and keeps no rows of it. Its backfill (`next` 1, `until` 106) never started: the backfill fills `Names` first, then `Tokens` and `Identity`, then the rest, and at the hard stop 458 `Names` and over 3,000 `Tokens` and `Identity` fills were still ahead of it. The same holds for the other 24 stuck repositories, every one a chain the feed first carried past entry 1.
- **F341's skip held.** 154 passes, 137 invocations `ok`, and one 503 on the feed at the install (`vlog-final.json`), retried on the next invocation. No duplicate object stopped the vault.

Cost: **$0.94** for the row (graft-m2b's day from $3.12 to $4.05; the vault account's from $0.01 to $0.02). The first start's $0.01 is inside it. `graft-m2b-vault5` holds 4,629 objects under its 35-day locks, so it is locked to about 2027-01-13.

The row ran as the orb service `vault5`: `tests/m7/wp15/bf87v.sh` with `RUN=vault5 VAULT=graft-m2b-vault5 NAME=bf87d`. Raw logs are in `tests/m7/raw/vault5/`, scrubbed of both accounts, the workers subdomain, home paths and the owner's token. The restore plan's 19 MB JSON is summarized in `restore-plan-summary.json`.

## Two starts

The first start (15:11Z) failed at the seed: `m2b/bf87d` already had `main`, so the seed's first push was refused as not a fast-forward (`tests/m7/raw/vault5-a/seed.jsonl`). The trap tore it down at 15:17Z for $0.01, with no vault Worker or bucket created. The seed now fetches the existing `main` and builds on it (`tests/m7/wp15/bf87.mjs`). The second start was the row; it was the last one the 2-fail rule allowed. Its large pushes on `big` failed the same way, which the row logs and goes on from: clause 3 had no new 72 MiB packs.

## The days

| Step | At (UTC) | What happened |
| --- | --- | --- |
| State, image, export bucket, site 1 | 15:21 to 15:24 | GC on for `repo:65563`, no feed (`site1.log`) |
| Seed | 15:24 | Windows set, `Start` at index 7, three pushes on the existing `main` (`windows.jsonl`, `started.jsonl`, `seed.jsonl`); the large pushes refused (`big.jsonl`) |
| Past `Start` | 15:24 | The chain's first stored index was already 104 (`past.jsonl`) |
| Site 1b, edge, vault | 15:24 to 15:30 | Feed on; the edge from `2dd34307` with the `EXPORT` binding, plain-text variables unchanged (`edge.log`); `vault init` set the 5 lock rules (`vault-2.log`) |
| Push, site 2 | 15:30 to 15:33 | 10 doomed pushes; expiry on (`push.jsonl`, `site2.log`) |
| Feed backlog | 15:30 to 15:40 | The first passes read the feed's backlog, 17 objects a pass, and gave the walk no budget |
| Walk | 15:39 to about 16:28 | 192 slots, 4,242 fills opened, at about 3 slots a minute while copies took F340's share |
| `Names` fills | 16:28 to 17:51 | Shards in id order, `names:105` read to 44 by 16:50; 57 of 516 done at the 17:00 sample, 458 still open |
| Hard stop, teardown | 17:52 to 18:01 | Restore plan, site off, edge rolled back, vault Worker deleted, export bucket emptied (449 objects) and deleted, sweep (`row.log`) |

## The vault

| Measure | Value |
| --- | --- |
| Invocations | 137 `ok`, 1 failed (503 at the feed, then `ok`); CPU median 2.6 s, p90 4.1 s, max 6.6 s |
| Feed objects stored | 448 |
| Entries backfilled | 42,839 |
| Copies finished | 3,616 packs and 192 snapshots |
| Owed copies | 12,188 at the first sample, 85,026 at the last |
| Restore plan | 2,914 chains, 226,107 rows, 88,570 packs; 25 stuck, all repositories; 70 repositories restored |

The extras stayed down: the reaper's `running` was above 0 for at most 2 samples in a row, and the sweep at teardown found none (`reaper.log`, `sweep.log`).

## What this says about F342

F342's mechanism works on a real install: the edge's list pages, the walk reaches every slot, and a quiet `Names` shard the feed never carried is filled from entry 1 and restored. The order it fills in is the limit now. On graft-m2b the walk opened 4,242 fills, most of them `Tokens` shards that hold a few entries each, and each pass starts at most `BACKFILL_PER_PASS` (20) of them in the budget F340 leaves. At about 20 shards a pass, the `Names` and `Tokens` fills alone take hours, and a repository backfill that a restore needs (`repo:65563`'s 105 entries) waits behind all of them. A restore needs a repository's own entries as much as its `RepoOwner` row, so a repository the feed carried past entry 1 should not wait behind every `Tokens` shard. That is a ranking question for the lead: either rank a repository whose `Names` owner row the vault already holds with the `Names` shards, or bound how many small open fills one pass starts.

## Teardown and read-back

The orb service was stopped after `teardown done`. The read-back at 18:01 (`readback.log`):

- **Install:** scripts `graft-m2b-edge`, `-ops`, `-site-a`, `-b`, `-c` and `-tools-edge`; the edge back on `ce30b589`. Buckets: the three site pack buckets. Queues: the three `prsync` queues. Sites a, b and c with `GRAFTYARD_AUDIT` and `SHARD_INSTANCE` only.
- **Vault account:** no script. Buckets `graft-m2b-vault` to `graft-m2b-vault5`, every one locked; `graft-m2b-vault5` to about 2027-01-13.
- **Repository:** `m2b/bf87d` (`repo:65563`) stays on graft-m2b with the row's seed, tick and doomed commits.
