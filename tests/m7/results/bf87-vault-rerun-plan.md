# M7-WP15: BF-87's vault side, rerun (plan, 2026-12-08)

This rerun takes BF-87's vault clauses again with F241 and F242 built. It runs on `graft-m2b` with a new vault and a
new row repository, and it stops at $2 for the row, measured as BF-87 measured it. It needs the lead's GO, and it runs
only after the F241 and F242 branch has merged with vaultbed, edgeboot and plant372 passing. **Nothing below runs
without the GO.**

BF-87's first run (`tests/m7/results/bf87.md`) passed the install side and failed the vault side. Two vault bugs caused
the failure, and both are now fixed at $0:

- **F241.** The feed first carried `repo:65560` past its `GcEvent::Start`, so the chain's inline entries were never
  tracked.
- **F242.** Every invocation ended `exceededCpu` on graft-m2b's backlog of 37,011 copies (13.8 GB of packs and seven
  2.43 GB snapshots), and no copy finished.

The rerun has to reproduce both conditions on purpose, so a pass shows each fix working.

## The second rerun, after F339 (2026-12-09)

The first rerun (`tests/m7/results/bf87-vault.md`) passed clause 1, then a backfill page crossing a collected inline
entry answered 410 and the vault dropped the chain's GC state (F339). The lead's GO of 2026-12-09 covers a second run
of the same plan once F339 merges with vaultbed and edgeboot passing, with a $2 stop. It changes only these:

- **Run and names.** `RUN=bf87w`, a new row repository `m2b/bf87c` and a new vault `graft-m2b-vault3`, so the state
  and the bucket start empty, as F242's case needs. `bf87v.sh` takes them as `RUN`, `NAME` and `VAULT`, and refuses to
  start once its `row.log` records a teardown.
- **The CLI.** `target/release/graftyard` is rebuilt from the merged tree before the row, and `vault init`'s lock read
  must list five prefixes, `stripped/` among them, before the row goes on.
- **What the vault reads.** The backfill asks `stripped=1`, so the seed's collected inline entries come stripped and
  the chain keeps its windows; clauses 4 and 5 read as before. The pass line's `tried=`, `tried_packs=`, `held=`,
  `copy_budget_ms=` and `copy_stop=` say what each pass did with its copies, for clauses 2 and 3.

## What has to be true for each fix to be tested

**F241: the feed first carries the row chain past its `Start`.** BF-87 hit this by accident: the chain existed
before the feed. The rerun makes it happen on purpose by splitting the first site day in two. Site 1 turns GC on for
the new row repository, with the feed still off, so the chain records `Windows` and `Start` and takes its first
pushes. Site 1b then turns the feed on, so the feed's first object for the chain starts past `Start`. The vault starts
after site 1b and owes the chain a backfill that holds `Start`.

**F242: the vault starts on graft-m2b's whole history.** The new vault's first passes owe every pack and snapshot the
install has ever named: the same backlog that stopped BF-87, plus whatever has been added since. Nothing is trimmed,
because the backlog is the test.

## Where

- **Install:** `graft-m2b`, with its three sites, its edge and its git shard image as they stand after the merge. A
  site day or an edge day runs from the merged tree, because the edge's export routes change in F242 (the ranged
  pack read and the snapshot list and object reads).
- **Row repository:** `m2b/bf87b`, a new repository, with `GRAFTYARD_GC_CHAINS` set to its id only.
- **Vault:** a new vault, `graft-m2b-vault2`, on the vault account: bucket and Worker, from `graftyard vault init`
  with the test-faults vault build of the merged tree, signed by graft-m2b's release key.
  - **Why a new bucket:** BF-87's bucket `graft-m2b-vault` stays under its locks until 2027-01-12. A fresh state also
    makes the vault start from nothing, which is the F242 case.
- **Scripts:** `tests/m7/wp15/bf87row.sh` with `ROW_REPO`, `VAULT=graft-m2b-vault2` and one new step, `site1b`, and
  `tests/m7/wp15/bf87.mjs` for the row phases (`NAME=bf87b`).

## The old networks' shards stay down

On BF-87, site a's sweeps and fold audit woke the git shards of the old networks 65541 to 65558 while GC was on. At
14:40Z thirteen were running, about $0.5 of the row's $1.26, and they were torn down by hand twice. The rerun keeps them
down from its first minute.

