# M8-WP2 hosted step 3: graft-m3f's site day, an hour of pushes and a leader reset

**F171, F172, F173 and F341 close; F318 moves to an m2b vault day; F377, the post-site-day audit that never starts on
a test install, is filed and closed as test-install only.** The sweep wakes one member per idle chain. A leader's archive alarm stays flat as its stored log
grows, at 172 and at 7,026 entries. A leader reset under anonymous reads shed none of the reads around it, and an
idle install's `Member` rows stayed flat across the day. The export feed wrote 183 objects with no repeat. No round in
the push hour ran over 10 s, so the feed lease's case was read only from the backstop night (F341's caveat below).

Step 3 of `tests/m8/results/m8-wp2-hosted-plan.md` ran on 2026-12-18 from 12:55 to 15:44Z under the lead's GO, with a
$2 stop. It cost $0.58 on graft-m3f ($0.27 before the step, $0.85 after; `tests/m8/raw/step3/spend.log`). It made no
Terraform or zone call, and no signed `Release` entry. The day script is `tests/m8/wp2/step3.sh`, the row
`tests/m8/wp2/step3.mjs` under `tests/fanout/costrow.sh` (`ROW=cmd`), and the log reads `tests/m8/wp2/wlogs.py`. Raw
output is in `tests/m8/raw/step3/`.

## What ran

