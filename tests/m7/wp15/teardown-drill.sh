#!/bin/bash
# The drill for teardown.sh: a fake row with a teardown of STEPS steps of STEP_S seconds (default 15 x 10 s, past the
# service's 90-second kill) runs as an orb service, is stopped with `amp orb service stop` mid-row, and passes only if
# every teardown step and "teardown done" reach its log, once, and no second row starts. Costs nothing.
#
#   bash tests/m7/wp15/teardown-drill.sh       -> exit 0 and "drill passed", or the log and exit 1
set -uo pipefail
STEPS=${STEPS:-15} STEP_S=${STEP_S:-10}
W=${DRILL_DIR:-/tmp/teardown-drill}; LOG=$W/row.log
if [ -n "${DRILL_ROW:-}" ]; then
  # The fake row: what bf87v.sh does around its teardown, with sleeps for steps.
  . "$(dirname "$0")/teardown.sh"
  say() { echo "$(date -u +%FT%TZ) $*" >>"$LOG"; }
  if [ -z "${ROW_TEARDOWN:-}" ] && teardown_started; then say "second row refused"; exec sleep infinity; fi
  T0=${T0:-$(date +%s)}
  CHILD=
  stop_children() { [ -n "$CHILD" ] && kill "$CHILD" 2>/dev/null; }
  teardown() {
    say "teardown begins t0=$T0"
    stop_children
    for n in $(seq "$STEPS"); do sleep "$STEP_S"; say "teardown step $n"; done
    say "teardown done"
  }
  teardown_mode
  teardown_on_exit "$0" DRILL_ROW T0 STEPS STEP_S DRILL_DIR
  say "row begins"
  ( while :; do sleep 5; done ) & CHILD=$!
  while :; do sleep 5; say "row tick"; done
fi

rm -rf "$W"; mkdir -p "$W"
name=tddrill$$
amp orb service start "$name" --command "DRILL_ROW=1 DRILL_DIR=$W STEPS=$STEPS STEP_S=$STEP_S bash $(readlink -f "$0")" >/dev/null
sleep 12
amp orb service stop "$name" >/dev/null
stopped=$(date +%s)
for _ in $(seq $((STEPS * STEP_S / 5 + 24))); do grep -q "teardown done" "$LOG" 2>/dev/null && break; sleep 5; done
sleep 10
took=$(( $(date -u -d "$(grep "teardown done" "$LOG" | cut -d' ' -f1)" +%s 2>/dev/null || echo 0) - stopped ))
ok=1
grep -q "row begins" "$LOG" && grep -q "row tick" "$LOG" || ok=0
for n in $(seq "$STEPS"); do [ "$(grep -c "teardown step $n\$" "$LOG")" = 1 ] || ok=0; done
[ "$(grep -c "teardown done" "$LOG")" = 1 ] && [ "$(grep -c "teardown begins" "$LOG")" = 1 ] || ok=0
grep -q "teardown handed to row-teardown-" "$LOG" || ok=0
grep -q "second row refused" "$LOG" && ok=0
# Past the service's 90-second kill, so only the hand-off can have finished it.
[ "$took" -gt 90 ] || ok=0
if [ $ok = 1 ]; then echo "drill passed: $STEPS steps, teardown done ${took}s after the stop"; rm -rf "$W"; exit 0; fi
cat "$LOG"; echo "drill failed (teardown done ${took}s after the stop)"; exit 1
