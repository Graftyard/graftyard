# BF-62 on graft-m7full19: the placement gate moved the leader onto a site whose storage stalled

graft-m7full19 (2026-12-16, main `f8614211`, with `forward-ends`, STOP $160) ran 240 clients at 50 commands a second
with m7full18's settings. Placement found sites 0 and 1 slow on their seed p50 and moved home and leader to site 2,
as on m7full18. The load ran 11 minutes. At its 10-minute check the early abort stopped it at 20:26:05Z on "answered
86.0%": 6,548 of 46,610 calls answered 503, 6,316 of them site c's group front shedding at its bound of 640 open
handlers. One term for the whole load, k 1 on every site and git queues in single digits: neither git queueing
(m7full17, m7full18) nor a leader change. The chain tore down with an empty read-back at 20:40:08Z. Spend was $28.13
at the last read before teardown and $0.95 at the first read after it (the meter lags); BF-62's total is about
$318.5.

The cause: site 2's storage stalled in bursts, before and during the load, and the placement gate, which judged
sites by their seed p50 alone, moved the leader onto it. Fixed at $0 in the chain (`tests/m7/wp4/load/plan.mjs`,
`placementGate`), not the product.

Clocks: chain steps, marks and the polls are on the orb's clock. Site logs and the front's residence stamps are on
Cloudflare's, about 78 s behind the orb's.

## The row

| Step | Orb clock |
| --- | --- |
| Chain start, main `f8614211` | 18:45:13Z |
| `users` done, seed rows start | 19:53:58Z |
| Seed end, 2,340,000 rows, about 7.02 GB a member, `equal: false` | 20:13:57Z |
| Placement: p50s 3,531 / 3,439 / 2,773 ms; sites 0 and 1 slow; home and leader moved to site 2 | 20:14:35Z |
| Load start, at $23.86, 240 of 240 clients | 20:15:18Z |
| ABORT: answered 86.0% of 46,610, one term, CommitErrors trips 2 (held) | 20:26:05Z |
| Load exit 10 | 20:31:59Z |
| Teardown done, empty read-back | 20:40:08Z |

The load's own count: 26,372 commands, $3.89 of load. 2,529 merges answered 409 "Base branch was modified", counted
as answered. 6,548 calls answered 503: 6,316 the front's shed, 105 no leader, 8 unanswered, 119 other.

## Where commands waited: before their entry, in bursts

Site c's front logs each command's residence (`frontResidence`, sampled): admitted at the front, cut into an entry
at the leader, committed. By minute of the load, against m7full18's same minutes:

| Minute | m7full18: wait for entry p50 / p90 ms | entry to commit p50 / p90 | longest gap between entries | m7full19: wait for entry p50 / p90 ms | entry to commit p50 / p90 | longest gap between entries |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | 1,060 / 1,560 | 232 / 350 | 1.1 s | 1,260 / 20,785 | 339 / 474 | 26.7 s |
| 2 | 1,057 / 1,391 | 257 / 370 | 1.4 s | 1,323 / 2,924 | 373 / 512 | 20.8 s |
| 3 | 1,036 / 1,392 | 267 / 381 | 1.7 s | 1,265 / 7,390 | 355 / 527 | 7.3 s |
| 4 | 1,071 / 1,437 | 256 / 360 | 3.3 s | 1,325 / 5,607 | 351 / 542 | 7.8 s |
| 5 | 1,038 / 1,465 | 245 / 326 | 2.6 s | 1,407 / 16,239 | 363 / 488 | 9.7 s |
| 6 | 1,039 / 1,381 | 253 / 326 | 2.1 s | 1,138 / 1,779 | 333 / 477 | 4.5 s |
| 8 | 1,036 / 1,393 | 243 / 346 | 1.5 s | 1,308 / 2,797 | 307 / 419 | 3.4 s |

Entries took one round longer to commit (p50 about 350 ms against 250), and between them the leader cut no entry
for 7 to 57 s at a time: 20:16:41 to 20:17:08, 20:17:29 to 20:17:50, 20:19:58 to 20:20:25 and 20:22:30 to 20:23:26
(front clock). Commands admitted in a gap waited for it to end, which is the p90, and site c's front filled its 640
handlers and shed in each gap: 384, 1,174, 321, 62, 1,401, 1,239 and 1,355 sheds in the minutes 20:16 to 20:23.

The leader's own measure, from abpoll's 10 s windows, by minute of the load:

