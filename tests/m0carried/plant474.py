#!/usr/bin/env python3
"""F337 (a)'s switch rule (`crates/lookup/src/view.rs`, `switch`; `decisions/DECISIONS.md`, "`flags-follow-enabled`"):
a site feature switch is on by its variable or once the `Release` view enabled every format it writes. Plants one mutant
at a time, runs the test that should catch it, and restores the file byte for byte. Run from the repository root:

    python3 tests/m0carried/plant474.py
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

V = 'crates/lookup/src/view.rs'
T = ['cargo', 'gc', 'test', '-q', '-p', 'graftyard-lookup', '--lib', 'view::']
MUTANTS = [
    ("one enabled format of two turns a switch on", V,
     '        && needs.iter().all(|f| enabled.contains(', '        && needs.iter().any(|f| enabled.contains(', T),
    ("a switch that names no format is on by the view", V,
     '    !needs.is_empty()\n        && needs.iter()', '    needs.iter()', T),
    ("any variable value turns a switch on", V,
     '    var == Some("1") || with(|r| enabled_all(&r.fold.enabled, needs))',
     '    var.is_some() || with(|r| enabled_all(&r.fold.enabled, needs))', T),
]

if __name__ == '__main__':
    run(MUTANTS)
