#!/usr/bin/env python3
"""`vault-gc-runs` (`decisions/DECISIONS.md`, F232): the vault adds the packs a guarded GC run replaced to its GC
candidates at the run's time plus its keep (its consumed packs and the pushed stored packs at or below the chain's last
promotion, and at the first run the vault's own copies from before the chain's `Start`), and only a test-faults vault
takes a chain's shortened windows (`workers/vault/src/lib.rs`, `absorb`, `VaultState::collected`, `pass`).
Uses plant121's `run`. Run from the repository root:

    python3 tests/m0carried/plant370.py          # every mutant
    python3 tests/m0carried/plant370.py 0 2      # by number
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

V = 'workers/vault/src/lib.rs'
T = ['cargo', 'test', '-q', '-p', 'graftyard-vault', '--test', 'vault', 'a_gc_run_s_replaced_packs']
W = ['cargo', 'test', '-q', '-p', 'graftyard-vault', '--test', 'vault', 'only_a_test_faults_vault']
MUTANTS = [
    ("a run covers every pushed pack, above the promotion too", V,
     'pushed.into_iter().partition(|(i, _)| *i <= covered)', 'pushed.into_iter().partition(|(i, _)| *i <= Index(u64::MAX))', T),
    ("a 32.45 Collect adds candidates", V,
     'RepoEvent::Gc(GcEvent::Collect(c)) if e.format >= REPO_FORMAT_GC_GUARD =>',
     'RepoEvent::Gc(GcEvent::Collect(c)) =>', T),
    ("the first run takes every pack the vault holds, not only those from before Start", V,
     '                && id.time() < start', '                && id.time() <= Timestamp(u64::MAX)', T),
    ("a run's packs join at its time, not its keep", V,
     '        let after = Timestamp(at.0.saturating_add(keep_ms));', '        let after = at;', T),
    ("a product vault takes the install's shortened windows", V,
     '    cfg!(feature = "test-faults")', '    true', W),
]

if __name__ == '__main__':
    run(MUTANTS)