| Step | Result |
| --- | --- |
| State rebuilt (`tests/m8/wp2/m3fstate.sh`): tools token, bed token, member and admin PATs rotated | SSH slot A's fingerprints the same before and after |
| Gitshard image from main `db908417b`; sshfront unchanged (F355's) | `graft-m3f-gitshard@sha256:a654914d…` |
| Site day from `db908417b`, test-faults, `--ssh`, the export bucket, `standard-4` | Sites a, b and c at 13:03Z; crons `[]`; meta 200 |
| Edge day and tools edge from the same commit, `FORMATS_ENABLED` unchanged | Smoke passed: same fingerprints, `SSH_KILL=1`, three ssh fronts on graftyard_2 |
| Pushes: a new repository `m3-member/s3-12181309` (repo:3932176), one small push every 20 s for 60 min | 179 of 179 pushed, p50 2,404 ms, p99 3,316 ms |
| A second pusher on B0-24a's repository (repo:3932166, 7,007 entries), 6 min | 18 of 18 pushed |
| Leader reset under anonymous reads (`step3.mjs reset`): 4 readers for 90 s, the leader's `/abort` at 30 s | Below (F173) |
| Sweep, spend | No shard container running; $0.58 |

The first reset try ended before any read: an idle group's `/status` names no leader until a read resumes it, so
`leaderOf` found none. The script now reads the repository once through the edge first (`cmd-reset-try1.log`).

## F171: the daily backstop wakes one member per chain (closed)

Since `report-guard`, the sweep probes one registry slot every 30 rounds, which covers every slot in about a day,
and a full audit after each site day. m3f's backstop sweep ran from 2026-12-17 18:00Z to 12-18 02:15Z, 64 slots at
about one every 7.7 min. It probed 3,234 of 3,334 targeted chains (`f171-probed-rounds.txt`).

| Window | Member objects woken (a, b, c) | Member CPU (a, b, c) |
| --- | --- | --- |
| Sweep, 17 half hours (18:00 to 02:30Z) | 3,389, 135, 136 | 206.4 s, 3.0 s, 12.3 s |
| Quiet, a half hour (03:00 to 06:00Z, mean) | 2.8, 1.8, 1.8 | 2.3 s, 0.04 s, 0.6 s |

So the sweep woke about one member per swept chain, on the chain's first site, which is site a for nearly all of
m3f's repositories (`f171-backstop-wakes.jsonl`). Before the fix, one sweep woke all three bootstrap members of each
chain, about 3,220 a site, and took 182, 192 and 85 s of member CPU (F171's row). Now the daily backstop takes 206 s
on site a and almost nothing on b and c, about a third of the earlier cost per sweep, and it runs once a day instead
of about 63 times. On the lead's ruling, F171 closes on this evidence.

**The post-site-day audit did not start (F377).** Every round after the 13:03Z site day logged `probed=2/2`: only
`Release` and `Ids`, with no slot. The claim sent `days=` empty, because `site_days()` fingerprints the feed
isolate's `Release` view's `SiteRelease` rows, and m3f's view holds none: its release keys are lost, so no
`SiteRelease` was ever committed there (`install-m3f.md`). A changed fingerprint is the only trigger, so on m3f, and
on any install whose site days run outside `graft-ops`, no site day starts an audit, and only the backstop covers a
reset member's lost report. Filed as F377 and closed as test-install only on the lead's ruling: a product install commits `SiteRelease` at genesis and on every `graft-ops` roll, so its site days start the audit; test installs keep the daily backstop.

## F172: the archive alarm stays flat as the log grows (closed)

The step-3 repository's leader (site a's object `7a1d335e…`) ran 2,018 alarms from 13:09 to 14:12Z while its stored
log grew from 6 to about 175 entries. Alarm CPU had a p50 of 3 ms in every 15-minute window, and a max of 15, 14, 10,
12 and 9 ms, with no rise (`f172-alarms.jsonl`). B0-24a's repository (repo:3932166), whose leader logged 46 to 183 ms
an alarm at about 3,800 rows when F172 was filed, now holds 7,026 entries with a stored log from 6,026. Under 18
pushes, its leader (`35b40092…`) ran 215 alarms from 13:34 to 13:41Z with a p50 of 3 ms and a max of 16 ms. The one
148 ms alarm, at 13:27 to 13:34Z, was the object's first after a restart, which `LogTally` reads whole once by design.
`lastArchive` stayed null on both, so no archive or promotion reset the tally in the window.

## F173: a leader reset under reads sheds none around it (closed)

The reset hit site 0, the leader of repo:3932176, at 15:38:31Z (`/abort` answered 200, and Workers Logs show it on
that object). Site 0 led again after it. Over 90 s, 604 anonymous reads went out:

| | Reads | 200 | 503 |
| --- | --- | --- | --- |
| All | 604 | 592 | 12 |
| From 1 s before the reset to 15 s after | 108 | 108 | 0 |

The slowest read in the 15 s after the reset took 1,056 ms. Every member's `/stats` showed 0 `shedReads`, 0
`waitedReads` and 0 in every `shedBy` class, before and after. The 12 503s fell outside the reset window: 4 in the
run's first 21 s, 9 to 29 s before the reset, and 8 from 26 to 42 s after it. All were the tier-rows read's `tierOff` with `Retry-After: 1`: every member asked
declined a dump that the leader never serves, while one of them named another member as leader. That reads as F128's and
F162's class, a quiet group's followers naming a leader that does not serve the dump [inference], which is already open
for step 2. It is not F173's class.

**The idle `Member` rows stayed flat across the day** (`do-member-idle.txt`, Durable Object analytics):

| Half hour | Active s (a, b, c) | Rows written |
| --- | --- | --- |
| 10:00Z, before the day | 6.4, 0.5, 0.9 | 0 |
| 14:30Z, after the pushes | 7.3, 0.8, 0.7 | 0 |
| 15:00Z, before the reset | 7.7, 0.7, 1.0 | 0 |

## F341: no repeated object; no round over 10 s in the push hour (closed, with a caveat)

The export bucket holds 183 objects written since the site day, `export/000029959989/0000000000` to
`export/000029960050/0000000002`, with 183 distinct etags (`m3f-export-end.json`). The push hour's 233 rounds had a
p50 of 1,360 ms and a max of 2,177 ms, and none overlapped another (lease start to lease end, `f341-rounds.jsonl`).
The backstop night's 1,769 rounds included 7 over 10 s (max 13.9 s), again with no overlap. Those rounds carried no
chain, though, so nothing was written to repeat. **Caveat:** no single window had rounds over 10 s and writes
together, which is the row's exact condition. The lead ruled to close on this evidence: the lease kept every round
apart on both the slow night and the writing hour.

## F318: moved to an m2b vault day

This day carried no `--pages`, and m3f has no vault, no `graft-runners` and no `graft-ops` that could carry the
status token. On the lead's ruling, F318 moves to an m2b vault day.
