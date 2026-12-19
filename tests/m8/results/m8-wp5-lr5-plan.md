# M8-WP5: LR-5's first half on graft-m3f, a stopped feed that pages

**Ran on 2026-12-19 on the lead's GO: `m8-wp5-lr5-m3f.md` has the result. The page reached the destination at 214 s, inside 5 minutes. The destination was a hook Worker on the runner account, not a webhook.site bin, after F394.**

Run it on graft-m3f, about $0.20, with a $1 stop. Hold m3f's export feed on purpose and show that the `feed-watchdog` page reaches the pager destination within its bound. m3f already has the feed, the export bucket and a test-faults edge with `/_bed/feed`. It needs a `PAGES` binding on its sites and a pager on `graft-m3f-ops`. m2b has `PAGES` but no export bucket since vault13's teardown, so on m2b the bucket, the feed variables and the same ops pager would all be new.

## What is built at $0 first (on main before the row)

Before M8-WP5, the watchdog queued a round and logged a line, and nothing paged a stopped feed. DESIGN's failure table said "its lag alarms", but the vault's `lag_ms` is never paged, and an idle install writes no feed either. Now the `export` object's alarm pages `PAGE site <n>: export feed stopped` once it fires `FEED_STOP_PAGE_MS` (140 s, two watchdog periods) or more after the last granted claim, once per stop (`decisions/DECISIONS.md`, "`feed-watchdog`", The page). exportbed holds a local feed until that page appears, and plant 387 has a mutant for it.

## The bound

| Leg | Bound | From |
| --- | --- | --- |
| Hold to the `PAGE` line in Workers Logs | 140 s plus one alarm's lateness: pass at 200 s | `FEED_STOP_PAGE_MS` |
| `PAGE` line to the pager destination | One `* * * * *` pager run plus Analytics Engine ingest: pass at 120 s | `graftyard_release::pager` |
| Hold to destination | **5 minutes** | The row's pass line |

## Steps

The chain is self-tearing, one script `tests/m8/wp5/lr5.sh` (written after the GO), with a cost check before each step:

1. **State.** The cost so far today, the live site, edge and ops versions, and the feed's last `export/` object, so the stop is measured against a live feed. Stop if the feed is not live: then it is a different finding.
2. **Pager.** A read token `graft-m3f-lr5-read` (Account Analytics Read), Secrets Store secrets for it and for `PAGER_DEST` (a webhook.site bin), and `graft-m3f-ops` deployed with `PAGES`, `TRAFFIC`, the pager and a `* * * * *` trigger, as BF-84 did on m2b (`tests/m7/wp12/days.sh ops`).
3. **Site day** from main at the GO, with `tests/m6/hosted/b024a-day.sh lr5 deploy` on the live images, adding `--pages graft_m3f_pages`. Everything else stays as it is live: test-faults, `--ssh`, the anchor, standard-4, the export bucket, and crons `[]`. The edge is unchanged.
4. **Row.** One write to start a round, then `/_bed/feed?hold=1` on the edge. Watch the site logs (tail) and the webhook bin for 6 minutes. Record the hold time, the `PAGE` line's time and the delivery time. Then `hold=0`, and check that the next `export/` object appears within 2 minutes.
5. **Teardown.** The ops trigger goes to `[]` and ops rolls back to its version from step 1. The token is revoked, the two secrets and the bin are deleted, and every resource is read back gone. The sites keep `PAGES`: the next m3f site day must pass `--pages` again, recorded in `tests/am1/results/install-m3f.md`.

## Cost and stops

| Item | Estimate |
| --- | --- |
| Site day (m3f's last ones: $0.09) | $0.10 |
| Ops deploy and 10 minutes of pager cron | under $0.01 |
| The row (one write, about 30 rounds while unheld, 6 minutes held) | about $0.05 |
| **Total** | **about $0.20; $1 stop, hard stop 60 minutes after start** |

Passes when the page reaches the destination within 5 minutes of the hold, exactly once, and the feed writes again after the release. Fails on no page, a page only in the logs, or a feed that does not resume. The production restore drill, LR-5's second half, waits for M8-WP9.

## Coordination

WP4 used m3f on 2026-12-18 for G32. The row tells WP4 before the site day and stays off m4a.
