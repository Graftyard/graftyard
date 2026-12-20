#!/usr/bin/env python3
"""F254 and F255 (`crates/git/src/import.rs`, `crates/git/src/migration.rs`, `crates/api/src/wire.rs`,
`cli/src/import.rs`; M7-WP6, BF-65): an import step's files commit only while importing and only once the driver
placed them, attachment links in imported bodies name this install, and an imported ghost author renders GHES's
`ghost`. Plants 438 to 442 (441 dropped), one mutant at a time; runs the tests that
should catch each and restores the file byte for byte. Run from the repository root:

    python3 tests/m0carried/plant438.py          # every mutant
    python3 tests/m0carried/plant438.py 0 2      # by number
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

I = 'crates/git/src/import.rs'
M = 'crates/git/src/migration.rs'
W = 'crates/api/src/wire.rs'
IMPORT = ['cargo', 'test', '-q', '-p', 'graftyard-git', '--test', 'import']
API = ['cargo', 'test', '-q', '-p', 'graftyard-api', '--test', 'surfaces', 'ghost']
MUTANTS = [
    # 438
    ("a step takes a file whose blob the driver never placed", I,
     '            if blob_of(&ev).is_some_and(|b| b.sites.is_empty()) {',
     '            if blob_of(&ev).is_some_and(|b| b.sites.is_empty() && b.bytes == u64::MAX) {', IMPORT),
    # 439
    ("a step with files still claims 32.56, so a member that reads only 32.56 decodes an Attachment tag it lacks", I,
     '        if self.batch.items.iter().any(|i| blob_of(&i.event).is_some()) {',
     '        if self.batch.items.iter().any(|i| blob_of(&i.event).is_some() && i.legacy < 0) {', IMPORT),
    # 440
    ("an imported body keeps the source host's attachment link", M,
     '                b = b.replace(from.as_str(), to);',
     '                let _ = to;', IMPORT),
    # 441 dropped (F256, `import-uploads`): no plan preflight is left to plant; a file rides the import route in pieces.
    # 442
    ("an imported ghost author renders as an account with no login, not GHES's ghost", W,
     '    if id == graftyard_git::import::GHOST || dir.purged(id) {\n        return ghost(h);\n    }\n',
     '    if dir.purged(id) {\n        return ghost(h);\n    }\n', API),
    # 438b, F406: a purged author keeps its own id
    ("a purged author renders with its own id, not the one ghost", W,
     '    if id == graftyard_git::import::GHOST || dir.purged(id) {\n',
     '    if id == graftyard_git::import::GHOST {\n', API),
]

if __name__ == '__main__':
    run(MUTANTS)
