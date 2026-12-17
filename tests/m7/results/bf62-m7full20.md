# BF-62 on graft-m7full20: the load ran its 108 minutes, and 8,503 metadata writes got 503

graft-m7full20 (2026-12-16, main `35442d81`, with `placement-tail`, STOP $160) ran 240 clients at 50 commands a
second with m7full18's settings. Placement moved home and leader to site 2 again. The load ran from 22:26:13Z to its
own stop, 5.1 minutes after `MetaDropped`, with no guard trip and no early abort: 320,453 commands, $75.24 of load,
leader confirm p50 63 to 70 ms in every minute and one 20 s gap between entries. 97.06% of the load's 652,980 calls
were answered without a 503 or a timeout. 8,503 of 311,756 metadata writes got 503, so BF-62's "no metadata write gets
503" does not hold as written. Ben's decision (`FRAME.md`, "Operator decision, 2026-12-17, BF-62 met at 90% if
halfcheck passes"): BF-62 is met at 90% on this row if its `MetaHalf` check over every moved row passes, and no more
rows run. **It passed, so BF-62 is met at 90%.** The slim ran to its end in 9.4 hours; halfcheck read every moved row
of every member back from the child with none missing, doubled or different; the follower's cursor read across the
split with no 410; 240 of 240 deliveries came in order; and no member logged `SQLITE_FULL`. The gap is F369
(`decisions/OPEN-QUESTIONS.md`).

Clocks: chain steps, marks and the client samples are on the orb's clock. abpoll's leader windows are on the
members', about 78 s ahead of it at the 22:39 stall. Site logs are on Cloudflare's.

## The row

