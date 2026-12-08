#!/usr/bin/env python3
"""M7-WP17's `ResetTo` (`crates/git/src/repair.rs`, `crates/release/src/group.rs`, `crates/release/src/ops.rs`;
`decisions/DECISIONS.md`, "`reset-to`"): `verify`'s rule for a `To` (the prepared slot's entry and `to`, its digests
and moves) and its format, `decide`'s refusals, the reset's lapse, the bookkeeping the swap keeps, the `Release`
fold's keep, and `graft-ops`' try window. Plants one mutant at a time, runs the tests that should catch it, and
restores the file byte for byte. Run from the repository root:

    python3 tests/m0carried/plant472.py          # every mutant
    python3 tests/m0carried/plant472.py 0 2      # by number
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

R = 'crates/git/src/repair.rs'
GROUP = 'crates/release/src/group.rs'
OPS = 'crates/release/src/ops.rs'
REPAIR = ['cargo', 'gc', 'test', '-q', '-p', 'graftyard-git', '--test', 'repair']
REL = ['cargo', 'gc', 'test', '-q', '-p', 'graftyard-release', '--lib']
MUTANTS = [
    ("verify takes a To with another entry's prepared content", R,
     '            let p = slot.as_ref().filter(|p| p.entry == *entry && p.to == *to).ok_or(PREPARE_MISSING)?;',
     '            let p = slot.as_ref().filter(|p| p.to == *to).ok_or(PREPARE_MISSING)?;', REPAIR),
    ("verify takes a To with content prepared at another to", R,
     '            let p = slot.as_ref().filter(|p| p.entry == *entry && p.to == *to).ok_or(PREPARE_MISSING)?;',
     '            let p = slot.as_ref().filter(|p| p.entry == *entry).ok_or(PREPARE_MISSING)?;', REPAIR),
    ("verify takes a To whose digests are not this member's", R,
     '            if p.digests != *digests {', '            if false {', REPAIR),
    ("verify takes a To whose moves are not this member's", R,
     '            if p.updates(core) != *updates {', '            if false {', REPAIR),
    ("decide takes a reset while another is prepared and pending", R,
     '        if let Some((n, _)) = reset_pending(core, s.at()) {\n            return Err(RestoreErr::Pending(n));\n'
     '        }\n', '', REPAIR),
    ("decide prepares a reset already done here again", R,
     '        if let Some(i) = reset_row(core, self.entry).and_then(|r| r.done) {',
     '        if let Some(i) = reset_row(core, u64::MAX).and_then(|r| r.done) {', REPAIR),
    ("decide resets a repository the entry does not name", R,
     '        if s.fold().repo != Some(row.repo) {', '        if s.fold().repo.is_none() {', REPAIR),
    ("a lapsed reset stays pending", R,
     '        (r.done.is_none() && at.0.saturating_sub(r.asked.0) < RESET_TRY).then_some((*e as u64, r))',
     '        r.done.is_none().then_some((*e as u64, r))', REPAIR),
    ("the swap drops the issue counter, so numbers restart", R,
     '    "counter",\n    "ids",\n    "lease_seq",\n', '    "ids",\n    "lease_seq",\n', REPAIR),
    ("verify takes a reset below 32.66", R,
     '    if format.is_some_and(|f| f < REPO_FORMAT_RESET) {', '    if format.is_none() {', REPAIR),
    ("the Release fold keeps a reset forever", GROUP,
     '        self.resets.retain(|_, r| at.0.saturating_sub(r.committed.0) < REPAIR_KEEP);',
     '        self.resets.retain(|_, _| true);', REL),
    ("graft-ops asks a reset past REPAIR_TRY", OPS,
     '    fold.resets\n        .iter()\n        .filter(|(_, r)| now.0.saturating_sub(r.committed.0) < REPAIR_TRY)',
     '    fold.resets\n        .iter()\n        .filter(|(_, _)| true)', REL),
]

if __name__ == '__main__':
    run(MUTANTS)
