# R47 on a sealed install: gate inputs and dwells, and the combined hosted row

A sealed self-hosted install cannot finish a release today. With `GATE` unset, Workflows' `SiteDay` and `OpsRoll` wait
"gate pending" forever, and on a quiet install the 10% and 50% steps of every site day page after twice `STEP_DWELL`.
**Recommendation:** give `OpsRoll` the edge's counts of `graft-ops` answers, give Workflows' day a version-override
probe, and put an operator-signed dwell in each intent, with a floor the group enforces. Build estimate: about 4 days
at $0, then one hosted row of about $3 that needs the lead's GO. Ben decides it with F337 (a).

BM-7's self-hosted rows found the problem. Row 1's roll ran only with `GATE=pass` and 60 s dwells, and `graftyard seal`
now refuses both (F337). The sections below give each gate's real input, the dwell options, and the ids the build
needs.

## Two gates read nothing

`Exec::gate` (`workers/ops/src/exec.rs`) judges a site day on the rolling site's `gate` object, and an edge, front, MCP
or controller roll on `errors_gate`, which sums every voter site's `errors` object. Every other intent answers
`Gate::Pending`, and `ops::next` waits on that with no bound (`crates/release/src/ops.rs`, "gate pending").
`gate::day_versions` matches only `DayTarget::Site`, and `gate::roll_versions` leaves out `OpsRoll`.

| Intent | Traffic it serves | Input that exists | What the gate reads now |
| --- | --- | --- | --- |
| `SiteDay { Workflows }` | Only `graft-ops`' `WORKFLOWS` calls (`/move/<id>`), and only while a move runs. The day starts only while none runs (`design/DESIGN.md`, "Install operations", Release roll, step 3) | None | Pending |
| `OpsRoll` | The edge's `/mint`, `/wrap`, `/unwrap` and `/actions/*` over `OPS`, and its own cron | Each edge isolate's `MintWatch`, which counts `/mint` answers by `x-graftyard-ops-version` and submits the pre-signed `OpsPointer` past `MINT_ERROR_RATIO`. It lives in isolate memory and is never stored | Pending |
| `ContainerDay` (not asked; same gap) | Shard requests from the site scripts | None by image | Pending |

### `OpsRoll`: store the edge's counts

Built on branch `r47-ops-gate` (DECISIONS "`ops-errors`"), ahead of Ben's choice, because every dwell option needs it.
The edge already calls every `graft-ops` answer over one binding, so it can count them as `graft-front` counts the
edge's. Three changes:

1. `graft-ops` sets `x-graftyard-ops-version` on every answer, not only `/mint` (`workers/ops/src/worker_main.rs`).
2. The edge counts each `OPS` answer with `gate::count_answer` into a per-isolate `ScriptErrors` and flushes it every
   `FLUSH_MS` to the `errors` object under key `ops`, as `workers/front/src/lib.rs` `put_errors` does. `MintWatch`
   stays as the undo trigger that needs no `graft-ops`.
3. `gate::roll_versions` takes `OpsRoll`, so `errors_gate` judges it with `judge_roll`.

On a quiet install the 1% step is `Starved` and commits after its dwell (`gate-pool`), and the 100% step has dwell 0,
so the roll finishes with a breach still able to stop it. One gap stays: a cron that crashes on N+1 serves no
answer, so nothing counts it. At 1% only 1% of cron runs land on N+1 [inference; which version a cron trigger runs
during a split is unverified], and N's runs commit the steps.

### Workflows' day: probe N+1 directly

The Workflows script has no traffic during its own day, so no count can judge it. `graft-ops` can instead call
N+1 on purpose: `GET /move/<probe id>` over `WORKFLOWS` with a `cloudflare-workers-version-overrides` header naming
N+1, which reaches a version at any percentage (the same header the edge sends for `OpsPointer`; [measured, row 4
attempt 7, `tests/m7/raw/bm7sh-10/probes.jsonl`]: 40 of 40 probes reached N+1 at 1%, 10% and 50%). A pass is
`{"status":"absent"}` from N+1 on `PROBE_MIN` runs in the step (3 proposed), and a breach is a thrown call, a 5xx, or
another body. `workers/workflows/deploy.mjs` binds `VERSION` metadata so the answer names its version, and the probe
checks it. That binding is new, so only installs sealed after it ship get it (F337 (a) and (c)).

