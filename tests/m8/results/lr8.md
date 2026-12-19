# LR-8: a self-hosted install from the docs alone

**LR-8 passed on 2026-12-19 for $1.86, inside the $4 stop.** A fresh-context agent in its own orb, working only from
`docs/`, `deploy/` and each command's help (main `c2f56d90`), installed and sealed a self-hosted Graftyard at
`git-lr8.graftyard.dev`. It then served a git push, a pull request opened and merged with gh, and one Actions job that
ran to success. The tester logged eight doc gaps; none of them stopped it, and each is fixed in the docs. The run also
found that the CLI's calls to the edge were unbounded (F392), which is fixed in code.

## The run

| | |
| --- | --- |
| Tester | [Amp thread T-01a28b9d-73f3-768f-96be-5fb1fc79f564](https://ampcode.com/threads/T-01a28b9d-73f3-768f-96be-5fb1fc79f564), brief `tests/m8/lr8/brief.md` |
| Install | `01MA5T82NNSA2KTX9X4RNMZYAY`, self-hosted, sealed, prefix `graft-m8lr8`, three sites and one spare (`wnam`) |
| R0 | `7b64c55a79ddd6de5e3a554ec2d0eb2dc1ca637a162407b49ea1556f59795293`, 129 formats enabled |
| Window | 00:04Z (watchdog up) to 01:09:37Z (journeys done); teardown from 01:10:58Z |
| Spend | $1.86 by `tests/fanout/acctcost.py` for the prefix (`tests/m8/raw/lr8/spend.log`), against a $4 stop |

Step start times (UTC): CLI build 00:07:34; step 0 builds 00:07:56, image push 00:17:42; Terraform 00:09:10; `init`
00:11:53; sites 00:24:13; site deploy 00:26:33; genesis 00:28:38, `install` 00:33:50 to 00:48, edge redeploy 00:48:27;
`graft-ops` secrets 00:48:50, Workflows 00:49:24, `graft-ops` 00:49:35, front 00:50:58, site and edge redeploys 00:51:03
and 00:53:34, second Terraform apply 00:54:19; OIDC 00:54:47; R0 00:55:45 (rerun 01:02:53); vault 01:05:36; admin
01:05:55; seal 01:06:24; formats 01:06:29.

## The three journeys

- **Push.** `git push` of `main` to `lr8admin/graft-m8lr8-demo`: "[new branch] main -> main"; `ls-remote` shows
  `f7517c2c`.
- **Pull request.** `gh pr create` opened #1; `gh pr merge 1 --merge` merged it as `c73ad5a9`.
- **Actions.** `graftyard runners register` (runner 196614), then `actions/runner` 2.338.2 with `run.sh --jitconfig`:
  "Job build completed with result: Succeeded" at 01:09:15Z, check run 196609 on `f7517c2c` completed with success.
  The merge commit's run stayed queued, as it should: an ephemeral runner takes one job.

## Cost: the first install pays about $1.30 once

Durable Object rows on sites a, b and c were $1.34 of the $1.64 read at 01:04Z. `graftyard install` creates every
`Tokens` and `Names` shard's group (3,072 and 1,024), and each group's members write their first rows. That is a
one-time cost every customer's first install pays, so `deploy/install/README.md`, "Before you start", and the admin
guide's "What you need" now say so. The plan said about $2; the measured $1.86 sits inside it, but with little room.

## Doc gaps the tester found, and their fixes

| Gap | What the tester hit | Fix |
| --- | --- | --- |
| G1 | The Node deploy tools have no `--help`; they print one usage line that omits flags the runbook uses | "Before you start" says so, and that the runbook's flags are the product's |
| G2 | `wrangler containers push <prefix>gitshard:1` pushed to Docker Hub and was refused: Wrangler 4.153 reads `:1` as a port. Wrangler also needs the Docker socket | Step 0 tags `registry.cloudflare.com/<account>/<prefix>gitshard:v1` and explains both, with `--path-to-docker` for a sudo-only Docker |
| G3 | Genesis names its two keys `graftyard-<install>-…`, with no prefix | Step 5 says these carry the install id and are removed by that name |
| G4 | `install` ran 15 minutes silently | Step 5 and "Before you start" give the time and why |
| G5 | `oidc check` answered 503 from `actions-run-service`, and no install step said how to write the `ActionsOidcKey` slots | Step 4 gives `oidckey.mjs` for both slots before `--oidc`; step 7 explains the 403 and the 503 |
| G6 | Step 8's `install --release` hung 7 minutes on a black-holed connection; the docs called only step 5 rerunnable | Step 5 says `install` is safe to rerun in step 8 too; F390 bounds the call |
| G7 | `vault init` comes after `graft-ops`, whose `vault_status` is final at the seal | Step 7 says to run `vault init` first or redeploy `graft-ops` before R0, for vault paging |
| G8 | `gh api .../actions/runs` (the list) answered 404 | The user guide says which run reads exist and how to find a run's id |

Three more the tester noticed without logging, now in the docs: Node 24 or later (it ran 26), tokens made with the API
as well as the dashboard, and the zone's one rate-limit ruleset, which Terraform names "graftyard rate limits" whatever
the prefix (one install per zone, F370).

## What the CLI fix covers (F392)

The hung step 8 held a connection to the host with 499 bytes unacked and the kernel's backoff at 10, the class R47
attempt 17 met on the Cloudflare API. `Cf` bounded API calls since `06fff46e`; the edge calls did not. Every CLI call to
an install's edge or its Workers now goes through `config::edge()` (20 s to connect, 120 s of silence), and
`an_entry_post_on_a_silent_connection_fails_instead_of_hanging` fails on the old call. The first attempt's process was
gone when checked (`ps -p 32226` empty), so no two installs raced on the `Release` group; the rerun found R0 uploaded
and committed the four `SiteRelease` entries.

## Teardown

The watchdog tore down by prefix and host from 01:10:58Z, after the run was marked done, and a read-back at 01:23Z found
nothing named `graft-m8lr8` on the main, vault or runner accounts: no scripts, containers, buckets, queues, Workflows,
custom domains, secrets (both genesis keys included) or API tokens. The zone's `http_ratelimit` entrypoint and the
Actions OIDC rule are gone, so the zone is free for another install. Two items needed a hand: the site a container
application, whose delete call hung (below), and the registry image `graft-m8lr8-gitshard:1`, which `teardown.sh` did
not cover then and `wrangler containers images delete` removed; it now deletes the prefix's images. The meter's $1.86 is
the last reading before teardown (`tests/m8/raw/lr8/final.usd`); the meter prices only resources that still exist, so it
reads $0 after.

The harness's own teardown met the same class: a `curl` in `tests/m7/wp7/teardown.sh` with no `--max-time` sat on a
black-holed connection for minutes until it was killed by hand. That script's calls are still unbounded.
