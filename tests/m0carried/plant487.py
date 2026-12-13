#!/usr/bin/env python3
"""`read-many` (`decisions/DECISIONS.md`): a reading leader keeps a chain's relayed `/read_many` answer only when it is
what a direct read would have kept from that chain's leader, at a term no lower than the one it holds
(`crates/lookup/src/lib.rs`, `relayed`), and reads any other chain itself. Uses plant121's `run`. Run from the
repository root:

    python3 tests/m0carried/plant487.py          # every mutant
    python3 tests/m0carried/plant487.py 0 2      # by number
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

L = 'crates/lookup/src/lib.rs'
LT = ['cargo', 'test', '-q', '-p', 'graftyard-lookup', '--lib', 'read_many']
MUTANTS = [
    ("a relayed answer is kept without checking its term", L,
     '        && term.is_some_and(|t| t >= known_term(chain))\n', '        && term.is_some()\n', LT),
    ("a relayed answer with no value, the leader's shed, is kept as the chain's read", L,
     '        && v.get("value").is_some_and(Value::is_string)\n', '', LT),
    ("a relayed answer naming another leader is kept", L,
     '        && meta("leader").and_then(Value::as_u64) == Some(u64::from(to.site.0))\n', '', LT),
    ("the reading leader's own chain goes in a /read_many", L,
     '    for c in chains.iter().copied().filter(|c| Some(*c) != own) {\n',
     '    for c in chains.iter().copied() {\n', LT),
]

if __name__ == '__main__':
    run(MUTANTS)