The `reaper` orb service runs `KEEP_NETS=<bf87b's network> bash tests/fanout/reaper.sh --all-nets` for the whole row.
Every 60 s it calls `tests/fanout/teardown.py`, which tears down any running shard of every graft-m2b network but the
row's and logs each teardown to `tests/fanout/raw/reaper.log`. So the row repository's shard keeps running, as on
BF-87, and pool shards are left as they are. The vault's reads need no shard: the edge serves packs, snapshots and
entries from R2 and the members, never from a git shard. The watch loop also records `running` each minute, the count of
graft-m2b's running shard containers. The row stops if that count stays above 2 for 5 minutes (the row network's shard,
plus one that the reaper has not yet reached).

## Days and row

| Step | What happens |
| --- | --- |
| state, image | as BF-87: read back, and the image rebuilt only if `containers/` changed |
| reaper on | the orb service starts and runs until teardown |
| exportbucket | `graft-m2b-export` created again |
| site 1 | `GRAFTYARD_GC=1`, `GRAFTYARD_ROLLUP=1`, `GRAFTYARD_INLINE_GC=1`, `GRAFTYARD_GC_CHAINS=<bf87b>`; **no export bucket** |
| seed | `m2b/bf87b` created; `windows` (every window 10 min, consumed 5 min, a run every 2 min); `started`; three one-file pushes on `main` |
| site 1b | the same variables plus `--export-bucket graft-m2b-export`: the feed starts, past the chain's `Start` |
| edge | the merged tree with `EXPORT`, as BF-87's edge day |
| vault | `vaultrel`, then `vault` (`graftyard vault init`, a 2-day token, a pull cron every minute) |
| push, cut | 10 pushes of 10 random 2 KiB blobs on `doomed`, each riding inline, then `doomed` force-pushed away |
| site 2 | `GRAFTYARD_GC_EXPIRE=1` |
| watch | every minute until the end clauses below hold, or a stop |
| site off, revert, vault off, export off, sweep | as BF-87's teardown; the reaper stops last |

## Clauses

The install-side clauses are BF-87's, on `m2b/bf87b`, and they are expected to pass as they did on the first run. The
vault side has six clauses:

1. **Every invocation finishes inside its budget.** In Workers Logs, no `graft-m2b-vault2` invocation ends
   `exceededCpu` or `exception` from the vault's first pass to teardown. **Fail:** any invocation that does.
2. **The backlog drains turn by turn.** Each invocation's pass line shows `owed=` falling, or a copy suspended with its
   offset ahead of where it was. The row's own copies reach 0 owed with every one stored or counted `missed`: the
   `SNAP_REPOS` chains' snapshot copies and the packs of the row repositories' networks, taken through the normal
   turns. A missed copy also logs its reason: 404, 410 or a failed check. The whole install's drain is recorded as
   numbers, not judged: copies per invocation against vault6's median of 28, and the drain time that rate projects.
   **Fail:** two invocations in a row with no copy completed and no offset moved, anywhere in the backlog, or any of
   the row's own copies still owed at the end.

   The lead scoped "owed reaches 0" to the row's copies on 2026-12-10 for vault7. A new vault owes graft-m2b's whole
   history, about 87,000 copies, and vault6 copied about 1,600 an hour, so no row of a few hours can drain it, and a
   larger `COPIES_PER_PASS` gains little while six connections cap the copies in flight.

   **Row 9's line (vault9), approved by the lead on 2026-12-10**, beside the line above, which vault8 failed
   (`tests/m7/results/bf87-vault-8.md`, `tests/m7/results/bf87-vault-9-plan.md`). It holds on a vault with the lease
   (`decisions/DECISIONS.md`, "`vault-lease`"), a fresh row repository and 30-minute GC windows. All three must hold:
   - **The row network drains.** The row repository's network owes 0 copies at least once after the row's last GC run.
     A copy of it counted `missed` on a 404 counts only where the edge's Workers Logs show the install had deleted that
     pack by then.
   - **Every turn moves.** Over the row's last 2 hours, every network with an owed copy has a copy tried within each
     run of 10 passes.
   - **No pass logs `lost`.** A pass that logs `leased` is not a failure; one in more than an occasional invocation is
     recorded with its `step_ms`.
3. **A resumed copy matches the source.** For three of the largest packs and for each 2.43 GB snapshot object, the
   bytes in the vault equal the install's: same length, and SHA-256 equal to the entry's checksum or to the key's
   trailer digest. Each of these objects was copied over more than one invocation, which the pass lines show as
   suspend and resume. **Fail:** a mismatch, or no copy that ever resumed.
