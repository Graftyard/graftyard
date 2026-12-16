# BF-62 on graft-m7full17: the cap held the leader, and a git shard queued at CPU under the fanout line

graft-m7full17 (2026-12-16, main `44e8337c`, with `count-open` and OUTCOMES_MAX 8, STOP $160) ran 240 clients at 50
commands a second with the group fronts on and FRONT_WINDOW_MS 50. Placement found sites 0 and 1 slow and moved home
and leader to site 2. The load ran 27 minutes. The leader held: one term for the whole load, and its `/outcomes`
render cost stayed at 0.21 to 0.29 ms a ticket, against m7full16's 3 to 5 ms. The git path did not: site a's first
shard of the busy network queued its validates to about 1,000 while its CPU p99 sat at 0.59 to 0.65, under
`FANOUT_UP`, so k stayed 1 on every shard. The rolling guard stopped the load at 12:38:35Z on "PATCH git/refs p50 10.1
s in 10 min". The chain tore down with an empty read-back at 12:50:40Z, $36.97 at the last read before teardown.

Clocks: chain steps, marks and the polls are on the orb's clock. Site logs and the load's own call samples are on
Cloudflare's clock, about 80 s behind the orb's (the guard's mark at 12:38:35Z names a member-clock window ending
12:37:15.6Z).

## The row

| Step | Orb clock |
| --- | --- |
| Chain start, main `44e8337c` | 10:44:18Z |
| `users` done, seed rows start | 11:57:46Z |
| Seed end, 2,340,000 rows, about 7.02 GB a member, `equal: true` | 12:10:14Z |
| Placement: p50s 3,206 / 3,238 / 2,701 ms; sites 0 and 1 slow; home and leader moved to site 2 | 12:10:43Z |
| Load start, at $23.67, 240 of 240 clients | 12:11:30Z |
| GUARD: PATCH git/refs p50 10,067 ms over 4,001, answered 97.6% of 46,767, 0 leader changes | 12:38:35Z |
| Load exit 10 | 12:46:33Z |
| Teardown done, empty read-back, $36.97 at the last read | 12:50:40Z |

The load step's own count, at its exit: 69,776 commands, $12.92 of load, $0.1852 per 1,000 commands. 7,862 merges
answered 409 "Base branch was modified", which the load counts as answered. 1,546 `PATCH` calls timed out at the
client. 1,780 calls answered 503, 1,774 of them the group front's shed. The halfcheck did not run, because the guard's
exit took the chain straight to teardown.

## The leader held: one term, and `/outcomes` flat

The leader stayed on site 2 in term 3 from the load's start to its end, with commit p50 1.2 to 1.5 s, at most 19
handlers open, and admission pressure never set. The leader's `/outcomes` invocations, from Workers Observability by
Cloudflare's minute:

| Minutes | Calls a minute | CPU ms p50 / p90 / max | ms a ticket |
| --- | --- | --- | --- |
| 12:12 to 12:21 | 297 to 721 | 1 to 2 / 4 to 5 / 25 to 47 | 0.23 to 0.29 |
| 12:22 | 480 | 2 / 6 / 264 | 0.67 |
| 12:23 to 12:37 | 291 to 614 | 1 to 2 / 4 to 5 / 21 to 52 | 0.21 to 0.28 |
| 12:38 to 12:39, after the guard | 208 to 239 | 2 / 5 to 6 / 26 to 31 | 0.32 to 0.42 |

m7full16 rendered about 0.6 ms a ticket at its start and 3 to 5 ms after 06:05, and its largest calls held its
isolate 0.6 to 1.5 s. Here no minute under load passed 0.37 ms a ticket except 12:22, which is one 264 ms call. The
two minutes after the guard drained 2,106 and 1,653 tickets, where each call's fixed cost weighs more.

The leader stalled three times without a switch:

