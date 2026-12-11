# Per-thread CPU of the bed's workerd (the one serving the sites, the largest RSS): every 10 s, the main thread's %CPU
# over the last 10 s from /proc (utime+stime deltas), and the rest of its threads summed. One line each to $1.
OUT=${1:?}
pid=$(ps -eo pid,rss,comm --sort=-rss | awk '$3=="workerd"{print $1; exit}')
hz=$(getconf CLK_TCK)
declare -A last
while :; do
  now=$(date -u +%T); main=0; rest=0
  for t in /proc/$pid/task/*; do
    tid=${t##*/}
    v=$(awk '{print $14+$15}' $t/stat 2>/dev/null) || continue
    d=$(( v - ${last[$tid]:-$v} )); last[$tid]=$v
    if [ "$tid" = "$pid" ]; then main=$d; else rest=$((rest + d)); fi
  done
  echo "$now main $((main * 100 / hz / 10)) others $((rest * 100 / hz / 10))" >> "$OUT"
  sleep 10
done
