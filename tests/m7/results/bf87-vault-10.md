# M7-WP15: BF-87's vault side, tenth rerun on graft-m2b (vault10)

vault10 ran on 2026-12-11 from 01:20:13Z to 04:52:14Z (`teardown done`), under the lead's GO (T-01a17bda) and from main `f83be8fa` (`vault-snapshot-slots`). The row repository `m2b/bf87g` (`repo:65566`) was new, with 30-minute GC windows and a $4.00 stop. The vault bucket `graft-m2b-vault10` was new too. The vault's first pass ran at 02:07:58Z. The lead's try rule ran from that pass to teardown. The lead ended the row at 04:39:56Z, once every other clause had its answer.

**Result: the try rule failed by the full count, so row 10 failed, and BF-87 doesn't close on vault10.** The lead ruled the verdict method before teardown: the worst gap any turn reached at any point in the window, recomputed from the edge's raw reads. By that count, 27 snapshot chains went 10 or more passes untried, the worst `repo:17694720` at 62. The worst network went 8. vault9's fixed method, which looks only at turns owed at both ends of the window, gives a worst of 9 and so meets the rule. On the lead's ruling the row reads **"met by the fixed method; FAILED by the full count"**. Clauses 1, 2, 3, 4 and 6 pass. Clause 5 passes for 16 of the row repository's 34 doomed entries. The other 18 sit in three feed objects that the strip still holds back for other chains' rows.

- **The try rule failed on the snapshot rotation, not the packs.** From 03:09Z, single-part snapshot chains with high ids went untried while the copies sat behind packs and two large `repo:65536` copies. One rotation ran over both kinds, and every network's turn sorts before every chain's. So each lap that ended on its budget started only the lowest chain ids. `vault-snapshot-big` (main `9d4513ff`, built during the row) fixes one cause. `vault-snapshot-turns` (branch `m7-vault-snapturn`) fixes the rotation and a fourth path that a randomized test found.
- **No invocation came near its budget.** The CPU median was 4.5 s and the max 14.3 s, against vault9's 28.0 s, with `vault-strip-once` in place from the start.
- **The restore plan holds the row repository, and `repo:65564` is still stuck** at entry 23, as on vault9 (F352).

Cost: **$2.01** for the row (graft-m2b $2.00, the vault account $0.01), read at the sweep (`sweep.log`), against the $4.00 stop. `graft-m2b-vault10` stays under its five 35-day locks.

The row ran as the orb service `vault10`: `tests/m7/wp15/bf87v.sh` with `RUN=vault10 VAULT=graft-m2b-vault10 NAME=bf87g SNAP_REPOS=65566`. Raw logs are in `tests/m7/raw/vault10/`, scrubbed of both accounts, the workers subdomain, home paths and the owner's token. The restore plan's 19 MB JSON is summarized in `restore-plan-summary.json`. `judge.py` recomputes clause 1 and the fixed method, and `trygap.py` recomputes the full count, both from the raw files there:

    cd tests/m7/raw/vault10
    python3 judge.py
    python3 trygap.py edge-reads.jsonl vlog-events.jsonl samples.jsonl 1796954878494

## The clauses

The vault clauses are those in `tests/m7/results/bf87-vault-rerun-plan.md`, with row 9's line for clause 2 and the lead's rulings of 2026-12-11 on the try rule's window and method.

