# M8-WP6 Part 1: the 300-developer calibration on graft-m8scale (2026-12-20)

**Part 1 ran and tore down clean for $12.29. Its rates put Part 2, LR-6 as approved, at about $350 to $476, above its $200 prefix stop and the account's $180 a UTC day, so Part 2 did not start.** Durable Object duration on site `Member` objects is 61% of the bill, and `scripts/cost.py` prices it at about $0.01 for the same load (K16). As `cost.py` stands, the bill line cannot land within ±25%: its formulas give $1.15 for Part 1's load against $12.29 measured. Part 1 also found that the edge serves no commit list (F420), about one REST read in six of the scale mix.

## What ran

One self-tearing chain, `tests/m7/wp4/run7.sh` (steps push to `down`), as orb service `m8scale1b` from local main `e6d97e9d2`, from 11:49:05Z to 15:01:16Z. Settings: `P=graft-m8scale`, `SHARD_INSTANCE=standard-3`, 300 users, 60 load clients, `SCALE_STEPS=26:7200`, `SCALE_STOP=12`, chain `STOP=14`, `ACCT_STOP=175`. Each prefix went through `tests/fanout/prodguard.py` before its deploy and teardown. An earlier try failed at `mint` at 12:27Z, before any load, and tore down clean for $0. `mint-key rotate` now writes a request array, and run7.sh wrapped it in another one. Fixed in this change.

- 300 users joined in 866 s.
- The `scale` mix ran from 12:58:51Z. Its own $12 stop ended it at 14:44:31Z, after 105.7 of 120 minutes, at a prefix spend of $12.04.
- `down` ran from 14:50:31Z to 15:01:16Z. Read-back by prefix: `{"scripts":[],"containers":[],"buckets":[],"queues":[],"secrets":[],"do":[]}`.

Two test networks from building Part 2's driver (`m8test/linux`, `m8test/net2`) ran on the same install, so the container line holds three networks, not one.

## Rates

| Measure | Part 1 |
| --- | --- |
| Offered and sent | 22.8 requests/s (target 26); 163,812 commands, 165,286 calls |
| Answered 2xx | 20.5/s; 6,858 answered 503 and 9,095 answered 404, all but 8 of them the commit list (F420) |
| Spend, whole span (prefix, read by `down` before deleting) | **$12.29**: DO duration $7.48, DO rows $2.38, DO requests $1.90, containers $0.42, Workers $0.11 |
| Spend, the load's own window | $11.22, $0.0685 a thousand commands |
| Spend before the load (install, site day, seed, 300 users) | $0.99 |
| One full loaded hour (13:00 to 14:00Z) | $6.41: member duration $3.65, member rows $0.67, member requests $0.48, registries $0.74, load client $0.41, containers $0.20 |
| Members in use | about 1,640, each billed 160 to 220 s of every 600 s at 50 to 370 requests in that time |
| Git cache container | `standard-3`, $0.0742 an hour per warm network |
| Account, UTC day to the load's end | $15.74 (from $3.16 at the chain's start) |

### Latency at 300 developers

The kinds' whole-request times at the client (`cal.jsonl`, `step`):

| Kind | n | p50 | p99 |
| --- | --- | --- | --- |
| comment (a metadata write) | 1,310 | 1,410 ms | 1,882 ms |
| push, `receive-pack` | 492 | 1,183 ms | 1,577 ms |
| push branch delete | 492 | 1,340 ms | 1,774 ms |
| REST read, 200s only | 79,716 | 498 ms | 820 ms |
| GraphQL | 31,788 | 498 ms | 825 ms |
| web page | 31,769 | 1,107 ms | 2,031 ms |
| CI shallow clone | 1,803 | 642 ms | 924 ms |
| developer `ls-refs` then fetch | 982 | 776 + 405 ms | 1,077 + 549 ms |

The write repository's leader confirmed entries at p50 32 ms and p99 90 ms (7,507 entries during the load, `entry-confirms.jsonl`). So the member side of a commit is far inside 800 ms, and the edge, Authz and the client's path make up the 1.9 s. The commit line's measuring point therefore decides LR-6. At the member (confirm) it passes. At the client's whole request it fails at 300 developers, as BF-62's run 8b found (1,382 ms p50 for a comment at the edge). This run did not sample merges or the `tier` stage: both came with Part 2's driver.

### Reads: F420

One REST read slot in six lists commits, `GET /repos/{o}/{r}/commits?per_page=30`. The edge has no route for it: 9,095 answered 404, and 6,857 answered 503 when the whole-tier fallback found every member declining (`tierOff`, 4,510) or shedding (2,348). That is 15,952 of the 15,945 expected list reads. Without them, 99.99% of reads were answered. Part 2's driver reads `commits/main`, which the edge serves.

## The bill line

`tests/m8/wp6/costlines.py medium 165286 5.6 standard-3` applies `cost.py`'s formulas to Part 1's calls and container hours:

| Product | `cost.py` | Measured | Ratio |
| --- | --- | --- | --- |
| Workers | $0.07 | $0.11 | 1.5 |
| DO requests | $0.06 | $1.90 | 34 |
| DO duration | $0.01 | $7.48 | 785 |
| DO rows | $0.56 | $2.38 | 4.2 |
| Containers | $0.45 | $0.42 | 0.9 |
| **Total** | **$1.15** | **$12.29** | **10.7** |

The container line, which Part 0 fixed (K14, K15), lands. Duration does not, because `cost.py` bills a read 5 ms and a commit 120 ms (`WALL_S`). A member stays billed about 3 s for each request burst (K16). The registry's DO requests (2.9 M an hour) and the rows written are also several times the model.

## Part 2's estimate, recomputed

`tests/m8/wp6/estimate.py` with Part 1's rates. Member duration scales with the members in use (users, low) or with the request rate (high).

| Line | 6 h, N = 100 (approved) | 2 h, N = 30 |
| --- | --- | --- |
| Setup: install, site day, 2,000 users | $7 | $7 |
| Seed | $1 | $1 |
| Members during the window | $192 to $227 | $64 to $76 |
| Registries | $35 | $12 |
| Load client | $19 | $6 |
| Edge and other Workers | $6 | $2 |
| Git cache containers | $90 to $181 | $14 to $27 |
| **Total** | **$350 to $476** | **$105 to $131** |

The approved shape is above the $200 prefix stop and above the account's $180. The account stop would end it after about 2 to 3 hours, and only after the load had spent most of its window warming up, so the shape does not fit one UTC day without a lift.

## The meter forgets a torn-down install

After `down` deleted the namespaces and applications, `tests/fanout/acctcost.py` read the same span, 11:49:05Z on, as $1.12 for the account and $0.11 for the prefix, against $12.79 and $12.28 read at 14:59Z. The account's day read $4.16 at 15:25Z against $15.74 at 14:49Z. The GraphQL meter drops a deleted script's Durable Object and container rows [measured]. So `costok.sh`'s and `ACCT_STOP`'s account reads undercount for the rest of a day in which any install tore down. A row's own spend survives only in what `down` saved first (`row/by.jsonl`, `row/spend.jsonl`).
