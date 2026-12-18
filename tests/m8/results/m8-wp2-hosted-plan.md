# M8-WP2: one combined hosted plan for the rows that owe one hosted check

**GO given (the lead, 2026-12-18): steps 1 to 4 in order, under `costrow.sh`, steps 2 to 4 each from main at its start; no Terraform or zone ruleset change while graft-m7h's sealed row holds them. Step 1 ran: `tests/m8/results/m8-wp2-step1-reads.md`. Step 3 ran: `tests/m8/results/m8-wp2-step3-m3f.md` (F171, F172, F173, F341 and F377 closed; F318 moved to an m2b vault day; $0.58). Step 2 ran: `tests/m8/results/m8-wp2-step2-m4a.md` (F161, F158, F162, F128, F327, G26, R28, F138 and A55 closed; R29 waits on the lead; F178 met no R2 error; F143 and A57 moved to a later agents row; R57 dropped; $0.31). Step 4 ran: `tests/m8/results/m8-wp2-step4-forks.md` (F332 closed; F324's pending read fails before the finisher's `Names` row, $0.06).** The plan as proposed: four steps, about $3.20 in all, stops summing to $6.50.** Twenty-three rows whose fix is on main owe
one hosted check each. Grouped by install, they need:
- one self-tearing chain on graft-m4a (13 rows, about $1.50, stop $3);
- one site day on graft-m3f (4 rows, about $1.00, stop $2);
- $0 reads of logs and analytics already collected (4 rows, $0, done first);
- a format day on graft-m2b for the fork rows (2 rows, about $0.70, stop $1.50).

Nothing here needs load at BF-62's scale, GC on, or a restore pair. Not run: plan only.

M8-WP2's Build lists "the roughly 25 open rows whose fix is built and owes one hosted check". M8-WP1 assigned each of
them to M8-WP2 with its one owed check (`decisions/OPEN-QUESTIONS.md`, State column). Every fix below is on main; the
evidence is each row's own text and `git merge-base --is-ancestor` on its merge. Run one at a time, at most $40 per
install per UTC day, $10 a row, each under `tests/fanout/costrow.sh` with the chain's `row_cap` (`FRAME.md`, the
standing caps).

## Step 1: $0 reads first, because their data expires

Workers Logs keep about 7 days and Cloudflare's analytics about 31 [inference from earlier rows' reads], so these go
before anything is deployed.

| Row | Read | Passes when |
| --- | --- | --- |
| R55 | graft-m6a's `durableObjectsPeriodicGroups` for an hour of its idle since 2026-12-01, with its half-made chains in place | `Member` active time under 1% of 2026-12-01 11Z's |
| F134 | graft-m2b's idle hours after its last site day, same dataset | No idle `suspect` extends a lease or refolds: active time flat |
| F341 | A day of graft-m3f's export feed rounds (`tests/m5/vaulthosted/r2.py` listing of `graft-m3f-export`), live since its 2026-12-11 site day | No object repeated on a day with rounds over 10 s |
| F178 | Workers Logs on the m2b, m3f and m4a edges for a `cacheRead` line | Any `cacheRead` failure answered 200 from the shard or 503 with `Retry-After`, never 500. With none in the window, F178 rides step 2's clone loop instead |

Cost $0: reads only. R55 depends on graft-m6a still existing; if it is gone, R55 moves to step 2 with an idle hour on m4a.

## Step 2: graft-m4a, one self-tearing chain (about $1.50, stop $3)

Shape: `tests/m7/wp14/saml-m4a.sh`'s chain of state, site, edge, checks, edge-back, cost and teardown, from main at the
GO. The site and edge days run from that main with test-faults and every live flag kept. They add no format, so there
is no edge-back of formats.

