# F229 line 6, the rescue, hosted: a stage plan (design, 2026-12-06; built at $0, 2026-12-06)

This is a plan for a later F229 row, not a row. The lead's order of 2026-12-06 (T-01a17bda): design a hosted stage
that makes the ingest's rescue path run, and run no row until the lead has seen it. Line numbers refer to
`tests/m7/results/f229-network-gc-hosted-plan.md`.

## Why run 4c never reached the rescue

The rescue (`crates/git/src/catchup.rs`, `rescue`) runs only when a shard ingests a **committed** fork entry whose
pack misses a base the disk no longer holds. For that, a fork push must:
1. validate before the expiring run, on a disk that holds X;
2. commit after the expiring run, so the run's walk did not reach P and X left every kept pack;
3. get past `decide`'s fork guard. That happens only when its `Repo(root)` dep was read before the run and the fork
   has no `Seen` of it yet: the stale dep that `network-gc` keeps the held packs for.

Run 4c staged 1 and 2 (P0 to P2 were held 240 s between validate and commit). Their deps were read after the run,
though, so the guard refused all three `GcBehind` 503 (measured, `tests/m7/raw/f229v/race.log`). That is line 2's
pass and line 7's guard working. It also means no committed entry ever missed X, so no shard had anything to
rescue. A real stale dep needs the dep read and `decide` to straddle the expiring run's commit. That is a window of
one dependency read (tens of ms), which no hosted timing can hit on purpose.

## The stage: commit P after the run, as a stale dep would

The stage produces the state the rescue exists for: P validated on a disk that held X, P committed after the
expiring run, and X only in the held packs. Two test-faults pieces do it. Both are honoured only with the bed token.

- **The guard steps aside.** P carries `x-graft-test-walked` above any index (it exists, line 7 used it with 0). The
  fork's `decide` then sees `walked` at or past the run, as it would on a dep read before the run. This stage does not
  test the guard: line 7 proved it hosted, and `crates/git/tests/network_gc.rs` proves the stale-dep interleaving.
