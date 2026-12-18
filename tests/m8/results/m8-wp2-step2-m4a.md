# M8-WP2 hosted step 2: graft-m4a's chain, and A55's replays

**Nine rows close: F161, F158, F162, F128, F327, G26, R28 and F138 on graft-m4a, and A55 in the runner account. R29
waits on the lead, and F178, F143 and A57 stay open.** R29's purge passed with no `/campaign`, but its group named a
leader again when read, so the leaderless case was not shown. Thirty clones met no R2 error, so F178's path was never
exercised. F143 and A57 move to a later agents
row (the lead's ruling), and R57 is dropped from this step: the tarball has no `graft-ops` executor seed, and
`graft-m4a-mcp` is not deployed. F302's cold write took 4.2 s at the client with no repository guess and 2.0 s on a warm isolate.
On a new isolate whose data center held both guesses it took 2.5 s inside the edge, still over the 2.2 s line. The
client timed that write at 14.4 s, most likely a lost first connection and a retry before the edge saw it.

Step 2 of `tests/m8/results/m8-wp2-hosted-plan.md` ran on 2026-12-18 from 17:27 to 18:03Z under the lead's GO, with a
$3 stop. It ran as one self-tearing chain, `tests/m8/wp2/step2.sh chain`, and its row lines are in
`tests/m8/wp2/step2.mjs`. The chain cost **$0.31** on the graft-m4a prefix. A55 ran from 18:03 to 18:14Z in the runner
account, as `graft-agents-lf8-`, with its feed `graft-lf8-feed` in the install account, and cost $0.00 in both. It made no
Terraform or zone call and signed no `Release` entry. Raw output is in `tests/m8/raw/step2/` and
`tests/am3/raw/lf8-m8a55/`.

## What ran

| Step | Result |
| --- | --- |
| Site day from main `d8544897a`, test-faults, INSIGHTS on, the live shard image (`99adde9a…`, M7-WP11's, which has G26's shard) | Sites a, b, c at 17:29 to 17:30Z; crons `[]`; site a's flags equal before and after |
| Edge day from `d8544897a` plus F302's `server-timing` stages below, test-faults, the live `FORMATS_ENABLED` (59) | `67d522f8` at 17:31:56Z; every plain var equal before and after; bed route 200 |
| The rows below | Every line's verdict PASS; no wasm trap in the edge or sites (`traps.log`) |
| Clean | The row's five repositories and one fork deleted; the agents Apps uninstalled from m3org and `agents_enabled` false again |
| Teardown | `teardown.py --sweep --shardkill`: no shard container running |

The edge day carried one change beyond main: a write's `server-timing` names its repository guess (`resolve_guess`: 1
this isolate's entries, 2 the data center's link entry, 0 none) and its token's account guess (`token_guess`, the
same values), which F302's row reads. A git request already named `resolve_guess`. Both edgeboots and the edge's
clippy pass with it, and it lands with this record.

## Rows

| Row | Check | Result |
| --- | --- | --- |
| F161 | A repository create 30 s after the site day | **Closed.** 201 in 20.2 s. The three bootstrap `/claim`s on site a's registry answered in 25, 1 and 0 ms, and the joins at 17:30:50.9 to 51.8Z each answered 200. No claim neared `CLAIM_WAIT` (10 s). The create's 20 s went elsewhere: the first member's `/join` rebuilt its fold tables in the new release's shape, and the shard's first catch-up and warm ran before the README push |
| F158 | Creates cut by `x-graft-kill` after `name` and after `repo_owner`, then `Audit` alone | **Closed.** Both cuts answered the kill's 503. `Audit` finished the `name` cut in 67 s (repo:65675) and the `repo_owner` cut in 86 s (repo:65676). Each GET then answered 200 with `default_branch: main`. The `name` cut had no `RepoOwner` until `Audit` wrote it |
| F162, F128 | The scratch group idle 20, 60 and 300 s, then each voter's `/status` and one no-retry anonymous read | **Closed.** All three reads answered 200, in 5,138, 1,758 and 6,863 ms. After 20 s and 300 s all three voters named no leader in term 2. The reads still answered, through the spread passes (`notLeader` from the followers, then `leader:ok`). The edge logged 0 `tierOff` and 0 `elect` sheds over the whole row (`tieroff503.py`) |
| F327 | A fork's 202 and its GET checked by `validate.py` against `ghes-3.22.json` | **Closed.** Fork 202 in 4.9 s, then GET 200 with `parent.clone_url`. 2 REST replies checked, 0 failed |
| G26 | Push `dev` and tag `v1`, `PATCH default_branch=dev`, then v0 and v2 HEAD reads | **Closed.** v0 `info/refs` and v2 `ls-refs` (symrefs, peel) both name `refs/heads/dev` at `c53e25fd…` |
| R28 | `/learners` up, then to none, then up again on the scratch group | **Closed.** Generation 2 (`repo:65674#2#l0`, `#l1`, config 69), then none (config 73), then generation 3 (`#3#l0`, `#3#l1`, config 77). No re-added learner reuses a dropped learner's object |
| R29 | Delete a scratch repository, `/abort` its leader, 60 s quiet, then an early purge | **Open; the lead to rule.** Purge 200 on the first call: 4 members retired, 19 objects, and the row sent no `/campaign`. The one `/campaign` in site a's logs (17:57:59Z) was R28's learner change on repo:65674, before R29's repository existed. But the group was not leaderless when read. After the quiet minute, site 0 was leader again and site 2 held commit 37 with last 38: R29's original lag, one entry behind. The `/status` reads that showed it also woke the members. So the row shows a purge passing over a lagging follower with no `/campaign`, not over a group with no leader |
| F178 | 30 clones of the scratch repository, then the edge's `cacheRead` and upload-pack `fivexx` lines | **Open.** 30 of 30 clones, p50 906 ms, max 4,591 ms. No `cacheRead` and no `fivexx` line, so no R2 error happened and the path was never exercised. It owes a check that forces an R2 read failure |
| F138 | A task created by m3-member, whom no other row of the repository names | **Closed.** 201, and the create's reply, a GET by m3-admin and the list all name `m3-member`, never `ghost`. The agents Apps were installed only for this line (`kill.mjs install`, then `uninstall`). No agents-account script ran |
| A55 | LF-8's 50 replays (25 at index 9 and 25 at index 10, other bytes) against an unmodified `graft-agents-front` | **Closed.** 50 of 50 refused as `Equivocation` naming their index, with the view at index 10 and its pin unchanged, and the control at index 11 taken (`tests/am3/raw/lf8-m8a55/rows.jsonl`) |

