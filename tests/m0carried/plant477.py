#!/usr/bin/env python3
"""R47's B, the signed dwell (`crates/release/src/group.rs`, `check_intent`; `ops.rs`, `steps`; `types.rs`, the
codec; `decisions/DECISIONS.md`, "`intent-dwell`"): a dwell accepted before 0x30.3 is enabled, a floor checked on the
step dwell only, a dwell on an intent that rolls no release, `graft-ops` running its own dwells over the signed ones,
and a dwell intent encoded under the old tag. Uses plant121's `run`. Run from the repository root:

    python3 tests/m0carried/plant477.py          # every mutant
    python3 tests/m0carried/plant477.py 0 1      # by number
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

GR = 'crates/release/src/group.rs'
OPS = 'crates/release/src/ops.rs'
TY = 'crates/release/src/types.rs'
R = ['cargo', 'test', '-q', '-p', 'graftyard-release', '--lib', 'a_signed_dwell']
REL = ['cargo', 'test', '-q', '-p', 'graftyard-release', '--lib']
MUTANTS = [
    ("a dwell is accepted before FormatsEnable 0x30.3", GR,
     '            if !self.enabled.contains(&crate::ops::DWELL_FORMAT) {',
     '            if false && !self.enabled.contains(&crate::ops::DWELL_FORMAT) {', R),
    ("the floor checks the step dwell only", GR,
     '            if d.step < floor.step || d.first_day < floor.first_day {',
     '            if d.step < floor.step {', R),
    ("a dwell rides an intent that rolls no release", GR,
     '            if i.intent.release().is_none() {\n                return Err(refuse(format!("a {} carries no dwell"',
     '            if false && i.intent.release().is_none() {\n                return Err(refuse(format!("a {} carries no dwell"',
     R),
    ("graft-ops runs its own dwells over the signed ones", OPS,
     '        Some(d) => Dwell { step: d.step, first_day: d.first_day, ..dwell },',
     '        Some(_) => dwell,', R),
    ("a dwell intent encodes under the old tag", TY,
     '            e.u8(if i.dwell.is_some() { 24 } else { 2 });',
     '            e.u8(2);', REL),
]

if __name__ == '__main__':
    run(MUTANTS)
