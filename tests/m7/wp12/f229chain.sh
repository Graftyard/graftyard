#!/bin/bash
# F229's hosted row as one unattended chain (tests/m7/results/f229-network-gc-hosted-plan.md), run as a supervised orb
# service so it outlives the agent:
#
#   amp orb service start f229-chain --command "bash tests/m7/wp12/f229chain.sh"
#
# The days and the row's phases in order (f229row.sh, f229.mjs), a watch every 2 minutes, and the teardown, which runs
# by itself on any exit: a failed step, the $1 stop or the wall (a watcher kills the chain), a signal, or the end.
# Teardown: the site-off day, the edge's rollback read back, every shard torn down, then site a's next */15 sweep of the
# root network read from Workers Logs. A restart after a crash (the started marker without the done marker) runs only
# the teardown, so the install is never left on the row's days. Logs: tests/m7/raw/f229/chain.log and each step's log.
# F229_STAGE=rescue runs line 6's rescue stage (tests/m7/results/f229-rescue-plan.md) in place of young, race and
# guard: rescue (an invalid order exits 6 and the chain tears down; it runs probe), the confirming run, afterdrop, verify.
# F229_STAGE=afterdrop runs line 6.4 alone on a rescue stage that already ran (F229_NAME names its repositories, whose
# held packs are gone): the site day (this tree's build, GC off: the shard's catch-up runs in the site), the edge day,
# afterdrop and verify; the teardown's site-off day follows.
set -u
REPO=$(cd "$(dirname "$0")/../../.." && pwd); cd "$REPO"
# A rerun: F229_NAME (fresh repositories), F229_RAW (its logs), STATE (its markers) and STOP (what is left of $1).
export F229_NAME=${F229_NAME:-f229} F229_RAW=${F229_RAW:-f229} STATE=${STATE:-$HOME/.graft-f229} STOP=${STOP:-1}
F229_STAGE=${F229_STAGE:-race}
O=$REPO/tests/m7/raw/$F229_RAW; mkdir -p "$O"
W=$STATE; mkdir -p "$W"
SJ=$HOME/.graft-m2b/$F229_NAME/state.json
export GRAFT_EDGE=https://graft-m2b-edge.$CF_WORKERS_SUBDOMAIN.workers.dev
export PATH=$HOME/.cargo/bin:$PATH CARGO_INCREMENTAL=0
scrub() { sed -E -e "s/$CLOUDFLARE_ACCOUNT_ID/<install-account>/g" -e "s/$CF_WORKERS_SUBDOMAIN/<sub>/g" -e "s#$HOME/#~/#g"; }
say() { echo "$(date -u +%FT%TZ) $*" | scrub >>"$O/chain.log"; }
row() { bash tests/m7/wp12/f229row.sh "$@" >/dev/null 2>&1; }
drv() { local p=$1; shift; node tests/m7/wp12/f229.mjs "$p" "$@" 2>&1 | scrub >>"$O/$p.log"; return "${PIPESTATUS[0]}"; }
# Now on Cloudflare's clock less 5 s, for a Workers Logs search's start (`f229.mjs since`, the edge's `Date` offset):
# run 5c's orb ran 68 s ahead, and a search from its clock missed every rehydrate line. If the edge does not answer,
# the orb's clock less 2 minutes.
cfnow() {
  local t; t=$(node tests/m7/wp12/f229.mjs since 2>>"$O/since.log" | tee -a "$O/since.log" | tail -1)
  [[ $t =~ ^[0-9]{4}-[0-9]{2}-[0-9]{2}T ]] && { echo "$t"; return; }
  say "since: no edge offset; the orb's clock less 120 s"; date -u -d '-120 sec' +%FT%TZ
}

# The orb's supervisor restarts a service whatever its exit (`Restart=always`), so the chain, run as service SERVICE
# (default f229-chain), stops its own unit once nothing is left to do, as tests/m7/wp4/run7.sh does: `systemctl stop`
# of `amp-svc-<name>.service`, queued with --no-block since the stop ends this process. Outside systemd it just exits.
stop_service() {
  [ -n "${INVOCATION_ID:-}" ] || return 0
  say "stopping orb service ${SERVICE:-f229-chain}"
  trap '' TERM
  sudo -n systemctl stop --no-block "amp-svc-${SERVICE:-f229-chain}.service" ||
    say "could not stop orb service ${SERVICE:-f229-chain}; stop it by hand"
  sleep 30
}

if [ -e "$W/chain.done" ]; then say "already done; nothing to do"; stop_service; exit 0; fi