| Minute | m7full18: commit p50 / worst p99 ms | entries | commands | per entry | leader confirm p50 ms | append p50 to site 0 / site 1 | m7full19: commit p50 / worst p99 ms | entries | commands | per entry | leader confirm p50 ms | append p50 to site 0 / site 1 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 2 | 1,179 / 2,946 | 132 | 3,455 | 26 | 14 | 234 / 332 | 1,355 / 2,067 | 75 | 2,192 | 29 | 82 | 330 / 316 |
| 3 | 1,184 / 2,389 | 186 | 5,884 | 32 | 18 | 246 / 348 | 1,942 / 22,767 | 75 | 3,223 | 43 | 90 | 363 / 385 |
| 4 | 1,250 / 2,622 | 169 | 6,031 | 36 | 17 | 260 / 357 | 1,663 / 18,849 | 102 | 4,892 | 48 | 92 | 397 / 380 |
| 5 | 1,243 / 8,045 | 162 | 6,033 | 37 | 17 | 249 / 347 | 2,092 / 11,898 | 90 | 4,668 | 52 | 92 | 373 / 383 |
| 6 | 1,178 / 2,090 | 187 | 6,230 | 33 | 16 | 246 / 347 | 1,804 / 17,887 | 93 | 4,534 | 49 | 88 | 379 / 372 |
| 7 | 1,175 / 3,813 | 183 | 6,035 | 33 | 16 | 247 / 331 | 1,710 / 19,036 | 108 | 5,302 | 49 | 87 | 386 / 385 |
| 8 | 1,248 / 5,782 | 172 | 5,980 | 35 | 18 | 243 / 348 | 1,557 / 6,019 | 116 | 5,409 | 47 | 90 | 382 / 396 |
| 10 | 1,187 / 2,185 | 177 | 6,048 | 34 | 17 | 249 / 353 | 1,468 / 4,836 | 143 | 6,637 | 46 | 82 | 364 / 352 |

(Minute 9 of m7full19 holds abpoll's one gap, 20:23:51 to 20:24:31.) Outside the gaps the leader committed about
1,000 commands each 10 s, as m7full18's did; across a minute it committed 3,200 to 5,400 against about 6,000,
because of the gaps. Its own storage confirm ran p50 82 to 92 ms in every minute against m7full18's 14 to 18 ms, five
times slower, and at 20:22:28 to 20:22:29 the leader logged `confirm slow: pending 1000ms` and `sync slow: 2115ms` on
241 statements of 24 KB. Its followers' sends to it waited 2 to 19 s in transit at 20:22:29 to 20:22:59 with the
leader's output gate holding 1,002 to 1,613 transactions, the oldest 13.6 to 24.3 s old: a gate that holds every
outgoing message until the leader's own storage confirms. m7full18's leader (KIX) logged no sync or confirm slow line
during its load.

Site 2's member storage was slow before the load too. Its `/bench_seed` batches, which write one 10,000-row SQLite
transaction each, ran p90 14,542 ms with 47 batches over 8 s, against p90 4,474 and 4,277 ms and 2 batches each on
sites 0 and 1. On m7full12 to m7full18 no site had any batch over 8 s, and the worst p90 over the lowest was 1.68
(m7full14). The gate saw site 2's p50, 2,773 ms, the lowest, and moved the group onto it.

## The candidates the lead named

- **(a) Site 1's voter replaced (`repo:196608#7#f1`): not the cause.** At group creation (19:05:09) the `place` step
  replaced site 1's member seven times looking for one within NEAR_RTT (100 ms) of home 0 and kept the nearest, 108
  ms; m7full16's group did the same once. Site 1 was a follower during the load. The leader's append round trip to it
  ran p50 316 to 396 ms, the same as to site 0 (330 to 397), and a quorum needs either. Site 1's `#7#f1` logged
  `sync slow` and `confirm slow` lines, but at 20:00 to 20:01 during the seed (1 statement, 37 bytes, 1.8 to 2.4 s),
  not during the load.
- **(b) The seed digest split: not the cause.** All three members reached 2,340,000 rows and commit 4,839 to 4,841
  before the load (their `/status` at 20:19Z read applied 4,839, 4,840 and 4,841). The digest covers a member's
  applied index as well as its rows, seedrows reads each site's at the moment that site finished, and site 2 finished
  last, 6 minutes after the others, so the split is the same kind m7full5 and m7full15 showed [inference]. Site 2's
  slow fill is the same storage the leader then ran on, which is the cause below.
- **(c) Smaller entries: no, the reverse.** Commands per entry were 43 to 52 against m7full18's 32 to 37, because
  each gap's commands went into the entries after it. Nothing between `44e8337c` and `f8614211` touches the leader,
  the front or raft: the two merges are `fanout-queue` (`crates/git/src/shard.rs`) and `forward-ends`
  (`workers/site/src/shard.rs`, the pool-shard forward, and the edge's bed route).
- **(d) Admission and the front's bound: an effect.** Admission never set pressure and the leader held at most 245
  client handlers of its 256 (one 10 s window, 20:24). The front's bound of 640 filled in the gaps and shed what came
  then, as it should; the gaps are the leader's.

So the cause is site 2's storage, in bursts, and the gate that chose it [inference that the bursts are the platform's
storage on that colo, HKG for the leader object, and not the code: the same build on m7full18 ran its leader in KIX
with confirm p50 14 to 18 ms].

## The fix: the gate reads the seed's tail

`placementGate` (`tests/m7/wp4/load/plan.mjs`) takes each site's seed batch p90 as well: a site whose p90 is over
twice the lowest site's is slow, whatever its p50, and is never the site the gate moves to. `placement.mjs` passes the
p90s and logs them. On m7full19's numbers the gate now keeps home and leader on site 0 (sites 0 and 1 are within 15%
of each other once site 2 is not the fastest), and on m7full12 to m7full18 it decides as before (the worst ratio
there is 1.68). `tests/m7/wp4/load/cal.test.mjs` holds both, and the new case fails on main's gate.

This is a chain fix for a bed decision: the product's own `home` rule and `STEP_DOWN` are unchanged, and a leader
whose storage stalls this way in production is the `Confirm` trip's case, which did not trip here because its p99
line is over the 82 to 92 ms p50 this storage ran at between bursts.
