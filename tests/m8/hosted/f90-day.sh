#!/bin/bash
# F90's hosted day on graft-m4a (the lead's GO of 2026-12-19, stop $1 on m4a): a site day and an edge day from TREE
# (main 2d5dac4 or later), the edge's live FORMATS_ENABLED plus 32.70 and every other live var and binding kept, then
# `tests/m8/hosted/f90.mjs` on an unmodified runner in the orb (RUNNER), then the tag's repositories deleted and every
# shard torn down. One step per call, or `chain`, which runs them in order and on any failure or a spend past STOP
# goes straight to clean, teardown and cost. Logs under tests/m8/raw/f90/<step>.log.
#
#   bash tests/m8/hosted/f90-day.sh chain|state|site|edge|run|clean|teardown|cost
#
# Needs ~/.env, ~/.graft-m4a (WP2's tarball), TREE with `workers/site` built test-faults (BUILD_LOG ending
# "build exit 0") and `web/dist/client`, RUNNER (actions-runner 2.338.2), and this checkout's
# `target/release/examples/jitconfig`. Reuses `tests/am3/hosted/fork-row.sh`'s site day: site a's live GRAFTYARD_*
# flags kept, INSIGHTS on, the live shard image; no Secrets Store, zone, Spectrum, Terraform or signing.
set -uo pipefail
STEP=${1:?step}
REPO=$(cd "$(dirname "$0")/../../.." && pwd); cd "$REPO"
set -a; . "$HOME/.env"; set +a
source tests/am1/lf13/env-m4a.sh
export TREE=${TREE:?TREE, the worktree at main} BUILD_LOG=${BUILD_LOG:?} WEB=${WEB:-$TREE/web/dist/client}
RUNNER=${RUNNER:?RUNNER, an extracted actions-runner 2.338.2}
TAG=${TAG:-$(date -u +%m%d%H%M)}
STOP=${STOP:-1}
O=$REPO/tests/m8/raw/f90; mkdir -p "$O"
D=$HOME/f90run; mkdir -p "$D"; chmod 700 "$D"
W=$HOME/.graft-m4a
WD=graft-m4a-edge.$CF_WORKERS_SUBDOMAIN.workers.dev
B="https://api.cloudflare.com/client/v4/accounts/$CLOUDFLARE_ACCOUNT_ID"
api() { curl -s -m 60 -H "Authorization: Bearer $CLOUDFLARE_API_TOKEN" "$1" "${@:2}"; }
source "$REPO/tests/fanout/live.sh"
scrub() { sed -e "s/$CLOUDFLARE_ACCOUNT_ID/<install-account>/g" -e "s/$CF_WORKERS_SUBDOMAIN/<sub>/g" \
  -e "s/${CF_SECRETS_STORE_ID:-<none>}/<store>/g" -e "s#$HOME/#~/#g" -e "s#$REPO/#<checkout>/#g"; }
L=$O/$STEP.log
log() { { date -u +%FT%TZ; git -C "$TREE" rev-parse --short HEAD; cat; date -u +%FT%TZ; } | scrub >"$L"; cat "$L"; }
mark() { echo "$(date -u +%FT%TZ) $*" | tee -a "$O/marks.log"; }
deployment() { api "$B/workers/scripts/$1/deployments" | jq -c --arg n "$1" '.result.deployments[0] | {script: $n, created_on, versions: [.versions[]? | "\(.version_id[0:8]) \(.percentage)"]}'; }
flags() { live_settings graft-m4a-site-a 2>/dev/null | jq -r '[.result.bindings[] | select(.type == "plain_text" and (.name | test("^GRAFTYARD_"))) | "\(.name)=\(.text)"] | sort | .[]'; }
plain() { live_settings graft-m4a-edge | jq -c '[.result.bindings[] | select(.type == "plain_text") | {(.name): .text}] | add' | jq -S .; }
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

