# The per-group front for BF-62: a plan (2026-12-11, the lead's GO to plan, no build)

**Recommendation.** Build the front as `GroupFront`, a Durable Object class in its own Worker script per site
(`<site>-front`), never in the site script. In five phases it moves a hot group's client calls off the leader
isolate. The leader then holds about two calls per front instead of one per command. Each phase ends in a $0 bed check
that a plausible wrong build fails. The work is about 27 agent days, or 31 to 32 with `/read_many` (the earlier estimate
was 25 to 32). The BF-62 full-size rerun comes last, at an expected $112 to $137. I ask Ben for a $140 stop on that
row, since $130 leaves no margin at the high end. Two calls need the lead before any build: the separate script, and an
optional $6 to $8 calibration row before the full row.

BF-62's gate stays at 50 commands a second on 7 GB members (`FRAME.md`, "Operator decision, 2026-12-11"). Bed F1 showed
that a leader whose dependency reads take about 0.3 s holds one term and answers every command at 4/s, where the
hosted reads answered 62% (`m7-wp4-bf62.md`, "F0 to F3 and the search cut"). The hosted reads are slow because they
queue behind the leader isolate's open client handlers: transit is 102 ms plus 4.74 ms per open handler (r 0.97), and
the first read leaves 1.75 s late at 50/s ("F334 single-entry trace"). The front removes those handlers. The rest of
this page covers the two changes to plan (iii), then the phases, the design changes, the invariants, the sizes and the
rerun.

## Two changes to plan (iii) as written on 2026-12-08

**The render stays at the leader.** Plan (iii) put the 2xx render in the front. But `Host::reply_json` renders from the
leader's fold, and a split parent's reply first fetches the rows it missed from the metadata child
(`workers/site/src/member.rs`, `done`). So a front that renders would need the fold, which it cannot have. The leader
keeps rendering, and `Acked` stays where it is. The front passes the leader's `done` bytes to the edge without
touching them. That makes the GHES invariant simpler, since no render moves. It also leaves the render's CPU on the
leader, about a third of its CPU with decide and apply ("F334 row (7)"). That CPU is lever 2, which 50/s does not need.

**The front lives in its own script, not the site script.** Cloudflare says Durable Objects of one class can share an
isolate, and different object IDs do not guarantee separate isolates [doc: Durable Objects architecture guidance].
Whether two classes of one script share isolates is not documented, and we assume they can [unverified]. Our members
already share isolates: one member's panic rebuilds its neighbours' wasm instance [measured, `tests/m2/results/m2-wp1.md`,
"The root cause"]. A `GroupFront` in the site script, on the leader's site, could land in the leader's isolate and move
nothing. An isolate runs one script's code, so a front in its own script cannot share the members' isolate
[inference]. This choice also eases the site-day rule: a new front-script version resets fronts, never members.
- **Decision for the lead (1):** take the separate script (recommended), or the site script with a hosted check of
  isolate separation first.

## How the front works

- **Routing.** The edge sends a repository command to `GroupFront` named `front:<chain>`, through binding `FRONT_<site>`
  on the site where the edge last heard the group's leader. With no known leader it uses the chain's home site. The
  edge keeps `commit_hedged` as the fallback and uses it whenever the front call fails or the front answers
  `noFront`.
- **Admission.** The front applies `inbound-bound`'s shape to client calls. Its bound is INBOUND_HOLD times the
  answered rate the leader reports in every reply. The shed body is unchanged: a 200 `{"busy": true, "overloaded":
  ...}`, which the edge already renders as 503 or 429. The leader keeps its own `inbound-bound` for direct calls on the
  fallback path.
- **Forwarding.** On each turn, the front sends the commands it admitted as one `/commit_many` with `hold_ms` 0, so the
  leader answers tickets at once and holds no call. The front sends each request id to one leader at a time and
  re-sends it under the same id after `NotLeader`, which is the edge's rule today. The leader's own admission
  (`commit_as`: Agent shares, AGENT_WAIT, `Full`) is unchanged.
- **Waiting.** One `/outcomes` long poll per front lists the tickets it waits on. The leader answers as tickets
  resolve, with each one's rendered `done`, or after COMMIT_HOLD. This is the one new leader route. Like `/outcome`, it
  waits only on resolution, never on the quorum itself.
- **What the leader holds.** About two calls per front (one `/commit_many`, one `/outcomes`), plus `/raft` and the
  reads, instead of one per command. At 50/s that is about 10 to 20 open calls, where today's leader held up to 1,400
  ("F334 row (5)"). The transit fit puts 10 to 20 at 0.15 to 0.2 s [inference].

## Phases

