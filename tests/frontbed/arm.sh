#!/usr/bin/env bash
# One front-bed arm (`tests/m7/results/f334-front-plan.md`, "Phases"): F354's arm (`tests/m7/raw/bf62-f354bed/arm.sh`,
# BF-62's mix at RATE for LOAD_S with N clients and each voter's KNOBS) on a bed that `run.sh up` or `down` set, with
# per-process CPU (`cpu.sh`), then `check.mjs` over the edge's `frontCommit` lines written during the arm. RESET_S
# resets every front of the chain each RESET_S seconds (`/front/abort` on the fronts' script), P1's line (d).
# TRANSFER_S moves the leader to the next site every TRANSFER_S seconds (`transfer.mjs`), judged by `transfers.py`,
# phase 3's line (a). FRONT_STOP_S stops the fronts' process FRONT_STOP_S seconds into the load and leaves it down,
# phase 3's line (b): the edge's calls to it fail and every command goes direct.
#   B=/dev/shm/fb ARM=P1-front KNOBS='disk=c30%2B1000,a80-700,d300-900&hold=2000&floor=20' LOAD_S=300 \
#     [RESET_S=30] bash tests/frontbed/arm.sh
set -u
cd "$(git rev-parse --show-toplevel)"
B=${B:?bed dir}; ARM=${ARM:?}; O=$B/runs/$ARM; FP=${FP:-8853}; mkdir -p "$O"
from=$(wc -l <"$B/dev.log"); ffrom=$([ -f "$B/front-dev.log" ] && wc -l <"$B/front-dev.log" || echo 1)
bash tests/frontbed/cpu.sh "$O/cpu.txt" & cp=$!
if [ -n "${RESET_S:-}" ]; then
  ( sleep 20; while :; do
      echo "$(date -u +%T) $(curl -s -m 10 -X POST "http://127.0.0.1:$FP/front/abort?chain=repo:65536")" >>"$O/resets.txt"
      sleep "$RESET_S"
    done ) & rp=$!
fi
if [ -n "${TRANSFER_S:-}" ]; then
  MEMBER_FRONT=http://127.0.0.1:8851 M7W4=$B/k EVERY_S=$TRANSFER_S FOR_S=${LOAD_S:-300} \
    node tests/frontbed/transfer.mjs >"$O/transfers.jsonl" 2>"$O/transfers.err" & tp=$!
fi
if [ -n "${FRONT_STOP_S:-}" ]; then
  ( sleep $((15 + FRONT_STOP_S))
    pid=$(pgrep -f "wrangler.* dev --port $FP " | head -1)
    [ -n "$pid" ] && kill -- -"$(ps -o pgid= "$pid" | tr -d ' ')" 2>/dev/null
    echo "$(date -u +%T) stopped fronts ${pid:-none}" >"$O/front-stop.txt" ) & sp=$!
fi
ARM=$ARM KNOBS="$KNOBS" N=${N:-240} RATE=${RATE:-4} LOAD_S=${LOAD_S:-300} B=$B bash tests/m7/raw/bf62-f354bed/arm.sh
[ -n "${rp:-}" ] && kill "$rp"
[ -n "${tp:-}" ] && wait "$tp"
[ -n "${sp:-}" ] && wait "$sp"
MEMBER_FRONT=http://127.0.0.1:8851 M7W4=$B/k node tests/frontbed/routes.mjs >"$O/routes.json" 2>/dev/null
kill "$cp"
tail -n +"$from" "$B/dev.log" >"$O/dev.log"
# The fronts' own lines (`frontBatch`, one per window sent: its size and how it went), from their process or this one.
[ -f "$B/front-dev.log" ] && [ "$FP" != 8851 ] && tail -n +"${ffrom:-1}" "$B/front-dev.log" >"$O/front-dev.log"
MEMBER_FRONT=http://127.0.0.1:8851 GRAFT_EDGE=http://127.0.0.1:8851 M7W4=$B/k READBACK=${READBACK:-1} VIA=${VIA:-front} node tests/frontbed/check.mjs "$O/dev.log" >"$O/check.json"
echo "check exit $?" >>"$O/check.json"
python3 tests/m7/raw/bf62-f354bed/summ.py "$O" >"$O/summ.json"
python3 tests/frontbed/batches.py "$O" >"$O/batches.json"
[ -n "${TRANSFER_S:-}" ] && python3 tests/frontbed/transfers.py "$O" >"$O/transfers.json"
cat "$O/summ.json" "$O/batches.json" "$O/check.json" | cut -c1-600
