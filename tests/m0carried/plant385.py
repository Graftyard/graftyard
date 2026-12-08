#!/usr/bin/env python3
"""`smime-roots` (F227, `decisions/DECISIONS.md`, "`smime-roots`"; `design/SHARED.md`, "S/MIME roots"): planted bugs in
the S/MIME trust checks, one mutant at a time. A leaf taken as a root (`crates/identity/src/smime.rs`, `is_ca`), a root
expired at its `notAfter` taken (`crates/identity/src/authz.rs`, `decide_smime`), a 33rd root taken, a member writing
roots, a certificate whose subjectAltName names another address counting as the committer's
(`containers/git/server/rules.go`, `verified`), and the CA bundle not trusted (`trustOf`). Runs the tests that should
catch each and restores the file byte for byte. Run from the repository root:

    python3 tests/m0carried/plant385.py          # every mutant
    python3 tests/m0carried/plant385.py 0 4      # by number
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

S = 'crates/identity/src/smime.rs'
A = 'crates/identity/src/authz.rs'
G = 'containers/git/server/rules.go'
ID = ['cargo', 'test', '-q', '-p', 'graftyard-identity', '--test', 'smime']
GO = ['sh', '-c', 'cd containers/git/server && CGO_ENABLED=0 go test -count=1 -run TestRules ./...']
MUTANTS = [
    ("a leaf is taken as a root", S,
     "is_some_and(|(t, v)| *t == Tag::Boolean && *v == [0xff])",
     "is_some_and(|(t, _)| *t == Tag::Boolean) || true", ID),
    ("a root expired at its notAfter is taken", A,
     "                if r.not_after <= s.at {\n",
     "                if r.not_after < s.at {\n", ID),
    ("a 33rd root is taken", A,
     "                if rows.roots.len() >= ROOTS_MAX {\n",
     "                if rows.roots.len() > ROOTS_MAX {\n", ID),
    ("a member writes roots", A,
     "        if !actor.is_some_and(|u| s.is_admin(u)) {\n            return Err(AuthzErr::Forbidden);\n        }\n"
     "        let rows = s.smime();\n",
     "        if actor.is_none() {\n            return Err(AuthzErr::Forbidden);\n        }\n"
     "        let rows = s.smime();\n", ID),
    ("a certificate naming another address signs as the committer", G,
     "\t\tif strings.EqualFold(a, email) {\n",
     "\t\tif a != \"\" {\n", GO),
    ("the CA bundle is not trusted", G,
     "\trest := []byte(string(bundle) + ",
     "\trest := []byte(string(bundle[:0]) + ", GO),
]

if __name__ == '__main__':
    run(MUTANTS)