| Stall (orb clock) | Leader | Nearest archive scan line (Cloudflare's clock) |
| --- | --- | --- |
| 12:15:08 | commit p50 8.4 s | 3.4 MB at 12:15:22 |
| 12:24:29 to 12:24:39 | 22.6 s, then no commits | 16.5 MB at 12:24:25 |
| 12:36:49 to 12:36:59 | no commits, then 16.8 s | 40.1 MB at 12:36:30 |

The leader's `archive scans stored 2..=N` line grew from 0.4 MB at 12:11 to 50.3 MB at 12:41, one a minute. It is a
diagnostic `SUM(length(row))` over the stored log above the last archive, which reads index pages and not the row
blobs: 5.5 to 6.8 ms at this row's 8,630 rows and 51.8 MB on a scratch SQLite log [measured]. The leader's alarms
within 3 s of each line from 12:21 to 12:40 took 0 to 22 ms of CPU [measured, Workers Observability], and 2 of about
24 lines over 5 MB fall next to a stall. The lines did not cause the stalls (`decisions/DECISIONS.md`,
"`fanout-queue`", the archive's scan line).

## Site c's front never pinned

Site c's front, the leader's, held 23 to 594 open outside the stalls and touched its bound of 640 once, at 12:24 in
the second stall. It shed 1,774 in all, 1,415 of them in that minute. Its wasm memory peaked at 22.2 MB.

## A git shard queued at CPU under the line

Site a's first shard of the network (`818bdc5c`), from the 5-minute probe (`/_bed/shard_status`, the shard's `/procs`,
and Workers Observability over the 5 minutes before each probe):

| Probe (orb clock) | Queue | CPU p99 | `/validate` n | wall p50 / p90 ms | Running git processes |
| --- | --- | --- | --- | --- | --- |
| 12:16 | 1 | 0.62 | 896 | 47 / 648 | none |
| 12:22 | 32 | 0.59 | 6,559 | 235 / 1,190 | none |
| 12:30 | 692 | 0.65 | 5,811 | 4,453 / 16,651 | `index-pack` |
| 12:33 | 1,012 | 0.60 | 5,785 | 23,872 / 51,303 | none |
| 12:36 | 992 | 0.62 | 4,504 | 63,053 / 118,274 | none |
| 12:39 | 991 | 0.62 | 3,999 | 73,912 / 118,744 | none |

Sites b's and c's first shards held p50 0.6 to 2.2 s. k was 1 on every shard and no pool shard was granted:
`fanout` steps only on CPU above 0.75, and m7full16's shard 0, at 0.88 to 0.98, stepped k from 1 to 7.

What held the queue:

- **Not lock wait.** Every sampled REST ref write's `v_lock_wait` was 0 ms, and a validate holds the network's lock
  shared.
- **Not catch-up or maintenance.** No repack or catch-up ran at any probe, `deferred_s` was 0, and `/catchup` took p50
  1.0 to 1.5 s about 20 times in 5 minutes.
- **The validate slots.** The queue counts each client validate from arrival to answer, ahead of
  `validateAdmission`'s 8 slots on a 4-vCPU shard. A REST ref write's validate runs `rev-list`, `cat-file` and
  `merge-base` per update, mostly waiting on the disk, and its wall in the shard object went from about 0.5 s at 12:12
  to 1.2 to 5.7 s at 12:21 to 12:24. The slots are per shard, so a step to k 2 gives the network another 8 on another
  disk [inference].

The edge's REST ref writes went from a total p50 of 4.1 s to 8.0 s, p90 95 s, with 59 to 78 validates over budget a
probe from 12:30. `PATCH git/refs` p50, the guard's rolling 10-minute window by minute: 5.49 s at 12:22, 5.84 at
12:26, 6.39 at 12:28, 6.96 at 12:30, 7.71 at 12:32, 8.45 at 12:34, 9.04 at 12:36 and 10.07 at 12:38, against
m7full16's 3.3 to 3.7 s in its first 20 minutes.

## What changes next

`fanout-queue` (`decisions/DECISIONS.md`): `fanout` counts a warm site's load as high on validates queued per shard
over FANOUT_QUEUE (64 [guess]) as well as CPU over `FANOUT_UP`, and steps k by one on it after `FANOUT_UP_FOR`. The
step down reads CPU only. At 64 the busy shard would have crossed at about 12:25 and stepped at about 12:28. The next
row runs with it and OUTCOMES_MAX 8; a row that fails on git queueing again stops the series.
