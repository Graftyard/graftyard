#!/usr/bin/env python3
"""F334 P1, the group front's edge half (`crates/lookup/src/front.rs`; `decisions/DECISIONS.md`, "`group-front`"): an
answer the edge cannot read taken as a commit's result instead of sent direct, a member's error taken as no outcome,
no outcome taken as a member's error, and the edge's `/commit` body or first send not reaching the front as it was
sent, so the leader would get other bytes than a direct send. Uses plant121's `run`. Run from the repository root:

    python3 tests/m0carried/plant480.py          # every mutant
    python3 tests/m0carried/plant480.py 0 1      # by number
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

F = 'crates/lookup/src/front.rs'
T = ['cargo', 'test', '-q', '-p', 'graftyard-lookup', '--lib', 'front::']
MUTANTS = [
    ("an unreadable or noFront answer is taken as done, not sent direct", F,
     '    FrontAnswer::Direct\n}\n\n/// The front\'s answer body for',
     '    FrontAnswer::Done(Ok(v.clone()))\n}\n\n/// The front\'s answer body for', T),
    ("a member's error comes back as no outcome", F,
     '        return FrontAnswer::Done(Err(Ok(e.clone())));',
     '        return FrontAnswer::Done(Err(Err(e.to_string())));', T),
    ("no outcome comes back as a member's error", F,
     '        Err(Err(t)) => json!({ "failed": t }),', '        Err(Err(t)) => json!({ "error": t }),', T),
    ("the front gets the first send in place of the body", F,
     '        "chain": chain, "record": record, "colo": colo, "site": site.0, "body": text(body),',
     '        "chain": chain, "record": record, "colo": colo, "site": site.0,\n'
     '        "body": hooks.first.map_or_else(|| text(body), text),', T),
]

if __name__ == '__main__':
    run(MUTANTS)
