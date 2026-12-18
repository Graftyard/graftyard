#!/usr/bin/env python3
"""M8-WP4's GHES rows (`decisions/DECISIONS.md`, "`gql-edit`"): F166's release and asset lists (`crates/api/src/release.rs`),
F152's `lockLockable` and `unlockLockable` and F154's `milestone:` qualifier (`crates/api/src/graphql.rs`,
`crates/api/src/gql.rs`). Plants one mutant at a time, runs the tests that should catch it, and restores the file byte
for byte. Run from the repository root:

    python3 tests/m0carried/plant489.py          # every mutant
    python3 tests/m0carried/plant489.py 0 2      # by number
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

REL = 'crates/api/src/release.rs'
GQL = 'crates/api/src/gql.rs'
GRAPHQL = 'crates/api/src/graphql.rs'
BLOBS = ['cargo', 'gc', 'test', '-q', '-p', 'graftyard-api', '--test', 'blobs', '--', 'release_and_asset']
GH = ['cargo', 'gc', 'test', '-q', '-p', 'graftyard-api', '--test', 'surfaces', '--', 'gh_lock']
MUTANTS = [
    ("the release list shows drafts to a reader", REL,
     '.filter(|(_, rel)| drafts || !rel.rec.draft)', '', BLOBS),
    ("the release list keeps id order, not creation order", REL,
     'rows.sort_by_key(|(id, rel)| std::cmp::Reverse((rel.created, id.0.0)));', '', BLOBS),
    ("a draft's assets list for a reader", REL,
     'Some(rel) if !rel.rec.draft || sees_drafts(r) =>', 'Some(_) =>', BLOBS),
    ("lockLockable drops its reason", GRAPHQL,
     '(_, Some("SPAM")) => Some(LockReason::Spam),', '(_, Some("SPAM")) => Some(LockReason::Unspecified),', GH),
    ("a lock with no reason reads as RESOLVED", GQL,
     'L::Unspecified => None,', 'L::Unspecified => Some("RESOLVED"),', GH),
    ("unlockLockable locks", GRAPHQL,
     '("unlockLockable", _) => None,', '("unlockLockable", _) => Some(LockReason::Spam),', GH),
    ("search ignores milestone:", GQL,
     '&& milestone.is_none_or(|m| m.is_some() && m == graftyard_git::tiers::issue_milestone(r.meta, it.n))', '', GH),
    ("an unknown milestone title matches every issue", GQL,
     'milestone.is_none_or(|m| m.is_some() &&', 'milestone.is_none_or(|m| m.is_none() ||', GH),
    ("search splits a quoted title", GQL,
     'for term in search_terms(q) {', 'for term in q.split_whitespace().map(str::to_owned) {', GH),
    ("milestone: matches case-sensitively", GQL,
     'm.title.eq_ignore_ascii_case(v)', '*m.title == *v', GH),
    ("milestone: is served before 32.37", GQL,
     '"milestone" if r.dir.milestones() =>', '"milestone" =>', GH),
]

if __name__ == '__main__':
    run(MUTANTS)
