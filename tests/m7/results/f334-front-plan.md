# The per-group front for BF-62: the plan (2026-12-11, approved by the lead, built phase by phase)

**Plan.** Build the front as `GroupFront`, a Durable Object class in its own Worker script per site (`<site>-front`).
It batches a group's client commands into the leader's existing `/commit_many` and relays the leader's bytes, so the
leader holds one call per front per window instead of one per command. Five phases each end in a $0 bed check that a
plausible wrong build fails, about 25 agent days in all, or 29 to 30 with `/read_many`. A hosted calibration row runs
after phase 2 as the approach's flip test. The BF-62 full-size rerun comes last, at an expected $112 to $137, and its
$140 stop goes to Ben with the rerun plan after phase 4.

The lead approved this plan and gave GO to build it phase by phase (T-01a17bda, 2026-12-11):
- the separate front script;
- the calibration row after phase 2, not before the full row;
- no format version, because the front sends only what an N leader already takes;
- plants 480 to 482.

BF-62's gate stays at 50 commands a second on 7 GB members (`FRAME.md`, "Operator decision, 2026-12-11, the lead
decides BF-87, BF-62, the front and graft-m3f's site day"). Bed F1 showed that a leader whose dependency reads take
about 0.3 s holds one term and answers every command at 4/s, where hosted-speed reads answered 62% (`m7-wp4-bf62.md`,
"F0 to F3 and the search cut"). The hosted reads are slow because they queue behind the leader isolate's open client
handlers. Follower transit is 102 ms plus 4.74 ms per open handler (r 0.97, "F334 leader drain"), and at 50/s a batch's
first read left 1.75 s late ("F334 single-entry trace"). The front removes those handlers. The rest of this page covers
three choices, how the front works, the phases, the invariants and the rerun. The design text is in
`design/DESIGN.md`, and the decision is `decisions/DECISIONS.md`, "`group-front`".

## Three choices that shape it

**The render stays at the leader.** `Host::reply_json` renders from the leader's fold, and a split parent's reply first
fetches the rows it missed from the metadata child (`workers/site/src/member.rs`, `done`). A front that rendered would
need the fold, which it cannot have. So the leader keeps rendering, `Acked` stays where it is, and the front passes the
leader's `done` bytes to the edge untouched. No render moves, which keeps the GHES invariant simple. The render's CPU
stays on the leader: about a third of its CPU, with decide and apply ("F334 row (7)"). That CPU is lever 2, which 50/s
does not need.

**The front lives in its own script, not the site script.** Cloudflare says Durable Objects of one class can share an
isolate, and different object IDs do not guarantee separate isolates [doc: Durable Objects architecture guidance].
Whether two classes of one script share isolates is not documented, so we assume they can [unverified]. Our members
already share isolates: one member's panic rebuilds its neighbours' wasm instance [measured, `tests/m2/results/m2-wp1.md`,
"The root cause"]. A `GroupFront` in the site script, on the leader's site, could land in the leader's isolate and move
nothing. An isolate runs one script's code, so a front in its own script cannot share the members' isolate
[inference]. A front-only version also resets no member, so it rolls without a member site day.

**The front uses the leader's existing `/commit_many`, with no new route.** Product `/commit_many` takes `{"cmds":
[<the edge's /commit bodies>]}` and answers `{"results": [...]}`. Each result is the leader's render (`done`), its
ticket (`admitted`) or the error, and it comes from `commit_all_held`, the function `/commit` itself calls. Each
command is held up to COMMIT_HOLD, as it is today.
- That route and reply are the same in graft-m3f's current build (`6966b4445`) and its site-day build (`3c2ffceb`).
- The cases where `/commit_many` answers differently from `/commit` are an undecodable body, a restore-gated voter and
  a batch-wide shed. For each, the front falls back to one `/commit` per command, or relays the answer to each
  command (DECISIONS, "`group-front`").
- So the front adds no message and no field, and needs no format gate.

## How the front works

- **Routing.** The edge sends a repository command's `/commit` body to the `GroupFront` named `front:<chain>`, through
  binding `FRONT_<site>` on the site where it last heard the group's leader. With no known leader it uses the chain's
  home site. On a failed front call or a `noFront` answer it goes direct, through `commit_hedged` as today.
- **Admission.** The front counts its own client calls under `inbound-bound`'s rule and sheds with the same 200
  `{"busy": true, "overloaded": ...}`, which the edge already renders as 503 or 429. It marks its calls to the leader
  with `CLIENT_CALL`, so the leader's own `inbound-bound` still counts them. A batch the leader sheds is answered shed
  to each command in it.
- **Batching.** The front collects the commands it admitted within FRONT_WINDOW (50 to 100 ms [guess], set by the
  phase 2 bed) and sends them as one `/commit_many` to the leader. It relays each result to its command's edge byte for
  byte, as the reply to that edge's `/commit`. An `admitted` result goes to the edge, which asks `/outcome` once, as
  it does today.
- **Re-sends.** The front sends a request id to one leader at a time. After `NotLeader` it re-sends under the same ids
  to the leader named, and answers `noFront` when it cannot reach a leader. On a non-JSON or non-2xx `/commit_many`
  answer it sends each command of that batch as its own `/commit`. The leader's own admission (`commit_as`: Agent
  shares, AGENT_WAIT, `Full`) is unchanged.
- **What the leader holds.** One held `/commit_many` per front per window, each held at most COMMIT_HOLD. At 50/s with
  a 50 ms window, that is about 2 to 3 commands a call. The leader then holds a few calls per front at once, and at
  most COMMIT_HOLD / FRONT_WINDOW (20) if every call is held to the end, plus `/raft` and the reads. Today's leader
  held up to 1,400 ("F334 row (5)"). The transit fit puts fewer than 20 open handlers under 0.2 s [inference].

## Phases

