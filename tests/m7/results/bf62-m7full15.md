# BF-62 on graft-m7full15: every REST ref write queued on one git container, and the PATCH guard stopped the load at 50 minutes

graft-m7full15 (2026-12-16, main `5365c81c`, with `front-outcomes`, STOP $160) ran 240 clients at 50 commands a
second with the group fronts on and FRONT_WINDOW_MS 50. It seeded with site 1's digest split from the other two, kept
home and leader on site 0, and loaded for 50 minutes. The leader moved twice near minute 8 (site 0 to site 2 for about
25 s, then back), which cost about 900 503s and did not stop the row. The rolling guard stopped the load at 02:46:42Z
on "PATCH git/refs p50 10.1 s in 10 min". From 02:18 the REST ref writes timed out at 120 s, because each one waited
in the queue of site a's first git shard, which validated it on its own container while six pool shards sat at under
1 s. The fronts did what `front-outcomes` set out to do: a call's time in site a's front stayed within about 0.5 s of
the leader's commit time. The chain tore down with an empty read-back at 03:05:33Z, $47.31 at the last read before
teardown.

Clocks: chain steps, marks and the polls are on the orb's clock. Site logs, member rows and the load's own call
samples are on Cloudflare's clock, which ran 80.9 s behind the orb (the A/B poll's offset line; the guard's mark at
02:46:42Z names a member-clock window ending 02:45:20.8Z). Each time below names its clock where the two could be
confused.

## The row

| Step | Orb clock |
| --- | --- |
| Chain start, main `5365c81c` | 00:29:44Z |
| `users` done, seed rows start | 01:39:46Z |
| Seed end, 2,340,000 rows, about 7.02 GB a member, `equal: false` | 01:55:09Z |
| Placement: p50s 3,374 / 3,998 / 3,160 ms; site 1 slow, no move; leader site 0, term 2 | 01:55:12Z |
| Load start, at $23.49, 240 of 240 clients | 01:56:09Z |
| Term 3, site 2 (02:04:11.3Z on the member clock) | about 02:05:32Z |
| Term 4, site 0 again (02:04:36.0Z on the member clock) | about 02:05:57Z |
| GUARD: PATCH git/refs p50 10.1 s in 10 min, answered 90.9% of 48,657 in the window | 02:46:42Z |
| Load exit 10 | 02:54:51Z |
| Teardown done, empty read-back, $47.31 at the last read | 03:05:33Z |

The load step's own count, at its exit: 275,151 calls, 143,688 commands, $23.34 of load, $0.1624 per 1,000
commands. 9,419 calls failed on the client's timeout: patch 5,245, ref 3,347, commit 586, tree 241. 1,076 were 503s:
588 shed, 284 unanswered, 45 noLeader, 159 other. 12,797 merges answered 409 "Base branch was modified", which the
load counts as answered. The halfcheck did not run, because the guard's exit took the chain straight to teardown.

## Site 1's seed digest split from row 2,210,000, and the load read no difference

Seedrows compares each member's digest of every 10,000-row chunk. Sites 0 and 2 matched on all 234 chunks and on the
final digest. Site 1 matched them through the chunk at row 2,200,000 and differed on all 13 chunks from 2,210,000 to
2,330,000, so its final digest differs too. Site 1 was also the slowest to fill: it wrote row 2,300,000 at 01:54:56Z,
14 s before seedrows read the digests, against 01:52:41Z on site 0, so the split may be a read of a member still
filling [inference]. The row loaded normally: no read or commit in the load named a difference.

## Every REST ref write queued on site a's first git shard

