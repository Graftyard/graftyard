#!/usr/bin/env bash
# BF-86's deployment clause hosted on graft-m4a (M7-WP14 piece 1; the lead's GO, stop $2;
# `tests/m7/results/m7-wp14-deployments-design.md`). One step per call, each logged to tests/m7/raw/bf86-m4a/<step>.log
# (scrubbed), or `chain` to run them all in order with the teardown below.
#
# PIECE=2 runs piece 2's row instead (deployments, 32.63; the design doc's "Piece 2 hosted plan"): logs under
# tests/m7/raw/bf86-m4a-p2/, logins m7d*h2 from id base 7870000, the edge day adds 32.63 too, a second site day
# `site2` after the edge day adds GRAFTYARD_DEPLOYMENTS=1 (the lead's order: the flag only on the site day after the
# one that enables 32.63), the drive reads the deployments with `gh api` (GH=1) and keeps the hook payloads, and
# validate.py checks the replies. site-back drops GRAFTYARD_DEPLOYMENTS as well.
#
#   bash tests/envbed/m4a.sh <step>
#
# Steps, in order:
#   state      every script's deployment, the edge's format count, site a's flags, the row's spend
#   site       site day from TREE (main 6ad00606, test-faults) through `fork-row.sh site` (every live flag and the
#              insights consumer kept, the live shard image), adding GRAFTYARD_PUSH_TRIGGER=1 and GRAFTYARD_ENVIRONMENTS=1
#   edge       edge day from TREE: the live FORMATS_ENABLED plus 32.61 and 21.16 (readers.py check first); the formats
#              before are kept in $O/formats.before
#   drive      envbed's driver against the edge (logins m7d*<ENVBED_TAG>), with one unmodified actions/runner 2.338.2
#              (RUNNER) registered for the repository before the first push; replies for validate.py in $W/bf86/replies
#   edge-back  edge day from TREE with $O/formats.before
#   site-back  site day from TREE without GRAFTYARD_PUSH_TRIGGER and GRAFTYARD_ENVIRONMENTS: site a's flags of `site`'s before
#   teardown   every shard container stopped (teardown.py --sweep --shardkill); fails while one runs
#   cost       graft-m4a since `site`
#   site2      (PIECE=2) site day from TREE adding GRAFTYARD_DEPLOYMENTS=1, every flag `site` set kept
#   chain      state site edge [site2] drive edge-back site-back teardown cost, each into $O/<step>.out, stopping at the first
#              that fails. The prefix spend is read before each step and every 2 minutes inside one: past STOP the
#              step is killed, and an unreadable spend stops the chain. Any non-zero exit of the chain (a step, a
#              step past its time, the stop, a signal) runs `down`: edge-back if the edge day started and edge-back has
#              not passed, site-back likewise, then teardown, each whatever the one before answered. A chain started
#              again after one that never ended runs `down` only.
#   down       as above, on its own
#
# Needs ~/.env (CLOUDFLARE_*, CF_WORKERS_SUBDOMAIN), ~/.graft-m4a, TREE (default /tmp/bf86tree, a worktree at main),
# BUILD_LOG (the TREE site build's log ending "build exit 0"), WEB (the web build's client directory), RUNNER (an
# unpacked actions/runner 2.338.2) and JIT (`jitconfig`, built from TREE).
set -uo pipefail
STEP=${1:?step}
REPO=$(cd "$(dirname "$0")/../.." && pwd); cd "$REPO"
set -a; . "$HOME/.env"; set +a
source tests/am1/lf13/env-m4a.sh
export TREE=${TREE:-/tmp/bf86tree} BUILD_LOG=${BUILD_LOG:-$HOME/bf86/site-build.log} WEB=${WEB:-/tmp/bf86web}
export RUNNER=${RUNNER:-/tmp/runner} JIT=${JIT:-$REPO/target/release/examples/jitconfig}
P=${PIECE:-1}
if [ "$P" = 2 ]; then
  export ENVBED_TAG=${ENVBED_TAG:-h2} ENVBED_ID=${ENVBED_ID:-7870000} GH=1
  O=$REPO/tests/m7/raw/bf86-m4a-p2 FT=bf86m4a2 ADD=32.61,21.16,32.63 STEPS="state site edge site2 drive edge-back site-back teardown cost"
  DROP='GRAFTYARD_ENVIRONMENTS|GRAFTYARD_DEPLOYMENTS' OUTD=bf86p2