A55 ran only the replay cases (`CASES=^order/replay`), not LF-8's 250 others, which its first run passed and this
build does not change. The first try stopped after 6 rows: the feed's workers.dev route was off (Cloudflare's
default for a new script is now `enabled: false`), so the loop read an HTML 1042 page. `run.mjs` now asks again on a
non-JSON answer. The feed's route was turned on and the replays ran on a new front, `graft-agents-lf8-front2`. Both
fronts, the controller, the feed and their secrets were deleted (`teardown.log`).

## F302: a cold write is 2.0 to 4.2 s at the edge

Three comments on one issue, each after 300 s with no request, from an orb in the LAX data center:

| Write | Isolate | `resolve_guess` | `token_guess` | Edge `total` | Client ms |
| --- | --- | --- | --- | --- | --- |
| 1 | `235813…`, new | 0 (no link entry yet) | 2 (data center) | 3,651 | **4,194** |
| 2 | `235813…`, the same | 1 (its own) | 1 (its own) | 1,772 | **2,014** |
| 3 | `3063cd…`, new | 2 (data center) | 2 (data center) | 2,483 | **14,354** |

- **With no repository guess**, the first write took 4.2 s: `resolve` 1,791 ms and `tier` 1,144 ms on a group with no
  leader, whose spread passes met `notLeader` first. This is F302's case before the fix.
- **With both guesses from the data center** (write 3, a new isolate), the edge took 2,483 ms: `resolve` 1,473 ms,
  `auth` 769 ms running beside it, and `tier` 376 ms. That is 1.2 s faster than write 1, but 0.28 s over the
  2.2 s line. The invocation's own wall was 2,751 ms, and Workers Logs hold one invocation for it. With the orb's
  clock about 1.3 s behind Cloudflare's (from writes 1 and 2), that invocation began about 11.7 s after the client
  first sent the request. The driver's `api()` asks again 1 s after a failed fetch, and undici's connect timeout is
  10 s. So the client most likely lost a first connection that never reached the edge, then sent again: 10 + 1 +
  2.75 s plus the reply is 14.4 s [inference from the walls; the driver did not log the retry]. One attempt at the
  client, as writes 1 and 2 add 0.24 to 0.54 s to the edge's total, would be about 2.8 s.
- **On a warm isolate** (write 2), 2.0 s at the client and 1.8 s at the edge. That is under the line, even though the
  group had been idle 300 s.

No guess missed. Every guess the writes took named the right account and repository. So the flip in DECISIONS
"`colo-resolve`" (a miss on more than one write in ten) did not fire, on three writes. The option-(1) build works as
designed and cuts a new isolate's cold write by about a third (3.7 s to 2.5 s at the edge), but that write is still
over 2.2 s; only a warm isolate's is under it. Three writes are a small sample. A rerun should log each try of a
write and its connect time beside the edge's stages.

## Not run here

- **F143, A57** (the lead's ruling): a later agents row, fh10's `agents2` with a controller roll, about $0.15.
- **R57** (the lead's ruling): dropped from this step. The tarball has no `graft-ops` executor seed, and
  `graft-m4a-mcp` is not deployed, so no `McpRoll` can be signed or run on m4a.