The answered share held at 100% for the first 20 minutes and then fell on git timeouts. From the load's own call
samples (Cloudflare's clock, by when the call was sent):

| Load minutes | Calls | Timed out at 120 s | Answered | PATCH git/refs p50 ms | Timeouts by kind |
| --- | --- | --- | --- | --- | --- |
| 02:00 | 30,000 | 0 | 100.0% | 3,881 | |
| 02:05 | 32,847 | 0 | 100.0% | 4,684 | |
| 02:10 | 31,554 | 0 | 100.0% | 6,886 | |
| 02:15 | 29,273 | 307 | 99.0% | 8,706 | patch 307 |
| 02:20 | 28,685 | 1,261 | 95.6% | 8,594 | patch 1,261 |
| 02:25 | 27,133 | 1,751 | 93.5% | 7,475 | patch 1,212, ref 416, commit 86, tree 37 |
| 02:30 | 25,033 | 1,799 | 92.8% | 6,451 | ref 817, patch 798, commit 124, tree 60 |
| 02:35 | 24,344 | 1,900 | 92.2% | 8,521 | ref 869, patch 797, commit 167, tree 67 |
| 02:40 | 23,302 | 2,175 | 90.7% | 11,345 | ref 1,152, patch 761, commit 193, tree 69 |

The first timeouts were PATCH calls sent at 02:18. POST git/refs, git/commits and git/trees followed from 02:25. On
the orb clock, the guard's 10-minute answered share fell from 99.8% at 02:21 to 99.5% at 02:22 and 90.9% at 02:46.

The live probes and Workers Observability put the wait in one place. Site 0's first shard, the GitShard object on
site a, reported a container queue_depth of 846 at 02:36Z and 925 at 02:46Z (orb clock). Its `/validate` wall time
was p50 117.1 to 118.7 s over every probe window from 02:42 to 02:52, p90 about 118.9 s, max 122.2 s, at 247 to 4,332
calls a window. In the same windows site a's six pool shards ran `/validate` at p50 0.43 to 0.96 s and site b's at
about 0.5 s. The container was not slow on packs: it held 174 packs at 02:36 and 32 and 63 after repacks, and
maintenance deferred at most 524 s in all. Validates that named `detailn` and no `trailer` waited about 118 s; those
with a trailer had p50 235 ms.

The site logs show the queue building. On site a's first shard, the detail-only validates' p50 went from 152 ms at
01:57 to 1.0 s at 02:01, 6.2 s in the minute after the election and 3.6 s at 02:06, then 1.0 to 1.7 s at 02:07 and
02:08, where the pulled site a log ends. Site b's first shard took 19,852 detail-only validates on its own container
in the run and kept up: p50 0.53 s in 02:00 to 02:09, 1.07 s in 02:10 to 02:19, and 1.37 to 1.44 s from 02:20 to the
end, against 0.10 to 0.19 s for its validates with a trailer. Why site a's container fell behind and site b's did
not is not settled by these logs.

The cause of the routing is in the code. The site shard's `/validate` fan-out (`workers/site/src/shard.rs`) forwards
a validate to a pool shard only when its URL carries `trailer`, which it uses as the push id for the rendezvous. The
edge's `validate_url` (`workers/edge/src/lib.rs`) adds `trailer` only from the last 20 bytes of a non-empty pack. A
REST ref write (POST, PATCH or DELETE git/refs) sends detail lines and no pack, so every one of them ran on the first
shard's container, in that container's one queue.

A scratch Go test on main's container since the row found a second cost on that path. With disk=1, the container's
`behind()` (`containers/git/server/main.go`) holds any detail-only write whose new tip reaches a commit that no named
ref reaches. A PATCH that moves a branch to the commit `POST git/commits` just made is exactly that, so every such
PATCH is held for a catch-up and runs on the container twice. Creates at main and deletes are not held.

## Term 2 lost its followers to edge reports during a 2 s storage stall, and term 3 went back home after 25 s

All times in this section are on the member clock.

Measured:

- Site 0's storage confirms stalled. Its entry confirms ran 16 to 302 ms from 02:01 to 02:03:40, then entry 6107 (103
  commands, 11 KB) took 1,876 ms at 02:03:53, 6108 took 1,231 ms, and entry 6118, an 86-byte entry with no command,
  took 2,016 ms at 02:04:04. Site a logged "confirm slow: pending 1000ms" at 02:03:48. Sites b and c logged slow
  `/raft` inputs with 1.1 to 1.6 s transit at 02:03:4x and 02:03:5x.
- The leader's commit index slowed from about 3 entries a second (6,057 at 02:03:34, 6,089 at 02:03:44) to 1 to 2
  (6,107 at 02:03:54, 6,117 at 02:04:03, 6,126 at 02:04:09).
- Site 0 tripped STEP_DOWN on CommitErrors at 02:03:56 and held (`to` none): it did not step down by its own rule.
- The edges' lookups missed site 0 and sent `suspect` reports. Sites 1 and 2 logged 114 and 156 reports about site 0
  in term 2 from 02:03:54 to 02:04:19. The evidence poll read one reporting colo on both followers at 02:03:54 and two
  at 02:04:04, with `withholdUntil` 02:04:24 to 02:04:25. Both followers' promise to site 0 ran to 02:04:08 and was not
  renewed.
