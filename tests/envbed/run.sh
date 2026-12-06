#!/usr/bin/env bash
# envbed: M7-WP14's deployments (BF-86's deployment clause) end to end in local workerd, at $0
# (`decisions/DECISIONS.md`, "`env-gates`"). migbed's bed (three site scripts of the site's own build and one edge of the
# edge's own build, all test-faults, `tests/migbed/run.sh`), with importbed's formats plus 32.61 and 0x15.16 on the
# edge, and piece 2's 32.63 (`decisions/DECISIONS.md`, "`deployments`"), `GRAFTYARD_ACTIVITY=1` (the trigger stream's
# cursor), `GRAFTYARD_PUSH_TRIGGER=1`, `GRAFTYARD_ENVIRONMENTS=1` and `GRAFTYARD_DEPLOYMENTS=1` on the sites, and
# `drive.mjs` as its driver: an environment with a team reviewer, a pushed workflow whose job waits, refused and
# accepted reviews, a rejection and a delete, then the jobs' deployments and the REST deployment routes. `REPLIES=<dir>`
# writes each environment, review and deployment reply for `crates/api/gh/validate.py`. `GH=1` reads the deployments
# with `gh api` through a local HTTPS name (`drive.mjs`, part 7; needs `sudo -n` for `/etc/hosts`).
#   bash tests/envbed/run.sh              # build site and edge, serve, drive, stop
#   B=<dir> bash tests/envbed/run.sh      # reuse builds in <dir>/{site,edge}; KEEP=1 leaves the bed up
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../.." && pwd)
# Without 0x15.5 and 0x12.14 the edge mints no job `GITHUB_TOKEN`, which needs graft-ops, which the bed has not got; the
# job only echoes.
export FORMATS="$(tr ',' '\n' <"$root/tests/importbed/formats.txt" | grep -vxE '21\.5|18\.14' | paste -sd,),32.61,21.16,32.63"
export SITE_VARS='{"GRAFTYARD_ACTIVITY": "1", "GRAFTYARD_PUSH_TRIGGER": "1", "GRAFTYARD_ENVIRONMENTS": "1", "GRAFTYARD_DEPLOYMENTS": "1",
  "GRAFTYARD_HOST": "mb.example"}'
export RUN_KEY=1 LOCAL_HOST=mb.example
# The run service's key, and its public half on the edge, so a real runner's token and broker calls verify (RUNNER=).
export RUN_KEY_HEX=$(python3 -c 'import os; print(os.urandom(32).hex())')
pub=$(python3 -c 'import sys; from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey as K
from cryptography.hazmat.primitives import serialization as s
k = K.from_private_bytes(bytes.fromhex(sys.argv[1])).public_key()
print(k.public_bytes(s.Encoding.Raw, s.PublicFormat.Raw).hex())' "$RUN_KEY_HEX") || exit 1
export EDGE_VARS="{\"RUN_SERVICE_PUBLIC\": \"$pub\"}"
export DRIVER="d() { node $here/drive.mjs \"\$1\" \"\$2/bed.token\" \"\$2/env\" --mk; }; d"
exec bash "$root/tests/migbed/run.sh"
