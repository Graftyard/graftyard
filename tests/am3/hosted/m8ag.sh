#!/bin/bash
# M8-WP2 agents row on graft-m4a and the runner account (F143 and A57; the lead's GO of 2026-12-18, stop $0.50): fh10's
# chain with the lines f143 and a57, and no site or edge day. Runs `fork-row.sh m8ag` steps in order; any step that exits
# non-zero, prints STOP, or any watcher read at or past the stop runs `teardown`, then `cost`, and exits 1. The watcher
# reads the row's spend every 2 minutes while the steps run.
#
#   bash tests/am3/hosted/m8ag.sh        (env as fork-row.sh's, STOP=0.50)
set -uo pipefail
REPO=$(cd "$(dirname "$0")/../../.." && pwd); cd "$REPO"
O=$REPO/tests/am3/raw/fork-m8ag; mkdir -p "$O"
[ -s "$O/cost.from" ] || date -u +%s >"$O/cost.from"
row() { bash tests/am3/hosted/fork-row.sh m8ag "$@"; }
down() {
  echo "m8ag: teardown ($1)"
  row teardown >/dev/null 2>&1; echo "teardown exit $?"
  row cost | tail -1
  exit 1
}
# The watcher: past the stop it leaves a mark the step loop reads, and kills the running step's process group.
rm -f "$O/stopped"
( while sleep 120; do
    row cost 2>/dev/null | grep -q "^STOP" && { touch "$O/stopped"; for p in $(pgrep -f "node tests/am3/hosted/fork.mjs"); do kill -TERM "$p"; done; exit; }
  done ) & WATCH=$!
trap 'kill $WATCH 2>/dev/null' EXIT
# STEPS: a rerun's own steps (attempt 3, the lead's GO: `state agents2 pin repo f143 a57`; `repo` makes f143's fresh
# repository, and `pin` reads only).
for s in ${STEPS:-state agents2 roll pin repo f143 a57}; do
  [ -e "$O/stopped" ] && { kill $WATCH 2>/dev/null; down "the watcher read the stop"; }
  out=$(row "$s" 2>&1); e=$?
  echo "$out" | tail -3
  echo "m8ag: $s exit $e"
  # roll's Abort is refused 422 NotCurrent when c1 is already the rolled release (fh9): a no-op, not a failure.
  if [ $e -ne 0 ] || echo "$out" | grep -q "^STOP\|exit [1-9]\|pin FAIL\|^VERDICT [a-z0-9]* FAIL"; then
    kill $WATCH 2>/dev/null; down "$s failed"
  fi
done
kill $WATCH 2>/dev/null
row teardown >/dev/null 2>&1; echo "teardown exit $?"
row cost | tail -1
