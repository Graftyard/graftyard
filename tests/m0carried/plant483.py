#!/usr/bin/env python3
"""`vault-copy-cron` (`decisions/DECISIONS.md`), the hand-off: the copy invocation copies what `state/vault` owes and
records what it finished in `state/copy`, and the feed invocation removes those from `copies`, so each copy is made
once, a finished copy still owed is never offered again, and a copy waiting on a fork's unread `Genesis` is never
asked for under the fork's own id (`workers/vault/src/lib.rs`, `held_copies` and the trim in `held_pass`). Its mutants
run the named cases and the 200 default fairness seeds, two invocations a minute. Uses plant121's `run`. Run from the
repository root:

    python3 tests/m0carried/plant483.py          # every mutant
    python3 tests/m0carried/plant483.py 0 2      # by number
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

V = 'workers/vault/src/lib.rs'
VT = ['cargo', 'test', '-q', '-p', 'graftyard-vault', '--test', 'vault']
MUTANTS = [
    ("the feed pass never removes finished copies, so they stay owed for ever", V,
     '    for c in &cs.done {\n        r.trimmed += usize::from(st.copies.remove(c));\n    }',
     '    for c in &cs.done {\n        r.trimmed += usize::from(st.copies.contains(c));\n    }', VT),
    ("a missed copy is removed but never counted", V,
     '        if st.copies.remove(c) {\n            r.trimmed += 1;\n            st.missed += 1;',
     '        if st.copies.remove(c) {\n            r.trimmed += 1;', VT),
    ("a finished copy still owed is offered again, so it is copied twice", V,
     '.filter(|c| !cs.done.contains(*c) && !cs.missed.contains(*c)).collect();',
     '.filter(|c| !cs.missed.contains(*c)).collect();', VT),
    ("the copy side forgets its finished copies before the feed side removed them", V,
     '    cs.done.retain(|c| st.copies.contains(c));',
     '    cs.done.clear();', VT),
    ("the copy pass ignores a fork's unread Genesis and asks for packs under the fork's own id", V,
     '        || owed.iter().copied().filter(|c| !matches!(c, Copy::Pack { network, .. } if unread.contains(network)));',
     '        || owed.iter().copied().filter(|_| true);', VT),
]

if __name__ == '__main__':
    run(MUTANTS)