- **P commits right after the run, never before it and never after the fork's `Seen`.** A new edge header
  `x-graft-push-hold-until-expired: <max ms>`: between validate and the commit send, the edge reads the root's
  GC (`gc.expired`) every 2 s, and sends the commit 5 s after it first names a newer run. At `max` (capped at 240 s)
  it answers 503 and never commits (lead's condition; see "Built"). `x-graft-push-hold-ms`'s fixed hold cannot do this:
  - A P that commits **before** the run makes X live. The run's walk then keeps X in its live pack, and nothing is
    left to rescue.
  - A P that commits **after** the fork's `Seen` (about `every_ms` after the run: 2 min 4 s in 4c) is outside the
    confirming run's walk. Once the sweeper deletes the held packs, X is gone for good. The guard exists to prevent
    exactly that state, and this stage must not create it.
  - The run's moment varies by up to a planner pass (4c: 71 s after its earliest). So a fixed hold lands inside the
    window only by luck.

The harness checks the order on the fork's log after each P: the P's entry must precede the `Seen` that names the
expiring run, and the root's `expired` must be set before the P's entry time. A P that fails either check marks the
stage **invalid** (a harness cause), not a product fail, and the row ends.

## The phases (a variant of run 4c's chain)

`setup`, `windows`, `doomed` and `wake` run as in 4c. `young` is dropped: line 6b passed in 4c, and a young fork moves
the run's moment. The new phases follow.

1. **`rescue`, replacing `race`.**
   - From 60 s before the earliest expiring run, the harness sends P_i every 15 s with
     `x-graft-push-hold-until-expired: 300000` and the high `walked`. It stops sending once the root's `expired` is
     set; a P sent after that fails validation, as 4c's P3 and P4 did.
   - Record each P's status, report and commit index, plus the order check above.
   - **Expect:** at least one P committed after the run and before the `Seen`.
2. **`probe`, before the confirming run.**
   - Call `/_bed/catchup?repo=<fork>&shard=N` (an existing bed route) on shards 0, 1 and 2.
   - Every shard's root cursor is below the run, so each rehydrates from `keep`, which no longer holds X. Each then
     ingests P's entry in its tail, misses X, and rescues from the held run's consumed packs. That is the root's
     cruft generation, which in 4c held X (run 28's `…M3A318MX`).
   - Then fetch P's tip pinned to each shard and run `git cat-file -e X` on the clone.
3. **`state`, `heads` and `live`, as in 4c.**
   - The confirming run's live pack must now name X. Its walk follows the `Seen`, which followed P, so line 4's X
     clause runs for the first time.
4. **`afterdrop`, after the sweeper deleted the held packs** (line 5's timing).
   - Kill every shard by name (`teardown.py`'s `/_bed/kill_net`), then clone pinned to each shard.
   - Each rehydrates from `keep`, whose live pack holds X and P, so it needs no rescue and finds no missing base.
   - This is the check that the state the stage built is one the product recovers from.
5. **`verify`, as in 4c.** It now asks for X, since a raced P committed (`needX`).

## Pass lines (line 6, rewritten for this stage)

| | Pass | Fail |
| --- | --- | --- |
| 6.1 | At least one raced P committed: its fork entry is after the root's expiring run and before the fork's `Seen` of it | None committed (harness cause), or the order check fails (stage invalid) |
| 6.2 | Each of shards 0, 1 and 2, at `probe`, logs a rehydrate or catch-up with `rescued` ≥ 1. 0 `rescue missed` on any site, and no `PAGE shard network` line in the pager's bin | A `rescue missed`, a page, or a shard that ingests P with no rescue and no error. The third means X was on its disk, so the stage did not do what it says |
| 6.3 | At `probe`, P's tip and X are present on each pinned clone, and fsck passes | Either is missing on any shard |
| 4 (X) | The confirming run's live pack `.idx` names X | It does not |
| 6.4 | At `afterdrop`, with the held packs gone from every bucket, every pinned clone has P and X, with 0 `rescue missed` | Any is missing, or a page |

## Code it needs first ($0, before any row)

- **`Report::rescued`** (`crates/git/src/catchup.rs`): the loads a rescue completed, summed over the run. The site
  adds it to its `shard catch-up stored` and `shard rehydrate` lines (`workers/site/src/shard.rs`). Today no log line
  says a rescue ran, only one that missed. 6.2 has nothing to read without it. The existing
  `a_lagging_disk_rescues_…` and `…_rescues_from_the_live_pack` tests assert the count, and a plant362 mutant drops it.
- **`x-graft-push-hold-until-expired`** (edge, test-faults only), next to `x-graft-push-hold-ms`
  (`workers/edge/src/lib.rs`, `Ctx::push_hold_ms`). A product build ignores it, like `x-graft-test-walked`.
- **The harness phases** in `tests/m7/wp12/f229.mjs` and `f229chain.sh`: `rescue`, `probe`, the order check,
  `afterdrop` and `verify`'s `needX`. The clock rules stay those of `f229time.mjs`.
- **Checks:** native tests and clippy for `graftyard-git` and `graftyard-edge`, both edgeboots, and check_plants.
  No format, `decide` or fold change, so nothing new runs on committed history.

## The faithful alternative, not recommended

Hold the fork leader's dependency read **after** it answers and before `decide`, until the root's expiring run
commits (a site test-faults hook in `read_deps`, `workers/site/src/host.rs`). The guard would then pass on a genuine
stale dep, and `walked` would be the disk's own. It is more faithful but costs more and is riskier:
- A site change and its site day.
- A `decide` held for minutes behind the edge's 60 s commit wait, so the HTTP answer is not the outcome and the
  harness must read the fork's log.
- `reask-read` may replace the held read with a fresh one and refuse P anyway.

The rescue cannot tell how P got past the guard: the state it meets is the same. So the recommended stage tests
everything line 6 asks.

## Cost and risks

- **Cost:** like run 4c ($0.19), plus about 20 minutes for `afterdrop`'s wait on the sweeper and its three
  rehydrates. Estimate $0.25 to $0.30; ask for a $0.50 stop. One site day and one edge day from the branch, as in 4c.
- **The `Seen` comes early.** With `every_ms` at 2 min and the commit at the run plus about 5 to 15 s, the margin is
  about 100 s. The order check makes a miss visible, never silent.
- **`probe` must beat the confirming run.** A rehydrate loads `keep` first (`catchup::rehydrate`; `unreplaced`
  leaves out every consumed pack, held or not). Once the confirming run commits, its live pack holds X, so a shard
  rehydrated after that finds X and needs no rescue. `probe` therefore runs as soon as the first P commits, inside the
  same window of about 2 minutes as the `Seen`. 6.2's "no rescue" fail counts only for a shard probed before the
  confirming run; a later one is recorded, not judged.
- **A fork promotion covering P before the confirming run.** It validates on a shard that lacks X, and a validate
  never rescues, so it fails and is planned again until the confirming run's live pack loads. The row logs
  promotion failures on the fork in that window. A failure that outlives the confirming run plus a planner pass is a
  finding.
- **A shard catches up P before `probe`** (a warm call or the validating shard's own ingest). Its rescue still logs
  `rescued`, so 6.2 reads every site's lines since P's commit, not only `probe`'s.
- **F332's stray shard.** graft-m2b lacks Authz 0x12.25, so a new fork's first read can still start
  `git#S#net:<fork>`. The teardown now kills it by name (F332 (1)).
- **Leftovers:** three new repositories (root, fork, and none for `young`), kept like 4c's.

## Built ($0, branch `m7-f229-rescue`), on the lead's ruling of 2026-12-06 (option A)

- **`Report::rescued`** (`crates/git/src/catchup.rs`): `rescue` returns the loads it missed and the loads it
  completed, and both callers add the completed ones to the run's tally. The site's `shard catch-up stored` line now
  carries `rescued` and is logged when it is above 0. The `shard rehydrate` line serializes the whole report, so it
  carries it too. `a_lagging_disk_rescues_…` and `…_rescues_from_the_live_pack` assert `rescued == 1`, and plant362
  mutant 55 ("a catch-up's rescue goes unreported") fails them.
- **`x-graft-push-hold-until-expired: <ms>`** (`workers/edge/src/lib.rs`, `Ctx::push_hold_until_expired_ms`,
  `hold_until_expired`): only test-faults builds have the header. A product build never reads it, and the PRODUCT=1
  edgeboot shows that a receive-pack with and without it answers the same. With the bed token, the push waits between
  its validate and its commit send. Every 2 s it reads the root's GC (`/read {"ranges": true}`, `gc.expired`). The
  hold ends 5 s after `expired` names a run **newer than the one the first read found**, so a run already expired when
  the push arrived never ends it. The hold lasts at most the header's value and never past
  `HOLD_UNTIL_EXPIRED_MAX_MS`, 240 s. That ceiling is run 4c's hold, and it leaves the validate, the 5 s tail and the
  commit inside the driver's 300 s fetch timeout. On timeout the push answers 503
  `harness: hold-until-expired timed out: …` with a `holdUntilExpired` console line, and it never commits.
- **The harness** (`tests/m7/wp12/f229.mjs`, `f229chain.sh` with `F229_STAGE=rescue`):
  - `rescue` replaces `young`, `race` and `guard`. From 60 s before the earliest expiring run, it sends one P every
    15 s with the hold header (300000 asked) and `x-graft-test-walked` at 10⁹, and it stops sending once `expired` is
    set.
  - The order check reads the fork's log through `/_bed/log`. Each committed P's entry must come after the run (`at`)
    and before the fork's `Seen` of that run. If not, the phase exits 6, the chain stops, and the trap tears down.
  - `probe` calls `/_bed/catchup` on the fork's shards 0, 1 and 2, records each `rescued`, and clones the fork pinned
    to each shard (P tips, X, fsck).
  - `afterdrop` waits until the run's consumed packs are gone from every bucket. It then runs `teardown.py --sweep`
    and clones the fork pinned to each shard.
  - `verify` asks for X, since a raced P committed (`needX`).
  - Line 6.2 reads every site's lines from the start of the stage: `sweeplog.py --show --grep '"rescued":'`, with
    `rescue missed` and `PAGE shard network`, written to `rescue-lines.log` at teardown.
- **No format, `decide` or fold change**, so nothing new runs on committed history.

## Asked of the lead

1. The stage, as designed (A), or the faithful alternative (B).
2. Whether to build the code above at $0 now, and then bring the row's GO request with its stop.
