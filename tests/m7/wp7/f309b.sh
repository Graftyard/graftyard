#!/usr/bin/env bash
# BM-7 clause 4 on a lifeboat-export restore (`tests/m7/results/m7-bm7-lifeboat-ssh-plan.md`): m7b.sh's lifeboat pair
# cut down (no precreate, `BIG_PUSHES=0`, `restore apply --dir --no-tokens`) under graft-m7l, its destination with the
# SSH front, then F309's window unchanged: `ssh.graftyard.dev`'s one Spectrum app repointed in place at the
# destination's edge, the kept key clones, the key removed after the cutoff is refused, and the app goes back. One step
# per call:
#   bash tests/m7/wp7/f309b.sh <step>
# Steps, in order: build, push (IMG and SIMG pinned), ssh-prep, src, src-genesis, boat, up, caught, seed-a, cutoff,
# seed-b, caught-b, loss, export, s3, dst, apply, check, ready, hold, window-pre, window, window-post, spend, down.
# The pair's steps are m7b.sh's, each after m7p.sh's row gate; `src-genesis`, `ready`, `hold` and the window steps are
# f309.sh's, with its revert layers (the window's cap, the `f309-watchdog` service, the operator's schedule, `down`).
# `chain <steps...>` runs them under f309.sh's chain: `$L/cap` (default $3), the window only under WINDOW_UNDER ($2),
# hold sized from WINDOW_AT, and `down` on any failure. END_BY (an ISO time) ends the chain then, in place of
# CHAIN_MAX's 3 hours from its start; a WINDOW_AT the chain cannot reach 30 minutes before END_BY is refused at once.
# WINDOW_AFTER_HOLD (seconds, with no WINDOW_AT) sets the window that long after the pair reaches `hold`. ZONE_OK (a
# file path) holds the window until the operator creates it, once WP3 confirms no terraform runs on the zone; it is
# removed at the chain's start, and a clearance not there by the window's time opens no window.
# `down` reverts the app first, runs window-post when the window failed after its PUT, then m7b.sh's down (the
# source if `loss` did not tear it down, the destination, the lifeboat's services, the R2 tokens).
# Test seams: m7b.sh's and f309.sh's; the $0 drill is `DRIVER=f309b bash tests/m7/wp7/chaindrill.sh`.
set -uo pipefail
[ -n "${CLOUDFLARE_API_TOKEN:-}" ] || [ ! -f "${ENV_FILE:-$HOME/.env}" ] ||
  eval "$(set -a; . "${ENV_FILE:-$HOME/.env}"; export -p | grep -E '^declare -x (CLOUDFLARE|CF)_[A-Z_]*=')"
root=${M7P_ROOT:-$(cd "$(dirname "$0")/../../.." && pwd)}; cd "$root" || exit 1
export P=${P:-graft-m7l} SSH_DST=1 NO_TOKENS=1 BIG_PUSHES=0 CAUGHT_CHAINS=${CAUGHT_CHAINS:-1}
python3 tests/fanout/prodguard.py "$P" || exit 3  # production (graft-prod) shares the account: tests/fanout/prodguard.py
L=${L:-$HOME/.cache/${P#graft-}}; K=${K:-$HOME/.$P}; export L K
mkdir -p "$L" "$K"; chmod 700 "$K"
# shellcheck disable=SC1091
[ -f "$L/env.sh" ] && . "$L/env.sh"
export IMG=${IMG:-} SIMG=${SIMG:-} STORE=${STORE:-}
mark() { echo "$(date -u +%FT%TZ) MARK $*" | tee -a "$L/marks.log"; }
m7b() { bash tests/m7/wp7/m7b.sh "$@"; }
m7p() { bash tests/m7/wp7/m7p.sh "$@"; }
f309() { bash tests/m7/wp7/f309.sh "$@"; }

step=${1:-}
case "$step" in
build) m7b build ;;
push|ssh-prep|spend) m7p "$step" ;;
src|boat|up|caught|seed-a|cutoff|seed-b|caught-b|loss|export|s3|dst|apply|check)
  m7p gate "$step" || exit $?
  m7b "$step"
  ;;
