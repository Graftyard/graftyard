#!/usr/bin/env python3
"""F337 (a)'s advisory edge check (`cli/src/release.rs`, `edge_reads`; `decisions/DECISIONS.md`,
"`flags-follow-enabled`"): `release entry` builds a `FormatsEnable` of 16.3 or 17.3 only with `--entries` and only once
every edge release the group records reads it. Plants one mutant at a time, runs the test that should catch it, and
restores the file byte for byte. Run from the repository root:

    python3 tests/m0carried/plant476.py
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

R = 'cli/src/release.rs'
T = ['cargo', 'gc', 'test', '-q', '-p', 'graftyard', '--bin', 'graftyard', 'a_formats_enable_entry']
MUTANTS = [
    ("the edge's release is not checked", R,
     '        edge_reads(&replay(&t, entries)?.fold, *format)?;', '        let _ = (replay(&t, entries)?, format);', T),
    ("an upload naming no edge version counts as the edge's", R,
     '        let edge = |u: &graftyard_release::Upload| u.versions.iter().any(|(s, _)| *s == Script::Edge);',
     '        let edge = |_: &graftyard_release::Upload| true;', T),
    ("an edge release that does not read the format passes", R,
     '        if !fold.uploads.get(&r.0).is_some_and(|u| u.reads.contains(&format)) {',
     '        if fold.uploads.get(&r.0).is_none() {', T),
    ("17.3 needs no check", R,
     'const EDGE_DECODES: [Format; 2] = [Format { family: 0x10, version: 3 }, Format { family: 0x11, version: 3 }];',
     'const EDGE_DECODES: [Format; 2] = [Format { family: 0x10, version: 3 }, Format { family: 0x10, version: 3 }];', T),
]

if __name__ == '__main__':
    run(MUTANTS)
