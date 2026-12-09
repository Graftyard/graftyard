# BF-63's hosted row on graft-m7cal: the plan

Status: **a plan at $0. It cannot run yet: no hosted path commits a reset.** `ResetTo` is still a type in
`design/SHARED.md`. A committed `RepoReset` names one in `crates/release` (`ReleaseEntry::RepoReset`, which the
`Release` group checks only for a reason), but nothing turns it into a command on the repository's chain. `graft-ops`
has no `RepoReset` step (`crates/release/src/ops.rs`), `graftyard admin repo-reset` does not exist (`cli/src`), and
no repository fold applies a `ResetTo` (`crates/git/src` holds neither `ResetTo` nor `RestoredTo`) [measured: a code
search of main `be26f403`]. F269 and the lead's ruling of 2026-12-03 give `ResetTo`, `RestoredTo` and the load path to
the repair package. What main holds for BF-63 is the fold half and the command half (`child-reseed`, 32.64). Both are
native, and both model the reset as `ResetTo` states it (`crates/git/tests/split.rs`).

So the row below runs once the repair package has landed `ResetTo` and its CLI. The decision it needs is under
"Decisions for the lead".

## The gate

`build/BUILD-PLAN.md`, M7-WP4: "`RepoReset` to a t before the split and to a t after it, on a split repository: both
tiers equal a refold at t." The lead's four parts:

1. A split under light load.
2. A reset below the split, then a second split that reseeds the child and completes.
3. A reset above the seed.
4. Both tiers read back against a refold at t.

## Where: graft-m7cal, fresh

WP4's thread (T-01a23a72) is done with graft-m7cal. Row (8) tore down at 13:27:47Z with an empty read-back, its
schedule is cleared, and its services are stopped. Its state moved to `~/.graft-m7cal-try9`, so
`~/.graft-m7cal` and `~/.cache/m7cal` start empty. That thread's Workers Logs pulls filter on one past window and
one Durable Object id, so they don't see a new install. The row runs `tests/m7/wp4/run7.sh`'s own chain from a fresh
`prep`:

`prep build push init sites appsinit siteday genesis install apps tools mint ops seed seedrows`, then this row's
steps, then `down`. That chain holds both days:

- **The site day** is the chain's `siteday`, a test-faults site build from the row's main, with
  `GRAFTYARD_SPLIT_KEEP=1` as BF-62's rows set it, and `GRAFTYARD_GC=1` and `GRAFTYARD_ROLLUP=1`: a reset reads each
  ref's value at `to` from `ref_log`, which starts at GC's `Start`, so without them the leader refuses `NoLog`, which
  pages (`tests/f276bed/BF63.md`). The sites must read 32.64 and the reset's format (32.66) before the edge sends
  either.
- **The edge day** is the chain's `genesis` and `ops` deploys, with `FORMATS_ENABLED` from
  `~/.graft-m7cal/formats.txt`. That is `tests/m7/wp4/formats.txt` (71 formats, 32.54 among them) plus **32.64** and
  the reset's repository format.

`SHARD_INSTANCE=standard-4`, as rows (7) and (8) used.

## Steps after `seedrows`

`seedrows` seeds `m7w/bf62` to a small size, not BF-62's 400 MB: 60 MB is enough, because `splitAt` is a test-faults
knob (`/bench_seed {"splitAt": n}`, `workers/site/src/split.rs`). A new `tests/m7/wp4/bf63.mjs` takes `row.mjs`'s
helpers (`lib.mjs`: `voter`, `leaderOf`, `api`) and writes one line each to `<row>/bf63.jsonl`:

| Step | What | Pass |
| --- | --- | --- |
| `t0` | Wait until GC's `Start` has committed on the chain. Comments and an issue opened, then record `t_below` (an entry's `at`). Then more comments and an issue that the reset below must undo | `Start`'s index is at or below `t_below`'s entry |
| `split1` | `splitAt` = dbBytes − 1 MB on every member, then light load: 5 commands/s of comments and issue opens until `Idle` | `MetaSplit`, `MetaSeed`, `MetaDropped` and `MetaSlim` commit; no metadata write answers 503; the child `repo-meta:<id>` answers `seeded: true, loaded: true` |
| `t1` | A few writes after the slim, then record `t_above` (above the seed) | saved |
| `reset-below` | The driver first checks that GC's `Start` is at or below `to` and stops if not; then `graftyard admin repo-reset m7w/bf62 --to t_below`, signed with the row's customer key, and `graft-ops` runs | the `RepoReset` commits in `Release`, the `Prepare` and then the `To` commit on the chain, and every voter's `/reset_prep` answers `ready` with the same two content digests |
| `check-below` | Every voter's prepared content digests (`/reset_prep`), and the fold audit's refold (`/bench_seed {"audit"}`, which starts from the snapshot written after the `To`: no refold replays a `To`) | the three voters' content digests are equal (the content at `to`); the audit's refold matches every voter with no alarm; no split rows (`SplitState` default); the undone comment reads 404 and the kept one reads its old text. A voter's `fold_digest` is not compared with one saved at `t_below`: after a `To` it covers the kept bookkeeping, `applied` and the term (`decisions/DECISIONS.md`, "`reset-to`") |
| `split2` | Writes past `t_below`, then `splitAt` again under the same light load until `Idle` | the parent waits on the child (`SplitStep::Child`) and never records `MetaDropped` against the old seed; the child records a **32.64 `MetaSeed`**, drops its old tier and restores the new seed; the split reaches `Idle`; 100 sampled rows filled from the child equal the parent's text after the reset (none of the undone timeline) |
| `reset-above` | A new `t_above2` after `split2`'s `MetaSeed`, writes, then `repo-reset --to t_above2`, with the same `Start` check | the `To` commits, every voter ready with equal digests |
| `check-above` | As `check-below` | equal content digests and the audit's refold matching every voter, as `check-below`; the parent's seed is the child's; no third seed; the child keeps its tier |
| `logs` | Each chain's whole log verified entry by entry on a fresh member by `graftyard_raft::verify`, through the `ChainLog` read the fold audit uses | every entry of the parent and the child verifies in its own format |

