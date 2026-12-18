#!/usr/bin/env bash
# R47's combined sealed row, row 4 on graft-m7h (the lead's GO of 2026-12-09; `tests/m7/results/m7-r47-sealed-plan.md`):
# `tests/m7/hosted/bm7sh.sh`'s phases with BM7SH_ROW=4, run in order as one chain under a supervised orb service:
#
#   amp orb service start r47-row4 --cwd <checkout> --command "bash tests/m7/r47/row4.sh chain"
#
# Steps: start keys image tf init sites genesis ops front vault r0 seal enable4 r1 roll4 seed actions pagescan (row 16
# adds edgecheck after roll4, and git, j2 and j4 after seed), then
# `down`. Each step logs to tests/m7/raw/bm7sh-4/<step>.log (bm7sh.sh's own) and its output to <step>.out; marks.log
# has one line per step and stop. Stops: bm7sh.sh's own ($5 on the prefix since the row's start, $8 on the prefix's UTC
# day, a roll step held 30 min past its dwell, the 1% step's projection past $5), the spend read here every 2 minutes,
# each step's time limit, and a stop request: `touch tests/m7/raw/bm7sh-4/stop.request` (the thread's scheduled check
# does it on the first PAGE line in Workers Logs). Any non-zero exit, a signal included, runs `down`: graft-ops' cron
# off, the spend into final.usd, the deploy token revoked, bm7sh.sh's teardown with its read-back, and the spend again.
# A chain started again after one that never ended runs `down` only.
#
# DRILL=1 proves the trap path at $0: marks under /tmp/r47row4drill, every step and every part of `down` only prints
# its name, DRILL_FAIL=<step> exits 1 there, DRILL_HANG=<step> sleeps past DRILL_MAX, DRILL_STOP=<step> writes the stop
# request during it, and the spend reads DRILL_COST.
set -uo pipefail
STEP=${1:?step}
REPO=$(cd "$(dirname "$0")/../../.." && pwd); cd "$REPO" || exit 1
# An orb service starts with neither the accounts' variables nor the shell's PATH.
export PATH=$HOME/.cargo/bin:$HOME/.local/bin:/usr/local/bin:/usr/bin:/usr/sbin:/bin:$PATH
[ -n "${CLOUDFLARE_API_TOKEN:-}" ] || { set -a; . "$HOME/.env"; set +a; }
# R47_ATTEMPT=5, 6, ...: a rerun of row 4 with its own state (~/.graft-m7h-<n>) and logs (tests/m7/raw/bm7sh-<n>).
export BM7SH_ROW=${R47_ATTEMPT:-4} BM7SH_NO_WINDOW=1
O=$REPO/tests/m7/raw/bm7sh-$BM7SH_ROW
[ -n "${DRILL:-}" ] && O=/tmp/r47row4drill
mkdir -p "$O"
STEPS="start keys image tf init sites genesis ops front vault r0 seal enable4 r1 roll4 seed actions pagescan"
# R47_ATTEMPT=11 and up is F348's hosted check (the lead's GO of 2026-12-10): no vault; the front's GET /api/v3/meta
# before the roll (meta0); R1 changes only front/, so roll4 is one FrontRoll; then f348's gated journeys. $3 stop.
LIMIT=5
[ "$BM7SH_ROW" -ge 11 ] && { STEPS="start keys image tf init sites genesis ops front r0 seal enable4 meta0 r1 roll4 f348 pagescan"; LIMIT=3; }
# R47_ATTEMPT=13 and up is F349's hosted row (the lead's GO of 2026-12-12): F348's chain to R1, then step 1 (R1 carries
# F348's bug: a probe breach at 1%, a page, an Abort to R0) and step 2 (R2, a correct front, passes on the probe).
# $5 on the row, and the chain tears down 3 h after it started, whatever it is doing.
DEADLINE=""
[ "$BM7SH_ROW" -ge 13 ] && { STEPS="start keys image tf init sites genesis ops front r0 seal enable4 meta0 r1 f349a f349b pagescan"; LIMIT=5; DEADLINE=${DRILL_DEADLINE:-10800}; }
# R47_ATTEMPT=16 and up is M7's combined sealed row (FRAME.md, the operator's decision of 2026-12-18): row 4's chain
# with the edge probe, every journey and the Actions job after the roll, and `edgecheck`. $5 on the row, no deadline.
[ "$BM7SH_ROW" -ge 16 ] && { STEPS="start keys image tf init sites genesis ops front vault r0 seal enable4 r1 roll4 edgecheck seed git j2 j4 actions pagescan"; DEADLINE=""; }
mark() { echo "$(date -u +%FT%TZ) $*" | tee -a "$O/marks.log"; }
phase() {
  if [ -n "${DRILL:-}" ]; then
    echo "drill: $1"
    [ "${DRILL_FAIL:-}" = "$1" ] && return 1
    [ "${DRILL_HANG:-}" = "$1" ] && sleep 3600
    [ "${DRILL_STOP:-}" = "$1" ] && { touch "$O/stop.request"; sleep 30; }
    return 0
  fi
  case $1 in
    actions)
      # Row 3's job (02-short.yml, `on: push`) started by the push itself (21.12): F337 (a)'s PUSH_TRIGGER on by the
      # view alone. No 21.5 is enabled, so the job runs with no job token (the lead's ruling 3).
      BM7SH_PUSH=1 bash tests/m7/hosted/bm7sh.sh actions ;;
    *) bash tests/m7/hosted/bm7sh.sh "$1" ;;
  esac
}
cost() {
  if [ -n "${DRILL:-}" ]; then echo "${DRILL_COST:-0}"; return; fi
  local s; s=$(PREFIX=graft-m7h python3 tests/fanout/acctcost.py "$(cat "$O/start.iso")" "$(date -u +%FT%TZ)" 2>/dev/null |
    head -1 | jq -r '.prefix_usd // empty' 2>/dev/null)
  echo "${s:-unknown}"
}
over() { python3 -c "import sys; sys.exit(0 if float(sys.argv[1]) >= float(sys.argv[2]) else 1)" "$1" "$LIMIT"; }

