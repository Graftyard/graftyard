# M7-WP15: BF-87's vault side, confirmation row on graft-m2b (vault11)

vault11 was the confirmation row for `vault-snapshot-turns`, run under the lead's GO (T-01a17bda). It started at 06:32:31Z from `851559a2`: main `d0e620c1` plus the `TO_HARD` harness commit and the record of the first start's abort (`tests/m7/raw/vault11-abort/ABORT.md`). It ran to its 09:32Z hard stop and logged `teardown done` at 09:42:04Z. The row repository `m2b/bf87h` (`repo:65567`) was new, with 30-minute GC windows. The vault bucket `graft-m2b-vault11` was new too. The vault's first pass ran at 07:22:04Z, and the try rule ran from that pass to teardown.

**Result: the try rule failed by the full count, so the confirmation row failed, and BF-87 doesn't close on vault11.** The lead ruled the method before the row ended: the full count over the whole window, with no re-windowing. `repo:65537`, `repo:65539` and `repo:65540` went exactly 10 passes untried in the vault's first lap (07:24:12 to 07:31:25Z). A later burst went further: from 08:31Z, 30 chains owed snapshots again, and 23 chains went 10 or more passes untried, the worst `repo:17629184` and `repo:17432576` at 16 (08:32 to 08:50Z). The worst network was `net:131296` at 10 (09:09 to 09:20Z). Clause 1 passes. The restore plan holds every chain, with none stuck.

- **The snapshot breaches have one shape: a burst of chains owing small snapshots.** While a pack waits, `SNAPSHOT_SLOTS` keeps snapshots to two at once. In the later burst, one of `repo:65536`'s two 2.43 GB copies held one of the two slots in every pass. So a pass finished 1 to 3 snapshot copies while it started 33 to 37 one-part packs. Six of the 38 working passes from 08:24Z had only the 5 s floor. A lap of 30 chains took 13 to 17 passes. `vault-snapshot-bursts` (branch `m7-vault-firstlap`) answers this.
- **Between the bursts the rotation held.** A lap that began with fewer than 15 chains owed took a median of 4 passes.
- **No invocation came near its budget.** The CPU median was 4.2 s and the max 12.4 s, at the vault's first pass.

Cost: **$1.71** for the restarted row (graft-m2b $1.70, the vault account $0.01), read at the sweep (`sweep.log`), against the $3.00 stop. The first start's aborted $0.06 is inside that figure, because the restart kept its spend start (06:07Z). `graft-m2b-vault11` stays under its five 35-day locks.

The row ran as the orb service `vault11`: `tests/m7/wp15/bf87v.sh` with `RUN=vault11 VAULT=graft-m2b-vault11 NAME=bf87h SNAP_REPOS=65567 TO_HARD=1`. Raw logs are in `tests/m7/raw/vault11/`, scrubbed of both accounts, the workers subdomain, home paths and the owner's token. The restore plan's 19 MB JSON is summarized in `restore-plan-summary.json`. `judge.py` computes clause 1 and the snapshot rotation's laps, and `trygap.py` (vault10's) computes the full count, both from the raw files there:

    cd tests/m7/raw/vault11
    python3 judge.py
    python3 trygap.py edge-reads.jsonl vlog-events.jsonl samples.jsonl 1796973724543 1796981604000
    python3 trygap.py edge-reads.jsonl vlog-events.jsonl samples.jsonl 1796974891745 1796981604000

## The clauses

The lead's rulings of 2026-12-11 for the confirmation row: the try rule by the full count over the whole window, and clause 1. The other clauses are reported as information.

