# AM4-WP2: the combined hosted row r1 on graft-m4a (2026-12-03)

LF-11's MCP and A5 insights flows, and LM-4's A5 and A6 on a seeded repository (`build/BUILD-PLAN.md`, AM4-WP2), in one row on graft-m4a under the lead's GO: a $4 stop counted from graft-m4a's day total at the start ($3.82). Driver: `tests/am4/hosted/a5-row.sh r1 <step>` and `tests/am4/hosted/a5.mjs`; raw rows in `tests/am4/raw/a5-r1/` and `tests/am3/raw/kill-a5-r1/`. **The row cost $0.74** (graft-m4a's day went from $3.82 to $4.56; the graft-agents-m4a- prefix rounds to $0).

## Setup

- `graftyard apps init` stored the four `graft-m4a-` secrets in the install account's store, registered Apps 3670016 and 3735552 again, and deployed `graft-m4a-mcp` and its aux Worker. The agents account holds no secret named MCP or INSIGHTS, checked after every step.
- Edge day: edge `1ba57e5e` from `2d1aa76a`, every live var kept, 32.48 added to `FORMATS_ENABLED`.
- Site days from `2d1aa76a` with `--insights`, then without it (F206 below), then from `5196577b` with it: sites `7a330052` / `7d9ee7e2` / `3b3dec2e`. They added `GRAFTYARD_INSIGHTS=1`, `GRAFTYARD_EDGE_ORIGIN`, the `INSIGHTS_APP_KEY_A` binding and the compatibility flag `global_fetch_strictly_public`; every other var and the shard image were kept.
- The agents half from the kill row (`tests/am3/hosted/kill/`, tag `a5-r1`): a new Keys entry at Release index 1449.
- `m3org/a5-r1` with `pkg/auth/session.go`, `graftyard-insights` installed on it alone (7190006). X is a Graftyard-run task held live by `refs/heads/hold/<X>`, its scripted harness rewriting the file on each push. Y is `m3-ci` flagged `third_party` with `confine` `refs/heads/y/**`, an `External` task with its own session.

## Results

| Clause | Result | Evidence |
| --- | --- | --- |
| LF-11: MCP flow works with no agents-account secret | **pass** | `coordination.overlaps` and `provenance.why` through `graft-mcp` agree with the edge; agents-account secrets named MCP or INSIGHTS: `[]` |
| LF-11: overlap check runs work with no agents-account secret | **pass** | the insights key lives only in the install store (`graft-m4a-INSIGHTS_APP_KEY_A`) |
| A5: Y's Shared acquire lists X's lease | **pass** (`y` line) | the first `a5` try had no Y token (422 on `graftyard_task` minting for an `External` task); `y` used Y's installation token |
| A5: neutral `graftyard/overlap` run on Y's head before any pull request | **pass**, 8.2 s after Y's push (target 30 s) | `external_id` `refs/heads/y/a5`; lists X's ref with "conflict in pkg/auth/session.go" |
| A5: `/overlaps` and `coordination.overlaps` | **pass** | `conflict`, shared paths `**` and `pkg/auth/session.go` |
| A5: `graftyard_overlaps` under the agent media type; none under the plain one | **pass** | lists X's #4 with `conflict` |
| A5: X's new head gets its own run with X's ref | **pass** | |
| A5 / F146: X's controller passes the verdict naming Y to X's box, and X's harness reads it at `/verdicts` | **pass** | A65 answered for the scripted harness: it polls `/verdicts` every 20 s while held |
| A5: `overlap:<cluster>` labels | **pass** | X's #4 and Y's #5 both carry `overlap:4` |
| A5: `agent:<app>` label on both pull requests | **fail** for Y | X's #4 has `agent:graftyard-agent`; Y's #5 has none. F207 |
| A5: the feed's `verdict` for Y on a poll with Y's `paths` | **fail** | F208: a filtered poll never returns a verdict |
| A6: session log with a `graftyard/verdict` step | **pass** | `GET .../tasks/{X}/log`, schema 1, six verdict steps |
| A6: blame and `/provenance` of Y's line name Y's commit, pull request and linked session; `provenance.why` agrees | **pass** | |
| A6: `graftyard/provenance` check run lists Y's session | **pass** | |
| A6: `/_graftyard/sessions/<X>` renders the log | **pass** | |
| A6: `graftyard_provenance` on `GET .../commits/{sha}` | **not built** | OPEN-QUESTIONS A47; AM3-WP6 owns it |

LF-11 passes. LM-4's A5 fails on two clauses (F207, F208) and its A6 passes except the commit field that AM3-WP6 owns.

## What the row found

- **F206, fixed in `5196577b`.** With the consumer on, the `Insights` and `Notify` consumers committed cursor entries past each other about 5 a second: `m3org/a5-r1` grew from 86 entries to 6,580 in 25 minutes and hook deliveries ran minutes late. `crate::activity::own` now names `Insights`, and the insights consumer reads it. After the site day from `5196577b` the log stayed flat. A site built from a main without `5196577b` must not run `--insights`.
- **F208, cause found.** `ActivityEvent::paths()` returns `None` for `Verdict`, so `matches` drops it from every poll with `paths`. On the live repository before teardown (scratch probes, not kept): a push by Y seen through an unfiltered poll returned `agent_push` then `verdict:conflict` within 11 s; the same through a poll with `paths=pkg/auth/**` returned only `agent_push` for 111 s. LF-14's native test reads `feed::events` directly and never filters, so it missed this.
- **F207, hypothesis.** The consumer resolves `agent:<app>` through the App's `Names` row and its owner's `Authz`. `/agents/apps` lists `m3-ci` (App 131072) with slug `null`, and X's graftyard-agent got its label, so the likely cause is the test App's record rather than the consumer [unverified].
- The feed's ring restarts at a member's first poll and at an install, so `cursor=0` answered 410 after `a5`; that is the designed behavior.

## Teardown

At 18:02Z: hold released, X cancelled (409, already finished), `m3-ci` unflagged, `m3org/a5-r1` deleted, `graftyard-insights` uninstalled, `graft-m4a-mcp` and its aux Worker and the three MCP secrets deleted, the agents container app and box namespaces gone, `teardown.py --sweep --shardkill` exit 0 with no shard container running. The consumer stayed on and `graft-m4a-INSIGHTS_APP_KEY_A` stayed in the store; the fork-mode rerun's site day from `0c8c362c` turned the consumer off again.

## The rerun r2 (2026-12-03, $0.31)

A5's `y` and `feed` lines again, after F208 and F207 were fixed (`decisions/DECISIONS.md`, "`verdict-feed-paths`"), on the lead's GO with a $3 stop counted from graft-m4a's day total at the start ($5.40). Main `a8361460`: the site day with `--insights` (sites `052f4685` / `91800955` / `912069ea`, shard image `40badd3e…`, the one the fork rerun left), the edge day (edge `d095a660`, plain-var diff empty, FORMATS_ENABLED unchanged), `graftyard apps init`, and the agents half (a new Keys entry at Release index 1455). Raw rows in `tests/am4/raw/a5-r2/` and `tests/am3/raw/kill-a5-r2/`.

The `a5` line ran first, since the agents half was new; it carries every A5 clause, so this rerun is A5 whole on the fixed code.

| Clause | r1 | r2 |
| --- | --- | --- |
| The neutral `graftyard/overlap` run on Y's head before any pull request, with `external_id` and X's ref | pass, 8.2 s | **pass, 3.1 s** |
| `/overlaps`, `coordination.overlaps`, `graftyard_overlaps`; none under the plain media type | pass | **pass** |
| The feed's `verdict` for Y on a poll with `paths=pkg/auth/**` (F208) | fail | **pass**: `conflict`, `files: [pkg/auth/session.go]`, the same as `/overlaps'` |
| `feed` line: a held poll with `paths` from the newest cursor while Y pushes again | fail | **pass**: the verdict 6.2 s after the push |
| `feed` line control: from the same cursor, `paths=docs/**` gets no verdict for Y | (not run) | **pass**: 0 events |
| `agent:<app>` and `overlap:<cluster>` on Y's pull request, opened after its push (F207) | fail | **pass**: #2 has `agent:m3-ci` and `overlap:1`; X's #1 has `agent:graftyard-agent` and `overlap:1` |
| X's new head gets its own run; X's harness reads the verdict naming Y at `/verdicts` (F146) | pass | **pass** |

**LM-4's A5 passes.** The `y` line, run after `a5` in this rerun, read FAIL: it opened a second pull request for Y's ref (422, "already exists") and then watched a pull request numbered `null`. Read directly after it, #2 carried `agent:m3-ci` and `overlap:1`, and `graftyard_overlaps` listed X with `conflict`. The driver now reuses the seed's pull request. Its feed check read 410 from `cursor=0`, the designed ring restart.

Teardown at 19:59Z: hold released, X cancelled, `m3-ci` unflagged, `m3org/a5-r2` deleted, `graftyard-insights` uninstalled, the MCP Workers and three secrets deleted, the agents container app deleted with 0 running, no TaskBox namespaces, the `--shardkill` sweep exit 0 and a second sweep at 20:03Z with no shard container running. The consumer stays on with `graft-m4a-INSIGHTS_APP_KEY_A`. graft-m4a's day total read $5.71 at 20:02Z and at 20:04Z.

## Rerun r3 (2026-12-08, $0.34)

A5 and A6 again, so A6 is judged whole now that AM3-WP6 serves `graftyard_provenance` on the commit read (`27c5b3c5`; the `a6` judge from `a4c2c276`). This ran on the lead's GO: a $1 stop counted from graft-m4a's day total at the start ($0.87), with no site or edge day, since the live sites (`288549a4` / `8ec44f50` / `a96f4012`) and edge (`625db7a4`) already carry 32.48 and the field. Driver: `tests/am4/hosted/a5-row.sh <tag> <step>` from main `adf9b8ea`, through apps, agents, repo, install, a5, a6 and teardown. Raw rows are in `tests/am4/raw/a5-r3/` (attempt 1, the `-try1` files) and `tests/am4/raw/a5-r3b/` (attempt 2), with `tests/am3/raw/kill-a5-r3{,b}/`.

**Attempt 1 failed on the agents half's key slots.** X never pushed: the controller refused every git call with "no WORKSPACE App key bound for slot WORKSPACE_APP_KEY_1". Since LF-19 (2026-12-04) the Release view holds `AgentsAppKey` and `WorkspaceAppKey` at slot 1, and the kill row bound slot A only. `a5-row.sh agents` now takes `SLOTS=1`, which works as fork-row.sh's `agents2` does: after `infra` it runs `graftyard agents rotate` for both Apps, commits both PutApps, and binds every script to slots A and B, with `hook` still last. Attempt 1 also ran from a branch without `a4c2c276`. It was torn down clean. Attempt 2's first try on tag r3 got 422 creating `m3org/a5-r3`, because attempt 1's delete keeps the name `Deleted` for 90 days (`design/SHARED.md`, `rest:repos`). It was torn down before any task ran and rerun as tag r3b.

| Clause | r3b |
| --- | --- |
| Agents half with slots A and B: both rotate PutApps ok, a new Keys entry | **pass** |
| X runs and pushes `pkg/auth/session.go` on its work branch; Y's Shared acquire lists X's lease | **pass** |
| The neutral `graftyard/overlap` run on Y's head before any pull request, `external_id` Y's ref, listing X | **pass**, 3.2 s |
| `/overlaps`, `coordination.overlaps` through `graft-mcp`, `graftyard_overlaps` (X with `conflict`, #1); none under the plain media type | **pass** |
| The feed's `verdict` for Y: `conflict`, `files: [pkg/auth/session.go]`, the same as `/overlaps'` | **pass** |
| Y's pull request carries `agent:m3-ci` and `overlap:1`, the cluster's lowest pull request | **pass** |
| X's new head gets its own overlap run; X's harness reads the verdict naming Y at `/verdicts` (F146) | **pass** |
| A6: `GET .../tasks/{X}/log`, schema 1, with a `graftyard/verdict` step for X's verdict | **pass** |
| A6: blame and `/provenance` of Y's line name Y's commit, pull request #2 and session `131072.a5-y-a5-r3b`; `provenance.why` agrees | **pass** |
| A6: the `graftyard/provenance` check run lists Y's session | **pass** |
| A6: `graftyard_provenance` on `GET .../commits/{Y}` under the agent media type: the same pull request, sessions and sources as `/provenance'`, without `commit` and `lines`; none under the plain media type | **pass** |
| A6: `/_graftyard/sessions/<X>` renders the stored log | **pass** |

`VERDICT a5 PASS` (17 of 17 checks) and `VERDICT a6 PASS` (12 of 12). **LM-4's A5 and A6 pass whole**, which closes AM4-WP2's hosted rows. A47 is settled.

Teardown at 06:56Z: hold released, X cancelled (409, already finished), `m3-ci` unflagged, `m3org/a5-r3b` deleted, `graftyard-insights` uninstalled, the MCP Workers and three secrets deleted, the agents container app deleted with 0 running, no TaskBox namespaces, no `graft-agents-m4a-` secret or bucket left, and the `--shardkill` sweep exit 0 with no shard container running. The consumer stays on with `graft-m4a-INSIGHTS_APP_KEY_A`. graft-m4a's day total read $1.21 (row $0.34; the `graft-agents-m4a-` prefix rounds to $0).
