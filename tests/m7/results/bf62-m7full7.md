# BF-62 on graft-m7full7: the leader's reads per comment grew with each issue's comments

graft-m7full7 (2026-12-15, main `6cafdbfc`, STOP $150) moved home and leader to its fastest site and still stopped. The
rolling guard fired at 03:18:00Z at 84.7% answered over 10 minutes, with no leader change. The commits its polls
counted held near 6,400 a minute through 03:11 and fell to about 3,000 a minute from 03:13. Its SQL fold reads per applied event rose
every minute, from 18 to 101, while memo hits per event held at about 17. The cause was the REST comment's 201: it
listed every comment of the issue to find the new one (`decisions/DECISIONS.md`, "`comment-by-id`"). The chain tore
down with an empty read-back at 03:28:00Z, $29.86 at the last read before teardown.

## The row

| Step | Orb clock |
| --- | --- |
| Chain start | 01:52:20Z |
| Site day | 01:55:22Z |
| `users` done, 960 joined | 02:49:32Z |
| Seed end, about 7.09 GB a member | 03:01:58Z |
| Placement: p50s 3,218 / 2,405 / 2,901 ms; home and leader moved from site 0 to site 1 (term 3) | 03:02:08Z |
| Load start, at $23.25 | 03:02:55Z |
| Early abort passed: answered 95.3% at 10 minutes | 03:13:52Z |
| GUARD: answered 84.7% over 10 minutes, no leader change | 03:18:00Z |
| Load step exit 10 (38,943 commands, $5.70 of load) | 03:23:51Z |
| Teardown done, empty read-back | 03:28:00Z |

## The leader's reads per event grew every minute

The leader's `/stats` (abpoll, every 10 s with `reset=1`), by minute: the commits its six polls counted, and its
`foldReads` SQL reads and memo hits per event applied.

| Minute | Commits in the minute's polls | SQL reads / event | Memo hits / event |
| --- | --- | --- | --- |
| 03:05 | 4,491 (partial) | 18 | 18 |
| 03:06 | 6,233 | 21 | 17 |
| 03:07 | 6,476 | 26 | 17 |
| 03:08 | 6,401 | 32 | 17 |
| 03:10 | 6,409 | 44 | 18 |
| 03:11 | 6,345 | 49 | 17 |
| 03:12 | 4,699 | 56 | 16 |
| 03:13 | 3,548 | 71 | 17 |
| 03:14 | 3,213 | 87 | 18 |
| 03:16 | 2,826 | 94 | 17 |
| 03:17 | 2,951 | 101 | 17 |

Minutes 03:09 and 03:15 are left out: a slow poll in each cut its count. graft-m7full6 shows the same climb on its own leader, 17
to 53 SQL reads per event over 9 minutes at about 16 memo hits.

Hits per event held flat while SQL reads per event climbed. A read memo that filled and refused would show hits
falling and SQL reads levelling off. A read that grows with history matches what the row shows.

## The read that grew

The load posts 70% comments, spread over 196 seeded issues: 23,654 answered comments by minute 14, about 120 an issue.
`rest::issue_comment_created` rendered each 201 by listing the issue's comments (`Repo::comments_of`) and taking the
new one. That list reads every `comment_by_issue` mark and every comment row of the issue. Natively, one 201 read 4,
104, 204, 304 and 404 metadata rows at 2, 102, 202, 302 and 402 comments. GraphQL `addComment`'s `commentEdge` and an
`issue_comment` webhook's `comment` did the same.

The memo could not absorb it: the transaction after each entry drops the memo, and each 201 reads a longer list.

## The bed shows the same decay, and the fix removes it

`tests/m7/wp4/load/fullbed.sh` at 20 a second for 20 minutes (96 users, 8 issues, 60 MB a member, no split), with
`tests/m7/wp4/load/memopoll.mjs` reading every voter's `foldReads` each minute. The leader's per-minute numbers:

| Minute | main: commits | main: SQL / event | main: memo hits / event | main: refused for room / event | `comment-by-id`: commits | `comment-by-id`: SQL / event | `comment-by-id`: memo hits / event | `comment-by-id`: refused / event |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 2 | 703 | 71 | 42 | 0 | 738 | 9.8 | 15.0 | 0 |
| 4 | 704 | 205 | 82 | 2 | 663 | 9.6 | 14.5 | 0 |
| 6 | 626 | 358 | 98 | 74 | 630 | 9.5 | 14.7 | 0 |
| 8 | 565 | 484 | 129 | 193 | 639 | 9.4 | 14.7 | 0 |
| 10 | 519 | 588 | 149 | 291 | 615 | 9.3 | 14.5 | 0 |
| 12 | 522 | 710 | 158 | 324 | 508 | 9.7 | 14.9 | 0 |
| 14 | 551 | 836 | 164 | 434 | 674 | 9.6 | 14.4 | 0 |
| 16 | 546 | 1,034 | 131 | 646 | 643 | 9.7 | 14.8 | 0 |
| 18 | 524 | 1,165 | 127 | 823 | 625 | 9.5 | 14.9 | 0 |
| 20 | 530 | 1,234 | 172 | 827 | 656 | 9.4 | 14.8 | 0 |

- **On main the reads per event grow every minute,** as on graft-m7full7, and the leader's commits fall from about 700
  to about 520 a minute.
- **The memo filled only on main.** Its metadata memo reached `MEMO_ROWS` (4,096 rows) in some samples, and the reads
  it had no room for rose to 827 an event. Each one came from the scan: by the end the bed's 8 issues held about 1,400
  comments each, so one 201's list was larger than the whole memo. With `comment-by-id` the memo never held more than 15 metadata rows, so it
  never refused a read, and `MEMO_ROWS` and `MEMO_ISOLATE_BYTES` stay as they are.
- **With `comment-by-id` the reads per event stay flat** at 9.3 to 9.8 for 20 minutes, and commits hold at 501 to
  738 a minute (mean about 630). The two lowest minutes recovered in the next.
- **The bed offers about 11 commands a second, not 20.** Its six clients' 72 slots, at a comment p50 of 3.2 to 3.7
  s, cap what they send (`sentPerS` 10.6 on main, 11.9 with the fix), so this bed measures reads per event, not the
  hosted leader's ceiling. The reads per event do not depend on the rate.
- **The bed's wasm memory grows on both arms,** from 81 to about 220 MB over 20 minutes. All three sites share one
  local workerd here, and graft-m7full7's hosted leader held at 56 MB, so this is the bed, not the fold.

## What follows

`comment-by-id` reads the new comment's mark and row: a fixed two reads, whatever the issue holds. It is shared code
with no format, so the next row's site day carries it to the members and its edge deploy to the edge. The next 50/s
row runs on it at 00:00Z on 12-16 under the standing approval.
