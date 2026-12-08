#!/usr/bin/env python3
"""M7-WP17's `RestoredTo` (`crates/git/src/repair.rs`, `crates/release/src/group.rs`, `crates/release/src/ops.rs`;
`decisions/DECISIONS.md`, "`restored-to`"): each of `decide`'s refusals, the moves it writes, `verify`'s format and
once rules, the `Release` fold's keep, and `graft-ops`' try window. Plants one mutant at a time, runs the tests that
should catch it, and restores the file byte for byte. Run from the repository root:

    python3 tests/m0carried/plant471.py          # every mutant
    python3 tests/m0carried/plant471.py 0 2      # by number
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

R = 'crates/git/src/repair.rs'
GROUP = 'crates/release/src/group.rs'
OPS = 'crates/release/src/ops.rs'
REPAIR = ['cargo', 'test', '-q', '-p', 'graftyard-git', '--test', 'repair']
REL = ['cargo', 'test', '-q', '-p', 'graftyard-release', '--lib']
MUTANTS = [
    ("a restore of a repository the entry does not name commits", R,
     '        if s.fold().repo.is_none_or(|r| !row.repos.contains(&r)) {',
     '        if s.fold().repo.is_none() {', REPAIR),
    ("a second restore of one entry commits again", R,
     '        if let Some(i) = restored(core, self.entry) {\n            return Err(RestoreErr::Done(i));',
     '        if let Some(i) = restored(core, u64::MAX) {\n            return Err(RestoreErr::Done(i));', REPAIR),
    ("an entry time after the restore is taken", R,
     '            return Err(RestoreErr::Done(i));\n        }\n        let keep = crate::gc::windows(core).ref_log_keep_ms;\n        if row.at > s.at() || s.at().0.saturating_sub(row.at.0) >= keep {',
     '            return Err(RestoreErr::Done(i));\n        }\n        let keep = crate::gc::windows(core).ref_log_keep_ms;\n        if s.at().0.saturating_sub(row.at.0) >= keep {', REPAIR),
    ("an entry time past the ref_log window is taken", R,
     '            return Err(RestoreErr::Done(i));\n        }\n        let keep = crate::gc::windows(core).ref_log_keep_ms;\n        if row.at > s.at() || s.at().0.saturating_sub(row.at.0) >= keep {',
     '            return Err(RestoreErr::Done(i));\n        }\n        let keep = crate::gc::windows(core).ref_log_keep_ms;\n        if row.at > s.at() {', REPAIR),
    ("forged targets are taken", R,
     '        if targets_at(core, &names, self.to)? != self.targets {',
     '        if targets_at(core, &names, self.to)?.len() != self.targets.len() {', REPAIR),
    ("a walk that found objects missing is taken", R,
     '        if targets_at(core, &names, self.to)? != self.targets {\n            return Err(RestoreErr::Targets);\n        }\n        if !self.missing.is_empty() {',
     '        if targets_at(core, &names, self.to)? != self.targets {\n            return Err(RestoreErr::Targets);\n        }\n        if self.missing.len() > 1 {', REPAIR),
    ("a walk behind an expiring Collect is taken", R,
     '            && self.walked < expired\n        {\n            return Err(RestoreErr::GcBehind { walked: self.walked, expired });\n        }\n        let updates',
     '            && self.walked < Index(expired.0 - 1)\n        {\n            return Err(RestoreErr::GcBehind { walked: self.walked, expired });\n        }\n        let updates', REPAIR),
    ("a to below GC's Start reads the ref's value now", R,
     '        Some(st) if st.index <= to => {}', '        Some(_) => {}', REPAIR),
    ("a to below a pruned move reads the ref's value now", R,
     '            if to < pruned {', '            if to < Index(0) {', REPAIR),
    ("verify takes a RestoredTo below 32.65", R,
     '    if format.is_some_and(|f| f < REPO_FORMAT_RESTORE) {', '    if format.is_none() {', REPAIR),
    ("the Release fold keeps a restore forever", GROUP,
     '        self.restores.retain(|_, r| at.0.saturating_sub(r.committed.0) < REPAIR_KEEP);',
     '        self.restores.retain(|_, _| true);', REL),
    ("graft-ops asks past REPAIR_TRY", OPS,
     '    fold.restores\n        .iter()\n        .filter(|(_, r)| now.0.saturating_sub(r.committed.0) < REPAIR_TRY)',
     '    fold.restores\n        .iter()\n        .filter(|(_, _)| true)', REL),
]

if __name__ == '__main__':
    run(MUTANTS)
