#!/usr/bin/env python3
"""F302 (b) and (c), `spread-cold-overlap` and `write-wake-ahead` (`crates/lookup/src/lib.rs`, `overlap_pass` and
`wake_with`; `workers/edge/src/lib.rs`, `wake_of`): the leader read sent beside the members on a warm group, or for a
dump the leader never serves; no leader read beside the members on a cold group (BF-62 run 10's 1,300 ms of evicted
followers before its 300 ms leader read); a wake on a read-class request, or on a warm group, at the edge or in the
lookup; a wake that learns a config or leader from its answer; and a wake that walks on to another post after a
decline. The lookup mutants must fail `a_cold_groups_read_sends_the_leader_read` or
`a_wake_posts_one_probe_to_a_cold_group`, the edge ones `only_a_writes_guess_on_a_cold_group_is_woken`. Uses
plant121's `run`. Run from the repository root:

    python3 tests/m0carried/plant466.py          # every mutant
    python3 tests/m0carried/plant466.py 0 2      # by number
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

LOOKUP = 'crates/lookup/src/lib.rs'
EDGE = 'workers/edge/src/lib.rs'
OVERLAP_T = ['cargo', 'test', '-q', '-p', 'graftyard-lookup', '--lib', 'a_cold_groups_read_sends_the_leader_read']
WAKE_T = ['cargo', 'test', '-q', '-p', 'graftyard-lookup', '--lib', 'a_wake_posts_one_probe_to_a_cold_group']
EDGE_T = ['cargo', 'test', '-q', '-p', 'graftyard-edge', '--lib', 'only_a_writes_guess_on_a_cold_group_is_woken']
GATE = '    if !(to_leader && !body.get("q").is_some_and(leader_never_serves) && cold(chain, start)) {\n'
POST = '    let r = post(t, WAKE_PROBE.as_bytes()).await;\n'
MUTANTS = [
    ("the leader read goes beside the members on a warm group too", LOOKUP, GATE,
     '    if !(to_leader && !body.get("q").is_some_and(leader_never_serves)) {\n', OVERLAP_T),
    ("the leader read goes beside the members for a dump the leader never serves", LOOKUP, GATE,
     '    if !(to_leader && cold(chain, start)) {\n', OVERLAP_T),
    ("a cold group's members are asked first, as on a warm one", LOOKUP, GATE,
     '    if !(to_leader && !body.get("q").is_some_and(leader_never_serves) && cold(chain, start) && false) {\n',
     OVERLAP_T),
    ("a read-class request wakes its guess", EDGE,
     '    guess.filter(|g| write && cold(ChainId::Repo(g.id)))\n',
     '    guess.filter(|g| (write || !write) && cold(ChainId::Repo(g.id)))\n', EDGE_T),
    ("a warm group is woken", LOOKUP, '    if !cold(chain, now()) {\n        return None;\n',
     '    if !cold(chain, now()) && false {\n        return None;\n', WAKE_T),
    ("the wake learns the config and leader its answer names", LOOKUP, POST,
     POST + '    if let Some((_, v)) = &r {\n        learn_config(chain, v);\n        learn_leader_from_follower(chain, v);\n    }\n',
     WAKE_T),
    ("the wake walks on to another post after a decline", LOOKUP, POST,
     '    let r = match post(t.clone(), WAKE_PROBE.as_bytes()).await {\n'
     '        r if follower_answer_usable(r.as_ref().map(|(s, v)| (*s, v))) => r,\n'
     '        _ => post(t, WAKE_PROBE.as_bytes()).await,\n    };\n', WAKE_T),
]

if __name__ == '__main__':
    run(MUTANTS)