| Clause | Result | Evidence |
| --- | --- | --- |
| 1. Every invocation finishes inside its budget | **pass** | 159 invocations from 02:07:58 to 04:45:08Z, every one `ok`, none `exceededCpu` or `exception` (`vlog-events.jsonl`, `vlog-final.json`). CPU median 4.5 s, max 14.33 s at 02:10:30Z, the vault's third invocation. The last pass line, "vault pass failed: batches?after=29949403.2: 503" at 04:45:07Z, came after `siteoff` (04:44:04Z) began turning the sites' export off. The invocation itself ended `ok`, and its state write was kept |
| 2. The backlog drains turn by turn (row 9's line) | **pass** | **The row network drains:** a fresh read of `state/vault` at 04:39Z shows `repo:65566`'s network at 0 owed and 0 copying, with no backfill. The feed's cursor on the chain is 96, past GC run 96 at 03:02:53Z, the row's last (`watch.jsonl`). Run 96's live pack `pack/65566/01M9HGSVX0KQ572WK9FD6D7RTQ.pack` (226,578,410 bytes) was read from 04:10:16Z over five passes and stored whole (clause 3). The network's other 48 reads, the first at 03:29:10Z, answered 404 and their copies counted `missed`. The vault first read the network 26 minutes after run 96, so every 404 came after the run that superseded those packs. Judge them on vault9's standard, with F351's caveat that the sweep logs counts, not pack ids; I did not repeat vault9's site listings. **No lost:** 159 pass lines, 19 `leased`, 0 `lost`. **Progress:** no two working passes in a row with nothing tried and nothing completed |
| Row 10's try rule, every owed turn tried within each 10 passes, 02:07:58Z to teardown: **the full count** (the lead's verdict) | **fail** | 140 working passes from 02:08:29 to 04:45:07Z. `trygap.py` counts each turn's gap over the passes where a sample shows it owed, restarting at any pass that tried it and at any pass that started every owed turn (`trygap.json`). 176 turns. The worst snapshot chain is `repo:17694720` at 62 passes (03:21:28 to 04:30:32Z). 27 snapshot chains reached 10 or more, all in 02:10 to 04:30Z. The worst network is `net:9043970` at 8. The table below lists every turn at 8 or more |
| The same, by **vault9's fixed method** | meets (worst 9) | The 21 turns owed both at 02:24:08Z, the first full state read after the first pass, and at 04:38:34Z (`owed-turns.json`), attributed by the edge's reads against 139 working passes (`judge.py`, `judge.json`). Worst: `net:65551`, `net:65545` and `net:65542` at 9 passes each, then `net:131404` at 6. The method doesn't count a turn that was owed and then cleared inside the window, which is every snapshot chain above |
| 3. A resumed copy matches the source | **pass** | 4 objects read back from the vault and from the install's pack buckets, same length and same SHA-256 (`readback3.jsonl`): `repo:65536`'s 2.43 GB snapshot at 5762 (2,428,467,134 bytes, 290 parts, from site b), run 96's 226 MB pack (four resumed reads), and the packs `pack/131296/…` (53 MB) and `pack/9043970/…` (44.7 MB). Each was copied over more than one invocation. All three of `repo:65536`'s 2.43 GB snapshots (at 1436, 5540 and 5762) are stored. A fourth, at 6618, was at 187 of 290 parts at teardown |
| 4. The chain's GC state comes from the backfill | **pass** | `repo:65566`'s backfill ran from 02:23Z (`next` 1) and was done by the 03:29Z state read (`vault-state.jsonl`). From 03:37Z `state/vault` holds the chain's `windows` (cruft 1,800,000, ref_log 600,000, consumed 300,000, every 1,800,000), and `deferred` names no chain. The 34 doomed entries reached `strip` with gone clocks, because the feed carried them already as `STRIPPED_ROW` rows (clause 5). `inlined` holds 85, 87 and 92, which no later run covered |
| 5. The strip | **pass for 16 of 34 entries; 18 held back** | The doomed entries are 34 (`push.jsonl`: 25, 27 to 47, 49, 50 and 58 to 67), in 9 feed objects. All 34 are in `strip`. **16 are stripped.** Their 6 objects (`000029949333/0`, `333/2`, `334/1`, `336/0`, `336/2` and `337/1`) have gone clocks from 03:32:58 to 03:37:58Z. Each is confirmed by a probe 600 s or more later (03:43:58 to 03:47:58Z), and each stripped copy was first listed at 03:52:49Z, after its probe (`row.log`). Each `stripped/feed/…` object is byte-identical to its `feed/…` original: same length and `cmp` equal, read from the bucket after teardown. As on vault9, the feed already carried those rows as `STRIPPED_ROW` (byte `ff`), and the other rows as whole. **18 are not stripped.** Their 3 objects, `000029949334/2` (entries 29 to 32), `337/0` (38 and 39) and `338/0` (49, 50 and 58 to 67), have no `stripped/` copy. Each also holds `inlined` rows of another chain: `repo:65564` 28 to 44 and 47 to 48, and `repo:65565` 90, 93 and 95. The strip waits until a GC run covers every inlined row in an object, and none did. Their probe clocks never moved past `gone` (`probed` = `gone`), because a probe only runs on an entry whose object can be stripped (`workers/vault/src/lib.rs`, the strip step). No stripped copy came before a confirming probe, and no other row changed. **The restore plan** starts `repo:65566` from its snapshot at 93, first index 94, index 96, not stuck. **The whole-plan check, "none stuck anywhere", is not met:** `repo:65564` is stuck at entry 23 (F352) |
| 6. The extras stay down | **pass** | `running` was 0 at 109 of 110 watches. The exception was 02:34:41Z, with `running=3 high=1`, cleared by the next watch at 02:36:01Z. The sweep at teardown found no shard container running (`sweep.log`) |

