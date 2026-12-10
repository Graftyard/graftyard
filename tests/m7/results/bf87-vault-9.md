# M7-WP15: BF-87's vault side, ninth rerun on graft-m2b (vault9)

vault9 ran on 2026-12-10 from 18:11:53Z to 22:42:37Z (`teardown done`) under the lead's GO (T-01a17bda). It followed the plan in `tests/m7/results/bf87-vault-9-plan.md`: the vault lease, a new row repository `m2b/bf87f` (`repo:65565`) created in the row, 30-minute GC windows, a $4.00 stop (the running stop was $3.79 after $0.21 of aborted starts) and a 23:11Z hard stop. The vault was `graft-m2b-vault9`, a new bucket made at 18:51:27Z. The vault Worker was redeployed twice during the row, each time on the lead's ruling: at 20:48:44Z with `vault-fill-carried-first` and `vault-copy-floor` (main `7891a27a`), and at 21:45:27Z with `vault-strip-once` (main `50f0d7b0`).

**Result: the try rule failed, so row 9 failed.** The lead fixed the judged window at 20:48:44Z to 22:48:44Z before the data came in, and from 20:49:16Z to 21:12:26Z, 33 networks went 10 to 12 passes without a copy tried. Every other clause passed on the lead's readings. The row repository's network reached 0 owed at 22:06:48Z, and no pass lost its state. The lead ended the row at 22:32:38Z, once the failing stretch could no longer change.

- **The try rule failed in the first 24 minutes after the first redeploy, then held.** From 21:13Z the worst gap was 6 passes, and from the 21:45:27Z redeploy it was 2. Those figures are evidence, not the verdict. The cause is below ("Why 20:49 to 21:12Z tried four copies a pass"): a queue of snapshot copies at the front of the rotation, with each pass's copy time at the 5 s floor. The hourly line at 21:51Z said the worst gap was 6. That figure counted passes from 21:08:44Z, not from 20:48:44Z, and it was wrong.
- **The strip loop cost most of the CPU, not the owed list.** From 19:28Z every pass read, stripped and hashed the same 73 objects (585 MB) again, because the 35-day lock refused their deletes. That pushed invocations to 28 s of their 30 s. `vault-strip-once` brought them back to about 4 s (`decisions/DECISIONS.md`, "`vault-strip-once`").
- **The restore plan keeps the row repository, but one other chain is stuck.** `repo:65565` restores from its snapshot at 95, and the plan's check that no chain anywhere is stuck is not met: `repo:65564`, from the aborted 17:39Z start, is stuck at entry 23 (F352).

Cost: **$2.49** for the row from 18:11Z: graft-m2b $2.45 and the vault account $0.04, read at `teardown done`. Add $0.21 for the two aborted starts, for **$2.70** against the $4.00 stop. `graft-m2b-vault9` stays under its 35-day locks.

The row ran as the orb service `vault9`: `tests/m7/wp15/bf87v.sh` with `RUN=vault9 VAULT=graft-m2b-vault9 NAME=bf87f HARD_MIN=300`. Raw logs are in `tests/m7/raw/vault9/`, scrubbed of both accounts, the workers subdomain, home paths and the owner's token. The restore plan's 19 MB JSON is summarized in `restore-plan-summary.json`. `judge.py` recomputes clause 1, clause 2's progress rule and the try rule from the raw files there.

## The clauses

The vault clauses are those in `tests/m7/results/bf87-vault-rerun-plan.md`, with clause 2's row-9 line as the lead approved it.

