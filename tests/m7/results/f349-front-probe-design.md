# F349: a front probe for `FrontRoll` and `McpRoll` (design 2026-12-11, built 2026-12-12)

**Proposal:** at each gated step, `graft-ops` sends `GET /api/v3/meta` with no credential through the rolled script's N+1 a few times, the way the Workflows day probes its N+1 (`decisions/DECISIONS.md`, "`workflows-probe`"). It also tells the front that the call is a probe, and the probe's verdict comes before the count. A 200 with GHES's meta body, a version report naming the edge, and the front's own version naming N+1 passes. Anything else breaches. With that, F348's front, which routed every request off git's paths to 404, is breached at 1% on a quiet install. Today it commits unjudged. This note goes to the lead before any code (F349's "Settled by").

## The gate is blind on a quiet install, and to a 404

`FrontRoll` and `McpRoll` judge only `GATE_ERRORS`: `graft-front`'s count of answers by version, read by `graft-ops` (`crates/release/src/gate.rs`, `judge_roll` and `judge_errors`). Two things keep it from seeing F348's class of bug:

- **No traffic, no verdict.** Under `STEP_MIN_ANSWERS` (1,000) N+1 is `Starved`. The 1% step commits after its dwell, and the 100% step commits after twice its dwell with an `ALARM` line (`crates/release/src/ops.rs`, `next`). On graft-m7h, R47 row 4 attempt 7 read `Starved(0)` 87 times and committed 1% and then 100%. Attempt 9 did the same while the front was correct (`tests/m7/results/m7-f348-front-roll.md`, "The gate judged nothing again").
- **A 404 is not a 5xx.** `judge_errors` counts `fivexx` and thrown calls only. Under F348 the edge answered `404 Not Found` to every path but git's (`workers/edge/src/lib.rs`: `c.ssh_front && !ssh::front_path(&path)`), so even busy traffic would have passed.

Counting more statuses would not help. A real install answers 404 to many correct requests, and a quiet one still sends none. What's missing is a call whose right answer `graft-ops` knows.

## The probe

### What `graft-ops` sends

In a `FrontRoll` or `McpRoll` gated step, `graft-ops` makes `PROBE_MIN` (3) calls per gate read. Each is `GET https://<host>/api/v3/meta` with no credential, over a new `FRONT` service binding to `graft-front`, and carries:
- `cloudflare-workers-version-overrides: <front script>="<N+1>"` for a `FrontRoll`. An `McpRoll`'s probe does not go through the front: `graft-front` deletes any override a request brings and sends only its own pins (`workers/front/src/lib.rs`, `fetch`), so a probe through it could not reach `graft-mcp`'s N+1. It goes over a second binding, `MCP`, straight to `graft-mcp`, with the override naming `graft-mcp`'s N+1, `x-graftyard-front: 1` so `graft-mcp` reports `x-graftyard-mcp-version`, and the path `GET /.well-known/oauth-authorization-server`: `graft-mcp` has no `/api/v3/meta` and answers that document with no credential and no edge call (`workers/mcp/src/flow.rs`, `serve`);
- `x-graftyard-report-version: 1`, which `graft-front` already honors. It keeps the edge's `x-graftyard-edge-version`, or `graft-mcp`'s `x-graftyard-mcp-version`, on the response and adds `x-graftyard-front-pin`;
- `x-graftyard-probe: 1`, which is new and explained next.

The host is the install's own host, the edge's `HOST` (a new `graft-ops` variable `PROBE_HOST`, set by `workers/ops/deploy.mjs` from the same value). This makes the probe address the same `Endpoint::Rest("/meta")` a client does. On a request whose host the edge does not serve, the probe would test the web shell instead.

### Why the front must say which version ran

The front does not report its own version today. It counts by it, under `errors_key(Script::Front)`, but sends no header. A probe that passes because the override was ignored would then judge N. `workflows-probe` closed that gap by checking the version in the body. The front gets the same check: on a request carrying `x-graftyard-report-version`, `graft-front` adds `x-graftyard-front-version: <own_version>`. That is one line beside the headers it already adds there. A client that does not ask sees nothing new, so no GHES response changes (AGENTS.md's GHES invariant).

`x-graftyard-probe` keeps the probe out of `GATE_ERRORS`'s count: `graft-front` skips `count()` for it. Otherwise each step would add 3 answers per read to N+1's count, and 1,000 at 1% would take about 333 reads. Small, but it makes the count partly synthetic, and the count's whole point is real traffic.

### `gate::judge_front_probe`

The pure verdict sits in `crates/release/src/gate.rs` beside `judge_probe`:

- `Pending` when fewer than `PROBE_MIN` answers were read, or no call answered within the deadline. That is nothing read, as in `probe_gate`.
- **No verdict** (`None`) when an answer has no version. That is a front deployed before this change, which proves nothing, so the count judges alone as before F349. The design said `Pending`, as `judge_probe` treats an unversioned answer, but every read of such a front stays unversioned, so `Pending` would hold the roll forever; the Workflows day's `Pending` waits only for its N+1 to load.
- **`Pass`** only when every answer is status 200 and `x-graftyard-front-version` is present. For a `FrontRoll`: the body parses with `installed_version` equal to `graftyard_wire::ENTERPRISE_VERSION`, the front version is N+1, and `x-graftyard-edge-version` is present. For an `McpRoll`: the body is the server metadata with an `issuer` and `x-graftyard-mcp-version` is N+1.
- **`Breach`** otherwise: a throw, any other status (F348's 404 included), another body, another version. The why names the status and the first 200 bytes, as `GATE_PROBE` does.

`ops::unread` extends its `OVERRIDE_SETTLE` rule (60 s) from `Script::Workflows` to `Script::Front` and `Script::Mcp`: a probe's breach on a deployment younger than that, or one lacking N+1, is not taken, and the step waits.

### How the probe and the count combine

In `Exec::gate`, for a roll whose script is `Front` or `Mcp`:
1. Probe first. `Breach` breaches. `Pending` is pending.
2. On a probe `Pass`, judge `GATE_ERRORS` as today. A `Breach` there still breaches. **A `Starved` there becomes `Pass`**, because the probe judged N+1, which is the point of F349. The step then commits after its dwell, with no `STEP_MIN_ANSWERS` alarm.

`EdgeRoll` is left as it is. The edge's N+1 is judged the same way through the front's count. An edge probe needs a front that sends the override for the edge, which is `Pointers.edge`'s job, not a gate's. Name it as F349's follow-on if the lead wants it.

## What it proves and what it leaves

- **Proves:** N+1 of the front loads, routes the install's host to the edge, reaches it with the edge's own props (F348), and returns GHES's unauthenticated meta byte for byte in `installed_version`. For `graft-mcp`, N+1 loads, is routed to by the front, and answers its own unauthenticated metadata. It does not prove N+1's edge calls, which need a grant.
- **Leaves:** anything that only an authenticated call, a write, or another path hits. A front that routes `/api/v3/meta` right and `/api/v3/orgs` wrong passes. F348's class is the "every request off git's paths" kind, which this catches. A wider probe (a second path, an authenticated read with an install-owned token) costs a credential in `graft-ops` and a write path.
- **Flip:** a hosted front roll that breaks something the probe passed. Then the probe needs the path that broke.

## Cost and failure modes

The probe adds 3 requests per gate read to the install: about 1 a minute per read, only during a `FrontRoll` or `McpRoll`. That is no new failure domain: `graft-ops` already holds service bindings (`WORKFLOWS`), and `FRONT` is one more to an existing script. A front that is down makes the probe throw, which breaches. That is right: a front N+1 that does not answer is the case a roll must stop on. No request path calls the Cloudflare API: the probe is a binding call from `graft-ops`'s cron.

## Build and proof, $0 first

- `gate::judge_front_probe` with a test in `crates/release/src/tests/group/errors.rs`, next to `a_workflows_day_is_judged_on_probes_of_its_n_plus_1`. Inputs where wrong and right differ: F348's 404 `Not Found\n` (breach); a 200 meta from N (breach); a 200 with no front version (pending); 2 answers (pending); a 200 with another `installed_version` (breach); 3 good (pass).
- `ops::next` tests: a `FrontRoll` 1% step on a probe `Pass` with `Starved(0)` counts commits with no alarm; a probe `Breach` pages (`a_front_roll_breach_pages_because_it_carries_no_undo` covers the rest); a breach under `OVERRIDE_SETTLE` waits.
- `workers/front`: `x-graftyard-front-version` only under `x-graftyard-report-version`, and a probe not counted. Edgeboot-style: serve the front's own build in local workerd beside an edge stub that answers like F348's edge (404 off git's paths) and like a correct one, and send the probe; the existing beds have no front, so this is a new small bed, `tests/frontprobe/run.sh`.
- A plant file per AGENTS.md (one plant id from the lead), with mutants: count the 404 as a pass; skip the version check; judge the count first; take a probe breach under `OVERRIDE_SETTLE`.

## Hosted row (needs the lead's GO)

On a sealed test install (graft-m7h's row harness, `BM7SH_ROW`), roll a front-only R1 whose front binds `EDGE` with `{ssh: true}`, F348's bug, put back on purpose in the release bundle, and check that the 1% step breaches on the probe and pages. Then roll a correct R1 and check that the 1% step passes on the probe with `Starved(0)` counts. Cost from attempt 9: $2.61 for one roll; two rolls on a $5 stop [guess]. A plan with install, steps and stop comes before the GO.

## Decisions for the lead

1. The probe judges, and a probe `Pass` turns a starved count into `Pass` (step 2 above). The other option keeps `Starved` and its alarm, using the probe as a breach-only check.
2. `FrontRoll` and `McpRoll` now; `EdgeRoll` left.
3. One path (`/api/v3/meta`, no credential). A second, authenticated path costs `graft-ops` a credential.
4. A new front header `x-graftyard-front-version`, only on requests that ask with `x-graftyard-report-version`. Old fronts give no probe verdict (built as `None`, not `Pending`; see `judge_front_probe` above), so an install sealed before this change keeps today's behavior on its first front roll.

The lead ruled 1 to 4 as proposed (2026-12-11), with the edge probe a named follow-on. Built on branch `f349-probe`: `decisions/DECISIONS.md`, "`front-probe`", holds the evidence.
