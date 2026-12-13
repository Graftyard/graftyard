#!/usr/bin/env bash
# F334 phase 4 on the bed: real dependency reads (the stand-in's `d` off) at storage `c30+1000,a80-700`, F1's hold and
# floor. Arms (300 s each): front at 4/s and 8/s, then today's edge (`run.sh down`) at 8/s as the control. Each arm
# also pulls every voter's `/deps_log` for `entrytrace.py`.
cd "$(git rev-parse --show-toplevel)"
export X_LOCAL_OBSERVABILITY=false X_LOCAL_EXPLORER=false
B=${B:?bed dir}; K='disk=c30%2B1000,a80-700&hold=2000&floor=20'
E="MEMBER_FRONT=http://127.0.0.1:8851 GRAFT_EDGE=http://127.0.0.1:8851 M7W4=$B/k"
until grep -q BED-DONE $B/fullbed.out; do sleep 20; done
grep -q "FULLBED exit 0" $B/fullbed.out || { echo "fullbed failed"; exit 1; }
for arm in ${ARMS:-P4-4:up:4 P4-8:up:8 P4-8-down:down:8}; do
  IFS=: read name mode rate <<<"$arm"
  B=$B bash tests/frontbed/run.sh "$mode" || { echo "ARM $name: run.sh $mode failed"; continue; }
  B=$B ARM=$name KNOBS="$K" N=240 RATE=$rate LOAD_S=300 VIA=$([ "$mode" = down ] && echo direct || echo front) \
    READBACK=1 bash tests/frontbed/arm.sh > $B/runs-$name.out 2>&1
  env $E MODE=pull OUT=$B/runs/$name/deps.jsonl node tests/m7/raw/f334-p4/pull-deps.mjs
  echo "ARM $name done"
done
echo ARMS-DONE
