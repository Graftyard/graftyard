#!/usr/bin/env python3
"""BF-63 (`crates/git/src/split.rs`, `workers/site/src/split.rs`; `decisions/DECISIONS.md`, "`child-reseed`"): a
split after a reset below `MetaSplit` waits on a child holding another seed, the child takes a later seed only as a
32.64 reseed, its earlier tier is not loaded for the later seed, and a member's child rows are kept by seed. Plants
one mutant at a time, runs the tests that should catch it, and restores the file byte for byte. Run from the
repository root:

    python3 tests/m0carried/plant470.py          # every mutant
    python3 tests/m0carried/plant470.py 0 2      # by number
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

S = 'crates/git/src/split.rs'
W = 'workers/site/src/split.rs'
SPLIT = ['cargo', 'test', '-q', '-p', 'graftyard-git', '--test', 'split', 'bf63']
SITE = ['cargo', 'test', '-q', '--manifest-path', 'workers/site/Cargo.toml', '--lib', 'split::tests']
MUTANTS = [
    ("the parent drops against a child that holds another seed", S,
     '    match child.filter(|c| c.seeded && c.seed.is_none_or(|s| s == at)) {',
     '    match child.filter(|c| c.seeded) {', SPLIT),
    ("a child takes a reseed in 32.20, which committed children never verified", S,
     '                && format.is_some_and(|f| f >= REPO_FORMAT_RESEED)',
     '                && format.is_none_or(|f| f >= REPO_FORMAT_SPLIT)', SPLIT),
    ("a child takes an earlier or the same seed again", S,
     "                && st.seed.as_ref().is_some_and(|(p, _)| p < at);",
     "                && st.seed.as_ref().is_some_and(|(p, _)| p <= at);", SPLIT),
    ("a parent takes a reseed", S,
     '            let reseed = child\n',
     '            let reseed = true\n', SPLIT),
    ("a reseeded child counts its earlier seed's tier as loaded", W,
     '    applied > Index(0) && SplitState::of(&*fold.core).seed.is_none_or(|(at, _)| at == applied)',
     '    applied > Index(0)', SITE),
    ("a member fills from child rows kept for another seed", W,
     '    CACHE.with(|c| c.borrow().1.get(&(repo, seed, table.to_owned(), key.to_vec())).cloned())',
     '    CACHE.with(|c| c.borrow().1.iter().find(|((r, _, t, k), _)| *r == repo && t == table && k == key).map(|(_, v)| v.clone()))',
     SITE),
]

if __name__ == '__main__':
    run(MUTANTS)
