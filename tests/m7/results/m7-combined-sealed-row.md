# M7's combined sealed row on graft-m7h (2026-12-18)

**Attempt 19 passed, the row `FRAME.md` names for M7's close.** It ran as one chain: seal, a release roll on real
gates in which `graft-ops` judged the `EdgeRoll` and the `FrontRoll` on probes of N+1, the format enable, the seed,
the journeys (git, j2, j4) and one Actions job. Every step exited 0 with its own code, and each phase log's `PASS`
lines agree with it. No gate paged. The spend was $3.05 on the `graft-m7h` prefix, and teardown read back empty.

This is the row of `FRAME.md`, "Operator decision, 2026-12-18, M7 closes after one combined sealed row, and M8 is
added", under the lead's GO of 2026-12-18 (T-01a17bda). It runs `tests/m7/r47/row4.sh chain` with `R47_ATTEMPT=19`
(row 16 and up: `tests/m7/hosted/bm7sh.sh`, `M7C`), from branch `m7-edge-probe` at 703b39737 on main cb4fc2aee.
The rest of this file gives the chain step by step, the probe reads, the alarms, the spend, and attempts 16 to 18.
Logs are in `tests/m7/raw/bm7sh-19/`. All times are UTC.

## Every step exited 0, and every log agrees

The chain started at 11:44:27 and ended its last step at 23:42:06. Main `10b4c57c` makes each phase exit with its own
step's code, so `results` reads what each step returned; each log below was read against it.

