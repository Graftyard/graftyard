#!/usr/bin/env python3
"""F302 fix 3b, the edge half (`workers/edge/src/agents.rs`, `ring_miss_retry_within`; `decisions/DECISIONS.md`,
"`feed-ring-miss-retry`"): a second ask of a lagging leader that does not leave room for its whole call, and one that
skips the FEED_BATCH wait in the room it counts. Each must fail
`a_lagging_leaders_second_ask_fits_the_polls_deadline_or_is_not_made`. Uses plant121's `run`. Run from the
repository root:

    python3 tests/m0carried/plant464.py          # every mutant
    python3 tests/m0carried/plant464.py 0        # by number
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

AGENTS = 'workers/edge/src/agents.rs'
EDGE_T = ['cargo', 'test', '-q', '-p', 'graftyard-edge', '--lib', 'a_lagging_leaders_second_ask']
MUTANTS = [
    ("the second ask is made whatever room the deadline leaves for its call", AGENTS,
     '    (left >= wait + batch).then_some(left)\n', '    let _ = wait;\n    Some(left)\n', EDGE_T),
    ("the FEED_BATCH wait is not counted in the room", AGENTS,
     '    let left = deadline.checked_sub(std::time::Duration::from_millis(spent_ms))?.checked_sub(batch)?;\n',
     '    let left = deadline.checked_sub(std::time::Duration::from_millis(spent_ms))?;\n', EDGE_T),
]

if __name__ == '__main__':
    run(MUTANTS)
