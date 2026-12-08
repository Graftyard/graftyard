# BF-89, `RestoredTo` and `ResetTo` hosted: the plan

Status: **a plan at $0; GO given (below), nothing spent yet.** Both repairs are built natively on branch `m7-wp17`
(`decisions/DECISIONS.md`, "`restored-to`" and "`reset-to`"). This row runs them on a real install, through the real
path: customer-signed `Release` entries made by `graftyard admin repo-restore` and `graftyard admin repo-reset`, then
`graft-ops` turning each into the repository leader's `/repair` or `/repo_reset`, with no test-faults stand-in for
either repair.

## The gate

`build/BUILD-PLAN.md`, BF-89:

1. **Restore.** On a repository with GC windows shortened through the test-faults GC hook, a branch deleted and
   another force-pushed after t. `repo-restore --refs` both `--to t`: the `RestoredTo` commits within 2 minutes of the
   `RepoRestore` entry, both refs read their targets at t on every voter, every object they reach is fetchable by
   `git clone`, the push webhooks fire once per moved ref, and a second `graft-ops` run answers `Done` without a second
   entry.
2. **Reset.** On the same repository, issues and comments opened before and after t2, a push after t2. `repo-reset
   --to t2`: the `Prepare` commits, all three voters report `ready` with equal digests, and the `To` commits. Then on
   every voter both tiers' content digests equal a refold at t2 (the deep fold audit's refold), the next issue number
   continues past the undone ones, search no longer finds the undone issue, and refs read their values at t2.
3. **A voter that did not prepare.** One voter is replaced through the member's test-install `/replace` (BF-11's
   stand-in for `ReplaceMember`) after the `Prepare` and before the `To`, so it holds no prepared tables: the `To` commits on the other two, the replaced
   voter refuses it with "not prepared for this reset" with no page, prepares on its own alarm, and applies it.
4. **Room.** A second reset with the test-faults `splitAt` knob set just above one voter's SQLite: that voter answers
   `refused: Room`, `graft-ops` pages once, and no voter drops a tier.

## Where

The lead's ruling (2026-12-08): one row with BF-63, on **graft-m7q** (idle), not graft-m7cal, which is WP4's. A fresh
install from `tests/m7/wp4/run7.sh`'s chain (`prep build push init sites appsinit siteday genesis install apps tools
mint ops seed`) under the `graft-m7q` prefix, as the BF-63 plan's steps (`tests/m7/results/m7-wp4-bf63-hosted-plan.md`)
run first and BF-89's after. The site day sets `GRAFTYARD_GC=1`, `GRAFTYARD_ROLLUP=1` and `GRAFTYARD_SPLIT_KEEP=1`;
`formats.txt` holds 32.64 to 32.66 beside WP4's list, with a `FormatsEnable` for each in `Release`. Before every reset
the driver checks that GC's `Start` is at or below `to`. If the site day touches the zone, check WP3's `tf.hold` first.
It starts once the leaderless-after-`To` finding is fixed and `m7-wp17` is merged; the same steps pass first in
`tests/f276bed` at $0 (`tests/f276bed/BF63.md`) with no campaign workaround.

## Cost and stop

| Part | Estimate | Basis |
| --- | --- | --- |
| Install, `prep` through `seed`, small seed | $1.0 to $1.5 | BF-62's fresh installs, $1.50 to $1.75 seeded to 422 MB (`m7-wp4-bf62.md`) [measured] |
| The four parts, about 60 minutes, three standard-4 shards up | $0.5 to $1.5 | BF-63 plan's same estimate for two splits and two resets [inference] |
| Load: a few hundred commands | under $0.10 | $0.10 per 1,000 commands, row (8) [measured] |
| **Row alone** | **about $2 to $3** | [inference]; shared with BF-63 it adds about $0.5 to $1 |

**Stop: $6** for the combined BF-63 and BF-89 row on the `graft-m7q` prefix (`STOP=6`), with `down` on any non-zero
exit, a step past its limit, or 4 hours of wall clock.

## Status

GO (the lead, 2026-12-08), combined with BF-63 on graft-m7q at a $6 stop, once the leaderless-after-`To` finding is
fixed and the branch is merged.
