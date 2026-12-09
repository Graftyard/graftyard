#!/usr/bin/env python3
"""R47's (1), install records R0 (`crates/release/src/group.rs`, `check_signers`; `cli/src/genesis.rs`, `verify_r0`;
`decisions/DECISIONS.md`, "`install-release`"): the customer key signing R0's entries after an intent too, a deployed
module the folder lacks let through, a mismatched module let through, a folder module that is not deployed let
through, and a split deployment taken as R0. Uses plant121's `run`. Run from the repository root:

    python3 tests/m0carried/plant479.py          # every mutant
    python3 tests/m0carried/plant479.py 0 1      # by number
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

GR = 'crates/release/src/group.rs'
GE = 'cli/src/genesis.rs'
R = ['cargo', 'test', '-q', '-p', 'graftyard-release', '--lib', 'a_fresh_install_records_r0']
C = ['cargo', 'test', '-q', '-p', 'graftyard', 'install_records_r0']
MUTANTS = [
    ("the customer key signs R0's entries after an intent too", GR,
     '                if self.seen.is_empty() && e.sigs.first()',
     '                if e.sigs.first()', R),
    ("a deployed module the folder lacks is let through", GE,
     '                None => wrong.push(format!("{n} is deployed but not in R0\'s {folder}")),',
     '                None => {}', C),
    ("a module that differs is let through", GE,
     '                Some((_, w)) if sha(w) != sha(b) => {',
     '                Some((_, w)) if sha(w) != sha(b) && false => {', C),
    ("a folder module that is not deployed is let through", GE,
     '        for (m, _) in mods.iter().filter(|(m, _)| !got.iter().any(|(n, _)| n == m)) {',
     '        for (m, _) in mods.iter().filter(|_| false) {', C),
    ("a split deployment is taken as R0", GE,
     '        let [(vid, pct)] = split.as_slice() else {',
     '        let [(vid, pct), ..] = split.as_slice() else {', C),
]

if __name__ == '__main__':
    run(MUTANTS)
