# BF-63: a reset on a split repository

The command half passes natively at $0, on branch `m7-bf63` over main `e8b3cdaf`. After a reset below `MetaSplit`,
the next split reseeds the child it has and completes (`decisions/DECISIONS.md`, "`child-reseed`"). The hosted half
cannot run until the repair package builds `ResetTo`, and it should then run on a local bed, not a hosted install.

The gate row (`design/DESIGN.md`, validation row 7; `build/BUILD-PLAN.md`, M7-WP4) is "`RepoReset` to a t before the
split and to a t after it, on a split repository: both tiers equal a refold at t". This page gives the native
evidence for each half, what stays open, and the plan for the rest.

## A reset below the split stalled the next split, and could drop against stale rows

On main a reset to a t below `MetaSplit` leaves the parent with no split rows while `repo-meta:<id>` still holds the
earlier seed (F269). Two failures follow:

- The child refuses the next split's `MetaSeed` ("a seed comes once, after the split"), its `/split` route answers
  `seeded: false`, and the parent loops on `SplitStep::Child`.
- A child already restored answers `seeded: true, loaded: true` for the earlier seed. A parent that reads that view
  records `MetaDropped` and slims rows whose text the child holds for another timeline. In the test the reset gives
  the undone comment's id out again, and the stale child holds "written after t" under it.

The new test `bf63_a_split_after_a_reset_below_the_split_reseeds_the_child_and_completes` fails on main at the second
point (`assertion left == right failed: no drop against the old seed`), with only the names the test uses added.

## The fix: the parent waits, the child reseeds

- `ChildView` carries the child's seed index. `plan` drops only against a child seeded at the parent's own seed.
- A child, and only a child, records a later `MetaSeed` in 32.64 (`REPO_FORMAT_RESEED`). A 32.20 seed still comes
  once, so committed history replays unchanged and no activation point is needed.
- Each child member treats its tier as loaded only at the seed its log names. It drops the earlier tier one table a
  batch and restores the new seed.
- Members keep cached child rows by seed, so nothing fills from the earlier child's rows.

## Native evidence

| Check | Result |
|---|---|
| Below the split: both tiers after the reset equal a refold at t, with no split rows | pass |
| Below the split: the child refuses the reseed in 32.20 and an earlier or equal seed, and takes the later one once in 32.64 | pass |
| Below the split: every log (parent before and after, child) verifies entry by entry on a fresh member, in its own format | pass |
| Below the split: the second split drops, slims and goes idle, and reads fill the reset's text | pass |
| Above the split: from `MetaSeed` on, the parent's seed is the child's and the plan never seeds again | pass |
| A refold at every t across a split equals both tiers at t (the fold half, unchanged) | pass |
| Site: a reseeded child is unloaded, names its seed, and serves no row of the earlier seed; cached rows of another seed fill nothing | pass |
| `fold_corpus.golden` 32.64 rows, every earlier row unchanged | pass |
| `tests/m0carried/plant470.py` | 6 of 6 caught |

## The hosted half waits on `ResetTo`, then runs on a local bed

The hosted row needs `graftyard admin repo-reset`, which is not built in Rust (F269's owner is the repair package).
Until it is, a hosted run can only exercise the split, and B0-30 and BF-62 already did that.

Once `ResetTo` lands, a hosted run would add only Cloudflare-side behavior: the child's restore job dropping a
multi-GB tier and fetching the new seed from R2. The installing parent's drop (`An installing parent member drops its
own metadata tier`) and the child's first restore (B0-30) already measured both on the same code paths. The rest of
the row is fold equality, which the native tests check at every t.

The plan, once `ResetTo` is built:

1. **Local bed, $0.** In tests/f276bed's three-site workerd bed, split a repository seeded to about 400 MB, using the
   test-faults `/bench_seed {"splitAt"}`. Run `repo-reset` to a t below `MetaSplit`, write, and split again. Then run
   it to a t above the seed. Gate: both tiers' digests equal the native refold at each t, the second split reaches
   `Idle` with the child at the new seed, and the fill sample reads the post-reset text.
2. **Hosted, only if the bed shows a gap.** Use a fresh graft-m7w4 with the same $10 stop as BF-62. BF-62's installs
   cost $1.50 to $1.75 to seed about 422 MB a member and tear down, so the estimate is about $3. Running it needs the
   lead's GO.

## Cost

$0. Nothing hosted ran.
