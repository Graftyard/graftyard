#!/usr/bin/env bash
# Per-process CPU for the front bed: every 10 s, for each workerd, its pid, its wrangler's port, its main thread's %CPU
# over the last 10 s and the rest of its threads summed (`tests/m7/raw/bf62-f354bed/cpumain.sh`, one line per process).
# Each `wrangler dev` runs a small proxy workerd beside the one that serves its scripts, so only the larger of each
# wrangler's two is read. The members-and-edge process is 8851's, the fronts' 8853's, the load client's 8852's.
# Usage: cpu.sh OUT
OUT=${1:?}
hz=$(getconf CLK_TCK)
declare -A last
while :; do
  now=$(date -u +%T)
  declare -A big=()
  for p in $(pgrep -x workerd); do
    pp=$(ps -o ppid= -p "$p" | tr -d ' ')
    port=$(tr '\0' ' ' <"/proc/$pp/cmdline" 2>/dev/null | grep -o 'port [0-9]*' | head -1 | cut -d' ' -f2)
    rss=$(ps -o rss= -p "$p" | tr -d ' ')
    [ -n "$port" ] || continue
    if [ -z "${big[$port]:-}" ] || [ "$rss" -gt "$(ps -o rss= -p "${big[$port]}" | tr -d ' ')" ]; then big[$port]=$p; fi
  done
  for port in "${!big[@]}"; do
    pid=${big[$port]}
    main=0; rest=0
    for t in /proc/$pid/task/*; do
      tid=${t##*/}; key=$pid.$tid
      v=$(awk '{print $14+$15}' "$t/stat" 2>/dev/null) || continue
      d=$(( v - ${last[$key]:-$v} )); last[$key]=$v
      if [ "$tid" = "$pid" ]; then main=$d; else rest=$((rest + d)); fi
    done
    echo "$now $pid ${port:-?} main $((main * 100 / hz / 10)) others $((rest * 100 / hz / 10))" >> "$OUT"
  done
  sleep 10
done