| Order | Row | Check |
| --- | --- | --- |
| 1 | F161 | Within 2 minutes of the site day, a repository create: the registry `/claim` answers inside `CLAIM_WAIT` and the create is 201 |
| 2 | F158 | The same create cut after its name (test-faults `/fault` on the create's commit), then `Audit` finishes it: a later `GET` shows `created: true` |
| 3 | F162, F128 | A three-member group idle 20, 60 and 300 s, each member's `/status` read, then one no-retry read of a repository idle 5 minutes: 200, no `elect` or `tierOff` line (`tests/fanout/tieroff503.py`) |
| 4 | F327 | Fork a repository, then validate its 202 and `GET` against `ghes-3.22.json` (`crates/api/gh/validate.py`) |
| 5 | G26 | Push `main` and `dev`, `PATCH default_branch=dev`, then a v0 `info/refs` and a v2 `ls-refs --peel` naming `dev` as HEAD |
| 6 | R28 | Drop one group's learners to none and re-add one (`tests/m4/wp4/b031.sh`): the new learner is at a new generation |
| 7 | R29 | Leave a scratch repository's group leaderless and quiet, then delete and purge it: passes with no `/campaign` |
| 8 | F178 | If step 1 found no `cacheRead` failure: a 30-clone loop (`tests/m6/hosted/f165-pushes.sh`), and any R2 error is a 200 or 503 |
| 9 | F138 | A task created for a requester no other row names: its response names the requester's login |
| 10 | F143, A57 | Agents sub-step (controller in the runner account, as fh10): assign the bot right after unassigning it from every issue, task within 30 s; then a timed `release/errors` read from the agents account |
| 11 | A55 | An LF-8 replay of a conflicting entry at a held index: `Equivocation { index }` for each, and the view does not move |
| 12 | R57 | Last, alone: a stray `versions upload` of `graft-mcp`, then an `McpRoll`; the new version's vars are N's, not the upload's. It goes last because a stray upload trips `live_guard` on later day scripts (F297) until the next deploy |

Cost: m4a site and edge rows ran $0.02 to $0.25 each (SAML $0.05, F160 r3 $0.25, fh10's agents row $0.14, McpRoll
$0.03 to $0.04, BF-66 $0.03; `tests/m7/results/m7-wp14-saml-row.md`, `tests/am3/results/f160-row.md`,
`tests/am2/results/am2-wp4.md`). Twelve checks in one chain with one site day and one edge day: about $1.50, stop $3.
R29's purge deletes only its scratch repository.

## Step 3: graft-m3f, one site day (about $1.00, stop $2)

| Row | Check |
| --- | --- |
| F171 | One feed sweep's member wakes and member CPU per site: one member per idle chain |
| F172 | A run of small pushes to one group (`tests/m6/hosted/b024a.mjs`'s pusher, 1 h): the leader's archive-alarm CPU stays flat as its stored log grows |
| F173 | Idle DO rows read before and after the site day (flat), then a leader reset under follower reads: none shed |
| F318 | Its site half has passed; this day's `FrontRoll` carries `--pages`, and the vault, `graft-runners` and `graft-ops` carry the status token. Moves to an m2b vault day if m3f's front cannot roll |

Every day keeps `--ssh`, because m3f serves `ssh.graftyard.dev`. m3f's release keys are lost (`install-m3f.md`), so no
signed `Release` entry runs there. F173's reset needs a test-faults site build; if m3f's sites are product builds,
F173 moves to step 2. Cost: m3f's site day was $0.09 and its 3 h load rows $0.77 and $1.75; one hour of pushes plus the
day is about $1.00.

## Step 4: graft-m2b, the fork format day (about $0.70, stop $1.50)

F324 and F332 need Authz 0x12.25 and repository 32.62 enabled, which neither m2b nor m4a has.
`tests/m7/results/f332-fork-shard-plan.md` holds the steps:
- a site day with the readers;
- an edge day adding 0x12.25 and 32.62;
- a fork, then a read within a second of its create, leaving only `git#S#net:<root>` running (F332);
- a `PATCH` in the pending window, refused, and the first `GET` reading `fork: true` with its parent (F324);
- an edge-back.

Entries written under 32.62 stay. Cost: m2b's residency and f229 rows ran $0.07 to $0.53.

## Rows left out, and why

Load-bound and out of this budget:
- F353: its check needs BF-62-scale load, which the operator ruled out. A $0 read of m7full rows' samples could stand
  in, but `cal-samples.json.gz` is not in the repo.
- F315, F316 and F354: a leader move under BF-62 load.
- G39 and G40: B0-33 rows ($2.54 to $3.08 each). They are Backlog now.

Not single checks:
- F112: owes a lead ruling on cw3's tail, not a run.
- F230 and F232: wait on BF-87's 35-day read (2027-01-12, not this thread's).
- F288's `EDGE` half: needs a `graft-ops` site roll on an SSH-front install. m3f is the only one, and its keys are lost.

Named in the Build but already closed on records: F239, F267, F326 and F342.

## Decision for the lead

A GO for steps 1 to 4 in order: about $3.20, stops $6.50, from main at the GO. Step 1 can start at once at $0. Name a
different install for step 3 if graft-m3f should stay untouched.