| Step | Time | `results` | What its log shows |
| --- | --- | --- | --- |
| `start` to `sites` | 11:44 to 11:49 | 0 each | The tree at 703b39737 with main 10b4c57c as an ancestor; Terraform, `init --mode self-hosted`, the site day |
| `genesis` | 11:49 to 12:07 | 0 | `genesis --offline-keys` with no vendor key, the `Tokens` and `Names` precreate, the edge |
| `ops` | 12:07 to 12:10 | 0 | `Keys` (index 7); `graft-front` deployed before `graft-ops`, whose executor file has `front`, `probe_host` and no `gate` |
| `front`, `vault` | 12:11 to 12:12 | 0 each | |
| `r0` | 12:12 to 12:17 | 0 | 3 `PASS`: R0 with a changed module refused, naming it; `FormatsEnable` refused `NotReported` for the spare; 4 SiteReleases name R0 |
| `seal` | 12:17 to 12:18 | 0 | `PASS: no script got a new version`; every deploy tool refuses the sealed install |
| `enable4` | 12:18 | 0 | `PASS: 7 formats enabled with no intent ever current` |
| `r1` | 12:18 to 12:23 | 0 | R1 (every script's modules, a marker each) uploaded by `graft-ops` after 5 min |
| `roll4` | 12:23 to 23:30 | 0 | `release roll R1`: four site days, Workflows, `EdgeRoll`, `OpsRoll`, `FrontRoll`; `{"roll": "done"}` at 23:29:03, every site on R1, no intent current |
| `edgecheck` | 23:30 to 23:33 | 0 | Edge 40 reads passed on the probe, Front 76; 0 with no verdict, 0 breaches taken, 0 Edge or Front steps committed unjudged; `edgecheck: PASS` |
| `seed` | 23:33 to 23:34 | 0 | 7 `PASS`: `m7horg/app` created (201), the writers team, main protected (ci, one review) |
| `git` | 23:34 | 0 | 3 `PASS`: clone, push, a second clone sees the pushed head |
| `j2` | 23:34 to 23:35 | 0 | 10 `PASS`: `gh pr create`, merge refused before review and check, approve, status, merge, `MERGED` |
| `j4` | 23:35 | 0 | 9 `PASS`: a revoked PAT's push refused (128) and its `GET /user` 401; a removed member's push refused; the kept PAT still works |
| `actions` | 23:35 to 23:36 | 0 | `PASS one Actions job on an unmodified runner: First job=Success in 28 s`, started by the push itself |
| `pagescan` | 23:36 to 23:42 | 0 | `PAGE lines: 0` |

## The EdgeRoll was judged on its probe through the front

`graft-ops` probed the edge's N+1 over `FRONT` with the probe props (`decisions/DECISIONS.md`, "`edge-probe`"), and
`graft-front` passed the override on [measured, Workers Logs, `logs.py`].

| Time | Gate read (`graft-ops gate Edge`) |
| --- | --- |
| 20:41:07 | `release roll`: intent 01MA5E64…, `EdgeRoll { R1 }` |
| 20:41:28 | 3 of 3 probes answered 200 from N (164305c7), before the 1% deployment: logged `unread, deployment lacks N+1`, not taken |
| 20:41:31 | 3 of 3 probes 200 GHES meta from N+1 (9187e462); counts `Starved(0)`; `probe Some(Pass) count Starved(0) -> Pass` |
| 20:41:33 | `Deployed(Edge, [9187e462 1%, 164305c7 99%])` |
| 20:41:31 to 21:13:35 | 40 reads, each `probe Some(Pass) ... -> Pass`, through 1, 10 and 50% |
| 21:13:39 | `Deployed(Edge, [9187e462 100%])` |

Attempt 7 (`tests/m7/raw/bm7sh-10/`) committed the same steps on 2 answers, unjudged. Here no Edge step committed
unjudged, and no read gave no verdict.

The `FrontRoll` read the same way: one read at 22:16:28 from N before its 1% deployment (22:16:34), left unread, then
76 reads `probe Some(Pass)` through 100% (23:17:36).

## The alarms are the four quiet site days, as on attempt 7

`pagescan` found 16 `ALARM` lines and no `PAGE`. All of them are one alarm per site day, logged twice and as its
`Alarm(...)` form: `Site(SiteId(n))'s 10% step applied 0 entries in 2 x its dwell, under STEP_MIN_ENTRIES; committed
unjudged by the share rules`, for sites 0 to 3. A quiet install's site day commits under `STEP_MIN_ENTRIES` by design
(the share rules), and attempt 7 logged the same. No alarm names the edge, the front, `graft-ops` or Workflows.

## Spend and teardown

**$3.05** on the `graft-m7h` prefix from 11:44:30 (`final.usd`, read before teardown). The day's total on the prefix
is $5.37 with attempts 16 ($0), 17 ($2.14) and 18 ($0.18), under the $10 cap.

`down` ran from the chain at 23:42:06: cron off, the deploy token revoked (401 after), teardown exit 0. Read-back:
`scripts [] containers [] buckets [] queues [] workflows [] secrets [] tokens []`, no custom domain on the host, no
`http_ratelimit` entrypoint on the zone. The secrets read covers C25's per-install names (`graftyard-<install>-`)
as well as the row's own; this row's offline genesis wrote none. `tests/m7/r47/active.txt` reads `none: graft-m7h
attempt 19 torn down 2026-12-18T23:46:42Z`.

## Attempts 16 to 18 failed before the roll, at $2.32

| Attempt | Step | Cause | Spend |
| --- | --- | --- | --- |
| 16 | `image` | The git image's build could not reach `mirrors.edge.kernel.org` (curl 28). Nothing on Cloudflare was created | $0 |
| 17 | `r0` | `install --release` sat 20 min on a TLS connect to `api.cloudflare.com` that never completed (`Connection timed out`). No CLI call had a timeout | $2.14 |
| 18 | `ops` | The bench's `/view`, 15 s after the bench deployed, answered a body that was not JSON (jq: `Invalid numeric literal at line 1, column 6`, the shape of a Cloudflare `error code:` page; the body was not kept), so `Keys` was not committed | $0.18 |

Each tore down and read back empty. For 19: main's 06fff46e3 gave every Cloudflare call in the CLI a 20 s connect and
120 s read bound with safe retries; the harness reruns R0's `install --release` once on a connection failure, and
reads `/view` up to three times, logging any bad body in full. Attempt 19 needed none of those retries.

## What this row does not show

- The five edge-probe mutants added to plant486 were not run; only their anchors are checked (`check_plants`).
- The probe's breach path on Cloudflare is shown for the front (F349 attempt 15), not for the edge. The edge's breach
  is shown natively and in local workerd (`edge-probe`, Evidence).
