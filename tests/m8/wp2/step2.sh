#!/usr/bin/env bash
# M8-WP2 step 2 on graft-m4a (tests/m8/results/m8-wp2-hosted-plan.md, "Step 2"; the lead's GO of 2026-12-18, stop $3 on
# the graft-m4a prefix): one site day and one edge day from this tree, both with test-faults and every live flag and
# format kept, then the rows of tests/m8/wp2/step2.mjs, then teardown. A copy of tests/m7/wp14/saml-m4a.sh's chain.
# One step per call, each logged to tests/m8/raw/step2/<step>.log (scrubbed), or `chain` to run them all in order.
#
#   bash tests/m8/wp2/step2.sh <step>
#
# Steps, in order:
#   state     every script's deployment, the edge's formats, site a's flags, the spend so far
#   site      site day from this tree through fork-row.sh's `site_day` (INSIGHTS=1, the live shard image, every live
#             flag kept, nothing added); site a's flags read back equal
#   f161      a repository create within 2 minutes of the site day (step2.mjs f161), the row's scratch repository
#   edge      edge day from this tree: the live FORMATS_ENABLED and every plain var unchanged, read back equal
#   f158 idle cold f327 g26 r28 r29 f178 f138 cold10 r29b f178b     step2.mjs's lines
#   validate  validate.py over f327's replies (GHES, default ~/s2/ghes: crates/api/gh/README.md's pinned files and venv)
#   logs      the edge's Workers Logs since `site`: F178's `cacheRead` and upload-pack `fivexx` lines, F128's
#             tieroff503.py counts, and every /campaign the members logged during r29
#   clean     step2.mjs clean: the row's repositories and fork deleted
#   teardown  every shard container stopped (teardown.py --sweep --shardkill); fails while one runs
#   traps     wasm traps in graft-m4a's edge and sites since `site`
#   cost      graft-m4a since `site`
#   chain     the steps above in order from a copy of this script, each into $O/<step>.out, stopping at the first
#             that fails; the cap ($O/cap, else $3) is read before each step and every CHECK_EVERY (120) s inside one;
#             END_BY (ISO) is the hard end. Any non-zero exit runs `down`. STEPS replaces the list (step 2b:
#             `state site f161 edge cold10 r29b f178b logs clean teardown traps cost`), and S2_TAG the out dir
#             (tests/m8/raw/<S2_TAG>, default step2) and the driver's (~/s2/<S2_TAG>-run).
#   down      clean, then teardown, each whatever the one before answered (no edge-back: the days add nothing)
#
# Needs ~/.env, ~/.graft-m4a (the lead's 2026-12-05 tarball), BUILD_LOG (this tree's `worker-build --release
# --features test-faults` site build log ending "build exit 0") and WEB (this tree's web/dist/client).
set -uo pipefail
STEP=${1:?step}
REPO=${S2_ROOT:-$(cd "$(dirname "$0")/../../.." && pwd)}; cd "$REPO"
set -a; . "$HOME/.env"; set +a
source tests/am1/lf13/env-m4a.sh
export TREE=$REPO BUILD_LOG=${BUILD_LOG:-/home/user/wp2tmp/s2-site-build.log} WEB=${WEB:-$REPO/web/dist/client} GHES=${GHES:-$HOME/s2/ghes}
O=$REPO/tests/m8/raw/${S2_TAG:-step2}; mkdir -p "$O"
D=$HOME/s2/${S2_TAG:+$S2_TAG-}run; mkdir -p "$D"; chmod 700 "$D"
W=$HOME/.graft-m4a
WD=graft-m4a-edge.$CF_WORKERS_SUBDOMAIN.workers.dev
B="https://api.cloudflare.com/client/v4/accounts/$CLOUDFLARE_ACCOUNT_ID"
api() { curl -s -m 60 -H "Authorization: Bearer $CLOUDFLARE_API_TOKEN" "$1" "${@:2}"; }
source "$REPO/tests/fanout/live.sh"
scrub() { sed -e "s/$CLOUDFLARE_ACCOUNT_ID/<install-account>/g" -e "s/$CF_WORKERS_SUBDOMAIN/<sub>/g" \
  -e "s/${CF_SECRETS_STORE_ID:-<none>}/<store>/g" -e "s#$HOME/#~/#g" -e "s#$REPO/#<checkout>/#g"; }
