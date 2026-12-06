#!/usr/bin/env python3
"""M7-WP14's deployments, piece 2 (`tests/m7/results/m7-wp14-deployments-design.md`, "Piece 2"): the deployment
commands and `RunOwner`'s `RunChecksCmd` deployments (`crates/git/src/deployments.rs`). The mutants: a job's status
moving back, an active deployment deleted among others, a failing required context accepted, a job deployed again
on a replayed round, a run-created environment overwriting the rules of an existing one, and a later status of a job
re-creating an environment an admin deleted (found by envbed). Uses plant121's `run`.
Run from the repository root:

    python3 tests/m0carried/plant461.py          # every mutant
    python3 tests/m0carried/plant461.py 0 2      # by number
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

D = 'crates/git/src/deployments.rs'
T = ['cargo', 'test', '-q', '-p', 'graftyard-git', '--test', 'deployments']
MUTANTS = [
    ("a job's deployment status moves back", D,
     'if last(v.meta(), dep).is_some_and(|l| l.state.rank() >= s.state.rank()) {',
     'if last(v.meta(), dep).is_some_and(|l| l.state == s.state) {',
     T + ['a_jobs_deployment_is_written_once_and_its_statuses_only_move_forward']),
    ("an active deployment is deleted among others", D,
     '    if active && count(v.meta()) > 1 {', '    if active && count(v.meta()) > 100 {',
     T + ['auto_inactive_and_the_delete_rule']),
    ("a failing required context is accepted", D,
     '    if !failed.is_empty() {', '    if failed.len() > 1 {',
     T + ['required_contexts_read_the_latest_status_and_check_run_per_context']),
    ("a job is deployed again on a replayed round", D,
     '        let dep = match job_deployment(v.meta(), s.job) {', '        let dep = match None::<DbId> {',
     T + ['a_jobs_deployment_is_written_once_and_its_statuses_only_move_forward']),
    ("a run-created environment overwrites an existing one's rules", D,
     '                if environment(v.core(), &s.env).is_none() && environments(v.core()).len() < ENVIRONMENTS_MAX {',
     '                if environments(v.core()).len() < ENVIRONMENTS_MAX {',
     T + ['a_jobs_deployment_is_written_once_and_its_statuses_only_move_forward']),
    ("a later status re-creates an environment an admin deleted", D,
     '        let dep = match job_deployment(v.meta(), s.job) {\n            Some(id) => id,',
     '        let dep = match job_deployment(v.meta(), s.job) {\n'
     '            Some(id) if environment(v.core(), &s.env).is_none() => {\n'
     '                let id2 = v.next_id(Tier::Core)?;\n'
     '                let at = v.at();\n'
     '                let record = EnvironmentRecord { id: id2, rules: EnvironmentRules::default(), created: at, updated: at };\n'
     '                let ev = RepoEvent::Environment { name: s.env.clone(), record: Some(record), actor: None };\n'
     '                v.apply(&ev);\n'
     '                evs.push(ev);\n'
     '                id\n'
     '            }\n'
     '            Some(id) => id,',
     T + ['a_jobs_deployment_is_written_once_and_its_statuses_only_move_forward']),
]

if __name__ == '__main__':
    run(MUTANTS)