Every phase runs on the two-process bed from phase 0. The site and edge scripts run in one workerd, as in fullbed, and
the front script runs in a second workerd. The fronts then use their own thread, and the leader's thread does only
member work [inference: the two processes reach each other's objects through wrangler's dev registry; if they cannot,
the front calls the site's dev port over HTTP]. The bed cannot reproduce the hosted outbound queue exactly, since its
ceiling is one thread's CPU ("F354 in the bed"). It proves the wiring, the handler counts and the CPU half. The hosted
calibration row (optional, below) proves the read lag.

| Phase | Work | Bed check ($0) | A wrong build it fails | Agent days |
| --- | --- | --- | --- | --- |
| 0. Design and bed | The DESIGN and DECISIONS edits below; `scripts/cost.py` for the front's requests and duration; `tests/frontbed/` as fullbed plus a second workerd with an empty front script; a baseline of today's build | Today's build on the two-process bed matches F0 and F1 (one term, answered share within 5 points). `cpumain.sh` reads each process's main thread separately | A harness that runs both scripts in one process shows one thread at the sum of the two, so the per-process CPU check fails | 3 |
| 1. Pass-through front | `GroupFront` class and script, `FRONT_<site>` bindings on the edge, routing by the cached leader, fallback to `commit_hedged`. One forward per command, held as the edge holds it today (no batching yet) | F1's knobs at 4/s through the front: (a) one term, at least 90% answered; (b) the edge's body for every 2xx through the front equals the edge's render of the leader's own outcome for that request id, read afterwards; (c) zero BF-12 `dup` rows; (d) the front reset every 30 s by a test fault: every command answered, the clients' acknowledged comments all read back, zero `dup` | A front that mints a new request id on re-send makes `dup` rows; one that answers before the leader's outcome fails (d)'s read-back; one with no fallback 503s while reset | 5 |
| 2. Batching and the held waits | `/commit_many` per turn at `hold_ms` 0, the `/outcomes` long poll, front admission with the leader's reported rate, and the leader's answered rate in its replies | (a) At 4/s on F1's knobs: the leader's open client-marked handlers (`clientBound.open`) at p99 4 or fewer, against hundreds without the front; answered at least F1's 100%. (b) At 8/s, the rate where today's build moved leadership 10 times with 49% 503s on this bed: one term, at least 90% answered, the leader's main thread under 95% | A front that still holds one leader call per command keeps `clientBound.open` in the hundreds. One that forwards commands one by one moves the leader's CPU but not the open count | 9 |
| 3. Leader moves and failures | The front follows the leader to its new site: it answers `noFront` when the leader is elsewhere, and the edge re-routes. Re-sends on `NotLeader`. Simulator: a client model through a front in `crates/raft/tests/sim.rs`, with a front reset mid-batch, a leader change under a front, and a front on a lost site, over the 2,000-seed sweep. Lifeboat and evaluation keep the front off, so the edge goes direct | (a) Transfer the leader every 60 s during a 4/s load: each transfer is followed within 2 s by commands answered from the new leader, and there are zero `dup` rows. (b) Stop the front process mid-load: the edge falls back, at least 90% answered over the minute. The simulator's linearizability check passes on every seed | A front that keeps sending to the old leader stalls after a transfer, and the answered share falls under the line. One that re-sends without the id duplicates and the simulator fails | 5 |
| 4. Real reads at the 7 GB storage stand-in | No new mechanism. Reads come off the stand-in (`d` off) and run for real, with storage at `c30+1000,a80-700`. The plants for phases 1 to 3. edgeboot, both modes. evalbed once to show the evaluation bundle unchanged | At 4/s and 8/s: one term, follower transit p99 under 1 s, at least 90% answered, and the leader's real first dependency read reaching its callee within 100 ms p50 (`/deps_log`, `entrytrace.py`), against today's build on the same bed at 8/s | A front that queues commands past their batch makes reads fine but answers fall; one that leaves handlers on the leader fails the 8/s line | 3 |
| Reserve: `/read_many` | One read call per shard site per batch, only if phase 4 or the calibration row shows reads over 0.3 s with the front in | The same lines with reads grouped by site | | 4 to 5 |
| **Total** | | | | **25, plus 2 for DESIGN rewrites as the code teaches; 27, or 31 to 32 with the reserve** |

Each phase also passes its native tests, clippy, the four design checks and the leak scan, and merges on its own
branch. Phases 1 to 3 change `crates/lookup` and the edge, so each runs edgeboot in both modes.

## The DESIGN and DECISIONS changes (phase 0)

- **Shape.** A `GroupFront` sketch beside the write path: its name, routes (client `/commit`; leader-bound
  `/commit_many` at `hold_ms` 0; `/outcomes`), its admission, and the `noFront` answer. The write path's text gets the
  front between the edge and `commit`. `inbound-bound` gets its second home.
- **Invariants.** None changes. The section states that the front holds no `Acked`, decides nothing and appends
  nothing.
- **Commit and read paths.** The edge's path through the front, and the fallback.
- **Failure modes.** A new component, `group fronts`, with a row for each of the eight classes. It is a new failure
  domain (a Durable Object class and a script):
  - *instance*: a front resets, and its client calls fail. The edge re-sends under the same id, through the front or
    directly. A command the leader admitted is answered there, and one it never saw is sent again.
  - *data-center* and *region*: a front's site is lost. The leader is then on another site, so the edge's re-route
    finds that site's front, or goes direct.
  - *provider-wide*: as `chain groups`. The front adds no storage of its own.
  - *control-plane*: the script and class exist from install. The front stores nothing, so the empty class migration
    needs no data step.
  - *bad-deploy*: a front script of a bad release breaks that site's fronts. The edge goes direct, so the group runs as
    today. Front bytes are the leader's bytes, so a render defect cannot come from the front.
  - *bad-config*: a front bound to the wrong site adds one hop. `noFront` re-routes it.
  - *noisy-tenant*: a viral group's backlog fills its front's isolate, not the leader's. The front's own bound sheds
    the backlog with today's shapes.
- **Deployment modes.** A `group fronts` row: one front script per site script in all three modes; off on workerd
  (lifeboat, evaluation), where the edge goes direct.
- **Install operations and site days.** The front script is created at install, beside each site script. It rolls on
  its own site's day, after the members, and a front-only version may roll alone, since it resets no member.
- **Stack and Cost.** The Durable Objects row names the fronts. `cost.py` charges one more request per command and the
  fronts' duration, about $0.15 a million commands plus a few cents an hour per hot group [inference from
  `research/prices.json`, `cf.do.requests` and `cf.do.duration`].