## Every turn at 8 or more passes, by the full count

Each turn's worst gap over the window, in working passes, with the passes where it began and ended (`trygap.json`). All but one are snapshot chains.

| Turn | Passes | Worst gap |
| --- | --- | --- |
| `repo:17694720` | 62 | 03:21:28Z to 04:30:32Z |
| `repo:17629186` | 61 | 03:21:28Z to 04:29:36Z |
| `repo:17629185` | 60 | 03:21:28Z to 04:28:30Z |
| `repo:17301504` | 55 | 03:17:30Z to 04:17:34Z |
| `repo:17235968` | 55 | 03:15:54Z to 04:15:37Z |
| `repo:17629184` | 54 | 03:19:28Z to 04:18:26Z |
| `repo:17432576` | 53 | 03:19:28Z to 04:17:34Z |
| `repo:17235969` | 53 | 03:17:30Z to 04:15:37Z |
| `repo:327700` | 42 | 03:11:27Z to 03:56:31Z |
| `repo:131417` | 42 | 03:11:27Z to 03:56:31Z |
| `repo:9043969` | 40 | 03:13:26Z to 03:56:31Z |
| `repo:9043968` | 40 | 03:13:26Z to 03:56:31Z |
| `repo:16318464` | 40 | 03:13:26Z to 03:56:31Z |
| `repo:9043970` | 38 | 03:15:54Z to 03:56:31Z |
| `repo:17104896` | 38 | 03:15:54Z to 03:56:31Z |
| `repo:17039360` | 38 | 03:15:54Z to 03:56:31Z |
| `repo:17694721` | 35 | 03:52:25Z to 04:30:32Z |
| `repo:17432577` | 27 | 03:49:28Z to 04:17:34Z |
| `repo:17563648` | 26 | 03:50:28Z to 04:17:34Z |
| `repo:131416` | 26 | 03:23:25Z to 03:52:25Z |
| `repo:17170432` | 16 | 03:59:48Z to 04:15:37Z |
| `repo:131406` | 16 | 03:23:25Z to 03:39:43Z |
| `repo:131408` | 15 | 03:25:25Z to 03:40:44Z |
| `repo:65538` | 14 | 02:10:30Z to 02:25:29Z |
| `repo:131415` | 13 | 03:09:29Z to 03:21:28Z |
| `repo:131410` | 11 | 03:34:14Z to 03:46:34Z |
| `repo:131396` | 11 | 03:27:32Z to 03:38:31Z |
| `net:9043970` | 8 | 03:15:54Z to 03:22:26Z |
| `repo:16318469` | 8 | 03:49:28Z to 03:56:31Z |
| `repo:16318465` | 8 | 03:49:28Z to 03:56:31Z |

An earlier count during the row, `gap.py`'s worst of 3 at 03:50Z, was wrong. It treated a pass that ended `copy_stop=turns` as one that tried every owed turn. That holds only while 40 or fewer turns are owed, and 62 to 82 were owed then. `trygap.py` applies that limit.

## Why the snapshot chains waited

From the samples (`samples.jsonl`, every 2 minutes), the edge's reads (`edge-reads.jsonl`) and the pass lines:

