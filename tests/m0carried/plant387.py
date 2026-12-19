#!/usr/bin/env python3
"""`feed-watchdog` (F343, `decisions/DECISIONS.md`): planted bugs in the export feed's watchdog
(`crates/git/src/export.rs`, `ROUND_WATCHDOG_MS`; `workers/site/src/registry.rs`, `/export_round` and `alarm`). Plants
one mutant at a time, runs the tests that guard it, and restores the file byte for byte. Each line prints CAUGHT,
MISSED, or DID NOT COMPILE. Run from the repository root:

    python3 tests/m0carried/plant387.py          # every native mutant
    python3 tests/m0carried/plant387.py 0 1      # by number

The last mutant (the alarm queues no round) is caught only by
`tests/exportbed/run.sh` (it builds the site, about 13 minutes): `BED=1` with no numbers runs every mutant.
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

EXP = 'crates/git/src/export.rs'
REG = 'workers/site/src/registry.rs'
GIT = ['cargo', 'test', '-q', '-p', 'graftyard-git', '--test', 'export']
BED = ['bash', 'tests/exportbed/run.sh']

MUTANTS = [
    ("the watchdog fires inside the lease a failed claim left", EXP,
     'pub const ROUND_WATCHDOG_MS: u64 = ROUND_LEASE_MS + FEED_EVERY_MS;',
     'pub const ROUND_WATCHDOG_MS: u64 = FEED_EVERY_MS * 2;', GIT),
    ("the watchdog fires at the lease's last millisecond", EXP,
     'pub const ROUND_WATCHDOG_MS: u64 = ROUND_LEASE_MS + FEED_EVERY_MS;',
     'pub const ROUND_WATCHDOG_MS: u64 = ROUND_LEASE_MS - 1;', GIT),
    ("a feed that cannot claim never pages (LR-5)", EXP,
     'last_ms.is_some_and(|l| now_ms >= l.saturating_add(FEED_STOP_PAGE_MS))', 'last_ms.is_some_and(|_| false)', GIT),
    ("the watchdog's alarm queues no round", REG,
     '            match crate::export_feed::queue_round(&self.env, 0).await {',
     '            match async { Ok::<(), Error>(()) }.await {', BED),
]

if __name__ == '__main__':
    if len(sys.argv) == 1 and not os.environ.get('BED'):
        sys.argv += [str(i) for i in range(len(MUTANTS) - 1)]
    run(MUTANTS)
