# M7-WP5: BF-64 on graft-m7ev

BF-64 (`build/BUILD-PLAN.md`, M7-WP5): `LeaveEvaluation` on a Cloudflare `Solo` install under write load, and
separately a vendor-signed `LeaveEvaluation`. It also carries BM-7's "A `Solo` group moves to `Tri` under load with no
failed write". The lead's GO (T-01a17bda, 2026-12-03) set the terms below. The driver is `tests/m7/hosted/bf64.sh`,
with `bf64-seed.mjs` and `bf64-writer.mjs`; its raw logs are under `tests/m7/raw/bf64/`.

## Terms, recorded before the run

- **Install.** A fresh evaluation install, `graft-m7ev`, made with `graftyard init --evaluation`. Its genesis names a
  vendor key and places every system chain `Solo` on site 0 (enam). It is built from origin/main as it stands after
  2026-12-04T00:00Z (`LEAVE_RULES_FROM`), and it starts after that time. No existing install is touched; graft-m4a is
  not involved.
- **Stops.** $10 on the `graft-m7ev` prefix (`tests/fanout/acctcost.py`), counted from $0 at the row's start. If the
  spend reaches $9 before `IntentDone`, the writer and the move stop (graft-ops' cron off) and the row records a
  partial.
- **The counted no-failed-write window** runs from the commit of the customer's `LeaveEvaluation` intent (its entry's
  time in the `Release` group) to the commit of its `IntentDone`. Every write the writer sent in that window must be
  acknowledged, and every acknowledged write, in or out of the window, must read back. A failed write in the window
  fails the row's BM-7 clause.
- **Step 3's restart is not counted.** The site day that binds the new sites to site a (step 3) restarts the `Solo`
  group's only member. A `Solo` site day always restarts its only member, and an evaluation install carries no SLO.
  The writes that fail between the start of `grow` and its end are counted separately and reported. They are not a
  fail.
- **Step 4 runs before step 5.** The vendor-signed `LeaveEvaluation` must answer 422 `WrongSigner`. After it, the view
  must still show the flag set and every system chain `Solo`, with nothing current.
- **Pass.** Every system chain's record and every owner's record end `Tri` on sites 0 to 2 with `moving_from` clear.
  Every group's registry row names sites 0 to 2. No acknowledged write is lost. `Placement::solo` is refused
  afterwards (`placement set <owner> solo`). The vendor-signed `LeaveEvaluation` is refused.
- **Teardown.** In M7-WP1's order (`deploy/install/README.md`, "Teardown"): queue consumers, scripts, container
  applications, buckets (emptied first), queues; then Workflows, store secrets and the image. A read-back finds nothing
  named `graft-m7ev`, and a 15-minute idle meter read on the prefix follows.

## Plan

| Phase | What |
| --- | --- |
| `start`, `keys`, `image` | Pre-checks, keys (customer, release, vendor, executor, drain), the git shard image |
| `init`, `genesis` | `init --evaluation`, `sites add` site a (enam), its site day; genesis with the vendor key, `sign`, the test-faults edge with graft-m4a's 56 formats, `install` (every `Tokens` and `Names` shard created on `Solo`) |
| `ops`, `seed`, `writer start` | The bench, a customer `Keys` naming this row's executor and drain keys; orgs `bf64a`, `bf64b` and user `bf64u` on `Solo`, a repository and issue #1 each; the writer: 1.5 issue comments per second on each of the three repositories and a push to `bf64u/r3` every 10 s |
| `grow` | `sites add` site b (weur) and site c (apac); the site day for all three sites; the edge, bench, Workflows and graft-ops with three sites |
| `vendor` | The same intent signed by the vendor key, posted: want 422 `WrongSigner`, and no change in the view |
| `leave`, `watch` | `graftyard leave-evaluation` with the customer key, posted; the view each minute until `IntentDone` |
| `check` | The writer stopped and every acknowledged write read back; the records, registry rows and configs; `Placement::solo` refused |
| `teardown`, `spend` | As above |

## The driver at $0, before the run

