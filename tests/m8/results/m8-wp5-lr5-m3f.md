# M8-WP5: LR-5's first half on graft-m3f, a stopped feed pages

**First half passed (the lead's ruling, 2026-12-19): the page reached the destination within its bound. It was delivered twice, which is F296's at-least-once delivery and does not fail this row.** On 2026-12-19, graft-m3f's export feed was held at 06:10:03Z. Site 0 wrote `PAGE site 0: export feed stopped: no round claimed for 140 s` 128 s later. graft-ops' pager delivered it to the hook at 214 s, inside the 5-minute line, and delivered it again at 274 s. That second delivery is F296's at-least-once duplicate, which the lead ruled acceptable and PagerDuty's `dedup_key` absorbs. The feed wrote again 32 s after the release with no cron. Teardown read back clean. The row cost under $0.01. The plan is `m8-wp5-lr5-plan.md`; the drill on the production install, LR-5's second half, waits for M8-WP9.

## Pass lines

| Leg | Bound | Measured | Result |
| --- | --- | --- | --- |
| Hold to the `PAGE` line (site 0's Workers Logs, and the `graft_m3f_pages` point) | 200 s | 128 s (the last granted claim came 12 s before the hold, so 140 s after it) | pass |
| `PAGE` line to the destination | 120 s | 86 s: graft-ops' 06:13:37Z run logged `pager: sent b29d553d6e562112 (site)`, and the hook logged it at 06:13:37.246Z | pass |
| Hold to the destination | 5 minutes | **214 s** | pass |
| Exactly once | one delivery | **two**: the 06:14:37Z run sent `b29d553d6e562112` again, 60 s later, and wrote a second `sent` marker | fail, F296 (at-least-once, ruled acceptable) |
| The feed resumes after `hold=0` | 2 minutes | `export/000029961016/0000000000` at 06:16:55Z, 32 s after the write that followed the release | pass |
| No cron restarts it | site crons `[]` | `[]` on all three sites throughout. The watchdog queued a round every 70 s during the hold (+58, +128, +198, +268, +338, +408 s), and the first after the release claimed | pass |

The watchdog paged once per stop: one `PAGE` line and one Analytics Engine point (id `b29d553d6e562112`) for six watchdog firings. The heartbeat reached the hook on every pager run from 06:13:37Z, four in all.

## The duplicate

Both sends came from the same graft-ops version (`7cd5dbc0`) one minute apart. The dataset at the end held the page and two `sent` markers, at +214 s and +274 s. The second run did not see the first marker in its read, and its isolate had no record of the send: a run in a new isolate, as BF-84 found on graft-m2b (`decisions/OPEN-QUESTIONS.md`, F296). A plain webhook sees the page twice. PagerDuty opens one incident, because the page id is its `dedup_key`.

## What ran

One self-tearing chain, `tests/m8/wp5/lr5.sh`, from main `05c41ffb9` as an orb service, 06:06:51Z to 06:17:55Z (11 minutes, $1 stop, 60-minute hard stop). Log: `tests/m8/raw/lr5/run.log`.

1. **State.** Sites a `8f357771`, b `f4c8d942`, c `57df5259`, edge `6197f321`, tools edge `991c0119`, ops `3ed6e453`, every schedule `[]`. The feed was not held.
2. **Hook.** `graft-m3f-lr5-hook` (`tests/m8/wp5/hook.mjs`) on the runner account, as LR-8b's was after F394, answered 200.
3. **Pager.**
   - The read token `graft-m3f-lr5-read` had Account Analytics Read, R2 Storage Read and Containers Read.
   - Secrets `graft-m3f-lr5-read-token` and `graft-m3f-lr5-pager-dest` (`{"kind":"webhook","url":".../in","heartbeat":".../hb"}`).
   - `graft-m3f-ops` was deployed in executor mode as `7cd5dbc0`, with `pages: graft_m3f_pages` and `* * * * *`.
   - The executor was kept inert. `exec_every_min` was 104729, which no minute of the window divides. Its two keys named a placeholder secret, `graft-m3f-lr5-trip`, which no run read.
4. **Site day.**
   - `workers/site/deploy.mjs` from `05c41ffb9`'s test-faults build with G32's images (gitshard `sha256:6d1dd16a…`, sshfront `sha256:aedb012e…`), `--ssh`, `--anchor`, standard-4, the export bucket, plus `--pages graft_m3f_pages`.
   - The new versions are site a `4c1420b8`, b `fe6f39da` and c `4b1fb297`, at 06:08:23Z to 06:08:40Z. Each gained `PAGES` and lost no binding. Crons were set to `[]` after.
   - The edge and tools edge were not touched.
5. **Row.**
   - A write at 06:09:17Z, then `export/000029961009/0000000000` at 06:09:51Z, so the feed was live.
   - `/_bed/feed?hold=1` at 06:10:03Z, six minutes watched with `wrangler tail` on site a and on the hook, and `hold=0` at 06:16:03Z.
   - The writes were `POST /repos/m3-member/g32-223006/issues`, which answered 404 (both times). `GET` on the same repository's issues answered 200, and a label create answered 201. The feed's rounds and probes still wrote objects, so the row did not depend on the write. The 404 is explained in `decisions/OPEN-QUESTIONS.md`, F396. The REST issue create is served only once format 32.29 is enabled, and m3f's edge does not enable it.
6. **Teardown.**
   - Hold 0; ops schedules `[]`, and ops rolled back to `3ed6e453` with `wrangler versions deploy`.
   - The token was revoked, the three secrets were deleted, and the hook Worker was deleted.
   - `teardown.py --sweep` found no shard container running.

## Teardown read-back (06:17:29Z to 06:17:55Z)

| Resource | Read back |
| --- | --- |
| Token `graft-m3f-lr5-read` | gone |
| Secrets `graft-m3f-lr5-read-token`, `-pager-dest`, `-trip` | gone, gone, gone |
| Hook `graft-m3f-lr5-hook` (runner account) | 404 |
| Feed hold | `{"held":false,"hold":0}` |
| `graft-m3f-ops` | `3ed6e453` at 100%, crons `[]` |
| Sites a, b, c | `4c1420b8`, `fe6f39da`, `4b1fb297`, crons `[]`, `PAGES` = `graft_m3f_pages` (kept, the lead's ruling) |
| Shard containers | none running |

## Cost

`INSTALL=graft-m3f tests/fanout/m2bcost.py` from 06:06:51Z: $0.00 (34 Workers requests, 3,829 Durable Object requests, 902 rows written, containers $0.00). The runner account's hook took about 15 requests. The plan's estimate was about $0.20.
