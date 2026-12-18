#!/usr/bin/env python3
"""F302's `colo-resolve` (`decisions/DECISIONS.md`, "`colo-resolve`"): a write on a new isolate starts its account read
on the data center's guess for its token (`workers/edge/src/lib.rs`, `token_then_account`) and its `resolve` on the
link guess (`chained`). A guess may start a read early, but it must never answer for another account or repository.
Plants one mutant at a time, runs the tests that should catch it, and restores the file byte for byte. Run from the
repository root:

    python3 tests/m0carried/plant491.py          # every mutant
    python3 tests/m0carried/plant491.py 0 2      # by number
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

LIB = 'workers/edge/src/lib.rs'
EDGE = ['cargo', 'gc', 'test', '-q', '-p', 'graftyard-edge', '--lib', '--',
        'a_tokens_account_guess', 'resolve_starts_its_three_reads']
MUTANTS = [
    ("a guessed account's row answers whatever account the token names", LIB,
     '        Some((a, r)) if a == account_of(&row) => r,\n', '        Some((_, r)) => r,\n', EDGE),
    ("a guess reads its account after the token, not beside it", LIB,
     '            let (t, r) = futures_util::future::join(token, read(a)).await;\n            (t?, Some((a, r)))\n',
     '            let t = token.await?;\n            (t, Some((a, read(a).await)))\n', EDGE),
]

if __name__ == '__main__':
    run(MUTANTS)
