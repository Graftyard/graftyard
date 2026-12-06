# M7-WP12: F229's network GC hosted (results, 2026-12-05)

The plan is `tests/m7/results/f229-network-gc-hosted-plan.md`, and its pass lines are numbered as there. Three runs went
on `graft-m2b`, each a supervised chain (`tests/m7/wp12/f229chain.sh`) under the lead's GO, $1 for all three. Raw logs:
`tests/m7/raw/f229/` (run 1), `tests/m7/raw/f229r/` (run 2), `tests/m7/raw/f229s/` (run 3).

**Result.** Run 3's network runs committed and confirmed on a real install. Runs 1 and 2 lost every run to two bugs on
the network dep's read path, each fixed on this branch. Lines 2, 6b and 7 were not staged, because of an ordering bug
in the harness. The consumed packs stayed in every bucket for about 50 minutes after the confirming run plus its
window, which is open below.

| Line | Run 3 |
| --- | --- |
| 1. The network run | **Pass.** Root `f229s` (65548) committed network runs 15 (18:23:57Z), 26 (18:34:23Z, `expired: true`, member fork 65549 with its 2 packs consumed) and 29 (18:37:30Z, `confirms: 26`), read through `/_bed/identity` `ranges` |
| 2. The three-step race | **Not staged** (the harness bug below). Both raced pushes were refused at validate (`did not receive expected object` X), so nothing committed and nothing was lost |
| 3. No object lost | **Pass for what was staged.** A mirror clone of root, fork and young fork pinned to shards 0, 1 and 2, and unpinned, passes `git fsck --connectivity-only` (12 of 12). X is absent everywhere, as it should be: X expired legitimately. `verify` exits 4 only because its fork check expects X and at least one committed P |
| 4. The confirming run | **Commit half passes.** The fork's `Seen` is `[26, 30]` (root index 26, read at fork index 30). Run 29 confirms 26 and `confirmed` reads 26. "Its live pack holds X" is moot: X expired. `live` found X in no confirming pack, which is right |
| 5. The sweeper waits | **Pass on order, open on timing.** F and the packs runs 26 and 29 consumed stayed in all three buckets at every 2-minute read from the expiry (18:34Z) through 19:28Z. Nothing went before the confirming run. They were gone at 19:55Z, and site a's 19:30 sweep logged 62 deletes for the network. See "Open: the late delete" |
| 6. The rescue | Not exercised (no P committed). No `rescue missed` line on any site |
| 6b. The young member | **Not staged.** Fork `f229sg` (65550) was created at 18:37:45Z, after the expiring run, so the planner never had a young member to withhold for. No `is young` line in run 3. Run 2 logged one: `network gc 65545: expiry withheld: repo:65547 is young` at 17:20:11Z |
| 7. The fork guard | **Not staged.** Both pushes (`walked` forced to 0, and plain) failed at validate for the same reason as line 2, so neither reached the guard |

## The three runs

