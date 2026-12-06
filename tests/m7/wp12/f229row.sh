#!/bin/bash
# F229's network GC hosted on graft-m2b (tests/m7/results/f229-network-gc-hosted-plan.md), on the lead's GO of
# 2026-12-05 with a $1 stop: a new image, a site day from this tree with network GC on, an edge day that adds the fork
# formats, the row (tests/m7/wp12/f229.mjs), then a site-off day from this tree with every GC variable dropped and the
# edge rolled back. The sites end on this tree, not on the build the row found: rolling them back past F229's 32.60
# would leave them unable to read the row's committed entries (the lead's ruling, BF-7's rule for the executor).
# One step per call, each logged to tests/m7/raw/f229/<step>.log, scrubbed.
#
#   bash tests/m7/wp12/f229row.sh state|image|site1|edge|site2|siteoff|revert|sweep|spend
#
#   state    versions and plain-text vars of the edge and the three sites, running shard containers, the day total;
#            saves the edge's version and bindings for the revert (~/.graft-f229/), once
#   image    containers/git built and pushed as graft-m1-site-gitshard-git:f229; its digest to tests/m7/raw/f229/image.txt
#   site1    this tree's test-faults site build (build it first) with every live var and the f229 image, no GC var;
#            records the build for readers.py
#   site2    the same build (--skip-build) adding GRAFTYARD_GC, GRAFTYARD_ROLLUP, GRAFTYARD_GC_EXPIRE,
#            GRAFTYARD_GC_EXPIRE_NETWORK =1 and GRAFTYARD_GC_CHAINS=$GC_CHAINS (the root's and fork's ids, f229.mjs setup)
#   edge     this tree's test-faults edge with every live var, PAGES and TRAFFIC kept, FORMATS_ENABLED plus the fork
#            formats (18.16, 16.4, 33.1, 32.34); readers.py check first
#   siteoff  the same site build (--skip-build) with every GC variable dropped, the f229 image kept
#   revert   `wrangler rollback` of the edge to the version `state` saved; its bindings against the start
#   sweep    every git shard container torn down (tests/fanout/teardown.py --sweep), then the spend
# A rerun names its own logs (F229_RAW, such as f229r), state (STATE) and remaining stop (STOP); the image stays f229's.
# Needs CLOUDFLARE_*, CF_WORKERS_SUBDOMAIN, ~/.graft-m2b/{sites.json,install.toml,bed.token} and tests/m0's wrangler.
set -uo pipefail
STEP=${1:?step}
REPO=$(cd "$(dirname "$0")/../../.." && pwd); cd "$REPO"
O=$REPO/tests/m7/raw/${F229_RAW:-f229}; mkdir -p "$O"
W=${STATE:-$HOME/.graft-f229}; mkdir -p "$W"; chmod 700 "$W"
M=$HOME/.graft-m2b
EDGE=graft-m2b-edge; EH=$EDGE.$CF_WORKERS_SUBDOMAIN.workers.dev
SITES="graft-m2b-site-a graft-m2b-site-b graft-m2b-site-c"
# forks: Authz 18.16, Names 16.4, the network chain 33.1, the fork's first touch 32.34
NEW=18.16,16.4,33.1,32.34
STOP=${STOP:-1}; WALL=${WALL:-10800}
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
IMG() { sed "s/<install-account>/$CLOUDFLARE_ACCOUNT_ID/" "$REPO/tests/m7/raw/f229/image.txt"; }