N=$(ls "$O" | grep -c "^$STEP\(-[0-9]*\)\?\.log$" || true)
L="$O/$STEP$( [ "$N" -gt 0 ] && echo "-$((N + 1))" ).log"
log() { { date -u +%FT%TZ; git rev-parse --short HEAD; cat; date -u +%FT%TZ; } | scrub >"$L"; cat "$L"; }
mark() { echo "$(date -u +%FT%TZ) $*" | tee -a "$O/marks.log"; }
deployment() { api "$B/workers/scripts/$1/deployments" | jq -c --arg n "$1" '.result.deployments[0] | {script: $n, created_on, versions: [.versions[]? | "\(.version_id[0:8]) \(.percentage)"]}'; }
flags() { live_settings graft-m4a-site-a 2>/dev/null | jq -r '[.result.bindings[] | select(.type == "plain_text" and (.name | test("^GRAFTYARD_"))) | "\(.name)=\(.text)"] | sort | .[]'; }
plain() { live_settings graft-m4a-edge | jq -c '[.result.bindings[] | select(.type == "plain_text") | {(.name): .text}] | add' | jq -S .; }
row_cap() { local c; c=$(tr -d '[:space:]$' 2>/dev/null <"$O/cap"); [[ $c =~ ^[0-9]+([.][0-9]+)?$ ]] && echo "$c" || echo 3; }
cost() {
  [ -s "$O/cost.from" ] || { echo 0; return; }
  local from o t; from=$(date -u -d @"$(cat "$O/cost.from")" +%FT%TZ)
  for t in 1 2 3 4 5; do
    o=$(PREFIX=graft-m4a timeout 100 python3 tests/fanout/acctcost.py "$from" 2>/dev/null | head -1)
    echo "$o" | jq -e .prefix_usd >/dev/null 2>&1 && { echo "$o" | jq -r .prefix_usd; return; }
    sleep 10
  done
  echo unknown
}
over() { [ "$1" = unknown ] || python3 -c 'import sys; sys.exit(0 if float(sys.argv[1]) >= float(sys.argv[2]) else 1)' "$1" "$2"; }
spend() { local s c; s=$(cost); c=$(row_cap); echo "$(date -u +%FT%TZ) graft-m4a since site \$$s (cap \$$c)" | tee -a "$O/spend.log"; ! over "$s" "$c"; }
from_iso() { date -u -d @"$(cat "$O/cost.from")" +%FT%TZ; }
drive() { node tests/m8/wp2/step2.mjs "$1" "$D"; }

case $STEP in
state)
  { for n in graft-m4a-site-a graft-m4a-site-b graft-m4a-site-c graft-m4a-edge graft-m4a-ops graft-m4a-tools-edge; do echo "$(deployment $n)"; done
    echo "edge FORMATS_ENABLED: $(plain | jq -r .FORMATS_ENABLED | tr ',' '\n' | wc -l) formats"
    echo "site a flags: $(flags | cut -d= -f1 | tr '\n' ' ')"
    grep -q "build exit 0" "$BUILD_LOG" || { echo "no finished site build at $BUILD_LOG"; exit 3; }
    [ -s "$WEB/index.html" ] || [ -d "$WEB" ] || { echo "no web build at $WEB"; exit 3; }
    [ -x "$GHES/.venv/bin/python" ] && [ -s "$GHES/ghes-3.22.json" ] || { echo "no GHES oracle at $GHES"; exit 3; }
    spend
  } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
