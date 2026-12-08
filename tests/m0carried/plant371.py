#!/usr/bin/env python3
"""`inline-gc` (`decisions/DECISIONS.md`, F230): an archived entry's inline packs sit under their own keys, which the
sweeper deletes by the rule for a covered pushed pack and pages as strays otherwise (`crates/git/src/sweep.rs`,
`crates/git/src/gc.rs`), and the vault writes an object holding covered inline entries again under `stripped/` only
once every one of them has been gone at the install for a restore window (`workers/vault/src/lib.rs`), from which a
restore starts the chain past them (`workers/vault/src/restore.rs`).
Uses plant121's `run`. Run from the repository root:

    python3 tests/m0carried/plant371.py          # every mutant
    python3 tests/m0carried/plant371.py 0 2      # by number
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

G = 'crates/git/src/gc.rs'
S = 'crates/git/src/sweep.rs'
V = 'workers/vault/src/lib.rs'
R = 'workers/vault/src/restore.rs'
SW = ['cargo', 'test', '-q', '-p', 'graftyard-git', '--lib', 'packs_a_gc_run_replaced']
VT = ['cargo', 'test', '-q', '-p', 'graftyard-vault', '--test', 'vault', 'a_collected_inline_entry']
MUTANTS = [
    ("an inline key goes at every run, covered or not", G,
     '!self.held(r.index) && index <= r.covered && now.0', '!self.held(r.index) && now.0', SW),
    ("an inline key goes at the run, not its keep", G,
     'index <= r.covered && now.0 >= r.at.0.saturating_add(keep_ms))', 'index <= r.covered)', SW),
    ("an inline key above the archive is deleted, not kept and paged", S,
     '            if index > g.archived {\n', '            if index > Index(u64::MAX) {\n', SW),
    ("the vault strips an object while an entry in it is still uncovered", V,
     '        .filter(|(k, es)| !tracked.contains(k) && es', '        .filter(|(k, es)| es', VT),
    ("the vault strips without probing again after the window", V,
     '    g.gone.zip(g.probed).is_some_and(|(gone, p)| p.0 >= gone.0.saturating_add(window_of(g)))',
     '    g.gone.is_some()', VT),
    ("any 410 counts as the install's GC", V,
     '            (410, true) => Gc {', '            (410, _) => Gc {', VT),
    ("the restore takes a snapshot below a stripped entry", R,
     'matches!(keys[0], R2Key::Snapshot { to, .. } if to.0 >= c)', 'matches!(keys[0], R2Key::Snapshot { .. })', VT),
]

if __name__ == '__main__':
    run(MUTANTS)