- Site 2's report at 02:04:09.2 started a pre-vote for term 3. Site 1 refused it as LogBehind (site 2's last index
  6,125, site 1's 6,126) and site 0 as Leader; the campaign ended lost at 02:04:10.45. The next report started another
  at 02:04:10.96 with last index 6,127. Site 1 granted the pre-vote and the vote, site 0 refused both, and site 2 won
  at 02:04:11.282 and committed 6,128 at 02:04:11.442. Site 0 became a follower at 02:04:11.457.
- Site 1 answered `mayNotLead` to its reports at 02:04:09 and never started a campaign.
- Term 3 ran from 02:04:11.3 to 02:04:36.0, 24.7 s. At its start site 2 had 126 of 266 client handlers open and 125
  commands queued for admission; 10 s later 7 open and 6 queued; 20 s later 3 and 2. Its entry confirms in the term
  were p50 7 ms, max 20 ms.
- At 02:04:35.476 site 2 logged `TransferStarted { to: SiteId(0), why: Home }`. Site 0 asked for votes in term 4 at
  02:04:35.885, sites 1 and 2 granted, and it won at 02:04:36.033 and committed 6,206 at 02:04:36.104. Site 0 led term
  4 to the end of the load. It tripped STEP_DOWN three more times (LoopLag at 02:18:11, CommitErrors at 02:19:59 and
  02:28:25) and held each time.

Inferred:

- Term 2 ended because the followers withheld their promises, not because site 0 judged itself sick. The 1.2 to 2.0 s
  confirm stalls let edge calls to site 0 miss CALL_DEADLINE, and the misses became reports from two colos. A report
  counts only when the follower has seen no progress from its leader for CALL_DEADLINE (`progress-suspect`), which
  stalls that long fit. Once the promise lapsed at 02:04:08, a report started site 2's campaign. Why site 0's storage
  stalled is not known.
- Site 1 most likely did not campaign because its own storage looked slow to the `storage_slow` rule, which answers
  `mayNotLead` to a campaign against a leader that appended within CAMPAIGN_DEADLINE. Site 1 was the slow site at
  placement (p50 3,998 ms). The verdict alone does not rule out the drain and no-lead bars, which answer the same.
- Term 3 lasted 25 s because of the move-home rule (`maybe_hand_off` in `crates/raft/src/member/health.rs`). Site 0
  is the group's home, so a leader elsewhere transfers back once home may lead and is caught up, has answered
  HOME_CALLS (5) calls in the window with none failed, the leader has led for one STEP_DOWN window (10 s), and the
  leader is quiet (no command admitted in the window found more than HOME_QUIET_QUEUE, 16, queued). Site 2's own
  suspect bar on site 0 kept home out of `may_lead_target` until about 02:04:25.4, and its admission queue of 125 at
  the term's start kept it from being quiet for about 10 s after the queue drained. The transfer at 02:04:35.5 fits
  the quiet rule clearing last, but the logs do not show which condition cleared last.

The switch cost the load 912 503s, sent from 02:03:40 to 02:04:40, of the run's 1,076.

## Site c's front filled because the edges moved to it in one step, with their calls still held on site a's

Site c's front, from `/front/stats` every 30 s (orb clock, member clock in brackets):

| Poll | Open | High | Shed so far | `wasmMemMb` |
| --- | --- | --- | --- | --- |
| 02:05:10 (02:03:49) | 0 | 0 | 0 | 1.31 |
| 02:05:41 (02:04:20) | 485 | 485 | 0 | 11.73 |
| 02:06:11 (02:04:50) | 532 | 640 | 454 | 15.79 |
| 02:06:42 (02:05:21) | 157 | 640 | 454 | 15.79 |
| 02:07:13 (02:05:52) | 0 | 0 | 0 | 15.79 |

At 640 open, 15.79 MB is about 22.6 KB a held call above the idle 1.31 MB, just under the front bed's 23 to 26 KB
(`front-bound`). Its leader on site 2 had 126 of 266 handlers open at the same moment.

The edges' switch explains the burst. A front sends only to a leader on its own site, and an edge sends a group's
commands to the front on the site where it last heard the leader (`front_site`). Site c's front had no open calls
before term 3. From 02:04:11 (member clock, as the rest of this section) it took the group's whole stream: 641
`/front/commit` calls arrived from 02:04:11 to 02:04:22, 110 of them in the first second. Of the 528 that arrived from
02:04:23 to 02:04:35, 454 were shed at the bound, each answered in under 1 s. At the same moment site a's front still
held 499 calls (high 547, none shed) that the edges had sent while site 0 led. The load counted 971 calls in flight
at 02:06:15 (orb), against 290 to 350 in the minutes before.