- **DECISIONS.** `group-front`: the decision, the two changes above, the options that lost (render in the front; the
  front in the site script; a lower BF-62 rate; fix 1 alone), the evidence (F0 to F3, the trace row, the transit fit),
  and the flip. The flip: if the calibration row shows the leader's first read still 1 s late with fewer than 20 open
  handlers, the queue is not the handlers, and the front is the wrong lever.

## How each phase keeps `decide` pure and one entry in flight

- **`decide` is unchanged in every phase.** The front forwards each command's bytes as the edge sends them today.
  The leader reads each dependency through `fresh` after it admits the batch's commands, as now, so a command held at
  the front waits longer before its read but never uses an earlier one. A revocation acknowledged before the leader
  admits a command still binds it. No new refusal enters any `decide`, so nothing needs replay or an activation point.
- **One entry in flight is unchanged.** The front never appends or cuts. `/commit_many` already feeds the leader's
  queue, and the cut, read-ahead and append are the leader's, as now. A follower still verifies k+1 after applying k.
- **`Acked` only inside `outcome`.** The front never sees an `Acked`, only the leader's rendered `done`. `/outcomes`
  resolves a ticket on the same path `outcome` does.
- **A command in flight at one leader.** One sender per request id: the front while it lives, then the edge, under the
  same id. The leader's request-id join makes a second arrival a join, not a second command, and phase 1's and phase
  3's `dup` checks prove it.
- **GHES bytes.** No render moves. Phase 1's (b) compares the bytes, and the byte-diff rows rerun on the front path in
  phase 4.

## The BF-62 full-size rerun (after phase 4; the operator's spend)

The same row as graft-m7full ("The full row's rate and cost"), on main with the front: seed to 7.0 GB a member, 50/s
of the mix until the leader crosses `SPLIT_AT` on its own, then the restore, the slim and the half check.

| Phase | Low | High | Basis |
| --- | --- | --- | --- |
| Install, site day, about 960 users | $2 | $3 | plan |
| Seed to 7.0 GB a member | $21 | $22 | graft-m7full measured about $21 |
| Load, about 400,000 to 415,000 commands | $44 | $54 | $110 to $130 a million |
| Child restore | $30 | $39 | plan |
| Slim, and idle while it slims | $13 | $17 | plan |
| `MetaHalf` check and teardown | $1 | $1 | plan |
| Fronts (requests and duration) | $0.5 | $1 | `cf.do.*` [inference] |
| **Total** | **about $112** | **about $137** | |

- **The ask for Ben:** a $140 stop. With the seed's measured cost, the high end ($137) passes $130 in the slim, and that
  would stop the row on its last stage.
- **Optional, decision for the lead (2):** one calibration row first: graft-m7cal's shape, 50/s for 90 s on a 0.45 GB
  member, $6 to $8, under the usual $10 stop. It passes when the leader's first dependency read leaves within 100 ms
  p50 at 50/s (1.75 s on the trace row), term 2 holds, and at least 95% is answered. It is the one test of isolate
  separation and the read lag that the bed cannot give, and it costs less than a tenth of a failed full row.

## Not in this plan

No build, no hosted work and no seal-batch pricing until the lead's review. `f354-fix1` (`9678d915`) stays held.
Lever 2 (render and apply CPU) and 150/s are not needed for BF-62's 50/s and are not planned here.
