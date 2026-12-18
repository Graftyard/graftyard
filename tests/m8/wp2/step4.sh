#!/bin/bash
# M8-WP2 step 4 on graft-m2b (tests/m8/results/m8-wp2-hosted-plan.md, "Step 4"; the lead's GO of 2026-12-18, stop
# $1.50): the fork format day for F324 and F332. A site day from this tree with the image the sites already run, an
# edge day that adds the fork formats and Authz 0x12.25 and repository 32.62, the fork row (tests/m8/wp2/forkrow.mjs,
# under tests/fanout/costrow.sh), then the edge rolled back and every shard swept. The sites stay on this tree: entries
# written under 32.62 stay, and only a build with its reader reads them. One step per call, each logged to
# tests/m8/raw/step4/<step>.log, scrubbed. Modeled on tests/m7/wp12/f229row.sh.
#
#   bash tests/m8/wp2/step4.sh state|site|edge|revert|sweep|spend
#
#   state    versions and plain-text vars of the edge and the three sites, running shard containers, the day total;
#            saves the edge's version and bindings for the revert (~/.graft-step4/), once
#   site     this tree's test-faults site build (build it first) with every live var and the live image; records the
#            build for readers.py
#   edge     this tree's test-faults edge with every live var, PAGES and TRAFFIC kept, FORMATS_ENABLED plus the fork
#            formats (18.16, 16.4, 33.1, 32.34) and the pending fork (18.25, 32.62); readers.py check first
#   revert   `wrangler rollback` of the edge to the version `state` saved; its bindings against the start
#   sweep    every git shard container torn down (tests/fanout/teardown.py --sweep), then the spend
# Needs CLOUDFLARE_*, CF_WORKERS_SUBDOMAIN, ~/.graft-m2b/{sites.json,install.toml,bed.token} and tests/m0's wrangler.
set -uo pipefail
STEP=${1:?step}
REPO=$(cd "$(dirname "$0")/../../.." && pwd); cd "$REPO"
O=$REPO/tests/m8/raw/step4; mkdir -p "$O"
W=${STATE:-$HOME/.graft-step4}; mkdir -p "$W"; chmod 700 "$W"
M=$HOME/.graft-m2b
EDGE=graft-m2b-edge; EH=$EDGE.$CF_WORKERS_SUBDOMAIN.workers.dev
SITES="graft-m2b-site-a graft-m2b-site-b graft-m2b-site-c"
# forks: Authz 18.16, Names 16.4, the network chain 33.1, the fork's first touch 32.34; the pending fork (F324, F332):
# Authz 0x12.25 and the first touch over an early `Settings`, 32.62
NEW=18.16,16.4,33.1,32.34,18.25,32.62
STOP=${STOP:-1.5}; WALL=${WALL:-10800}
B="https://api.cloudflare.com/client/v4/accounts/$CLOUDFLARE_ACCOUNT_ID"
api() { curl -s -m 120 -H "Authorization: Bearer $CLOUDFLARE_API_TOKEN" "$B$1" "${@:2}"; }
source "$REPO/tests/fanout/live.sh"
CK=$(live_settings $EDGE 2>/dev/null | jq -r '.result.bindings[] | select(.name == "GRAFTYARD_CUSTOMER_KEY") | .text' | cut -c1-8)
scrub() { sed -E -e "s/$CLOUDFLARE_ACCOUNT_ID/<install-account>/g" -e "s/$CF_WORKERS_SUBDOMAIN/<sub>/g" -e "s#$HOME/#~/#g" \
  -e "s#$REPO/#<checkout>/#g" -e "s/${CK:-x^}[0-9a-f]*(\.\.\.)?/<customer-key>/g"; }
N=$(ls "$O" | grep -c "^$STEP" || true)
L="$O/$STEP$( [ "$N" -gt 0 ] && echo "-$((N + 1))" ).log"
log() { { date -u +%FT%TZ; git rev-parse --short HEAD; cat; } | scrub >"$L"; cat "$L"; }
deployment() { api "/workers/scripts/$1/deployments" | jq -c --arg n "$1" '.result.deployments[0] | {script: $n, created_on, versions: [.versions[]? | "\(.version_id) \(.percentage)"]}'; }
plain() { live_settings "$1" | jq -c '[.result.bindings[] | select(.type == "plain_text") | {(.name): .text}] | add'; }
bindings() { live_settings "$1" | jq -S -c '[.result.bindings[] | {name, type} + (if .type == "plain_text" then {text} else {} end)] | sort_by(.name)'; }
cost() { PREFIX=graft-m2b python3 tests/fanout/acctcost.py "$(date -u +%Y-%m-%dT00:00:00Z)" | head -1 | jq -r '.prefix_usd // 0'; }
spend() {
  local day; day=$(cost)
  if [ -s "$W/cost.start" ]; then
    local s; s=$(cat "$W/cost.start"); local row; row=$(python3 -c "print(round($day - $s, 3))")
    local el=$(( $(date +%s) - $(cat "$W/t.start") ))
    echo "graft-m2b today \$$day; the row \$$row since \$$s (stop \$$STOP); ${el} s of ${WALL} s"
    python3 -c "import sys; sys.exit(0 if $row < $STOP else 1)" || echo "STOP: past \$$STOP"
    [ "$el" -lt "$WALL" ] || echo "STOP: past ${WALL} s"
  else echo "graft-m2b today \$$day"; fi
}
stopped() { spend | tee /dev/stderr | grep -q "^STOP" && { echo "not run: past a stop"; return 0; }; return 1; }
running() { for a in $(api "/containers/applications" | jq -r '.result[] | select(.name | test("^graft-m2b-")) | .id'); do
  api "/containers/applications/$a/instances?per_page=1000" | jq -r '.result.instances[]? // .instances[]? | select(.status.state == "running") | .name'; done | wc -l; }
