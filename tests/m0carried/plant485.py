#!/usr/bin/env python3
"""`vault-copy-cron` (`decisions/DECISIONS.md`), the second cron and its status: `graftyard vault init` and
`vault upgrade` set both crons (`cli/src/vault.rs`), and `graft-ops` pages when the copy invocation's status is stale or
missing, or its pass failed (`crates/release/src/status.rs`, `vault_alarms`, `merged`). The Worker's dispatch on
`controller.cron` is wasm only: `tests/vaultbed/run.sh` drives both crons and a third that does nothing. Uses
plant121's `run`. Run from the repository root:

    python3 tests/m0carried/plant485.py          # every mutant
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

CLI = 'cli/src/vault.rs'
STATUS = 'crates/release/src/status.rs'
VAULT = ['cargo', 'test', '-q', '-p', 'graftyard', '--bin', 'graftyard', 'vault::']
REL = ['cargo', 'test', '-q', '-p', 'graftyard-release', '--lib', 'status']
MUTANTS = [
    ("vault init sets only the feed's cron, so no copy ever runs", CLI,
     '    cf.put_schedules(a.script, &CRONS)?;\n    if status.is_some() {',
     '    cf.put_schedules(a.script, &CRONS[..1])?;\n    if status.is_some() {', VAULT),
    ("vault upgrade leaves the triggers, so an older vault never gains its copy cron", CLI,
     '    cf.put_schedules(a.script, &CRONS)?;\n    println!("  {}: release {release} uploaded',
     '    println!("  {}: release {release} uploaded', VAULT),
    ("a copy invocation that never ran pages nothing", STATUS,
     '    let (copy_at, copy_error) = copy.map_or((0, None), |c| (c.at, c.error));',
     '    let (copy_at, copy_error) = copy.map_or((u64::MAX, None), |c| (c.at, c.error));', REL),
    ("a stale copy status pages nothing", STATUS,
     '    if let Some(at) = s.copy_at.filter(|at| now.saturating_sub(*at) > VAULT_STALE_MS) {',
     '    if let Some(at) = s.copy_at.filter(|_| false) {', REL),
    ("a failed copy pass pages nothing", STATUS,
     '    if let Some(e) = &s.copy_error {', '    if let Some(e) = &None::<String> {', REL),
]

if __name__ == '__main__':
    run(MUTANTS)
