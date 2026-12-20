#!/usr/bin/env python3
"""M8-WP4's F62 pulls (`decisions/DECISIONS.md`, "`gql-thread`"): GraphQL's `resolveReviewThread` and
`unresolveReviewThread` (`crates/api/src/graphql.rs`). Plants one mutant at a time, runs the tests that should catch it,
and restores the file byte for byte. Run from the repository root:

    python3 tests/m0carried/plant492.py          # every mutant
    python3 tests/m0carried/plant492.py 0 2      # by number
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

GRAPHQL = 'crates/api/src/graphql.rs'
WEB = ['cargo', 'gc', 'test', '-q', '-p', 'graftyard-api', '--test', 'surfaces', '--', 'web_pull_documents']
MUTANTS = [
    ("a reply's id names a thread", GRAPHQL,
     'CommentTarget::Review { n, .. } if row.reply_to.is_none() => Some((DbId(id.id()), n)),',
     'CommentTarget::Review { n, .. } => Some((DbId(id.id()), n)),', WEB),
    ("unresolve resolves", GRAPHQL,
     'resolved: field == "resolveReviewThread",', 'resolved: true,', WEB),
]

if __name__ == '__main__':
    run(MUTANTS)