teardown() {
  [ -e "$W/chain.teardown" ] && return
  touch "$W/chain.teardown"
  # Nothing interrupts the teardown: the stopper goes first, and a second TERM is ignored.
  trap '' TERM INT
  [ -n "${STOPPER:-}" ] && kill "$STOPPER" 2>/dev/null
  [ -n "${WATCH:-}" ] && kill "$WATCH" 2>/dev/null
  say "teardown (exit $1)"
  # The site-off day once a site day began; the edge rollback once the edge day began (each marker precedes its deploy).
  if [ -e "$W/site1.done" ]; then row siteoff; say "siteoff exit $?"; fi
  if [ -e "$W/edge.done" ]; then row revert; say "revert exit $?"; fi
  # The sweep fails when a shard is still running after it; the chain says so in its log, and `sweep.failed` stays
  # for the report, since that container bills until it is stopped.
  row sweep; local sw=$?; say "sweep exit $sw"
  [ "$sw" = 0 ] || { touch "$W/sweep.failed"; say "SWEEP FAILED: a shard container is still running; stop it by hand"; }
  local t0; t0=$(cfnow)
  # Site a's next */15 sweep after the site-off day, plus 8 minutes for its run and Workers Logs.
  local now; now=$(date +%s); local next=$(( (now / 900 + 1) * 900 + 480 ))
  say "waiting for site a's sweep after $t0 (until $(date -u -d @$next +%T))"
  sleep $(( next - now ))
  local net; net=$(jq -r '.root // empty' "$SJ" 2>/dev/null)
  python3 tests/m7/wp12/sweeplog.py --since "$t0" --net "${net:-0}" --grep "rescue missed" --grep "not committed" 2>&1 | scrub >"$O/sweep-after.log"
  # Line 6.2: every site's rescue lines since the rescue stage began (its catch-up and rehydrate lines carry `rescued`).
  if [ -e "$W/rescue.since" ]; then
    python3 tests/m7/wp12/sweeplog.py --since "$(cat "$W/rescue.since")" --net "${net:-0}" --show --grep '"rescued":' \
      --grep "rescue missed" --grep "PAGE shard network" 2>&1 | scrub >"$O/rescue-lines.log"
    say "rescue-lines: $(grep -c '"message"' "$O/rescue-lines.log") lines"
  fi
  say "sweep-after: $(grep -c '"site": "a"' "$O/sweep-after.log") lines for site a; errors $(jq -s '[.[] | select(.grep) | .count] | add' "$O/sweep-after.log" 2>/dev/null)"
  say "final $(bash tests/m7/wp12/f229row.sh spend 2>&1 | tail -1)"
  touch "$W/chain.done"
  say "done"
}

if [ -e "$W/chain.started" ]; then
  say "restarted after a crash: teardown only"
  teardown restart
  stop_service; exit 0
fi
touch "$W/chain.started"
trap 'rc=$?; teardown $rc; stop_service' EXIT
trap 'exit 143' TERM INT

# The stop and the wall: every 3 minutes the row's spend; past either, the chain ends and the trap tears down. A
# `touch $STATE/stop` ends it the same way from inside, so the teardown runs to its end; `amp orb service stop` kills the
# service after its grace period, which cut the rerun's teardown off before its sweep.
MAIN=$$
end() { echo "$(date -u +%FT%TZ) $1: ending the chain" >>"$O/chain.log"; kill -TERM $MAIN; pkill -TERM -P $MAIN; exit; }
( n=0; while sleep 10; do
    [ -e "$W/stop" ] && end "stop marker"
    n=$((n + 10)); [ $n -lt "${STOP_EVERY:-180}" ] && continue; n=0
    s=$(bash tests/m7/wp12/f229row.sh spend 2>&1 | tail -1)
    echo "$(date -u +%FT%TZ) watch spend: $s" >>"$O/chain.log"
    # The chain's own trap waits for its foreground step, so that step goes too.
    case $s in *STOP*) end "STOP reached";; esac
  done ) &
STOPPER=$!

step() { local name=$1; shift; say "step $name"; "$@"; local rc=$?; say "step $name exit $rc"; [ $rc = 0 ] || exit $rc; }

step state row state
if [ "$F229_STAGE" = afterdrop ]; then
  [ -s "$SJ" ] || { say "no $SJ: afterdrop runs on a rescue stage that already ran"; exit 2; }
  touch "$W/site1.done"; step site1 row site1
  touch "$W/edge.done"; step edge row edge
  cfnow >"$W/rescue.since"
  step afterdrop drv afterdrop 600
  step verify drv verify
  kill "$STOPPER" 2>/dev/null
  exit 0
fi
touch "$W/site1.done"; step site1 row site1
touch "$W/edge.done"; step edge row edge
step setup drv setup
GC_CHAINS=$(jq -r '"\(.root),\(.fork)"' "$SJ")
step site2 env GC_CHAINS="$GC_CHAINS" bash tests/m7/wp12/f229row.sh site2
step windows drv windows
step doomed drv doomed
( while sleep 120; do drv state; drv heads; done ) &
WATCH=$!
step wake drv wake
if [ "$F229_STAGE" = rescue ]; then
  cfnow >"$W/rescue.since"
  step rescue drv rescue 3600
else
  step young drv young
  step race drv race 3600
  step guard drv guard
fi
# The confirming run and the sweeper's deletes: planned within one window plus site a's 15-minute sweep cadence after
# the expiring run, so up to 38 minutes (that plus one window and a planner pass, the lead's bound), read every 2
# minutes by the watch.
say "waiting for the confirming run and F's delete"
for _ in $(seq 1 19); do
  sleep 120
  tail -1 "$O/heads.log" | grep -q '"F_gone":true' && break
done
step live drv live
[ "$F229_STAGE" = rescue ] && step afterdrop drv afterdrop 2700
step verify drv verify
kill "$STOPPER" 2>/dev/null
exit 0
