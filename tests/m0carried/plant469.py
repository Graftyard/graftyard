#!/usr/bin/env python3
"""M7-WP14's LDAP sign-in (`crates/identity/src/ldap.rs`, the `LdapSignIn` arm of `crates/identity/src/identity.rs`,
`AuthzOp::SetInstanceAuth` in `crates/identity/src/authz.rs`): an empty password bound (RFC 4513's unauthenticated
bind), a second entry accepted, an entry whose uid is not the login accepted (a directory that reads `*` as a pattern),
a second DN accepted for a held login, the edge's check skipped (anyone signs in by LDAP), a second factor skipped, and
LDAP set with SCIM on. Each must fail `crates/identity/tests/ldap.rs`. Uses plant121's `run`. Run from the repository
root:

    python3 tests/m0carried/plant469.py          # every mutant
    python3 tests/m0carried/plant469.py 0 2      # by number
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

LDAP = 'crates/identity/src/ldap.rs'
ID = 'crates/identity/src/identity.rs'
AUTHZ = 'crates/identity/src/authz.rs'
T = ['cargo', 'test', '-q', '-p', 'graftyard-identity', '--test', 'ldap']
MUTANTS = [
    ("an empty password reaches a bind", LDAP,
     '        if password.is_empty() {\n            return Err(LdapFail::EmptyPassword);\n',
     '        if false {\n            return Err(LdapFail::EmptyPassword);\n', T),
    ("a second entry is accepted", LDAP,
     '                if self.found.len() > 1 {\n', '                if false {\n', T),
    ("an entry whose uid is not the login counts", LDAP,
     '                if !uid.eq_ignore_ascii_case(&self.login) {\n', '                if false {\n', T),
    ("a second DN is accepted for a held login", ID,
     '                    // One DN per account, as one `NameID` per account in SAML.\n'
     '                    Some(held) if held != subject => return Err(IdentityErr::OtherSubject),\n',
     '                    // One DN per account, as one `NameID` per account in SAML.\n'
     '                    Some(held) if held != subject => {}\n', T),
    ("a user's own credential signs in by LDAP", ID,
     '                // Only the edge, after the directory bound as the user\'s entry, signs in by LDAP.\n'
     '                if !self.cred.is_operator() {\n',
     '                // Only the edge, after the directory bound as the user\'s entry, signs in by LDAP.\n'
     '                if false {\n', T),
    ("a second factor is skipped", ID,
     '                // one does not sign in by LDAP yet (`decisions/OPEN-QUESTIONS.md`, F335).\n'
     '                if f.factors().enabled() {\n',
     '                // one does not sign in by LDAP yet (`decisions/OPEN-QUESTIONS.md`, F335).\n'
     '                if false {\n', T),
    ("LDAP is set while SCIM is on", AUTHZ,
     '                if matches!(a, InstanceAuth::LdapWith(_)) && s.scim().on {\n',
     '                if false {\n', T),
]

if __name__ == '__main__':
    run(MUTANTS)
