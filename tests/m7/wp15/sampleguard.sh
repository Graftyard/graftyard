# The state sampler's two guards, sourced by bf87v.sh and tested at $0 by tests/m7/wp15/sampleguard-test.sh.
#
# first_sample SAMPLES PID WAIT_S: waits for the first line of SAMPLES, which bf87sample.py writes once `state/vault`
# exists, so after the vault's first pass. A new vault's crons take up to 15 minutes to start firing [doc: Workers,
# Cron Triggers, "Update configuration"]: vault13's first start stopped 120 s after `vault init` with no pass yet, and
# F359's probe saw its first invocation 6.5 minutes after the PUT. Returns 0 on the first sample, 1 when WAIT_S passes
# without one (the vault never ran: a finding, not something to wait out), 2 when the sampler process PID exits first.
# Calls `stopping` (bf87v.sh's spend and hard stop) once a minute when it is defined, and returns 3 when it says stop.
first_sample() {
  local samples=$1 pid=$2 wait_s=$3 start=$SECONDS next=$((SECONDS + 60))
  while :; do
    [ -s "$samples" ] && return 0
    kill -0 "$pid" 2>/dev/null || { [ -s "$samples" ] && return 0; return 2; }
    [ $((SECONDS - start)) -ge "$wait_s" ] && return 1
    if [ $SECONDS -ge $next ] && declare -F stopping >/dev/null; then
      stopping && return 3
      next=$((SECONDS + 60))
    fi
    sleep "${SAMPLE_POLL_S:-10}"
  done
}

# sample_stale SAMPLES MAX_S: true when SAMPLES was last written more than MAX_S seconds ago, so a sampler that died or
# stopped writing after its first sample stops the row (bf87v.sh's watch loop, 600 s as before).
sample_stale() {
  [ $(( $(date +%s) - $(stat -c %Y "$1") )) -gt "$2" ]
}