The light load is `run7.sh cal`'s client (`load/drive.mjs`) with `CAL_STEPS=5:<seconds>` (rate:seconds), under 2% of BF-62's 300 commands/s. The row
measures correctness, not throughput.

## Cost and stop

| Part | Estimate | Basis |
| --- | --- | --- |
| Install, `prep` through `seedrows`, at about 60 MB | $1.0 to $1.5 | BF-62's fresh installs cost $1.50 to $1.75 seeded to about 422 MB, torn down (`m7-wp4-bf62.md`); rows (7) and (8) on graft-m7cal cost $2.16 before any load [measured, `spend0`] |
| Two splits, two resets, the checks: about 60 to 90 minutes with three standard-4 shards up | $0.5 to $1.5 | row (8)'s run, less its $2.64 load: containers $0.55 and DO rows, duration and requests about $5.4 for 1 h 51 min under load; this row has almost none |
| Load at 5 commands/s for about 30 minutes (9,000 commands) | under $1 | $0.10 per 1,000 commands in row (8) [measured] |
| **Row** | **about $2 to $4** | [inference] |

**Stop: $6** on the `graft-m7cal` prefix (`STOP=6`, as row (8) used), with `down` on any non-zero exit, a step past its
limit, or 4 hours of wall clock (`ROW_MAX=14400`).

**The daily cap on graft-m7cal.** WP4's thread reports $9.63 spent there today before teardown: $4.11 for row (7) and
$5.52 for row (8). `acctcost.py` by prefix from 00:00Z now reads only $0.76, because a torn-down install's spend drops
out of that read. So count today by hand: about $30 is left of the $40 cap, enough for this row today. A row tomorrow
starts the day at $0.

## What a hosted run adds over the native tests

This is the Cloudflare-side half that the native tests cannot reach. A child member drops a live tier one table per
batch and restores a new seed from R2 inside a real Durable Object's alarm. The parent waits on that child for as long
as it takes. Every member reads 32.64 entries in production code. And a real `ResetTo` loads a snapshot and replays
inside the member's batch limits. The fold equality is the same check the native tests run at every t.

## Decisions for the lead

1. **`ResetTo` first.** The row needs:
   - the repair package's `ResetTo` (the fold's apply and the member's load path);
   - `graft-ops` turning a committed `RepoReset` into it;
   - `graftyard admin repo-reset`;
   - a repository format for it, which is the lead's to assign.

   Who builds it, and when? The cheaper stand-in, a test-faults `/bench_seed {"resetTo": t}` that records a `ResetTo`
   on the chain, still needs the fold's apply and the load path, which is most of `ResetTo`. It would also leave out
   the `Release`-signed path that SHARED states. I recommend against it.
2. **The local bed before the hosted row**, as `m7-wp4-bf63.md` planned: once `ResetTo` exists, the same steps in
   `tests/f276bed`'s three-site workerd bed at $0. That leaves the hosted row only for the drop-and-restore under real
   R2 and alarms.
3. **GO** for the hosted row at the estimate and stop above, on a fresh graft-m7cal, once 1 and 2 pass.

## Run with BF-89 on graft-m7q

The lead's ruling (2026-12-08) runs this row with BF-89's on graft-m7q, not graft-m7cal, through one driver:
`tests/m7/wp17/bf89.mjs` and its chain `tests/m7/wp17/run.sh` (`tests/m7/results/m7-wp17-bf89-hosted-plan.md`, "The
driver and its chain"). The steps above are its `t0`, `split1`, `reset-below`, `check-below`, `split2`, `reset-above`,
`check-above` and `logs`, with these changes:

- The light load is the driver's own, one comment a second with every fifth an issue open, not `load/drive.mjs`.
- `split2` must reach `Idle` with the child reseeded: every child voter holds split2's seed, not split1's, and the
  child's log holds two `MetaSeed` entries.
- `logs` is the deep fold audit and the voters' committed `/log` digests, not `graftyard_raft::verify` (the lead's
  ruling: no native verify-replay tool).