else
  export ENVBED_TAG=${ENVBED_TAG:-h1} ENVBED_ID=${ENVBED_ID:-7860000}
  O=$REPO/tests/m7/raw/bf86-m4a FT=bf86m4a ADD=32.61,21.16 STEPS="state site edge drive edge-back site-back teardown cost"
  DROP=GRAFTYARD_ENVIRONMENTS OUTD=bf86
fi
# DRILL=1 proves the chain's teardown at $0: logs under /tmp/bf86drill, every step but chain and down only prints its
# name (DRILL_FAIL=<step> exits 1 there, DRILL_HANG=<step> sleeps past its limit), and the spend reads DRILL_COST.
[ -n "${DRILL:-}" ] && O=/tmp/bf86drill$( [ "$P" = 2 ] && echo -p2)
mkdir -p "$O"
W=$HOME/.graft-m4a
WD=graft-m4a-edge.$CF_WORKERS_SUBDOMAIN.workers.dev
B="https://api.cloudflare.com/client/v4/accounts/$CLOUDFLARE_ACCOUNT_ID"
STOP=${STOP:-2.00}
api() { curl -s -m 60 -H "Authorization: Bearer $CLOUDFLARE_API_TOKEN" "$1" "${@:2}"; }
source "$REPO/tests/fanout/live.sh"
scrub() { sed -e "s/$CLOUDFLARE_ACCOUNT_ID/<install-account>/g" -e "s/$CF_WORKERS_SUBDOMAIN/<sub>/g" \
  -e "s/${CF_SECRETS_STORE_ID:-no-store-id}/<store>/g" -e "s#$HOME/#~/#g" -e "s#$REPO/#<checkout>/#g"; }
