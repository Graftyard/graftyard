# One F354 arm against the bed already up (FROM=load): set each voter's knobs, run the load at RATE for LOAD_S with N
# clients, and watch the members. ARM names the output dir under $B/runs.
set -u
cd "$(git rev-parse --show-toplevel)"
B=${B:?bed dir}; ARM=${ARM:?}; O=$B/runs/$ARM; mkdir -p $O
export MEMBER_FRONT=http://127.0.0.1:8851 M7W4=$B/k CHAIN=repo:65536
KNOBS="$KNOBS" DURATION_S=$((LOAD_S + 60)) node tests/m7/wp4/load/churnwatch.mjs > $O/watch.jsonl 2>$O/watch.err &
wp=$!
( while kill -0 $wp 2>/dev/null; do echo "$(date -u +%T) $(top -b -n 1 | awk '/workerd/{printf "%s ", $9}')" >> $O/cpu.txt; sleep 10; done ) &
sleep 15
B=$B KEEP=1 FROM=load UNTIL= COLOS=LAX,ORD N=${N:-240} ISSUES=8 RATE=${RATE:-50} LOAD_S=$LOAD_S AFTER_MIN=0 \
  bash tests/m7/wp4/load/fullbed.sh > $O/load.out 2>&1
echo "LOAD exit $?" >> $O/load.out
cp $B/k/row/cal.jsonl $O/cal.jsonl 2>/dev/null
wait $wp
echo DONE > $O/done
