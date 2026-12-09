#!/usr/bin/env python3
"""F337 (a)'s lag for GC's expiry (`crates/lookup/src/view.rs`, `seen_for`; `decisions/DECISIONS.md`,
"`flags-follow-enabled`"): a switch the view turns on waits `lag` from the first sight of its formats, and starts over
once they leave the view. Plants one mutant at a time, runs the test that should catch it, and restores the file byte
for byte. Run from the repository root:

    python3 tests/m0carried/plant475.py
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

V = 'crates/lookup/src/view.rs'
T = ['cargo', 'gc', 'test', '-q', '-p', 'graftyard-lookup', '--lib', 'view::']
MUTANTS = [
    ("the lag counts from the last read, not the first sight", V,
     '    now >= seen.entry(key).or_insert(now).saturating_add(lag)',
     '    now >= *seen.insert(key, now).get_or_insert(now) + lag', T),
    ("no lag", V,
     '    now >= seen.entry(key).or_insert(now).saturating_add(lag)',
     '    now >= *seen.entry(key).or_insert(now)', T),
    ("off keeps the first sight", V,
     '    if !on {\n        seen.remove(key);\n        return false;', '    if !on {\n        return false;', T),
]

if __name__ == '__main__':
    run(MUTANTS)
