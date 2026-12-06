#!/usr/bin/env python3
"""F302 fix 3b, the site half (`workers/site/src/feed.rs`, `lead_following`; `decisions/DECISIONS.md`,
"`feed-ring-miss-retry`"): a leader on the ring-miss fallback that follows with its applied index behind its commit,
one still lagging on the gap it marked as a follower, and one installing a snapshot that follows. Each must fail
`a_leader_follows_on_its_own_log_and_still_lags_while_applied_is_behind_commit`. Uses plant121's `run`. Run from the
repository root:

    python3 tests/m0carried/plant465.py          # every mutant
    python3 tests/m0carried/plant465.py 0 2      # by number
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

FEED = 'workers/site/src/feed.rs'
SITE_T = ['cargo', 'test', '-q', '-p', 'graftyard-site', '--features', 'test-faults', '--lib', 'a_leader_follows_on_its_own_log']
MUTANTS = [
    ("a leader whose applied is behind its commit follows", FEED,
     '    if applied < commit { f.behind_cursor() } else { f }\n', '    let _ = (applied, commit);\n    f\n', SITE_T),
    ("a leader keeps the gap it marked as a follower", FEED,
     '    let f = Following { gap: false, ..f };\n', '    let f = Following { ..f };\n', SITE_T),
    ("a leader installing a snapshot follows", FEED,
     '    let f = Following { gap: false, ..f };\n', '    let f = Following { gap: false, installing: false, ..f };\n', SITE_T),
]

if __name__ == '__main__':
    run(MUTANTS)