The probe proves N+1 loads and routes. It does not run a Workflow instance on N+1: Cloudflare runs new instances on
"the newest Workflow code" [doc], and which version that means during a split is unverified. A move is the only
real test, and the day is defined to run with none in flight.

## The design's dwells stall a quiet install

`STEP_DWELL` (2 h) and `FIRST_DAY` (24 h) exist so a step gathers `STEP_MIN_ENTRIES` or `STEP_MIN_ANSWERS` (1,000)
before it is judged. Release roll order on a three-site install with no spares, from `ops::steps`:

| Intent | Steps and dwells | Time |
| --- | --- | --- |
| `SiteDay` x 3 | drain, 1%, 10%, 50% at 2 h each, 100%, undrain, 24 h first day | 30 h each, 90 h |
| `SiteDay { Workflows }` | 1%, 10%, 50% at 2 h, 100% | 6 h |
| `EdgeRoll` | 1%, 10%, 50% at 2 h, 100% | 6 h |
| `OpsRoll` | 1% for 24 h, 100% | 24 h |
| `FrontRoll` | 1% for 24 h, 100% held 2 h | 26 h |

That is about 152 h, more than 6 days per release, before `McpRoll` and any `ContainerDay`. On a busy install the time
buys a judged gate. On a quiet one it buys nothing, and it fails outright. A 10% or 50% step that is still `Starved`
after twice its dwell pages and does not advance (`ops::next`, "STEP_MIN_ENTRIES"), and so does a `FrontRoll`'s 100%
step. R38 measured about 130 N+1 entries a minute at 10% under 3,250 writes a minute on graft-m4a. An install with a
hundredth of that load reaches about 300 in 4 h, so each site day stops at 10% until the operator sends `Halt` or
`Abort` [inference from R38's rate].

Shorter dwells alone do not fix that. The step still pages, only sooner.

## Options

| Option | What changes | Fixes the stall | Cost to build |
| --- | --- | --- | --- |
| A. Keep the constants | Nothing | No: about 6 days per release, and a quiet install pages at 10% | $0 |
| B. Operator-signed dwell in the intent | `SignedIntent` carries `dwell: Option<{step, first_day}>`. `release roll --step-dwell --first-day` sets it under the customer key, the group refuses one below a floor (proposed 10 min and 1 h), and `ops::steps` uses it before the build default | Dwell only | About 1.5 days, needs a Release format |
| C. Install-wide dwell in a customer-signed entry | One new entry sets the dwells for every later intent | Dwell only | About the same as B, plus one more fold field |
| D. Starved steps commit, alarmed | Extend `gate-pool` from 1% to every step: a `Starved` step with no breach commits after its dwell with a `STARVED` alarm, not a page | The stall | About 0.5 day, reverses part of `gate-pool` |

**Recommended: B with D.** B lets the operator pick per release, for example 15 min steps for a hotfix and the
design's dwells for a large one. The value sits in the signed entry, so `decide` stays pure and replay reads the same
dwell, and the seal keeps refusing `STEP_DWELL_MS` and `FIRST_DAY_MS`. C fixes one value for every release and adds a
second place to look. D is what makes a quiet install finish at all. It keeps every breach rule, because a breach
judges at any count (`judge_errors`, `judge_site`'s exceptions and step-downs), and it gives up only the share rules,
which a starved step never judged anyway. D needs its own DECISIONS entry, because it changes the paging rule that
`gate-pool` and `gate-errors` kept for every step after 1% ("dwell up to twice, then page"), and no flip line of
either covers a quiet install.

## Build at $0, then one hosted row

| Piece | Where | Proof at $0 | Days |
| --- | --- | --- | --- |
| `OpsRoll` counts | `workers/ops/src/worker_main.rs`, `workers/edge/src/lib.rs`, `crates/release/src/gate.rs` | `crates/release` in-memory roll judged on stored counts, a breach at 1%, one plant; `tests/edgeboot/run.sh` and `PRODUCT=1` | 1 |
| Workflows probe | `workers/ops/src/exec.rs`, `workers/workflows/deploy.mjs`, `move.mjs` | `crates/release` gate on probe results; `workers/workflows/tests/move.test.mjs` for the probe answer | 1 |
| Intent dwell (B) | `crates/release/src/types.rs` encoding, `group.rs` floor refusal, `ops.rs` `steps`, `cli/src/release.rs` | Encode and decode round trip; the floor refused in `decide`; existing history replayed through the new refusal (`Replica::extend`), as AGENTS.md requires | 1.5 |
| Starved commits (D) | `crates/release/src/ops.rs` `next` | In-memory site day with a starved 10% step that commits with an alarm, and one that breaches | 0.5 |

About 4 days in total. The version override cannot be shown in local workerd, which has no gradual deployments, so
one hosted row has to show it: a sealed install rolls one release with the design's floors and 15 min intent dwells.
That would take about 6 h of wall time at roughly $3 [inference from rows 1 and 2's $1.85 to $2.79 over about 3 h],
and it needs the lead's GO.

## Ids and decisions needed

- Ben: B with D, or another option.
- The lead: one Release format version for the intent's dwell field, and plants for the `OpsRoll` gate, the probe and
  the floor refusal. F337 (a) must land first, because a sealed install can enable a new format only through
  `FormatsEnable`, which F337 (a) covers.

## The combined sealed row (row 4 on graft-m7h, plan, needs the lead's GO)

Everything in it is built at $0: the `OpsRoll` counts, B, D and the Workflows probe (main 9d40d608), and (1),
`install --release` (branch `r47-ops-gate`, DECISIONS "`install-release`"), plus WP14's F337 (a) on `m7-f337a`.
**Recommendation:** run once WP14's `m7-f337a` is on main, as one row of `tests/m7/hosted/bm7sh.sh` with
`BM7SH_ROW=4`. Stop at $5 on the `graft-m7h` prefix; the UTC day's cap is $8. That day had $0.61 on the account
and $0 on the prefix by 02:17Z on 2026-12-09.

| Phase | What it does | Pass |
| --- | --- | --- |
| start to vault | As row 3 (Terraform, `init --mode self-hosted`, sites, genesis, ops, front, vault), from a main tree. The deploy tools upload unbundled | Each phase as row 3 |
| r0 | R0 from the same builds the tools deployed: `site/`, `edge/`, `front/`, `ops/`, `workflows/` and `formats.txt` naming 48.3 and F337 (a)'s formats, signed by the release key; then `install --genesis ... --release R0 --executor --key` | `ReleaseUploaded` R0 with 8 versions and 4 `SiteRelease`s (3 sites, 1 spare) under the customer key; a deliberately changed module first refuses, naming it |
| seal | `seal --executor` with no `GATE`, `STEP_DWELL_MS` or `FIRST_DAY_MS` | Sealed, and every deploy tool refuses |
| enable | `FormatsEnable` 48.3, then 32.19, 20.3, 16.3, 17.3, 18.4, 21.12 (F337 (a)) | Each 201 with no roll before it; one tried before the spare's `SiteRelease` refuses `NotReported` (a control at install time) |
| roll | R1 (R0 plus a marker per folder, and a `graft-ops` that answers 500 on `/wrap` for a planted window, no) with `release roll --step-dwell-s 600 --first-day-s 3600`: three site days, the spare, Workflows, edge, ops, front | Every intent to `IntentDone` on real gates: no `GATE`; the Workflows day passes on 3 probes per read naming N+1; `OpsRoll` judged on stored counts; quiet steps commit with `ALARM` lines, none pages |
| actions | The `on: push` job on an unmodified runner (F337 (a)'s flags on) | Job `Success` with a job token |
| teardown, spend | As row 3 | Read-backs empty; spend below the stop |

Time: about 3 h of setup as row 3, then about 8 h of roll at floor dwells (3 site days of 3 x 10 min plus 1 h first
day, the spare the same, Workflows 30 min, edge 30 min, ops and front 1 h each), so about 11 h of wall time.
Cost estimate about $3.50 [inference: rows 1 to 3 cost $1.61 to $2.79 over about 3 h, mostly containers, and the
roll's 8 h runs graft-ops' cron and the sites at idle]. Stops: $5 on the prefix, read before each phase and every
5 minutes in the roll loop; a step held 30 minutes past its dwell; any page. At a stop, graft-ops' cron goes off
and the row tears down.

Not in this row: an undo on a real breach (BF-7's path, measured in memory and by BM-5), and `McpRoll`, which a
self-hosted install without MCP skips.