What kept the bound full is site c's front not draining. In the 25 s of term 3 it sent only 79 commands to site 2, each
as a single `/commit` (`frontBatch` "one", p50 0.9 to 0.98 s), and logged 74 acks from site 2 with admit-to-entry p50
7.6 s. When the leader went back to site 0 at 02:04:36, the front still held its earlier calls, and 532 of its 1,169
calls ran 42 to 63 s: 118 were acked by site 0's term 4 at entries 6,304 to 6,330 between 02:05:18 and 02:05:24 (front
residence p50 64.4 s), and 141 ended canceled. Where the other calls waited inside the front is not in its logs, which
have no per-stage line, and why a front whose leader had moved to another site held calls up to its 60 s deadline
instead of answering `noFront` is not determined. The lead ruled that this was not the stop: the bound held, the shed
answers were fast 503s, and the guard that stopped the load was on the git path 40 minutes later.

## Front residence stayed within about 0.5 s of the leader's commit time

Site a's front, from its `frontResidence` lines (done minus admit) and `frontOutcomes` lines, by minute on the member
clock, against the leader's own commit p50 from its `/stats`. The pulled front log has no lines from 02:10 to 02:36.

| Minute | `frontResidence` lines | Residence p50 / p90 ms | Entry to commit p50 ms | `frontOutcomes` lines | Older tickets p50 / max | Leader commit p50 ms |
| --- | --- | --- | --- | --- | --- | --- |
| 01:57 | 5,060 | 1,054 / 1,476 | 182 | 157 | 7 / 48 | 903 |
| 01:59 | 5,347 | 1,169 / 1,702 | 219 | 140 | 11 / 67 | 992 |
| 02:01 | 5,322 | 1,384 / 1,858 | 245 | 142 | 17 / 104 | 1,092 |
| 02:03 | 5,185 | 1,461 / 4,777 | 274 | 128 | 16 / 269 | 1,040 |
| 02:04 | 2,321 | 1,387 / 29,347 | 177 | 41 | 9 / 211 | 1,308 |
| 02:05 | 5,363 | 1,647 / 2,647 | 245 | 106 | 19 / 204 | 1,118 |
| 02:07 | 5,312 | 1,475 / 2,201 | 229 | 120 | 21 / 164 | 1,184 |
| 02:09 | 2,600 | 1,680 / 2,482 | 243 | 53 | 19 / 165 | 1,142 |
| 02:38 | 4,437 | 1,505 / 2,839 | 182 | 108 | 10 / 231 | 1,366 |
| 02:40 | 4,351 | 1,337 / 2,197 | 193 | 142 | 10 / 98 | 1,102 |
| 02:42 | 4,129 | 1,314 / 2,011 | 180 | 129 | 8 / 82 | 1,044 |
| 02:44 | 4,096 | 1,527 / 3,161 | 188 | 97 | 12 / 197 | 1,327 |

On m7full14 a held answer found 515 to 581 older tickets, and front admit to entry ran 16.7 to 18.5 s at p50. Here a
held answer found under 25 older tickets at p50 in every full minute and 269 at most, and residence p50 was 0.85 to
1.68 s, 0.14 to 0.54 s above the leader's commit p50 in every minute but the election's. The 02:04 row's p90 of 29 s
is the calls the front held across the switch.

## What changes next

`detail-fanout`: the edge names a detail-only validate with a stable id, the first 20 bytes of the SHA-256 of its head
(the tips and detail lines), so the network's first shard forwards it to a pool shard by rendezvous as it does a pack.
A pool shard that finds a held detail-only write waits for its own catch-up and validates it there, instead of sending
it back to the first shard. m7full16 measures it: the first shard's queue_depth and `/validate` p50 against the pool
shards', and PATCH git/refs p50 under the same 50 commands a second.

Open question F364: a precise `behind()`. The container holds a detail-only write whenever its new tip reaches a commit no
named ref reaches, which takes in every PATCH to a commit `POST git/commits` just made, though that commit's objects
are already on disk. Whether `behind()` can tell a commit the disk has from one a catch-up has not yet applied, so
that only the second is held, is not settled.
