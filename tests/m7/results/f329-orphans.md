# F329: graft-m2b's orphan packs deleted (2026-12-07)

The operator's choice (a) for F329 (`FRAME.md`, "Operator decision, 2026-12-06, BF-62's full row, G12, F309's time,
Okta and F329") on graft-m2b's five AM1 B0-33 networks, under the lead's GO (T-01a17bda, 2026-12-07). The command is
`graftyard packs orphans` (`decisions/DECISIONS.md`, "`orphan-packs`"). Read-only dry run first
(`f329-dryrun.json`), then one `--delete` per network in order, each guarded by `--expect`, then a verifying dry run
(`f329-delete.json`: the 131410 dry run, every delete run's and verify run's report, and 131394's stopped first
attempt). Cost: about $0. R2 deletes are free, and there were about 300 list calls and the export reads.

## Terms

- Each `--delete` replans, and `--expect` compares that plan with the dry run's for the same network before it deletes
  anything. It stops when, in all or in any bucket, the plan would delete more packs, objects or bytes, or when it
  sees fewer marked packs. Fewer deletes go ahead.
- Every delete ran with the S3 credentials only in its own subshell's environment. The credentials were a user API
  token minted for this run: `Workers R2 Storage Bucket Item Write` on graft-m2b-site-{a,b,c}-packs only, expiring after
  1 day. Its S3 key pair is the token id plus sha256 of its value. The token was revoked after the last network (the API
  now answers `token not found`). Every dry run and verify ran with `SITE_S3_*` unset.
- The export token was install-scoped and minted offline: holder f329, 1 day, a 0600 file in a 0700 directory. It was
  deleted after the run.
- A verify after each network had to show delete 0, marked unchanged, and no refusal before the next network ran.

## 131410's dry run

The first dry run refused 131410 when one export page failed to connect (`f329-dryrun.json`). Its rerun was clean:
2,792 rows, 4,156 marked, 0 named_unmarked, 0 young, 0 open_window, 0 no_meta. It planned 879 packs, 2,549 objects
and 900.0 MB, and site a's share was 878 packs and 301.3 MB, F329's figures exactly. So its delete went ahead under
the same terms.

## Deleted

| network | rows at delete | marked (dry / delete / verify) | packs | objects | bytes |
|---|---|---|---|---|---|
| 131394 | 1,425 | 1,236 / 1,236 / 1,236 | 3,162 | 9,460 | 1,369.6 MB |
| 131396 | 2,661 | 4,332 / 4,332 / 4,332 | 1,559 | 4,641 | 2,206.6 MB |
| 131406 | 2,583 | 2,951 / 2,951 / 2,951 | 2,094 | 6,088 | 1,778.2 MB |
| 131408 | 2,811 | 2,572 / 2,572 / 2,572 | 1,094 | 3,225 | 2,082.4 MB |
| 131410 | 2,796 | 4,156 / 4,156 / 4,156 | 879 | 2,549 | 900.0 MB |
| all | | | 8,788 | 25,963 | 8,336.7 MB |

Each network's chain is `repo:<network>`; its rows read at the delete were its commit then. Every delete-time plan equalled the dry run's, in all and in every bucket, except 131394's second
attempt (below).

Objects and MB per bucket (site a / b / c):

| network | site a | site b | site c |
|---|---|---|---|
| 131394 | 3,162 / 458.3 | 3,145 / 454.5 | 3,153 / 456.8 |
| 131396 | 1,558 / 736.0 | 1,541 / 735.4 | 1,542 / 735.2 |
| 131406 | 2,094 / 595.4 | 1,943 / 589.1 | 2,051 / 593.7 |
| 131408 | 1,094 / 695.0 | 1,077 / 694.1 | 1,054 / 693.3 |
| 131410 | 878 / 301.3 | 807 / 298.2 | 864 / 300.6 |

Every verify run planned 0 packs, 0 objects and 0 bytes in every bucket, with marked unchanged, 0 named_unmarked and
no refusal.

### 131394's two attempts

The first `--delete` replanned equal to the dry run and deleted 1,083 objects in site a. It then stopped when one
`DELETE` failed to connect ("tls connection init failed: Resource temporarily unavailable (os error 11)"), the same
client-side failure that refused 131410's first dry run: the CLI opened a new TLS connection per request. Its verify
was clean of refusals and planned the remaining 8,377 objects (site a 2,079 / 318.8 MB, sites b and c as the dry run),
with marked still 1,236. The CLI was changed to send its deletes over one kept-alive agent and to resend a `DELETE`
that fails to connect, up to three tries, since a `DELETE` is idempotent. The second attempt, with `--expect` against
the same dry run, deleted those 8,377. In total, 1,083 + 8,377 = 9,460, the dry run's plan. No later attempt failed.

## The sweeper's alarms

The site sweep logs its alarms per network (`tests/m7/wp12/sweeplog.py`). Only site a's sweep reaches these networks:
site b's covers 6 networks and site c's none. Before the delete, site a's hourly :45 run (131387 to 131407) alarmed
20,189: 131394 9,460, 131396 4,641, 131406 6,088. Its :00 run (131407 on) alarmed 5,771: 131408 3,222, 131410 2,549.
Each count is the network's unmarked objects, alarmed `PastRetention`.

| site a sweep | alarms | 131394 | 131396 | 131406 | 131408 | 131410 |
|---|---|---|---|---|---|---|
| 02:45 and 03:45 | 20,189 | 9,460 | 4,641 | 6,088 | | |
| 03:00 | 5,771 | | | | 3,222 | 2,549 |
| 04:45 (131394 deleted, 131396 partway) | 7,928 | 0 | 1,840 | 6,088 | | |
| 05:45 (after the first three) | 0 | 0 | 0 | 0 | | |
| 06:00 (after all five) | 0 | | | | 0 | 0 |

So the alarms stopped on the next pass after each delete. Every site-a pass that reached these networks after the
deletes alarmed 0 in all, against 25,960 a pass before.