1. **The large copies took both snapshot slots.** `repo:65536` owed three 2.43 GB snapshots. The 1436 and 5540 copies held both slots from 02:52 to 02:57Z, and the 5540 and 5762 copies from 03:05Z (`overlap.md`). While a pack waits in a pass's queue, `SNAPSHOT_SLOTS` (2) caps the snapshots running, so no third snapshot could start in a pass that ended with packs queued. `vault-snapshot-big` fixes this.
2. **The passes ended on their budget.** Owed turns rose from 26 (03:05Z) to 62 (03:20Z) and stayed at 36 to 82 until about 04:30Z. From 03:21Z, 61 of 73 passes ended `copy_stop=budget`, 18 of them at the 5 s floor, with a median of 26 copies tried a pass.
3. **One rotation over both kinds of turn.** `in_turns` takes owed turns in order from `copy_turn`, and every network's turn sorts before every chain's. A pass that started a snapshot or two at the front of the chain turns, then packs past them, moved `copy_turn` past those packs. The next pass then wrapped round to the lowest chain ids again. So the high chain ids (`repo:16318464` and up) stayed untried until the owed packs ran out, from about 03:56Z for some and 04:15 to 04:30Z for the rest. `vault-snapshot-turns` gives snapshots their own rotation (`decisions/DECISIONS.md`).

Neither the rotation nor the slots showed in vault9, where about 21 snapshot chains were owed with few packs at once.

## A harness bug: the incremental restore plan never ran

`bf87v.sh`, with `SNAP_REPOS` set, starts a restore plan beside the loop once the row repository's copies are at 0. It tested for a plan in flight with `! kill -0 "${PLANNER:-0}"`. Before the first plan, `PLANNER` is empty, and `kill -0 0` signals the script's own process group and succeeds. So the test always read "a plan is running", and no plan started. That is why the row didn't end on the plan and needed the lead's hand-off. The teardown's own plan ran (04:44:02Z: 2,227 objects, 4,021 chains, 1 stuck). The test now checks for an empty `PLANNER` first.

## The day

| Step | At (UTC) | What happened |
| --- | --- | --- |
| State, image, export bucket, row repository | 01:20 to 01:22 | `m2b/bf87g` created as `repo:65566`; 30-minute GC windows |
| Site 1, ticks | 01:20 to 01:54 | GC ticks 1 to 26 |
| Edge, vault, site 2 | 01:54 to 01:59 | `vault init` on `graft-m2b-vault10`; 34 doomed inline entries pushed at 01:57Z |
| Vault's first pass | 02:07:58 | The try rule's window opens |
| Cut, GC runs | 02:09 to 03:02 | Runs 86 (02:31:41Z) and 96 (03:02:53Z), the row's last |
| Two large copies hold both slots | 02:52 to 02:57, from 03:05 | `overlap.md` |
| Strip | 03:52:49 | 16 entries' objects stripped |
| Row network's live pack stored | 04:10 to 04:14 | Run 96's 226 MB pack, five passes |
| End | 04:39:56 to 04:52:14 | Ended on the lead's ruling; teardown through the hand-off |

## Teardown and read-back

The service's stop at 04:39:56Z handed the teardown to `row-teardown-vault10-1796963995`, which logged `teardown done` at 04:52:14Z. Every step exited 0. The restore plan ran inside the teardown.

The read-back at 04:51Z (`readback.log`) is clean:

- **Install:** scripts `graft-m2b-edge`, `-ops`, `-site-a`, `-b`, `-c` and `-tools-edge`, with the edge rolled back to `ce30b589` and its bindings the same as before the row (`revert.log`). Buckets: the three site pack buckets. The export bucket was emptied (530 objects) and deleted (`exportoff.log`). Queues: the three `prsync` queues. Sites a, b and c carry `GRAFTYARD_AUDIT` and `SHARD_INSTANCE` only. No shard container running.
- **Vault account:** no script (`graft-m2b-vault10` deleted, its cron cleared). Buckets `graft-m2b-vault` to `graft-m2b-vault10`. `graft-m2b-vault10` holds 5,299 objects at the vault's delete (`vaultoff.log`) under its five 35-day lock rules. The read-back's line for them is labelled "vault2 lock" by the harness, but it reads `$VAULT`.
- **Repositories:** `m2b/bf87g` (`repo:65566`), `m2b/bf87f` and `m2b/bf87e` stay on graft-m2b.

## Confirmation row

BF-87's vault side now waits on a short confirmation row from the merged `vault-snapshot-turns`, judged on the try rule by the full count and on clause 1. Its plan goes to the lead with these results. Nothing runs before the lead's GO.
