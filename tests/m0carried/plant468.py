#!/usr/bin/env python3
"""M7-WP14's SCIM (`crates/identity/src/scim.rs`, `crates/identity/src/authz.rs` `decide_scim` and the follower's
`check`; `workers/edge/src/scim.rs`): a hard-deleted user provisioned again, a duplicate `externalId` accepted, a row
written while SCIM is off, SCIM turned on without SAML, a follower that replays a SCIM row onto a hard-deleted account,
SAML's JIT signup allowed with SCIM on, a deactivated user still signing in, and a site admin's suspend of a user SCIM
manages. Each must fail `crates/identity/tests/scim.rs` or the edge's `scim` unit tests. Uses plant121's `run`. Run from
the repository root:

    python3 tests/m0carried/plant468.py          # every mutant
    python3 tests/m0carried/plant468.py 0 2      # by number
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

AUTHZ = 'crates/identity/src/authz.rs'
ROWS = 'crates/identity/src/scim.rs'
EDGE = 'workers/edge/src/scim.rs'
T = ['cargo', 'test', '-q', '-p', 'graftyard-identity', '--test', 'scim']
E = ['cargo', 'test', '-q', '-p', 'graftyard-edge', '--lib', 'scim::tests']
MUTANTS = [
    ("a hard-deleted user is provisioned again", AUTHZ,
     '                if rows.deleted.contains(account) {\n                    return Err(AuthzErr::ScimGone);\n',
     '                if false {\n                    return Err(AuthzErr::ScimGone);\n', T),
    ("a duplicate externalId is accepted", AUTHZ,
     '                if rows.external_holder(&profile.external_id, *account).is_some() {\n'
     '                    return Err(AuthzErr::ScimTaken);\n',
     '                if false {\n                    return Err(AuthzErr::ScimTaken);\n', T),
    ("a row is written while SCIM is off", AUTHZ,
     '            _ if !rows.on => return Err(AuthzErr::ScimOff),\n', '', T),
    ("SCIM is turned on without SAML", AUTHZ,
     '                if *on && s.instance_auth().saml().is_none() {\n',
     '                if false {\n', T),
    ("a follower replays a row onto a hard-deleted account", AUTHZ,
     '            AuthzEvent::ScimUser { account, row: Some(_) } if self.scim().deleted.contains(account) => {\n',
     '            AuthzEvent::ScimUser { account, row: Some(_) } if false && self.scim().deleted.contains(account) => {\n',
     T),
    ("a hard delete leaves the account provisionable", AUTHZ,
     '                    AuthzEvent::ScimDeleted { account: *account },\n', '', T),
    ("a deactivated user still counts as active", ROWS,
     '        self.users.get(&account).is_some_and(|u| u.profile.active)\n',
     '        self.users.contains_key(&account)\n', E),
    ("SAML's JIT signup is allowed with SCIM on", EDGE,
     '        _ => Some("This user is not provisioned by SCIM on this install."),\n', '        _ => None,\n', E),
    ("a site admin manages a SCIM user with SCIM on", ROWS,
     '        self.on && (self.users.contains_key(&account) || self.deleted.contains(&account))\n',
     '        false\n', E),
]

if __name__ == '__main__':
    run(MUTANTS)
