#!/usr/bin/env bash
# registrybed: M7-WP14's container registry (BF-86's registry clause) through the edge's own wasm in local workerd,
# driven by real Docker, at $0. It is samlbed's bed (`tests/samlbed/run.sh`: coldwrite's three site scripts on the
# site's head build, one edge script on the head build, local R2 per site) with Tokens 0x11.6 (named scopes), Authz
# 0x12.27 (the registry rows) and Names 0x10.6 (`v2` reserved), and the front sending every `/v2` request to the edge
# under the install's host, as `docker` sends it to 127.0.0.1. `drive.mjs` seeds a user, an org and their tokens through
# the edge's `/_bed/identity`, then runs `docker login`, push, `rmi` and pull of a 500 MB image of six random layers, a
# second push, and each refusal (see its header). Exits 1 on any failure.
#   bash tests/registrybed/run.sh             # build site and edge into B (default /tmp/registryb), serve, drive, stop
#   B=<dir> bash tests/registrybed/run.sh     # reuse builds already in <dir>/{site,edge}
#   SIZE_MB=60 bash tests/registrybed/run.sh  # a smaller image for a quick run (default 500)
#   DRIVE=<cmd> ...                           # samlbed's DRIVE: run <cmd> <front url> <bed dir> instead (conformance.sh)
# Needs worker-build, tests/m0's wrangler, docker, and /tmp/samlvenv (samlbed checks for it). Run from the repository
# root.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../.." && pwd)
command -v docker >/dev/null || { echo "no docker"; exit 1; }
B=${B:-/tmp/registryb}
cat >"$B.extra.py" <<'PY'
d = open(f"{b}/driver.mjs").read()
d = d.replace('    if (req.headers.get("x-cw-host")) {',
              '    if (req.headers.get("x-cw-host") || url.pathname === "/v2" || url.pathname.startsWith("/v2/")) {', 1)
open(f"{b}/driver.mjs", "w").write(d)
# Pro's own cap (nine tenths of its 100 MB body limit), not coldwrite's 80 MB: BF-86's layers are about 84 MB.
r = edit(r, '"EDGE_CAP_BYTES": "80000000"', '"EDGE_CAP_BYTES": "90000000"')
PY
mkdir -p "$B"
B=$B EXTRA_PY=$B.extra.py EXTRA_FORMATS=17.6,18.27,16.6 P=${P:-8793} DRIVE="${DRIVE:-node $here/drive.mjs}" \
  bash "$root/tests/samlbed/run.sh"
