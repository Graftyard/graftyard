# vault10: repo:65536's two 2.43 GB snapshots and SNAPSHOT_SLOTS (02:45-03:10Z)

Lead's ruling ~02:42Z (rulings.md). Projection at 02:40Z: first copy (entry 1436) at 152/290 parts, ~6.2 parts/min, done ~03:01Z;
feed cursor on repo:65536 at 4447, ~107/min, reaches the second snapshot (entry 5540) ~02:50Z; overlap ~02:50-03:01Z.

## What happened (recorded 03:05Z, from samples.jsonl, reads.jsonl and the vault's pass lines)

- repo:65536's second 2.43 GB snapshot (entry 5540) became owed between the 02:49:28 and 02:51:29 samples (cursor 5621 → 5774;
  two more of the chain's snapshots owed with it: 5735 (31.6 MB) and 5762, a third 2.43 GB object (2,428,467,134 bytes)). Its copy started at 02:52:18Z (edge read from=0).
- Both SNAPSHOT_SLOTS held by repo:65536's two copies: passes 02:52:31, 02:53:30, 02:54:52, 02:55:54, 02:56:36 and 02:57:31 = 6
  passes. The first copy (1436) made its last read at offset 2,390,105,307 at 02:57:14Z, 38 MB from the end of its 2,428,465,634 bytes, and finished
  in the 02:57:31 pass; it was gone from `copying` at the 02:59:35 sample. The second moved 2 → 11 → 23 → 50 parts by 02:59:35Z.
- Snapshot chains owed during the overlap, and when each was tried (edge reads against passes): repo:65546, repo:65548 and repo:65549
  at 02:52:10-02:52:17Z (pass 02:52:31, the overlap's first); repo:65542 and repo:65559 at 02:56:18Z (pass 02:56:36); repo:131417 (one
  part, first seen at the 02:55:32 sample) at 02:57:15Z (pass 02:57:31); repo:65553 at 02:58:11Z (pass 02:58:22). Worst wait for a
  snapshot chain in the overlap: about 2 passes (repo:131417). No snapshot-chain gap above 2 passes; gap.py's worst over every owed
  turn is 2 at 03:05Z.
- Why they got through with both slots held: `SNAPSHOT_SLOTS` binds only while a pack waits in the pass's queue (`snaps <
  SNAPSHOT_SLOTS || !packs`). A pass takes at most 40 copies, one per turn (`in_turns`); once its packs have all started, the
  remaining snapshots start in any free slot within FLIGHT_BYTES (each holds one 8 MiB part, so the two big copies leave room for
  two more). In passes with a 9-10 s budget the packs all start early, so the small snapshots go in the same pass. In the two
  floor passes (02:54:52 and 02:55:54, copy_budget 5,000 ms, copy_stop=budget, 14 and 17 tried) no third snapshot started.
- So the risk the lead named is real but narrower than projected: a newly owed snapshot waits behind two held slots only in passes
  whose budget ends before their packs have all started, the floor passes. A row whose feed keeps the copies at the floor for 10+
  passes while two multi-part snapshots run would show the 10+ gap (vault9's 20:49-21:12Z conditions).
- The early warning's 11-12 pass projection assumed both slots block every snapshot; it was wrong on that point, for the reason above.

## The third 2.43 GB snapshot (recorded 03:20Z)

- repo:65536's snapshot at 5762 is also 2.43 GB. Its copy started at 03:05:26Z (pass 03:05:26), beside the 5540 copy, so both
  SNAPSHOT_SLOTS have been held by repo:65536 since then: 03:07:08 to 03:19:16 samples, 5540 at 96 → 158 parts and 5762 at 1 → 61.
- Owed turns rose from 26 (03:05Z) to 62 (03:20Z), past COPIES_PER_PASS (40), and every pass since 03:07:29 ended copy_stop=budget,
  7 of 13 at the 5 s floor. With packs still queued, no third snapshot may start, and new snapshot starts came only in 5 of
  13 passes (03:07:29, 03:08:23, 03:09:29, 03:13:26, 03:16:27).
- Snapshot chains owed at 03:19:16 and untried since first seen: repo:131415 (seen 03:09:10), repo:131416, repo:131417 and
  repo:327700 (seen 03:11:11). gap.py: 10, 9, 9, 9 passes at 03:20:21Z. This is the 10+ case the lead named.
- repo:65536 still owes snapshots at 6618, 7040 and 7256 (sizes unknown; vault9's 6618 was 31.6 MB).
