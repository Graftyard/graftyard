#!/usr/bin/env python3
"""R47's `OpsRoll` gate (`crates/release/src/gate.rs`, `roll_versions` and `OpsTally`; `decisions/DECISIONS.md`,
"`ops-errors`"): an `OpsRoll` left pending, an edge isolate that counts `graft-ops`'s answers under any roll, one
that keeps what it counted before the roll, and one that flushes only by time, so a burst rides one flush. Uses
plant121's `run`. Run from the repository root:

    python3 tests/m0carried/plant473.py          # every mutant
    python3 tests/m0carried/plant473.py 0 1      # by number
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

G = 'crates/release/src/gate.rs'
R = ['cargo', 'test', '-q', '-p', 'graftyard-release', '--lib', 'an_ops_roll_is_judged']
MUTANTS = [
    ("an OpsRoll's gate stays pending", G,
     '    | Intent::McpRoll { .. }\n    | Intent::OpsRoll { .. }\n    | Intent::ControllerRoll { .. }) = c.intent.intent',
     '    | Intent::McpRoll { .. }\n    | Intent::ControllerRoll { .. }) = c.intent.intent', R),
    ("the edge counts graft-ops's answers under any roll", G,
     '        if !roll_versions(fold).is_some_and(|(s, _, _)| s == Script::Ops) {\n            self.pending',
     '        if roll_versions(fold).is_none() {\n            self.pending', R),
    ("the edge keeps what it counted before the roll", G,
     '            self.pending = ScriptErrors::default();\n            return None;\n        }\n        count_answer(',
     '            count_answer(&mut self.pending, ran, status);\n            return None;\n        }\n        count_answer(', R),
    ("the edge flushes only by time, so a burst rides one flush", G,
     '        if now < self.flushed + FLUSH_MS && calls(&self.pending) < FLUSH_CALLS_MAX {\n            return None;\n        }\n        self.flushed = now;\n        let counts',
     '        if now < self.flushed + FLUSH_MS {\n            return None;\n        }\n        self.flushed = now;\n        let counts', R),
]

if __name__ == '__main__':
    run(MUTANTS)
