#!/usr/bin/env python3
"""`vault-backfill-first` (`decisions/DECISIONS.md`, F241): a repository chain the feed first carries past index 1
absorbs its later feed rows only once its backfill ends, so the vault reads the chain's GC `Start` and windows before
the inline entries they govern (`workers/vault/src/lib.rs`, `take_object`, `absorb_deferred`).
Uses plant121's `run`. Run from the repository root:

    python3 tests/m0carried/plant372.py          # every mutant
    python3 tests/m0carried/plant372.py 0 2      # by number
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

V = 'workers/vault/src/lib.rs'
VT = ['cargo', 'test', '-q', '-p', 'graftyard-vault', '--test', 'vault']
MUTANTS = [
    ("a backfilled chain's later rows are absorbed at once", V,
     'if st.backfill.contains_key(chain) && matches!(chain, ChainId::Repo(_) | ChainId::RepoMeta(_)) {',
     'if false {', VT),
    ("the deferred rows are dropped when the backfill ends", V,
     '                    st.backfill.remove(&chain);\n                    absorb_deferred(h, &mut st, chain).await?;',
     '                    st.backfill.remove(&chain);\n                    st.deferred.remove(&chain);', VT),
]

if __name__ == '__main__':
    run(MUTANTS)
