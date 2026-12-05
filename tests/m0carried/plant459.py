#!/usr/bin/env python3
"""F324 and F325's chain rules (`decisions/DECISIONS.md`, "`fork-pending`"; `design/SHARED.md`, "Instance SAML").
F324: a pending fork's client write refused in `decide` until `created` (issue commands and `Push`'s `may_write`),
32.62's first touch written over a client's early `Settings`, the pending row written at the commit point and dropped
by `ForkDone`, and the finisher's `first` and `ForkDone`. The edge's 404s and the pending `GET` are
`tests/f324bed/run.sh`. F325: a `ClaimLogin` of `saml` or `sso` in its own format 0x10.5 and refused by `decide` but
not by a follower's `check`, and a SAML sign-in that binds one subject. Uses plant121's `run`. Run from the repository
root:

    python3 tests/m0carried/plant459.py          # every mutant
    python3 tests/m0carried/plant459.py 0 2      # by number
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

ISSUE = 'crates/git/src/issue_ops.rs'
REPO = 'crates/git/src/repo.rs'
LIFE = 'crates/git/src/lifecycle.rs'
AUTHZ = 'crates/identity/src/authz.rs'
FINISH = 'crates/identity/src/finish.rs'
NAMES = 'crates/identity/src/names.rs'
IDENT = 'crates/identity/src/identity.rs'
LIFE_T = ['cargo', 'test', '-q', '-p', 'graftyard-git', '--test', 'lifecycle']
WP3_T = ['cargo', 'test', '-q', '-p', 'graftyard-identity', '--test', 'wp3']
AUDIT_T = ['cargo', 'test', '-q', '-p', 'graftyard-identity', '--test', 'audit', 'a_fork_is_finished_in_order']
DECIDE_T = ['cargo', 'test', '-q', '-p', 'graftyard-identity', '--test', 'decide', 'saml']
MUTANTS = [
    ("a pending fork takes a client issue command before created", ISSUE,
     '        if authz.is_some_and(|a| a.pending_fork(v.tiers.repo).is_some()) && crate::tiers::created(v.core()).is_none() {\n',
     '        if false && authz.is_some_and(|a| a.pending_fork(v.tiers.repo).is_some()) {\n', LIFE_T),
    ("32.62's touch writes nothing over an early Settings", LIFE,
     '        if settings_before && !self.first {\n',
     '        if settings_before {\n', LIFE_T),
    ("32.62's touch writes the command's settings over the client's", LIFE,
     '        if !settings_before {\n            events.push(RepoEvent::Settings(settings.clone()));\n',
     '        if true {\n            events.push(RepoEvent::Settings(settings.clone()));\n', LIFE_T),
    ("a first touch crosses at 32.34", LIFE,
     '            LifecycleOp::Fork { .. } if self.first => REPO_FORMAT_FORK_FIRST,\n',
     '', LIFE_T),
    ("the commit point writes no pending row", AUTHZ,
     '                evs.push(AuthzEvent::ForkPending { repo, row: Some(PendingFork { parent, network }) });\n',
     '                let _ = (repo, parent, network);\n', WP3_T),
    ("ForkDone takes a non-operator", AUTHZ,
     '            AuthzOp::ForkDone { repo } => {\n                if !self.cred.is_operator() {\n',
     '            AuthzOp::ForkDone { repo } => {\n                if false {\n', WP3_T),
    ("the finisher never drops the pending row once created", FINISH,
     '        RepoLife::Created | RepoLife::Deleted => Ok(pending.then(done)),\n',
     '        RepoLife::Created | RepoLife::Deleted => Ok(None),\n', AUDIT_T),
    ("a claim of saml keeps format 1", NAMES,
     '            NamesOp::ClaimLogin { login, .. } if RESERVED_NEW.contains(&login.key().as_str()) => NAMES_FORMAT_V5,\n',
     '', DECIDE_T),
    ("a follower refuses a committed claim of saml", NAMES,
     '    pub fn is_reserved_for_followers(&self) -> bool {\n        RESERVED.contains(&&*self.0)\n',
     '    pub fn is_reserved_for_followers(&self) -> bool {\n        self.is_reserved()\n', DECIDE_T),
    ("a second SAML subject signs in", IDENT,
     '                    Some(s) if s != subject => return Err(IdentityErr::OtherSubject),\n',
     '                    Some(s) if s != subject => {}\n', WP3_T),
]

if __name__ == '__main__':
    run(MUTANTS)
