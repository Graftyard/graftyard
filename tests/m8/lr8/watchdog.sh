#!/usr/bin/env bash
# LR-8's (and LR-8b's, with PREFIX, LR8_HOST and RAW set) spend stop and same-day teardown (`build/BUILD-PLAN.md`, M8-WP8; the lead's rulings of 2026-12-18): the
# docs-only tester runs on its own orb, so the stop runs here, reading only what the meter reads for the prefix. Run it
# as a supervised orb service before the tester starts:
#   amp orb service start lr8-watchdog --command "bash tests/m8/lr8/watchdog.sh"
# Every 2 minutes: the prefix's spend since START (`tests/fanout/acctcost.py`, Workers, Durable Objects and containers
# by script and application name), into tests/m8/raw/lr8/spend.log. At STOP dollars ($4), or at DEADLINE (22:00Z on
# the start's UTC day, so the teardown is the same day), or when tests/m8/raw/lr8/stop.request exists, it writes
# stop.reason, waits 60 s for the tester to see it, runs `teardown.sh`, and exits. A read that fails 5 times in a row
# stops it too, since an unread meter is no stop. DRY=1 prints what it would do and tears nothing down.
set -uo pipefail
REPO=$(cd "$(dirname "$0")/../../.." && pwd); cd "$REPO" || exit 1
export PATH=$HOME/.cargo/bin:$HOME/.local/bin:/usr/local/bin:/usr/bin:/bin:$PATH
[ -n "${CLOUDFLARE_API_TOKEN:-}" ] || { set -a; . "$HOME/.env"; set +a; }
P=${PREFIX:-graft-m8lr8}; HOST=${LR8_HOST:-git-lr8.graftyard.dev}; STOP=${STOP:-4}
python3 tests/fanout/prodguard.py "$P" "$HOST" || exit 3  # production (graft-prod) shares the account and zone
O=$REPO/${RAW:-tests/m8/raw/lr8}; mkdir -p "$O"
[ -s "$O/start.iso" ] || date -u +%FT%TZ >"$O/start.iso"
START=$(cat "$O/start.iso")
DEADLINE=${DEADLINE:-${START%%T*}T22:00:00Z}
log() { echo "$(date -u +%FT%TZ) $*" | tee -a "$O/spend.log"; }
meter() { PREFIX=$P python3 tests/fanout/acctcost.py "$START" "$(date -u +%FT%TZ)" 2>/dev/null | head -1 | jq -r '.prefix_usd // empty'; }
# The install account's meter plus, with VAULT=1, the vault account's for the same prefix (the lead's ruling for LR-8b).
spent() {
  local a v; a=$(meter); [ -n "$a" ] || return
  [ -n "${VAULT:-}" ] || { echo "$a"; return; }
  v=$(CLOUDFLARE_ACCOUNT_ID=$CLOUDFLARE_VAULT_ACCOUNT_ID CLOUDFLARE_API_TOKEN=$CLOUDFLARE_VAULT_API_TOKEN meter); [ -n "$v" ] || return
  python3 -c 'import sys; print(round(float(sys.argv[1]) + float(sys.argv[2]), 2))' "$a" "$v"
}
down() {
  echo "$1" >"$O/stop.reason"; log "STOP: $1"
  [ -n "${DRY:-}" ] && { log "DRY: would tear down $P and $HOST"; exit 0; }
  sleep 60
  s=$(spent); [ -n "$s" ] && echo "$s" >"$O/final.usd"
  bash ${TEARDOWN:-tests/m8/lr8/teardown.sh} "$P" "$HOST" >"$O/teardown.out" 2>&1; rc=$?
  log "teardown exit $rc: $(tail -1 "$O/teardown.out")"; date -u +%FT%TZ >"$O/torn"; exit $rc
}
# A supervised service restarts on exit: once a teardown has run, stay idle instead of tearing down again and
# writing the after-teardown meter over final.usd (LR-8b's second start read $0.28).
[ -s "$O/torn" ] && { echo "torn down at $(cat "$O/torn"); nothing to watch"; exec sleep infinity; }
log "watchdog up: prefix $P, host $HOST, stop \$$STOP, deadline $DEADLINE, since $START"
fails=0
while :; do
  s=$(spent)
  if [ -z "$s" ]; then
    fails=$((fails + 1)); log "spend read failed ($fails of 5)"
    [ $fails -ge 5 ] && down "the meter did not answer 5 times in a row"
  else
    fails=0; log "spend \$$s"
    [ -n "${WARN:-}" ] && python3 -c "import sys; sys.exit(0 if float(sys.argv[1]) >= float(sys.argv[2]) else 1)" "$s" "$WARN" \
      && [ ! -e "$O/warn" ] && { echo "$s" >"$O/warn"; log "WARN: spend \$$s reached \$$WARN"; }
    python3 -c "import sys; sys.exit(0 if float(sys.argv[1]) >= float(sys.argv[2]) else 1)" "$s" "$STOP" && down "spend \$$s reached the \$$STOP stop"
  fi
  [ -e "$O/stop.request" ] && down "stop requested"
  [ "$(date -u +%s)" -ge "$(date -u -d "$DEADLINE" +%s)" ] && down "the same-day deadline $DEADLINE"
  [ -e "$O/done" ] && { log "the run marked done; tear down now"; down "the run finished"; }
  sleep "${EVERY:-120}"
done
