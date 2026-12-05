#!/bin/bash
# Fork row fh10 on graft-m4a (`tests/am3/results/fork-hosted-plan.md`, "Row `fh10`"): LM-3 clause 3 in fork mode and
# F164's cancel to stop, with no site or edge day. Runs `fork-row.sh fh10` steps in order; any step that exits
# non-zero, prints STOP, or any watcher read at or past the stop runs `teardown`, then `cost`, and exits 1. The watcher
# reads the row's spend every 2 minutes while the steps run.
#
#   bash tests/am3/hosted/fh10.sh        (env as fork-row.sh's, STOP=0.50)
set -uo pipefail
REPO=$(cd "$(dirname "$0")/../../.." && pwd); cd "$REPO"
O=$REPO/tests/am3/raw/fork-fh10; mkdir -p "$O"
[ -s "$O/cost.from" ] || date -u +%s >"$O/cost.from"
row() { bash tests/am3/hosted/fork-row.sh fh10 "$@"; }
down() {
  echo "fh10: teardown ($1)"
  row teardown >/dev/null 2>&1; echo "teardown exit $?"
  row cost | tail -1
  exit 1
}
# The watcher: past the stop it leaves a mark the step loop reads, and kills the running step's process group.
rm -f "$O/stopped"
( while sleep 120; do
    row cost 2>/dev/null | grep -q "^STOP" && { touch "$O/stopped"; pkill -TERM -f "tests/am3/hosted/fork.mjs" ; exit; }
  done ) & WATCH=$!
trap 'kill $WATCH 2>/dev/null' EXIT
for s in state agents2 roll pin repo promptfork f164; do
  [ -e "$O/stopped" ] && { kill $WATCH 2>/dev/null; down "the watcher read the stop"; }
  out=$(row "$s" 2>&1); e=$?
  echo "$out" | tail -3
  echo "fh10: $s exit $e"
  # roll's Abort is refused 422 NotCurrent when c1 is already the rolled release (fh9): a no-op, not a failure.
  if [ $e -ne 0 ] || echo "$out" | grep -q "^STOP\|exit [1-9]\|pin FAIL\|^VERDICT [a-z0-9]* FAIL"; then
    kill $WATCH 2>/dev/null; down "$s failed"
  fi
done
kill $WATCH 2>/dev/null
row teardown >/dev/null 2>&1; echo "teardown exit $?"
row cost | tail -1
