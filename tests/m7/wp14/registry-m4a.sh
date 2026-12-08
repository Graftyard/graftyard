#!/usr/bin/env bash
# BF-86's container registry clause hosted on graft-m4a (M7-WP14; `tests/m7/results/m7-wp14-registry-plan.md`, "The
# hosted row"; the lead's second GO of 2026-12-08: stop $1.00, done and torn down before 16:45Z). `ldap-m4a.sh`'s chain
# with the registry's steps. One step per call, each logged to tests/m7/raw/wp14-registry-m4a/<step>.log (scrubbed),
# or `chain` to run them all in order with the teardown below.
#
#   bash tests/m7/wp14/registry-m4a.sh <step>
#
# Steps, in order:
#   state      every script's deployment, the edge's formats, site a's flags
#   site       a site day from TREE (main 078d8cb7 or later), every live flag kept, only when `readers.py check` says a
#              site lacks 17.6, 18.27, 16.6 or 18.26
#   edge       edge day from TREE: the live FORMATS_ENABLED plus 17.6, 18.27 and 16.6, and SCIM's 18.26 so `seed` can read
#              the SCIM setting (readers.py check first)
#   seed       `scim-seed.mjs up` (m3-admin's PAT, to read the settings), InstanceAuth read back builtin and SCIM off;
#              then `registry-row.mjs up`: user regrow1 (7880001) with a write:packages PAT and a read:org PAT
#   drive      R1 to R6 (`registry-row.mjs drive`): Docker login, a 500 MB image of seven 72 MB layers pushed, rmi'd and pulled
#              back byte for byte, a second push moving nothing, and the read:org refusal
#   edge-back  edge day from TREE with $O/formats.before; every plain binding read back equal to the row's before
#   pat        `registry-row.mjs down` (both PATs revoked, 401 with each on /user), then `scim-seed.mjs down`
#   oci-down   `ocidown.py`: every object under oci/7880001/ deleted from each site bucket, open uploads aborted, none left
#   teardown   every shard container stopped; fails while one runs
#   traps      wasm traps since `site` (`traps.py`)
#   cost       graft-m4a since the first step that deploys
#   chain      the row cap in $O/cap (else $1.00), END_BY the hard end, `down` on any non-zero exit
#   down       edge-back if the edge day started, pat, oci-down, then teardown
#
# Needs ~/.env (CLOUDFLARE_*, CF_*), ~/.graft-m4a, TREE (default ~/scim/tree, a worktree at main), BUILD_LOG (TREE's
# test-faults site build log ending "build exit 0"), WEB (the web build's client dir), docker, and boto3 through uv.
set -uo pipefail
STEP=${1:?step}
REPO=${REG_ROOT:-$(cd "$(dirname "$0")/../../.." && pwd)}; cd "$REPO"
set -a; . "$HOME/.env"; set +a
source tests/am1/lf13/env-m4a.sh
export TREE=${TREE:-$HOME/scim/tree} BUILD_LOG=${BUILD_LOG:-$HOME/scim/site-build.log} WEB=${WEB:-$HOME/scim/web}
O=$REPO/tests/m7/raw/${REG_RUN:-wp14-registry-m4a}
[ -n "${DRILL:-}" ] && O=/tmp/regdrill
mkdir -p "$O"
W=$HOME/.graft-m4a; S=$W/registry; mkdir -p "$S"; chmod 700 "$S"
WD=graft-m4a-edge.$CF_WORKERS_SUBDOMAIN.workers.dev
B="https://api.cloudflare.com/client/v4/accounts/$CLOUDFLARE_ACCOUNT_ID"
# 18.26 only so the SCIM setting reads (the LDAP row's reason); edge-back removes it with the rest.
ADD=17.6,18.27,16.6,18.26
OWNER=7880001
SCIMSET=https://$WD/api/graftyard/v1/admin/scim
AUTH=https://$WD/api/graftyard/v1/admin/instance-auth
ROW="node $REPO/tests/m7/wp14/registry-row.mjs"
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
# The site admin's row PAT (`scim-seed.mjs up`, $S/admin.token, 0600) as a curl header file, 0600; never printed.
admin_files() {
  [ -s "$S/admin.token" ] || return 1
  (umask 077; printf 'Authorization: token %s
' "$(cat "$S/admin.token")" >"$S/admin.hdr")
}
auth_get() { curl -s -m 60 -H @"$S/admin.hdr" -H 'user-agent: graftyard-registry-row' "$AUTH"; }
# The row cap: the dollars in $O/cap when it holds a number, else $0.50 (m7p.sh's `row_cap`).
row_cap() { local c; c=$(tr -d '[:space:]$' 2>/dev/null <"$O/cap"); [[ $c =~ ^[0-9]+([.][0-9]+)?$ ]] && echo "$c" || echo 1.00; }
# graft-m4a's prefix since `site`, in dollars: five tries, else `unknown` (an unreadable read stops the chain).
cost() {
  if [ -n "${DRILL:-}" ]; then local d; d=$(tr -d '[:space:]' 2>/dev/null <"$O/drill.cost"); echo "${d:-0}"; return; fi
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
edge_day() {  # edge_day <formats>: the live edge with FORMATS_ENABLED set, every other plain var kept (envbed/m4a.sh's)
  LIVE_SETTINGS_OK=1 live_guard graft-m4a-edge
  local before fmt=$1 rsp lim art
  before=$(live_settings graft-m4a-edge | jq -c '[.result.bindings[] | select(.type == "plain_text") | {(.name): .text}] | add')
  echo "$before" | jq -S . >"$O/$STEP.edge-before.json"
  rsp=$(echo "$before" | jq -r .RUN_SERVICE_PUBLIC); lim=$(echo "$before" | jq -r .GRAFTYARD_CACHE_LIMIT)
  art=$(echo "$before" | jq -r '.GRAFTYARD_ARTIFACTS // empty')
  echo "before $(deployment graft-m4a-edge); edge from TREE $(git -C "$TREE" rev-parse --short HEAD)"
  [ -d "$WEB" ] || { echo "no web build at $WEB"; return 1; }
  rm -rf /tmp/bf71web.prev; [ -d /tmp/bf71web ] && mv /tmp/bf71web /tmp/bf71web.prev; cp -r "$WEB" /tmp/bf71web
  (cd "$TREE" && export PATH=$HOME/.cargo/bin:$PATH CARGO_TARGET_DIR=${EDGE_TARGET:-$REPO/target} CARGO_INCREMENTAL=0 &&
    node tests/m1/integ/deploy-edge.mjs "$W/sites.json" graft-m4a-edge --test-faults --anchor "$W/install.toml" --ops graft-m4a-ops \
      --web /tmp/bf71web --var "FORMATS_ENABLED=$fmt" --var "RUN_SERVICE_PUBLIC=$rsp" --var "GRAFTYARD_CACHE_LIMIT=$lim" \
      ${art:+--var GRAFTYARD_ARTIFACTS=$art} --var "HOST=$WD" >"$O/$STEP.deploy.raw" 2>&1); local rc=$?; echo "deploy exit $rc"
  grep -E "Current Version|rror" "$O/$STEP.deploy.raw" | tail -4
  live_settings graft-m4a-edge | jq -c '[.result.bindings[] | select(.type == "plain_text") | {(.name): .text}] | add' | jq -S . >"$O/$STEP.edge-after.json"
  echo "binding diff (plain text):"; diff "$O/$STEP.edge-before.json" "$O/$STEP.edge-after.json" | grep '^[<>]' | grep -v GRAFTYARD_SITES | cut -c1-120
  echo "after $(deployment graft-m4a-edge), FORMATS_ENABLED $(jq -r .FORMATS_ENABLED "$O/$STEP.edge-after.json" | tr ',' '\n' | wc -l)"
  (cd "$TREE" && python3 tests/fanout/edgever.py "$O/$STEP.deploy.raw" graft-m4a-edge); local ev=$?; echo "edgever exit $ev"
  [ "$rc" = 0 ] && [ "$ev" = 0 ] && [ "$(jq -r .FORMATS_ENABLED "$O/$STEP.edge-after.json")" = "$fmt" ]
}
site_day() {  # through fork-row.sh's site day; the live shard image, read from site a's deployed version
  local img; img=$(api "$B/workers/scripts/graft-m4a-site-a/versions/$(live_version graft-m4a-site-a)" | jq -r '.result.resources.script_runtime.containers[0].images.git')
  [[ $img == registry.cloudflare.com/*@sha256:* ]] || { echo "no live shard image: $img"; return 1; }
  echo "shard image (live, kept): ${img##*@}"
  # fork-row.sh's scrub reads ~/.graft-m4a/runner-store, which m4a lacks; its sed then repeats the store's pattern
  # (BF-86's deployment row ran the same way). The error line is dropped here.
  INSIGHTS=1 IMGV=$img bash tests/am3/hosted/fork-row.sh "registry-$STEP" site 2>&1 | grep -v 'runner-store: No such file' | tail -25
  local n; n=$(ls -t "$REPO/tests/am3/raw/fork-registry-$STEP/" | head -1)
  grep -q "deploy exit 0" "$REPO/tests/am3/raw/fork-registry-$STEP/$n"
}

if [ -n "${DRILL:-}" ] && [ "$STEP" != chain ] && [ "$STEP" != down ]; then
  echo "drill $STEP" | tee -a "$O/drill.log"
  case $STEP in edge) touch "$O/edge.started" ;; esac
  [ "$STEP" = "${DRILL_HANG:-}" ] && sleep 100000
  [ "$STEP" = "${DRILL_FAIL:-}" ] && exit 1
  exit 0
fi

case $STEP in
state)
  { for n in graft-m4a-site-a graft-m4a-site-b graft-m4a-site-c graft-m4a-edge graft-m4a-ops; do echo "$(deployment $n)"; done
    live=$(live_settings graft-m4a-edge 2>/dev/null | jq -r '.result.bindings[] | select(.name == "FORMATS_ENABLED") | .text')
    echo "edge FORMATS_ENABLED: $(echo "$live" | tr ',' '\n' | wc -l); of the row's: $(for f in ${ADD//,/ }; do echo ",$live,"| grep -q ",$f," && printf '%s ' "$f"; done)"
    echo "site a flags: $(flags | cut -d= -f1 | tr '\n' ' ')"
    echo "TREE $(git -C "$TREE" rev-parse --short HEAD); site build: $(tail -1 "$BUILD_LOG")"
    git -C "$TREE" merge-base --is-ancestor 078d8cb7b HEAD || { echo "TREE is not at main 078d8cb7 or later"; exit 3; }
    for r in scim ldap; do c=$REPO/tests/m7/raw/wp14-$r-m4a; [ -f "$c/chain.started" ] && [ ! -f "$c/chain.ended" ] && { echo "the $r row's chain has not ended; not run"; exit 3; }; done
    spend
  } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
site)
  { [ -s "$O/cost.from" ] || date -u +%s >"$O/cost.from"
    spend || exit 3
    python3 tests/m4/wp3/readers.py check m4a "$ADD" && { echo "every site reads $ADD: no site day"; exit 0; }
    [ -s "$O/site-flags.before" ] || flags >"$O/site-flags.before"
    echo "site day from TREE $(git -C "$TREE" rev-parse --short HEAD), every live flag kept, nothing added"
    site_day || exit 1
    diff <(cat "$O/site-flags.before") <(flags) && echo "site a's flags equal the row's before" || { echo "site a's flags DIFFER from the row's before"; exit 1; }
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
seed)
  { spend || exit 3
    node tests/m7/wp14/scim-seed.mjs up "https://$WD" "$W/bed.token" "$S" || exit 1
    admin_files || exit 3
    a=$(auth_get); echo "InstanceAuth now: $a"
    [ "$(echo "$a" | jq -c . 2>/dev/null)" = '{"type":"builtin"}' ] || { echo "not builtin; stop and ask the lead"; exit 3; }
    s=$(curl -s -m 60 -H @"$S/admin.hdr" -H 'user-agent: graftyard-registry-row' "$SCIMSET"); echo "SCIM setting now: $s"
    [ "$(echo "$s" | jq -c .enabled 2>/dev/null)" = false ] || { echo "SCIM is not off; stop and ask the lead"; exit 3; }
    $ROW up "https://$WD" "$W/bed.token" "$S"
  } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
drive)
  { spend || exit 3
    unset HTTP_PROXY HTTPS_PROXY http_proxy https_proxy
    $ROW drive "https://$WD" "$W/bed.token" "$S"
  } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
edge-back)
  { [ -s "$O/formats.before" ] || { echo "no formats.before"; exit 3; }
    edge_day "$(cat "$O/formats.before")"; rc=$?
    first=$(ls "$O"/edge.edge-before.json 2>/dev/null)
    [ -n "$first" ] && { diff -q <(jq -S 'del(.GRAFTYARD_SITES)' "$first") <(jq -S 'del(.GRAFTYARD_SITES)' "$O/$STEP.edge-after.json") >/dev/null \
      && echo "every plain binding equals the row's before" || { echo "plain bindings DIFFER from the row's before"; rc=1; }; }
    exit $rc
  } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
pat)
  { $ROW down "https://$WD" "$W/bed.token" "$S"; r=$?
    node tests/m7/wp14/scim-seed.mjs down "https://$WD" "$W/bed.token" "$S"; r2=$?; rm -f "$S/admin.hdr"
    [ $r = 0 ] && [ $r2 = 0 ]
  } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
oci-down)
  { uv run -q --with boto3 python3 tests/m7/wp14/ocidown.py graft-m4a $OWNER; } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
teardown)
  { python3 tests/fanout/teardown.py --sweep --shardkill 2>&1 | tail -6; echo "sweep exit ${PIPESTATUS[0]}"; } 2>&1 | log
  grep -q "sweep exit 0" "$L" || { echo "FAIL: containers left running" >&2; exit 2; } ;;
traps)
  { from=$(date -u -d @"$(cat "$O/cost.from")" +%FT%TZ); python3 tests/m7/wp14/traps.py graft-m4a "$from" "$(date -u +%FT%TZ)"; } 2>&1 | log
  exit "${PIPESTATUS[0]}" ;;
cost) { s=$(cost); echo "row since $(date -u -d @"$(cat "$O/cost.from" 2>/dev/null || date +%s)" +%FT%TZ): graft-m4a \$$s (cap \$$(row_cap))"; } 2>&1 | log ;;
down)
  # Each part runs whatever the one before answered; the exit is the first failure.
  rc=0
  part() {  # part <step>: run <step> once when it has not passed
    grep -qx "$1 0" "$O/results" 2>/dev/null && return
    bash "$0" "$1" >"$O/down-$1.out" 2>&1; r=$?; echo "$1 $r" >>"$O/results"; mark "down: $1 exit $r"; [ $rc = 0 ] && rc=$r
  }
  [ -f "$O/edge.started" ] && part edge-back
  { [ -s "$S/write.token" ] || [ -s "$S/readorg.token" ] || [ -s "$S/admin.token" ]; } && part pat
  [ -s "$O/cost.from" ] && part oci-down
  part teardown
  bash "$0" cost >/dev/null 2>&1
  exit $rc ;;
chain)
  run=$O/run-$$.sh; cp "$0" "$run"
  export REG_ROOT=$REPO
  if [ -f "$O/chain.started" ] && [ ! -f "$O/chain.ended" ]; then
    mark "chain: an earlier chain never ended; down only"; bash "$run" down; rc=$?; touch "$O/chain.ended"; exit $rc
  fi
  [ -f "$O/chain.ended" ] && { mark "chain: already ended"; exit 0; }
  touch "$O/chain.started"; [ -s "$O/cost.from" ] || date -u +%s >"$O/cost.from"
  killtree() { local c; for c in $(pgrep -P "$1"); do killtree "$c"; done; kill -KILL "$1" 2>/dev/null; }
  trap 'exit 143' TERM HUP INT
  trap 'rc=$?; if [ $rc != 0 ]; then mark "chain: exit $rc, tearing down"; bash "$run" down; mark "chain: down exit $?"; fi; touch "$O/chain.ended"' EXIT
  cap=$(row_cap); mark "chain: row cap \$$cap"
  for s in state site edge seed drive edge-back pat oci-down teardown traps cost; do
    case $s in site) max=1500 ;; edge | edge-back) max=2400 ;; drive) max=900 ;; *) max=600 ;; esac
    max=${DRILL_MAX:-$max}
    if [ "$s" != teardown ] && [ "$s" != cost ]; then
      c=$(row_cap); [ "$c" = "$cap" ] || { mark "chain: row cap now \$$c (was \$$cap)"; cap=$c; }
      sp=$(cost); echo "$(date -u +%FT%TZ) before $s: \$$sp (cap \$$cap)" >>"$O/spend.log"
      [ "$sp" = unknown ] && { mark "chain: spend unreadable before $s"; exit 6; }
      over "$sp" "$cap" && { mark "chain: \$$sp before $s, past the \$$cap cap"; exit 3; }
    fi
    if [ -n "${END_BY:-}" ] && [ "$(date +%s)" -ge "$(date -u -d "$END_BY" +%s)" ] && [ "$s" != teardown ] && [ "$s" != cost ]; then
      mark "chain: $END_BY passed before $s"; exit 9
    fi
    mark "chain: $s"; bash "$run" "$s" >"$O/$s.out" 2>&1 & pid=$!; t0=$(date +%s); t=$t0
    while kill -0 $pid 2>/dev/null; do
      sleep "${DRILL_SLEEP:-10}"
      if [ $(( $(date +%s) - t )) -ge "${CHECK_EVERY:-120}" ] && [ "$s" != teardown ] && [ "$s" != cost ]; then
        t=$(date +%s); c=$(row_cap); [ "$c" = "$cap" ] || { mark "chain: row cap now \$$c (was \$$cap)"; cap=$c; }
        sp=$(cost); echo "$(date -u +%FT%TZ) during $s: \$$sp (cap \$$cap)" >>"$O/spend.log"
        if [ "$sp" = unknown ] || over "$sp" "$cap"; then mark "chain: \$$sp during $s (cap \$$cap), killed"; killtree $pid; wait $pid; exit 3; fi
      fi
      [ $(( $(date +%s) - t0 )) -ge $max ] && { mark "chain: $s ran past $max s, killed"; killtree $pid; wait $pid; exit 7; }
      if [ -n "${END_BY:-}" ] && [ "$(date +%s)" -ge "$(date -u -d "$END_BY" +%s)" ] && [ "$s" != teardown ] && [ "$s" != cost ]; then
        mark "chain: $END_BY passed during $s, killed"; killtree $pid; wait $pid; exit 9
      fi
    done
    wait $pid; rc=$?; echo "$s $rc" >>"$O/results"; mark "chain: $s exit $rc"
    [ $rc = 0 ] || exit $rc
  done
  mark "chain: done"; exit 0 ;;
*) sed -n '2,31p' "$0"; exit 2 ;;
esac
