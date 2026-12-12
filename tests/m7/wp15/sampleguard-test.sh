#!/bin/bash
# $0 check of tests/m7/wp15/sampleguard.sh against the guard it replaced (bf87v.sh before vault13's restart: 12 polls
# of 10 s, then STOP). A stub sampler stands in for bf87sample.py. Time runs at 1/10: the old guard's 120 s is 12 s,
# FIRST_PASS_MIN=20 is 120 s, and vault13's slow first cron (about 6.5 minutes after init, as F359's probe saw) is 39 s.
#
#   bash tests/m7/wp15/sampleguard-test.sh      # about 70 s; exits 0 when every case matches
set -u
cd "$(dirname "$0")/../../.."
. tests/m7/wp15/sampleguard.sh
D=$(mktemp -d); trap 'rm -rf "$D"; pkill -P $$ 2>/dev/null; kill $(jobs -p) 2>/dev/null' EXIT
fail=0
check() { if [ "$2" = "$3" ]; then echo "ok   $1 ($2)"; else echo "FAIL $1: got $2, want $3"; fail=1; fi; }
# The stub: writes its first sample after $1 s, then one every $2 s until $3 samples, then exits (0 means never writes).
stub() { (sleep "$1"; [ "$3" = 0 ] && exec sleep 600; for i in $(seq "$3"); do echo "{\"n\":$i}" >>"$4"; sleep "$2"; done) & }
old_guard() { for n in $(seq 12); do [ -s "$1" ] && return 0; sleep 1; done; [ -s "$1" ]; }
export SAMPLE_POLL_S=1

# 1. The slow first cron: first sample 39 s after init. The old guard stops the row; the new one waits and passes.
S=$D/slow-old; stub 39 12 3 "$S"; old_guard "$S"; check "slow first cron, old guard" $? 1
S=$D/slow-new; stub 39 12 3 "$S"; t=$SECONDS; first_sample "$S" $! 120; rc=$?
check "slow first cron, new guard" $rc 0; check "slow first cron, first sample after 39 s" $((SECONDS - t >= 38)) 1

# 2. No first pass at all within FIRST_PASS_MIN: the new guard stops (rc 1), as the lead's rule wants. 5 s here.
S=$D/none; stub 0 0 0 "$S"; first_sample "$S" $! 5; check "no vault pass within the wait" $? 1

# 3. The sampler exits before its first sample (a bad token, say): stop at once, not at the end of the wait.
S=$D/dead; (exit 1) & p=$!; sleep 1; t=$SECONDS; first_sample "$S" $p 120; rc=$?
check "sampler dies before its first sample" $rc 2; check "...within 3 s" $((SECONDS - t <= 3)) 1

# 4. The sampler dies after its first sample: the watch loop's stale rule still stops the row. Replayed by mtime:
# a sample written 9 minutes ago is not stale, one written 11 minutes ago is, at bf87v.sh's 600 s.
S=$D/later; echo '{"n":1}' >"$S"
touch -d '9 minutes ago' "$S"; sample_stale "$S" 600; check "sample 9 minutes old" $? 1
touch -d '11 minutes ago' "$S"; sample_stale "$S" 600; check "sample 11 minutes old (sampler died)" $? 0

# 5. The spend or hard stop still ends the wait for a first pass (bf87v.sh's `stopping`).
stopping() { return 0; }
S=$D/stop; stub 0 0 0 "$S"; SECONDS=0; first_sample "$S" $! 200; rc=$?; unset -f stopping
check "spend stop during the wait" $rc 3

[ $fail = 0 ] && echo PASS || echo FAIL
exit $fail
