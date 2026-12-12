#!/usr/bin/env python3
"""F334 P3, the group front follows the leader (`crates/lookup/src/front.rs`, `stays`, `front_answer`;
`crates/raft/tests/common/sim.rs`, `Edge::fronts`; `decisions/DECISIONS.md`, "`group-front`"): a front that sends to
a leader on another site, a `noFront` for a moved leader handed to the client as a member's error, and, in the
simulator, a reset front's command sent again under a new request id (the history is not linearizable) and the
edge's re-send of a reset front's command marking its receipt missed before the front's open send was due (seed 10003
forwards a command, BF-14). Uses plant121's `run`. Run from
the repository root:

    python3 tests/m0carried/plant482.py          # every mutant
    python3 tests/m0carried/plant482.py 0 1      # by number
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

F = 'crates/lookup/src/front.rs'
S = 'crates/raft/tests/common/sim.rs'
T = ['cargo', 'test', '-q', '-p', 'graftyard-lookup', '--lib', 'front::']
SIM = ['cargo', 'test', '-q', '-p', 'graftyard-raft', '--release', '--test', 'sim', 'writes_through_a_front']
SIM_SEED = ['cargo', 'test', '-q', '-p', 'graftyard-raft', '--release', '--test', 'sim', 'a_reset_front_s_command']
MUTANTS = [
    ("a front sends to a leader on any site", F,
     '    t.site == site\n}', '    let _ = (site, t);\n    true\n}', T),
    ("a moved leader's noFront reaches the client as a member's error", F,
     '        Err(Ok(e)) if e.get(NO_FRONT).is_some() => e.clone(),\n', '', T),
    # Dropped: "the simulator's front keeps sending after the leader moved". The model's front sends to the receipt's
    # target as the edge would, so that mutant changes no message; mutant 0 covers the site rule (`stays`).
    ("a reset front's command is sent again under a new request id", S,
     '            o.front = None;\n            o.wait = None;\n',
     '            o.front = None;\n            o.wait = None;\n            self.next_id += 1;\n'
     '            o.id = RequestId(graftyard_raft::Ulid(self.next_id));\n'
     '            if let Some(r) = o.receipt.as_mut() {\n'
     '                *r = Receipt::new(o.id, r.call().2.clone(), r.target(), Colo(o.client as u32 + 1));\n'
     '            }\n', SIM),
    ("a reset front's command misses its receipt before the front's open send is due", S,
     '            o.retry_at = Timestamp((self.now.0 + graftyard_raft::CALL_DEADLINE.as_millis() as u64).max(open));\n',
     '            o.retry_at = Timestamp(self.now.0 + graftyard_raft::CALL_DEADLINE.as_millis() as u64 + 0 * open);\n',
     SIM_SEED),
]

if __name__ == '__main__':
    run(MUTANTS)