# The image the sites run since vault13's site-off day (2026-12-12, tests/m7/raw/vault13/siteoff.log), so this day
# changes no container. The containers API leaves `configuration` empty for these applications, so it is read from there.
IMG() { sed "s/<install-account>/$CLOUDFLARE_ACCOUNT_ID/" "$REPO/tests/m7/raw/vault13/image.txt"; }

# A site day from this tree's build (--skip-build): every live plain-text var of site a but the ones deploy.mjs
# writes, minus $DROP, plus the --var arguments given; the live image.
siteday() {
  live_guard $SITES
  ! stopped || exit 3
  [ -s workers/site/build/index.js ] || { echo "no site build: run worker-build --release --features test-faults in workers/site"; exit 1; }
  local img; img=$(IMG); [ -n "$img" ] || { echo "no image in tests/m7/raw/vault13/image.txt"; exit 1; }
  for s in $SITES; do echo "before $(deployment $s) $(plain $s | jq -c 'del(.GRAFTYARD_INSTALL, .GRAFTYARD_SITES, .GRAFTYARD_CUSTOMER_KEY)')"; done
  local keep=()
  while IFS= read -r kv; do keep+=(--var "$kv"); done < <(plain graft-m2b-site-a | jq -r --arg d "${DROP:-^$}" \
    'to_entries[] | select(.key | test("^(SITE_ID|GRAFTYARD_INSTALL|GRAFTYARD_SITES|GRAFTYARD_CUSTOMER_KEY)$") | not)
     | select(.key | test($d) | not) | "\(.key)=\(.value)"')
  keep+=("$@")
  echo "vars: ${keep[*]}"
  echo "image: $(echo "$img" | sed 's/\(sha256:.\{12\}\).*/\1.../; s#registry.cloudflare.com/[^/]*/#registry/#')"
  (BED_TOKEN_FILE=$M/bed.token node workers/site/deploy.mjs "$M/sites.json" --test-faults --anchor "$M/install.toml" \
    --image "$img" --skip-build "${keep[@]}" >"$W/site.deploy.raw" 2>&1); local rc=$?; echo "deploy exit $rc"
  grep -E "Current Version|rror" "$W/site.deploy.raw" | sed 's/\x1b\[[0-9;]*m//g' | tail -8
  for s in $SITES; do echo "after $(deployment $s) $(plain $s | jq -c 'del(.GRAFTYARD_INSTALL, .GRAFTYARD_SITES, .GRAFTYARD_CUSTOMER_KEY)')"; done
  [ "$rc" = 0 ] && python3 tests/m4/wp3/readers.py record m2b "$(git rev-parse HEAD)" $SITES
  sleep 10; echo "GET /api/v3/meta on m2b: $(curl -s -o /dev/null -w '%{http_code}' -H 'user-agent: graftyard-step4/1' "https://$EH/api/v3/meta")"
  spend
}

case $STEP in
spend) { spend; } 2>&1 | log ;;
state)
  { echo "$(deployment $EDGE)"
    echo "  vars $(plain $EDGE | jq -c 'del(.GRAFTYARD_SITES, .GRAFTYARD_CUSTOMER_KEY, .LOGINS) | with_entries(.value |= .[0:60])')"
    for s in $SITES; do echo "$(deployment $s)"; echo "  vars $(plain $s | jq -c 'del(.GRAFTYARD_SITES, .GRAFTYARD_INSTALL, .GRAFTYARD_CUSTOMER_KEY)')"; done
    echo "shard containers running: $(running)"
    [ -s "$W/t.start" ] || date +%s >"$W/t.start"
    [ -s "$W/cost.start" ] || cost >"$W/cost.start"
    [ -s "$W/edge.version" ] || live_version $EDGE >"$W/edge.version"
    [ -s "$W/edge.bindings.json" ] || bindings $EDGE >"$W/edge.bindings.json"
    for s in $SITES; do [ -s "$W/$s.version" ] || live_version $s >"$W/$s.version"; done
    echo "revert to $EDGE $(cat "$W/edge.version"), $(jq length "$W/edge.bindings.json") bindings saved"
    spend
  } 2>&1 | log ;;