On 2026-12-03, before the GO's start time, the seed and the writer ran against a local bed: three site scripts and the
test-faults edge from main `a7b2675a` in one `wrangler dev`, with every system record `Solo` on site 0. The bed has no
git shard container, so it seeded with `BF64_INIT=0` (no README commit), and every push and clone answered 503. Groups
a genesis creates (`ids`, the repositories' `Names` shards) were made first through `/_bed/identity`.

- The seed made the orgs `bf64a` and `bf64b` and the user `bf64u` on `Solo`, then `bf64a/r1`, `bf64b/r2` and
  `bf64u/r3` through the REST routes, each with issue #1.
- The writer's 30 s at 2 comments per second per repository: 93 comments, all 201. Three clones answered 503 and were
  logged as failed writes, and the comment loops kept going.
- `verify`: 93 acknowledged, 93 found. With a forged acknowledged comment added, `verify` named it lost and exited 1.

## Result

Run on 2026-12-04 from 00:16:57Z (`start.iso`) on m7-solo rebased onto origin/main `147f930f`, with the site, edge,
CLI and image built from `c512b7a9`. The moves, the writes, the vendor row and the refusals pass. Registry rows still
name only site 0 after the move, so that pass clause fails (see "Registry rows keep `sites: [0]`" below). Spend was
$2.49, teardown left nothing, and the idle read was $0.

### Timeline (UTC)

| Time | What |
| --- | --- |
| 00:18:59 | `init --evaluation` (install `01M8Z6MSH53T7ZK1WE8EVENB7E`, `evaluation = true`), site a (enam) deployed |
| 00:23:10 to 00:28:54 | `install`: genesis `e4783ccb…` committed at index 3, every system chain `Solo` on [0]; all 3072 `Tokens` shards; 4 of 64 `Names` ranges did not start (`names:105`: no answer within 240 s), and a rerun created all 1024 |
| after 00:29 | `ops`: the bench, the customer `Keys` (keys-1), the executor, drain and deploy-token store secrets; `seed`: `bf64a/r1` (65536), `bf64b/r2` (196608), `bf64u/r3` (327680), issue #1 each; the writer started |
| 00:34:58 to 00:41:18 | `grow` (step 3, not counted), below |
| before 00:41:52 | `vendor`: 422 `WrongSigner`, the view unchanged (flag set, every chain `Solo`, nothing current) |
| 00:41:52 | the customer's `LeaveEvaluation` (intent `01M8Z804FZRMEF8XZQ6XE2DRWZ`) committed at index 2 |
| 00:50:34 | step 0 (`Release`) |
| 00:55:31 | step 1 (`Ids`) |
| 01:05:31 | step 2 (`Names`, 1024 groups) |
| 01:25:35 | step 3 (`Tokens`, 3072 groups) |
| 01:30:32 | step 4 (owners: 4 owners, 8 groups) |
| 01:30:34 | `IntentDone` at index 8 |

graft-ops' executor runs every 5 minutes, so each step takes at least 5 minutes. 4,098 group instances moved through
the move Workflows, and none errored.

### Step 3, not counted

`sites add` for site b succeeded. The first `sites add` for site c failed twice. First, site c's probe answered a
Cloudflare 1101 HTML page and `wrangler queues create graft-m7ev-prsync-c` failed with code 10013. On the second try,
the join on site 0 answered HTTP 500. The site day for all three sites was retried by hand from 00:39:31 to 00:40:44
and passed. A third `sites add c` then measured every pair: 0–1 74 ms, 0–2 214/160 ms, 1–2 247 ms. The edge, bench,
Workflows and graft-ops were then deployed with three sites. 1,070 writes fell in the window, and none failed: site a's
restarts did not fail a write the writer sent.

### Writes

| | Writes | Acked | Failed |
| --- | --- | --- | --- |
| Whole run | 8061 (7717 comments, 344 pushes) | 8061 | 0 |
| Counted window, 00:41:52 to 01:30:34 | 6635 (6343 comments, 292 pushes) | 6635 | 0 |
| Step 3, 00:34:58 to 00:41:18 | 1070 | 1070 | 0 |

`verify` read back all 8061 acknowledged writes and found none lost (`check.log`).

### Records, configs and refusals

- The view after `IntentDone`: `evaluation` false, nothing current, sites [0, 1, 2], and `Release`, `Ids`, `Names`
  and `Tokens` each `Tri` on [0, 1, 2], generation 2, home 0, `moving_from` null.
- The owner records for 1, 7640001, 7640002 and 7640003 are each `Tri` on [0, 1, 2], generation 2, `moving_from` null.
- Each of the nine seeded chains (`release`, `ids`, `authz:1`, the three owners' `authz`, the three repositories) has a
  normal config with voters `#1#f0` on site 0, `#2#f1` on site 1 and `#3#f2` on site 2, home 0
  (`configs-after.json`).
- `placement set 7640001 solo` was refused: "a Solo placement needs the install's signed evaluation flag".
- A second customer-signed `LeaveEvaluation` answered 422 `Rejected`: "LeaveEvaluation needs the evaluation flag".

### Registry rows keep `sites: [0]`

The registry snapshot after the move holds 12320 rows for 4107 chains. The newest row of 4106 of those chains says
`sites: [0]`, and only one says [0, 1, 2]. For example, `release#2#f1` on site 1 and `release#3#f2` on site 2 both
say [0]. Each row's site, member name and generation are right; only `sites` is stale.

The cause is in the code: `Routes::join` (`workers/site/src/member.rs`) writes its row with `join.record.sites`, and
the `MoveStep::Grow` arm of `/move` passes the chain's old record (`Solo` on [0]) as the join's record, not the target
`to`. `MemberRegistry`'s doc (`crates/types/src/registry.rs`) says a member "rewrites it on each config change", but
nothing does, and the `Swap` arm also joins with the old record. So this gap is older than M7-WP5: a `Tri` move to
other sites leaves the same stale `sites`. `Grow` makes it plain because one site becomes three.

Effect: `RegistryRow::record()` reads a one-site row as `Solo` on that site, so a caller with no record of its own
(`registry_record` for a cold isolate's `Release`, `export_feed`'s swept rows, `fold_audit`'s homed rows) sees the
moved chain as `Solo` on site 0. A lookup still finds the real `Tri` config from the members the row names. This fails
the planned pass clause "every group's registry row names sites 0 to 2". The fix needs a decision: join with the
target's sites in the `Grow` and `Swap` arms, or rewrite each voter's row when its config changes, as the doc says.

### Spend and teardown

- Spend on the `graft-m7ev` prefix: $2.49 at 01:33:38, under the $9 partial line and the $10 stop.
- Teardown, 01:36:23 to 01:38:22 (`teardown.log`), in M7-WP1's order: 3 queue consumers, 7 scripts, 3 container
  applications, 3 buckets (61, 0 and 17 objects emptied first), 3 queues, 3 Workflows, 3 store secrets, and the image
  `graft-m7ev-gitshard:c512b7a9`. Read-back: `scripts [] containers [] buckets [] queues [] workflows [] secrets []
  images 0`.
- Idle meter read, 01:38:22 to 01:53:22: $0 on the prefix (`spend.log`). The account's $0.52 in that window is other
  installs' (graft-m7e, graft-m4a). After teardown, `acctcost.py` cannot name a deleted namespace or container
  application, so a read after teardown prices the prefix at $0 even for the run's own hours: the whole day reads $0 on
  the prefix. The row's spend is the last read before teardown, $2.49; teardown's two minutes add almost nothing.

### Driver fixes after the run

`check` read the step-3 window up to the first `grow end` line, but a retried site day writes a second one. It now
reads to the last one. It also asked the bench for configs with each chain's first `sites` entry as its site. That was
site 0 for every row, given the stale rows above, so every config came back null. It now passes each row's own `site`.
The figures above come from the corrected queries.

## Rerun on graft-m7ev2, after F252

The lead's GO (T-01a17bda, 2026-12-08) reran the row on a fresh evaluation install, `graft-m7ev2`, on the same test
account, with graft-m7ev's terms. It added one clause: `check`'s `rows_not_three`, every registry row on sites 0 to
2 that does not name all three, must be empty. The stops were $10 on the prefix, $9 before `IntentDone`, and a report
at $4. The site, edge, CLI and image were built from main `adf9b8ea`, which has F252 (`decisions/DECISIONS.md`,
"`registry-row-sync`"). The driver was `BF64_INSTALL=graft-m7ev2 bash tests/m7/hosted/bf64.sh <phase>`, with raw
logs under `tests/m7/raw/bf64-graft-m7ev2/`.

BF-64 passes: every clause of its row in `build/BUILD-PLAN.md` (M7-WP5), plus graft-m7ev's registry clause. BM-7's
"no failed write" clause, which this row carries, fails on one push of 16,581 writes in the counted window, a push that never reached the edge (F246). Spend was $3.63, teardown left nothing, and the idle read was $0.

| Time (UTC) | What |
| --- | --- |
| 06:11:43 | row start, $0 on the prefix |
| 06:14:30 | `init --evaluation` (install `01M9A4GDFA09M8A533XR85FZNT`), site a (enam) deployed |
| 06:18:52 to 06:24:02 | `install`: genesis committed at index 3; all 3072 `Tokens` and all 1024 `Names` shards created on the first try |
| 06:25:45 to 06:29:25 | `grow` (step 3, not counted). Site c's first `sites add` hit a Cloudflare HTML error page, as on graft-m7ev; the rerun converged and measured 0–1 96 ms and 0–2 137 ms, with no new version. 918 writes, none failed |
| 06:30:33 | `vendor`: 422 `WrongSigner`, the view unchanged |
| 06:30:43 | the customer's `LeaveEvaluation` (intent `01M9A5HTH6D2J62TNKDH0VWTM1`) committed at index 6 |
| 06:41:03 / 06:46:03 / 06:56:03 | steps 0 (`Release`), 1 (`Ids`), 2 (`Names`) |
| 07:16:02 | step 3 (`Tokens`) |
| 07:51:01 | step 4 (owners: 4 owners, 8 groups) |
| 07:51:03 | `IntentDone` |

| Clause | Result |
| --- | --- |
| Every system chain's and owner's record `Tri` on [0, 1, 2], `moving_from` clear | Pass: `Release`, `Ids`, `Names`, `Tokens` and owners 1, 7640001, 7640002, 7640003 are each `Tri` on [0, 1, 2], generation 2, home 0 |
| Every registry row names sites 0 to 2 (`not_three`, `rows_not_three`) | **Pass:** 12320 rows for 4107 chains, every one `[0, 1, 2]`; both lists empty |
| Configs | The nine seeded chains each have voters `#1#f0`, `#2#f1`, `#3#f2` on sites 0, 1, 2, home 0 |
| No acknowledged write lost | Pass: `verify` read back all 18,251 acknowledged writes (17,738 comments, 513 pushes) |
| No failed write in the counted window (BM-7) | **Fail, 1 of 16,581:** push 178 to `bf64u/r3`, sent 06:55:00, killed by the writer's 120 s git timeout. Its commit is not on main, so it was not acknowledged and nothing was lost. Its request never reached the edge (below) |
| `placement set 7640001 solo` refused | Pass: "a Solo placement needs the install's signed evaluation flag" |
| The vendor-signed `LeaveEvaluation` refused, and a second customer-signed one | Pass: 422 `WrongSigner`; 422 `Rejected` "LeaveEvaluation needs the evaluation flag" |

**The one failed write.** Push 178, sent at 06:55:00.256, hit the writer's 120 s git timeout, and its commit is not on
main. The three comments in flight measured 122.4 s, but that was the writer, not the install: it ran git with
`execFileSync`, which blocks Node's event loop, so a comment whose answer arrived during a push was timed as long as the
push. 476 of 514 pushes ended within 15 ms before some comment did (20 of 514 at a control offset of 5 s), and every
write over 5 s in the run ends with a push except the three at 07:34:34. The writer now awaits git as a child process
(F246).

The edge's own records show the install was idle, not stalled (`tests/m7/raw/bf64-graft-m7ev2/f246-edge.log`). Its
last requests before the gap were the three comments, which answered 201 within about 840 ms and ended by 06:55:01.0.
It then served nothing until 06:57:02, when push 178's fetch-and-reset and push 179 arrived. Workers Analytics agrees:
190 invocations in 06:54, 3 in 06:55, 0 in 06:56 and 193 in 06:57, and no edge request in the window took over 4.4 s.
So push 178's `info/refs` never reached the edge: the two minutes passed between the orb's git and Cloudflare's front
door, before any Graftyard code ran [measured: the edge's logs and analytics; inference: where git waited]. The sites'
request counts fell to a few a second in the same gap, which is what an idle writer leaves.

Under BF-64's rule (`build/BUILD-PLAN.md`, M7-WP5) the push is still a failed write. Its cause sits outside the
product, though, and the writer would have retried it as push 179 at once with no lost data.

**Step 4 took 35 minutes, not 5.** F251 (`73ed4f59`, after graft-m7ev) makes the owners' step scan every `Names`
shard for `Solo` owners twice, before and after the moves: 22 batches of 100 at about 1m45s each. That accounts for
most of the extra time and about $1.1 of the extra spend: $2.50 at 07:22 and $3.58 at `IntentDone`.

**Spend and teardown.** $3.63 on the `graft-m7ev2` prefix at `check` (07:58:51), under the $4 report line, the $9
partial line and the $10 stop. Teardown ran 07:59:37 to 08:02:10 in M7-WP1's order: 3 queue consumers, 7 scripts, 3
container applications, 3 buckets (47, 9 and 28 objects emptied first), 3 queues, 3 Workflows, 3 store secrets, and the
image `graft-m7ev2-gitshard:adf9b8eab`. Read-back: `scripts [] containers [] buckets [] queues [] workflows []
secrets [] images 0`.

The idle read from 08:02:10 to 08:17:10 is $0 on the prefix (`spend.log`). The account's $0.07 in that window belongs
to other installs. As with graft-m7ev, `acctcost.py` prices the prefix at $0 after teardown, so the row's spend is the
last read before teardown: $3.63. That is 1.46 times graft-m7ev's $2.49, which F251's owner scans explain.

## BM-7 move retest on graft-m7ev2

graft-m7ev2 cannot close BM-7's "A `Solo` group moves to `Tri` under load with no failed write". Its writer was blocked
from 06:55:01 to 06:57:02, so the edge took no writer request in the two minutes before step 2 (`Names`) committed,
and the step most likely to stall writes ran without load (the lead's ruling, 2026-12-08). One retest runs the same
move with the writer fixed and every write judged at the edge.

**What changed at $0.**
- The writer: git runs as an awaited child process (F246). Every request a write sends carries `x-bf64-write: <id>`,
  which the edge's Workers Logs keep. Each answer's `cf-ray` is logged. Each git call writes curl's trace
  (`GIT_TRACE_CURL`; git redacts the token). An acknowledged write drops its trace and a failed one keeps it.
- `tests/m7/hosted/edgelog.py`: `fetch` reads the edge's Workers Logs for the window; `judge` joins each write to its
  edge requests by id. It exits 1 if any of these happens:
  - a failed write that reached the edge;
  - the edge goes more than 5 s with no writer request open (`idle`), meaning the move ran without load;
  - an acknowledged write with no edge event, meaning the logs are incomplete.

  A quiet of more than 5 s while requests stay open (`starts`, the install slow to answer) is flagged with those
  requests, not failed. A failed write that never reached the edge is listed, excluded, and shown with its trace's
  last lines. Per step, `judge` prints the writer's requests a minute, the longest gap, and the slowest request.
- `bf64.sh check` runs both and copies any kept trace, scrubbed of IP addresses, into the raw logs.
- The owners' step reads its `Names` shards six at a time (`SOLO_READS` in `workers/workflows/move.mjs`), not one at
  a time. graft-m7ev2's step 4 spent about 32 of its 35 minutes on two serial scans of 1024 shards.

**The judge on graft-m7ev2's own logs.** graft-m7ev2's 17,054 edge events, joined to its writes by order (it had no
ids), give: push 178 never reached the edge; `idle` 122.8 s from 06:55:01, so the judge fails the run, as the lead
ruled; one `starts` flag of 7.5 s at 07:34:36 with three comments open 11.7 to 14.1 s, which the old writer had timed
as 12 to 14 s. Workers Logs stamp an event at its request's end, not its start: the 274 comments over 2.5 s were sent
`wall` ms before their event within 0.4 s (median), so the judge reads each request as open from `t - wall` to `t`.

**The run (2026-12-08, the lead's GO).** A fresh `graft-m7ev2` on the same test account, built from main `af9cf4ae`,
with `BF64_INSTALL=graft-m7ev2 BF64_RAW=bf64-graft-m7ev2-bm7 BF64_STOP=5 BF64_PARTIAL=4.5` and graft-m7ev2's phases,
seed, sites and writer rate. Raw logs are under `tests/m7/raw/bf64-graft-m7ev2-bm7/`, with the judge's whole output
in `edgelog.json`. As in the earlier runs, site c's first `sites add` got a Cloudflare error page, and running it
again converged with no new version. `ops` read the bench before it answered and was run again (`ops-2.log`).

**BM-7's move clause passes.** `edgelog.py judge` passes over the counted window, 10:06:11 (`LeaveEvaluation`, index
2) to 11:05:09 (`IntentDone`, index 8):

| Judged | Result |
| --- | --- |
| Writes in the window | 13,907 (13,553 comments, 354 pushes), all acknowledged |
| Failed writes that reached the edge | 0 |
| Writes that never reached the edge | 0 |
| Acknowledged writes with no edge event | 0, of 14,303 edge events, each carrying its write's id |
| Over 5 s with no writer request open at the edge (`idle`) | none |
| Over 5 s with no new request while some stayed open (`starts`, flagged) | one: 5.25 s from 10:58:28, below |

Each step under load, from the edge's events (requests start to start):

| After | Minutes | Writer requests a minute | Longest gap | Slowest request |
| --- | --- | --- | --- | --- |
| `LeaveEvaluation` (step 0, `Release`, runs) | 13.9 | 221 | 1.4 s | 3.0 s |
| step 0 (step 1, `Ids`) | 4.9 | 208 | 0.9 s | 2.2 s |
| step 1 (step 2, `Names`) | 10.0 | 199 | 1.1 s | 2.0 s |
| step 2 (step 3, `Tokens`) | 20.0 | 273 | 1.0 s | 1.9 s |
| step 3 (step 4, owners) | 9.9 | 268 | 5.3 s | 14.6 s |

The step graft-m7ev2 left without load, step 2 (`Names`), ran at 199 requests a minute with no gap over 1.1 s and no
request over 2.0 s.

**The one flag** is during step 4, about 7 minutes before `IntentDone`, while the owners' records were written. From
10:58:22.6 to 10:58:23.7, one comment on each repository started and took 10.9, 12.7 and 14.6 s, all answered 201. A
push's `receive-pack` started at 10:58:28.3 took 7.2 s. Every other request in the minute took under 3.3 s. Three
owners slowed at once, so this is likely the owners' `MovePlacement` writes on their `Names` shards [inference].
graft-m7ev2's first run showed the same thing at 07:34:36, during its step 4 (11.7 to 14.1 s). No write failed and the
writer kept sending, so it is reported here, not judged.

**BF-64's clauses hold:**
- the view and all four owners' records end `Tri` on [0, 1, 2], generation 2, `moving_from` null;
- all 12,320 registry rows of 4,107 chains name [0, 1, 2] (`rows_not_three` empty);
- the nine seeded chains have voters on sites 0, 1 and 2;
- `verify` read back all 15,921 acknowledged writes;
- the vendor-signed `LeaveEvaluation` answered 422 `WrongSigner`;
- `placement set solo` was refused, and a second `LeaveEvaluation` answered 422 `Rejected`.

Step 3 (`grow`, not counted) had 864 writes and none failed.

**Timing.** Steps committed at 10:20:07, 10:25:06, 10:35:08 and 10:55:09; step 4 and `IntentDone` at 11:05:07 and
11:05:09. Step 4 took 10 minutes, against graft-m7ev2's 35: each scan of 1024 `Names` shards took about 3 minutes
(17 s per 100) instead of about 18.

**Spend: $3.68** on the prefix at `check` (11:14), under the $5 stop and the $4.50 partial line. That is $0.82 more
than the plan's $2.86, which priced step 4 at graft-m7ev2's average rate. Almost all of the difference is in step 4:
the meter rose from $2.59 at 10:58 to $3.44 at 11:04. graft-m7ev2 showed the same jump ($2.73 to $3.19 in three
minutes, 07:35 to 07:38), so it comes from the step's work, not the scan's length [inference].

**Teardown** ran 11:14:33 to 11:16:43 in M7-WP1's order. Read-back: `scripts [] containers [] buckets [] queues []
workflows [] secrets [] images 0`.

The idle read from 11:16:43 to 11:31:43 is $0 on the prefix (`spend.log`). The account's $0.06 in that window belongs
to other installs (graft-m3f, graft-m4a).
