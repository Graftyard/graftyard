#!/usr/bin/env python3
"""F302 fix 1, the spread's early end (`crates/lookup/src/lib.rs`, `spread_pass` and `leaderless_at_known_term`): a
pass that asks every member of a woken group although the first already named no leader at the known term (BF-62
run 8's first write, three `nl` in 1,316 ms); an early end on an answer from a term below the one held; and an early
end while this isolate holds a leader, past one evicted follower. Each must fail
`a_leaderless_answer_at_the_known_term_ends_the_pass_but_a_named_or_stale_one_asks_on`. Uses plant121's `run`. Run
from the repository root:

    python3 tests/m0carried/plant463.py          # every mutant
    python3 tests/m0carried/plant463.py 0 2      # by number
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

LOOKUP = 'crates/lookup/src/lib.rs'
LOOKUP_T = ['cargo', 'test', '-q', '-p', 'graftyard-lookup', '--lib', 'a_leaderless_answer_at_the_known_term']
MUTANTS = [
    ("the pass asks every member however the first answered", LOOKUP,
     '                if spread_verdict(&so_far, &sites, leader_ok) == Spread::Leader {\n                    break;\n',
     '                if spread_verdict(&so_far, &sites, leader_ok) == Spread::Leader {\n                    let _ = ();\n',
     LOOKUP_T),
    ("an answer from a term below the one held ends the pass", LOOKUP,
     '        && nl.get("term").and_then(Value::as_u64).is_some_and(|t| t >= known_term(chain))\n',
     '        && nl.get("term").and_then(Value::as_u64).is_some()\n', LOOKUP_T),
    ("an evicted follower ends the pass while this isolate holds a leader", LOOKUP,
     '    cached_leader(chain).is_none()\n        && nl.get("leader").is_none_or(Value::is_null)\n',
     '    nl.get("leader").is_none_or(Value::is_null)\n', LOOKUP_T),
]

if __name__ == '__main__':
    run(MUTANTS)