| Clause | Result | Evidence |
| --- | --- | --- |
| Try rule, every owed turn tried within each 10 passes, 07:22:04Z to teardown: **the full count** (the lead's verdict) | **fail** | 119 working passes from 07:22:14 to 09:32:48Z, the last before the hard stop's teardown at 09:33:24Z (`trygap.json`). 178 turns. **The first lap:** `repo:65537`, `repo:65539` and `repo:65540` at exactly 10 (07:24:12 to 07:31:25Z). **The later burst:** 23 more chains at 10 or more, all from 08:27 to 09:06Z, the worst `repo:17629184` and `repo:17432576` at 16. **Networks:** `net:131296` at 10 (09:09:36 to 09:20:35Z), then `net:9043970` at 9. The table below lists every turn at 10 or more |
| The same from 07:41:31Z, the first working pass at or after 07:41Z (information, not a verdict) | worst 16 | 100 working passes (`trygap-0741.json`). The worst is the later burst's, as above, with `net:131296` at 10. This window drops only the first lap |
| 1. Every invocation finishes inside its budget | **pass** | 137 invocations from 07:22:04 to 09:37:08Z, every one `ok`, none `exceededCpu` or `exception` (`vlog-events.jsonl`, `vlog-final.json`). CPU median 4.2 s, max 12.37 s at 07:22:15Z, the vault's first pass with 20 feed objects (feed step 41 s). Two pass lines failed, both during the teardown, after the 09:33:24Z hard stop: \"a snapshot listing line that does not parse\" at 09:36:28Z, while `siteoff` (09:35:29 to 09:37:00Z) redeployed the sites, and \"batches?after=29949694.3: 503\" at 09:37:07Z. Both invocations ended `ok`. 15 passes found another's lease, and none was `lost` |
| 2. The backlog drains turn by turn (information) | not judged | The vault owed 86,033 copies at its last state read (09:30:34Z), up from 13,773 at 07:26Z, the same climb as vault10 (86,672). `repo:65567`'s chain owed no snapshot, and its network owed 6 packs and was copying run 115's 226 MB live pack at 8 parts. The feed's cursor on the chain was 118, past GC run 115, the row's last (`watch.jsonl`) |
| 3, 4 and 5 (information) | not judged | No read-back was run. The chain's `windows` were in `state/vault` from the 08:39:52Z state read. `strip` held 85 feed objects and 72 `stripped/` objects were written (`vaultoff.log`) |
| 6. The extras stay down | **pass** | `running` was 0 at all 102 watches, and the sweep found no shard container running (`sweep.log`) |
| Restore plan (teardown) | **holds every chain, none stuck** | 1,388 objects, 4,023 chains to the cutoff, 99 repositories, 15 from a snapshot (`restore-plan-summary.json`). `repo:65567` starts from its snapshot at 95 (first 96, index 118). `repo:65564`, stuck at entry 23 on vault9 and vault10 (F352), now starts from its snapshot at 99 (first 100, index 117), because the vault holds that snapshot. `repo:65566` starts from 93 (index 125) |

## Every turn at 10 or more passes, by the full count

Each turn's worst gap over the window, in working passes, with the passes where it began and ended (`trygap.json`).

| Turn | Passes | Worst gap |
| --- | --- | --- |
| `repo:17629184` | 16 | 08:33:37Z to 08:50:40Z |
| `repo:17432576` | 16 | 08:32:31Z to 08:49:35Z |
| `repo:9043969` | 14 | 08:48:47Z to 09:04:36Z |
| `repo:65554` | 14 | 08:36:32Z to 08:51:36Z |
| `repo:327700` | 14 | 08:47:32Z to 09:03:44Z |
| `repo:9043970` | 13 | 08:49:35Z to 09:04:36Z |
| `repo:9043968` | 13 | 08:48:47Z to 09:03:44Z |
| `repo:65565` | 13 | 08:42:45Z to 08:54:34Z |
| `repo:65562` | 13 | 08:41:57Z to 08:53:41Z |
| `repo:65561` | 13 | 08:41:57Z to 08:53:41Z |
| `repo:17432577` | 13 | 08:51:36Z to 09:06:42Z |
| `repo:17170432` | 13 | 08:51:36Z to 09:06:42Z |
| `repo:131406` | 13 | 08:30:34Z to 08:44:59Z |
| `repo:131396` | 13 | 08:27:37Z to 08:42:45Z |
| `repo:65566` | 12 | 08:43:41Z to 08:54:34Z |
| `repo:131410` | 12 | 08:47:32Z to 09:01:31Z |
| `repo:131408` | 12 | 08:31:36Z to 08:44:59Z |
| `repo:16318470` | 11 | 08:52:43Z to 09:05:38Z |
| `repo:16318466` | 11 | 08:52:43Z to 09:05:38Z |
| `repo:131392` | 11 | 08:46:50Z to 08:57:58Z |
| `net:131296` | 10 | 09:09:36Z to 09:20:35Z |
| `repo:65540` | 10 | 07:24:12Z to 07:31:25Z |
| `repo:65539` | 10 | 07:24:12Z to 07:31:25Z |
| `repo:65537` | 10 | 07:24:12Z to 07:31:25Z |
| `repo:131402` | 10 | 08:32:31Z to 08:43:41Z |
| `repo:131401` | 10 | 08:32:31Z to 08:43:41Z |
| `repo:131296` | 10 | 08:46:50Z to 08:56:04Z |

## Why the chains waited

From the samples (`samples.jsonl`, every 2 minutes), the edge's reads (`edge-reads.jsonl`) and the pass lines:

1. **Bursts of owed chains.** A new vault starts with every chain's snapshots owed: 22 to 32 chains at once in its first 20 minutes. From 08:05 to 08:11Z one chain was owed. Then the backfill and feed brought 30 at once again (08:31Z), and 17 to 31 stayed owed until 09:06Z. 78 turns were owed at the peak (08:50Z).
2. **Snapshots got few starts per pass.** While a pack waits, `SNAPSHOT_SLOTS` keeps snapshots to two at once. From 08:12Z, `repo:65536`'s 5762 and 6618 copies (2.43 GB each) took turns in one of the two slots under `vault-snapshot-big`. Packs, mostly one part, filled the other slots: a pass started 33 to 37 packs and finished 1 to 3 snapshot copies.
3. **Floor passes.** Six of the 38 working passes from 08:24Z had only the 5 s floor, after a feed or walk of 20 to 75 s, and each finished 1 or 2 snapshot copies.

So a lap of the snapshot rotation took about as many passes as there were chains owed divided by 2 or 3. In the first lap it was 10 and in the later burst 13 to 17 (`judge.json`: 33 laps that began with 15 or more chains owed, median 13, max 17; 68 that began with fewer, median 4).

`net:131296`'s 10 came from flight, not from where it sorts. Network turns sort by id, so 65541 to 65567 come before it, and from 09:09 to 09:20Z each pass read its owed networks in rotation order and went past it: it was owed throughout and read at no pass. Its next pack is 17.3 MB, so it needs a whole 8 MiB part of `FLIGHT_BYTES` (32 MiB, 4 parts). Every snapshot copy reserves a whole part too, however small its objects. In those passes a resumed `repo:65536` copy and one or two small snapshot copies held 2 to 3 parts, and from 09:09 to 09:14Z the resumed multi-part packs of `net:65565`, `net:9043970` and `net:17104896` held more. So when the rotation reached `net:131296`, less than a part was free, the copy loop started the one-part packs behind it, and the next pass's rotation began past the furthest turn started, so it skipped `net:131296` again. It was read again at 09:21:23Z [inference: from the edge's reads per pass and `state/vault`'s owed copies; the vault logs no skip]. The native fairness seeds missed this: they hold `FLIGHT_BYTES` with 256-byte parts, room for 131,072 parts where production has 4, so flight never stops a copy there. The confirmation row for the fix judges it.

## The day

| Step | At (UTC) | What happened |
| --- | --- | --- |
| First start | 06:07 to 06:19 | Aborted in its seed phase: `repo:65566`'s shard catch-up needs a pack GC deleted (F355; `tests/m7/raw/vault11-abort/ABORT.md`), $0.06 |
| State, image, export bucket, row repository | 06:32 to 06:33 | `m2b/bf87h` created as `repo:65567`; 30-minute GC windows |
| Site 1, ticks | 06:33 to 07:08 | |
| Edge, vault, site 2 | 07:12 to 07:15 | `vault init` on `graft-m2b-vault11` at 07:12:56Z; doomed inline entries pushed at 07:13Z |
| Vault's first pass | 07:22:04 | The try rule's window opens |
| First lap | 07:24 to 07:31 | Three chains at 10 |
| Later burst | 08:27 to 09:06 | 23 chains at 10 to 16 |
| `net:131296` | 09:09 to 09:20 | 10 |
| Hard stop | 09:33:24 | `STOP: hard stop`, teardown handed off |
| Teardown | 09:33 to 09:42:04 | Restore plan inside it, every step exit 0 |

## Teardown and read-back

The hard stop at 09:33:24Z handed the teardown to `row-teardown-vault11-1796981604`, which logged `teardown done` at 09:42:04Z. Every step exited 0.

The read-back at 09:41Z (`readback.log`) is clean:

- **Install:** scripts `graft-m2b-edge`, `-ops`, `-site-a`, `-b`, `-c` and `-tools-edge`, with the edge rolled back to `ce30b589` and its bindings the same as before the row (`revert.log`). Buckets: the three site pack buckets. The export bucket was emptied (488 objects) and deleted (`exportoff.log`). Queues: the three `prsync` queues. Sites a, b and c carry `GRAFTYARD_AUDIT` and `SHARD_INSTANCE` only. No shard container running.
- **Vault account:** no script (`graft-m2b-vault11` deleted, its cron cleared). Buckets `graft-m2b-vault` to `graft-m2b-vault11`. `graft-m2b-vault11` holds 4,804 objects at the vault's delete (`vaultoff.log`) under its five 35-day lock rules.
- **Repositories:** `m2b/bf87h` (`repo:65567`), `m2b/bf87g`, `m2b/bf87f` and `m2b/bf87e` stay on graft-m2b. `repo:65566` is left as F355's evidence.

## Next

`vault-snapshot-bursts` (branch `m7-vault-firstlap`) gives small snapshot copies a third slot and raises the copy floor to 7.5 s. It fails none of seeds 0 to 9,999 against main's 83, and it passes a named case built on this row's first lap. Its confirmation row goes to the lead with these results. Nothing runs before the lead's GO.
