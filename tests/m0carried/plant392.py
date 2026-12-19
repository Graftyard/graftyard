#!/usr/bin/env python3
"""`restore-reapply` (`decisions/DECISIONS.md`): `restore apply` turns every revocation-class event past the cutoff on
the `Tokens` and `Authz` chains into the operator command that commits it again, and rotates the installation-token
signing key with every restored `kid` retired at the cutoff (`cli/src/restore.rs`, `reapply` and `rotation`); the
manifest signs each chain's commands, split and ordered as sent, under the customer key (`crates/release/src/restore.rs`,
`reapply_digest`).
Run from the repository root:

    python3 tests/m0carried/plant392.py          # every mutant
    python3 tests/m0carried/plant392.py 0 2      # by number
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

C = 'cli/src/restore.rs'
M = 'crates/release/src/restore.rs'
TC = ['cargo', 'test', '-q', '-p', 'graftyard', '--bin', 'graftyard', 'revocations_past_the_cutoff']
TM = ['cargo', 'test', '-q', '-p', 'graftyard-release', '--lib', 'a_manifest_verifies_only']
G = 'crates/git/src/restore_access.rs'
TG = ['cargo', 'test', '-q', '-p', 'graftyard-git', '--test', 'deploy_keys', 'a_restore_removes_collaborators']
MUTANTS = [
    ("a jti revoked after the cutoff is not revoked again", C,
     '                        TokensEvent::JtiRevoked { jti, exp } => TokensOp::RevokeJti { jti: *jti, exp: *exp },\n',
     '', TC),
    ("an org member removed after the cutoff stays a member", C,
     '                        AuthzEvent::Member { user, role: None } => {\n                            roles.insert(user, None);\n                            ops.push(AuthzOp::SetMember { user, role: None });\n',
     '                        AuthzEvent::Member { user, role: None } => {\n                            roles.insert(user, None);\n', TC),
    ("a key whose retire time is past the cutoff keeps signing until then", C,
     '        if retired.is_none_or(|r| r > cutoff) {', '        if retired.is_none() {', TC),
    ("the new key may reuse a restored kid", C,
     '    if keys.keys().any(|k| *k >= kid) {', '    if keys.keys().any(|k| *k > kid) {', TC),
    ("the re-apply list is outside the signature", M,
     '        out.extend_from_slice(&(self.reapply.len() as u32).to_be_bytes());\n        for (c, d) in &self.reapply {',
     '        out.extend_from_slice(&0u32.to_be_bytes());\n        for (c, d) in self.reapply.iter().take(0) {', TM),
    ("the digest does not bind where one command ends", M,
     '        h.update((c.len() as u32).to_be_bytes());\n', '', TM),
    ("F385: a collaborator lowered and then raised past the cutoff is re-applied at the raise", C,
     '                            *l = (*l).min(permission);\n', '                            *l = permission;\n', TC),
    ("F385: the restore's re-apply raises a collaborator above the cutoff's permission", G,
     '                    if to.is_some_and(|t| t >= now) {', '                    if to.is_some_and(|t| t == now) {', TG),
]

if __name__ == '__main__':
    run(MUTANTS)