hold)
  # shellcheck source=tests/m7/wp7/cfclock.sh
  . tests/m7/wp7/cfclock.sh
  # WINDOW_AFTER_HOLD (seconds; the lead's ruling of 2026-12-08: "the pair's window at its hold + 5 minutes"): with no
  # WINDOW_AT, the window is set when the pair reaches here, that long after it on Cloudflare's clock.
  if [ -z "${WINDOW_AT:-}" ] && [ -n "${WINDOW_AFTER_HOLD:-}" ]; then
    t=$(cf_now) || { mark "hold: Cloudflare's Date header unreadable; no window"; exit 1; }
    WINDOW_AT=$(date -u -d "@$(( t + WINDOW_AFTER_HOLD ))" +%FT%TZ); export WINDOW_AT
    echo "$WINDOW_AT" >"$L/window-at"; mark "hold: window set to $WINDOW_AT (reached at Cloudflare $(date -u -d "@$t" +%TZ), + $WINDOW_AFTER_HOLD s)"
  fi
  # Never late (the lead's GO, 2026-12-08): a pair that reaches `hold` more than WINDOW_GRACE (60 s) after WINDOW_AT,
  # on Cloudflare's clock, opens no window and tears down. f309.sh's `hold` alone would open it at once.
  if [ -n "${WINDOW_AT:-}" ]; then
    t=$(cf_now) || { mark "hold: Cloudflare's Date header unreadable; no window"; exit 1; }
    [ "$t" -le $(( $(date -u -d "$WINDOW_AT" +%s) + ${WINDOW_GRACE:-60} )) ] ||
      { mark "hold: reached at Cloudflare $(date -u -d "@$t" +%TZ), past WINDOW_AT $WINDOW_AT; no window"; exit 1; }
  fi
  # ZONE_OK (a file): the window opens only once it exists, which the row's operator creates when WP3 has answered
  # that no terraform apply or destroy runs on the zone and holds them until the window is reported closed. Not there
  # by WINDOW_AT + WINDOW_GRACE: no window, and the row tears down (never late).
  if [ -n "${ZONE_OK:-}" ]; then
    mark "hold: waiting for the zone's clearance ($ZONE_OK)"
    dl=$(( $(date -u -d "${WINDOW_AT:?ZONE_OK needs a window time}" +%s) + ${WINDOW_GRACE:-60} ))
    until [ -f "$ZONE_OK" ]; do
      t=$(cf_now) && [ "$t" -gt "$dl" ] && { mark "hold: no zone clearance by $(date -u -d "@$dl" +%TZ); no window"; exit 1; }
      sleep 5
    done
    mark "hold: zone cleared: $(head -c 200 "$ZONE_OK")"
  fi
  f309 hold
  ;;
src-genesis)
  # f309.sh's `release post`, then the genesis digest recorded in install.toml as `install` records it:
  # `lifeboat init` (`boat`) refuses a genesis install.toml does not name. graft-m7l's first start (2026-12-08
  # 19:11Z) stopped there; tests/lifeboatbed/run.sh records it the same way.
  f309 src-genesis || exit $?
  python3 - "$K/src/install.toml" "$(sha256sum "$K/src/genesis.signed" | cut -c1-64)" <<'PY' || exit 1
import re, sys
p, d = sys.argv[1], sys.argv[2]
t = re.sub(r'(?m)^genesis = ".*"\n', "", open(p).read())
i = t.find("\n[[")
t = t + f'genesis = "{d}"\n' if i < 0 else t[:i] + f'\ngenesis = "{d}"' + t[i:]
open(p, "w").write(t)
print(f"install.toml: genesis = {d}")
PY
  ;;
ready|window-pre|window|window-post|revert|canary|canary-del) f309 "$step" ;;
watchdog) f309 watchdog "${2:?deadline}" ;;
down)
  [ -f "$L/spectrum-before.json" ] && [ ! -f "$L/reverted" ] && f309 revert
  [ -f "$L/w0-sent" ] && [ ! -f "$L/post-ran" ] && { mark "down: the window failed after w0; window-post first"; f309 window-post; }
  f309 canary-del
  m7b down; rc=$?
  tail -12 "$L/teardown.log"
  exit $rc
  ;;
chain)
  shift
  # A clearance is this run's only: one left from an earlier run never opens a window.
  [ -z "${ZONE_OK:-}" ] || rm -f "$ZONE_OK"
  if [ -n "${END_BY:-}" ]; then CHAIN_MAX=$(( $(date -u -d "$END_BY" +%s) - $(date +%s) )) || exit 1; export CHAIN_MAX; fi
  # A chain without `build` reads what an earlier build wrote: refused before any step when it is not all there.
  [[ " $* " = *" build "* ]] || m7b preflight || exit 1
  export CHAIN_SCRIPT=$root/tests/m7/wp7/f309b.sh
  export STEP_LIMITS=${STEP_LIMITS:-"build=1800 caught=2100 caught-b=2100 apply=1800 check=1800 hold=3600 window=660"}
  f309 chain "$@"
  ;;
*) echo "usage: f309b.sh build|push|ssh-prep|src|src-genesis|boat|up|caught|seed-a|cutoff|seed-b|caught-b|loss|export|s3|dst|apply|check|ready|hold|window-pre|window|window-post|spend|down|revert|watchdog <epoch>|chain <steps...>"; exit 1 ;;
esac