4. **The chain's GC state comes from the backfill.** Once the backfill of `m2b/bf87b` ends, the vault's
   `state/vault` holds the chain's `windows` and an `inlined` row for each of the 10 doomed entries, and `deferred` no
   longer names the chain. **Fail:** either is missing.
5. **The strip.** The vault's probes see the entries endpoint's 410 `INLINE_GONE`. A window later (10 minutes, under
   test-faults), `stripped/feed/...` holds those 10 entries as `STRIPPED_ROW` rows and every other row byte for byte.
   `restore plan` on the vault starts the chain from a snapshot past them, or reports it stuck. **Fail:** a stripped copy
   before the confirming probe, a row other than those 10 changed, or no stripped copy.
6. **The extras stay down.** The `running` count never stays above 2 for 5 minutes. `reaper.log` and the sweep at
   teardown name every shard the row tore down. **Fail:** the stop in "The old networks' shards stay down" fires.

**The 35-day read.** The original `feed/` object's delete is refused by its lock and retried daily. On a product vault
that cannot happen, because the strip comes a restore window after the install's 410, by which time the object's own
lock has run out. The read moves to 2027-01-12 or later, when the read-back below records whether the original is gone.

## Time

The install side took 53 minutes from the first push to the inline keys being gone on BF-87, with three ticks on
`main`. The strip comes a window after the 410, under test-faults. The row runs about 2 hours from site 1 to teardown,
with a hard stop at 2.5 hours. The backlog drains alongside it.

For the drain, assume 31 GB in total (13.8 GB of packs plus seven snapshots of 2.43 GB) [measured on BF-87]. Each
invocation gets about 20 s of work under its budget, every minute. Hashing packs ran at about 145 MB/s natively
(0.44 s per 64 MiB) [measured]; take wasm at half that, so about 100 s of CPU for the packs. FrameCheck decodes and
hashes rows, so take about 30 MB/s on the snapshots, about 570 s [guess]. That is roughly 11 minutes of CPU spread over
about 35 invocations, plus transfer, which is likely the limit at tens of MB/s per invocation [guess]. So the drain
takes about 40 to 90 minutes, inside the row.

## Cost

The baseline is BF-87's $1.26 for 108 minutes. About $0.5 of that was the extra shards, which the reaper removes.

| Item | Estimate | Basis |
| --- | --- | --- |
| graft-m2b: the row shard, DO requests, R2 and Workers for about 2 hours | about $0.85 | BF-87's $1.26 less its about $0.5 of extra shards, scaled from 108 to 120 minutes |
| graft-m2b: the edge's export reads (about 40,000 requests, R2 Class B) | about $0.03 | `research/prices.json`: Class B $0.36 per million, plus Workers requests |
| Vault account: Workers CPU and requests | about $0.02 | about 700 s of CPU and a few thousand requests |
| Vault account: R2 writes (about 200,000 Class A: multipart starts, 8 MiB parts, completes, puts) | $0 to $0.90 | Class A is $4.50 per million, with 1 million free per month; the vault account has used almost none this month |
| **Row total, in the row** | **about $0.9, at most about $1.8** | |
| Vault account: R2 storage after the row, 31 GB for 35 days under the lock | about $0.55, over 35 days | $0.015 per GB-month; the lock keeps it until about 2027-01-13 |

**Stop: $2**, read as BF-87 read it: graft-m2b's day total from `tests/fanout/acctcost.py` with `PREFIX=graft-m2b`,
plus the vault account's day total, each against its value at the row's start. At the stop the row tears down at once.
graft-m2b had spent $2.11 on 2026-12-08 at 21:45Z, so a $2 row keeps it far under its $40 daily cap (`FRAME.md`,
"Research budget"), and under the account's $200 a day. Every row stops at $10. The storage line is outside the row and
outside graft-m2b: it bills the vault account for 35 days, about $0.55, and it is what a product vault pays for the same
history.

## Teardown and read-back

Teardown is BF-87's: site off, the edge reverted, the vault Worker deleted, the export bucket emptied and deleted, and
the shard sweep. The reaper service stops after the sweep. `graft-m2b-vault2` stays under its locks. Its objects are
listed by prefix for the results, and it is deleted once the locks allow it, from 2027-01-13, as `graft-m2b-vault` is
from 2027-01-12. The read-back covers scripts, containers and queues by prefix on both accounts. The results go to
`tests/m7/results/bf87-vault.md`, with raw logs in `tests/m7/raw/bf87v/`, scrubbed as BF-87's were.
