#!/usr/bin/env python3
"""`warm-start` (`decisions/DECISIONS.md`): an uncached dependency chain rides the `/read_many` to the site that leads its
siblings as a guessed member there, and `relayed` stays the only gate, so a wrong guess is read directly at the leader
its `NotLeader` named (`crates/lookup/src/lib.rs`, `read_many_groups`, `read_many_split`). Uses plant121's `run`. Run
from the repository root:

    python3 tests/m0carried/plant488.py          # every mutant
    python3 tests/m0carried/plant488.py 0 2      # by number
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

L = 'crates/lookup/src/lib.rs'
LT = ['cargo', 'test', '-q', '-p', 'graftyard-lookup', '--lib', 'read_many']
MUTANTS = [
    ("a relayed answer from a wrong-site guess is kept", L,
     '        && meta("leader").and_then(Value::as_u64) == Some(u64::from(to.site.0))\n', '', LT),
    ("a relayed NotLeader teaches nothing, so the wrong guess walks", L,
     '            if let Some(nl) = body.pointer("/error/notLeader") {\n',
     '            if let Some(nl) = body.pointer("/error/notLeader").filter(|_| false) {\n', LT),
    ("a kept relayed answer leaves the chain uncached for the next batch", L,
     '                        e.answered = Some(to.clone());\n', '                        let _ = to;\n', LT),
    ("a cold chain is never guessed into a call", L,
     '    for c in cold {\n', '    for c in cold.into_iter().filter(|_| false) {\n', LT),
    ("a kind with no cached sibling guesses nothing (F362 (c), main before the home guess)", L,
     '            None => home(c),\n', '            None => home(c).filter(|_| false),\n', LT),
    ("a guessed site with no cached call is dropped, so a fully cold batch forms no call", L,
     '        if let Some(t) = site.and_then(|s| guess(c, s)) {\n            by_site.entry(t.site).or_default().push((c, t));\n',
     '        if let Some(t) = site.and_then(|s| guess(c, s))\n            && let Some(g) = by_site.get_mut(&t.site)\n'
     '        {\n            g.push((c, t));\n', LT),
]

if __name__ == '__main__':
    run(MUTANTS)
