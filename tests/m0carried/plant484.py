#!/usr/bin/env python3
"""`vault-copy-cron` (`decisions/DECISIONS.md`), the copy invocation's own lease and budget: a copy pass that finds
another invocation's live lease on `state/copy` ends with nothing written, a lease past its time is taken over, a failed
copy pass frees its lease, and the copy invocation has `COPY_BUDGET_MS` (30 s) of copy time, the line the fairness model
passes with vault12's copy round trips (`workers/vault/src/lib.rs`, `held_copies`, `copies_until`). Uses plant121's
`run`. Run from the repository root:

    python3 tests/m0carried/plant484.py          # every mutant
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

V = 'workers/vault/src/lib.rs'
VT = ['cargo', 'test', '-q', '-p', 'graftyard-vault', '--test', 'vault']
MUTANTS = [
    ("a copy pass ignores another copy invocation's live lease, so two copy the same packs", V,
     '        if cs.lease.is_some_and(|l| now < l.until) {', '        if false {', VT),
    ("a copy pass's lease never expires, so a dead copy pass stops the copies for good", V,
     '        if cs.lease.is_some_and(|l| now < l.until) {', '        if cs.lease.is_some() {', VT),
    ("a failed copy pass keeps its lease, so the copies stop until it expires", V,
     '    if out.is_err() {\n        release_copies(h, hold.holder).await;\n    }',
     '    if out.is_err() {\n        let _ = hold;\n    }', VT),
    ("the copy invocation keeps the feed's 20 s budget, so a burst goes 10 passes untried", V,
     'pub const COPY_BUDGET_MS: u64 = 30_000;', 'pub const COPY_BUDGET_MS: u64 = 20_000;', VT),
]

if __name__ == '__main__':
    run(MUTANTS)
