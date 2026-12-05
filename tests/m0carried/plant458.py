#!/usr/bin/env python3
"""M7-WP14's deployments (BF-86's deployment clause; `decisions/DECISIONS.md`, "`env-gates`"): a job whose environment
has required reviewers or a wait timer waits in the Actions shard (`JobState::EnvWait`) on the snapshot its run's entry
holds, and only a reviewer the snapshot lists releases it (`crates/actions/src/shard.rs`, `review`). The mutants: a
`via` the snapshot does not list, a self-review under `prevent_self_review`, a gated job queued when its needs finish,
the timer counted from the run's creation, and an environment delete that fails another repository's jobs. The lead
renumbers this plant at merge. Uses plant121's `run`. Run from the repository root:

    python3 tests/m0carried/plant458.py          # every mutant
    python3 tests/m0carried/plant458.py 0 2      # by number
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

S = 'crates/actions/src/shard.rs'
G = ['cargo', 'test', '-q', '-p', 'graftyard-actions', '--test', 'gates']
MUTANTS = [
    ("a review releases a job on a reviewer the snapshot does not list", S,
     '                Some(r) => g.reviewers.contains(r),\n', '                Some(_) => true,\n',
     G + ['bf86_a_deployment_job_waits_for_a_listed_reviewers_approval']),
    ("the run's own actor approves under prevent_self_review", S,
     'let self_review = approve && g.prevent_self_review && own.is_none_or(|a| a == user);',
     'let self_review = false;', G + ['a_rejection_fails_the_run_and_self_review_and_bypass_follow_the_snapshot']),
    ("a gated job queues when its needs finish", S,
     '                        JobState::Pending { .. } | JobState::Held { .. } | JobState::SecretsWait { .. },\n'
     '                        JobState::Queued { .. },\n'
     '                        Some(g),\n'
     '                    ) => g.wait(at),',
     '                        JobState::Held { .. } | JobState::SecretsWait { .. },\n'
     '                        JobState::Queued { .. },\n'
     '                        Some(g),\n'
     '                    ) => g.wait(at),', G + ['bf86_a_deployment_job_waits_for_a_listed_reviewers_approval']),
    ("the wait timer of a job gated at its needs does not run from that wait", S,
     '                    ) => g.wait(at),\n                    _ => next,',
     '                    ) => g.wait(Timestamp(0)),\n                    _ => next,',
     G + ['the_wait_timer_runs_from_the_jobs_own_wait_and_an_unapproved_job_fails_at_30_days']),
    ("an environment delete fails another repository's gated jobs", S,
     'if waits && Tables::gate(s, id).is_some_and(on) && s.run(j.run).is_some_and(|r| r.run.repo == *repo)',
     'if waits && Tables::gate(s, id).is_some_and(on)',
     G + ['a_deleted_environment_fails_its_waiting_jobs_and_a_needs_named_one_is_refused_at_creation']),
]

if __name__ == '__main__':
    run(MUTANTS)
