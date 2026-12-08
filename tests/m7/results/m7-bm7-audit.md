# BM-7 audit against main `ee9e587e` (2026-12-08, read-only, $0)

BM-7 has four of its six clauses met. The two restores, the `Solo`-to-`Tri` move and the carried L0-10 row all passed
hosted. Two items are still open. The self-hosted clause has been met only as far as a smoke install: no Milestone 1 to
6 gate has run on a self-hosted install, and no format was enabled on one. The SSH half of "a developer's ... SSH key
... work" still waits on F309's window, set for today at 18:45Z.

This audit reads BM-7 as written (`build/BUILD-PLAN.md`, M7-WP8) and adds the carried L0-10 row. Each clause gets its
evidence, or what is missing, the cheapest way to meet it, and what that costs. Closing M7 is the operator's call.
M7-WP8 also depends on every M7 package. Their open rows (BF-62, BF-63, BF-87 and BF-83's S/MIME) are not BM-7's, and
this audit does not cover them.

## Verdict by clause

| # | Clause | Verdict | Evidence |
| --- | --- | --- | --- |
| 1a | A self-hosted install with no vendor key | **Partly met** | `tests/m7/results/m7-wp1-smoke.md`, "Steps": Terraform, `init --mode self-hosted`, `genesis` refusing `--vendor-key` and printing "vendor key none (self-hosted)", `install`, `vault init`, `seal`, and every deploy tool refused afterwards. Nothing ran on the install after the seal. `graft-ops` had placeholder keys, its vault ran on the runner account, and it was torn down the same hour |
| 1b | ... passes milestones 1 to 6 gates | **Not met as written** | BM-1 to BM-6 each passed hosted, but on test installs. None was a mode install or sealed (below) |
| 1c | ... and enables a new format | **Not met, and blocked by F247** | No `FormatsEnable` has run on a self-hosted install. On a sealed one, a committed `FormatsEnable` does not reach the edge (below) |
| 2 | A vault restore to a chosen cutoff loses no entry up to the cutoff | **Met** | `tests/m7/results/m7-wp7-restore.md`, "Checks": 1,601 of 1,601 chains byte-equal, cutoff 09:05:00Z. `tests/m7/results/m7-wp7-restore-time.md`, "Checks": 2,132 of 2,132, fully precreated. `tests/m7/results/m7-wp7-l010-m7r2.md`, "Restore": 2,060 of 2,060 |
| 3 | A lifeboat-export restore loses no entry up to the cutoff | **Met** | `tests/m7/results/m7-wp7-lifeboat-restore.md`, "Checks": 2,111 of 2,111 chains byte-equal to the export, with the source torn down before the export |
| 4 | Afterwards a developer's PAT and SSH key, a user-owned repository and an org name work, and a PAT revoked after the cutoff fails | **Met except the SSH clone** | The "Checks" tables of `m7-wp7-restore-time.md` and `m7-wp7-lifeboat-restore.md` show: keep PATs 200, the late PAT 401, `GET /orgs/m7rorg` 200, `m7ra/own` at set A's head, cloned `fsck --strict` clean and taking a push, and `GET /user/keys` listing `keep` and not `late`. No clone over SSH with the kept key has been judged (F309) |
| 5 | A `Solo` group moves to `Tri` under load with no failed write | **Met** | `tests/m7/results/m7-wp5-bf64.md`, "BM-7 move retest on graft-m7ev2": `edgelog.py judge` passes, 13,907 of 13,907 writes acknowledged with 0 failed, and no stretch over 5 s without a writer request at the edge |
| L0-10 | 10,000 agent commits resolve before and after the vault restore | **Met** | `tests/m7/results/m7-wp7-l010-m7r2.md`, "Resolve": 10,528 of 10,528 before and after, each sha giving the same answer |

"Into new accounts" in clauses 2 and 3 rests on the lead's ruling that a new install is a new `InstallId` with a fresh
`Release` group (`tests/m7/results/m7-wp7-lifeboat-restore-plan.md`, "Destination"). In every restore pair, source and
destination shared the install account, and FRAME's 2026-12-04 decision allows no more test accounts. If the operator
reads "accounts" literally, a small destination in the runner account or the vault account would test it. That would
be F309's pair without a precreate, about $1 to $2. Whether either account can run the git shard containers is
[unverified].

## 1b. The Milestone 1 to 6 gates ran on test installs

| Gate | Where it passed | How that install differs from a self-hosted one |
| --- | --- | --- |
| BM-1 | graft-m1, test-faults builds (`tests/m1/results/m1-wp8.md`, "BM-1 results", and "The 24-hour half, 2026-11-04: lin24b passes") | It had no `Release` group or genesis |
| BM-2 | graft-m1 (`tests/m2/results/m2-wp6.md`, "`bm2-home`, 2026-11-06") | The same |
| BM-3 | graft-m1 (`tests/m3/results/m3-close.md`, "BM-3"). The learner half counted B0-18 as a judgement | The same |
| BM-4 | graft-m4a and the runner account (`tests/m4/results/m4-wp4.md`, "BM-4 hosted") | Not a mode install, deployed by hand |
| BM-5 | graft-m4a (`tests/m5/results/m5-wp6.md`, the three "BM-5's ..., hosted" sections) | `Keys.vendor` was null at generation 2. A throwaway vendor key was added for the row and then removed |
| BM-6 | graft-m6a (`tests/m6/results/m6-wp1.md`, "BM-6 journey 5 span on graft-m6a") | Its genesis `Keys.vendor` was null (`tests/m6/raw/m6a/bm6-span/keys.json`). Two release rolls through `graft-ops`, then `FormatsEnable 17.5` at index 1314 |

So "no vendor key" has already been exercised: BM-6 ran its whole span on an install whose genesis named none. What no
gate row has exercised is the self-hosted install itself: Terraform owning the zone, buckets, queues and rate rules,
`[mode] self-hosted` with its three accounts, and the seal, after which only `graft-ops` creates versions. The seal is
also where F247 sits.

There are two ways to meet 1b. Choosing between them is the operator's call.

- **(A) Judge the existing passes, then run one self-hosted row for what differs.** This follows BM-3's learner half,
  which counted B0-18. BM-1 to BM-6 stand as passed. One row on the install, vault and runner accounts then takes a
  self-hosted install from Terraform through the seal, with the dedicated vault account (`FRAME.md`, 2026-12-04). It
  runs one release roll that `graft-ops` executes on every site and the edge, then `FormatsEnable` of a format the
  release reads, then a request that sends that format. It ends with short versions of the gate journeys: a stock git
  clone and push, `gh pr` journey 2, one journey 4 revocation, and one Actions job on the runner account. **Estimate
  $3 to $5, with an $8 stop** [inference]: the smoke cost $1.21, a whole precreate about $1.7 (F306), graft-m6a's two
  rolls $0.07, and one BM-4-sized job $0.14 to $0.34 (the M4-WP4 plan). It needs F247's fix first.
- **(B) Rerun BM-1 to BM-6 on a self-hosted install.** That means a 24-hour linearizability run, a day-long journey 5
  drill (BM-6 alone was $11.99), and the BM-4 and BM-5 rows. On a sealed install, every fault injection would have to
  ship as a signed test-faults release through `graft-ops`, because the deploy tools refuse the install. **At least $25
  and three or more days, across several rows over the $10 row stop** [guess].

## 1c and F247: a sealed install cannot send a newly enabled format

The edge sends a format only when its `FORMATS_ENABLED` variable lists it (`workers/edge/src/lib.rs`, `Config::read`).
No code reads the `Release` view's `enabled` set for this. That set is read only by `graft-ops`' swap-back check
(`crates/release/src/ops.rs`) and the group's status read (`workers/site/src/release.rs`). After `graftyard seal`, every
version `graft-ops` uploads carries the deployed version's variables (`ops::upload_metadata`, R57's fix). So a sealed
install's edge keeps the list Wrangler gave it before the seal. A `FormatsEnable` then commits in the group, and the edge
still never sends the format [inference from the code; not run]. Test installs never hit this, because each edge day set
the variable by hand (F124), and graft-m6a's edge day added 17.5 before its `FormatsEnable`.