# A site day from this tree's build (--skip-build): every live plain-text var of site a but the ones deploy.mjs
# writes, minus $DROP, plus the --var arguments given; the f229 image.
siteday() {
  live_guard $SITES
  # The teardown's site-off day runs past a stop: it is what stops the row's spending.
  [ "$STEP" = siteoff ] || ! stopped || exit 3
  [ -s workers/site/build/index.js ] || { echo "no site build: run worker-build --release --features test-faults in workers/site"; exit 1; }
  local img; img=$(IMG); [ -n "$img" ] || { echo "no image: run the image step"; exit 1; }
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
  sleep 10; echo "GET /api/v3/meta on m2b: $(curl -s -o /dev/null -w '%{http_code}' -H 'user-agent: graftyard-f229/1' "https://$EH/api/v3/meta")"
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
image)
  { stopped && exit 3
    bin=$(mktemp -d); printf '#!/bin/sh\nexec sudo -n docker "$@"\n' >"$bin/docker"; chmod +x "$bin/docker"
    sudo -n docker build -q -t graft-m1-site-gitshard-git:f229 containers/git && \
      (cd tests/m0 && WRANGLER_DOCKER_BIN="$bin/docker" npx wrangler containers push graft-m1-site-gitshard-git:f229); echo "push exit $?"
    sudo -n docker inspect --format '{{join .RepoDigests "\n"}}' graft-m1-site-gitshard-git:f229 | grep -E '^registry.cloudflare.com/' | head -1 \
      | sed "s/$CLOUDFLARE_ACCOUNT_ID/<install-account>/" >"$REPO/tests/m7/raw/f229/image.txt"
    cat "$REPO/tests/m7/raw/f229/image.txt"; rm -rf "$bin"
    spend
  } 2>&1 | log ;;
site1) { siteday; } 2>&1 | log ;;
site2)
  { siteday --var GRAFTYARD_GC=1 --var GRAFTYARD_ROLLUP=1 --var GRAFTYARD_GC_EXPIRE=1 --var GRAFTYARD_GC_EXPIRE_NETWORK=1 \
      --var "GRAFTYARD_GC_CHAINS=${GC_CHAINS:?the root and fork ids}"; } 2>&1 | log ;;
siteoff)
  { DROP='^GRAFTYARD_(GC|ROLLUP|GC_EXPIRE|GC_EXPIRE_NETWORK|GC_CHAINS)$' siteday; } 2>&1 | log ;;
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
    sleep 10; echo "GET /api/v3/meta on m2b: $(curl -s -o /dev/null -w '%{http_code}' -H 'user-agent: graftyard-f229/1' "https://$EH/api/v3/meta")"
    spend
  } 2>&1 | log ;;
revert)
  { v=$(cat "$W/edge.version"); echo "rollback $EDGE to $v"
    (cd tests/m0 && npx wrangler rollback "$v" --name $EDGE --message "F229 network GC row revert" -y >"$W/edge.rollback.raw" 2>&1)
    echo "rollback exit $?"
    echo "after $(deployment $EDGE)"
    echo "bindings same as before the row: $( [ "$(bindings $EDGE)" = "$(cat "$W/edge.bindings.json")" ] && echo yes || echo NO)"
    spend
  } 2>&1 | log ;;
sweep)
  # F332: `/_bed/kill?repo=N` re-derives the shard's name from repository N's network now, so a shard named for a
  # fork's own id (`git#S#net:<fork>`, started by a read before the edge knew the fork's network) is not the one it
  # tears down: it answers 200 and the container keeps running (run 4b, net:65554). Until that is fixed, a sweep that
  # leaves any shard running goes again through `--shardkill`, which names the object itself, and the step fails if
  # one is still up.
  { T() { GRAFT_EDGE=https://$EH INSTALL=graft-m2b BED_TOKEN_FILE=$M/bed.token python3 tests/fanout/teardown.py --sweep "$@"; }
    T; rc=$?; echo "sweep exit $rc"
    if [ "$rc" != 0 ] || [ "$(running)" != 0 ]; then
      echo "F332: a shard is still running after the bed kills; --shardkill"
      T --shardkill; rc=$?; echo "shardkill sweep exit $rc"
    fi
    left=$(running); echo "shard containers running: $left"
    spend
    [ "$rc" = 0 ] && [ "$left" = 0 ] || { echo "SWEEP FAILED: $left shard containers still running"; exit 2; }
  } 2>&1 | log ;;
*) echo "step: state image site1 edge site2 siteoff revert sweep spend"; exit 2 ;;
esac
