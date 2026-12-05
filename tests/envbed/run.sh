#!/usr/bin/env bash
# envbed: M7-WP14's deployments (BF-86's deployment clause) end to end in local workerd, at $0
# (`decisions/DECISIONS.md`, "`env-gates`"). migbed's bed (three site scripts of the site's own build and one edge of the
# edge's own build, all test-faults, `tests/migbed/run.sh`), with importbed's formats plus 32.61 and 0x15.16 on the
# edge, `GRAFTYARD_ACTIVITY=1` (the trigger stream's cursor), `GRAFTYARD_PUSH_TRIGGER=1` and `GRAFTYARD_ENVIRONMENTS=1` on the
# sites, and `drive.mjs` as its driver: an
# environment with a team reviewer, a pushed workflow whose job waits, refused and accepted reviews, a rejection and a
# delete. `REPLIES=<dir>` writes each environment and review reply for `crates/api/gh/validate.py`.
#   bash tests/envbed/run.sh              # build site and edge, serve, drive, stop
#   B=<dir> bash tests/envbed/run.sh      # reuse builds in <dir>/{site,edge}; KEEP=1 leaves the bed up
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../.." && pwd)
export FORMATS="$(cat "$root/tests/importbed/formats.txt"),32.61,21.16"
export SITE_VARS='{"GRAFTYARD_ACTIVITY": "1", "GRAFTYARD_PUSH_TRIGGER": "1", "GRAFTYARD_ENVIRONMENTS": "1"}'
export RUN_KEY=1
export DRIVER="d() { node $here/drive.mjs \"\$1\" \"\$2/bed.token\" \"\$2/env\" --mk; }; d"
exec bash "$root/tests/migbed/run.sh"