The cheapest fix is at $0: the edge takes its enabled set from its `Release` view, with a native test and both edgeboot
runs. Before the view loads, the edge either falls back to the variable or sends only base formats. That choice is the
lead's. Recorded as `decisions/OPEN-QUESTIONS.md`, F247.

## 4. The SSH clone

The SSH clone is F309's line. The operator set the seventh window for today, 2026-12-08, at 18:45Z (`FRAME.md`, "F309's
seventh window"). The sixth start's w1 cloned a vault-restored destination through `ssh.graftyard.dev` with the kept
key, but w2 and w3 never ran. The lead counts w1 as supporting evidence only
(`tests/m7/results/f309-window-plan.md`, "The sixth start: a window, stopped at w1"). The window's pair costs about
$0.5 to $0.9 under a $3 stop.

The window covers the vault restore only. The lifeboat-export restore runs the same `restore apply` on a directory, and
both checks read the same `Tokens` row: the `late` key is off `GET /user/keys` on both
(`m7-wp7-lifeboat-restore.md`, "Checks"). If the operator wants the SSH clone on that restore too, it needs its own
lifeboat pair, about $4.1 (graft-m7b's row), and a second graft-m3f window, which is the operator's call.

## What would close BM-7

1. F309's window today at 18:45Z, for the SSH clone (about $0.5 to $0.9).
2. F247's fix at $0, with edgeboot.
3. The operator picks (A) or (B) for 1b, then that row runs on the lead's GO: about $3 to $5 for (A).
4. Optional, if the operator reads clause 4 literally for both restores or "new accounts" as separate Cloudflare
   accounts: a lifeboat SSH pair (about $4.1 plus a window), and a destination in another account (about $1 to $2).
