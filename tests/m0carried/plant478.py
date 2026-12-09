#!/usr/bin/env python3
"""R47's D and the Workflows probe (`crates/release/src/ops.rs`, `next`; `gate.rs`, `workflows_version` and
`judge_probe`; `decisions/DECISIONS.md`, "`starved-commits`" and "`workflows-probe`"): a starved step that commits with
no alarm, one that commits at its dwell instead of twice it, a Workflows day never probed, a probe that takes any
version, one that takes a 5xx, a probe of N before N+1 is deployed or inside `OVERRIDE_SETTLE` taken as a
breach (R47 row 4), and R0 at install giving the Workflows day no undo. Uses plant121's `run`. Run from the
repository root:

    python3 tests/m0carried/plant478.py          # every mutant
    python3 tests/m0carried/plant478.py 0 1      # by number
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

OPS = 'crates/release/src/ops.rs'
G = 'crates/release/src/gate.rs'
S = ['cargo', 'test', '-q', '-p', 'graftyard-release', '--lib', 'then_commits_alarmed']
P = ['cargo', 'test', '-q', '-p', 'graftyard-release', '--lib', 'a_workflows_day_is_judged']
W = ['cargo', 'test', '-q', '-p', 'graftyard-release', '--lib', 'a_workflows_day_after_install']
MUTANTS = [
    ("a starved step commits with no alarm", OPS,
     '            match alarm {\n                Some(why) => Action::Alarm { why: why.into(), then: Box::new(then) },',
     '            match alarm.filter(|_| false) {\n                Some(why) => Action::Alarm { why: why.into(), then: Box::new(then) },',
     S),
    ("a starved step commits at its dwell, not twice it", OPS,
     '                    let cap = Timestamp(start.0.saturating_add(2 * *dwell));',
     '                    let cap = Timestamp(start.0.saturating_add(*dwell));', S),
    ("a Workflows day is never probed", G,
     '        Intent::SiteDay { target: DayTarget::Workflows, release },\n    ) = (c.state, &c.intent.intent)\n    else {\n        return None;\n    };\n    crate::ops::version(fold, release, Script::Workflows)',
     '        Intent::SiteDay { target: DayTarget::Workflows, release },\n    ) = (c.state, &c.intent.intent)\n    else {\n        return None;\n    };\n    let _ = release;\n    None',
     P),
    ("the probe takes any version", G,
     '        if *status != 200 || v["status"] != "absent" || version != Some(n1.to_string().as_str()) {',
     '        if *status != 200 || v["status"] != "absent" {', P),
    ("the probe takes a 5xx", G,
     '        if *status != 200 || v["status"] != "absent" || version != Some(n1.to_string().as_str()) {',
     '        if v["status"] != "absent" && version != Some(n1.to_string().as_str()) {', P),
    ("a probe that answered before N+1 was deployed breaches", OPS,
     '    let lacks = split.iter().any(|(v, _)| !d.split.iter().any(|(x, _)| x == v));',
     '    let lacks = false;', W),
    ("a probe breaches inside OVERRIDE_SETTLE", OPS,
     '    lacks || (script == Script::Workflows && w.now.0 < d.created.0.saturating_add(OVERRIDE_SETTLE))',
     '    lacks', W),
    ("R0 recorded at install gives no running release, so the Workflows day carries no undo", 'crates/release/src/group.rs',
     '                        self.rolled.insert(*s, u.release);', '', W),
]

if __name__ == '__main__':
    run(MUTANTS)