site)
  { [ -s "$O/cost.from" ] || date -u +%s >"$O/cost.from"
    spend || exit 3
    [ -s "$O/site-flags.before" ] || flags >"$O/site-flags.before"
    img=$(api "$B/workers/scripts/graft-m4a-site-a/versions/$(live_version graft-m4a-site-a)" | jq -r '.result.resources.script_runtime.containers[0].images.git')
    [[ $img == registry.cloudflare.com/*@sha256:* ]] || { echo "no live shard image: $img"; exit 1; }
    echo "site day from $(git rev-parse --short HEAD), shard image (live, kept): ${img##*@}"
    INSIGHTS=1 IMGV=$img bash tests/am3/hosted/fork-row.sh "m8s2-site" site 2>&1 | tail -25
    n=$(ls -t "$REPO/tests/am3/raw/fork-m8s2-site/" | head -1)
    grep -q "deploy exit 0" "$REPO/tests/am3/raw/fork-m8s2-site/$n" || { echo "site day did not deploy"; exit 1; }
    date -u +%s >"$O/site.done"
    diff <(cat "$O/site-flags.before") <(flags) && echo "site a's flags equal the row's before" || { echo "site a's flags DIFFER"; exit 1; }
  } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
edge)
  { spend || exit 3
    LIVE_SETTINGS_OK=1 live_guard graft-m4a-edge
    before=$(plain); echo "$before" >"$O/edge-before.json"
    fmt=$(echo "$before" | jq -r .FORMATS_ENABLED); rsp=$(echo "$before" | jq -r .RUN_SERVICE_PUBLIC)
    lim=$(echo "$before" | jq -r .GRAFTYARD_CACHE_LIMIT); art=$(echo "$before" | jq -r '.GRAFTYARD_ARTIFACTS // empty')
    echo "before $(deployment graft-m4a-edge); edge from $(git rev-parse --short HEAD) (worktree changes: $(git status --short -- workers crates | wc -l))"
    rm -rf /tmp/bf71web; cp -r "$WEB" /tmp/bf71web
    (export PATH=$HOME/.cargo/bin:$PATH CARGO_INCREMENTAL=0 &&
      node tests/m1/integ/deploy-edge.mjs "$W/sites.json" graft-m4a-edge --test-faults --anchor "$W/install.toml" --ops graft-m4a-ops \
        --web /tmp/bf71web --var "FORMATS_ENABLED=$fmt" --var "RUN_SERVICE_PUBLIC=$rsp" --var "GRAFTYARD_CACHE_LIMIT=$lim" \
        ${art:+--var GRAFTYARD_ARTIFACTS=$art} --var "HOST=$WD" >"$D/edge.deploy.raw" 2>&1); rc=$?; echo "deploy exit $rc"
    grep -E "Current Version|rror" "$D/edge.deploy.raw" | tail -4
    plain >"$O/edge-after.json"
    echo "binding diff (plain text, GRAFTYARD_SITES aside):"; diff <(jq -S 'del(.GRAFTYARD_SITES)' "$O/edge-before.json") <(jq -S 'del(.GRAFTYARD_SITES)' "$O/edge-after.json") | grep '^[<>]' | cut -c1-120
    same=$(diff -q <(jq -S 'del(.GRAFTYARD_SITES)' "$O/edge-before.json") <(jq -S 'del(.GRAFTYARD_SITES)' "$O/edge-after.json") >/dev/null && echo yes || echo NO)
    echo "every plain var equal: $same; after $(deployment graft-m4a-edge)"
    python3 tests/fanout/edgever.py "$D/edge.deploy.raw" graft-m4a-edge; ev=$?; echo "edgever exit $ev"
    sleep 15
    echo "bed route: $(curl -s -m 30 -o /dev/null -w '%{http_code}' -X POST -H @- "$GRAFT_EDGE/_bed/fault?off=1" < <(printf 'x-bed-token: %s\n' "$(cat "$W/bed.token")"))"
    [ "$rc" = 0 ] && [ "$ev" = 0 ] && [ "$same" = yes ]
  } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
f161 | f158 | idle | cold | f327 | g26 | r28 | r29 | f178 | f138 | cold10 | r29b | f178b)
  { spend || exit 3
    # F138's create needs graftyard-agent and graftyard-workspace installed on m3org with agents on (kill.mjs install,
    # the kill row's install half; no agents-account script runs). `clean` uninstalls them.
    if [ "$STEP" = f138 ]; then
      touch "$O/f138.installed"
      node tests/am3/hosted/kill.mjs install "$W/kill/agents" "$W/kill/app-ids" || { echo "install failed"; exit 1; }
    fi
    case $STEP in r29 | r29b) date -u +%FT%TZ >"$O/r29.from" ;; esac
    drive "$STEP"; rc=$?
    case $STEP in r29 | r29b) date -u +%FT%TZ >"$O/r29.to" ;; esac
    cp "$D/$STEP.jsonl" "$O/$STEP.jsonl" 2>/dev/null
    exit $rc
  } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
validate)
  { n=$(ls "$D/replies" 2>/dev/null | wc -l); echo "replies: $n"; cp "$D"/replies/*.json "$O/" 2>/dev/null
    "$GHES/.venv/bin/python" crates/api/gh/validate.py "$GHES/ghes-3.22.json" "$GHES/schema.docs-enterprise.graphql" "$D/replies"
  } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
logs)
  { from=$(from_iso); to=$(date -u +%FT%TZ)
    echo "F128/F162 tierOff and elect sheds since $from: $(python3 tests/fanout/tieroff503.py "$from" "$to" graft-m4a-edge)"
    echo "F178 cacheRead lines:"; python3 /home/user/wp2tmp/s4/logs.py graft-m4a-edge "$from" "$to" cacheRead | tail -20
    echo "F178 upload-pack fivexx lines:"; python3 /home/user/wp2tmp/s4/logs.py graft-m4a-edge "$from" "$to" '"kind": "upload-pack"' | tail -20
    if [ -s "$O/r29.from" ]; then
      for s in a b c; do echo "R29 /campaign on site $s: $(python3 /home/user/wp2tmp/s4/logs.py graft-m4a-site-$s "$(cat "$O/r29.from")" "$(cat "$O/r29.to")" /campaign | wc -l)"; done
    fi
  } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
clean)
  { drive clean
    if [ -f "$O/f138.installed" ]; then node tests/am3/hosted/kill.mjs uninstall; echo "uninstall exit $?"; fi
  } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
teardown)
  { python3 tests/fanout/teardown.py --sweep --shardkill 2>&1 | tail -6; echo "sweep exit ${PIPESTATUS[0]}"; } 2>&1 | log
  grep -q "sweep exit 0" "$L" || { echo "FAIL: containers left running" >&2; exit 2; } ;;
traps) { python3 tests/m7/wp14/traps.py graft-m4a "$(from_iso)" "$(date -u +%FT%TZ)"; } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
cost) { s=$(cost); echo "row since $(from_iso 2>/dev/null): graft-m4a \$$s (cap \$$(row_cap))"; } 2>&1 | log ;;
down)
  rc=0
  bash "$0" clean >"$O/down-clean.out" 2>&1; r=$?; echo "clean $r" >>"$O/results"; mark "down: clean exit $r"
  bash "$0" teardown >"$O/down-teardown.out" 2>&1; r=$?; echo "teardown $r" >>"$O/results"; mark "down: teardown exit $r"; [ $rc = 0 ] && rc=$r
  bash "$0" cost >/dev/null 2>&1
  exit $rc ;;
chain)
  run=$O/run-$$.sh; cp "$0" "$run"; export S2_ROOT=$REPO
  if [ -f "$O/chain.started" ] && [ ! -f "$O/chain.ended" ]; then
    mark "chain: an earlier chain never ended; down only"; bash "$run" down; rc=$?; touch "$O/chain.ended"; exit $rc
  fi
  [ -f "$O/chain.ended" ] && { mark "chain: already ended"; exit 0; }
  touch "$O/chain.started"; [ -s "$O/cost.from" ] || date -u +%s >"$O/cost.from"
  killtree() { local c; for c in $(pgrep -P "$1"); do killtree "$c"; done; kill -KILL "$1" 2>/dev/null; }
  trap 'exit 143' TERM HUP INT
  trap 'rc=$?; if [ $rc != 0 ]; then mark "chain: exit $rc, tearing down"; bash "$run" down; mark "chain: down exit $?"; fi; touch "$O/chain.ended"' EXIT
  cap=$(row_cap); mark "chain: row cap \$$cap"
  # A row's FAIL is a result, not a reason to stop: only the days, the setup create and the teardown stop the chain.
  for s in ${STEPS:-state site f161 edge f158 idle cold f327 g26 r28 r29 f178 f138 validate logs clean teardown traps cost}; do
    case $s in site) max=1800 ;; edge) max=2400 ;; cold) max=1500 ;; cold10) max=4200 ;; r29b | f178b) max=900 ;; idle) max=900 ;; f158 | r29 | f178) max=900 ;; *) max=600 ;; esac
    if [ "$s" != teardown ] && [ "$s" != cost ] && [ "$s" != clean ]; then
      c=$(row_cap); [ "$c" = "$cap" ] || { mark "chain: row cap now \$$c (was \$$cap)"; cap=$c; }
      sp=$(cost); echo "$(date -u +%FT%TZ) before $s: \$$sp (cap \$$cap)" >>"$O/spend.log"
      [ "$sp" = unknown ] && { mark "chain: spend unreadable before $s"; exit 6; }
      over "$sp" "$cap" && { mark "chain: \$$sp before $s, past the \$$cap cap"; exit 3; }
      if [ -n "${END_BY:-}" ] && [ "$(date +%s)" -ge "$(date -u -d "$END_BY" +%s)" ]; then mark "chain: $END_BY passed before $s"; exit 9; fi
    fi
    mark "chain: $s"; bash "$run" "$s" >"$O/$s.out" 2>&1 & pid=$!; t0=$(date +%s); t=$t0
    while kill -0 $pid 2>/dev/null; do
      sleep 10
      if [ $(( $(date +%s) - t )) -ge "${CHECK_EVERY:-120}" ] && [ "$s" != teardown ] && [ "$s" != cost ] && [ "$s" != clean ]; then
        t=$(date +%s); c=$(row_cap); [ "$c" = "$cap" ] || { mark "chain: row cap now \$$c (was \$$cap)"; cap=$c; }
        sp=$(cost); echo "$(date -u +%FT%TZ) during $s: \$$sp (cap \$$cap)" >>"$O/spend.log"
        if [ "$sp" = unknown ] || over "$sp" "$cap"; then mark "chain: \$$sp during $s (cap \$$cap), killed"; killtree $pid; wait $pid; exit 3; fi
      fi
      [ $(( $(date +%s) - t0 )) -ge $max ] && { mark "chain: $s ran past $max s, killed"; killtree $pid; wait $pid; exit 7; }
      if [ -n "${END_BY:-}" ] && [ "$(date +%s)" -ge "$(date -u -d "$END_BY" +%s)" ] && [ "$s" != teardown ] && [ "$s" != cost ] && [ "$s" != clean ]; then
        mark "chain: $END_BY passed during $s, killed"; killtree $pid; wait $pid; exit 9
      fi
    done
    wait $pid; rc=$?; echo "$s $rc" >>"$O/results"; mark "chain: $s exit $rc"
    case $s in state | site | f161 | edge | teardown) [ $rc = 0 ] || exit $rc ;; esac
  done
  mark "chain: done"; exit 0 ;;
*) sed -n '2,29p' "$0"; exit 2 ;;
esac