case $STEP in
down)
  # Each part runs whatever the one before answered; the exit is the first failure.
  rc=0
  for p in cronoff final revoke teardown spend; do
    if [ -n "${DRILL:-}" ]; then echo "drill: down $p"; r=0
    else
      case $p in
        cronoff) curl -s -m 60 -X PUT -H "Authorization: Bearer $CLOUDFLARE_API_TOKEN" -H 'content-type: application/json' --data '[]' \
                   "https://api.cloudflare.com/client/v4/accounts/$CLOUDFLARE_ACCOUNT_ID/workers/scripts/graft-m7h-ops/schedules" |
                   jq -c '{ops_schedules: .result.schedules, errors: [.errors[]?.code]}' >"$O/down-cronoff.out" 2>&1; r=0 ;;
        final) s=$(cost); [ "$s" = unknown ] || echo "$s" >"$O/final.usd"; echo "final $s" >"$O/down-final.out"; r=0 ;;
        *) bash tests/m7/hosted/bm7sh.sh "$p" >"$O/down-$p.out" 2>&1; r=$? ;;
      esac
    fi
    mark "down: $p exit $r"; [ "$p" = revoke ] && r=0; [ $rc = 0 ] && rc=$r
  done
  exit $rc ;;
chain)
  if [ -f "$O/chain.started" ] && [ ! -f "$O/chain.ended" ]; then
    mark "chain: an earlier chain never ended; down only"; bash "$0" down; mark "chain: down exit $?"; touch "$O/chain.ended"
    exec sleep infinity
  fi
  # The supervisor restarts an exited service: an ended chain idles instead of starting again.
  [ -f "$O/chain.ended" ] && { [ -f "$O/idle" ] || { mark "chain: already ended; idle"; touch "$O/idle"; }; exec sleep infinity; }
  rm -f "$O/stop.request"; touch "$O/chain.started"; c0=$(date +%s)
  # What is standing, for the lead's watchdog (2026-12-12): the prefix, the attempt and its start, until `down` ends.
  # What is standing, for the lead's watchdog (2026-12-12): the prefix, the attempt and its start, pushed to the row's
  # branch before anything is created, and set to none once `down` ends clean.
  active() {
    [ -n "${DRILL:-}" ] && return 0
    echo "$1" >"$REPO/tests/m7/r47/active.txt"
    git -C "$REPO" add tests/m7/r47/active.txt && git -C "$REPO" commit -q -m "R47 row attempt $BM7SH_ROW: $1" -m "Amp-Thread-ID: https://ampcode.com/threads/${AMP_THREAD_ID:-unknown}" \
      && git -C "$REPO" push -q origin HEAD >/dev/null 2>&1 && mark "active.txt pushed: $1" || mark "active.txt NOT pushed: $1"
  }
  killtree() { local c; for c in $(pgrep -P "$1"); do killtree "$c"; done; kill -KILL "$1" 2>/dev/null; }
  trap 'exit 143' TERM HUP INT
  trap 'rc=$?; mark "chain: exit $rc, tearing down"; bash "$0" down; d=$?; mark "chain: down exit $d"; [ $d = 0 ] && active "none: graft-m7h attempt $BM7SH_ROW torn down $(date -u +%FT%TZ)"; touch "$O/chain.ended"' EXIT
  for s in $STEPS; do
    case $s in
      image | ops | genesis) max=5400 ;; roll4) max=$((12 * 3600)); [ "$BM7SH_ROW" -ge 16 ] && max=$((14 * 3600)) ;; r1 | r0 | actions | f349a) max=3600 ;; f349b) max=7200 ;; *) max=1800 ;;
    esac
    max=${DRILL_MAX:-$max}
    if [ "$s" != start ] && [ "$s" != keys ]; then
      sp=$(cost); echo "$(date -u +%FT%TZ) before $s: \$$sp" >>"$O/spend.log"
      [ "$sp" = unknown ] && { mark "chain: spend unreadable before $s"; exit 6; }
      over "$sp" && { mark "chain: \$$sp before $s, past the \$$LIMIT stop"; exit 3; }
    fi
    # The lead's host guard (2026-12-12): genesis starts only after 45 minutes of host uptime.
    if [ "$s" = genesis ] && [ -z "${DRILL:-}" ]; then
      up=$(( $(date +%s) - $(date -d "$(uptime -s)" +%s) ))
      [ "$up" -ge 2700 ] || { mark "chain: host up ${up} s, under 45 min before genesis"; exit 10; }
      mark "chain: host up ${up} s (since $(uptime -s)) before genesis"
    fi
    [ "$s" = keys ] && active "graft-m7h attempt $BM7SH_ROW standing since $(cat "$O/start.iso" 2>/dev/null || date -u +%FT%TZ), build $(git -C "$REPO" rev-parse --short HEAD), owned by thread ${AMP_THREAD_ID:-unknown} (chain service ${R47_SERVICE:-unknown}); tear down by prefix if that orb is unreachable"
    mark "chain: $s"; phase "$s" >"$O/$s.out" 2>&1 & pid=$!; t0=$(date +%s); t=$t0
    while kill -0 $pid 2>/dev/null; do
      sleep 10
      [ -f "$O/stop.request" ] && { mark "chain: stop requested during $s ($(cat "$O/stop.request"))"; killtree $pid; wait $pid; exit 5; }
      if [ $(( $(date +%s) - t )) -ge 120 ] && [ "$s" != start ] && [ "$s" != keys ]; then
        t=$(date +%s); sp=$(cost); echo "$(date -u +%FT%TZ) during $s: \$$sp" >>"$O/spend.log"
        if over "${sp/unknown/0}"; then mark "chain: \$$sp during $s, killed"; killtree $pid; wait $pid; exit 3; fi
        # Row 16: the roll stops on its first PAGE line in Workers Logs, read with the spend (the stop request's rule).
        if [ "$BM7SH_ROW" -ge 16 ] && [ "$s" = roll4 ] && [ -z "${DRILL:-}" ]; then
          pg=$(python3 tests/m7/r47/logs.py graft-m7h "$(cat "$O/start.iso")" "$(date -u +%FT%TZ)" "PAGE " 2>/dev/null | jq -r .lines)
          [ "${pg:-0}" = 0 ] || { mark "chain: $pg PAGE lines during $s, killed"; killtree $pid; wait $pid; exit 5; }
        fi
      fi
      [ $(( $(date +%s) - t0 )) -ge "$max" ] && { mark "chain: $s ran past $max s, killed"; killtree $pid; wait $pid; exit 7; }
      [ -n "$DEADLINE" ] && [ $(( $(date +%s) - c0 )) -ge "$DEADLINE" ] && { mark "chain: $DEADLINE s since the chain started, killed during $s"; killtree $pid; wait $pid; exit 9; }
    done
    wait $pid; rc=$?; echo "$s $rc" >>"$O/results"; mark "chain: $s exit $rc"
    [ $rc = 0 ] || exit $rc
  done
  mark "chain: every step passed; down"
  trap - EXIT; bash "$0" down; d=$?; mark "chain: down exit $d"; [ $d = 0 ] && active "none: graft-m7h attempt $BM7SH_ROW torn down $(date -u +%FT%TZ)"; touch "$O/chain.ended"; exec sleep infinity ;;
*) sed -n '2,20p' "$0"; exit 2 ;;
esac