| Step | Orb clock |
| --- | --- |
| Chain start, main `35442d81` | 21:05:19Z |
| `users` done, seed rows start | 22:01:50Z |
| Seed end, 2,340,000 rows a member, `equal: false` (site 0's digest differed; its dbBytes were 2.3 MB larger) | 22:25:05Z |
| Placement: p50s 6,075 / 2,773 / 2,350 ms, p90s 7,442 / 3,507 / 2,644; sites 0 and 1 slow; home and leader moved to site 2 (term 3 to 4) | 22:25:31Z |
| Load start, at $23.62, 240 of 240 clients | 22:26:13Z |
| Split 23:21:38Z, seed 23:46:42Z, `MetaDropped` 00:09:59Z | |
| `untilStop` 5.1 min after the drop; load exit 0 | 00:15:05Z |
| Slim start | 00:23:44Z |
| Slim done: 5 tables, $33.59 for the stage (plan $17; pages at 150% are notices), leader on site 2 at the end (site 0 twice for one 10-minute read) | 09:46:29Z |
| Halfcheck: pass, 7,490,073 moved rows, 0 missing, twice, differ or kept, 3,975 pages, 0 errors | 10:45:52Z |
| `after`: bodies 100 of 100; `MetaHalf` sample 100 of 100; follower 76 polls, 0 gone, cursor index 4,669 to 87,477, pass; deliveries 240 of 240 in order; `sqliteFull` 0, 0, 0 | 10:47:02Z |
| `down`: empty read-back (scripts, containers, buckets, queues, secrets, Durable Objects) | 11:06:20Z |
| Row spend, chain start to teardown, account-wide | $140.18 |

The load's count: 320,453 commands at 49.4 a second offered and 47.3 answered 2xx, $0.235 a thousand. Terms 4, 5 and
6: the leader went to site 0 at 00:13:06Z and back to site 2 at 00:16:48Z, during the restore after the drop.
39,572 of 41,183 merges answered 409 "Base branch was modified", counted as answered.

## Where PATCH's time went: the remainder

The edge's sampled git writes (1 in 100) by load minute, p50 ms, beside the guard's rolling `PATCH git/refs` p50:

| Load minute | Total | Tier | Resolve | Remainder (validate wait, admission, commit) | Guard PATCH p50 |
| --- | --- | --- | --- | --- | --- |
| 15 | 4,908 | 618 | 297 | 3,993 | 5,488 |
| 30 | 5,276 | 625 | 297 | 4,354 | 5,895 |
| 45 | 6,422 | 576 | 300 | 5,546 | 6,644 |
| 60 | 6,700 | 623 | 300 | 5,777 | 9,057 |
| 75 | 7,033 | 605 | 305 | 6,123 | 8,484 |
| 90 | 5,996 | 592 | 295 | 5,109 | 9,059 |
| 105 | 8,337 | 504 | 268 | 7,565 | 8,534 (28 samples, the drain) |

The guard's p50 peaked at 9.17 s at load minute 62 and never reached its 10 s line. The growth is in the remainder,
and it follows site c's first-shard validates, not its merges and not the pool slots:

| Window end | Site c first shard `/merge` p50 / p90 ms | `/validate` p50 / p90 ms | Site 2 CPU p99 | k |
| --- | --- | --- | --- | --- |
| 22:28 | 119 / 521 | 106 / 381 | 0.53 | 1 |
| 22:47 | 590 / 1,320 | 797 / 2,171 | 0.93 | 2 |
| 23:02 | 1,015 / 2,116 | 1,835 / 4,552 | 0.94 | 4 |
| 23:18 | 1,625 / 3,060 | 5,721 / 12,262 | 0.96 | 4 |
| 23:32 | 1,743 / 4,341 | 13,818 / 29,469 | 0.98 | 7 |
| 23:47 | 2,352 / 5,316 | 30,331 / 53,447 | 0.97 | 7 |
| 00:02 | 2,454 / 4,902 | 116,985 / 118,842 | 1.00 | 7 |
| 00:13 | 1,507 / 4,713 | 117,679 / 118,851 | 0.76 | 7 |

Site 2 leased no pool slot all load (its `/_bed/pool` ledger stayed empty) while sites 0 and 1 held six each, their
slot queues 0 to 15 and their first and pool shards' validates p50 0.3 to 1.8 s. So every validate site c owned ran on
its one first shard beside every merge, and its queue reached 460.

## Why site c's first shard got validates: the edge's cold marks

- **The order follows the record.** `validate_sites` (`workers/edge/src/lib.rs`) orders by the placement record: its
  home, then `warm_sites(network, home)`'s second, then the record's other Full sites. Every sampled site-c
  `/validate` carried `record={"name":"Tri","sites":[0,1,2],"home":0,...}`, so the order was 0, 1, 2. Placement had
  moved the group's home and leader to 2, not the record, and fanout's warm pair comes from the same record, which is
  why site 2 had no pool (graft-m7full18's finding).
- **Merges go where the leader is; validates do not.** `merge_plan` and `ask_merges` (`workers/edge/src/api.rs`) and
  `PrSync` call `shard_at(c, repo, cached_leader)`. No merge path calls the edge's `validate`.
- **A lapsed cold mark put site c first.** `shard_order` moved every shard this isolate marked cold in the last 30 s
  to the end. A human validate that answered after the 1 s hedge marks its shard cold (`validate_seen`), and so does a
  try the hedge passes whether or not the budget starts the hedge (`pass`). A shard tried last is never tried while an
  earlier one answers, so site c's mark was never renewed and lapsed 30 s after its own pass, while the warm pair,
  whose validates passed 1 s under BF-62's load, renewed theirs with each slow try. Counted warm once its mark lapsed,
  site c then took the isolate's first tries until one passed the hedge and marked it again.
- **What those first tries waited.** Site c's first-try validates at 23:45 to 23:48 and 00:00 to 00:03: 1,327 calls,
  wall p50 84 s, p10 1.4 s, p90 119 s; 830 logged no status (the caller gave up). They arrived in bursts of up to 17 in
  one second. Its first-try `/objects`, ordered the same way, ran p50 2.4 s in the same minutes, half under 1 s
  [measured, Workers Observability].
- **The counts.** Each first-shard `/validate`'s try position from its URL (`shard_url`: `wait=15` is the first try,
  `wait=60&next=1` a middle one, `wait=60` alone the last), 22 one-minute samples from 22:27 to 00:12: site c 6,548
  first tries (81% of its validates), 833 middle and 661 last, 0 pool forwards; 9.4% of all 69,606 first tries,
  falling from 802 a minute at 22:32 to 200 to 250 from 23:20. Sites a and b: 42,736 and 20,322 first tries, with
  23,994 and 14,559 pool forwards. The edge's 1-in-100 timing agrees: of 280 sampled writes site 2 answered, 260 were
  one try with no hedge (149 with the budget holding the hedge back) and 20 hedged. No sampled try carried `moved=1`.
  graft-m7full18, the same way (5 samples, 15:45 to 16:45): site c 2,216 first tries, 277 middle, 53 last.
- **The fix**, `cold-lapse` (`decisions/DECISIONS.md`), merged at $0: while any mark is live, a shard whose mark
  lapsed stays behind the unmarked ones. On the hedge bed in this row's shape (six isolates, a pool behind each warm
  site, 11 merges a second on site 2) validates went from p50 3,518 / p99 24,856 ms to 1,481 / 7,798, and site 2's
  first tries from p50 20.2 s to 3.2 s; it did no worse with both warm sites slow or with a slow home.
  `cold-warm-pair`, which kept site c last until both warm sites failed, regressed both slow cases and was dropped.

## The 503s, for BF-62's line

Each call's first and only answer, from the driver's samples (`cal-samples.json.gz`, 652,980 calls):

