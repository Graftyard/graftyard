#!/usr/bin/env python3
"""M7-WP12's status pull (`decisions/DECISIONS.md`, "`status-pull`"): how `graft-ops` judges the vault's and
`graft-runners`' `GET /status` (`crates/release/src/status.rs`), how `graft-runners`' `status` object keeps a vCPU
stop (`workers/runners/box.mjs`), and how the executor bounds its own pages by the same rule (`crates/release/src/ops.rs`,
`page`; DECISIONS "`exec-pages`"). The Workers hosts that read and serve the status are wasm only: wasm clippy builds
them, no plant reaches them. Uses plant121's `run`. Run from the repository root:

    python3 tests/m0carried/plant453.py          # every mutant
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

STATUS = 'crates/release/src/status.rs'
BOX = 'workers/runners/box.mjs'
VLIB = 'workers/vault/src/lib.rs'
VAULT = ['cargo', 'test', '-q', '-p', 'graftyard-vault', '--test', 'vault', 'only_a_pass']
REL = ['cargo', 'test', '-q', '-p', 'graftyard-release', '--lib', 'status']
OPS = 'crates/release/src/ops.rs'
RUN = ['cargo', 'test', '-q', '-p', 'graftyard-release', '--lib', 'group::run']
NODE = ['node', '--test', 'workers/runners/tests/box.test.mjs']
MUTANTS = [
    ("a token compare that admits a prefix of the token", STATUS,
     '!want.is_empty() && got.len() == want.len()', '!want.is_empty() && got.len() <= want.len()', REL),
    ("an unset status token admits an empty bearer", STATUS,
     '    !want.is_empty() && got.len()', '    true && got.len()', REL),
    ("a vault status exactly at the stale bound pages as stale", STATUS,
     '    if age > VAULT_STALE_MS {', '    if age >= VAULT_STALE_MS {', REL),
    ("the vault's lag pages at its bound", STATUS,
     's.behind_ms.filter(|l| *l > VAULT_LAG_ALARM_MS)', 's.behind_ms.filter(|l| *l >= VAULT_LAG_ALARM_MS)', REL),
    ("the feed's age pages, so an idle install pages hourly", STATUS,
     's.behind_ms.filter(|l| *l > VAULT_LAG_ALARM_MS)', 's.lag_ms.filter(|l| *l > VAULT_LAG_ALARM_MS)', REL),
    ("missed copies are keyed without their total, so a new loss stays quiet", STATUS,
     '            format!("vault missed {}", s.missed),', '            "vault missed".to_string(),', REL),
    ("a pass that stops at its page bound does not say the feed has pages left", VLIB,
     '            r.more = true;\n            r.feed_left = true;\n', '            r.more = true;\n', VAULT),
    ("a vCPU stop pages however old it is", STATUS,
     's.stop.filter(|x| now.saturating_sub(x.at) <= RUNNERS_STALE_MS)', 's.stop', REL),
    ("a repeating page never repeats", STATUS,
     '        self.repeat.then_some(REPEAT_MS)', '        None', REL),
    ("a count page repeats hourly like a lasting cause", STATUS,
     '        self.repeat.then_some(REPEAT_MS)', '        Some(REPEAT_MS)', REL),
    ("the sweep after a webhook pass's stop hides it", BOX,
     'await o.ctx.storage.put(STATUS, s.stop || !prev?.stop ? s : { ...s, stop: prev.stop });',
     'await o.ctx.storage.put(STATUS, s);', NODE),
    ("the executor pages a lasting cause on every run", OPS,
     '    if e.ledger(&claim).await == [true] {', '    if e.ledger(&claim).await == [true] || true {', RUN),
    ("the executor pages a lasting cause once and never again", OPS,
     'crate::pager::causes([(key, Some(crate::status::REPEAT_MS))], e.now().0);',
     'crate::pager::causes([(key, None)], e.now().0);', RUN),
]

if __name__ == '__main__':
    run(MUTANTS)