N=$(ls "$O" | grep -c "^$STEP\(-[0-9]*\)\?\.log$" || true)
L="$O/$STEP$( [ "$N" -gt 0 ] && echo "-$((N + 1))" ).log"
log() { { date -u +%FT%TZ; git rev-parse --short HEAD; cat; date -u +%FT%TZ; } | scrub >"$L"; cat "$L"; }
mark() { echo "$(date -u +%FT%TZ) $*" | tee -a "$O/marks.log"; }
deployment() { api "$B/workers/scripts/$1/deployments" | jq -c --arg n "$1" '.result.deployments[0] | {script: $n, created_on, versions: [.versions[]? | "\(.version_id[0:8]) \(.percentage)"]}'; }
# Every binding snapshot this script reads or keeps goes through `scrub`, so a kept `site-flags.before` or
# `*.edge-*.json` never holds the account id or the workers subdomain, and before and after compare alike.
flags() { live_settings graft-m4a-site-a 2>/dev/null | jq -r '[.result.bindings[] | select(.type == "plain_text" and (.name | test("^GRAFTYARD_"))) | "\(.name)=\(.text)"] | sort | .[]' | scrub; }
# graft-m4a's prefix since `site`, in dollars: five tries, else `unknown` (m7p.sh's rule: an unreadable read stops).
cost() {
  [ -n "${DRILL:-}" ] && { echo "${DRILL_COST:-0}"; return; }
  [ -s "$O/cost.from" ] || { echo 0; return; }
  local from o t; from=$(date -u -d @"$(cat "$O/cost.from")" +%FT%TZ)
  for t in 1 2 3 4 5; do
    o=$(PREFIX=graft-m4a timeout 100 python3 tests/fanout/acctcost.py "$from" 2>/dev/null | head -1)
    echo "$o" | jq -e .prefix_usd >/dev/null 2>&1 && { echo "$o" | jq -r .prefix_usd; return; }
    sleep 10
  done
  echo unknown
}
over() { [ "$1" = unknown ] || python3 -c 'import sys; sys.exit(0 if float(sys.argv[1]) >= float(sys.argv[2]) else 1)' "$1" "$STOP"; }
spend() { local s; s=$(cost); echo "$(date -u +%FT%TZ) graft-m4a since site \$$s (stop \$$STOP)" | tee -a "$O/spend.log"; ! over "$s"; }
edge_day() {  # edge_day <formats>: the live edge with FORMATS_ENABLED set, every other plain var kept
  LIVE_SETTINGS_OK=1 live_guard graft-m4a-edge
  local before fmt=$1 rsp lim art
  before=$(live_settings graft-m4a-edge | jq -c '[.result.bindings[] | select(.type == "plain_text") | {(.name): .text}] | add')
  echo "$before" | jq -S . | scrub >"$O/$STEP.edge-before.json"
  rsp=$(echo "$before" | jq -r .RUN_SERVICE_PUBLIC); lim=$(echo "$before" | jq -r .GRAFTYARD_CACHE_LIMIT)
  art=$(echo "$before" | jq -r '.GRAFTYARD_ARTIFACTS // empty')
  echo "before $(deployment graft-m4a-edge); edge from TREE $(git -C "$TREE" rev-parse --short HEAD)"
  [ -d "$WEB" ] || { echo "no web build at $WEB"; return 1; }
  rm -rf /tmp/bf71web.prev; [ -d /tmp/bf71web ] && mv /tmp/bf71web /tmp/bf71web.prev; cp -r "$WEB" /tmp/bf71web
  (cd "$TREE" && export PATH=$HOME/.cargo/bin:$PATH && unset CARGO_TARGET_DIR && CARGO_INCREMENTAL=0 \
    node tests/m1/integ/deploy-edge.mjs "$W/sites.json" graft-m4a-edge --test-faults --anchor "$W/install.toml" --ops graft-m4a-ops \
      --web /tmp/bf71web --var "FORMATS_ENABLED=$fmt" --var "RUN_SERVICE_PUBLIC=$rsp" --var "GRAFTYARD_CACHE_LIMIT=$lim" \
      ${art:+--var GRAFTYARD_ARTIFACTS=$art} --var "HOST=$WD" >"$O/$STEP.deploy.raw" 2>&1); local rc=$?; echo "deploy exit $rc"
  grep -E "Current Version|rror" "$O/$STEP.deploy.raw" | tail -4
  live_settings graft-m4a-edge | jq -c '[.result.bindings[] | select(.type == "plain_text") | {(.name): .text}] | add' | jq -S . | scrub >"$O/$STEP.edge-after.json"
  echo "binding diff (plain text):"; diff "$O/$STEP.edge-before.json" "$O/$STEP.edge-after.json" | grep '^[<>]' | grep -v GRAFTYARD_SITES | cut -c1-120
  echo "after $(deployment graft-m4a-edge), FORMATS_ENABLED $(jq -r .FORMATS_ENABLED "$O/$STEP.edge-after.json" | tr ',' '\n' | wc -l)"
  (cd "$TREE" && python3 tests/fanout/edgever.py "$O/$STEP.deploy.raw" graft-m4a-edge); local ev=$?; echo "edgever exit $ev"
  [ "$rc" = 0 ] && [ "$ev" = 0 ] && [ "$(jq -r .FORMATS_ENABLED "$O/$STEP.edge-after.json")" = "$fmt" ]
}
site_day() {  # through fork-row.sh's site day; the live shard image, read from site a's deployed version
  local img; img=$(api "$B/workers/scripts/graft-m4a-site-a/versions/$(live_version graft-m4a-site-a)" | jq -r '.result.resources.script_runtime.containers[0].images.git')
  [[ $img == registry.cloudflare.com/*@sha256:* ]] || { echo "no live shard image: $img"; return 1; }
  echo "shard image (live, kept): ${img##*@}"
  INSIGHTS=1 IMGV=$img bash tests/am3/hosted/fork-row.sh "$FT-$STEP" site | tail -25
  local n; n=$(ls -t "$REPO/tests/am3/raw/fork-$FT-$STEP/" | head -1)
  grep -q "deploy exit 0" "$REPO/tests/am3/raw/fork-$FT-$STEP/$n"
}

if [ -n "${DRILL:-}" ] && [ "$STEP" != chain ] && [ "$STEP" != down ]; then
  echo "drill $STEP" | tee -a "$O/drill.log"
  case $STEP in site | site2) touch "$O/site.started" ;; edge) touch "$O/edge.started" ;; esac
  [ "$STEP" = "${DRILL_HANG:-}" ] && sleep 100000
  [ "$STEP" = "${DRILL_FAIL:-}" ] && exit 1
  exit 0
fi

case $STEP in
state)
  { for n in graft-m4a-site-a graft-m4a-site-b graft-m4a-site-c graft-m4a-edge graft-m4a-ops; do echo "$(deployment $n)"; done
    echo "edge FORMATS_ENABLED: $(live_settings graft-m4a-edge 2>/dev/null | jq -r '.result.bindings[] | select(.name == "FORMATS_ENABLED") | .text' | tr ',' '\n' | wc -l)"
    echo "site a flags: $(flags | cut -d= -f1 | tr '\n' ' ')"
    for n in graft-m4a-site-a graft-m4a-site-b graft-m4a-site-c; do api "$B/workers/scripts/$n/schedules" | jq -c --arg n $n '{($n): [.result.schedules[]?.cron]}'; done
    spend
  } 2>&1 | log ;;
site)
  { [ -s "$O/cost.from" ] || date -u +%s >"$O/cost.from"
    spend || exit 3
    [ -s "$O/site-flags.before" ] || flags >"$O/site-flags.before"
    touch "$O/site.started"
    echo "site day from TREE $(git -C "$TREE" rev-parse --short HEAD), adding GRAFTYARD_PUSH_TRIGGER=1 and GRAFTYARD_ENVIRONMENTS=1"
    PUSH=1 SITE_ADD="--var GRAFTYARD_ENVIRONMENTS=1" site_day || exit 1
    echo "site a flags now: $(flags | grep -E 'PUSH_TRIGGER|ENVIRONMENTS' | tr '\n' ' ')"
  } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
site2)
  { [ "$P" = 2 ] || { echo "site2 is piece 2's"; exit 2; }
    spend || exit 3
    grep -q "^GRAFTYARD_ENVIRONMENTS=1$" <(flags) || { echo "not run: site's GRAFTYARD_ENVIRONMENTS is not live"; exit 3; }
    echo "site day from TREE $(git -C "$TREE" rev-parse --short HEAD), adding GRAFTYARD_DEPLOYMENTS=1 after the edge day enabled 32.63"
    PUSH=1 SITE_ADD="--var GRAFTYARD_DEPLOYMENTS=1" site_day || exit 1
    echo "site a flags now: $(flags | grep -E 'PUSH_TRIGGER|ENVIRONMENTS|DEPLOYMENTS' | tr '\n' ' ')"
  } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
edge)
  { spend || exit 3
    live=$(live_settings graft-m4a-edge 2>/dev/null | jq -r '.result.bindings[] | select(.name == "FORMATS_ENABLED") | .text')
    [ -s "$O/formats.before" ] || echo "$live" >"$O/formats.before"
    python3 tests/m4/wp3/readers.py check m4a "$ADD" || { echo "not run: a site does not read a format the row adds (F167)"; exit 3; }
    fmt=$live; for f in ${ADD//,/ }; do case ",$fmt," in *",$f,"*) ;; *) fmt="$fmt,$f" ;; esac; done
    touch "$O/edge.started"
    edge_day "$fmt"
  } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
drive)
  { spend || exit 3
    # No proxy: the runner and git go straight to the edge, as BF-70's and BF-74's runners did.
    unset HTTP_PROXY HTTPS_PROXY http_proxy https_proxy
    mkdir -p "$W/$OUTD/replies"
    REPLIES=$W/$OUTD/replies node tests/envbed/drive.mjs "https://$WD" "$W/bed.token" "$W/$OUTD"; rc=$?; echo "drive exit $rc"
    grep -E "Running job|completed with result" "$W/$OUTD/runner.out" 2>/dev/null
    if [ "$P" = 2 ]; then  # every kept reply against GHES 3.22's description; a failure fails the step
      DOTCOM_OPENAPI=${DOTCOM_OPENAPI:-/tmp/ghes/api.github.com.json} uv run -q --with graphql-core --with jsonschema \
        python3 crates/api/gh/validate.py "${GHES:-/tmp/ghes}/ghes-3.22.json" "${GHES:-/tmp/ghes}/schema.docs-enterprise.graphql" \
        "$W/$OUTD/replies" | tail -8; v=${PIPESTATUS[0]}; echo "validate exit $v"; [ "$rc" = 0 ] && rc=$v
    fi
    exit $rc
  } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
edge-back)
  { [ -s "$O/formats.before" ] || { echo "no formats.before"; exit 3; }
    edge_day "$(cat "$O/formats.before")"; rc=$?
    first=$(ls "$O"/edge.edge-before.json 2>/dev/null)
    [ -n "$first" ] && { diff -q <(jq -S 'del(.GRAFTYARD_SITES)' "$first") <(jq -S 'del(.GRAFTYARD_SITES)' "$O/$STEP.edge-after.json") >/dev/null \
      && echo "every plain binding equals the row's before" || { echo "plain bindings DIFFER from the row's before"; rc=1; }; }
    exit $rc
  } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
site-back)
  { [ -s "$O/site-flags.before" ] || { echo "no site-flags.before"; exit 3; }
    echo "site day from TREE $(git -C "$TREE" rev-parse --short HEAD), without GRAFTYARD_PUSH_TRIGGER and $DROP"
    SITE_DROP=$DROP site_day; rc=$?
    diff <(cat "$O/site-flags.before") <(flags) && echo "site a's flags equal the row's before" || { echo "site a's flags DIFFER from the row's before"; rc=1; }
    exit $rc
  } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
teardown)
  { pgrep -f "Runner.Listener" >/dev/null && { echo "a runner still runs; stopping it"; pkill -KILL -x Runner.Listener; pkill -KILL -x Runner.Worker; }
    python3 tests/fanout/teardown.py --sweep --shardkill 2>&1 | tail -6; echo "sweep exit ${PIPESTATUS[0]}"; } 2>&1 | log
  grep -q "sweep exit 0" "$L" || { echo "FAIL: containers left running" >&2; exit 2; } ;;
cost) { s=$(cost); echo "row since $(date -u -d @"$(cat "$O/cost.from" 2>/dev/null || date +%s)" +%FT%TZ): graft-m4a \$$s (stop \$$STOP)"; } 2>&1 | log ;;
down)
  # Each part runs whatever the one before answered; the exit is the first failure.
  rc=0
  if [ -f "$O/edge.started" ] && ! grep -qx "edge-back 0" "$O/results" 2>/dev/null; then
    bash "$0" edge-back >"$O/down-edge-back.out" 2>&1; r=$?; echo "edge-back $r" >>"$O/results"; mark "down: edge-back exit $r"; [ $rc = 0 ] && rc=$r
  fi
  if [ -f "$O/site.started" ] && ! grep -qx "site-back 0" "$O/results" 2>/dev/null; then
    bash "$0" site-back >"$O/down-site-back.out" 2>&1; r=$?; echo "site-back $r" >>"$O/results"; mark "down: site-back exit $r"; [ $rc = 0 ] && rc=$r
  fi
  bash "$0" teardown >"$O/down-teardown.out" 2>&1; r=$?; echo "teardown $r" >>"$O/results"; mark "down: teardown exit $r"; [ $rc = 0 ] && rc=$r
  bash "$0" cost >/dev/null 2>&1
  exit $rc ;;
chain)
  if [ -f "$O/chain.started" ] && [ ! -f "$O/chain.ended" ]; then
    mark "chain: an earlier chain never ended; down only"; bash "$0" down; rc=$?; touch "$O/chain.ended"; exit $rc
  fi
  [ -f "$O/chain.ended" ] && { mark "chain: already ended"; exit 0; }
  touch "$O/chain.started"; [ -s "$O/cost.from" ] || date -u +%s >"$O/cost.from"
  killtree() { local c; for c in $(pgrep -P "$1"); do killtree "$c"; done; kill -KILL "$1" 2>/dev/null; }
  trap 'exit 143' TERM HUP INT
  trap 'rc=$?; if [ $rc != 0 ]; then mark "chain: exit $rc, tearing down"; bash "$0" down; mark "chain: down exit $?"; fi; touch "$O/chain.ended"' EXIT
  for s in $STEPS; do
    case $s in site | site2 | site-back) max=1500 ;; edge | edge-back) max=2400 ;; drive) max=1800 ;; *) max=600 ;; esac
    max=${DRILL_MAX:-$max}
    if [ "$s" != teardown ] && [ "$s" != cost ]; then
      sp=$(cost); echo "$(date -u +%FT%TZ) before $s: \$$sp" >>"$O/spend.log"
      [ "$sp" = unknown ] && { mark "chain: spend unreadable before $s"; exit 6; }
      over "$sp" && { mark "chain: \$$sp before $s, past the \$$STOP stop"; exit 3; }
    fi
    mark "chain: $s"; bash "$0" "$s" >"$O/$s.out" 2>&1 & pid=$!; t0=$(date +%s); t=$t0
    while kill -0 $pid 2>/dev/null; do
      sleep 10
      if [ $(( $(date +%s) - t )) -ge 120 ] && [ "$s" != teardown ] && [ "$s" != cost ]; then
        t=$(date +%s); sp=$(cost); echo "$(date -u +%FT%TZ) during $s: \$$sp" >>"$O/spend.log"
        if [ "$sp" = unknown ] || over "$sp"; then mark "chain: \$$sp during $s, killed"; killtree $pid; wait $pid; exit 3; fi
      fi
      [ $(( $(date +%s) - t0 )) -ge $max ] && { mark "chain: $s ran past $max s, killed"; killtree $pid; wait $pid; exit 7; }
    done
    wait $pid; rc=$?; echo "$s $rc" >>"$O/results"; mark "chain: $s exit $rc"
    [ $rc = 0 ] || exit $rc
  done
  mark "chain: done"; exit 0 ;;
*) sed -n '2,30p' "$0"; exit 2 ;;
esac
