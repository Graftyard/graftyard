# BF-62 on graft-m7full16: the leader's `/outcomes` renders held it past its commits, and the guard stopped the load on five leader changes

graft-m7full16 (2026-12-16, main `6b02dfb3`, with `front-outcomes` and `detail-fanout`, STOP $160) ran 240 clients at
50 commands a second with the group fronts on and FRONT_WINDOW_MS 50. Placement found sites 0 and 2 slow and moved
home and leader to site 1. The load ran 35 minutes. The git path held: no REST ref write timed out on a first shard's
queue, as they did on m7full15. The leader did not hold: from 06:11 (Cloudflare's clock) its largest `/outcomes`
invocations took 0.6 to 1.5 s of CPU each, rendering 3 to 5 ms a reply, and its storage confirms and commits waited
behind them. The leader changed seven times in 26 minutes, and the rolling guard stopped the load at 06:27:12Z on "5
leader changes in 10 min". The chain tore down with an empty read-back at 06:42:51Z, $41.42 at the last read before
teardown.

Clocks: chain steps, marks and the polls are on the orb's clock. Site logs, member rows and the load's own call
samples are on Cloudflare's clock, about 81 s behind the orb's (the guard's mark at 06:27:12Z names a member-clock
window ending 06:25:49.8Z). Each time below names its clock where the two could be confused.

## The row

| Step | Orb clock |
| --- | --- |
| Chain start, main `6b02dfb3` | 04:30:41Z |
| `users` done, seed rows start | 04:58:14Z |
| Seed end, 2,340,000 rows, about 7.02 GB a member, `equal: true` | 05:51:03Z |
| Placement: p50s 2,799 / 2,291 / 2,756 ms; sites 0 and 2 slow; home and leader moved to site 1 | 05:51:14Z |
| Load start, at $23.17, 240 of 240 clients | 05:51:58Z |
| Terms 3 to 9 (Cloudflare's clock: 05:49:52, 06:00:19, 06:20:21, 06:21:23, 06:21:38, 06:23:53, 06:25:45) | |
| GUARD: 5 leader changes in 10 min, answered 94.6% of 59,864 in the window, PATCH p50 7,067 ms | 06:27:12Z |
| Load exit 10 | 06:34:56Z |
| Teardown done, empty read-back, $41.42 at the last read | 06:42:51Z |

The load step's own count, at its exit: 99,668 commands, $17.47 of load, $0.1753 per 1,000 commands. 12,731 merges
answered 409 "Base branch was modified", which the load counts as answered. 3,798 calls answered 503: 3,092 shed (the
group front's or the leader's), 493 unanswered, 132 noLeader, 81 other. The halfcheck did not run, because the guard's
exit took the chain straight to teardown.

## The git path held

`detail-fanout` moved the REST ref writes off the first shard's queue (`decisions/DECISIONS.md`, "`detail-fanout`").
From Workers Observability over the whole load:

- Site a's first shard of the busy network kept 28,312 detail validates and forwarded 18,746; site b's kept 20,769 and
  forwarded 13,202; site c's took 9,755.
- Of 31,948 forwards, 2 answered 503 and none 409. 8,374 logged status 0. The probe read no write sent back
  (`back_share` 0.0) and site 0's container queue at 13 to 18, against 846 to 925 on m7full15.
- No call timed out at 120 s on the git path.

`PATCH git/refs` p50 still rose with the leader changes. From the load's own call samples, by when the call was sent:

| Load minutes | Answered | PATCH git/refs p50 ms |
| --- | --- | --- |
| 05:50 | 100.0% | 3,273 |
| 05:55 | 99.9% | 3,705 |
| 06:00 | 99.1% | 3,501 |
| 06:05 | 100.0% | 3,670 |
| 06:10 | 100.0% | 5,280 |
| 06:15 | 99.9% | 6,349 |
| 06:20 | 88.7% | 8,693 |
| 06:25 | 95.8% | 9,498 |

A `PATCH` is a validate and a commit, and its commit waits on the same leader as every other write. The row's logs
do not split a `PATCH`'s time between its pool shard's catch-up and its commit, so how much of the rise is F364's
catch-up wait is not settled (`decisions/OPEN-QUESTIONS.md`, F364).

## The leader's `/outcomes` invocations held its isolate past a second

All times in this section are on Cloudflare's clock.

Measured:

- The front sent each held answer's older tickets in `/outcomes` calls of up to 64. Per minute on the leading site,
  from the fronts' `frontOutcomes` lines and the leader's `/outcomes` invocations:

| Minute | Leader | Older tickets a held answer, p50 / p90 / max | Tickets a `/outcomes` call | Largest `/outcomes` CPU ms | `/outcomes` CPU s a minute |
| --- | --- | --- | --- | --- | --- |
| 05:53 | site 1 | 14 / 52 / 91 | 3.5 | 34 | 1.0 |
| 05:57 | site 1 | 19 / 64 / 103 | 3.7 | 48 | 2.1 |
| 06:01 | site 0 | 6 / 38 / 103 | 3.2 | 151 | 2.0 |
| 06:05 | site 0 | 8 / 26 / 114 | 2.8 | 217 | 3.7 |
| 06:09 | site 0 | 16 / 56 / 116 | 4.7 | 390 | 8.1 |
| 06:10 | site 0 | 14 / 58 / 115 | 4.7 | 597 | 11.1 |
| 06:11 | site 0 | 20 / 144 / 291 | 10.4 | 1,077 | 15.1 |
| 06:14 | site 0 | 56 / 193 / 289 | 9.8 | 1,230 | 18.2 |
| 06:17 | site 0 | 79 / 212 / 262 | 11.0 | 733 | 17.4 |
| 06:20 | site 0 | 16 / 308 / 330 | 16.6 | 1,529 | 7.7 |
| 06:22 | site 1 | 165 / 303 / 441 | 10.2 | 1,541 | 17.0 |
| 06:24 | site 0 | 22 / 216 / 631 | 10.0 | 1,413 | 12.8 |

- CPU per ticket rendered rose from about 0.6 ms at 05:53 to 3 to 5 ms after 06:05.
- The leader's storage confirms held p50 13 to 43 ms in every minute, but their max went from 85 to 315 ms before
  06:11 to 1.0 to 2.0 s in most minutes after, and its slow-sync lines went from 0 to 5 to 14 a minute. The pages
  each commit writes did not grow over the run (`decisions/OPEN-QUESTIONS.md`, F365), so the write side is not the
  cause.
- StepDowns: site a on CommitErrors at 06:15:22, 06:20:12 and 06:24:06, and on LoopLag at 06:25:19; site b on
  CommitErrors at 06:00:00 and 06:22:32. Term 7 began after `TransferStarted { why: Home }` at 06:21:37.8.

Inferred:

- The leader's render grew with the open pull requests. A pull request's 201 renders the repository's
  `full-repository`, whose `open_issues_count` read every open issue and pull request's `issue_order` row, so its cost
  grew with them, about 4,700 a load since not every pull request merges. Natively the 201 went from 363 to 940 µs as
  open items went from 276 to 3,476; a comment's and a release's render held at 64 µs (`decisions/DECISIONS.md`,
  "`count-open`").
- A `/outcomes` call renders every reply it carries in one invocation. At 64 tickets and 3 to 5 ms each, one call
  held the isolate's one thread up to 1.5 s, and the leader's own inputs, its confirms among them, waited behind it.
  The commit errors and loop lag that stepped it down fit that wait. The front's tickets a call doubled at 06:11
  because each held answer found more older tickets once the leader was slower, so the hold fed itself.

## The front's residence tracked the leader's commits until the leader slowed

From the fronts' `frontResidence` lines (done minus admit, and done minus the entry's `commitAt`), per 5 minutes on
Cloudflare's clock:

| Window | Front | Lines | Residence p50 / p90 ms | Commit to done p50 / p90 ms |
| --- | --- | --- | --- | --- |
| 05:50 | site b | 11,601 | 1,204 / 2,504 | 229 / 1,286 |
| 05:55 | site b | 26,041 | 1,273 / 2,698 | 288 / 1,338 |
| 06:00 | site a | 24,976 | 980 / 1,417 | 162 / 389 |
| 06:05 | site a | 16,895 | 1,065 / 1,575 | 188 / 489 |

The pulled front logs end at 06:10, before the leader slowed. The commit-to-done p50 of 162 to 288 ms is the figure
the cap must keep (`decisions/DECISIONS.md`, "`front-outcomes`").

## The cap and the count on the front bed

At $0, on a fullbed seeded with 40,000 rows (`tests/m7/wp4/load/fullbed.sh`, KEEP=1) with `tests/frontbed/run.sh up`,
the site built from this branch (`count-open` in), and each front's script swapped between three builds of
`workers/groupfront`: OUTCOMES_MAX 8 (this branch), 16, and 64 (main `6b02dfb3`). Each arm is one
`tests/frontbed/held.mjs` run, 700 comment POSTs over 20 s with the leader's apply slowed (`disk=a24000-26000`), as
`front-outcomes` measured. The builds ran in turn on the one bed. Commit to done runs from the earliest `commitAt` the
front saw for the command's entry or a later one to its `doneAt`. The leader's time per `/outcomes` call came from a
scratch log line around the handler (wall ms on the member's clock, its `done` awaits included), not kept [measured]:

| Arm | OUTCOMES_MAX | Older tickets a held answer, p50 / max | `/outcomes` calls | Tickets a call | Largest call ms | Commit to done p50 / p90 ms |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | 8 | 54 / 118 | 57 | 7.5 | 2 | 1,943 / 7,561 |
| 2 | 8 | 89 / 160 | 72 | 7.7 | 7 | 3,921 / 7,958 |
| 3 | 8 | 43 / 151 | 46 | 7.7 | 2 | 901 / 3,428 |
| 4 | 8 | 62 / 108 | 29 | 7.7 | 4 | 915 / 1,218 |
| 5 | 8 | 94 / 150 | 55 | 7.7 | 2 | 2,828 / 7,621 |
| 6 | 16 | 53 / 123 | 23 | 14.2 | 3 | 1,537 / 7,581 |
| 7 | 64 | 60 / 152 | 9 | 38.2 | 13 | 1,271 / 5,231 |
| 8 | 64 | 55 / 135 | 11 | 46.4 | 13 | 2,426 / 5,760 |
| 9 | 64 | 59 / 153 | 11 | 46.5 | 11 | 2,864 / 5,194 |
| 10 | 64 | 51 / 61 | 4 | 38.2 | 11 | 569 / 3,797 |
| 11 | 64 | 49 / 112 | 9 | 46.7 | 11 | 2,365 / 3,723 |

Five more arms are left out: one where no held answer found an older ticket, two with one or two held answers, one
where no POST was acked, and one where the leader moved mid-arm.

- **The leader's hold.** The largest `/outcomes` call held the leader 2 to 7 ms at 8 and 10 to 13 ms at 64. The bed
  renders 0.16 to 0.21 ms a ticket in every arm, so it shows the cap's effect only in proportion: at graft-m7full16's
  3 to 5 ms a ticket, 8 tickets is 24 to 40 ms, against 0.2 to 0.3 s for a 64-ticket call. With `count-open` the
  hosted cost should fall back toward the 0.6 ms a ticket the row showed before 06:05 [inference].
- **The front.** Commit to done p50 had a median of 1,943 ms over the five arms at 8 and 2,365 ms over the five at 64,
  inside each other's spread (901 to 3,921 and 569 to 2,864). The p90 was higher at 8: a median of 7,561 ms against
  5,194, with three of the five arms at 8 past 7.5 s and none at 64 past 5.8 s. At 8 a held answer sends about six
  times as many calls at once, and the bed does not show which of their waits makes the tail. 0 early in every arm.

The leaderprof bed (`tests/leaderprof/bed`, the member's own `tier.rs` on real SQLite in local workerd) measured the
render apart, with its pull requests rendered as `PullCreated` in a scratch change: a 201 cost 0.71 to 1.48 ms on main
as open pull requests went from 301 to 3,901, and 0.56 to 0.72 ms with `count-open` at every size
(`decisions/DECISIONS.md`, "`count-open`").

## What changes next

`front-outcomes`, amended: OUTCOMES_MAX is 8, so a `/outcomes` call holds the leader about 40 ms at the worst per-ticket
cost the row saw. `count-open`: `open_issues_count` counts the open items in one `COUNT(*)` over the primary key's
range instead of reading them, so a pull request's 201 costs the same at 300 and 3,900 open pull requests. m7full17
measures both: the leader's largest `/outcomes` CPU and its render cost per ticket over the load, against this row's.

Open question F365: FTS5 automerge. The pagebed shows each leader commit that runs an automerge of the comment index
writes about 900 pages, about 8 in every 500 commits, flat over 13,000 entries. Whether that costs a hosted `sync()`
enough to matter is not settled.
