#!/usr/bin/env python3
"""`vault-backfill-first` (`decisions/DECISIONS.md`, F241): a repository chain the feed first carries past index 1
absorbs its later feed rows only once its backfill ends, so the vault reads the chain's GC `Start` and windows before
the inline entries they govern (`workers/vault/src/lib.rs`, `take_object`, `absorb_deferred`).

`vault-resume` (F242): a copy that outlasts its pass stops at a part boundary and the next pass resumes it from the
bytes it uploaded, a pack's hash state and a snapshot's frame check with it, and every resumed byte is still checked
(`workers/vault/src/copy.rs`, `pass_until`).

`vault-backfill-inline-gone` (F339): a backfill page that crosses an entry whose inline packs the install's GC deleted
is read with `stripped=1` and stored with that entry stripped, its gone clock started at first sight; a 410
`INLINE_GONE` is never an archived range (`workers/vault/src/lib.rs`, the backfill arms, `absorb`;
`crates/git/src/export.rs`, `ArchiveRows::restore_rows`).

`vault-copy-share` (F340): while a copy is owed, the backfill leaves the last `COPY_SHARE_MS` of a pass's budget to the
copies (`workers/vault/src/lib.rs`, the backfill loop).

`vault-copy-parallel`: a pass keeps up to `COPY_PARALLEL` owed copies in flight inside the copies' time, and keeps every
copy that stopped at a part boundary to resume (`workers/vault/src/lib.rs`, the copy loop).

`vault-chain-list` (F342): the vault walks the install's chain list (`export/chains`) at start and daily, fills each
chain the feed has not carried since it started from entry 1, `Names` first, and the feed's first carry of such a
chain closes the fill there, so no range is filled twice or left unfilled (`workers/vault/src/lib.rs`, the walk,
`take_object`, `fill_rank`).

`vault-fill-parallel`: a pass keeps up to `FILL_PARALLEL` fill pages in flight, counted by page, not by chain, and a
chain's next page goes ahead of other chains (`workers/vault/src/lib.rs`, the backfill loop, `fill_page`).

`vault-copy-put`: a pack of at most one part is read and checked whole, then put create-only in one request
(`workers/vault/src/copy.rs`, `whole`).

`vault-flight-bytes` (F344): a pass's fill pages and copies together hold at most `FLIGHT_BYTES` in flight
(`workers/vault/src/lib.rs`, the backfill and copy loops).

`vault-strip-needs-snapshot` (F345): an object is stripped only while the vault holds a snapshot of each chain past the
last entry it strips (`workers/vault/src/lib.rs`, the strip step).

`feed-archived-range` (F347): a feed round whose source's log starts past the cursor reads the range from the archive
object, the one the page names or the one listed in the record's buckets (`crates/git/src/export.rs`, `source_rows`).
`empty-promotion` (F346, F347): a promotion whose range names no pack places git's empty pack, stored, with no shard
call (`crates/git/src/log_archive.rs`, `promote`; `crates/git/src/store.rs`, `place_empty`), and the lifeboat's
importer stops a chain on a `STRIPPED_ROW` by name (`crates/raft/src/import.rs`, `feed`).

`vault-lease`: a pass that finds another invocation's live lease on `state/vault` ends with nothing written, a lease
past its time is taken over, and an invocation starts no pass that would end past `INVOCATION_MS`
(`workers/vault/src/lib.rs`, `held_pass`, `next_pass`).

`vault-fill-carried-first` and `vault-copy-floor`: a fill closed at a feed carry goes ahead of the walk's open fills,
and a pass whose feed ran past its budget still gives owed copies `COPY_FLOOR_MS` (`workers/vault/src/lib.rs`).

`vault-strip-once`: an object whose stripped copy a pass wrote, and whose original's delete a lock refused, is not read,
stripped or put again; a later pass only tries the delete (`workers/vault/src/lib.rs`, the strip step).

`vault-snapshot-slots`: while a pack waits, at most `SNAPSHOT_SLOTS` snapshot copies run at once, a pack starts past a
snapshot that may not start, and while a snapshot waits and none runs, packs leave it one slot and one part of the
flight (`workers/vault/src/lib.rs`, the copy loop).

`vault-snapshot-big`: while a snapshot waits that is not a resumed copy of more than one part, a second such copy
doesn't start, so two large snapshots never hold both snapshot slots against it (`workers/vault/src/lib.rs`, the copy
loop).

`vault-snapshot-turns`: snapshot turns rotate apart from pack turns (`VaultState::snap_turn`), a pass starts at most
`COPIES_PER_PASS` copies with resumed ones counted, and a resumed copy a slot rule left unstarted goes first next pass
(`workers/vault/src/lib.rs`, the copy loop). Its mutants run the fixed scenarios and 200 random seeds
(`the_copy_scheduler_tries_every_owed_turn_within_10_passes`).

`vault-snapshot-bursts`: a snapshot copy that is not a resumed one of more than one part may run as a third while a
pack waits and a part of the flight stays free for packs (`SMALL_SNAPSHOT_SLOTS`), packs leave `SNAPSHOT_SHARE` of a
pass's starts to queued snapshots, a turn passed over for the flight or a slot rule is offered first next pass
(`VaultState::skipped`), and `COPY_FLOOR_MS` is 7.5 s (`workers/vault/src/lib.rs`). The copies' flight is
`FLIGHT_PARTS` of the host's parts, so the model's small parts bound it as the Worker's do. Its mutants run the named
burst cases and the random seeds, a quarter of which start with 26 to 34 chains owing small snapshots. The default
seeds add those the 10k run found failing on one rule removed.

Uses plant121's `run`. Run from the repository root:

    python3 tests/m0carried/plant372.py          # every mutant
    python3 tests/m0carried/plant372.py 0 2      # by number
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

V = 'workers/vault/src/lib.rs'
C = 'workers/vault/src/copy.rs'
X = 'crates/git/src/export.rs'
VT = ['cargo', 'test', '-q', '-p', 'graftyard-vault', '--test', 'vault']
GT = ['cargo', 'test', '-q', '-p', 'graftyard-git', '--lib', 'inline']
FT = ['cargo', 'test', '-q', '-p', 'graftyard-git', '--lib', 'export::tests::a_round_carries']
MUTANTS = [
    ("a backfilled chain's later rows are absorbed at once", V,
     'if st.backfill.contains_key(chain) && matches!(chain, ChainId::Repo(_) | ChainId::RepoMeta(_)) {',
     'if false {', VT),
    ("the deferred rows are dropped when the backfill ends", V,
     '                        st.backfill.remove(&chain);\n                        absorb_deferred(h, &mut st, chain).await?;',
     '                        st.backfill.remove(&chain);\n                        st.deferred.remove(&chain);', VT),
    ("a pass never stops a copy, so a copy longer than the budget runs on", C,
     '                if h.now() >= deadline {', '                if false {', VT),
    ("a suspended copy is not kept, so the next pass starts it from byte 0", C,
     '                    *slot = Some(c);\n                    return Ok(Flow::Suspended);',
     '                    abort(h, &c).await;\n                    return Ok(Flow::Suspended);', VT),
    ("a resumed snapshot reads from the uploaded bytes, not its last whole frame", C,
     '    let mut pos = check.from();', '    let mut pos = check.from().max(done);', VT),
    ("a resumed copy's re-read bytes are not checked again", C,
     '            if let Err(e) = check.push(now) {', '            if let Err(e) = if pos < done { Ok(()) } else { check.push(now) } {', VT),
    ("a pack check resumes from a fresh hash", V,
     '        PackCheck { want, bytes, seen: mid.len, sha: copy::Sha::resume(mid) }',
     '        PackCheck { want, bytes, seen: mid.len, sha: { let _ = mid; copy::Sha::default() } }', VT),
    ("a backfill 410 INLINE_GONE is taken for an archived range", V,
     '            Page::Status(Got::InlineGone) => {\n                r.gone_pages += 1;\n                r.more = true;\n            }',
     '            Page::Status(Got::InlineGone) => {\n                st.backfill.remove(&chain);\n'
     '                st.copies.insert(Copy::Snapshot { chain, at: b.until.map_or(Index(u64::MAX), |u| Index(u.0 - 1)) });\n'
     '                absorb_deferred(h, &mut st, chain).await?;\n            }', VT),
    ("a backfill does not ask for stripped rows", V,
     'entries?from={}&limit={}&stripped=1', 'entries?from={}&limit={}', VT),
    ("the endpoint 410s a gone entry even when stripped rows are asked for", X,
     '                None if stripped => [&[STRIPPED_ROW][..], &s.encode()].concat(),\n', '', GT),
    ("the backfill keeps the whole budget though copies are owed", V,
     'let share = if st.copies.is_empty() && st.copying.is_empty() { 0 } else { COPY_SHARE_MS };\n'
     '            r.copy_share_ms = r.copy_share_ms.max(share);',
     'let share = 0;\n            r.copy_share_ms = r.copy_share_ms.max(share);', VT),
    ("a pass runs one copy at a time", V,
     'pub const COPY_PARALLEL: usize = 6;', 'pub const COPY_PARALLEL: usize = 1;', VT),
    ("the vault never walks the chain list, so a quiet chain never reaches it", V,
     '    while let Some(slot) = st.walk.filter(|_| !r.feed_left) {',
     '    while let Some(slot) = st.walk.filter(|_| false) {', VT),
    ("the feed's first carry opens a fill from entry 1, whatever the walk's fill read", V,
     '            Some(Backfill { next, until: None }) => Some(*next),\n',
     '            Some(Backfill { next: _, until: None }) => Some(Index(1)),\n', VT),
    ("the backfill fills chains in id order, Names last", V,
     '    fills.sort_by_key(|(c, b)| (b.until.is_none(), fill_rank(*c)));\n', '', VT),
    ("a fill holding back feed rows waits behind the walk's fills", V,
     '    fills.sort_by_key(|(c, b)| (b.until.is_none(), fill_rank(*c)));',
     '    fills.sort_by_key(|(c, _)| fill_rank(*c));', VT),
    ("a feed past the budget leaves the copies no time", V,
     '    let copy_until = deadline.max(Timestamp(h.now().0.saturating_add(COPY_FLOOR_MS)));',
     '    let copy_until = deadline;', VT),
    ("a pass reads one fill page at a time", V,
     'pub const FILL_PARALLEL: usize = 6;', 'pub const FILL_PARALLEL: usize = 1;', VT),
    ("a pack of one part goes up as a multipart upload", C,
     '                if *bytes <= h.part_bytes() as u64 {', '                if false {', VT),
    ("a single-put pack is stored without its checksum checked", C,
     '    if let Err(e) = check.done() {\n        return Ok(Copied::Corrupt(format!("{key}: {e}")));\n    }\n    let refused',
     '    let _ = check;\n    let refused', VT),
    ("a chain's next fill page waits behind every other fill", V,
     '                        queue.push_front((chain, b));', '                        queue.push_back((chain, b));', VT),
    ("fill pages and copies in flight are not bounded by their bytes", V,
     'pub const FLIGHT_PARTS: usize = 4;', 'pub const FLIGHT_PARTS: usize = 1 << 17;',
     ['cargo', 'test', '-q', '-p', 'graftyard-vault', '--test', 'memory']),
    ("an object is stripped without a snapshot past what it strips", V,
     '        if !short.is_empty() {', '        if false {', VT),
    ("a round takes only the page's rows, so a range archived past the cursor is never carried", X,
     '    if page.first <= from {\n        return Ok(page.fetched());', '    if true {\n        return Ok(page.fetched());', FT),
    ("a page that names no archive is never looked up in the buckets", X,
     '    if archive.is_none() {\n        for b in buckets {', '    if false {\n        for b in buckets {', FT),
    ("a range that names no pack still promotes through the shard", 'crates/git/src/log_archive.rs',
     '    let placed = if plan.sums.is_empty() {', '    let placed = if false {',
     ['cargo', 'test', '-q', '-p', 'graftyard-git', '--test', 'log_archive', 'a_range_that_names_no_pack']),
    ("the empty promotion's pack is placed inline", 'crates/git/src/store.rs',
     '            inline_max: 0,\n        };\n        self.place(p).await',
     '            inline_max: INLINE_MAX,\n        };\n        self.place(p).await',
     ['cargo', 'test', '-q', '-p', 'graftyard-git', '--lib', 'store::tests::place_empty']),
    ("a lifeboat decodes a stripped row as any other, so it halts Undecodable", 'crates/raft/src/import.rs',
     '            if row.first() == Some(&STRIPPED_ROW) {', '            if false {',
     ['cargo', 'test', '-q', '-p', 'graftyard-raft', '--test', 'import', 'a_stripped_row']),
    ("a pass ignores another invocation's live lease, so overlapped passes lose their copies", V,
     '        if st.lease.is_some_and(|l| now < l.until) {', '        if false {', VT),
    ("a lease never expires, so a dead pass stops the vault for good", V,
     '        if st.lease.is_some_and(|l| now < l.until) {', '        if st.lease.is_some() {', VT),
    ("an invocation starts a pass that would end past its minute", V,
     '    (at.0 <= start + POLL_FOR_MS && at.0.saturating_add(hold.longest) <= start + INVOCATION_MS).then_some(at)',
     '    (at.0 <= start + POLL_FOR_MS).then_some(at)', ['cargo', 'test', '-q', '-p', 'graftyard-vault', '--lib']),
    ("a pass reads, strips and puts an object again while a lock refuses its original's delete", V,
     '        if !st.rewritten.contains(&key) {', '        if true {', VT),
    ("a snapshot that may not start holds every copy behind it", V,
     '            let Some(next) = queue.iter().position(|(_, c, s)| may(c, s)) else { break };',
     '            let Some(next) = queue.front().filter(|(_, c, s)| may(c, s)).map(|_| 0) else { break };', VT),
    ("packs take every slot while a snapshot waits", V,
     '                Copy::Pack { .. } if waiting => {', '                Copy::Pack { .. } if false => {', VT),
    ("snapshots take every slot while packs wait", V,
     'pub const SNAPSHOT_SLOTS: usize = 2;', 'pub const SNAPSHOT_SLOTS: usize = 6;', VT),
    ("two resumed large snapshots hold both slots while a small one waits", V,
     '                        && !(big(slot) && bigs > 0 && small)\n', '', VT),
    ("snapshots never move their own rotation, so every lap starts at the lowest chain ids", V,
     '                *[&mut st.copy_turn, &mut st.snap_turn][kind] = Some(c.turn());',
     '                st.copy_turn = Some(c.turn());', VT),
    ("a resumed copy a slot rule held back goes behind those that ran", V,
     '    st.copying.splice(0..0, waited);', '    st.copying.extend(waited);', VT),
    ("a pass starts packs and snapshots past COPIES_PER_PASS", V,
     '            if r.tried >= COPIES_PER_PASS {', '            if false {', VT),
    ("small snapshot copies take only the two slots, so a burst of owed chains runs 10 passes and more", V,
     'pub const SMALL_SNAPSHOT_SLOTS: usize = 3;', 'pub const SMALL_SNAPSHOT_SLOTS: usize = 2;', VT),
    ("the copy floor stays at 5 s, so a burst at the floor runs 10 passes", V,
     'pub const COPY_FLOOR_MS: u64 = 7_500;', 'pub const COPY_FLOOR_MS: u64 = 5_000;', VT),
    ("a turn the flight passed over is not carried, so a pack of a whole part waits while resumed copies hold the rest",
     V, '        if let Some(c) = next_of.remove(t).cloned() {', '        if let Some(c) = None::<Copy> {', VT),
    ("packs take every start of a pass, so a snapshot slot that frees late finds none left", V,
     'pub const SNAPSHOT_SHARE: usize = 10;', 'pub const SNAPSHOT_SHARE: usize = 0;', VT),
    ("a third small snapshot takes the last part of the flight, so packs of a part wait", V,
     '                        && flight + held(c) + if packs && snaps >= SNAPSHOT_SLOTS { h.part_bytes() } else { 0 }',
     '                        && flight + held(c) + if false { h.part_bytes() } else { 0 }', VT),
]

if __name__ == '__main__':
    run(MUTANTS)
