#!/usr/bin/env bash
# scimbed: M7-WP14's SCIM (`workers/edge/src/scim.rs`) through the edge's own wasm in local workerd, at $0. It is
# samlbed's bed (`tests/samlbed/run.sh`: coldwrite's three site scripts and one edge script on the head builds) with
# Authz 0x12.26 (SCIM) and Identity 0x14.9 (`rest:enterprise-admin`, whose suspend and delete SCIM refuses) also
# enabled, driven by `drive.mjs` instead of samlbed's: Okta's SCIM calls as its provisioning sends
# them, the deprovision checked on every credential, SAML with SCIM on, and each reply written for validate.py. Exits 1
# on any unexpected answer.
#   bash tests/scimbed/run.sh              # build site and edge into B (default /tmp/scimb), serve, drive, stop
#   B=<dir> bash tests/scimbed/run.sh      # reuse builds already in <dir>/{site,edge}
# Needs what samlbed needs (worker-build, tests/m0's wrangler, /tmp/samlvenv). The replies land in $B/replies; check
# them with crates/api/gh/validate.py against ghes-3.22.json.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../.." && pwd)
export B=${B:-/tmp/scimb}
EXTRA_FORMATS=18.26,20.9 DRIVE="node $here/drive.mjs" bash "$root/tests/samlbed/run.sh"
