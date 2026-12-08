#!/usr/bin/env python3
"""`container-registry` (M7-WP14, `decisions/DECISIONS.md`, "`container-registry`"; `design/SHARED.md`, "Container
registry"): planted bugs in the registry's checks, one mutant at a time. A blob completed whatever its bytes hash to
(`crates/git/src/oci.rs`, `Tee::finish`), a manifest committed with a blob no bucket holds (`workers/edge/src/registry.rs`,
`put_manifest`), a tag moved whatever digest the pusher read (`crates/identity/src/authz.rs`, `decide_package`), a
member who may not push let through, and `v2` claimable as a new login (`crates/identity/src/names.rs`). Runs the tests
that should catch each and restores the file byte for byte. Run from the repository root:

    python3 tests/m0carried/plant384.py          # every mutant
    python3 tests/m0carried/plant384.py 0 2      # by number
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

O = 'crates/git/src/oci.rs'
E = 'workers/edge/src/registry.rs'
A = 'crates/identity/src/authz.rs'
N = 'crates/identity/src/names.rs'
OCI = ['cargo', 'test', '-q', '-p', 'graftyard-git', '--lib', 'oci::']
PKG = ['cargo', 'test', '-q', '-p', 'graftyard-identity', '--test', 'packages', '--test', 'decide']
# The edge's check runs only in the bed: it builds the edge (a rebuild per mutant) and drives a small image.
BED = ['sh', '-c', 'rm -rf /tmp/registryb-plant/edge && SIZE_MB=60 B=/tmp/registryb-plant bash tests/registrybed/run.sh']
MUTANTS = [
    ("a blob completes whatever its bytes hash to", O,
     '        if got != want {\n            self.abort(home, st).await;',
     '        if got != want && false {\n            self.abort(home, st).await;', OCI),
    ("a manifest commits naming a blob no bucket holds", E,
     '            Ok(Some(_)) => {}\n            Ok(None) => {\n                return oci_error(\n                    400,\n                    "MANIFEST_BLOB_UNKNOWN",',
     '            Ok(Some(_)) | Ok(None) => {}\n            Err(_) if false => {\n                return oci_error(\n                    400,\n                    "MANIFEST_BLOB_UNKNOWN",', BED),
    ("a tag moves whatever digest the pusher read", A,
     '                        if now != *expect {\n                            return Err(AuthzErr::TagMoved { now });',
     '                        if now != *expect && false {\n                            return Err(AuthzErr::TagMoved { now });', PKG),
    ("anyone who may pull may push", A,
     '        if !actor.is_some_and(|u| s.may_push_packages(u)) {',
     '        if !actor.is_some_and(|u| s.may_pull_packages(u)) {', PKG),
    ("v2 is claimable as a new login", N,
     '|| RESERVED_REGISTRY.contains(&&*self.0)\n',
     '\n', PKG),
]

if __name__ == '__main__':
    run(MUTANTS)