case $STEP in
state)
  { for n in graft-m4a-site-a graft-m4a-site-b graft-m4a-site-c graft-m4a-edge graft-m4a-ops; do echo "$(deployment $n)"; done
    echo "edge FORMATS_ENABLED: $(plain | jq -r .FORMATS_ENABLED)"
    echo "site a flags: $(flags | cut -d= -f1 | tr '\n' ' ')"
    echo "account today: $(python3 tests/fanout/acctcost.py "$(date -u +%FT00:00:00Z)" "$(date -u +%FT%TZ)" | head -1 | jq -c '{usd}')"
    grep -q "build exit 0" "$BUILD_LOG" || { echo "no finished site build at $BUILD_LOG"; exit 3; }
    [ -s "$WEB/index.html" ] || [ -d "$WEB/assets" ] || { echo "no web build at $WEB"; exit 3; }
    [ -x "$RUNNER/run.sh" ] && [ -x target/release/examples/jitconfig ] || { echo "no runner or jitconfig"; exit 3; }
  } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
site)
  { [ -s "$O/cost.from" ] || date -u +%s >"$O/cost.from"
    [ -s "$O/site-flags.before" ] || flags >"$O/site-flags.before"
    img=$(api "$B/workers/scripts/graft-m4a-site-a/versions/$(live_version graft-m4a-site-a)" | jq -r '.result.resources.script_runtime.containers[0].images.git')
    [[ $img == registry.cloudflare.com/*@sha256:* ]] || { echo "no live shard image: $img"; exit 1; }
    echo "site day from $(git -C "$TREE" rev-parse --short HEAD), shard image (live, kept): ${img##*@}"
    INSIGHTS=1 IMGV=$img bash tests/am3/hosted/fork-row.sh f90-site site 2>&1 | tail -25
    n=$(ls -t "$REPO/tests/am3/raw/fork-f90-site/" | grep '^site.*\.log$' | head -1)
    grep -q "deploy exit 0" "$REPO/tests/am3/raw/fork-f90-site/$n" || { echo "site day did not deploy"; exit 1; }
    diff <(cat "$O/site-flags.before") <(flags) && echo "site a's flags equal the row's before" || { echo "site a's flags DIFFER"; exit 1; }
  } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
edge)
  { LIVE_SETTINGS_OK=1 live_guard graft-m4a-edge
    before=$(plain); echo "$before" >"$O/edge-before.json"
    fmt=$(echo "$before" | jq -r .FORMATS_ENABLED); rsp=$(echo "$before" | jq -r .RUN_SERVICE_PUBLIC)
    lim=$(echo "$before" | jq -r .GRAFTYARD_CACHE_LIMIT); art=$(echo "$before" | jq -r '.GRAFTYARD_ARTIFACTS // empty')
    python3 tests/m4/wp3/readers.py check m4a 32.70 || { echo "not run: a site does not read 32.70 (F167)"; exit 3; }
    case ",$fmt," in *,32.70,*) ;; *) fmt="$fmt,32.70" ;; esac
    echo "before $(deployment graft-m4a-edge); edge from $(git -C "$TREE" rev-parse --short HEAD)"
    rm -rf /tmp/bf71web; cp -r "$WEB" /tmp/bf71web
    (cd "$TREE" && export PATH=$HOME/.cargo/bin:$PATH CARGO_INCREMENTAL=0 &&
      node tests/m1/integ/deploy-edge.mjs "$W/sites.json" graft-m4a-edge --test-faults --anchor "$W/install.toml" --ops graft-m4a-ops \
        --web /tmp/bf71web --var "FORMATS_ENABLED=$fmt" --var "RUN_SERVICE_PUBLIC=$rsp" --var "GRAFTYARD_CACHE_LIMIT=$lim" \
        ${art:+--var GRAFTYARD_ARTIFACTS=$art} --var "HOST=$WD" >"$D/edge.deploy.raw" 2>&1); rc=$?; echo "deploy exit $rc"
    grep -E "Current Version|rror" "$D/edge.deploy.raw" | tail -4
    plain >"$O/edge-after.json"
    echo "binding diff (plain text, GRAFTYARD_SITES aside; only FORMATS_ENABLED may gain 32.70):"
    diff <(jq -S 'del(.GRAFTYARD_SITES)' "$O/edge-before.json") <(jq -S 'del(.GRAFTYARD_SITES)' "$O/edge-after.json") | grep '^[<>]' | cut -c1-160
    same=$(diff -q <(jq -S 'del(.GRAFTYARD_SITES, .FORMATS_ENABLED)' "$O/edge-before.json") <(jq -S 'del(.GRAFTYARD_SITES, .FORMATS_ENABLED)' "$O/edge-after.json") >/dev/null && echo yes || echo NO)
    added=$(comm -13 <(jq -r .FORMATS_ENABLED "$O/edge-before.json" | tr , '\n' | sort) <(jq -r .FORMATS_ENABLED "$O/edge-after.json" | tr , '\n' | sort) | tr '\n' ' ')
    echo "every other plain var equal: $same; formats added: $added; after $(deployment graft-m4a-edge)"
    (cd "$TREE" && python3 tests/fanout/edgever.py "$D/edge.deploy.raw" graft-m4a-edge); ev=$?; echo "edgever exit $ev"
    [ "$rc" = 0 ] && [ "$ev" = 0 ] && [ "$same" = yes ] && [ "$added" = "32.70 " ]
  } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
run)
  { echo "$TAG" >"$O/tag"
    node tests/m8/hosted/f90.mjs "$RUNNER" "$D/run" "$TAG"; rc=$?
    for f in private.pages.log public.pages.log public-access.jsonl; do [ -s "$D/run/$f" ] && cp "$D/run/$f" "$O/"; done
    exit $rc
  } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
clean)
  { t=$(cat "$O/tag" 2>/dev/null); [ -n "$t" ] || { echo "no tag: nothing created"; exit 0; }
    STEPS=clean node tests/m8/hosted/f90.mjs "$RUNNER" "$D/run" "$t"
  } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
teardown)
  { python3 tests/fanout/teardown.py --sweep --shardkill 2>&1 | tail -6; echo "sweep exit ${PIPESTATUS[0]}"; } 2>&1 | log
  grep -q "sweep exit 0" "$L" || { echo "FAIL: containers left running" >&2; exit 2; } ;;
cost) { echo "graft-m4a since $(date -u -d @"$(cat "$O/cost.from")" +%FT%TZ): \$$(cost) (stop \$$STOP)"; } 2>&1 | log ;;
chain)
  [ -f "$O/chain.started" ] && { mark "chain: already started once; run the steps by hand"; exit 1; }
  touch "$O/chain.started"; date -u +%s >"$O/cost.from"
  down() { mark "chain: $1"; bash "$0" clean >/dev/null 2>&1; mark "clean exit $?"; bash "$0" teardown >/dev/null 2>&1; mark "teardown exit $?"; bash "$0" cost >/dev/null 2>&1; mark "$(tail -2 "$O/cost.log" | head -1)"; }
  for s in state site edge run; do
    sp=$(cost); echo "$(date -u +%FT%TZ) before $s: \$$sp (stop \$$STOP)" >>"$O/spend.log"
    [ "$sp" = unknown ] && { down "spend unreadable before $s"; exit 6; }
    over "$sp" "$STOP" && { down "\$$sp before $s, past the stop"; exit 3; }
    mark "chain: $s"
    bash "$0" "$s" >/dev/null 2>&1; rc=$?
    mark "chain: $s exit $rc"
    [ $rc = 0 ] || { down "$s failed"; exit 1; }
  done
  down "done"; exit 0 ;;
*) echo "step: chain state site edge run clean teardown cost"; exit 2 ;;
esac
