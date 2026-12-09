#!/usr/bin/env python3
"""`feed-round-lease` (F341, `decisions/DECISIONS.md`): planted bugs in the export feed's round lease
(`crates/git/src/export.rs`, `round_due`; `workers/site/src/export_feed.rs` and `registry.rs`, `/export_round`) and in
the vault's skip of a repeated feed object (`export::repeats`, `workers/vault/src/lib.rs`, `pass_until`). Plants one
mutant at a time, runs the tests that guard it, and restores the file byte for byte. Each line prints CAUGHT, MISSED,
or DID NOT COMPILE. Run from the repository root:

    python3 tests/m0carried/plant386.py          # every native mutant
    python3 tests/m0carried/plant386.py 0 2      # by number

The last two mutants (the claim takes no lease, a round's end leaves its lease) are caught only by
`tests/exportbed/run.sh` (it builds the site, about 11 minutes): `BED=1` with no numbers runs every mutant.
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

EXP = 'crates/git/src/export.rs'
FEED = 'workers/site/src/export_feed.rs'
REG = 'workers/site/src/registry.rs'
VLIB = 'workers/vault/src/lib.rs'
GIT = ['cargo', 'test', '-q', '-p', 'graftyard-git', '--test', 'export']
SITE = ['cargo', 'test', '-q', '-p', 'graftyard-site', '--lib', '--', 'export_feed']
VAULT = ['cargo', 'test', '-q', '-p', 'graftyard-vault', '--test', 'vault']
BED = ['bash', 'tests/exportbed/run.sh']

MUTANTS = [
    ("a claim ignores an unfinished round's lease", EXP,
     '        && lease_ms.is_none_or(|l| now_ms.saturating_sub(l) >= ROUND_LEASE_MS)\n', '\n', GIT),
    ("a dead round's lease holds the feed for good", EXP,
     '        && lease_ms.is_none_or(|l| now_ms.saturating_sub(l) >= ROUND_LEASE_MS)\n',
     '        && lease_ms.is_none()\n', GIT),
    ("an older round's end clears a newer round's lease", FEED,
     '"DELETE FROM export_lease WHERE k = 0 AND at = ?"', '"DELETE FROM export_lease WHERE k = 0 OR at = ?"', SITE),
    ("the vault refuses a repeated object for good", VLIB,
     '            if export::repeats(&o, &st.feed.cursors) {\n',
     '            if false && export::repeats(&o, &st.feed.cursors) {\n', VAULT),
    ("an object that reaches one index past a cursor counts as a repeat", EXP,
     "    o.batch.chains.iter().all(|(c, to)| *to <= cursors.get(*c))",
     "    o.batch.chains.iter().all(|(c, to)| to.0 <= cursors.get(*c).0 + 1)", VAULT),
    ("an object that repeats one chain counts as a repeat whole", EXP,
     "    o.batch.chains.iter().all(|(c, to)| *to <= cursors.get(*c))",
     "    o.batch.chains.iter().any(|(c, to)| *to <= cursors.get(*c))", VAULT),
    ("a skipped repeat leaves the vault's position before it", VLIB,
     '                st.feed.advance(&o.batch);\n                r.repeated.push(pos);\n',
     '                r.repeated.push(pos);\n', VAULT),
    ("the claim takes no lease", REG,
     '                sql.exec(crate::export_feed::LEASE_PUT, vec![(now as i64).into()])?;\n', '', BED),
    ("a round's end leaves its lease", REG,
     '                sql.exec(crate::export_feed::LEASE_END, vec![lease.into()])?;\n', '                let _ = lease;\n', BED),
]

if __name__ == '__main__':
    if len(sys.argv) == 1 and not os.environ.get('BED'):
        sys.argv += [str(i) for i in range(len(MUTANTS) - 2)]
    run(MUTANTS)
