#!/usr/bin/env python3
"""F302 option 2, `write-authz-once` (`workers/edge/src/lib.rs`, `resolved_authz`; `workers/edge/src/api.rs`,
`authz_or`): a write's authz stage that reads the owner's `Authz` again though its own `resolve` read it (BF-62 run
11's 909 ms); a stage that takes a fold read for another owner, or under another record, than the repository's; and a
stage that takes nothing and reads nothing when `resolve` read no fold. Each must fail
`a_writes_authz_stage_takes_its_own_resolves_fold_and_reads_otherwise`. Uses plant121's `run`. Run from the
repository root:

    python3 tests/m0carried/plant467.py          # every mutant
    python3 tests/m0carried/plant467.py 0 2      # by number
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

LIB = 'workers/edge/src/lib.rs'
API = 'workers/edge/src/api.rs'
T = ['cargo', 'test', '-q', '-p', 'graftyard-edge', '--lib', 'a_writes_authz_stage_takes_its_own_resolves_fold']
FIND = '    held?.iter().find(|(a, r, _)| *a == owner && r == record).map(|(_, _, f)| f.clone())\n'
MUTANTS = [
    ("the authz stage reads again though resolve read the fold", API,
     '        Some(f) => Some(f),\n        None => read.await.ok().flatten(),\n',
     '        Some(_) | None => read.await.ok().flatten(),\n', T),
    ("a fold read for another owner is taken", LIB, FIND,
     '    held?.iter().find(|(_, r, _)| r == record).map(|(_, _, f)| f.clone())\n', T),
    ("a fold read under another record is taken", LIB, FIND,
     '    held?.iter().find(|(a, _, _)| *a == owner).map(|(_, _, f)| f.clone())\n', T),
    ("a request whose resolve read no fold reads none in the stage either", API,
     '        None => read.await.ok().flatten(),\n', '        None => None,\n', T),
]

if __name__ == '__main__':
    run(MUTANTS)
