# LR-8b: OIDC, the sign-in link and paging from the docs alone

**LR-8b ran on 2026-12-19 for $2.11, against a $4 stop, and every journey reached its end.** A fresh-context tester in
its own orb, working only from `docs/`, `deploy/` and each command's help (main `e2fe24dd`), installed and sealed a
self-hosted Graftyard at `git-lr9.graftyard.dev`. It ran LR-8's push, pull request and Actions journeys again, plus
the three that had never been run from the docs:
- **OIDC** passed.
- **The sign-in link** passed, but it landed on a 404 page, because no doc said how to build the web app.
- **Paging** delivered the page, but the on-call fix did nothing until a code fix. Getting there also needed a
  destination outside the install's account.

The run logged ten doc gaps and three product defects. Two defects are fixed in code (F395, and F393 after the run,
with F296), and one is recorded (F394). Each gap is fixed in the docs.

## The run

| | |
| --- | --- |
| Tester | [Amp thread T-01a28c15-ee3d-71fe-8a25-1238b18696fc](https://ampcode.com/threads/T-01a28c15-ee3d-71fe-8a25-1238b18696fc), brief `tests/m8/lr9/brief.md` |
| Install | `01MA61SBHYWNWCDHEBR51VAX1P`, self-hosted, sealed 03:10:39Z, prefix `graft-m8lr9`, three sites and one spare (`wnam`), R0 with 130 formats enabled |
| Window | 02:15:43Z (watchdog up) to 04:05Z (paging watch ended); teardown 04:08:56Z to 04:17:18Z |
| Spend | $2.11 for the prefix on the install and vault accounts together (`tests/m8/raw/lr9/spend.log`, `final.usd`), against the plan's $2.30 and a $4 stop. The $3.50 warn line was never reached |

Before the start, the zone had no `http_ratelimit` entrypoint, no Actions OIDC rule and nothing named `graft-m8lr*`.
The OIDC precondition (`--oidc <store>/<prefix>`, `oidckey.mjs --prefix`) landed first in `dabd4cb5`. The tester
wrote `graft-m8lr9-ACTIONS_OIDC_KEY_A` and `_B` beside graft-m4a's unprefixed pair, and neither install's keys moved.

## The six journeys

| Journey | Result |
| --- | --- |
| Push | `git push` of `main` to `lr9admin/demo`, 03:13:50Z |
| Pull request | `gh pr create` opened #1; `gh pr merge 1 --merge` merged it as `27442041`, 03:14:15Z |
| Actions | Runner 196614 from `graftyard runners register`, `actions/runner` 2.338.2; run 196608, job 196609 succeeded 03:14:50 to 03:15:10Z |
| Actions OIDC | `oidc check`: "JWKS ... 200, 2 keys". The job's ID token (RS256, kid `WSjm_qRk…`, `iss` `https://git-lr9.graftyard.dev/_services/token`, `sub` `repo:lr9admin/demo:ref:refs/heads/main`, `aud` `lr9`) verifies against the host's JWKS [measured by the harness before teardown] |
| Sign-in link | `admin bootstrap`, `import send` at 03:17:20Z. The first use set `__Host-gy_session` for account 65536 and redirected to `/`, which answered "Not Found": the install was sealed without web assets (gap 5). The second use was refused: "That sign-in link is unknown, expired, or already used" (`tests/m8/raw/lr9/signin-first.png`, `signin-second.png`) |
| Paging | Below |

## Paging: the page arrives; the runbook's fix needed a code fix

1. **The first destination never received a page.** The harness's hook was a Worker on the install's own account.
   `graft-ops` got 404 with "error code: 1042" on every send, and held both pages with no heartbeat. `alerts init`
   tested from the operator's machine, so it passed. A probe Worker in the install account confirmed it: 404 1042
   from the hook, 200 from a public URL, and 200 from the same hook on the runner account (F394). The tester reran
   `alerts init` with the runner-account copy at 03:14:44Z, and both held pages went out at 03:15:45Z.
2. **The fault paged.** At 03:16:48Z the harness removed the vault's copy cron (`*/1 * * * *`) and kept the feed cron.
   The last copy pass was at 03:23:50Z. `graft-ops` logged `PAGE graft-ops: vault copy status is 654 s old: no copy
   invocation finished since` at 03:34:45Z, and the destination received it at 03:35:46Z with id
   `0ee6197e35684c37`. Heartbeats arrived every minute throughout.
3. **The page repeated far more often than documented.** Between 03:35:46 and 03:51:46Z the destination received
   the cause six times under five ids, `0ee6197e…` twice. The docs said at most hourly (F393).
4. **The on-call action did nothing.** The tester ran `docs/on-call.md`'s `graftyard vault upgrade` twice
   (03:36:05Z and 03:38:28Z). It answered "already serves 100%" and left the crons alone, because `upgrade_with`
   returned before setting them (F395, fixed here). The tester stopped rather than guess.
5. **The page cleared once the harness restored the cron.** The harness put the copy cron back at 03:47:07Z,
   standing in for the fixed `vault upgrade`. `copy_at` moved again at 03:53:41Z. The last vault PAGE line was at
   03:52:45Z, none came after it up to 04:05Z, and heartbeats kept arriving.

## Doc gaps the tester found, and their fixes

| Gap | What the tester hit | Fix |
| --- | --- | --- |
| G1 | `--pages graft-m8lr9-pages`: "not a dataset name"; no doc gives the dataset name rules | Install step 5 and the admin guide's "Paging and alerts" say letters, digits and `_`, and to write the prefix with underscores |
| G2 | `vault_status`'s URL and token secret were not named | Install step 6 and "Paging and alerts" give the `vault init` URL and the `--status-token-file` secret under a prefixed name |
| G3 | `workers/ops/deploy.mjs`'s usage line lists three arguments and no `--executor` | Step 6 says the runbook's form is the one to use |
| G4 | The seal makes `TRAFFIC`/`traffic` final, but no doc gave the edge flag | Step 5's edge deploy adds `--pages` and `--traffic`; the admin guide names `traffic` |
| G5 | `--web` was named but never explained; the install was sealed without it and `/` answers 404 | Step 5 gives `VITE_MOCK_API=false npm run build` in `web/` and `--web web/dist/client`, and what an install without it serves. Checked at $0 after the run (2026-12-19): that build, bound as `ASSETS` with `run_worker_first` to the product edge's own build in local workerd, serves `/login/oauth/link`'s form and, at `/`, the web app's home with no mock panel and every asset 200; its reads go to the edge's own `/api/v3`, which answers 404 and 401 there only because the bed binds no members and holds no session. The hosted check rides WP9 |
| G6 | A destination on the install account's workers.dev host gets 404 1042 | "Paging and alerts" says to use a destination outside the account and to read `graft-ops`' first `pager: sent` line (F394) |
| G7 | The on-call row's `vault upgrade` did nothing, and omitted `--script` | Fixed in code (F395); the row names `--script` and how to check the schedules |
| G8 | No doc said how to read the vault's status | "Paging and alerts" gives the `curl` with the status token and what `at` and `copy_at` mean |
| G9 | `alerts init` writes an unprefixed `PAGER_DEST`, against the guide's prefix rule | "Paging and alerts" says so, and that one store holds one install's destination (C25) |
| G10 | "Repeats at most hourly" was wrong | Fixed in code after the run (DECISIONS "`pager-ledger`", F393 and F296): every isolate shares one ledger, so the docs' "at most hourly" holds again |

Not fixed: G5's build flag is from `web/src/mocks/browser.ts`, which says "the deployed app will set it". A product web
build has not been run hosted from the docs.

## Teardown

The watchdog tore down by prefix and host from 04:08:56Z once the run was marked done. The read-back at 04:17:18Z,
and the harness's own check after it, found nothing named `graft-m8lr9` left on the main, vault or runner accounts:
- no scripts, containers, registry image, buckets, queues, Workflows, custom domain, DNS records or API tokens;
- the zone's `http_ratelimit` entrypoint is gone and the OIDC rule is deleted, so the zone is free.

The secrets step failed: a jq filter in `tests/m8/lr8/teardown.sh` read `.name` from the wrong value. The harness
deleted the 11 secrets by hand: the prefix's nine, `PAGER_DEST`, and genesis's two `graftyard-01ma61sb…` seeds. The
store now holds none of them, and the filter is fixed. The watchdog then started a second time and logged a second
"done" teardown, which found nothing; its $0.28 is the meter's reading after teardown, so the first reading, $2.11,
is the cost. The tester's 1-day operator export token on the install went with the install.