**Run 1** (`f229`, 15:48–16:33Z). `release::record_for` sent `ChainId::Network` to `system_record` ("not a system
chain"), so the root's Network dep read failed and `decide` refused `NotRead` on every run. The service was stopped and
the trap tore down (site-off day, edge revert, bindings read back). The sweep was run by hand: 0 containers. $0.26.
Fix `9f7fbbc4`: `record_for` maps `Network(n)` to the owner record of `repo_owner(n.root())`, as archive's
`network_fold` and audit's `network_target` do. `RepoMeta` and `Actions` were checked and never reach `record_for` on a
site path, so they were left alone:

- The Actions shard's `deps` returns nothing, and GC's `deps` names only Network and Repo.
- Audit's reads name Tokens, Identity, Names, Authz, Repo and Network.
- `actions.rs` passes only Tokens chains.
- `RepoMeta` is read only through `split.rs`'s own lookups.

`commit_gc` now logs `network gc {chain}: not committed: {refusal}` on any refusal.

**Run 2** (`f229r`, 16:47–17:31Z). The read reached the network chain's group, but `family.rs`'s `identity_dep` had no
`ChainId::Network` arm, so the bytes it read back did not decode. Every run was refused `NotRead(network:65545)` from
16:55 to 17:31Z, 16 logged refusals in all. 6b's line was logged at 17:20:11Z. The service was stopped. The trap ran the
site-off day and the revert, but the service stop cut it off before its sweep. The sweep was run by hand: 0 containers.
Site a's 17:30 sweep showed no error, with network 65545 at 18 done and 0 failed. $0.25.
Fix `d7526fc0`: the `Network` arm.

**Before run 3** (the lead's condition: two failures on one path, so prove the next hop at $0). A site test,
`family::tests::a_network_gc_run_commits_and_confirms_through_the_site_s_codecs` (`271b6638`), drives the git crate's in-memory root and fork members:

- Every dep crosses the site's `fold_bytes` and `Repo::dep`.
- The member read crosses the `gcRoots` JSON.
- The `Collect` crosses `commit_gc`'s JSON.

An expiring network run commits, the fork's `Seen` commits, and the confirming run commits with `confirmed` naming the
expiring run. It fails without the `Network` arm, at the decode. No native test reaches `record_for`, which needs real
owner lookups in workerd; run 3 covers it. The chain also gained a stop marker (`$STATE/stop`), so it ends from
inside and the trap runs to its end.

**Run 3** (`f229s`, 18:15:55–19:53:11Z, site build of `0b482728`). No refusal of any kind was logged; site a's
`not committed` count is 0 for the whole run. The chain ran every step: `verify` exited 4 for the reason in line 3, and
the trap tore down from inside.

## The harness bug: why lines 2, 6b and 7 were not staged

`doomed` deleted fork branch `x` at 18:21:35Z, before GC started on the fork. The site day had set `GRAFTYARD_GC`, but
the fork's `GcEvent::Start` was recorded at 18:23:53Z. Before `Start`, a ref move writes no `ref_log` row
(`gc::log_move`). So X was never a `ref_log` root:

1. Run 15 found X unreachable and put it in a cruft generation.
2. Run 26 expired that generation 10 minutes later. This is allowed: `Start` plus the shortened windows had passed.
3. `young` and `race` timed themselves off the delete, not the cruft run, and ran after the expiry.
4. Each P is thin against `x`'s tip, which no longer existed, so every receive-pack was refused at validate.

The product did what it should. The fix for a later run is in the harness only (`m7-f229-harness`, proven at $0):

- `doomed` waits until root and fork both read a `gc_start` (`gcRoots`' `start`) before it pushes and deletes `x`.
- A new phase, `wake`, follows. With `Start` before the delete, `x`'s tip stays a fork `ref_log` root until a fork entry
  a window after the delete prunes it, and a root whose own refs and packs did not move plans no run at all (F330).
  Checked natively with a scratch test on `net_world`, not kept: before the prune the run's roots hold `x`'s tip; after
  the window and before any fork entry they still do; one fork entry prunes it; the quiet root's plan stays `Wait`
  until one root ref move, after which the run writes a cruft generation and an expiring plan comes exactly
  `cruft_keep_ms` later. So `wake` pushes fork refs (no objects) until `gcRoots` no longer names `x`'s tip, pushes one
  root ref, and waits for the root's run that writes a new generation (a `keep` id past the live pack that the run
  before did not keep; checked against run 3's runs, where it picks run 15 and nothing after).
- `young` forks 4 minutes before that run plus the window, and `race` starts 30 s before the later of that and the
  young fork's `gc_start` plus the window, so the young member's withholding and the race both fall inside the line.
  Each P is held 240 s (was 150 s), since run 3's expiring run landed 26 s after its earliest moment.
- `guard` pushes on the fork's `main`, not on `x`, so line 7 never depends on X.
- `verify` asks for X only once a raced P committed.

## Open: the late delete

After the confirming run (18:37:30Z) plus `consumed_keep_ms` (10 minutes), the consumed packs could go from 18:48Z. They
were still in all three buckets at 19:28Z, after site a's 19:00 and 19:15 sweeps. They were gone by 19:55Z, and site
a's 19:30 sweep, read at 19:33:50Z, logged `deletes: 62` for the network with 0 failed. So the sweeper deleted them
about 40 to 50 minutes late. The order held: nothing went before the confirming run.

**Cause (found 2026-12-06 from site a's sweep logs):** the sweep's page cursor. The 18:30 sweep visited 65548 before
its packs came due (18:47:30Z). The 18:45 run was cut at 6,000 calls, and the runs from 18:45 to 19:15 covered 131391
to the end of the list, so 65548's next visit was 19:30, 42 minutes late. Fixed in `sweep-due` (merged): a network
whose replaced packs come due is swept first, whatever the cursor (`decisions/DECISIONS.md`, "`sweep-due`"). The
calls that ate the 18:45 run are F329's.

## Run 4 (`f229t`, 2026-12-06): ended at `wake` on a network error, no line reached

On the lead's GO of 2026-12-06 ($0.50 stop, built from main `7e17f78e` plus `a9608bde`, which makes the chain stop its
own orb service on exit and ends a wait past its plan by more than one window plus a planner pass). Raw logs:
`tests/m7/raw/f229t/`.

- **What ran.** `state`, the site day, the edge day (`FORMATS_ENABLED` plus 18.16, 16.4, 33.1 and 32.34), `setup` (root
  65551, fork 65552), the GC site day and `windows` all passed. `doomed` read `gc_start` on both chains (root index 12,
  fork index 11) before it pushed `x` (1,003 objects, F `…FECJ1M`) and deleted it at 07:00:28Z, so the run 3 harness bug
  is fixed: this time `x`'s delete wrote a fork `ref_log` row.
- **Where it ended.** `wake`'s first fork read, at 07:01:34Z, threw `fetch failed` with `ENETUNREACH`. That lookup tried
  only the edge's two IPv6 addresses, and the orb has no IPv6 route. Plain fetches to the edge answered 200 a few
  minutes later. The chain tore down at once. **Lines 1 to 7: not reached.**
- **The fix** (`bad0a980`): `f229.mjs` resolves IPv4 first and retries a fetch whose connect failed, so nothing was
  sent, up to 6 times 10 s apart. Checked against an unreachable IPv6 address (gave up after the sixth try) and a
  reachable host (200).
- **Teardown, from inside.** The site-off day (07:01:35 to 07:03:20Z) left sites a, b and c with only `GRAFTYARD_AUDIT`,
  `SHARD_INSTANCE` and `SITE_ID`, on build `a9608bde`, and `GET /api/v3/meta` answered 200. The edge rollback went back
  to `ce30b589`, with the bindings the same as before the row. The sweep tore down 1 shard (`net:65551`), leaving 0
  running. In each site's next */15 sweep after the teardown (site a's 07:15 run, read at 07:23Z), the counts of `Too
  many API requests`, `sweep failed`, `fold audit failed`, `rescue missed` and `not committed` were all 0. The chain
  then stopped its own orb service at 07:23:14Z.
- **Spend:** $0.07 of the $0.50 stop. graft-m2b's total for the day was $0.54 at 07:23Z.

graft-m2b's sites now run `a9608bde` with GC off. Leftover repositories: 65551 and 65552.

## Run 4b (`f229u`, 2026-12-06): the product's lines ran, and the harness missed the cruft run by its own clock

Run 4b ran on the lead's GO of 2026-12-06, from main `74a50267` with run 4's site build (no change under `crates/`,
`workers/` or `containers/` since). Names `f229u`, root 65553 and fork 65554, $0.43 stop. Raw logs:
`tests/m7/raw/f229u/`.

**The run 3 fix is confirmed.** `doomed` read `gc_start` on both chains (root index 14, fork index 11) before it pushed
`x` (fork index 13) and deleted it (fork index 14, 07:42:12Z). So `x`'s delete wrote a fork `ref_log` row, and X was a
root until `wake`'s fork push at 07:51:26Z (`w/0`, fork index 17) pruned it. `wake` then pushed the root's `wake` ref
(root index 26, 07:52:01Z).

**What the product did** (root log and `/_bed/identity` `ranges`, edge times):

| Root index | Time | What |
| --- | --- | --- |
| 28 | 07:52:25Z | Network run, the cruft run: kept the live pack and a new generation, consumed 2 packs |
| 29 | 08:02:30Z | Network run, `expired: true` (10 min 5 s after 28), member 65554 with its 2 packs consumed |
| 30 | 08:05:37Z | Network run, `confirms: 29`; the fork's `Seen` is `[29, 29]` |

**Why the harness missed it.** `wake` records `woke` with the orb's clock, and `cruftRun` picks the first run whose
`at`, stamped by the edge's clock, is past `woke`. The orb's clock runs about 70 s ahead of the edge (`System clock
synchronized: no`; three `Date` header reads gave 69.7 to 70.2 s). So `woke` read 07:53:08.8Z, run 28's 07:52:25Z
looked older than the wake, and no later run wrote a new generation. `wake` waited out its bound (840 s) and exited 1 at
08:07:19Z, after the expiring and confirming runs had already committed. `young`, `race` and `guard` never ran. The
same skew moves `young`'s and `race`'s start times and the past-plan bound 70 s early.

| Line | Run 4b |
| --- | --- |
| 1. The network run | **Pass.** Runs 28, 29 (`expired: true`, member 65554, 2 packs consumed) and 30 (`confirms: 29`) |
| 2. The three-step race | **Not staged** (the harness's clock) |
| 3. No object lost | **Not run** (`verify` comes after the race) |
| 4. The confirming run | **Commit half passes.** `Seen` `[29, 29]`, run 30 confirms 29, `confirmed` reads 29. `live` was not run |
| 5. The sweeper waits | **Order passes.** F and the packs runs 28 and 29 consumed were in the buckets at every 2-minute read through 08:06:49Z, before and after the confirming run. The delete was not watched: the row tore down before 30's keep ended (08:15:37Z) |
| 6. The rescue | Not exercised. 0 `rescue missed` on any site |
| 6b. The young member | **Not staged** (no young fork). 0 `is young` and 0 `expiry withheld` lines |
| 7. The fork guard | **Not staged** |

**Teardown, from inside.**
- The site-off day (08:07Z) left sites a, b and c with only `GRAFTYARD_AUDIT`, `SHARD_INSTANCE` and `SITE_ID`, on build
  `a9608bde`. `GET /api/v3/meta` answered 200.
- The edge was rolled back to `ce30b589`, with the bindings the same as before the row.
- The shard sweep's `/_bed/kill` answered 200 for `net:65553` and `net:65554`, but `net:65554` (site a, running since
  07:34:58Z) was still up at the recheck and again on a second sweep. One `--shardkill` (`shardkill.log`, through the
  GitShard object itself) tore it down, and 0 shard containers were running at 08:27Z. Why the bed's kill answered 200
  and left that container running is now known (F332): `net:65554` is a second shard object named for the fork's own
  id, started by the fork's first `upload-pack` (07:34:59Z) before the edge knew its network, and `/_bed/kill?repo=65554`
  derives `net:65553` from the fork's network and tears that one down, so the 200 was the other shard's.
- In each site's next */15 sweep, the counts of `Too many API requests`, `sweep failed`, `fold audit failed`, `rescue
  missed` and `not committed` were all 0.
- The chain stopped its own orb service at 08:23:13Z.

**Spend:** $0.23 of the $0.43 stop. graft-m2b's total for the day was $0.78 at 08:27Z.

Nothing was deleted on graft-m2b. Leftover repositories: 65553 and 65554. **This is the second harness failure in a
row**, so per the lead's standing rule no run 4c is planned until the lead has the analysis.

**The fixes for run 4c** (`m7-f229-clock`, the lead's rulings of 2026-12-06):
- `tests/m7/wp12/f229time.mjs` holds the clock rules. `wake` reads the root's newest run index before its root push and
  takes the first later run that writes a new generation, so no orb time meets an edge time. `young` and `race` turn the
  edge's `at` into the orb's clock through an offset read from three of the edge's `Date` headers at the start of each
  phase. Every wait bound and the past-plan bound run on the orb's monotonic clock.
- `tests/m7/wp12/f229time.test.mjs` replays the recorded runs. With the orb at 0, +70 and -70 s, run 4b's wake picks 28
  and run 3's picks 15. The old rule misses 28 at +70 s, and at -70 s it takes a run written before the wake. The offset
  reads +70, -70 and +3 s within a second.
- F332's teardown guard: `f229row.sh sweep` reruns `--shardkill` when a shard is still running and fails the step if
  one is still up, and `f229chain.sh` logs `SWEEP FAILED` and leaves `sweep.failed`.

## Run 4c (`f229v`, 2026-12-06): every line ran

Run 4c ran on the lead's GO of 2026-12-06, from main `3ab338a2` with run 4's site build, $0.50 stop. Names `f229v`,
root 65555, fork 65556 and young fork 65557. Raw logs: `tests/m7/raw/f229v/`.

**The clock fix holds.** `wake` read the root's newest run (15) before its root push and took the next run that wrote a
generation, 28 (09:12:09Z edge). `young` and `race` each measured `orb_minus_edge_ms` at 69.4 s and converted through
it.

**What the product did** (root log and `/_bed/identity` `ranges`, edge times):

| Root index | Time | What |
| --- | --- | --- |
| 28 | 09:12:09Z | Network run, the cruft run: member 65556's packs `…YX5J…QR3XH2VD` and `…YYG4…QR3XH2VD` consumed; kept the live pack and a generation (`…M3A318MX`) |
| 33 to 36 | 09:22:16Z to 09:28:35Z | Network runs, `expired: false`, both forks members; site a logged `expiry withheld: … is young` at each (09:22:14Z to 09:28:33Z) |
| 37 | 09:30:41Z | Network run, `expired: true`, members 65556 and 65557; consumed `…ZYDB…M3A318MX` and `…3CS5754V` |
| 38 | 09:33:50Z | Network run, `confirms: 37`; the fork's `Seen` is `[37, 29]` |

The young fork's `gc_start` was 09:19:30Z, so 09:29:30Z was the earliest an expiring run could commit; 37 was the
next planner pass.

| Line | Run 4c |
| --- | --- |
| 1. The network run | **Pass.** Run 37, `expired: true`, members 65556 and 65557 |
| 2. The three-step race | **Pass, on the 503 branch.** P0, P1 and P2 validated before run 37 (walked 36), were held 240 s and were refused `GcBehind` 503 ("at 36, GC expired at 37") after it committed. None committed, so no commit could miss X. The harness does not retry them. P3 and P4, sent after run 37, failed validation with a 422 (`did not receive expected object 8cbc03f6…`): their thin base was x's tree, which had legitimately expired |
| 3. No object lost | **Pass.** Clones of the fork, the young fork and the root, pinned to shards 0, 1 and 2 and unpinned, all fsck `ok`. The one committed P (the guard's plain push) is present in all of them. X is absent everywhere, which is correct because no raced P reached it |
| 4. The confirming run | **Commit half passes.** The fork's `Seen` is 37 and run 38 confirms 37; `confirmed` reads 37. The live pack (`…SECBYVH6`, in buckets a and b; c answers 404, so it is not stored there) does not hold X. That is correct, because no committed push reached X before run 37 expired it. The line's X clause assumed a P that committed |
| 5. The sweeper waits | **Pass**, on the line as reworded by the lead's ruling of 2026-12-06: the packs the expiring run consumed stay until the confirming run, then until its keep ends. The line had said F stays too. `…M3A318MX` and `…3CS5754V` were in every bucket at every 2-minute read through 09:36:52Z, after the confirming run, and were gone by 10:02Z, after 38's keep ended (09:43:50Z); site a's 09:45 sweep deleted 87. F (`…AC0N62DH`) and member pack `…YYG4` were gone by 09:32:45Z, before run 38 (`heads` `F_gone_before_confirm: true`). Each had already been replaced by a run that no expiry holds. F was replaced by the fork's own run 16 (09:02:30Z, `covered` 14, at or past F's marker index 13, F not kept). `…YYG4` was replaced by root run 28, the first network run that names it (`member_deletable`). That is the `deletable` rule: a pack goes once any unheld run that replaced it is `consumed_keep_ms` old, because that run's packs hold its objects. X went from F into the fork's generation, then into root run 28's generation `…ZYDB…M3A318MX`, which run 37 held [inference: run 28 is the run `wake` picked for writing X's generation; its `.idx` was gone before it could be read] |
| 6. The rescue | Not exercised. 0 `rescue` and 0 `rescue missed` lines on any site |
| 6b. The young member | **Pass.** 4 `is young` and 4 `expiry withheld` lines on site a, 09:22:14Z to 09:28:33Z. The first expiring run (37) committed after the young fork's `gc_start` plus the window |
| 7. The fork guard | **Pass.** `walked` forced to 0: 503 `GcBehind` ("at 0, GC expired at 37"). The same push with no override committed |

**Teardown, from inside.**
- The site-off day (09:37Z) left sites a, b and c with only `GRAFTYARD_AUDIT`, `SHARD_INSTANCE` and `SITE_ID`.
  `GET /api/v3/meta` answered 200.
- The edge was rolled back to `ce30b589`, with the bindings the same as before the row.
- Shard sweep (09:40:08Z): `/_bed/kill` answered 200 for `git#0`, `git#1` and `git#2` of `net:65555`, then "no shard
  container running", exit 0. **F332's `--shardkill` fallback did not fire**: the sweep log has no `F332:` line. 0 shard
  containers were running at the recheck, and again just after 10:02Z through the containers API.
- In each site's next */15 sweep, the counts of `Too many API requests`, `sweep failed`, `fold audit failed`, `rescue
  missed` and `not committed` were all 0.
- The chain stopped its own orb service at 09:53:13Z.

**Spend:** $0.19 of the $0.50 stop. graft-m2b's total for the day was $1.00 at 09:53Z.

Nothing was deleted on graft-m2b. Leftover repositories: 65555 to 65557.

**After the row: the 10:30Z shard (the lead's watchdog, 10:33Z).** `git#0#net:65539` was running on site a. It is an
old root from 2026-11-06: no fork, and nothing the row touched. Site a's hourly archive alarm (`repo:65539#1#f0 alarm
step archive`, 10:30:36Z) found entries 41 onward past `LOG_KEEP` (30 days). It promoted the due range
(`/promote`, `/validate` and `/idx` with `warm=start`, `Caller::Start`), which started the stopped shard, and archived
41 to 161 (entry 3794). Such a shard lapses `PROMOTE_LAPSE` (10 minutes) after its last call. On 12-05, 65537, 65536
and 65538 each stopped by themselves 10 to 12 minutes after the same kind of start (02:30 to 02:41Z, 10:31 to 10:43Z,
12:30 to 12:41Z). This one was torn down at 10:36:56Z by the resting-edge sweep below, before its lapse. The cost is the
designed one: about 10 minutes of a container per due range on a quiet network, hourly, until that network's aged
entries are archived. It is not F332. The shard is named for the root's own id, and every later call keys by it.

## Run 5 (`f229w`, 2026-12-06): the rescue, hosted

Run 5 ran F229 line 6's rescue stage (`tests/m7/results/f229-rescue-plan.md`). It ran on the lead's GO of 2026-12-06
from `m7-f229-rescue` (`2bcee077`): a site day and an edge day from that tree, a $0.50 stop counted from the row's
start, and the self-tearing-down orb service (`F229_STAGE=rescue`). Names `f229w`: root 65558 and fork 65559. Raw logs:
`tests/m7/raw/f229w/`.

**What the product did** (edge times, from the root's GC read and the fork's log):

| Chain, index | Time | What |
| --- | --- | --- |
| root 28 | 13:13:09Z | Network run: the cruft run holding X; member 65559's two packs consumed |
| root 29 | 13:23:14.8Z | Network run, `expired: true`: X left every kept pack |
| fork 31 to 34 | 13:23:20.7Z to 13:23:21.7Z | P0 to P4 committed (P1 and P2 in one entry), each held at the edge from its validate until run 29 committed, plus 5 s |
| fork 35 | after 34 | The fork's `Seen` of run 29 (`root_seen` `[29, 35]`) |
| root 30 | before 13:35Z | Network run, `confirms: 29`; its live pack `…KJVDFZ32` (1,021 objects) names X in all three buckets |

The harness sent P0 to P4 from 13:22:10Z, one every 15 s. Their holds lasted 9 s (P4) to 71 s (P0). None timed out,
and no harness 503s were returned.

| Line | Run 5 |
| --- | --- |
| 6.1 | **Pass.** 5 of 5 P committed, each after run 29 (entries 31 to 34, 5.9 to 6.9 s after it) and before the fork's `Seen` (35). The order check ran at 13:24:38Z and again after the stragglers, both valid |
| 6.2 | **Pass.** Each shard (`/_bed/catchup?shard=N` at 13:24:41 to 13:25:08Z, before the confirming run) logged a rescue. Site a: catch-up 13:23:22Z, `rescued: 1`. Its rehydrate at 13:23:16Z (tail 5 entries) had `rescued: 0`, and the next catch-up, `from: 29`, rescued P0's load. Site b: rehydrate 13:23:41Z, `rescued: 5` (tail 9 entries). Site c: rehydrate 13:23:57Z, `rescued: 5` (tail 9 entries). 0 `rescue missed` and 0 `PAGE shard network` on any site, from 13:14Z to the end (`rescue-lines.log`, `sweep-after.log`) |
| 6.3 | **Pass.** At `probe`, the fork cloned pinned to shards 0, 1 and 2: X present, 5/5 P tips, `fsck --connectivity-only` ok on each |
| 4 (X) | **Pass**, for the first time hosted. Confirming run 30's live pack `.idx` names X in buckets a, b and c |
| 6.4 | **Not shown (harness).** The held packs (`…MF7J94QA`, F `…NDTM7453` and the run's consumed packs) were gone from every bucket by 13:47:22Z. `afterdrop` then tore down every shard and cloned pinned to each in the same second. All three clones got HTTP 503. They read neither P nor X, so this shows nothing about the product. The likely cause is that a freshly torn-down shard answers 503 while it warms, and the harness did not retry; the 503 body was not kept. The chain stopped there (exit 4), so `verify` did not run |

`probe`'s own reads: shard 0 answered `rescued: 0, rehydrated: false`, because site a's shard had already rescued at
13:23:22Z, before the probe. Shards 1 and 2 answered `rescued: 5, rehydrated: true`. This is why 6.2 reads the site
lines since the stage began, not only `probe`'s answers.

**Teardown read-back** (from inside, after `afterdrop`'s exit 4):
- **Site-off day** (13:49:25Z): sites a, b and c carry only `GRAFTYARD_AUDIT`, `SHARD_INSTANCE` and `SITE_ID`, with
  build `2bcee077` recorded. `GET /api/v3/meta` answers 200.
- **Edge revert** (13:49:31Z): back to `ce30b589`, "bindings same as before the row: yes".
- **Shard sweep** (13:50:16Z): `/_bed/kill_net` on the resting edge answered 500 for `git#{0,1,2}#net:65558`. The
  sweep fell back to `--shardkill` by name (3 of 3 answered 200, and the scratch Worker was deleted), then read
  0 shard containers running. A separate read at 14:13Z (CF containers API) also found 0 graft-m2b shard containers
  running.
- **Site a's next */15 sweep** (14:00, read at 14:08:25Z): 0 for each of `Too many API requests`, `sweep failed`,
  `fold audit failed`, `rescue missed` and `not committed`.

graft-m2b's sites now run `2bcee077` (the branch, GC off), as run 3's site-off day left `0b482728`. The next graft-m2b
site day from main replaces it.

Nothing was deleted on graft-m2b, F329's networks included. New leftover repositories: 65558 and 65559.

## Open: line 6.4 after the drop

Run 5 showed the rescue hosted (6.1, 6.2, 6.3 and line 4's X clause). It did not show 6.4, a pinned clone after the
held packs are gone and every shard rehydrated from `keep`. The product claim behind 6.4 rests on line 4's pass:
X is in the confirming run's live pack, which `keep` names. `afterdrop` needs to retry a 503 while a shard warms
before it can show that.

**Built at $0** (`m7-f229-afterdrop`, the lead's ruling of 2026-12-06):
- **The retry.** `afterdrop`'s pinned clones go through `tests/m7/wp12/f229clone.mjs`. A loopback proxy forwards
  each git request to the edge unchanged and records each non-2xx answer: status, first 300 bytes of the body, path
  and time. A clone that got a 503 is tried again 5, 10, 20 and 30 s later, until 90 s from its first try; any other
  failure ends it. A clone that succeeds after retries passes, and its tries and attempts stay in the phase's log and
  in `state.afterdrop`.
- **Why the proxy.** Run 5's 503 body is lost: git prints only the status, and no edge or site log line at 13:48:10Z
  names the request (Workers Logs, read after the row).
- **Tests.** `f229clone.test.mjs` runs `git http-backend` behind a stub edge. Its three cases are: two 503s, then a
  pass on the third try with both bodies recorded and waits of 5 and 10 s; 503 every time, stopping after 65 s of
  waits, short of 90; and a 404, which is not retried. A retry-off mutant and a budget-off mutant each fail them.
- **`F229_STAGE=afterdrop`** in `f229chain.sh` runs `state`, the edge day, `afterdrop`, `verify` and the usual
  teardown on the repositories `F229_NAME` names. It has no site day: the sites keep the build and vars they have.

**Run 5's repositories can be reused.** 6.4 needs a rescue stage whose held packs are already gone, and f229w is in
exactly that state. A read after the row (`/_bed/identity` and `/_bed/heads`) found root 65558 at `expired: 29` and
`confirmed: 29`. Run 29's consumed packs (`…MF7J94QA`) and F (`…NDTM7453`) are gone from all three buckets, and
confirming run 30's live pack, which names X, is kept. A shard's rehydrate takes `keep` from the root's GC read
(`catchup::rehydrate`, `log.head(..).gc`), which comes from the committed fold. So the sites' `2bcee077` build with GC
off should serve it [inference]; the row would show it.
The edge day is kept: the pinned clone (`x-graft-shard`) and `/_bed` need a test-faults edge, and the resting edge
`ce30b589` lacks the fork formats.

**A shard wake while building this ($0 work, by mistake).** At 14:33Z an end-to-end check of `f229clone.mjs` sent an
unpinned clone of `m2b/f229wf` to the resting edge. It woke `git#0..2#net:65558`, and the clone did not finish within
the check's 55 s, so it showed nothing about 6.4. `teardown.py --sweep` tore the three shards down at 14:37Z
(`kill_net` 500, then `--shardkill` 3 of 3). A read at 14:38:30Z found 0 graft-m2b shard containers running. Cost:
about 5 minutes of three containers.

## Run 5b (`f229w2`, 2026-12-06): 6.4 on f229w, fails on a product defect

Run 5b ran on the lead's GO of 2026-12-06 from main `89c0227f`, with `F229_STAGE=afterdrop` on run 5's repositories
(`F229_NAME=f229w`: root 65558, fork 65559). It had a $0.25 stop, a 1 h wall, and the self-tearing-down orb service.
Raw logs: `tests/m7/raw/f229w2/`.

**6.4: FAIL, a product cause.** `afterdrop` read the held packs gone (`…MF7J94QA` on no bucket) and swept the shards.
It then cloned the fork pinned to each shard. Each clone tried 5 times over 76 to 86 s, and every try got the same 503
from `git-upload-pack`:

```
git cache: 503 pack/65558/01M95R9Z98EF56QQ925HB3ME50.pack: no bucket holds a copy matching its checksum
```

| Shard | Tries | 503s (all the body above) | Final | P / X / fsck |
| --- | --- | --- | --- | --- |
| 0 | 5 (14:47:53 to 14:49:09Z) | 5 | 503 | not read |
| 1 | 5 (14:49:13 to 14:50:34Z) | 5 | 503 | not read |
| 2 | 5 (14:50:40 to 14:52:06Z) | 5 | 503 | not read |

`afterdrop` exited 4, so `verify` did not run. Sites a, b and c logged the same error on their `shard catch-up 65558`
lines (3, 5 and 5 lines from 14:47Z). There was no `PAGE shard network` and no `rescue missed`: the error does not
pass through the rescue.

**The cause.** `…ME50` is the fork's last promotion (fork entry 29, `from` 17, `to` 28). The fork's own GC run 30
consumed it, and the sweeper deleted it. The fork's GC `keep` (`…ZYZ4Y31W`, `…2WXV5XE7`) are member packs that the
root's network runs 28 and 29 consumed. After confirming run 30 the sweeper deleted them too: no pack and no marker in
any bucket. A rehydrate of the network then works like this:
- `catchup::marked_gc` drops every chain's GC read whose `keep` is not all marked. So it drops the fork's read.
- With that read gone, `…ME50` is no longer a GC-consumed pack.
- The fork's tail (from `tail_start`, entry 29) names `…ME50` as its `Promoted` pack, so the rehydrate fetches it, and
  no bucket holds it.

The objects are not lost: the root's `keep`, confirming run 30's live pack `…KJVDFZ32`, holds them. But no fresh disk
can serve network 65558, root or fork, until this is fixed. Run 5's 13:48:10Z 503s were very likely the same error,
because the held packs had gone one minute earlier [inference]. Run 5's 14:33Z wake logged the same error on site a.

**Reproduced natively ($0).** A scratch test in `crates/git/tests/catchup.rs` builds the same state:
- the fork's promotion M is consumed by the fork's own GC run, whose `keep` K is consumed by a root network run;
- M and K are in no bucket;
- the root's live pack L holds every object.

`catch_up` fails with `no such pack`, having fetched L, then M. A candidate change to `marked_gc` makes it pass, with
all 43 catch-up tests still passing: a member's kept pack that a network run consumed counts as covered. The change
is not committed. It also needs a guard: keep the member's read only while the root's read that consumed its `keep`
is kept too.

**GC-off sites.** This run could not test whether GC-off sites rehydrate from `keep`. The rehydrate failed before
loading anything a GC variable could change, and the failing path reads only the committed GC fold.

**Teardown read-back:**
- **Edge revert** (14:52:13Z): back to `ce30b589`, "bindings same as before the row: yes".
- **No site day:** the sites stayed on `2bcee077` with GC off.
- **Shard sweep** (14:52:44Z): `kill_net` answered 500 on the resting edge, so the sweep used `--shardkill` by name
  for `git#{0,1,2}#net:65558` (3 of 3 answered 200, and the scratch Worker was deleted). It then read 0 shard
  containers running.
- **Separate read** (15:09:11Z, CF containers API): 0 graft-m2b shard containers running. No graft-m2b gitshard
  outlives the row.
- **Site a's 15:00 sweep** (read at 15:08:23Z): 0 for each of `Too many API requests`, `sweep failed`,
  `fold audit failed`, `rescue missed` and `not committed`.
- **No unpinned clones** were sent by hand during the row.

Nothing was deleted. Cost: $0.04 of the $0.25 stop, 25 minutes of the 1 h wall.

## Run 5c (`f229w3`, 2026-12-06): 6.4 on f229w, passes with `gc-member-covered`

Run 5c ran on the lead's GO of 2026-12-06 from main `6480b163`, which carries the `marked_gc` fix
(`decisions/DECISIONS.md`, "`gc-member-covered`"). It used `F229_STAGE=afterdrop` on run 5's repositories (root 65558,
fork 65559), a $0.25 stop, a 1 h wall and the self-tearing-down orb service. Unlike run 5b it had a site day: this
tree's test-faults site build with GC off, because the shard's catch-up runs in the site. The container image stayed
f229's, since the Go server has no catch-up code. Raw logs: `tests/m7/raw/f229w3/`.

**Days.** The site day ran 15:46:35 to 15:48:00Z: sites a, b and c went to `4765ea7b`, `421ec10b` and `4df40421`, with
only `GRAFTYARD_AUDIT`, `SHARD_INSTANCE` and `SITE_ID` set, and `GET /api/v3/meta` answered 200. The edge day ran
15:48:00 to 15:49:40Z (`842489b6`).

**6.4: PASS.** `afterdrop` read the held pack `…MF7J94QA` on no bucket and swept the shards. It then cloned the fork
pinned to each shard. Each clone passed on its first try:

| Shard | Tries | Non-2xx | P / X / fsck |
| --- | --- | --- | --- |
| 0 | 1 (15:50:08Z) | none | 5/5 tips, X present, fsck ok |
| 1 | 1 (15:50:14Z) | none | 5/5 tips, X present, fsck ok |
| 2 | 1 (15:50:21Z) | none | 5/5 tips, X present, fsck ok |

**Verify: PASS.** The fork `f229wf`, pinned to shards 0, 1 and 2 and unpinned, passed fsck with X present and P at 5/5.
The root `f229w` passed fsck on the same four reads. `committed_p` was 5.

**The sites' lines for net 65558** (Workers Logs from 15:48Z). Each site logged one `shard rehydrate 65558` line,
from 15:48:59Z (a), 15:49:04Z (b) and 15:49:12Z (c). Each had `fault: null`, `entries: 41`, `markers: 1`,
`stored: 1` (2,088,210 bytes from the site's own bucket), `rescued: 0` and `until` at root 46 and fork 49. No site
logged `no bucket holds`, `PAGE shard network` or `rescue missed`. No `shard catch-up 65558` line followed: each rehydrate
line reads `behind: false`.

The orb's clock ran 68 s ahead of Cloudflare's (unsynchronized; Cloudflare `date` 16:09:01 at orb 16:10:09). The
times above are Cloudflare's, and the chain's and `afterdrop`'s are the orb's. Corrected, each rehydrate line is
`afterdrop`'s pinned clone of that shard (orb 15:50:08, 15:50:14 and 15:50:21Z). The same skew is why the teardown's
`rescue-lines.log` found 0 lines: it searched from the orb's 15:49:40Z, which is Cloudflare's 15:48:32Z plus 68 s.

**Teardown read-back:**
- **Site-off day** (15:52:03Z): sites a, b and c went to `8b9f8e8b`, `bbf414b4` and `529f0992`, from the same
  `6480b163` build with every GC variable dropped. `GET /api/v3/meta` answered 200. graft-m2b's sites now run main
  `6480b163` with GC off, in place of `2bcee077`.
- **Edge revert** (15:52:09Z): back to `ce30b589`, "bindings same as before the row: yes".
- **Shard sweep** (15:52:45Z): `kill_net` answered 500, so the sweep used `--shardkill` for `git#{0,1,2}#net:65558`
  (3 of 3 answered 200, and the scratch Worker was deleted). It then read 0 shard containers running.
- **Separate read** (16:09:05Z, CF containers API): 0 graft-m2b containers running.
- **Site a's 16:00 sweep** (read at 16:08:24Z): 0 for each of `Too many API requests`, `sweep failed`,
  `fold audit failed`, `rescue missed` and `not committed`. Sites b and c read the same.
- **No unpinned clones** were sent by hand during the row.

Nothing was deleted. Cost: $0.04 of the $0.25 stop (graft-m2b today $1.67 at 16:08Z), 22 minutes of the 1 h wall
from the state step, which ran 20 s before the site day.

## Teardown read-back (run 3, from inside)

- **Site-off day** (19:31:50Z): sites a, b and c carry only `GRAFTYARD_AUDIT`, `SHARD_INSTANCE` and `SITE_ID`, with
  build `0b482728` recorded. `GET /api/v3/meta` answers 200.
- **Edge revert** (19:31:58Z): back to `ce30b589`, "bindings same as before the row: yes".
- **Shard sweep** (19:32:38Z): 0 shard containers running.
- **Site a's next */15 sweep** (19:45, read at 19:53:09Z): 0 for each of `Too many API requests`, `sweep failed`,
  `fold audit failed`, `rescue missed` and `not committed`.

graft-m2b's sites ran `49672c75` after run 2. Run 3's site day put them on `0b482728`, and the site-off day leaves them
on that branch build with GC off. The next graft-m2b site day from main replaces it.

## Cost

| Run | Spend |
| --- | --- |
| 1 (`f229`) | $0.26 |
| 2 (`f229r`) | $0.25 |
| 3 (`f229s`) | $0.42 |
| **All three** | **$0.93 of the $1 stop** (graft-m2b today $2.34 at 19:53Z) |
| 4 (`f229t`, 2026-12-06) | $0.07 of its own $0.50 stop |
| 4b (`f229u`, 2026-12-06) | $0.23 of its $0.43 stop |
| 4c (`f229v`, 2026-12-06) | $0.19 of its $0.50 stop |
| 5 (`f229w`, 2026-12-06, the rescue) | $0.38 of its $0.50 stop (graft-m2b today $1.53 at 14:08Z) |
| 5b (`f229w2`, 2026-12-06, 6.4 on f229w) | $0.04 of its $0.25 stop (graft-m2b today $1.61 at 15:08Z) |
| 5c (`f229w3`, 2026-12-06, 6.4 with the fix) | $0.04 of its $0.25 stop (graft-m2b today $1.67 at 16:08Z) |

Leftover repositories on graft-m2b (GC rows, GC off): 65542 to 65544 (run 1), 65545 to 65547 (run 2) and 65548 to
65550 (run 3).