Every phase runs on the two-process bed from phase 0:
- the site and edge scripts run in one workerd, as in fullbed;
- the front script runs in a second workerd, so the fronts use their own thread and the leader's thread does only
  member work [inference: the two processes reach each other's objects through wrangler's dev registry; if they
  cannot, the front calls the site's dev port over HTTP].

The bed cannot reproduce the hosted outbound queue exactly, since its ceiling is one thread's CPU ("F354 in the
bed"). It proves the wiring, the handler counts and the CPU half. The calibration row after phase 2 proves the read lag.

| Phase | Work | Bed check ($0) | A wrong build it fails | Agent days |
| --- | --- | --- | --- | --- |
| 0. Design and bed | The DESIGN and DECISIONS edits below; `scripts/cost.py` for the fronts' requests and duration; `tests/frontbed/` as fullbed plus a second workerd with an empty front script; a baseline of today's build | Today's build on the two-process bed matches F0 and F1 (one term, answered share within 5 points). `cpumain.sh` reads each process's main thread separately | A harness that runs both scripts in one process shows one thread at the sum of the two, so the per-process CPU check fails | 3 |
| 1. Pass-through front | `GroupFront` class and script, `FRONT_<site>` bindings on the edge, routing by the cached leader, fallback to `commit_hedged`. Each command sent as its own `/commit` and held as the edge holds it today (no batching yet) | F1's knobs at 4/s through the front: (a) one term, at least 90% answered; (b) **hard line:** the edge's body for every 2xx through the front equals the edge's render of the leader's own outcome for that request id, read afterwards; (c) **hard line:** zero BF-12 `dup` rows; (d) the front reset every 30 s by a test fault: every command answered, the clients' acknowledged comments all read back, zero `dup` | A front that mints a new request id on re-send makes `dup` rows; one that answers before the leader's outcome fails (d)'s read-back; one with no fallback 503s while reset | 5 |
| 2. Batching | Batched `/commit_many` per FRONT_WINDOW (50 ms), the per-command relay of `results`, the fallbacks to `/commit`, the front's own admission, and one held `/outcome` per leader for the window's `admitted` tickets (the lead's rerun ruling, 2026-12-12) | (a) At 4/s on F1's knobs: the leader's open client-marked handlers (`clientBound.open`) at p99 4 or fewer, every command answered, the byte and `dup` hard lines of phase 1 held. (b) At 8/s: one term, at least 90% answered, `clientBound.open` p99 under 20. The leader's main thread is information only on this bed: the edge shares its process, and the no-front control sat at 95% at 8/s. The calibration row judges CPU and the flip | A front that still holds one leader call per command keeps `clientBound.open` in the tens. One that drops or reorders a batch's results fails the byte line. One that takes an unresolved older ticket as done fails the read-back line. One that never flushes a partial window stalls at 4/s | 7 |
| Calibration row (hosted, after phase 2) | Phase 2's build on graft-m7cal's shape, 50/s for 90 s on a 0.45 GB member | Pass lines below. **On a failed flip, stop and bring the lead the trace before phase 3** | | 0.5 |
| 3. Leader moves and failures | The front follows the leader to its new site: it answers `noFront` when the leader is elsewhere, and the edge re-routes. Re-sends on `NotLeader`. Simulator: a client model through a front in `crates/raft/tests/sim.rs`, with a front reset mid-batch, a leader change under a front and a front on a lost site, over the 2,000-seed sweep. Lifeboat and evaluation keep the front off, so the edge goes direct | (a) Transfer the leader every 60 s during a 4/s load: each transfer is followed within 2 s by commands answered from the new leader, and **(hard line)** zero `dup` rows. (b) Stop the front process mid-load: the edge falls back, at least 90% answered over the minute. The simulator's linearizability check passes on every seed | A front that keeps sending to the old leader stalls after a transfer, and the answered share falls under the line. One that re-sends without the id duplicates, and the simulator fails | 5 |
| 4. Real reads at the 7 GB storage stand-in | No new mechanism. Reads come off the stand-in (`d` off) and run for real, with storage at `c30+1000,a80-700`. The plants for phases 1 to 3 (480 to 482). edgeboot, both modes. evalbed once to show the evaluation bundle unchanged | At 4/s and 8/s: one term, follower transit p99 under 1 s, at least 90% answered, and the leader's real first dependency read reaching its callee within 100 ms p50 (`/deps_log`, `entrytrace.py`), against today's build on the same bed at 8/s | A front that queues commands past their window makes reads fine but answers fall; one that leaves handlers on the leader fails the 8/s line | 3 |
| Reserve: `/read_many` | One read call per shard site per batch, only if phase 4 or the calibration row shows reads over 0.3 s with the front in | The same lines with reads grouped by site | | 4 to 5 |
| **Total** | | | | **23.5, plus about 2 for DESIGN rewrites as the code teaches: about 25, or 29 to 30 with the reserve** |

Phase 2 is 2 days smaller than in the first plan, because it builds no new leader route.

Each phase:
- runs on its own branch from the current main;
- passes its native tests, clippy, fmt, the four design checks (with plants) and the leak scan;
- goes to the lead to merge.

Phases 1 to 3 change `crates/lookup` and the edge, so each also runs edgeboot in both modes.

## Phase 0 and phase 1 on the bed (2026-12-12)

**Phase 1 passes all four lines.** Through the front, every arm answered 1,080 of 1,080 commands with no 503. Every 2xx
matched the leader's own outcome, every voter counted zero `dup` rows, and with the front reset every 30 s every
acknowledged comment read back. The leader's open client handlers barely moved: p99 10 to 14 through the front, 12 to
26 without it. Phase 1's front still makes one leader call per command, so only phase 2's batching can cut them.

The bed is `tests/frontbed/` (`run.sh`, `arm.sh`, `check.mjs`, `cpu.sh`), on a 451 MB a member fullbed (`USERS=480 N=240
COLOS=LAX,ORD`), at 4/s of BF-62's mix for 300 s with F1's knobs (`disk=c30+1000,a80-700,d300-900`, hold 2,000 ms,
floor 20). F0's knobs use `d1700-19000`. "Leader open" is the leader's `clientBound.open` in each 10 s `/stats` poll.
"Main CPU" is the members' workerd main thread, p50 and p90 of 10 s samples. Each arm's summary, check, CPU, watch and load lines are in
`tests/m7/raw/f334-p1/`.

| Arm | Build | Terms | Answered | 503 | cmd p50 / p99 ms | Leader open p50 / p99 | Main CPU p50 / p90 | Lines |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| F0-base | today, F0 knobs | 1 | 651 (60%) | 429 | | 17 / 23 | | baseline |
| F1-base | today | 2 | 1,061 | 19 | | 3 / 22 | | baseline |
| F1-base2 | today | 2 | 1,077 | 3 | | 5 / 21 | | baseline |
| Q-down1 | today | 2 | 1,024 | 56 | 1,717 / 8,563 | 5 / 26 | 64% / 89% | control |
| Q-down2 | today | 2 | 1,080 | 0 | 1,583 / 3,468 | 3 / 14 | 63% / 72% | control |
| Q-front1 | P1, fronts in their own process | 2 | 1,080 | 0 | 1,529 / 3,165 | 3 / 10 | 59% / 67% | (b) (c) pass |
| Q-front2 | P1, fronts in their own process | 2 | 1,080 | 0 | 1,538 / 3,651 | 3 / 12 | 64% / 72% | (b) (c) pass, read-back 1,200 of 1,200 |
| Q-same1 | P1, fronts in the members' process | 1 | 1,080 | 0 | 1,738 / 3,384 | 4 / 14 | 66% / 86% | (b) (c) pass, read-back 1,200 of 1,200 |
| Q-reset2 | P1, same process, every front reset every 30 s | 1 | 1,080 | 0 | 1,752 / 4,095 | 4 / 13 | 64% / 79% | (b) (c) (d) pass: 1,153 through fronts, 47 direct after a reset, read-back 1,200 of 1,200 |
| Q-audit1 | P1's edge, no fronts bound, every commit direct | 1 | 1,080 | 0 | 1,549 / 3,396 | 3 / 12 | 62% / 70% | (b)'s control: 1,080 equal, 120 `moved` |

The fronts' own process used 1% of a thread at p50 and p90.

**Phase 0's baseline matches F0 and F1.** F1's knobs answered 1,061 and 1,077, against F1's 1,080, and F0's answered
651, 60%, against F0's 62%. Both are within the 5-point line.

**Line (a) holds: at least 90% answered, and the front adds no leader change.** Each arm starts on a restarted
process, and its first term is the one the members elect when the load's first request wakes them. After that,
Q-same1, Q-reset2 and Q-audit1 held one term. Q-front1 changed leader once, 31 s into its load, and Q-front2 once at
4 min 7 s. Without the front, Q-down1 changed once at 1 min 26 s and Q-down2 once at 5 min 27 s, and phase 0's F1 arms
1 to 2 times. So this bed moves leadership about once in 5 minutes at 4/s with or without the front. Phase 2's 8/s
line tests leader changes.

**Line (b) compares the client's reply to the leader's outcome.** It reads `/outcome_by_request` afterwards, at the
leader, for each request id. 1,080 of 1,200 match byte for byte as JSON values. The other 120 are `moved`, and every
one is an OpenIssue reply. The leader renders `/outcome_by_request` from its fold now, not as it stood at the commit,
and the load comments on each issue it opens. So the re-rendered issue differs only in `comments` (0 then 1) and
`updated_at`. `check.mjs` counts a mismatch as `moved` only when every differing field is `comments` or `updated_at`
and the leader's `comments` is not below the client's. Any other difference fails the line. Q-audit1 is the control:
P1's edge with no fronts bound sends every commit direct and logs it the same way, and it shows the same 1,080 equal
and 120 `moved`. So `moved` belongs to the bed's load, not to the front.

**Line (d) runs with the fronts in the members' process.** In wrangler's dev registry, a front in another process
that aborts never comes back. Its proxy throws "graftyard group front abort" on every later call. The edge then goes
direct, which is the right fallback, but no command reaches a front after the first reset (P1-reset-diag: 1 command
through a front, 482 direct). In one process, a reset front comes back on the next call. So the reset arm runs with
SAME=1. This is a limit of the bed's registry, not of the front: hosted, a reset object is recreated by name. Q-reset1
is void: the bed's driver owned the port and answered `/front/abort` with the edge's 404, so nothing reset. `run.sh`
now routes `/front/abort` to site 0's front script under SAME=1. Q-reset2 reset all three fronts 12 times, and
every one of the 47 commands that went direct says "graftyard group front abort".

**wrangler 4.153's local observability starved the bed.** It keeps every span and log line in a SQLite trace store
under the persist directory. On the bed's tmpfs it grew to 2.5 GB in five arms and took the orb's memory: P1-down,
with no front, answered 744. The first runs of P1-front, P1-reset and P1-down are void. `run.sh` now sets
X_LOCAL_OBSERVABILITY=false and X_LOCAL_EXPLORER=false, and every arm above ran on a clean host.

**A hosted install needs a site day for phase 1 before the calibration row.** The edge's new `GROUPFRONT_<n>` bindings
are a new edge version. Each new `<site>-front` script is a new script on the site's account. Under "Install
operations", Site day, both are site-script-version changes, so the calibration row's install takes them in a site day
before its load.

## Phase 2 on the bed (2026-12-12): batching works, and the 8/s lines fail

**Phase 2 passes at 4/s and fails both 8/s lines.** The front batches as designed, and every 2xx still equals the
leader's outcome with zero `dup` rows. But at 8/s the leader still holds p50 21 client handlers with the 50 ms window,
against 23 without the front, and the group changed leader in every 8/s arm. What the leader holds is not the
batched `/commit` sends. It is each command's own `/outcome` and `/outcome_by_request`, which the window does not
batch. Raw: `tests/m7/raw/f334-p2/` (`batches.log.gz` holds each window's `frontBatch` line).

| Arm | Terms | Answered | 503 | cmd p50 / p99 ms | Leader open p50 / p99 | Main CPU p50 / p90 | Windows: commands a window p50 / p99 | Byte and dup lines |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| P2-4-w50, 4/s, 50 ms | 1 | 1,080 of 1,200 (as P1: the 120 are the mix's 422s) | 0 | 1,874 / 5,230 | 3 / 13 | 67% / 75% | 961: 1 / 3 (230 as `/commit_many`) | pass, read-back 1,200 of 1,200 |
| P2-8-down, 8/s, no front | 2 | 1,371 of 2,400 (57%) | 791 | 5,358 / 12,705 | 23 / 36 | 95% / 96% | | control |
| P2-8-w50, 8/s, 50 ms | 3 | 1,623 (68%) | 539 | 7,470 / 15,345 | 21 / 43 | 97% / 98% | 2,227: 2 / 14, at most 28 | pass, 1,664 equal, 124 `moved`, read-back 1,788 of 1,788 |
| P2-8-w100, 8/s, 100 ms | 6 | 1,123 (47%) | 1,074 | 9,324 / 114,166 | 18 / 217 | 97% / 100% | 1,458: 3 / 36, at most 64 | pass, 1,166 equal, 80 `moved`, read-back 1,246 of 1,246 |

- **(a) at 4/s passes and its handler line fails.** One term, every command answered, but the leader's open client
  handlers were p99 13, over the line's 4. At 4/s a 50 ms window holds one command three times in four, so there was
  little to batch.
- **(b) at 8/s fails.** 68% answered against the 90% line, two leader changes, the main thread at 97%.
- **(c) keeps 50 ms.** The 100 ms window answered fewer (47%), changed leader five times, and once sent 64 commands
  in one `/commit_many`. A bigger batch holds its leader call longer (p99 8.0 s against 3.5 s).

**Why the leader still holds its handlers** [measured counts; inference for the mechanism]. Read mid-arm in P2-8-w50,
term 23's leader had taken 221 `/commit` and 320 `/commit_many` calls since its object started, against 1,352 `/outcome` and
1,731 `/outcome_by_request`.
At 8/s a command's commit took p50 4.4 s, past COMMIT_HOLD (1 s). So most results came back `admitted`, and
`commit_hedged` then asked `/outcome` for each command on its own, held up to 10 s. While a send stayed open it also
asked `/outcome_by_request` every COMMIT_RECEIPT. Those are one held leader handler a command, exactly what the
window was meant to remove. The fronts held a mean of 6.3 leader calls for their windows; the rest of the p50 21 is
per-command outcome calls. The fronts' windows also carried 6,495 commands for 2,400 client commands, because
`commit_hedged` sends a command again after a shed or a missed receipt, and each goes through a window again. The
bed's log holds 74 `inbound shed /commit_many` and 42 `inbound shed /commit` lines over the four arms.

**The bed confounds the CPU line.** The members and the edge share port 8851's process, so "main CPU" is edge plus
members, and the control was already at 95%. Phase 2's CPU line cannot pass on this bed at 8/s whatever the front
does. The handler and answered lines are the ones that read the front. The lead made the CPU line information only
on this bed and left CPU and the flip to the calibration row (the phase 2 row above).

**What would fix it.** The lead chose option 1 (2026-12-12), built so it is correct even when tickets resolve out of
order; "The rerun with one held outcome per leader" below has its results.
1. **One held outcome per leader, in the front.** A leader commits entries in order, so the front holds one `/outcome`
   on the newest ticket it is waiting for. When that answers, every older ticket of the same term is done
   [inference, to check against `Member::outcome` before building], and the front asks for each
   with `wait_ms: 0`, a call the leader answers without waiting. That is one held handler per front per leader, with
   no new route or format, so it stays inside the `group-front` decision's no-format-gate line. It also drops the
   per-command `/outcome_by_request` asks while the front's window holds the send. About 2 to 3 agent days, then
   the same bed arms.
2. **`/outcomes`, one held call for many tickets.** The plan's beaten alternative: a new route, a format version and
   a two-release gate.
3. **Run the calibration row as built.** Hosted, the edge runs in its own isolates, so the CPU confound goes away.
   But the per-command outcome calls would hold the hosted leader too, and the row would likely fail as a phase 2
   defect, not test the flip.

## The rerun with one held outcome per leader (2026-12-12): both lines fail again, and the work stops

**Option 1 fails the 4/s handler line and the 8/s lines, so the work stops under the lead's rule: no third try.**
The leader-order assumption held on every read: 0 of 1,149 older reads found a ticket still pending. At 4/s the
leader took no `/outcome_by_request` at all, but its open handlers still reached p99 7 against the line's 4. At 8/s
the group changed leader five times. After each change, commands fell back to their own path, and the per-command
outcome calls came back at about the first try's rate. Raw: `tests/m7/raw/f334-p2/P2b-*` (`routes.json` holds each
voter's route counts since its object started; `batches.log.gz` now also holds the `frontOutcomes` lines).

| Arm | Terms | Answered | 503 | cmd p50 / p99 ms | Leader open p50 / p99 | Main CPU p50 / p90 | Held answers: older reads, early | Byte and dup lines |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| P2b-4, 4/s, 50 ms | 1 | 1,080 of 1,200 (the 120 are the mix's 422s) | 0 | 1,720 / 4,635 | 3 / 7 | 67% / 75% | 92: 194 reads, 0 early | pass, 1,080 equal, 120 `moved`, read-back 1,200 of 1,200 |
| P2b-4-down, 4/s, no front | 2 | 1,080 of 1,200 | 0 | 1,674 / 2,876 | 4 / 10 | 66% / 76% | | control |
| P2b-8, 8/s, 50 ms | 7 | 1,140 of 2,400 (47.5%) | 1,082 | 24,505 / 70,398 | 10 / 50 | 96% / 99% | 23: 955 reads (p50 28, at most 218), 0 early | pass, 1,422 via the front and 150 direct, 1,101 equal, 67 `moved`, read-back 1,241 of 1,241 |

The leader's calls by route, counted since its object started:

| Arm, leader | `/commit` | `/commit_many` | `/outcome` | `/outcome_by_request` |
| --- | --- | --- | --- | --- |
| P2b-4, term 29 (no change) | 735 | 226 | 442 | 0 |
| P2b-4-down, term 36 | 1,164 | 0 | 485 | 0 |
| P2b-8, term 35's leader | 322 | 144 | 1,126 | 1,195 |
| P2b-8, the other former leader | 371 | 217 | 1,075 | 418 |
| P2-8-w50 (first try), term 23 | 221 | 320 | 1,352 | 1,731 |

- **(a) at 4/s fails its handler line.** One term, every command answered, the byte and `dup` lines held, and no
  `/outcome_by_request`. But the leader's open handlers were p99 7, over the line's 4, against 10 without the front.
  The windows held a mean 3.4 leader calls, and at 4/s a 50 ms window still holds one command three times in four,
  so most sends are a held `/commit` of one command.
- **(b) at 8/s fails.** 47.5% answered against the 90% line, five leader changes (the members logged 5 step-downs on
  `CommitErrors`'s rule and 2 on `Confirm`'s), the main thread at 96%. Until the first change, 45 s into the load, the leader held 11 to 14 open
  handlers, under the line's 20. After it, p50 10 and p99 50.
- **The per-command outcome calls came back after the changes** [measured counts; inference for the mechanism]. A
  held wait that finds `NotLeader` or a new term sends each of its commands back to `commit_hedged`'s own `/outcome`
  under the same request id, as the lead's rule requires, and each `NotLeader` lookup asks `/outcome_by_request`.
  Per send, term 35's leader took 2.4 `/outcome` and 2.6 `/outcome_by_request` calls, against 2.5 and 3.2 in the first
  try. So once the group changed leader under load, the front held about as many leader handlers per command as
  before.
- **The older reads run one after another.** At 8/s a held answer was followed by p50 28 and at most 218 reads at
  `wait_ms: 0`, each a leader call in turn, so a ticket near the end waited for every read before it. 150 commands
  went direct after FRONT_WAIT (61 s) with no answer from their front.
- **The order held.** No read found an older ticket pending, at either rate. It is used for speed only: the code
  keeps an unresolved ticket waiting and re-arms on the newest one, and plant481 kills the builds that take an
  unresolved older ticket as done or drop the term check.

**Where this leaves phase 2.** The front removes the per-command outcome calls only while the leader stays put, and
on this bed a saturated shared process moves the leader at 8/s. The lead ran the calibration row on this build as a
diagnostic (2026-12-12): its result is the next section.

## The calibration row on phase 2's build (2026-12-12): one term at 50/s, the handlers fall; read pass line missed, flip not met

**The leader held term 2 at 50/s with p99 15 open handlers, 95.9% of commands were answered, and the leader shed
nothing: the first hosted 50/s on one term.** A batch's first read reached its callee p50 477 ms after issue, against
the pass line's 100 ms: **pass line missed, flip not met (477 ms vs 1 s).** `group-front`'s flip is the first read
still about 1 s late with fewer than 20 open handlers; the read fell from 1,556 ms on the hedge-hold row as the
handlers fell from p50 about 240 to 9 (the lead's ruling, 2026-12-12). "Where the 477 ms goes" below splits it.
Raw: `tests/m7/raw/f334-p2/cal/`.

| Line (at 50/s for 90 s) | Pass line | Phase 2's build | Hedge-hold row (no front), 50/s |
| --- | --- | --- | --- |
| First read reaches its callee after issue, p50 (`entrytrace.py`'s `arrive`) | 100 ms or less | **477 ms** (p90 646; idle before the load 17) | 1,556 ms |
| Leader `clientBound.open`, p99 (10 s polls) | under 20 | 15 (p50 9, peak `high` 19) | p50 about 240, at most 298 |
| Term | holds | term 2 throughout | term 2 |
| Commands answered | 95% or more | 4,308 of 4,493, 95.9% (185 503s) | 42.5 a second, 318 503s in 45 s |

- **The fallback load did not come back.** Over the load the leader took 152 `/commit`, 1,385 `/commit_many`, 1,175
  `/outcome` and 14 `/outcome_by_request`: per send, 0.76 `/outcome` and 0.009 `/outcome_by_request`, against 2.4 and
  2.6 on the bed's P2b-8 and 2.5 and 3.2 on the first try.
- **The fronts batched.** Site a's front (the leader's site; b and c took no commands) sent 1,485 windows holding 7,204
  sends, 1,385 of them as `/commit_many`, p50 4 a window, p99 13, at most 20; a window's send held p50 829 ms, p99
  1,187. The 7,204 sends for 4,493 commands are `commit_hedged`'s re-sends, as in the first try.
- **The order held hosted too.** 28 held answers read 1,135 older tickets at `wait_ms: 0` (p50 31 a held answer, at
  most 188), and none was still pending.
- **The 503s were the front's own shed.** All 185 answered "group front: overloaded", the front's `inbound-bound`
  answer; the leader shed nothing.
- **Other read figures, same polls.** A batch's reads took p50 270 ms from their start to the last answer (hedge-hold
  900 ms), the leader's `/deps_log` rtt p50 125 ms (375 ms), and 127 of 13,500 reads hedged. `arrive` and `back`
  compare two machines' clocks, as on the trace row; idle they read 17 and -7 ms.
- **Cost.** $5.17 on the graft-m7cal prefix over three starts, under STOP 9.5, each torn down with an empty read-back
  (the meter read $0.01 afterwards). The first start stopped at its site day ($0): the account no longer creates
  key-value-backed Durable Object namespaces (code 10099), so `workers/groupfront/deploy.mjs` now declares `GroupFront`
  with `new_sqlite_classes`, as `design/DESIGN.md`, "Stack", already lists it. The second stopped in `users` at 900 of
  960 users ($2.17): `tokens:800` answered "0 of 3 joined" (`claim unanswered`, F158) for about 45 s, past
  `users.mjs`'s five tries, which now wait about 3 minutes. The third ran the row ($3.00, load $0.49).

### Where the 477 ms goes (2026-12-12, $0, from the row's raw data)

**Most of the 477 ms is not time a read spends in flight. It is the leader's clock running behind the callees' clocks
under load.** On the leader's clock alone, a batch's first read takes p50 43 ms from post to answer, and the callee
answers it in 0 ms on its own clock. `arrive` subtracts the leader's `posted` from the callee's handler start, two
machines' `Date.now()`. A Worker's `Date.now()` is the time of the isolate's last I/O and does not move while a turn
runs [doc: https://developers.cloudflare.com/workers/reference/security-model/, "Step 1"]. So on a busy leader, the
`posted` stamp lags real time by however long the leader's turns have run since its last I/O, and `arrive` absorbs
that lag. Split out with `tests/m7/wp4/readsplit.py`:

| A batch's first read, p50 | Idle | Under load (50/s) | Hedge-hold row under load | Clock | Tag |
| --- | --- | --- | --- | --- | --- |
| `arrive`, leader post to callee handler start (the pass line's measure) | 21 ms | **477 ms** (522 on this split's dedupe) | 1,618 ms | two machines | [measured] |
| Leader post to answer (`rtt`) | 10 ms | **43 ms** (p90 234) | 115 ms | leader only | [measured] |
| Callee handler start to reply | 0 ms | 0 ms (p90 90) | 0 ms | callee only | [measured] |
| One leg of the round trip, (rtt − callee) / 2 | 5 ms | **20 ms** (p90 106) | 50 ms | from the two above | [inference: equal legs] |
| Leader clock behind the callee's, ((arrive) − (answered − reply)) / 2 | 14 ms | **484 ms** (p90 632) | 1,522 ms | both | [inference: equal legs] |
| Lower bound on that lag, the callee's reply less the leader's `answered` (the reply was sent before it was received) | 6 ms (the idle skew) | **439 ms** (p10 313) | 1,444 ms | both | [measured, no assumption past the idle skew] |

- **The offset is the leader's, not a callee's.** It is about the same for `names`, `tokens` and `authz` callees on
  three sites (531, 536 and 452 ms over all reads) and is about 14 ms for the same callees idle. A slow callee or link
  would differ by callee, and a fixed clock skew would not appear only under load. Every loaded read has a callee
  handler start later than the leader's own `answered` stamp, which is impossible on one true clock [measured, 13,556
  of 13,556 reads; idle 899 of 1,161, within the 14 ms skew].
- **The lag is the leader isolate's long turns** [inference]. A frozen clock lags by the CPU run since the isolate's
  last I/O, so a 440 ms lag means the leader's isolate runs long stretches between I/O under 50/s. Its own CPU is not
  in this row's data: Workers Logs sampled the busy minute (55 of site a's minutes hit the 2,000-event cap), and
  `docost.jsonl` gives only the class total, 340 CPU-seconds in 07:20 across all of site a's `Member` objects, the
  `names`, `tokens` and `authz` members included. The followers' `/raft` transit, leader stamp to follower handler
  start, is p50 220 to 450 ms under the load against 70 idle, the same lag seen on another route [measured].

So the real time from a batch's issue to its first callee is about 20 ms one way, and the reads' real cost is the
rest of the leader's path. The leader's own stats (10 s polls, p50 of the polls, against the hedge-hold row's):

| Leader, under 50/s, p50 | Phase 2's build | Hedge-hold row | What it is | Tag |
| --- | --- | --- | --- | --- |
| Command admission to its entry's append (`queueMs`) | 594 ms | 3,094 ms | the wait below plus the cut, reads and decide | [measured, leader clock] |
| of which waiting for the entries ahead (`queueSlotMs`) | 486 ms | 1,809 ms | one entry in flight; each cycle about 206 ms | [measured] |
| of which its own entry's cut, reads and decide (`queuePostMs`) | 76 ms | 1,362 ms | | [measured] |
| A batch's reads, start to last answer (`depsMs.all`) | 286 ms | 1,360 ms | 15 to 33 reads, rtt growing p50 16 to 157 ms with issue order | [measured] |
| Quorum round (`roundMs`) | 166 ms | 334 ms | | [measured] |
| Command admission to its reply (`commitMs`) | 772 ms | 3,109 ms | | [measured] |
| Front window send, the `/commit_many` held at the leader (`frontBatch.ms`) | 829 ms (p99 1,187) | | the leader's `commitMs` plus transit | [measured, front clock] |
| The front's window wait | 50 ms at most | | FRONT_WINDOW | [doc, the code] |

The leader appends one entry about every 206 ms (`cycleMs`), 39 entries and 770 commands each 10 s, so a command
waits about 2.4 entries (`queueSlotMs` 486) before its own. Each entry's dependency reads hold the entry in flight
for p50 286 ms, which is most of the cycle. The reads within a batch leave in one turn and come back spread out:
the 30th read answers p50 157 ms after posting against 50 for the first [measured], the leader's isolate taking
answers one after another while it runs at about full CPU [inference].

**What touches what.**
- **Phases 3 and 4 touch none of the remaining time.** Phase 3 is leader moves and failures; it keeps the 50/s term
  hold across transfers, which this row did not test. Phase 4 runs the real 7 GB reads; it measures them, it does not
  speed them up. Both are still needed for BF-62's gate, which runs on 7 GB members [inference from the plan].
- **The `/read_many` reserve touches `depsMs.all`.** One call per shard site per batch instead of 15 to 33 would cut
  the in-batch spread (157 ms at the 30th read) and the leader's per-answer turns, so `depsMs.all` towards one round
  trip plus the callee's work [inference]. It would shorten the cycle and with it `queueSlotMs`. The plan's reserve
  trigger, "reads over 0.3 s with the front in", reads 286 ms p50 here: on the line, not over it.
- **None touches the leader isolate's turn length or the one entry in flight.** The long turns behind the clock lag,
  and the cycle's serial shape, which is the design's "one entry in flight" rule (AGENTS.md, Invariants), stay as they
  are in every phase of this plan. `/read_many` would shorten the turns that take answers back, a part of them only.
- **The pass line measured the wrong thing for this question.** A cross-clock `arrive` under load mostly measures the
  leader's turn length. The calibration line should be the leader's own `depsMs.all` or `rtt` (both on its clock),
  or `arrive` corrected by the idle-calibrated offset. On `rtt` the first read passes the 100 ms line (43 ms).

**The 185 front sheds are the front's admission bound at its floor, not the leader's.** All 185 came between 77.8 s
and 89.0 s of the load, when the front logged `front inbound shed /commit: 256 client handlers open at limit 256`
[measured, ten lines]. The front's handlers each held p50 877 ms, p90 4.4 s; in the last 20 s the p90 rose to 11 to
14 s, while its held-outcome loop read 142 and then 188 older tickets one after another at `wait_ms: 0` (at 83.6 s and
96.0 s). Each read is a leader call in turn, so the commands answered by those reads waited behind the whole run of
them [measured timing; the causal link is inference]. The front took 7,387 client calls in 107 s, 69 a second with
`commit_hedged`'s re-sends; at its mean hold of 1.7 s that is about 118 open on average (Little's law), and about 60
at the p50 hold of 0.9 s. So:
- the bound is not too tight for 50/s as such: INBOUND_FLOOR 256 is about twice the mean need;
- what filled it is the serial older reads in the tail. Reading the older tickets at once (one `wait_ms: 0` call each,
  joined, as the leader's dependency reads are) would keep the tail near the window send's 1.2 s p99, and about 80
  open at 69 calls a second [inference];
- raising the front's floor to INBOUND_MAX (640) would also have admitted all 185 at these tails [inference: the peak
  front concurrency estimated from Workers Logs start times and walls is about 270], but it would hide the tail, not
  fix it.

**The lead's ruling (2026-12-12): the phase 2 fix, then phase 3.**
1. **The phase 2 fix.** The held-outcome loop reads its older tickets OLDER_READS at a time (8 [guess],
   `crates/lookup/src/front.rs`) instead of one by one. The leader only counts `/outcome` against its bound and never
   sheds it, but each read is an open handler while it runs, so 188 at once would put the leader's `clientBound.open`
   back over 20. It is a new change, not a third try of phase 2 as built. Its bed arms judge the byte, `dup` and early
   lines only ("The phase 2 fix on the bed" below). Its hosted proof rides on phase 3's row, so there is one row, not two.
2. **The calibration read line changes measure.** The first read is gated on the leader's own post-to-answer time
   (`rtt`, 100 ms or less p50), and the cross-clock `arrive` stays a reported diagnostic (`decisions/DECISIONS.md`,
   "`group-front`"). `depsMs` is not the gate: it measures a whole batch, not the first read. The flip ruling on this
   row stays "not met".
3. **Phase 3 as planned**, on top of the fix. The term held at 50/s for the first time; phase 3 keeps it through
   leader moves.
4. **`/read_many` stays the reserve.** On the leader's clock, reads sit at the trigger (286 ms against 0.3 s). Phase
   4's real 7 GB reads decide it.
5. **The leader's turn length is F360** (`decisions/OPEN-QUESTIONS.md`). Nothing in this plan touches it.

### The phase 2 fix on the bed (2026-12-12): byte, `dup` and early lines hold

**Both arms pass the three lines the lead set for the fix: every 2xx equals the leader's own outcome or differs only
by later comments, zero `dup` rows, and no older ticket read early.** The throughput lines (answered share, open
handlers, terms) were **not judged**: the bed's members and edge share one process, and its no-front control sat at
95% main CPU at 8/s, so the bed cannot say what throughput the fix gives (the lead's ruling, 2026-12-12). They are
recorded below as information. Raw: `tests/m7/raw/f334-p2/P2c-*`.

| Arm | Byte line | `dup` | Read-back | Early | Older reads (held answers: p50, at most) | Not judged: terms, answered, leader open p50 / p99, main CPU p50 |
| --- | --- | --- | --- | --- | --- | --- |
| P2c-4, 4/s | pass: 1,080 equal, 120 `moved` (`comments`, `updated_at`), 0 `notDone` | 0 | 1,200 of 1,200 | 0 of 208 | 113 held: p50 1, at most 9 (P2b-4: p50 1, at most 10) | 1 term, 1,080 of 1,200 (the rest the mix's 422s), 3 / 6, 65% |
| P2c-8, 8/s | pass: 1,026 equal, 56 `moved`, 0 `notDone`; 1,472 via the front, 135 direct | 0 | 1,141 of 1,141 | 0 of 939 | 96 held: p50 5, at most 85 (P2b-8: p50 28, at most 218) | 5 terms, 1,036 of 2,400, 6 / 89, 96% |

The early rate across the phase 2 rows is now 0 of 2,296 older reads on the bed (P2b and P2c) and 0 of 1,135 hosted.

## Phase 3: the front follows the leader (2026-12-12)

**A front now sends only to a member on its own site.** When the leader it finds for a command is on another site (its
own isolate's cached leader, a `NotLeader` naming another leader, a `suspect` verdict), it answers `noFront` before it
sends there (`front::stays`, `front::moved`). The edge sends the command direct under the same request id, learns the
new leader from that answer, and routes the group's next commands to that site's front. So a transfer costs one direct
send per command in flight, and the one sender per request id is the front up to its `noFront`, then the edge.
- **Why not re-send to the new leader from the old site's front**, as the first plan said: that front would hold a
  cross-site call per window, and every edge would keep routing to the old site until a direct send taught it the
  leader. The edge already re-routes on its own `NotLeader`.
- **The edge's request names the front's site** (`"site"`). A front that gets a request with no site (an edge built
  before this) answers `noFront`, so a mixed roll sends direct, as the bad-deploy row already allows.
- **Lifeboat and evaluation keep the front off.** Unchanged: `commit_via_front` goes direct under `lifeboat()`, and
  those installs bind no `GROUPFRONT_<n>`.

**The simulator's front model** (`crates/raft/tests/common/sim.rs`, `Edge::fronts`; `crates/raft/tests/sim.rs`,
`front_faults`). F67's live mixes with every write through the front on its first target's site, writes on every seed,
transfers at twice the live rate, and a front reset about every 5 s. A front answers `noFront` when the command's
target leaves its site, is lost when its site's member is down, and on reset gives every held command, a held ticket
included, back to the edge, which re-sends under the same request id. `writes_through_a_front_keep_every_invariant`
runs 30 seeds in CI, and `a_reset_front_s_command_is_not_hedged_before_its_open_send_is_due` runs seed 10003 (below).
plant482 holds four mutants, each caught: in lookup, a front that sends to any site and a `noFront` handed to the
client as an error (`front::` tests); in the simulator, a reset front's command sent again under a new request id
(seed 7160's history is not linearizable) and the early miss below (seed 10003 forwards a command). The model's front
sends to the receipt's target as the edge would, so the site rule itself is the lookup test's, not the simulator's.

### Phase 3 on the bed and the simulator's sweep: every hard line holds; one transfer of four missed 2 s on its election

**The simulator passes the 2,000-seed sweep with the front, and the bed's `dup`, byte and read-back lines hold on all
three arms.** Of the bed's four accepted transfers, three were answered from the new leader within 2 s (0.90 to
0.96 s). The fourth missed at 2.57 s because the new leader took 1.87 s to be elected; its first command then came
direct, 0.70 s later. Stopping the fronts' process mid-load cost nothing: every command went direct and was answered.

**The sweep** (`RAFT_SEEDS=2000 RAFT_STEPS=10000 RAFT_HISTORY=...`, `long_sweep`):
- HARSH and GRAY on seeds 10,000 to 11,999 and the live half on 10,000 to 13,999 pass, as on main. Porcupine accepts
  the live half's 5,447,151 operations in 12,000 segments.
- The front half (`front_faults`, seeds 10,000 to 11,999) passes every invariant and the liveness bound (longest
  stretch 28.3 s against 30 s, seed 10669). 0 commands were forwarded: 1,630,280 writes started through a front,
  1,073,163 front `noFront`s on a moved leader, 30,220 fronts lost with their site, and 16,714 resets with commands
  held. Porcupine accepts its 2,476,706 operations in 6,000 segments.
- **The first front sweep found a forwarded command on seed 10003, a fault in the model, not the rule.** A front reset
  gave a command back to the edge while the front's send to site 0 was still open. The edge's re-send found site 0
  down and marked its receipt missed CALL_DEADLINE later, before the front's own send was due. The hedge's verdict
  then sent it to site 2 while site 0's send was still outstanding. A real edge's re-send has its own write receipt,
  so it misses no earlier than the open send; the model now waits for that (`send_op`). Seed 10003 is a CI test, and
  the early miss is plant482's mutant 3.

**The bed.** Three arms of 300 s at 4/s on F1's knobs, 50 ms window, fronts in their own process. Raw data is in
`tests/m7/raw/f334-p3/`.

| Arm | What it does | Byte line | `dup` | Read-back | Via the front / direct | Terms | Early | Leader open p50 / p99 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| P3c-4 | control | pass: 1,074 equal, 120 `moved`, 0 `notDone` | 0 | 1,200 of 1,200 | 1,194 / 6 | 40 to 43 | 0 of 362 | 2 / 7 |
| P3a-4 | transfer every 60 s | pass: 1,043 equal, 119 `moved`, 0 `notDone` | 0 | 1,200 of 1,200 | 1,162 / 38 | 43 to 52 | 0 of 337 | 3 / 10 |
| P3b-4 | fronts' process stopped at 120 s | pass: 300 equal, 33 `moved`, 0 `notDone` | 0 | 1,200 of 1,200 | 333 / 867 | 52 | 0 of 82 | 4 / 15 |

- **Line (a), the transfers: 3 of 4 within 2 s of the ask, 4 of 4 within 2 s of the election, and 0 `dup`.** The
  lead accepted 3 of 4 and set the gate at election to answer (2026-12-12): 84, 701, 63 and 503 ms, with no command
  answered by the old leader through a front after any election (`transfers.py`, `afterLedMs`, `oldFrontAfterLed`). `transfer.mjs` asked for 5 transfers. The first named
  site 2, which the leader refused as a target (`Target(2)`); the script now asks the other site when that happens.
  The other 4 went from site 0 to site 1. The new leader reported leading 0.46 to 1.87 s after each ask. The first
  command it answered came 0.90, 2.57, 0.90 and 0.96 s after (`transfers.py`). Each time, site 0 took the lead back
  about 10 s later: the leader's own transfer back to the group's `home` (`crates/raft/src/member/health.rs`). So the
  arm saw 9 leader changes, and across all of them the longest wait between the old leader's last answer and the new
  one's first was 2.1 s. 38 commands went direct after a front's `noFront` (`{"noFront": {"leader": n}}`, 38
  `frontDirect` lines), against 6 in the control.
- **The miss is the election, not the front.** The 2.57 s transfer's leader took 1.87 s to report itself leader.
  Under the old leader every command went through the front until 0.47 s after the ask, and the first command after
  the election came direct, 0.70 s after it. A front that kept sending to the old leader would show answers from site
  0 after the election, and none came.
- **Line (b), the stopped front: 100% answered over the minute after the stop.** Once the fronts' process stopped, each
  edge call to a front answered 503 ("Worker ... not found") in a few ms. The edge sent all 867 later commands direct,
  and 236 were answered in the minute after the stop (234 direct, 2 by the front in flight). The arm answered 1,080 of
  1,200, the rest being the mix's 422s, with no 503. Hosted, a lost front's call fails the same way or times out at
  FRONT_WAIT; this arm tests only the first.
- **Information, not judged:** the control had 3 term changes, from the bed's own step-downs at 65% main CPU, as on
  P2c-4's later runs. The early line held on every arm (0 of 781 older reads).

### Phase 3's hosted row (plan for the lead's GO)

One row carries the phase 2 fix's hosted proof and phase 3's, on graft-m7cal's shape, under the $10 stop.
- **Install.** A fresh graft-m7cal from this branch's head, FRONTS=1, the calibration row's chain (`prep` to `users`,
  `imagecheck`, `cal`, then `down`). The site day ships the three `<site>-front` scripts and the edge's
  `GROUPFRONT_<n>` bindings before the genesis, as on the calibration row.
- **Load.** `CAL_STEPS=50:90,50:120`: 90 s at 50/s as the calibration row ran it, then 120 s more at 50/s with the
  leader moved twice, 60 s apart, by `tests/frontbed/transfer.mjs` (`/transfer` to the next site) against the hosted
  members (`lib.mjs`'s `voter`), as an orb service beside the chain: `AFTER_START=120` from the load's t0 (its first
  `watch` line), `EVERY_S=60`, `FOR_S=61`, so the moves land 30 and 90 s into step 2. `entrypoll.mjs` and `abpoll.mjs` run beside it as before.
- **Lines.**
  1. The phase 2 fix: zero early older reads, and at least 95% answered over the first 90 s with no front shed from
     the older-read tail (the calibration row shed 185).
  2. The read line on the new measure: the leader-clock first-read `rtt` 100 ms or less p50 (`readsplit.py`), `arrive`
     reported.
  3. Phase 3 (a), fixed by the lead's ruling of 2026-12-12 before the row: for each transfer, two times from the
     edge's answers (`transfers.py` over the edge's Workers Logs `frontAck` lines, which this test-faults edge logs
     with `EDGE_VARS='--var FRONT_AUDIT=ack'`: each commit's path, request id and answering member's site and clock,
     about 200 bytes where FRONT_AUDIT=1's whole commit is 3 to 4 KB): the transfer accepted to the first command answered from the new leader, and the new leader's
     election (its first `/status` as leader, `transfer.mjs`'s `led`) to that answer. **The gate is election to
     answer, 2 s or less, on each transfer**; the accepted-to-answer time is reported beside it. A miss whose answers
     in that gap came through the old site's front fires `group-front`'s phase 3 flip (edges routing to the old site),
     whatever the election took. Zero `dup` rows on every voter after the row. On the bed, 3 of 4 is accepted: its one
     miss was a 1.87 s election with no answer from the old leader after it.
  4. Information: the term changes the transfers made and no others, and the answered share over the transfer minutes.

  Phase 3 (b), the stopped front, stays on the bed: a hosted front cannot be stopped without a deploy, which is a site
  day.
- **Guards.** STOP 9.5 on the prefix meter, CAL_STOP_LOAD 4, the chain's EXIT trap running `down`, ROW_MAX 7,200, and an
  empty read-back; as on the calibration row, 45 minutes of host uptime before `genesis` and `tests/m7/wp4/active.txt`
  pushed before it (the watchdog reads it). A start that dies before the load on a harness or platform cause may start
  once more under the same STOP; two on the same cause stop the row. The lead gave GO on 2026-12-12 (T-01a17bda).
- **Cost.** Expected $3.5 to $4.5, at most $5. The calibration row's third start cost $3.00 with a load of $0.49 for
  90 s at 50/s; 120 s more at the same rate adds about $0.65 of load, so about $3.7. The fronts add about $0.003 for
  10,500 commands (`scripts/cost.py`, FRONT_WALL_S). A start that stops before the load, as the first two calibration
  starts did, costs up to about $2.2 and is counted under the same STOP.

### Phase 3's hosted row (2026-12-12): one transfer under load, and its new leader served nothing for 10 s

**Line (a) missed on the row's one transfer during the load, and the flip did not fire.** Site 1 was elected at
12:54:50.301. Over the next 13 s its front was the only path, and it answered no command within 2 s. Site 0 led again
(term 4) by about 12:55:04, likely the leader's transfer back to the group's home, as on the bed. No command was
answered through site 0's front between the election and term 4. The phase 2 fix held: 0 early older reads, and 95.4%
answered over step 1. All 316 front sheds came from the transfer. The read line was met at 38 ms p50. The row cost $3.42 on the prefix meter and was torn down at 13:09:35Z, with an empty
read-back. Raw data is in `tests/m7/raw/f334-p3/hosted/`.

**The transfer landed in step 1 because of two harness faults.**
- `drive.mjs` `fitSteps` dropped step 2 before the load. Spend was $2.28 at the start, so the two steps projected
  $3.13, past CAL_STOP_LOAD 4 by its own rule (`cal.jsonl`'s `fit` line). Only 90 s at 50/s ran.
- The orb's clock ran 45.6 s ahead of Cloudflare's (`abpoll.jsonl`'s `offsetMs`, and `curl` `Date` headers since).
  `transfer.mjs` waited for t0 + 120 s on the orb's clock, while the load's clients and the members read t0 on
  Cloudflare's. So the first transfer was asked at about 12:54:49.2 Cloudflare time, load second 75. Its
  `transfers.jsonl` line is lost. The wrapper ran as an orb service, which most likely restarted it after each exit,
  and each start rewrote the file and transferred at once: terms 5 to 9 came about a minute apart after the load. A
  rerun starts the script once, outside a restarting service. `transfer.mjs` now takes every time on the members'
  clock: `/status` `now` sets the wait and each `at`, and the new leader's own `now` sets `led`. This is the clock
  `transfers.py` reads answers on.

**What the transfer did** (site Workers Logs are capped at 2,000 a minute, so each member's view has gaps):
- 12:54:50.301: site 1's member logs its first input as leader. Its alarm then scans its archive (1.4 MB) and runs
  970 ms slow (`alarm slow over 500ms`).
- From 12:54:50.698: site 0's front answers `{"noFront":{"leader":1}}` to 117 commands. Edges send them direct and
  route the group's next commands to site 1's front. Site 0's front sends nothing more until term 4.
- 12:54:57 to 12:55:01: site 1's front batches to its leader with 400 to 880 ms windows. It reaches 256 open client
  handlers and sheds (`front inbound shed`, 245 more in 4 lines). 98 commands it held come back as `noFront` naming
  site 0 once term 4 begins. The clients got 316 503s, all "group front: overloaded".
- `abpoll`'s 10 s read ending about 12:54:55: site 1 led term 3 with 0 commands and 0 entries committed, and its client
  bound peaked at 183. The next read, ending about 12:55:05, shows term 4 with site 0 leading. Site 1, as follower,
  reports one entry of 31 commands with a queue of 10.06 s and a commit of 10.17 s. So the new leader admitted
  commands and appended its first entry about 10 s after its election.
- The clients' first 2xx after the election came at 12:55:01.244, 10.9 s after it. Which site answered it is unknown:
  the edge's log has no lines from 12:54:52.8 to 12:55:07.2 (cap). Site 0's front first sends again at about 12:55:03.2
  (its batches logged from 12:55:04.29 with about 1.1 s windows). After that it drains a backlog: older runs of 143 and
  93 at 12:55:07, against at most 35 before the transfer.

| Line | Result |
| --- | --- |
| 1. Phase 2 fix: early older reads 0, at least 95% answered over 90 s, no shed from the older-read tail | met: early 0 of 996; 6,489 of 6,805 calls posted in step 1 answered without a 5xx (95.4%); 5,746 of 5,746 finished before the election, with no 5xx; all 316 sheds on site 1's front after the election |
| 2. Read: first-read `rtt` 100 ms or less p50 | met: 38 ms p50 (p90 177), 282 reads; `arrive` 495 ms p50 reported, offset 479 ms p50, as before |
| 3. Phase 3 (a): election to first answer from the new leader, 2 s or less | missed on 1 of 1: no answer from site 1 within 2 s; its first entry committed about 10 s after the election; flip case not met (0 answers through site 0's front between the election and term 4) |
| 4. Information: term changes | 2 to 3 (the transfer), 3 to 4 (site 0 again, within about 13 s); 5 to 9 after the load, from the restarted script |

`dup` was not read: the teardown ran before any voter check, and the chain has no `dup` step. On the bed, all three
arms read 0.

**Open finding.** A leader elected by transfer under 50/s served nothing for about 10 s. A front that answers
`noFront` sends the whole group's load to that leader's site at once, so its front filled and shed. The bed's
transfers at 4/s did not show this (84 to 701 ms). The site logs do not show where the 10 s went: the archive scan,
the alarm, the first entry's apply, or the client bound. The next hosted transfer needs the new leader's own lines,
such as its site's logs 10 s at a time, as the fronts' logs are kept.

### F361's rerun (2026-12-12): line (a) passed, and the 10 s moved to the second entry

Phase 3's one restart under ruling 4 (harness cause), on a fresh graft-m7cal from `3954f63b`: the same chain and
`CAL_STEPS=50:90,50:120`, CAL_STOP_LOAD 4.5, `transfer.mjs` on the members' clock started once outside any restarting
service, the per-leadership phase stat (`leadPhases`, F361), the sites' logs from the load's start 10 s at a time, and
the `voters` step before `down`. Spend $3.60; torn down 18:55:15Z with an empty read-back. Raw:
`tests/m7/raw/f334-p3/hosted2/`.

| Line | Result |
| --- | --- |
| 3. Phase 3 (a): election to first answer from the new leader, 2 s or less | met on 2 of 2: first answer 988 and 882 ms after the transfer began, 82 and 27 ms before `transfer.mjs` first saw the new leader (`afterLedMs` -82, -27), both direct; 0 answers through the old front after the election |
| `dup` on every voter | 0, 0, 0 |
| 2. Read: first-read `rtt` p50 | 80 ms (p90 279), 254 reads; `arrive` 1,354 ms p50, offset 1,314 ms |
| Answered | step 1 (90 s, no transfer) 41.1/s of 50, 506 503s; step 2 (two transfers) 25.1/s, 2,674 503s, all shed |

Each leadership's phases, ms after its election on its own clock (`voters.jsonl`):

| Term | Leader | `Noop` ready | First cut (cmds) | Its reads | First `Events` committed |
| --- | --- | --- | --- | --- | --- |
| 3 | site 1, by transfer | 116 | 184 (1) | 127 ms, 3 chains | 731 |
| 4 | site 0, back home | 123 | 3,587 (1) | 1,000 ms, 3 chains | 5,052 |
| 5 | site 1, by transfer | 240 | 433 (1) | 237 ms, 3 chains | 453 |
| 6 | site 0, back home | 206 | 503 (1) | 49 ms, 3 chains | 2,260 |

**The first entry is now one command; the wide batch is the second.** Each new leader's first cut took one command, so
line (a) passed. The batch behind it took the backlog: on site 1 in term 3, entry 5012 read 102 chains (answered 3.0 s
after the election) and 5013 read 416 (posted at +3.0 s, answered at +17.8 s, the slowest read 14.8 s). Site 0 back
home read 137 then 495 (answered at +6.4 s and +9.3 s). Every read's callee took at most 250 ms and almost none
hedged, so the time is between the new leader's posts and its callees' handlers, as on entry 4925. The `step` field
splits it: in 5013 the 253 reads that found a cached leader answered p50 12.1 s and the 163 that walked the bootstrap
members p50 2.2 s, so the cache is not what saves a read; the number of reads leaving one isolate at once is the
[inference] (steady state before the transfer: a median of 37 reads an entry, answered within 484 ms p50). Line (a) as
written measures the first answer only, so it passes while the term still stalls for 15 s behind its second entry.

**Line (a2), added by the lead's ruling of 2026-12-12 after this row, gates the next hosted row with (a).** Every command
waiting at the new leader's election, and every command admitted in its first 2 s, is answered within 5 s of the
election (the 5 s is a [guess]). This row fails it: site 1's entry 5013, the backlog's batch, answered 17.8 s after the
election. So phase 3's routing half passed, and phase 3 is not done against BF-62. The next row judges (a) and (a2) on two transfers and reports each
leader's clock lag behind its callees beside them (F360), so a slow placement is visible.

**The noFront hand-off.** The edge logged 311 `noFront` answers; the fronts shed in 40 (site a) and 30 (site b) lines.
F361's second problem stands as filed.

### `/read_many` on the bed (2026-12-12, $0): fewer calls, the term held on a wide batch, W0 no worse

**On the bed, with the widening limited to chains that exist, `/read_many` held one term where the per-chain reads moved
it twice, and cut the batch to p50 513 ms from 757 even though its batches were wider. With 3 reads a batch it is no
worse.** The bed's queue is its single main thread, which runs every site and the edge (F361's mechanism check), so a
gain here shows fewer hops through that thread, not the hosted effect of fewer calls leaving one isolate: a hosted row
decides (a2). Design: `decisions/DECISIONS.md`, "`read-many`". Raw: the bed's `runs/RM-*` (not committed: each arm's
`summ.json`, `deps.jsonl` and `readmany.jsonl`).

Each arm is the front bed at 4/s for 120 s with F354's stand-in knobs, `wide` and `many` re-applied on every voter
after any object reset. `many=0` reads one call a chain as before; `many=1` sends one `/read_many` a site, at most 64
chains a call. "Known" arms take `wide=420` with `known=1`, so the extra chains are only those this leader holds a cached
leader for (36 to 103 a batch); the "all" arms widen to 420 shards, most of which the bed never created.

| Arm | Terms (changes) | Batch width p50 / max | Batch wall p50 / p90 / max (ms) | Leader deps p50 / cycle p50 | Command p50 / p99 | 503s | Relayed kept | Coordinator calls: wall p50 / max, relays p50 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| W0, per chain | 2 (1) | 5 / 25 | 501 / 982 / 1,865 | 448 / 371 | 1,853 / 5,869 | 15 | 0 of 1,625 | none |
| W0, `/read_many` | 1 (0) | 3 / 19 | 428 / 703 / 1,230 | 435 / 388 | 1,488 / 3,101 | 0 | 353 of 1,234 | 126: 3 / 18 ms, 2 |
| Known 420, per chain | 3 (2) | 36 / 77 | 757 / 1,190 / 2,440 | 750 / 472 | 2,449 / 5,627 | 1 | 0 of 8,418 | none |
| Known 420, `/read_many` | 1 (0) | 59 / 103 | 513 / 858 / 1,715 | 539 / 436 | 1,834 / 3,530 | 0 | 13,844 of 14,585 | 370: 48 / 226 ms, 33 |
| All 420, per chain | 8 (7) | 423 / 453 | 6,690 / 10,192 / 10,476 | 8,997 / 6,223 | 5,259 / 42,922 | 453 | 0 of 6,426 | none |
| All 420, `/read_many` | 7 (6) | 423 / 452 | 4,745 / 9,524 / 10,410 | 4,432 / 2,677 | 7,187 / 32,481 | 373 | 3,951 of 11,612 | 112: 98 / 330 ms, 63 |

- **W0 does not get worse.** Batch p50 428 against 501 ms, and no 503s against 15, on one term.
- **The known-chain arms judge the wide batch.** No read failed in either. Relayed reads answered p50 500 ms after the
  batch's posts and the direct ones 525. Per read, the batch took 13 ms with `/read_many` against 21 per chain.
- **The all-420 arms are information only.** About 60% of their reads went to shards the bed never created and failed
  as "no group" after a walk of the bootstrap members, which no relay shortens. Even so, `/read_many` halved the
  leader's dependency phase (p50 4.4 s against 9.0 s) and its cycle (2.7 s against 6.2 s).
- **The coordinator's cost.** A coordinator's call took p50 48 ms on its own clock for 33 relays (max 226 ms), and the
  members' process main CPU read p50 68% in both known arms. Workers gives no CPU time inside an isolate, so the bed
  cannot split the coordinator's share; hosted, each call's `readMany` line sits in its invocation beside `cpuTimeMs`,
  which is what the flip reads.
- **`fresh` is checked per chain.** Of 14,585 known-arm reads with `/read_many` on, 741 were read directly: chains with
  no cached leader, calls of one chain, and any answer not kept. The rule is unit-tested
  (`read_many_keeps_a_relayed_read_only_from_the_leader_at_the_held_term`) and planted (`tests/m0carried/plant487.py`,
  4 of 4 caught).

### `warm-start` on the bed (2026-12-13, $0): the new leader's walks fall from 56 to 82 to 0 to 24

**On a cold leader, the guess sent almost every chain the new leader had never read through `/read_many`, and its batches
answered in tens of ms where they had taken 400 ms.** The bed's queue is still its one main thread, so the hosted gain
is [inference] until a hosted row; what the bed shows is the walks gone. Design: `decisions/DECISIONS.md`,
"`warm-start`". Raw: the bed's `runs/RM-WS*` and `runs/RM-MAIN` (not committed).

Each arm is the front bed at 4/s for 120 s with F354's stand-in knobs, `wide=420`, `known=1` and `many=1`.
`tests/frontbed/transfer.mjs` moves the leader from site 0 to site 1 at +61 s and +103 s. `warm=0` turns the guess off;
the control arm runs the `/read_many` build from main before this change. Each cell covers the new leader's batches
posted in the 20 s after its election, or until the leader moved back to site 0.

| Arm | Transfer | Reads | Relayed and kept | Walked | Batch wall p50 / p90 / max (ms) | Command p50 / p99 (arm) |
| --- | --- | --- | --- | --- | --- | --- |
| main's build (control) | 1st / 2nd | 117 / 322 | 61 / 244 | 56 / 78 | 444 / 665 / 672; 432 / 1,085 / 1,162 | 1,723 / 4,616 |
| `warm=0`, a | 1st / 2nd | 249 / 523 | 167 / 462 | 82 / 61 | 500 / 962 / 972; 411 / 715 / 818 | 1,599 / 3,298 |
| `warm=1`, a | 1st / 2nd | 678 / 1,406 | 672 / 1,406 | 6 / 0 | 23 / 285 / 527; 39 / 74 / 128 | 1,642 / 3,476 |
| `warm=0`, b | 1st / 2nd | 220 / 289 | 149 / 229 | 71 / 60 | 322 / 686 / 953; 389 / 622 / 684 | 1,771 / 7,212 |
| `warm=1`, b | 1st / 2nd | 154 / 428 | 130 / 428 | 24 / 0 | 248 / 682 / 1,453; 23 / 42 / 48 | 1,683 / 3,868 |

- **The walks go.** Without the guess, the new leader walked 56 to 82 chains after each election. With it, 6 and 24
  after the first transfer and 0 after the second, when the guess also had the cached chains the first term left.
- **Wrong guesses were rare.** No chain in any arm was read again at a leader a relayed `NotLeader` named (0 direct
  reads), so the walks left with the guess on are chains the guess did not place or got wrong. The keep rule is
  unit-tested and planted (`tests/m0carried/plant488.py`, 4 of 4 caught).
- **More batches.** With faster batches the new leader cut 40 batches in its 20 s against 15 to 24, so it read more
  chains in all.
- **The arm's command times do not move** (p50 1.6 to 1.8 s in every arm): at 4/s the bed's commands do not wait on the
  new leader's first batches.
- **Every arm, the control included, made 4 term changes for 2 transfers**: the leader went back to site 0 10 to 21 s
  after each transfer. It is the bed's own behavior on today's build, not the guess's.

### The `/read_many` hosted row (plan for the lead's GO)

One row on graft-m7cal's shape decides (a2) with `/read_many` in, under the $10 stop.
- **Install.** A fresh graft-m7cal from `f361-readmany`'s head, FRONTS=1, the F361 rerun's chain (`prep` to `users`,
  `imagecheck`, `cal`, then `down`).
- **Load.** As the rerun: `CAL_STEPS=50:90,50:120`, two transfers 60 s apart by `tests/frontbed/transfer.mjs`, the
  sites' logs 10 s at a time, the `voters` step before `down`.
- **Lines.** (a) election to first answer from the new leader, 2 s or less, on each transfer; (a2) every command
  waiting at the election, and every command admitted in the first 2 s, answered within 5 s of the election, on each
  transfer; each leader's clock lag behind its callees reported beside them (F360). Information: each backlog batch's
  width and wall, `depRelayed`, and the read rows' `relayed` share.
- **The flip's read.** For each coordinating member, its `readMany` lines joined to their invocations' `cpuTimeMs`,
  and its own `cycleMs` and `queueSlotMs` against the same member's in the steady minute before the transfers. A
  measurable rise fires `read-many`'s flip.
- **Guards.** STOP 9.5 on the prefix meter, CAL_STOP_LOAD 4.5, the chain's EXIT trap running `down`, ROW_MAX 7,200, an
  empty read-back, `tests/m7/wp4/active.txt` pushed before `genesis`. A start that dies before the load on a harness or
  platform cause may start once more under the same STOP.
- **Cost.** Expected $3.5 to $4.5, at most $5: the rerun on the same chain cost $3.60. `/read_many` adds requests only
  on the coordinators, fewer in all than the per-chain reads it replaces [inference].

### The `/read_many` hosted row (2026-12-12): (a) met on 2 of 2, (a2) missed on 2 of 2; the stop

The plan above, on a fresh graft-m7cal from `02f75cf3` (`3abf74a07` and its `active.txt`), the lead's GO of 2026-12-12.
The first start died at $0 before the load, `apps init` holding one Cloudflare API connection 15 minutes with no reply,
and was torn down with an empty read-back; the second, the one restart the guards allow, ran the row. Spend $4.28 on
the prefix meter (load $1.28); torn down 00:04:40Z with an empty read-back. Raw: `tests/m7/raw/f361-readmany/`.

| Line | Result |
| --- | --- |
| (a): election to first answer from the new leader, 2 s or less | **met on 2 of 2**: 268 and 29 ms after `transfer.mjs` saw the new leader (`afterLedMs`), 1,779 and 766 ms after the transfer began, both direct; 0 answers through the old front after the election |
| (a2): every command waiting at the election or admitted in its first 2 s answered within 5 s of it | **missed on 2 of 2**: 103 of 424 and 92 of 369 (24%); the last answered at +32.1 s and +30.4 s, p50 +12.2 s and +6.5 s |
| Leader lag behind its callees (F360), p50 / p90 | term 2 (site 0, steady) -8 / 5 ms; term 3 (site 1) 480 / 600; term 4 (site 0) 268 / 513; term 5 (site 1) 231 / 490; term 6 (site 0) 232 / 319 |
| Answered, of 50/s | step 1 (90 s, no transfer) 43.9/s, 87.8%, 14 503s; step 2 (two transfers) 38.5/s, 77.0%, 582 503s, all shed |
| Front sheds; `noFront` | 1 (site a), 10 (site b), 0 (site c) shed lines; 312 `noFront` |
| `dup` on every voter | 0, 0, 0 |
| Relayed against direct (every logged read) | 38,998 relayed and kept, 2,936 direct (2,886 of them walks to a leader not yet cached) |
| First-read `rtt` p50 (load) | 440 ms (p90 671); all reads 469 ms |

**`/read_many` did what it was built for.** The wide batches after each election came back in about a round trip:
- **Site 0's leaderships (terms 4 and 6) read every chain by relay.** Entry 5030's 403 reads answered 1.2 s after their post, with the slowest relayed read at 662 ms. Term 6's batches of 189 and 231 answered in 600 and 652 ms.
- **The rerun's entry 5013, for comparison,** read 416 chains and answered 14.8 s after its post.
- **Site 1's leaderships held few cached leaders,** so most of their reads walked the bootstrap members. Their batches of 348 and 365 answered in 2.2 and 3.4 s, with the relayed part of each answered within 478 ms.

**Line (a2) fails on the steady state, not on the batch.** The same 5 s measure fails before any transfer:
- **Step 1, with no transfer, answered 19% of all commands after more than 5 s** (p50 3.2 s, p90 15.9 s).
- **Comments, the mix's largest kind, answered p50 3.0 s and p90 4.0 s.** The branch commands answered p50 16.8 s.
- **By kind and leader, comments waiting at site 0's two elections were all answered within 5 s** (100% and 100%, last at +4.5 s and +4.2 s).
- **Comments waiting at site 1's two elections were answered within 5 s only 32% and 30% of the time** (last at +14.5 s and +7.9 s). Site 1's leaders ran 230 to 480 ms behind their callees and read mostly by walk.
- **The rerun, by the same measure,** answered 26%, 0%, 21% and 33% of commands within 5 s of its four elections, and 38% of its step 1 commands took more than 5 s. So `/read_many` moved every number toward the line, but (a2) as written cannot pass while the steady load holds a fifth of commands past 5 s.

**The flip read: the coordinator cost too little to see.**
- **The leader's own coordinator** (site a's busiest `/read_many` object, 207 of 250 calls) logged 1 to 12 ms of CPU per call, `cpuTimeMs` p50 3, against `readMany` wall p50 29 ms (max 194).
- **The leader's `cycleMs` p50 per 10 s** read 208 to 352 ms, with one 1,052. Its `queueSlotMs` read 423 to 784 ms, against 182 to 406 and 128 to 1,082 on the rerun. No rise is measurable, so `read-many`'s flip does not fire.
- **A caveat: Workers Logs kept only 250 `readMany` lines, 245 of them before the load.** Under load the dataset sampled (F360's cap), so the in-load cost is the `abpoll` stats', not per call.

**The stop.** By the lead's ruling, (a2) missing stops the work after this row; no second start on the same cause.
The next question is the lead's: (a2)'s 5 s against a steady p90 of 15.9 s for every command, or (a2) judged on
comments, or the steady tail first (the branch commands' 16.8 s p50, and site 1's walks).

### How the lines are judged (the lead's ruling, 2026-12-13)

The branch commands' 16.8 s p50 is the composite's sum, not one slow call (`decisions/OPEN-QUESTIONS.md`, F362). A
branch command runs 5.25 REST calls one after another on average, and each ran p50 2.1 to 3.6 s in step 1, as a comment
does. Judging a command against 5 s therefore judges how many calls the mix chains, not the server. So from the next
row on:
- **The steady line.** In step 1, with no transfer, at most 5% of REST calls take over 5 s. On the `/read_many` row 0.7%
  of 7,535 did, against 28.3% on F361's rerun.
- **(a2), per call.** Every REST call waiting at the election, or admitted in its first 2 s, is answered within 5 s of
  it. On the `/read_many` row site 0's two elections held (458 of 458, 460 of 460) and site 1's missed (43% and 31%,
  last at +14.5 s and +7.9 s).
- **Per-command times** are reported beside both lines, unjudged. F360's target of about 3 s p50 per call stays.
- **The answered line** counts server failures only (5xx, sheds and timeouts) against 95%. The mix's 422s and 409s do
  not count: step 1's 87.8% is 99.6% without them, and step 2's 76.9% is 88.8%. A 422 or 409 the server should not have
  answered is a server bug and gets fixed. Every pull request 422 the edge logged was one (`OpenPr` refused a base a
  merge had moved since the edge read it; F362), and `decide` now opens the pull request at the base's current tip.

### The `warm-start` hosted row (plan for the lead's GO)

One row on graft-m7cal's shape judges `warm-start` and the stale-base fix on the lines of 2026-12-13, under the $10 stop.
- **Install.** A fresh graft-m7cal from `f362-warmstart`'s head, FRONTS=1, the `/read_many` row's chain (`prep` to
  `users`, `imagecheck`, `cal`, then `down`), `EDGE_VARS='--var FRONT_AUDIT=ack'`.
- **Load.** As the `/read_many` row: `CAL_STEPS=50:90,50:120`, CAL_USERS 960, two transfers 60 s apart in step 2 by
  `tests/frontbed/transfer.mjs`, `entrypoll.mjs` and `abpoll.mjs` beside it, the `voters` step before `down`.
- **Lines** ("How the lines are judged").
  1. The steady line: in step 1, at most 5% of REST calls take over 5 s.
  2. (a2) per call: on each transfer, every REST call waiting at the election or admitted in its first 2 s answered
     within 5 s of it. The `/read_many` row missed it only at site 1's elections, so those decide.
  3. The answered line: at least 95% of calls without a server failure (5xx, shed or timeout), the mix's 422s and 409s
     not counted.
  4. (a) election to first answer, 2 s or less, kept from phase 3. Zero `dup` rows on every voter.
  Reported beside them, unjudged: per-command times by kind; each leader's lag behind its callees (F360); on each new
  leader, its walks, its batch walls and `depRelayed`; the pull request 422 count, expected near 0 with the fix.
- **`warm-start`'s flip.** Guessed chains answered `NotLeader` (direct reads after a call against relayed reads kept),
  and the new leaders' walks against the `/read_many` row's 2,886.
- **Guards.** STOP 9.5 on the prefix meter, CAL_STOP_LOAD 4.5, the chain's EXIT trap running `down`, ROW_MAX 7,200, an
  empty read-back, `tests/m7/wp4/active.txt` pushed before `genesis`. A start that dies before the load on a harness or
  platform cause may start once more under the same STOP.
- **Cost.** Expected $3.5 to $4.5, at most $5: the `/read_many` row on the same chain cost $4.28. The guess adds no
  request, since a guessed chain rides a call the batch already makes.

### The `warm-start` hosted row (2026-12-13): every line missed; the stop

The plan above, on a fresh graft-m7cal from `23e51aeef` (with `b8ef3362b`'s `active.txt`), the lead's GO of 2026-12-13.
One start, no restart. Spend $3.79 on the prefix meter (load $1.00); torn down 03:01:40Z with an empty read-back. Raw:
`tests/m7/raw/f362-warmstart/`.

| Line | Result |
| --- | --- |
| Steady: at most 5% of step 1's REST calls over 5 s | **missed**: 33.1% of 6,938 (p50 3.3 s, p90 7.4 s), against 0.7% on the `/read_many` row |
| (a2), per call, on each transfer | **missed on 2 of 2**: 323 of 473 (68%) at site 1's election, 0 of 487 at site 2's (its first batch answered +15.0 s) |
| Answered, server failures only, 95% | **missed**: step 1 89.4% (732 sheds), step 2 61.8% (2,902 sheds, 249 unanswered) |
| (a): election to first answer, 2 s | **missed on 2 of 2**: 4.3 s after site 1 led; none from site 2 before the leader left it |
| `dup` on every voter | 0, 0, 0 |
| Leader lag behind its callees (F360), p50 | term 2 (site 0, step 1) 570 ms (p90 875), against 66 on the `/read_many` row; site 0's later terms 0.9 to 2.5 s |
| Pull request 422s | **0** of 774 (407 and 352 on the `/read_many` row): the stale-base fix holds |
| Merge 409s | 359 (`BaseModified`), as specified |
| Per command, p50 / p90 (unjudged) | step 1: branch 19.8 / 31.6 s, comment 3.4 / 7.4, issue 6.4 / 11.6, release 3.5 / 7.6 |

**The two planned transfers made nine leaderships.** After each move off site 0, the new leader's `home` rule moved the
group back to site 0 (`TransferStarted { why: Home }`, logged 4 times; `crates/raft/src/member/health.rs`, home), and
the load's next transfer moved it again: terms 3 to 11 in 108 s, site 0 at +11.1, +38.8, +82.4 and +108.2 s. The
`/read_many` row had the same shape (terms 3 to 6, site 0 at +11.0 and +70.8 s), and on the bed every arm, the control
included, did too. So (a2) was judged across elections the plan did not count on [measured: `voters.jsonl`
`leadPhases`].

**The steady step was already worse before any transfer.** In step 1 the leader's own times match the `/read_many`
row's (commit p50 0.80 to 1.07 s against 0.73 to 1.12, `queueSlotMs` 0.41 to 0.76 s against 0.42 to 0.77), but its clock
ran p50 570 ms behind its callees against 66, its `Member` objects ran in ORD and MIA against ATL and MIA, the edge's
`tier` read took p50 664 ms (p90 1.7 s) against 530 (780), and site a's front shed 57 times at 256 open handlers
against 1 [measured]. Warm-start touches neither the step-1 leader (1 walk in 11,764 reads) nor the edge, so the miss
is placement and the front's handler cap, not the change; F360's install-to-install variance is [inference] for the
rest.

**Warm-start did what it was built for where it ran.** Site 1's new leaderships read 1,574 of 1,644, 531 of 538 and
1,146 of 1,149 chains by relay (walks 70, 7 and 3), against 6 of 502 and 859 of 1,289 on the `/read_many` row (walks 475
and 428). Site 2's one leadership, a site that had never led, read its first batch of 211 chains directly (122 cached,
89 walked) and answered it at +15.0 s, its reads waiting on its callees as F361's entry 5013 did; its next batches of
508 and 189 chains went by relay in 1.2 s.

**The stop.** By the lead's ruling, (a2) missing stops the work; no third row on the tail without a ruling. The
questions for the lead: the `home` rule's move back during a transfer test (the row's election count is the test's own
doing, not the load's); the steady step's install variance (a 0.7% and a 33.1% row on the same build family); and a
first batch on a site that never led, which no cache or guess can warm.

### The F363 and home-guess hosted row (the lead's standing GO, 2026-12-13)

One row on graft-m7cal's shape, the `warm-start` row's chain and load, from the head that carries F363 and F362 (c)'s
home guess, under STOP 9.5.
- **Lines** ("How the lines are judged"): the steady line against this row's own step 1; (a2) per call, not counting a
  site's first leadership; a site's first leadership answered within 15 s of its election; the answered line; (a);
  zero `dup` rows. F363's line: no `TransferStarted { why: Home }` while the leader takes 50/s, and each planned
  transfer's leader holds until the next transfer or the step's end.
- **Reported beside them, unjudged:** each `Member` object's colo and each leader's lag behind its callees (F360); on
  each new leader its walks, its first batch's wall and `depRelayed`; the front's residence split (F362 (b), the
  lead's ruling): `frontResidence` lines, `entryAt - admitAt` (front admit to the leader's turn) and `doneAt -
  entryAt` (the turn to the reply), both across two clocks, with `sentAt - entryAt` on the leader's.
- **Guards and cost** as the `warm-start` row's: expected $3.5 to $4.5, `active.txt` pushed before `genesis`, an empty
  read-back.

### The F363 and home-guess hosted row (2026-12-13): steady and first leadership met; (a2) and the answered line missed

The plan above, on a fresh graft-m7cal from `6205829b` (with `2b2920ed`'s `active.txt`), the lead's GO of 2026-12-13.
One start, no restart. Spend $3.80 on the prefix meter (load $1.26 for 10,501 commands); torn down 07:06:52Z with an
empty read-back. Raw: `tests/m7/raw/f363-homeguess/`.

| Line | Result |
| --- | --- |
| Steady: at most 5% of step 1's REST calls over 5 s | **met**: 0 of 7,892 (p50 2.4 s, p90 3.2 s), against 33.1% on the `warm-start` row |
| (a2), per call, not counting a site's first leadership | **missed**: site 1's term 3, 327 of 351 (93%, last +8.2 s); site 0's term 5, 310 of 620 (50%, last +49.1 s) |
| A site's first leadership answered within 15 s | **met**: site 2's term 4 committed its first `Events` entry 3.2 s after the election; its cold batch went as calls (below) |
| Answered, server failures only, 95% | step 1 **met** at 100.0%; step 2 **missed** at 93.6% (701 503s: 694 front sheds, 3 unanswered) |
| (a): election to first answer, 2 s | **missed on 2 of 2**: the first answer through the new leader's front came 38.9 s after site 1 led, and none from site 2 before it lost leadership (`transfers.json`) |
| `dup` on every voter | 0, 0, 0 |
| F363: no `Home` transfer at 50/s; each planned transfer holds for its step | **met at the first transfer, missed at the second** (below) |
| Pull request 422s | 0 of 1,676 |
| Per command, p50 / p90 (unjudged) | step 1: branch 13.6 / 15.9 s, comment 2.4 / 3.2, release 2.4 / 3.3 |

**F363's line.** The first planned transfer (0 to 1, term 3) held for the 61 s until the next one, at about 50
commands a second: the `home` rule no longer undid it, where on the `warm-start` row it fired 10 s after each election.
The second (1 to 2, term 4) lost leadership to site 0's term 5 18.2 s after its election. What started term 5 is not
in the row's data [unverified]: Workers Logs kept 2,000 events per site per 10 s and none of the minute's alarm lines,
and the trace poll asks for no `Transfer` rows. It is not the `home` rule as F363 measures it: site 2's leader held 207
and 208 commands in its lanes at its two `/stats` reads (+5 and +15 s), far over `HOME_QUIET_QUEUE` (16) [measured]. Its
first entries took 3.1 s to commit and its reads waited p50 2.5 s on its callees (below), and every voter received 71 to
87 `/suspect` reports in the 10 s after the election, so an election that the edges' `suspect` reports started is the
likelier cause [inference].

**The first leadership.** Site 2 had never led. Its first `DepsWanted` (entry 5441, 201 chains) went as `/read_many`
calls: 201 of 201 relayed, wall 1.2 s, against the `warm-start` row's entry 5118 (211 chains, 0 relayed, +15.0 s)
[measured]. Its first `Events` entry committed at +3.2 s, so the home guess did what it was built for. Its leadership
still ran slow: its dependency reads' callees answered p50 2.5 s after the leader's own clock read their answer
(204 reads), against 75 to 234 ms on the other terms, so its isolate stalled, F360's shape [inference].

**The front's residence split (F362 (b)), per acknowledged command through a front.** 16,382 `frontResidence` lines
(11,274 site a, 5,102 site b, 6 site c). Front admit to the leader's turn (`entryAt - admitAt`, across two clocks) p50
582 / p90 812 ms in step 1 and 698 / 1,122 in step 2; the turn to the reply (`doneAt - entryAt`) 256 / 371 and 284 /
822; the leader's own entry to commit 145 / 232 and 162 / 249; the total 850 / 1,076 and 972 / 1,906 ms [measured, two
clocks: within F360's lag]. So about two thirds of a front-routed command's time is before the leader's turn: the
window, the send and the leader's queue. The load counted 694 front sheds, all in step 2; the sampled front logs show 12 of them on site c's front at +5 to
+20 s of site 2's term.

**Placement and leader lag.** The busiest `Member` objects ran in IAD (5.5 and 2.1 CPU-s), MIA (4.0) and SIN, against
ORD and MIA on the `warm-start` row. Each leader's lag behind its callees, p50 (p90): term 2 (site 0, step 1) 190 ms
(401), term 3 (site 1) 75 (223), term 4 (site 2) 2,493 (2,688), term 5 (site 0) 234 (484); 570 ms on the `warm-start`
row's step 1.

### Term 5's cause (the lead's ruling, 2026-12-13)

**The $0 check fits `progress-suspect`.** On the row above no voter applied an entry from +4.4 s to +18.1 s of site 2's
term (`Applied` trace rows; site 0 applied 5,442 at +18.1 s as term 5's leader). Site 2's leader cut its last batch at
+1.3 s and held 207 and 208 commands queued at +5 and +15 s, and every voter took 71 to 87 `/suspect` reports in the
10 s after the election [measured]. Both followers therefore went past CALL_DEADLINE without progress, two colos'
reports could count, and their promises lapsed into site 0's pre-vote [inference: the row logged no verdicts]. The
leader did not run long turns as far as the data shows (one `cycleMs` sample, 2,094 ms); it stopped cutting, and what
held its batches is [unverified]. `a_leader_whose_dependency_reads_stall_loses_its_lease_to_two_colos_reports`
(`crates/raft/tests/leadership.rs`) reproduces the path in the simulator and passes on main: the rule did what it says.

**The row.** The plan above from main's head, with:
- `Reported` (28) and `Transfer` (32) trace rows in `entrypoll.mjs`;
- each `/suspect` report's verdict, whether it counted, and the follower's evidence (`suspectReport` log lines);
- pre-vote and vote sends and answers with their `Deny` code (`/elections`, in `evidencepoll.mjs`);
- each voter's last accepted append, last progress, withhold and the leader's dependency reads in flight, every 2 s
  (`/status`'s `evidence`, `evidencepoll.mjs`).

### The term-5 row (2026-12-13): no stall; term 5 was the `home` rule after the load ended

The plan above on a fresh graft-m7cal from `ed790dac` (`4717a9b7`'s code and instruments, plus `active.txt`), the
lead's ruling of 2026-12-13. One start, no restart. Spend $3.68 on the prefix meter; torn down 09:25:51Z with an empty
read-back. Raw: `tests/m7/raw/f363-term5/`.

| Line | Result |
| --- | --- |
| Steady: at most 5% of step 1's REST calls over 5 s | **met**: 0 of 7,861 (p50 2.2 s, p90 2.9 s) |
| (a2), per call, not counting a site's first leadership | **met at 90%** (`FRAME.md`, the operator decision of 2026-11-16; the lead's ruling, 2026-12-13): site 1's term 3, 329 of 356 (92%, last +7.3 s); term 5 started after the load ended, so it has no calls. The gap is in F363's row |
| A site's first leadership answered within 15 s | **met**: site 2's term 4 committed its `Noop` at +1.0 s; its first batch (entry 5358, 167 chains) went 166 relayed in 1.2 s; every call waiting at its election answered by +9.6 s (171 of 360 within 5 s) |
| Answered, server failures only, 95% | **met**: step 1 100.0%, step 2 96.6%, nothing unanswered. Beside it: step 2's 382 503s are the front's sheds. Site c's front, the new leader's site, logged `256 client handlers open at limit 256` for 375 of them from +3.5 to +27.8 s after site 2 led, while a command's step-2 residence in a front ran p90 3,981 ms |
| (a): election to first answer, 2 s | **met on 2 of 2**: the first answer from the new leader came 158 and 1,723 ms after it led, both direct; through its front, 1,845 and 2,911 ms; 0 answers through the old front after either election (below) |
| `dup` on every voter | 0, 0, 0 |
| F363: no `Home` transfer at 50/s; each planned transfer holds for its step | **met**: both planned transfers held to the step's end; the one `Home` transfer came 27 s after the load stopped (below) |

**Term 5's cause [measured].** Site 2's term-4 leader logged `Transfer { to: 0, why: Home }` (trace kind 32, cause 4)
at +56.3 s, and site 0 won term 5 at +56.8 s with both voters' vote granted (`/elections`, no denial). Step 2 ended at
+28.8 s; the last client call started at +51.6 s and ended at +54.6 s, and in the 10 s before the transfer 6 REST calls a
second started, against 77 a second 30 to 40 s before it, so the leader was quiet by F363's measure [measured]. This is
the `home` rule as `home-quiet` intends it: a group goes home once its load lets up. No `/suspect` report counted on any
voter during site 2's term: all 84 `/status` reads of the three voters in it show `colos` 0 and no withhold active
[measured]. Each follower's last progress stayed under 1 s old for all of site 2's term (every 2 s read). Workers Logs
kept `suspectReport` lines only from before the load: 1,604 lines from terms 1 and 2, the last 351 s before site 2's
election, every one `counted: false`, with the 11 `busy` and 1 `started` verdicts in term 1 during the install
[measured]. Sampling left the logs no lines from term 4.

**The row did not reproduce last row's stall [measured].** Site 2's leader appended and committed throughout: followers'
commit rose from 5,357 at +1.9 s to 5,501 at +55.7 s, the leader's `depsInFlight` read 0 at every 2 s read, and the most
any leader held was 1. So this row says nothing about what held last row's frozen batches. Of the three candidates,
neither a dependency read that never answered nor the isolate missing turns is ruled in or out: last row's leader logged
no read past +1.3 s (`/deps_log` has its batches' reads only once their entry is used, and none was) and its clock
trailed its callees by p50 2.5 s, against 52 ms ahead here [measured]. A lookup mark is [inference] the least likely: the
first batch's reads went by relay, which takes no mark.

**(a), measured both ways [measured].** The row's `logs` step pulls the edge's Workers Logs a minute at a time, and
every minute of the load hit the 2,000-event cap, so its `edge.jsonl` holds no event from the 26 s after site 1 led
or the 23 s after site 2 did. `transfers.py` read the first answer it could see, 10.9 and 7.6 s after each election,
both through the front. Re-pulled at $0 a second at a time over the 16 s from each transfer (no second capped;
`tests/m7/raw/f363-term5/a-repull.jsonl.gz`, `transfers-repull.json`), the new leaders answered:

| Election | First answer, any route | First through the front | Answers in the first 2 s, direct / front |
| --- | --- | --- | --- |
| Site 1, term 3 | 158 ms, direct | 1,845 ms (site b's front, entry 5110) | 123 / 72 |
| Site 2, term 4 | 1,723 ms, direct | 2,911 ms (site c's front, entry 5359) | 80 / 0 |

So (a) is met on 2 of 2 as `transfers.py` judges it, on any route, and the front routed to each new leader within
1.8 and 2.9 s. The edge sent direct during that gap, and no command went through the old front after either
election. The `logs` step now also pulls the edge a second at a time from the load's start (`edge-load.jsonl`), and
`transfers.py` reads that file first, so a later row's (a) is not judged on a capped minute. The sheds are a separate
matter: they came at site 2's own front, which took the group's whole load while its first leadership caught up, and
they start at +3.5 s, after the front had begun routing to it.

**Beside the lines.** The front's residence split, p50 / p90: step 1 admit to turn 580 / 784 ms, turn to reply 290 /
420, total 879 / 1,087 (7,093 commands); step 2 753 / 1,176, 315 / 2,903, 1,038 / 3,981 (9,886). The busiest `Member`
objects ran in MIA (2.9, 2.8 and 2.4 CPU-s), ORD, KIX and ATL. Leader lag behind callees, p50 (p90): term 2 97 ms (283),
term 3 143 (324), term 4 -52 (96), term 5 261 (356).

## Phase 4 on the bed (2026-12-13, $0): 4/s meets every line; 8/s misses one term and the transit line

**At 4/s every line holds. At 8/s the front answered 93.8% against the control's 79.9%, and its first reads reached
their callees in 3 ms p50. But the leader moved twice, and follower transit p99 was 1.1 s, so two of 8/s's four lines
miss.** Both moves at 8/s followed the leaders' own `STEP_DOWN` rules, mostly `Confirm`: storage confirms ran p50
1,100 ms against the rule's 500 ms, on a members' process at 96% of one thread. That fits the bed's ceiling ("F354 in
the bed") more than the front [inference]: the control lost its leader too, on the same rules. Raw:
`tests/m7/raw/f334-p4/` (`arms.sh` ran the arms; `reads.py` gives the first-read figures from each arm's `deps.jsonl.gz`).

The bed: a fresh 451 MB a member fullbed from `7873a97b` (`USERS=480 N=240 COLOS=LAX,ORD`), fronts in their own
process with a 50 ms window. Each arm ran 300 s of BF-62's mix with storage at `disk=c30+1000,a80-700` and F1's hold and
floor. The stand-in's `d` was off, so every dependency read ran for real against the bed's shard members. P4-8-down is
today's edge with no front bound (`run.sh down`) on the same bed and knobs. "First read" is `entrytrace.py`'s `arrive`:
a batch's first read's handler start, on its callee's clock, less its post on the leader's. Both run on one host's
clock, so the skew is zero. It covers every batch in the arm's load window, on every leader.

| Arm | Terms (changes) | Answered, server failures only | 503 | cmd p50 / p99 ms | Follower transit p99, max of 3 | First read `arrive` p50 / p90 / p99 ms | Leader open p50 / p99 | Members' main CPU p50 | Byte, `dup`, read-back |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| P4-4, front, 4/s | 1 (0) | 1,080 of 1,080 (100%; 120 more are the mix's 422s) | 0 | 1,045 / 2,570 | 844 ms | 1 / 3 / 8 (855 batches) | 1 / 5 | 53% | pass: 1,080 equal, 120 `moved`; 0, 0, 0; 1,200 of 1,200 |
| P4-8, front, 8/s | 3 (2) | 2,021 of 2,169 (93.8%) | 148 | 4,134 / 22,034 | 1,113 ms | 3 / 14 / 40 (430 batches) | 9 / 27 | 96% | pass: 2,016 equal, 182 `moved`, 0 `notDone`; 0, 0, 0; 2,215 of 2,215 on a quiet re-read |
| P4-8-down, no front, 8/s | 2 (1) | 1,705 of 2,187 (79.9%) | 482 | 2,878 / 18,537 | 1,663 ms | 1 / 11 / 38 (367 batches) | 11 / 28 | 89% | control |

- **4/s meets every line**: one term, every command answered, follower transit p99 844 ms, and the first read 1 ms
  p50.
- **8/s, at least 90% answered: met** at 93.8% (2,021 of 2,169 without the mix's 422s), against the control's 79.9%.
- **8/s, the first read within 100 ms p50: met** at 3 ms (p99 40), the control's 1 ms. Real reads leave the leader at
  once on the bed, front or not, so the line that separates the arms is the answered share, not the read.
- **8/s, one term: missed.** The leader moved at 3:18 and 4:05 into the load (terms 3 and 4). The first move was
  site 0's `StepDown { why: Confirm }` with a transfer to site 2. The second followed site 2's `Confirm` step-down
  (p99 1,251 ms) and its `CommitErrors` step-down. Across its members the arm logged 10 `Confirm` step-downs (p99 1,058
  to 2,093 ms against the rule's 500 ms) and 2 `CommitErrors`, against 1 and 2 in the control, whose one move at 4:10
  followed them.
- **8/s, follower transit p99 under 1 s: missed** at 1,007 to 1,113 ms across the three followers. The control ran
  1,163 to 1,663 ms.
- **The read-back.** `check.mjs` read 2,195 of 2,215 acknowledged writes during the arm and got a 503 on the other 20,
  because it ran on the loaded bed. A re-read on the quiet bed with three tries read all 2,215 [measured]. So no
  acknowledged write was lost.
- **The plan's wrong builds.** A front that queues commands past their window would show fine reads and falling
  answers. Here the reads are 3 ms and the answers rise from 79.9% to 93.8%. A front that leaves handlers on the leader
  would hold the control's open count. The leader held p50 9 against 11, and p99 27 against 28, so this bed separates
  that build only weakly at 8/s: each step-down sent the front's commands back to their own path (phase 2's rerun).

**Why the leader stepped down [measured counts; inference for the mechanism].** At 8/s the front batched the leader's
work into fewer, larger entries: 67 entries for 710 commands on the final leader, against 182 for 797 in the control.
Each confirm then covered more rows, so the leader's storage confirm ran p50 1,100 ms against 343. The bed's stand-in
charges `c30+1000`, 30 ms plus 1 ms a statement, on a process whose one thread was at 96%. So the confirm rule, which a
7 GB member's disk is meant to trip only when it is truly slow, fired on the bed's CPU. The answered share still rose,
because the front kept the per-command calls off the leader. A hosted member does not share its thread with the edge
and two other sites, so whether larger entries trip `Confirm` hosted is a question for the full row's `confirmMs`, not
for this bed [inference].

**Plants, edgeboot and evalbed.** Plants 480, 481 and 482 catch 4 of 4, 7 of 7 (mutants 4 to 10) and 4 of 4 on
`7873a97b`. Edgeboot passes in both modes. Evalbed passes on the same head, so the evaluation bundle is unchanged. Its
first run failed one check, "no sweep line": the pump's first tick fell in cron period 29952712, which is 7 mod 15, so
`pump.mjs`'s `due` ran the fold audit's `AUDIT_CRON` and no sweep. The rerun's tick fell in 29952716 and passed every
check. That is a timing hole in the bed's sweep check, 1 start in 15 [measured: both periods], not in the bundle.

## The calibration row (after phase 2, hosted, under the $10 stop)

- **Shape.** Phase 2's build on the existing account: an existing install, or graft-m7cal's shape on it. 50/s of
  BF-62's mix for 90 s on a 0.45 GB member, with the trace row's `/deps_log` and `/stats` polls.
- **Guards.** A $10 stop on the meter, an EXIT trap that tears the install down, and a 2 h wall-clock self-teardown.
  Expected $6 to $8.
- **It passes when** all of these hold at 50/s:
  - a batch's first dependency read is answered within 100 ms p50 of its post, on the leader's clock (`rtt` in
    `tests/m7/wp4/readsplit.py`; 43 ms on phase 2's row). The callee-clock `arrive` (1.75 s on the trace row, 477 ms
    on phase 2's) is reported beside it and not gated: under load it measures the leader's frozen clock ("Where the
    477 ms goes", the lead's ruling, 2026-12-12);
  - the leader's `clientBound.open` is under 20 at p99;
  - term 2 holds with no leader change;
  - at least 95% of commands are answered.
- **It fails the flip** when the leader's first read still leaves about 1 s late while the leader holds fewer than 20
  open handlers. Then the queue is not the handlers, and the front is the wrong lever. The work stops and the trace
  goes to the lead before phase 3.
- **Otherwise,** when the open handlers stay at 20 or more, the batching did not take hold hosted. That is a phase 2
  defect to fix before phase 3, not a flip.

### How the calibration row runs (plan for the lead's GO)

- **Install.** A fresh graft-m7cal from phase 2's branch head, as the hedge-hold row ran (`tests/m7/wp4/run7.sh`'s
  chain, `prep` to `cal` then `down`, 91 minutes and $3.22 on 2026-12-08). Nothing hosted binds `GROUPFRONT_<n>`
  today, so no existing install can take the row without its own site day, and graft-m3f's production install is not
  touched.
- **Its site day carries the fronts.** With FRONTS=1:
  - `siteday` deploys the three site scripts as today, then `graft-m7cal-site-{a,b,c}-front` with
    `workers/groupfront/deploy.mjs` (test-faults, FRONT_WINDOW_MS from phase 2's bed);
  - `genesis` and `ops` deploy the edge with `--fronts`, which binds `GROUPFRONT_<n>` to each `<site>-front`.
  So the new scripts and the edge's new bindings ship in the same site day, before the genesis and before any client
  call, as "Install operations", Site day, requires. `down` deletes every script under the prefix, the fronts
  included, and the GroupFront namespaces with the rest.
- **Load.** The hedge-hold row's shape: 960 users, standard-4, `CAL_STEPS=50:90` (90 s at 50/s on a 0.45 GB member),
  with `entrypoll.mjs` (`/deps_log` and the trace rows every 5 s) and `abpoll.mjs` (each voter's `/stats` every 10 s)
  beside it.
- **Guards.** STOP 9.5 on the prefix meter (under the $10 stop, since a read lags by minutes), CAL_STOP_LOAD 4, the
  chain's EXIT trap running `down`, and ROW_MAX 7,200 (the 2 h self-teardown). The read-back must be empty.
- **Cost.** Expected $3.5 to $4.5. The hedge-hold row cost $3.22 with its load at $0.74 for 45 s at 50/s and 90 s at
  100/s; this row's 90 s at 50/s is about the same load. The fronts add one Durable Object request a command and its
  held wall (`scripts/cost.py`, FRONT_WALL_S 0.12 s): for about 4,500 commands, $0.0007 of requests and $0.001 of
  duration at `cf.do.requests` and `cf.do.duration`. The plan's first figure, $6 to $8, was set before this chain's
  measured cost; the guards above do not change with it.

## The DESIGN and DECISIONS changes (phase 0)

- **Stack.** The Workers row names each site's `<site>-front` script, and the Durable Objects row names `GroupFront`.
- **Shape.** The write path, after `inbound-bound`: `GroupFront`, its routing, admission, batching, relay and
  fallback, and FRONT_WINDOW.
- **Commit and read paths.** A repository command goes through its group's front, or direct on any front failure.
- **Invariants.** None changes. The front stores nothing, decides nothing, appends nothing and holds no `Acked`
  (Shape).
- **Failure modes.** A new component, `group fronts`, with a row for each of the eight classes. It is a new failure
  domain: a Durable Object class and a script per site.
- **Deployment modes.** A `group fronts` row: one front script per site script in each mode, and off on workerd
  (lifeboat, evaluation), where the edge goes direct.
- **Install operations.** The front script rolls after its site's day, under the same gates, and a front-only change
  rolls it alone with no member site day.
- **Cost.** `scripts/cost.py` charges one DO request and one held commit's wall (0.12 s) per client repository
  command. The 2,000-developer default moves from $9,348 to $9,349 a month, and the agent layer's base total with it.
- **DECISIONS.** `group-front`: the decision, the oldest-leader check that drops the format gate, what it beat, the
  evidence and the flip.

## How each phase keeps `decide` pure and one entry in flight

- **`decide` is unchanged in every phase.** The front forwards each command's bytes as the edge sends them today.
  The leader still reads each dependency through `fresh` after it admits the batch's commands, so a command held at
  the front waits longer before its read but never uses an earlier one. A revocation acknowledged before the leader
  admits a command still binds it. No new refusal enters any `decide`, so nothing needs replay or an activation point.
- **One entry in flight is unchanged.** The front never appends or cuts. `/commit_many` already feeds the leader's
  queue, and the cut, read-ahead and append stay the leader's. A follower still verifies k+1 after applying k.
- **`Acked` only inside `outcome`.** The front never sees an `Acked`, only the leader's rendered `done`, which
  `commit_all_held` builds on the same path a held `/commit` does.
- **A command in flight at one leader.** One sender per request id: the front while it lives, then the edge, under the
  same id. The leader's request-id join (`by_request`, then the `request` row) makes a second arrival a join, not a
  second command. Phases 1 and 3 prove this with their `dup` hard lines.
- **GHES bytes.** No render moves. Phase 1's (b) compares the bytes on every 2xx, phase 2 keeps that line, and the
  byte-diff rows rerun on the front path in phase 4.

## The BF-62 full-size rerun (after phase 4; Ben's approval)

The rerun repeats graft-m7full ("The full row's rate and cost") on main with the front:
1. Seed to 7.0 GB a member.
2. Run 50/s of the mix until the leader crosses `SPLIT_AT` on its own.
3. Run the restore, the slim and the half check.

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

**The $140 stop is not approved.** It is above Ben's $130 approval, so it goes to Ben with the rerun plan after
phase 4. At the seed's measured cost, the high end ($137) passes $130 in the slim, which would stop the row in its
last stage.

### A failing load aborts at 10 minutes

Ten minutes into the load (`ABORT_AFTER_MIN=10`), `drive.mjs` judges the load so far once (`plan.mjs`,
`earlyAbort`). It aborts on any of these:
- More than 2 leader changes. The full row plans no transfer, so every change counts.
- Under 90% of calls answered, where only server failures count against it (5xx, 429, or no answer).
- Leader confirm p50 over 500 ms together with a `STEP_DOWN` trip whose cause is Confirm.

On an abort, `drive.mjs` stops the clients, marks `ABORT:` with its reasons in `marks.log`, writes an `earlyAbort` line
to `cal.jsonl`, and exits 10. The chain treats that like any non-zero step exit: run7.sh's EXIT trap saves the logs and
tears the prefix down. A load that passes the check writes `earlyAbort` with `why: null` and goes on.
`ABORT=1 bash tests/m7/wp4/load/stub.sh` proves the abort path at $0. It runs a stub load whose leader changes every
4 s and whose entries confirm in 900 ms, and checks that the abort, the exit 10, the mark and the confirm rows all
land.

| Abort point | Prefix spend | Basis |
| --- | --- | --- |
| Install fails | about $3 | plan |
| Load start (after seed to 7.0 GB and 960 users) | about $24 | graft-m7full's meter read $23.89 at load start [measured] |
| The 10-minute check aborts | about $27 to $28 | 10 min at 50/s is 30,000 commands, $3 to $4 at $101 to $130 a million [inference] |

A load that fails the check costs about $28 to $30 with teardown and the meter's lag, against up to $137 for a full
row. graft-m7full's meter read about $26.3 to $26.5 at 10 minutes of its load, but that load committed only 0.9
commands a second.

### Every leader entry's confirm time is logged

The full row runs a test-faults build, so the site writes two more trace kinds (`workers/site/src/host.rs`):
- `EntryConfirm` (35): one row per leader `Events` entry after each storage sync. It records the entry's commands,
  its bytes, the entries in the transaction, and the transaction's storage time. That is the time the Confirm rule
  judges.
- `StepDown` (36): one row per `STEP_DOWN` trip. It records the cause (CommitErrors, Confirm or LoopLag), the target,
  and for Confirm the p99 and the slow count.

Each watch in `drive.mjs` pulls both kinds from every voter into `entry-confirms.jsonl` in the row's folder.
`entrypoll.mjs` also pulls them. `tests/m7/wp4/entryconfirm.py` reads either file. It reports confirm p50 and p99 by
entry size, rank correlations of confirm time with bytes, commands and entries a transaction, and each trip with the
10 s of entries before it. That shows whether large entries drive the slow confirms.

**The rerun's start command** is graft-m7full's (`tests/m7/results/m7-wp4-bf62.md`, "The hosted row's start
command") with a fresh prefix and `ABORT_AFTER_MIN=10` added before `bash tests/m7/wp4/run7.sh`.

## The BF-62 full-size rerun on graft-m7full2 (2026-12-13): stopped at 38 minutes; the git cache's validate queue

The rerun passed the 10-minute check, then its git writes fell behind, and the lead stopped it at 38 minutes of load,
before the split. The cause was one shard container's validate queue: human validates whose callers had gone stayed
queued. Ref count did not cause it. Three fixes and an in-chain guard are on `bf62-fixes`, and the next row's plan is
below. It needs Ben's approval. Times are on the member clock; the orb's clock ran 89.5 s ahead (abpoll's `offsetMs`
89,522), and every orb-side mark below is corrected for it.

### What the row showed

- **Check and spend.** The load started at 19:19 with $23.95 spent: the seed to 7.0 GB a member cost $20.3, and the
  install and 960 users the rest. The 10-minute check passed (`earlyAbort`, `why: []`). The meter read $38.15 at
  19:57, 38 minutes into the load (about $0.37 a minute), and $40.23 after teardown. The teardown read-back was empty
  [measured].
- **Git writes fell behind.** `PATCH git/refs` p50 was 4.6 s at 19:28, 28 s at 19:32 and 79 s at 19:35, and hit the
  client's 120 s timeout by 19:38. `POST git/refs` p50 reached 61 s [measured].
- **One shard's queue grew.** Site 0's shard object (`363cb03d`) ran its detail validates (the validates REST ref
  writes send) at p50 326 ms at 19:20, 51 s at 19:30 and 117 s later. Its pack validates on the same container held
  p50 100 to 150 ms. At the stop it held `queue_depth` 11,077, with `cpu_p99` 0.89 and 218 packs. Sites 1 and 2 held
  2,488 and 1,464 queued. The edge's `apiTiming` showed `validate_tries` 3, the hedges [measured].
- **One burst moved the leader.** Confirm spikes led to a pre-vote at 19:27:29.7, and the `home` rule moved the
  leader back 19 s later (0@2, 1@3, 0@4). That burst is recorded under F360; it is not this row's blocker.
- **Merges answered `warming`.** 336 merges in the edge's sampled logs answered 503 `warming`, from 19:28 to 19:38: 39,
  86, 52, 63, 38, 17, 16, 12, 11 and 2 a minute. Site a's `/merge` answered them at p50 15,020 ms, which is
  `MERGE_WAIT` (15 s) running out. Site a's `shard warm` of the network took 22,975 ms at 19:31:43, against 40 to
  285 ms before the load [measured].
- **Leaked refs.** The leader held 31,920 refs at the stop: 14,735 `load/*` branches, 8,176 `refs/pull/*/head`, 1,258
  `refs/pull/*/merge`, 7,747 `cal-*` tags and 4 others [measured: `/_bed/refs`]. Every `load/*` branch was a leak:
  a branch step that did not merge kept its branch, and 161 deletes of merged ones answered 503 "too large".

### Validate does not slow with ref count; gone callers fill its queue

The bed runs the real `shard-server` from main, with each ref at its own commit over about 220 packs as the leader
held them. It sends REST ref writes' detail validates at 15 a second, pack validates at 15 a second, a catch-up every
2 s and an advertisement every 5 s, on a 4 vCPU orb [measured, `tests/m7/wp4/refbed/loadbed.py`].

| Refs | Run | Detail validate p50 / p99 | Pack validate p50 / p99 | Advertisement p50 | Queue max |
| --- | --- | --- | --- | --- | --- |
| 5,000 to 30,000 | 120 s each | 61 to 67 ms / at most 128 ms | about 19 ms | 10 to 33 ms | 3 |
| 15,000 | 600 s, repack on | 33 ms / 123 ms | 23 ms / 104 ms | 26 ms | 10 |
| 50,000 | 120 s | 66 ms / 124 ms | 18 ms / 38 ms | 87 to 180 ms | 3 |
| 90,000 | 120 s | 67 ms / 128 ms | 19 ms / 40 ms | 127 to 250 ms | 1 |
| 130,000 | 180 s | 21 ms / 32 ms | 8 ms / 17 ms | 169 ms | 0 |

A single named-ref read stays about 2 ms from 1,000 to 90,000 refs. A full ref snapshot grows from 1.7 to 83 ms, and
push connectivity from 12 to 823 ms. Validate stays under a second at every count the next row reaches. A first 600 s
bed collapsed to p50 100 s, but it sent `repack=0` on every catch-up and reached 7,476 packs. That was the bed's own
fault: the hosted site 0 held 218 packs. With repack on, 600 s holds.

The queue is the cause. Go's `net/http` cancels a request's context only after the handler reads the body to its end,
and a human validate waited for its slot before reading. So a REST ref write's validate whose caller gave up (the
edge's hedge after 1 s, or the client's 120 s timeout) kept its place, and later ran for nobody (`decisions/DECISIONS.md`,
`gone-validate`). On the bed, callers give up after 2 s against 3 vCPUs at 15,000 refs [measured,
`tests/m7/wp4/refbed/gonebed.py`]:

| Arm | Load | Main: queue, answered | `gone-validate`: queue, answered |
| --- | --- | --- | --- |
| Steady overload | 200 a second for 90 s | grows to 14,160; 2% then 0% | holds at about 405, drains to 0; 2% then 0% |
| Burst, then normal | 200 a second for 30 s, then 30 a second for 120 s | 2,427; 6% of the next 30 s, 100% after 60 s | 407; 100% from the next 30 s on |

Both builds answer almost nothing within 2 s under steady overload, since a queue of 405 takes about 2.6 s to drain. Recovery is the line that matters. After a burst, main serves nobody until its gone callers have run out; the fix serves
the next caller at once. A burst at the hosted row's rate keeps main behind for good, as on site 0.

### The ref count at the split, with the leak fixed

With every branch step deleting its branch (`plan.mjs`, `writesPerCommand` 2.15), the leader keeps tags,
`refs/pull/*/head` and the `refs/pull/*/merge` of pull requests left open. At the rerun's own pace that is 207 tags,
218 pull heads and 34 merge refs a minute, about 459 refs a minute [measured over 37.5 minutes]. At the plan's full 46
commands a second it is at most about 911 a minute: 10% releases, and up to 20% branch steps once each client's issue
cap is spent [inference from the mix]. The split comes about 90 minutes into the load, so the leader holds **about
41,000 to 82,000 refs at the split**, and 66,000 to 132,000 by the end of the 55-minute hold. Every count is inside
the bed's table. Validate stays under 130 ms p99 at all of them, and the advertisement's p50 at or under 250 ms.

### The warming 503s

The gate counts each `warming` 503 against the answered share. They started at 19:28, right after the leader change,
and fell away from 19:33 while the validate queue still grew. That the merges' catch-up turns waited on the same
container, whose CPU was busy running validates for gone callers, is [inference]. Site a's 23 s `shard warm` at 19:31
fits that, but the row did not log each merge's wait split. A catch-up takes no lock a validate holds (`handleRefs`
takes the writer lock and the network lock shared), so it competes for CPU, not locks. The next row judges this
directly: the rolling guard stops the row if the answered share falls under 85% in any 10 minutes, and the `refused`
table names `warming` by step.

One more fact from the bed: a REST `PATCH` to a commit made by `POST git/commits` validates `held` (409) the first time.
No named ref reaches that commit, so the `named-refs` rule finds it `behind`, the edge catches up, and the validate runs
again: 893 held directories in 120 s on the bed [measured]. That adds a catch-up's time to each such PATCH. It did not
make the backlog, since the held retry carries no body and leaves the queue when its caller goes.

### The fixes on `bf62-fixes`

1. **`gone-validate`.** A human validate reads its body, up to 64 KiB, before it waits for a slot
   (`containers/git/server/main.go`). `TestGateHTTPGoneHumanValidateLeavesTheQueue` fails on main and passes with the
   fix. plant357 mutant 15 is caught.
2. **Ref deletes are narrow.** A ref `DELETE` reads only its own rows, as `PATCH` does (`crates/api/src/narrow.rs`).
   The rerun's 161 branch deletes had read the whole tiers and answered 503 "too large". plant357 mutants 13 and 14
   are caught.
3. **Every branch step deletes its branch**, merged or not (`cal.mjs`), so no `load/*` branch leaks.
4. **The teardown sweeps first.** `run7.sh down` sweeps the shard containers before it saves the logs, and caps the
   edge-load pull at 300 s. The rerun idled 15 containers for 8 minutes behind the logs save, about $5.
5. **The trace is pulled by push count.** The site's `/trace?after=N` answers `{pushed, rows}`, and the driver pulls
   by it (`lib.mjs`, `traceRows`). The rerun's `since` cursor dropped rows stamped before the last row read, among
   them the LoopLag trip at 19:27:10.98.

### The guard runs inside the chain

The chain's `load` step runs `drive.mjs`. Past `ABORT_AFTER_MIN` (10), after the one-time early abort, each 10 s watch
judges `rollingGuard` (`plan.mjs`) over the last 10 minutes on the member clock, which it reads from each `/status`
`now`. It stops the row on any of these:
- more than 4 leader changes;
- answered under 85%, of at least 1,000 calls, counting server failures only (5xx, 429, no answer);
- a Confirm step-down, with confirm p50 over 500 ms;
- `PATCH git/refs` p50 over 10 s, over at least 50 PATCHes (the rerun's crossed 10 s between 19:28 and 19:32).

On a fire, `drive.mjs` writes a `guard` line to `cal.jsonl` and a `GUARD:` mark with the window's figures to
`marks.log`, stops the clients, and exits 10, so run7.sh's EXIT trap saves the logs and tears down. Answered counts
stay monotone across a client's restart. `GUARD=1 bash tests/m7/wp4/load/stub.sh` proves the path at $0. Its stub
leader holds one term for 60 s, so the early abort passes, then changes every 2 s; the guard stops the 180 s step with
exit 10, one `guard` line naming the leader changes, and the mark. `cal.test.mjs` checks each line's boundary. No
side service is needed: the rerun's `guard.mjs` is retired.

### The next row: plan and cost (Ben's approval)

The next row is the rerun again, from `bf62-fixes` once it merges, with a fresh prefix and `ABORT_AFTER_MIN=10`. The
seed is priced from this row, and the load at the lead's about $0.25 a minute, with this row's measured $0.37 as the
high end.

| Stage | Low | High | Basis |
| --- | --- | --- | --- |
| Install, site day, 960 users | $3.7 | $3.7 | this row: $23.95 at load start less the seed [measured] |
| Seed to 7.0 GB a member | $20.3 | $20.3 | this row [measured] |
| Load, about 145 minutes (90 to the split, 55 through the restore) | $36 | $54 | $0.25 to $0.37 a minute [measured on this row; the lead's figure low] |
| Child restore | $30 | $39 | plan |
| Slim, and idle while it slims | $13 | $17 | plan |
| `MetaHalf` check, teardown and the meter's lag | $3 | $3 | this row: $2.1 from 19:57 to the read-back [measured], plus $1 plan |
| Fronts | $0.5 | $1 | plan |
| **Total** | **about $107** | **about $138** | |

| Stop point | Prefix spend |
| --- | --- |
| The 10-minute check aborts | about $27 to $28 |
| The guard fires at the split | about $47 to $57 |
| The row runs to the end | about $107 to $138 |

**The high end is within $2 of the $140 stop.** Ben approved $140 for the rerun (`FRAME.md`, "Operator decision, 2026-12-13, BF-62's full rerun at a $140 stop"),
and the next row needs his approval again. Under that stop, a load at this row's $0.37 a minute ends in the slim, as the earlier plan warned. The guard costs nothing: it
runs in the driver that already watches.

**What is left before the row.** Its build must carry `gone-validate`, so the shard image changes, and a site day ships
it (`AGENTS.md`, Invariants). The plan leaves `MERGE_WAIT`, the hedge and the `named-refs` hold as they are. The guard
catches a repeat within 10 minutes.

## Not in this plan

No seal-batch pricing. `f354-fix1` (`9678d915`) stays held. Lever 2 (render and apply CPU) and 150/s are not needed for
BF-62's 50/s and are not planned here.
