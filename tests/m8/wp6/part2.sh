#!/usr/bin/env bash
# M8-WP6 Part 2, LR-6 at 2,000 developers, in one command (`tests/m8/results/m8-wp6-plan.md`, "Part 2 under $200"):
#
#   amp orb service start m8scale2 --command 'bash tests/m8/wp6/part2.sh'            # option F: 3 h window
#   amp orb service start m8scale2 --command 'SHAPE=G bash tests/m8/wp6/part2.sh'    # option G: 2 h window
#
# Run from a worktree at main (it builds what it deploys). It waits for the next 00:30Z so the row falls in one UTC
# day, then runs tests/m7/wp4/run7.sh's self-tearing chain from `prep` to `down` under graft-m8scale. The chain's own
# stops hold: the prefix's spend over STOP ($200) or the account's day over ACCT_STOP, read before each step and every
# 2 minutes during one, a step past its STEP_MAX or the row past ROW_MAX, and any non-zero exit all run `down`, which
# reads the prefix's spend by component into $K/row/by.jsonl and the spend ledger, deletes every resource under the
# prefix, and reads it back. The load's own stop, SCALE_STOP, sits under STOP so the drain and teardown fit.
#
# State goes to fresh directories (K, L below), not Part 1's: its start.iso would date the prefix meter from Part 1's
# day and its finished chain.lock would make this chain stop at once. A restart of the service after the chain started
# skips the wait, and run7.sh tears down instead of starting the row again.
#
# STEPS, K, L and NOW=1 (no wait) are for the $0 proofs with STUB=1 only.
set -uo pipefail
root=$(cd "$(dirname "$0")/../../.." && pwd); cd "$root" || exit 1
export P=graft-m8scale
python3 tests/fanout/prodguard.py "$P" || exit 3
export K=${K:-$HOME/.graft-m8scale-p2} L=${L:-$HOME/.cache/m8scale-p2} SERVICE=${SERVICE:-m8scale2}
mkdir -p "$L"

# Part 1's measured rate, $68.5 a million commands over the load's window (`tests/m8/results/m8-wp6-part1.md`), the
# figure that holds if K16's fix saves nothing on Cloudflare: the load's fit drops a step only if even that rate
# would pass SCALE_STOP. ACCT_STOP sits $8 under the account's $180 a UTC day: a read lags the meter by minutes, the
# chain reads every 2 minutes at up to about $35 an hour, and `down` spends about $1 after the stop.
export STOP=200 ACCT_STOP=${ACCT_STOP:-172} SCALE_STOP=${SCALE_STOP:-185} SCALE_USD_PER_M=68.5 CHECK_S=120
export SHARD_INSTANCE=standard-4 NETS_N=30 CAL_USERS=2000 CAL_PAR=8 CAL_N=240 SCALE_MERGES=1
export LINUX_BARE=$HOME/m8seed/linux.git LINUX_PLAN=$HOME/m8seed/linux.plan GIT_BARE=$HOME/m8seed/git.git
# A 10-minute ramp at 60/s and 120/s, then 180/s to the end of the window: 3 h for F, 2 h for G.
case ${SHAPE:-F} in
  F) export SCALE_STEPS=60:600,120:600,180:9600 ;;
  G) export SCALE_STEPS=60:600,120:600,180:6000 ;;
  *) echo "SHAPE is F or G"; exit 1 ;;
esac
# 2,000 users at 8 at once take about 96 minutes (Part 1: 300 in 866 s), past the seed networks' 1-hour warm window,
# so `cold` reads lapsed networks (K15). The row: build, setup, nets, users, cold, the window and `down` take about
# 7 to 8 hours from 00:30Z; ROW_MAX stops it at 10, by 10:30Z, inside the same UTC day.
export STEP_MAX=users=9000 ROW_MAX=36000

steps=${STEPS:-prep build push init sites appsinit siteday genesis install apps tools mint ops seed nets users imagecheck cold scale down}

if [ -z "${STUB:-}" ]; then
  for f in "$LINUX_BARE" "$GIT_BARE" "$LINUX_PLAN"; do [ -e "$f" ] || { echo "missing $f"; exit 1; }; done
  [ -x tests/m0/node_modules/.bin/wrangler ] || (cd tests/m0 && npm ci -s) || { echo "npm ci in tests/m0 failed"; exit 1; }
fi
if [ ! -e "$L/chain.lock" ]; then
  # A fresh row: the monorepo's resume mark from an earlier install would skip its first pushes.
  [ -n "${STUB:-}" ] || rm -f "$LINUX_PLAN".*.done
  if [ -z "${NOW:-}" ]; then
    m=$((10#$(date -u +%H) * 60 + 10#$(date -u +%M)))
    if [ $m -lt 30 ] || [ $m -ge 60 ]; then
      wait_s=$(( ($(date -u -d "$( [ $m -lt 30 ] && echo today || echo tomorrow ) 00:30" +%s) - $(date -u +%s)) ))
      echo "$(date -u +%FT%TZ) part2: waiting ${wait_s} s for 00:30Z" | tee -a "$L/marks.log"
      sleep "$wait_s"
    fi
  fi
  echo "$(date -u +%FT%TZ) part2: shape ${SHAPE:-F}, steps $SCALE_STEPS, from $(git rev-parse --short=9 HEAD)" | tee -a "$L/marks.log"
fi
# shellcheck disable=SC2086
exec bash tests/m7/wp4/run7.sh chain $steps