site) { siteday; } 2>&1 | log ;;
edge)
  { LIVE_SETTINGS_OK=1 live_guard $EDGE
    stopped && exit 3
    python3 tests/m4/wp3/readers.py check m2b "$NEW" || { echo "not deployed: a site lacks a reader"; exit 1; }
    before=$(plain $EDGE)
    echo "$before" | jq -S 'del(.GRAFTYARD_SITES)' >"$W/edge.before.json"
    fmt=$(echo "$before" | jq -r .FORMATS_ENABLED); new=$fmt
    for f in ${NEW//,/ }; do echo ",$new," | grep -q ",$f," || new=$new,$f; done
    echo "FORMATS_ENABLED adds: ${new#"$fmt"}"
    keep=()
    while IFS= read -r kv; do keep+=(--var "$kv"); done < <(echo "$before" | jq -r --arg f "$new" '. + {FORMATS_ENABLED: $f}
      | to_entries[] | select(.key | test("^(GRAFTYARD_SITES|GRAFTYARD_INSTALL|GRAFTYARD_CUSTOMER_KEY|GRAFTYARD_GENESIS.*|OPS_SCRIPT|PLAN|SSH_OPTION|SSH_HOST_KEYS|EDGE_CAP_BYTES|PART_BYTES|HOST)$") | not)
      | "\(.key)=\(.value)"')
    echo "kept as live: $(printf '%s ' "${keep[@]}" | grep -o -- '--var [A-Z_0-9]*' | cut -c7- | tr '\n' ' ')"
    # SLO_STREAM is left out, as F280's edge day did: its stream is gone (gcon2's teardown), and wrangler refuses a
    # binding to a missing stream. The revert's rollback brings the binding back as it was.
    echo "before $(deployment $EDGE)"
    (unset CARGO_TARGET_DIR; CARGO_INCREMENTAL=0 node tests/m1/integ/deploy-edge.mjs "$M/sites.json" $EDGE --test-faults \
      --anchor "$M/install.toml" --ops graft-m2b-ops --pages graft_m2b_pages --traffic graft_m2b_traffic \
      "${keep[@]}" >"$W/edge.deploy.raw" 2>&1)
    echo "deploy exit $?"
    grep -E "Current Version|rror" "$W/edge.deploy.raw" | sed 's/\x1b\[[0-9;]*m//g' | tail -4
    plain $EDGE | jq -S 'del(.GRAFTYARD_SITES)' >"$W/edge.after.json"
    echo "plain-text diff (only FORMATS_ENABLED may change):"; diff "$W/edge.before.json" "$W/edge.after.json" | grep '^[<>]' | cut -c1-300
    echo "binding names added or dropped: $(jq -nc --argjson a "$(cat "$W/edge.bindings.json")" --argjson b "$(bindings $EDGE)" \
      '{added: ([$b[].name] - [$a[].name]), dropped: ([$a[].name] - [$b[].name])}')"
    echo "after $(deployment $EDGE)"
    sleep 10; echo "GET /api/v3/meta on m2b: $(curl -s -o /dev/null -w '%{http_code}' -H 'user-agent: graftyard-step4/1' "https://$EH/api/v3/meta")"
    spend
  } 2>&1 | log ;;
revert)
  { v=$(cat "$W/edge.version"); echo "rollback $EDGE to $v"
    (cd tests/m0 && npx wrangler rollback "$v" --name $EDGE --message "M8-WP2 step 4 revert" -y >"$W/edge.rollback.raw" 2>&1)
    echo "rollback exit $?"
    echo "after $(deployment $EDGE)"
    echo "bindings same as before the row: $( [ "$(bindings $EDGE)" = "$(cat "$W/edge.bindings.json")" ] && echo yes || echo NO)"
    spend
  } 2>&1 | log ;;
sweep)
  # `teardown.py --sweep` tears down each listed shard by its object name (`/_bed/kill_net`), so a shard a fork's early
  # read started as `git#S#net:<fork>` goes too (F332, run 4b's net:65554), and it exits 2 if one is still running.
  { GRAFT_EDGE=https://$EH INSTALL=graft-m2b BED_TOKEN_FILE=$M/bed.token python3 tests/fanout/teardown.py --sweep
    rc=$?; echo "sweep exit $rc"
    left=$(running); echo "shard containers running: $left"
    spend
    [ "$rc" = 0 ] && [ "$left" = 0 ] || { echo "SWEEP FAILED: $left shard containers still running"; exit 2; }
  } 2>&1 | log ;;
*) echo "step: state site edge revert sweep spend"; exit 2 ;;
esac