| | Calls | 503 | Timeout at 120 s | Answered |
| --- | --- | --- | --- | --- |
| Metadata writes (comment, issue, PR open, release) | 311,756 | 8,503 (2.73%) | 0 | 97.27% |
| Git writes (ref, tree, commit, patch, merge, delete ref) | 341,224 | 6,176 | 4,534 | 96.86% |
| All | 652,980 | 14,679 | 4,534 | 97.06% (91.0% 2xx) |

By kind: comments 7,343 of 224,550, releases 1,043 of 32,045, PR opens 117 of 54,921, issues 0 of 240; refs 2,231,
ref deletes 1,555, commits 874, patches 765, trees 533, merges 218. The timeouts were refs 1,424, patches 1,281,
commits 969 and trees 860, no merge and no metadata write.

The metadata 503s by cause (the clients' error text for the totals; the edge's 503 lines, which match the clients'
count minute for minute, for the windows): 6,388 site c's group front at its bound ("group front: overloaded"),
1,542 the tier read shed by every member asked and 373 the tier read's leader answer, the last two only in the drop
and restore. By 10 minutes of the load:

| Load minutes | Metadata 503 | Git 503 | Front sheds (site c) | Tier read 503s | Other | What happened |
| --- | --- | --- | --- | --- | --- | --- |
| 0 to 10 | 43 | 12 | 41 | 0 | 0 | One shed burst at minute 9 |
| 10 to 20 | 1,754 | 633 | 2,282 | 1 | 107 | The leader cut no entry from 22:38:47 to 22:39:37 (abpoll's clock): commit p99 21 to 46 s; the front filled and shed 2,070 in minute 11; 47 "no leader" and 55 other at minute 12 |
| 20 to 50 | 22 | 10 | 12 | 0 | 0 | |
| 50 to 60 | 195 | 149 | 349 | 0 | 0 | |
| 60 to 70 | 1,228 | 1,203 | 2,422 | 0 | 0 | The split (23:21:38Z) and its seed; leader commit p50 2.2 s, admission queue p50 134 |
| 70 to 80 | 1,522 | 1,332 | 2,847 | 0 | 0 | Commit p50 2.4 s |
| 80 to 90 | 1,172 | 1,056 | 2,217 | 0 | 0 | |
| 90 to 100 | 78 | 35 | 158 | 0 | 3 | |
| 100 to 108 | 2,489 | 1,746 | 606 | 2,659 shed, 829 leader answer | 49 | The drop (00:09:59Z) and the restore: leader to site 0 and back, terms 5 and 6 |

Whether git writes held the front's handlers: the front has one bound, 640 open handlers, for every write it carries,
and git writes held most of them. Clients' calls in flight (each call's time summed over the window), git against
metadata: 54% git in minutes 0 to 10, 63% at 10 to 20, 65 to 78% from minute 20 on, while git was 50 to 54% of
calls. A git write's success took p50 4.0 to 6.9 s and p90 10 to 26 s; a metadata write's p50 3.4 to 4.9 s and p90
4.3 to 9.8 s. So when the leader slowed (its commit p50 went from 1.5 s to 2.2 to 2.4 s from minute 60, with the
split's seed beside the load), the bound filled sooner because the slow git writes held two thirds of it, and the
metadata writes behind them were shed with the rest. The front sheds every kind alike [inference from the counts:
it sheds before it reads the body, `crates/lookup/src/bound.rs`]. So: minutes 10 to 20 are a leader stall; 60 to
90 the front's bound under the split's slower commits, with git writes holding most of it; 100 to 108 the tier read
in the drop and restore.

## The slim, halfcheck and `after`

The slim moved five tables in 9.4 hours at about $3.6 an hour, $33.59 against its plan's $17: the comment table,
2.45 million rows a member, was most of it. Halfcheck then paged every moved table on each member through the child
(`/bench_seed {"halfcheck"}`, 2,000 rows a page): issues 30,749 a member, comments 2,450,223, releases 15,719, reviews
and agent task metadata none, all filled with 0 missing, 0 twice, 0 differ and 0 kept, the summary `pass: true,
slimDone: true`. `after` read the 100 sampled bodies back equal, the 100-row `MetaHalf` sample equal, the follower's
cursor 76 polls over 12.3 hours from index 4,669 to 87,477 with no 410 (most behind 1,792 entries), and 240 of 240
comment deliveries after their pull request's. Its idle read of `before`'s cursor answered 410 by ring retention
(the ring held 77,477 to 87,477, FEED_RING's 10,000), which the follower's clause replaces.

## What changes next

`cold-lapse`, built at $0 and merged (`decisions/DECISIONS.md`). The git writes' share of the front's bound is F368
(`decisions/OPEN-QUESTIONS.md`), recorded and not built. No further row (`FRAME.md`, 2026-12-17): BF-62
spent about $458.68 of its $500 from m7full8, $140.18 of it on this row.
