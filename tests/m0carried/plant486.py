#!/usr/bin/env python3
"""F349, the front probe (`crates/release/src/gate.rs`, `judge_front_probe` and `with_probe`; `ops.rs`, `unread`;
`workers/front/src/lib.rs`, `fetch`; `decisions/DECISIONS.md`, "`front-probe`"): a probe that takes F348's 404, one that
takes N's version, one that takes a meta that never reached the edge, a quiet roll's starved count left starved after a
probe pass, a front probe's breach taken inside `OVERRIDE_SETTLE`, a front from before the version report read as
`Pending`, which would hold its roll forever, a short probe that hides a count breach, a probe with no `User-Agent`, a log that labels a breach left unread
inside `OVERRIDE_SETTLE` as a breach, and a front that
counts its probes in `GATE_ERRORS`. `edge-probe`'s: an `EdgeRoll` not probed, the edge's version taken without the front's
report that it sent the override, an uploaded `graft-ops` that drops `FRONT`'s props, and a front that passes a client's
override, or one naming other scripts, to the edge. The last runs tests/frontprobe (it builds the front, about a minute). Uses plant121's `run`. Run from the repository root:

    python3 tests/m0carried/plant486.py          # every mutant
    python3 tests/m0carried/plant486.py 0 1      # by number
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

OPS = 'crates/release/src/ops.rs'
G = 'crates/release/src/gate.rs'
T = ['cargo', 'test', '-q', '-p', 'graftyard-release', '--lib', 'a_quiet_front_roll_is_judged']
BED = ['bash', 'tests/frontprobe/run.sh']
EDGE_T = ['cargo', 'test', '-q', '-p', 'graftyard-release', '--lib', 'a_quiet_edge_roll_is_judged']
CHECK = '        if a.status != 200 || !body_ok || a.version.as_deref().is_some_and(|x| x != n1s) {'
MUTANTS = [
    ("the probe takes a 4xx (F348's 404)", G, CHECK,
     '        if a.status >= 500 || a.version.as_deref().is_some_and(|x| x != n1s) {', T),
    ("the probe takes any version", G, CHECK, '        if a.status != 200 || !body_ok {', T),
    ("the probe takes a meta with no edge behind it", G,
     '            _ => v["installed_version"] == PROBE_GHES_VERSION && a.edge.is_some(),',
     '            _ => v["installed_version"] == PROBE_GHES_VERSION,', T),
    ("a probe pass leaves a starved count starved", G,
     '        (Some(Gate::Pass), Gate::Starved(_)) => Gate::Pass,\n', '', T),
    ("a front probe's breach is taken inside OVERRIDE_SETTLE", OPS,
     '    lacks || (why.starts_with(GATE_PROBE) && w.now.0 < d.created.0.saturating_add(OVERRIDE_SETTLE))',
     '    lacks || (script == Script::Workflows && w.now.0 < d.created.0.saturating_add(OVERRIDE_SETTLE))', T),
    ("a front from before the version report is Pending, so its roll never steps", G,
     '    (!unversioned).then_some(Gate::Pass)',
     '    Some(if unversioned { Gate::Pending } else { Gate::Pass })', T),
    ("a short probe (Pending) hides a count breach", G,
     '        (Some(probe @ Gate::Breach(_)), _) => probe,\n        (_, count @ Gate::Breach(_)) => count,\n',
     '', T),
    ("the probe sends no User-Agent, so the edge answers GHES's 403 (attempt 14)", G,
     '        ("user-agent", PROBE_USER_AGENT.to_string()),\n', '        ("x-no-user-agent", PROBE_USER_AGENT.to_string()),\n', T),
    ("the log labels a breach left unread inside OVERRIDE_SETTLE as a breach (attempt 15)", OPS,
     '    } else if why.starts_with(GATE_PROBE) && now.0 < d.created.0.saturating_add(OVERRIDE_SETTLE) {',
     '    } else if why.starts_with(GATE_PROBE) && now.0 < d.created.0 {', T),
    ("graft-front counts its probes in GATE_ERRORS", 'workers/front/src/lib.rs',
     '    if !probe {\n        count(&env, &ctx, &sites, to, ran.as_deref(), Some(res.status_code()));\n    }\n',
     '    count(&env, &ctx, &sites, to, ran.as_deref(), Some(res.status_code()));\n', BED),
    # `edge-probe` (2026-12-18).
    ("an EdgeRoll is not probed, so a quiet edge roll commits unjudged", G,
     '    matches!(s, Script::Edge | Script::Front | Script::Mcp).then_some((s, n1))',
     '    matches!(s, Script::Front | Script::Mcp).then_some((s, n1))', EDGE_T),
    ("the edge's version counts without the front's report that it sent the override", G,
     '        Script::Edge => header(PROBE_OVERRIDE_HEADER).and(edge.clone()),',
     '        Script::Edge => edge.clone(),', EDGE_T),
    ("an uploaded graft-ops drops FRONT's probe props", OPS,
     '        (Script::Ops, "FRONT") => Some(json!({ crate::gate::PROBE_PROPS: true })),\n', '',
     ['cargo', 'test', '-q', '-p', 'graftyard-release', '--lib', 'f348_only_a_site_s_edge_binding']),
    ("graft-front passes any request's edge override on (a client picks the edge's version)", 'workers/front/src/lib.rs',
     '    let edge_override = brought.filter(|o| from_ops && to == Script::Edge && pin.is_none() && names_edge(o));',
     '    let edge_override = brought.filter(|o| to == Script::Edge && pin.is_none() && names_edge(o));', BED),
    ("graft-front passes an override that names other scripts too", 'workers/front/src/lib.rs',
     "    let names_edge = |o: &String| o.strip_prefix(&format!(\"{edge_script}=\\\"\")).is_some_and(|v| !v.contains(','));",
     "    let names_edge = |o: &String| o.contains(&edge_script);", BED),
]

if __name__ == '__main__':
    run(MUTANTS)