| Clause | Result | Evidence |
| --- | --- | --- |
| 1. Every invocation finishes inside its budget | **pass** | 217 invocations from 19:00:16 to 22:35:51Z, every one `ok`, none `exceededCpu` or `exception` (`invocations.json`, Workers Observability). Max CPU 27.98 s, at 21:11:07Z on the first redeploy's version. CPU median and max by version: `bb295df8` (to 20:48Z) 9.4 s and 24.2 s; `99768cbf` (20:48 to 21:45Z) 17.3 s and 28.0 s; `a2c59e23` (strip-once, from 21:45Z) 4.2 s and 23.1 s. The 23.1 s was its first pass, which filled `rewritten` once; after that, at most 7.5 s |
| 2. The backlog drains turn by turn (row 9's line) | **pass** | **The row network drains:** `repo:65565`'s network reached 0 owed at 22:06:48Z, after the 20:48:44Z redeploy and after GC run 99 (19:59:29Z), the row's last, by the lead's ruling. Run 99's live pack `01M9GRJMZT03ZFRXJHPQB890YK` (226,578,128 bytes, 28 parts) was copied from 22:01:29Z, resumed across passes, and stored whole. The other 16 owed copies were counted `missed` on 404s; the lead ruled they meet the clause (below). **No lost:** 217 pass lines, 49 `leased`, 0 `lost`. The progress rule (two invocations in a row with no copy completed and no offset moved) failed 6 times, all before 20:48:44Z (19:01 to 20:46Z), when passes started their copies with `copy_budget_ms=0`; `vault-copy-floor` fixed that, and it never happened after |
| Row 9's try rule: every owed network tried within each 10 passes, 20:48:44 to 22:48:44Z | **fail** | 81 working passes from 20:49:16 to 22:35:51Z. 36 turns were owed both at 21:10Z and at teardown (`owed-turns.json`); the edge's Workers Logs give 5,662 copy reads (`edge-reads.jsonl`). 33 turns went untried for 10 or more passes, all in 20:49:16 to 21:12:26Z: 26 for 12 passes (`net:131296`, `net:131382` to `net:131419`), 6 for 11 (`net:65542` to `net:65558`), and `net:17039360` for 10. Recorded beside the verdict: from 21:13Z the worst gap was 6 passes, and since the 21:45:27Z redeploy it was 2 |
| 3. A resumed copy matches the source | **pass** | 7 objects read back from the vault and from the install's pack buckets, same length and same SHA-256 (`readback3.jsonl`): both 2.43 GB snapshots of `repo:65536` (to 1436 and to 5540; 290 parts each, resumed over 9 and 15 samples), run 99's 226 MB pack, `repo:65564`'s 226 MB pack, and three 24 to 56 MB packs. Each was copied over more than one invocation (`vault-state.jsonl`, `copying`) |
| 4. The chain's GC state comes from the backfill | **pass for what the feed carried** | No backfill: the feed carried `repo:65565` from entry 1 to 99, so the clause's backfill case did not arise. `state/vault` holds the chain's `windows` (cruft 1,800,000, ref_log 600,000, consumed 300,000, every 1,800,000), and `deferred` never named it. The 31 doomed entries were never `inlined` rows, because the feed carried them already stripped (clause 5); they went straight into `strip` with their gone clocks. `inlined` holds 90, 93 and 95, which later runs had not yet covered |
| 5. The strip | **pass on the row repository** | The clause: "The vault's probes see the entries endpoint's 410 `INLINE_GONE`. A window later (10 minutes, under test-faults), `stripped/feed/...` holds those 10 entries as `STRIPPED_ROW` rows and every other row byte for byte. `restore plan` on the vault starts the chain from a snapshot past them, or reports it stuck. **Fail:** a stripped copy before the confirming probe, a row other than those 10 changed, or no stripped copy." Here the doomed entries are 31 (`push.jsonl`), in 10 feed objects. Their gone clocks start 20:26:16 to 20:35:16Z, each confirmed by a probe 600 s later (20:37:16 to 20:46:16Z), and their stripped copies were written from 20:58:13Z, after the confirming probes. All 31 are `STRIPPED_ROW` rows in `stripped/feed/...`, and every other row is byte for byte (`strip5.jsonl`). `restore plan` starts `repo:65565` from its snapshot at 95, first index 96, not stuck. **Nuance:** the feed carried those 31 entries already as `STRIPPED_ROW` rows, because the install's inline GC ran (20:25 to 20:34Z) before the feed's round reached them. So each stripped copy is byte-identical to its original, and the vault never held those rows whole. **The whole-plan check, "none stuck anywhere", is not met:** `repo:65564` is stuck at entry 23 (below, F352) |
| 6. The extras stay down | **pass** | `running` and `high` were 0 at every one of 148 samples. The sweep at teardown found no shard container running (`sweep.log`) |

## The lead's ruling on the 16 missed copies

Clause 2 counts a copy missed on a 404 only where the edge's Workers Logs show the install had deleted that pack. The lead ruled (2026-12-10, about 22:15Z) that the 16 misses of `repo:65565`'s network meet it, on the standard used for vault9's earlier 404s:

- All 16 were made before run 99: pushes from 18:12 to 19:28Z, by their pack ids' times.
- None is in sites a, b or c, as a pack object or as a committed marker. `pack/65565/` holds only the GC runs' outputs.
- The site-a sweep logged deletes on network 65565: 118 at 19:49:24Z and 55 at 20:32:22Z (`sweep {...}`, `swept[].kinds.deletes`).
- No read of network 65565 answered 404 before 20:27Z.
- A restore of the chain starts from run 99's outputs, and the vault holds the live pack whole, so nothing a restore needs is missing.

The caveat is F351: the sweep logs counts per network, not pack ids, so no log line ties a given 404 to a given delete.

**Why the misses happened.** The vault first tried those pushes at 20:27Z. By then the 30-minute cruft windows had let GC take them. That is the fill queue's delay, which `vault-fill-carried-first` fixed: until the 20:48:44Z redeploy, the row chain's fills waited behind about 3,600 walk fills. It was harmless here only because GC's run 99 superseded the pushes.

## Why the strip loop took the CPU

From 19:28Z every pass spent 20 to 94 s in the strip step, and invocation CPU rose from 5 to 7 s to 20 to 28 s. The owed list grew over the same hours, so the owed list looked like the cause, and it wasn't.

A native pass over the live 17.6 MB `state/vault` (85,968 owed copies) with a stub host takes 348 ms: decode 117 ms, encode 93 ms, and two state writes. The same pass with the real strip set and its 73 objects takes 10.8 s: `strip_object` 8.0 s and SHA-256 3.9 s over 585 MB. The objects were all ready to strip (`held_whole` fell to 0 at 20:31Z), each stripped copy was already there, and the 35-day lock refused every original's delete. So every pass read, stripped, hashed and put all 73 again, and deleted none. At 150k owed the state is 30.7 MB, with decode at 209 ms and encode at 168 ms, so F350's hex checksums are not needed for CPU.

`vault-strip-once` records each object whose stripped copy a pass wrote, and a later pass only retries the delete. After the redeploy, the strip step fell to 7 s and invocation CPU to a 4.2 s median. In product the window is `RESTORE_WINDOW`, which equals `LOCK_DAYS`, so an object's lock has run out by the time it is ready. Test-faults windows and the refused delete exposed the loop.

## Why 20:49 to 21:12Z tried four copies a pass

From 20:52 to 21:12Z the vault's passes tried 4 to 13 copies each (4 in 8 of the 12), at `copy_budget_ms` 5,000 to 5,492 (the floor), with 1 to 7 snapshots stored per pass. Each pass took about 120 s from the one before. The feed step took 13 to 27 s for 5 to 13 objects. Owed networks went 10 to 12 passes untried. The edge's reads show what each pass did with its copies (`edge-reads.jsonl`, the `from=0` reads that start a copy):

1. **At 20:52Z the rotation reached the snapshot turns.** `state/vault` at 21:10Z held 69 owed snapshot copies over 21 chains, and `copy_turn` was at `repo:16318470`, one of them. From 20:54:31 to 21:11:07Z every pass started only snapshot copies of 2 or 3 chains, plus the 2.43 GB `repo:65536` snapshot it resumed: `repo:65543`, `65546`, `65548` and `65549`, then `65551` to `65554`, `131296`, `131392`, `131396` and so on through `17432577`. Each started copy lists the chain's snapshots and reads two objects, core and metadata, one after the other.
2. **The copy time was the floor.** The feed had already used the 20 s budget (median 16.6 s), so each pass's copies got `COPY_FLOOR_MS`, 5 s.
3. **The flight cap allowed 4 snapshot copies at once.** A snapshot copy reserves one part, 8 MiB, against `FLIGHT_BYTES`, 32 MiB (`workers/vault/src/lib.rs`, the copy loop's `held`), so at most 4 run together, below `COPY_PARALLEL`'s 6. The resumed 2.43 GB copy held one of the 4 for the whole pass. Each of the other 3 lists its chain's snapshots and copies its objects one after another. They completed (the pass lines show `snapshots=3`), but none ended inside the 5 s, and the loop starts no copy once the time is up, so no further copy started [inference: the pass line has no per-copy times; the edge's reads show each pass's three `from=0` starts and no others]. A slot held by a snapshot also blocks the packs queued behind it, since the loop waits on the queue's front. That's why 8 of the 12 passes tried exactly 4: the resumed one plus 3 new snapshot turns.
4. **So a network waited behind about 21 snapshot turns at 3 a pass.** That's 7 passes for the snapshot chains alone, plus the pack turns around them: 10 to 12 passes. At 21:12:26Z the rotation left the snapshot chains, and the next two passes tried 17 and 33 copies, about one per network.

Measured hypotheses, and what the data says about each:

- **"The strip loop's I/O competed with the feed's reads."** Not shown. Feed time per object fell from a 1.92 s median before 21:13Z to 1.22 s from 21:13Z, while the strip step's median stayed at 48 to 53 s across both stretches until strip-once. So the feed's slowness before 21:13Z did not track the strip step [inference]. What the strip step did do was make each pass about 120 s, so the cron's next invocation found the lease held (13 `leased` passes in 20:48 to 21:13Z, 0 after strip-once). That halved the passes per hour. The try rule counts passes, not minutes, so this changed the minutes a gap took, not its length in passes.
- **"The redeploy's first fills ran long."** No. The walk and fill step (`step_ms` field 3) was 0 in every pass from 20:52 to 21:11Z, and 2.0 s in the 20:49:16Z pass.
- **The feed's 13 to 27 s.** 5 to 13 objects a pass at 1.9 s each, against 1.1 s after strip-once. I did not measure why each object was slower before 21:13Z; Workers Logs keep no per-object time [unverified].

**Do the merged fixes cover it?** No, not for a new vault. After 21:45:27Z only about 4 snapshot chains were owed, not 21, and the worst try gap was 2. But neither `vault-copy-floor` nor `vault-strip-once` changes the two limits above: 4 snapshot copies in flight, and a 5 s floor when the feed runs long. A new vault starts with every chain's snapshots owed, as vault9 did (69 over 21 chains at 21:10Z), so vault10 can meet the same queue in its first hours. The lead has fixed vault10's try rule to run from its first pass, so this needs a fix or a measured argument before vault10 [inference: not reproduced natively yet].

## The day

| Step | At (UTC) | What happened |
| --- | --- | --- |
| Aborted starts | 17:32 and 17:39 | Two starts stopped before the vault; $0.21; `m2b/bf87e` (`repo:65564`) left in place |
| State, image, export bucket, row repository | 18:11 to 18:13 | `m2b/bf87f` created as `repo:65565`; 30-minute GC windows |
| Edge, vault | 18:48 to 18:52 | `vault init` on `graft-m2b-vault9` (bucket made 18:51:27Z) |
| Pushes, cut, ticks | 18:53 to 19:45 | 31 doomed inline entries (31 to 71); GC run 99 at 19:59:29Z, the row's last |
| First redeploy | 20:48:44 | `vault-fill-carried-first`, `vault-copy-floor` |
| Ruling, CPU split | 21:15 to 21:40 | Clause 2 judged against run 99; the strip loop found as the CPU's cause |
| Second redeploy | 21:45:27 | `vault-strip-once`; invocations at about 4 s CPU |
| Row network at 0 owed | 22:06:48 | Run 99's live pack stored whole |
| End | 22:32:38 to 22:42:37 | Ended on the lead's ruling (a); teardown through the hand-off |

## Teardown and read-back

`amp orb service stop vault9` at 22:32:38Z handed the teardown to `row-teardown-vault9-1796941958`, which ran it outside the service's group (`tests/m7/wp15/teardown.sh`) and logged `teardown done` at 22:42:37Z. Every step exited 0. The restore plan ran inside the teardown (1,696 objects, 4,020 chains, 1 stuck).

The read-back at 22:42Z (`readback.log`) is clean:

- **Install:** scripts `graft-m2b-edge`, `-ops`, `-site-a`, `-b`, `-c` and `-tools-edge`, with the edge back on `ce30b589`. Buckets: the three site pack buckets; the export bucket is emptied (715 objects) and deleted. Queues: the three `prsync` queues. Sites a, b and c carry `GRAFTYARD_AUDIT` and `SHARD_INSTANCE` only. No shard container running.
- **Vault account:** no script. Buckets `graft-m2b-vault` to `graft-m2b-vault9`, all locked. `graft-m2b-vault9` has its five 35-day lock rules.
- **Repositories:** `m2b/bf87f` (`repo:65565`) and `m2b/bf87e` (`repo:65564`) stay on graft-m2b.

## vault10

Not started. Ben's decision (`FRAME.md`, 2026-12-10): BF-62 starts first, then vault10. Its plan goes to the lead before any spend.
