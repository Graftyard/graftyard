#!/usr/bin/env python3
"""M7-WP4, `seed-after-split` (`crates/git/src/split.rs`; `decisions/DECISIONS.md`, "`seed-after-split`"): a split's
seed taken from a metadata snapshot older than `MetaSplit`, as BF-62's runs 6 and 7 seeded from index 4; the wait
note never logged; and the writer not told a seed is due. Each must fail `crates/git/tests/split.rs`. Uses plant121's
`run`. Run from the repository root:

    python3 tests/m0carried/plant462.py          # every mutant
    python3 tests/m0carried/plant462.py 0 2      # by number
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

SPLIT = 'crates/git/src/split.rs'
SPLIT_T = ['cargo', 'test', '-q', '-p', 'graftyard-git', '--test', 'split']
MUTANTS = [
    ("the seed is the newest snapshot, however old", SPLIT,
     '    crate::tiers::snapshots(core, Tier::Metadata).pop().filter(|(to, _, _)| *to >= from)\n',
     '    let _ = from;\n    crate::tiers::snapshots(core, Tier::Metadata).pop()\n', SPLIT_T),
    ("a waiting seed logs nothing", SPLIT,
     '    if passes == 0 || !passes.is_multiple_of(SEED_WAIT_PASSES) || !seed_snapshot_due(core) {\n',
     '    if true || !passes.is_multiple_of(SEED_WAIT_PASSES) || !seed_snapshot_due(core) {\n', SPLIT_T),
    ("the writer is never due a seed snapshot", SPLIT,
     '    st.child.is_some() && st.seed.is_none() && seed_snapshot(core).is_none()\n',
     '    st.child.is_some() && st.seed.is_none() && seed_snapshot(core).is_none() && false\n', SPLIT_T),
]

if __name__ == '__main__':
    run(MUTANTS)
