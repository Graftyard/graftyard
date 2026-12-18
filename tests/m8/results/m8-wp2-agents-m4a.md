# M8-WP2 agents row on graft-m4a: F143 and A57

**Neither row closed anything. Both attempts failed on harness faults, not on the product, and cost $0.16 together
against the $0.50 stop.** Attempt 2 did reach F143's real check: three `graftyard-agent[bot]` assignments in a fresh
in-repo repository each created their task in 9.9 to 13.2 s, against 30 s. One of them came 75 s after the bot was
unassigned. But the driver's check that the bot held no issue before that assignment read a filter the edge does not
serve, so the verdict was FAIL and A57 never ran. A third attempt, for the `f143` and `a57` steps only, waits on the
lead's GO.

The row ran on 2026-12-18 under the lead's GO, on graft-m4a and the runner account with a $0.50 stop and no site or
edge day. It ran `tests/am3/hosted/m8ag.sh`, fh10's chain with the lines `f143` and `a57` of `tests/am3/hosted/fork.mjs`.
Both attempts tore down by prefix and read back clean: runner scripts `["graft-runners"]`, no `graft-agents-m4a-`
secret, bucket or container application, both Apps uninstalled from m3org, no shard container running. Raw output is
in `tests/am3/raw/fork-m8ag/attempt{1,2}/` and `tests/am3/raw/kill-m8ag/attempt{1,2}/`.

## Attempt 1: no harness image, $0.03

22:16 to 22:34Z, from main `aa76b2b33`. `kill-row.sh taskbox` built the harness image with `docker build`, and the
orb's `/var/run/docker.sock` (root:docker, the orb user not in the group) refused it. The digest came back empty, and
the controller deploy failed on the empty image (`kill-m8ag/attempt1/controller.log`). The step logged nothing it
checked, so the row ran ten more minutes until `hook`'s signed pings got 502 six times. `graft-agents-front` answers
502 when its `CONTROLLER` binding throws, and here that was because no controller had been deployed. The row tore down
at $0.03.

Fixed on main: `taskbox` exits 2 when no image was built (`9d9798432`), and grants the orb user the socket with
`setfacl` when docker refuses it (`5719ff5e0`).

## Attempt 2: F143's driver check, $0.16 in all

22:49 to 23:12Z, from main `9d9798432`. `state`, `agents2`, `roll`, `pin` and `repo` passed. The signed ping got 202
on its first try. `pin` PASS: controller `8285eb84` at 100%, no view or front pin.

| Assignment | Issue | Task created in |
| --- | --- | --- |
| First in the fresh repository m3org/fork-m8ag | 1 | 13,160 ms |
| 75 s after the bot was unassigned from issue 1, its only issue | 2 | 9,922 ms |
| Ordinary | 3 | 11,007 ms |

Each task was cancelled with a 200. **The verdict was FAIL on the side check "the bot is assigned to no issue".** The
driver read `GET /issues?state=all&assignee=graftyard-agent%5Bbot%5D` 0.4 s after the `DELETE .../issues/1/assignees`
answered 200 (Workers Logs, 23:07:31.876Z and 23:07:32.267Z). It got one issue back. The edge's REST issue list
(`graftyard_api::rest::list_issues`) reads `state`, `labels`, `sort`, `direction` and the page, and ignores
`assignee`, so that list held issue 1 whoever was assigned. So the check could not tell whether the bot stayed
assigned, and it is no evidence that it did. The `DELETE` answered 200, and the `Assign` it commits is acknowledged
only once the quorum holds, so a later read on a member that has applied it sees no bot. No read in the row showed
issue 1's own `assignees` after the unassign [inference: the list's body was not logged]. The missing filter is filed
as F390.

The driver now reads each issue's own `assignees` from the unfiltered list, and fails unless the `DELETE` answered 200
and no issue names the bot.

### Lost logs

`fork-m8ag/attempt2/agents2.log` is empty. At 22:51:5xZ a commit landed from the row's own worktree while the row wrote
into it. `git stash -u` removed the untracked raw logs, among them `agents2.log` and `front.log`, which their running
steps held open. Those steps went on writing to the removed files, and the restore put back only the copies taken at
the stash, both empty. `kill-m8ag/attempt2/front.log` is empty for the same reason. Every other agents2 sub-step's log
survived (`kill-m8ag/attempt2/`: init, register, keys, infra, taskbox, controller, ops, probe-deploy, install, hook,
bundles), and `m8ag.out` records `agents2 exit 0`.

**F143's evidence stands on what survived.** `f143.log`, `f143.jsonl` and the edge's Workers Logs are complete; they
hold the three timings and the unassign's 200. The lost agents2 summary held only sub-step exit codes, and those are
in `m8ag.out` and the sub-step logs. A57 never ran, so nothing of it was lost. From now on, commits go from a separate
worktree while a row runs.

## Next

A third attempt runs `f143` and `a57` alone, after `state` and `agents2`, with the fixed driver. It needs the lead's
GO.
