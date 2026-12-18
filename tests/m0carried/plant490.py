#!/usr/bin/env python3
"""M8-WP4's F371 (`decisions/DECISIONS.md`, "`gql-state`"): GraphQL's `closeIssue`, `reopenIssue`, `closePullRequest`
and `reopenPullRequest` (`crates/api/src/graphql.rs`). Plants one mutant at a time, runs the tests that should catch it,
and restores the file byte for byte. Run from the repository root:

    python3 tests/m0carried/plant490.py          # every mutant
    python3 tests/m0carried/plant490.py 0 2      # by number
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

GRAPHQL = 'crates/api/src/graphql.rs'
GH = ['cargo', 'gc', 'test', '-q', '-p', 'graftyard-api', '--test', 'surfaces', '--', 'gh_close']
MUTANTS = [
    ("closeIssue drops NOT_PLANNED", GRAPHQL,
     '(false, Some("NOT_PLANNED")) => StateReason::NotPlanned,', '(false, Some("NOT_PLANNED")) => StateReason::Completed,',
     GH),
    ("reopen closes", GRAPHQL,
     'let open = field.starts_with("reopen");', 'let open = field.starts_with("close");', GH),
    ("an issue's id closes a pull request", GRAPHQL,
     '''.and_then(|id| item_of(r, id))
                .filter(|n| r.item(*n).is_some_and(|it| it.is_pull() == pull))
                .ok_or_else(|| not_found(field, "Could not resolve to a node with that global id."))?;
            let open''', '''.and_then(|id| item_of(r, id))
                .ok_or_else(|| not_found(field, "Could not resolve to a node with that global id."))?;
            let open''', GH),
    ("an unknown stateReason closes as completed", GRAPHQL,
     '(false, None | Some("COMPLETED" | "DUPLICATE")) => StateReason::Completed,',
     '(false, _) => StateReason::Completed,', GH),
]

if __name__ == '__main__':
    run(MUTANTS)
