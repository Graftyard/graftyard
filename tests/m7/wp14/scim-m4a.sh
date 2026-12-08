#!/usr/bin/env bash
# BF-86's SCIM clause hosted on graft-m4a (M7-WP14; `tests/m7/results/m7-wp14-scim-row-plan.md`; the lead's GO of
# 2026-12-08: stop $1.00, 3 h end, from main at 82835593 or later). `saml-m4a.sh`'s chain with SCIM's steps. One step
# per call, each logged to tests/m7/raw/wp14-scim-m4a/<step>.log (scrubbed), or `chain` to run them all in order with
# the teardown below.
#
#   bash tests/m7/wp14/scim-m4a.sh <step>
#
# Steps, in order:
#   state         every script's deployment, the edge's formats, site a's flags, and the live InstanceAuth, kept in
#                 $O/auth.before; refuses (exit 3) unless it is `{"type":"builtin"}`
#   site          site day from TREE through `fork-row.sh site`, every live flag, binding, the insights consumer and
#                 the live shard image kept, nothing added (no site-back, the lead's ruling of 2026-12-05)
#   edge          edge day from TREE: the live FORMATS_ENABLED plus SAML's 17.7, 18.24, 20.10, 16.5 and SCIM's 18.26
#                 and 20.9 (readers.py check first); the formats before are kept in $O/formats.before
#   seed          `scim-seed.mjs up`: the install account names itself `ghe` (the lead's ruling (1) of 2026-12-08; it
#                 stays) and m3-admin gets a row PAT in $S/admin.token (0600, never printed); `seed.mjs`: alice with a
#                 web password (S10)
#   okta          `okta_scim.py up`: scimrow1, scimrow2, the group and the app `graftyard-scim`, nothing assigned
#   config        S1 (`scim.spec.mjs -g S1`): InstanceAuth SamlWith on graftyard-scim, SCIM on, an empty list;
#                 `auth.changed` marked first
#   scimseed      `scim-seed.mjs scimseed`: one throwaway SCIM user listed by `GET /Users?startIndex=1&count=1`, so
#                 Okta's connector test finds one; harmless, and `down` deletes it (`scimseed-down`) before SCIM goes
#                 off. (The first attempt's failed test was the base URL missing `/api/v3`, not the empty list.)
#   provisioning  waits for $O/provisioning.on, the marker Ben's console step (Okta's API cannot turn provisioning on
#                 for a custom app) is answered with; logs what Okta's `/features` says every minute
#   drive         S3 to S9 (`scim.spec.mjs -g "S[3-9]"`) against Okta's own provisioning
#   restore-auth  S10: SCIM off, `PUT {"type":"builtin"}`, each read back; alice's password signs in (200)
#   validate      validate.py over the row's replies
#   edge-back     edge day from TREE with $O/formats.before; every plain binding read back equal to the row's before
#   okta-down     `okta_scim.py down` with KEEP_APP=1: both users and the group deleted, the app kept (its console
#                 provisioning setting, the lead's ruling of 2026-12-08), read back
#   pat           `scim-seed.mjs down`: m3-admin's row PAT revoked, then 401 with it
#   teardown      every shard container stopped (teardown.py --sweep --shardkill); fails while one runs
#   traps         wasm traps in graft-m4a's edge and sites' Workers Logs since `site` (`traps.py`)
#   cost          graft-m4a since `site`
#   chain         the steps above in order, as saml-m4a.sh's chain: the row cap in $O/cap (else $1.00), END_BY the
#                 hard end, `down` on any non-zero exit
#   down          restore-auth if `auth.changed` exists and it has not passed, then edge-back if the edge day started
#                 and it has not passed, then okta-down and pat when not passed, then teardown
#
# Needs ~/.env (CLOUDFLARE_*, CF_*, OKTA_API_TOKEN), ~/.graft-m4a, TREE (default ~/scim/tree, a worktree at main),
# BUILD_LOG (TREE's test-faults site build log ending "build exit 0"), WEB (the web build's client dir), GHES
# (~/scim/ghes: crates/api/gh/README.md's pinned descriptions and venv) and tests/m7/wp14's node_modules.
set -uo pipefail
STEP=${1:?step}
REPO=${SCIM_ROOT:-$(cd "$(dirname "$0")/../../.." && pwd)}; cd "$REPO"
set -a; . "$HOME/.env"; set +a
source tests/am1/lf13/env-m4a.sh
export TREE=${TREE:-$HOME/scim/tree} BUILD_LOG=${BUILD_LOG:-$HOME/scim/site-build.log} WEB=${WEB:-$HOME/scim/web} GHES=${GHES:-$HOME/scim/ghes}
O=$REPO/tests/m7/raw/wp14-scim-m4a
[ -n "${DRILL:-}" ] && O=/tmp/scimdrill
mkdir -p "$O"
W=$HOME/.graft-m4a; S=$W/scim; mkdir -p "$S"; chmod 700 "$S"
WD=graft-m4a-edge.$CF_WORKERS_SUBDOMAIN.workers.dev
B="https://api.cloudflare.com/client/v4/accounts/$CLOUDFLARE_ACCOUNT_ID"
ADD=17.7,18.24,20.10,16.5,18.26,20.9
SCIMSET=https://$WD/api/graftyard/v1/admin/scim
IDPF=$W/scim-row.json
OKTA="python3 $REPO/tests/m7/wp14/okta_scim.py"
AUTH=https://$WD/api/graftyard/v1/admin/instance-auth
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
auth_get() { curl -s -m 60 -H @"$S/admin.hdr" -H 'user-agent: graftyard-scim-row' "$AUTH"; }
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
  (cd "$TREE" && export PATH=$HOME/.cargo/bin:$PATH CARGO_TARGET_DIR=${EDGE_TARGET:-/home/user/workspace/repo/target} CARGO_INCREMENTAL=0 &&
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
  INSIGHTS=1 IMGV=$img bash tests/am3/hosted/fork-row.sh "scim-$STEP" site 2>&1 | grep -v 'runner-store: No such file' | tail -25
  local n; n=$(ls -t "$REPO/tests/am3/raw/fork-scim-$STEP/" | head -1)
  grep -q "deploy exit 0" "$REPO/tests/am3/raw/fork-scim-$STEP/$n"
}

if [ -n "${DRILL:-}" ] && [ "$STEP" != chain ] && [ "$STEP" != down ]; then
  echo "drill $STEP" | tee -a "$O/drill.log"
  case $STEP in edge) touch "$O/edge.started" ;; config) touch "$O/auth.changed" ;; esac
  [ "$STEP" = "${DRILL_HANG:-}" ] && sleep 100000
  [ "$STEP" = "${DRILL_FAIL:-}" ] && exit 1
  exit 0
fi

case $STEP in
state)
  { for n in graft-m4a-site-a graft-m4a-site-b graft-m4a-site-c graft-m4a-edge graft-m4a-ops; do echo "$(deployment $n)"; done
    live=$(live_settings graft-m4a-edge 2>/dev/null | jq -r '.result.bindings[] | select(.name == "FORMATS_ENABLED") | .text')
    echo "edge FORMATS_ENABLED: $(echo "$live" | tr ',' '\n' | wc -l); of the row's: $(for f in ${ADD//,/ }; do echo ",$live," | grep -q ",$f," && printf '%s ' "$f"; done)"
    echo "site a flags: $(flags | cut -d= -f1 | tr '\n' ' ')"
    spend
    a=$(curl -s -m 60 -H 'user-agent: graftyard-scim-row' "$AUTH" -o /dev/null -w '%{http_code}'); echo "GET instance-auth without a token: $a"
    [ -s "$O/auth.before" ] || echo '{"type":"builtin"}' >"$O/auth.before"
    l=$REPO/tests/m7/raw/wp14-ldap-m4a; [ -f "$l/chain.started" ] && [ ! -f "$l/chain.ended" ] && { echo "the LDAP row's chain is on graft-m4a; not run"; exit 3; }
    echo "kept: $(cat "$O/auth.before") (the SAML row's restore read it back builtin at 04:11Z on 2026-12-07; seed reads it with the PAT)"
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
    [ "$(echo "$a" | jq -c . 2>/dev/null)" = '{"type":"builtin"}' ] || { echo "not builtin: a PUT cannot restore it; stop and ask the lead"; exit 3; }
    s=$(curl -s -m 60 -H @"$S/admin.hdr" -H 'user-agent: graftyard-scim-row' "$SCIMSET"); echo "SCIM setting now: $s"
    [ "$(echo "$s" | jq -c .enabled 2>/dev/null)" = false ] || { echo "SCIM is not off"; exit 3; }
    SAML_ADMIN_TOKEN_FILE="$S/admin.token" node tests/m7/wp14/seed.mjs "https://$WD" "$W/bed.token" "$S" alice
  } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
okta)
  { spend || exit 3
    $OKTA up "$WD" "$IDPF"
  } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
config | drive)
  { spend || exit 3
    [ -s "$IDPF" ] || { echo "no Okta row file"; exit 3; }
    unset HTTP_PROXY HTTPS_PROXY http_proxy https_proxy
    admin_files || exit 3
    touch "$O/auth.changed"
    if [ "$STEP" = config ]; then g=S1; else g='S[3-9]'; fi
    (cd tests/m7/wp14 && SPEC=scim SAML_EDGE="https://$WD" SAML_DIR="$S" SCIM_EDGE="https://$WD" SCIM_DIR="$S" SCIM_IDP="$IDPF" \
      SCIM_ADMIN_TOKEN_FILE="$S/admin.token" SCIM_BED_TOKEN_FILE="$W/bed.token" REPLIES="$S/replies" \
      OKTA_SCIM="$OKTA {op} $WD $IDPF" npx playwright test -g "$g" --reporter=line); rc=$?; echo "playwright exit $rc"
    exit $rc
  } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
scimseed)
  { spend || exit 3
    node tests/m7/wp14/scim-seed.mjs scimseed "https://$WD" "$W/bed.token" "$S"
  } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
scimseed-down) { node tests/m7/wp14/scim-seed.mjs scimseed-down "https://$WD" "$W/bed.token" "$S"; } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
provisioning)
  { echo "waiting for $O/provisioning.on (Ben's console step); Okta's /features every minute"
    while [ ! -f "$O/provisioning.on" ]; do
      echo "$(date -u +%T) $($OKTA status "$WD" "$IDPF" 2>&1 | tail -1)"; sleep 60
    done
    echo "marker: $(cat "$O/provisioning.on" 2>/dev/null)"; echo "$(date -u +%T) $($OKTA status "$WD" "$IDPF" 2>&1 | tail -1)"
  } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
restore-auth)
  { admin_files || exit 3
    for i in 1 2 3 4 5; do
      s=$(curl -s -m 60 -o /dev/null -w '%{http_code}' -X PUT -H @"$S/admin.hdr" -H 'content-type: application/json' \
        -H 'user-agent: graftyard-scim-row' --data '{"enabled":false}' "$SCIMSET"); echo "PUT scim off: $s"; [ "$s" = 200 ] && break; sleep 10
    done
    for i in 1 2 3 4 5; do
      s=$(curl -s -m 60 -o /dev/null -w '%{http_code}' -X PUT -H @"$S/admin.hdr" -H 'content-type: application/json' \
        -H 'user-agent: graftyard-scim-row' --data '{"type":"builtin"}' "$AUTH"); echo "PUT builtin: $s"; [ "$s" = 204 ] && break; sleep 10
    done
    sc=$(curl -s -m 60 -H @"$S/admin.hdr" -H 'user-agent: graftyard-scim-row' "$SCIMSET"); echo "GET scim: $sc"
    a=$(auth_get); echo "GET instance-auth: $a"
    [ "$(echo "$sc" | jq -c .enabled 2>/dev/null)" = false ] || { echo "SCIM is still on"; exit 1; }
    [ "$(echo "$a" | jq -c . 2>/dev/null)" = "$(jq -c . "$O/auth.before")" ] || { echo "InstanceAuth DIFFERS from the row's before"; exit 1; }
    echo "SCIM off and InstanceAuth equals the row's before"
    if [ -s "$S/alice.password" ]; then
      p=$(jq -nc --rawfile p "$S/alice.password" '{login: "alice", password: ($p | rtrimstr("\n"))}' | curl -s -m 60 -o /dev/null -w '%{http_code}' \
        -X POST -H 'content-type: application/json' -H 'user-agent: graftyard-scim-row' --data @- "https://$WD/_t/ui/login/session")
      echo "alice's password sign-in: $p"; [ "$p" = 200 ] || exit 1
    else
      echo "no seeded alice: password sign-in not checked"
    fi
  } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
validate)
  { n=$(ls "$S/replies" 2>/dev/null | wc -l); echo "replies: $n"
    "$GHES/.venv/bin/python" crates/api/gh/validate.py "$GHES/ghes-3.22.json" "$GHES/schema.docs-enterprise.graphql" "$S/replies"
  } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
edge-back)
  { [ -s "$O/formats.before" ] || { echo "no formats.before"; exit 3; }
    edge_day "$(cat "$O/formats.before")"; rc=$?
    first=$(ls "$O"/edge.edge-before.json 2>/dev/null)
    [ -n "$first" ] && { diff -q <(jq -S 'del(.GRAFTYARD_SITES)' "$first") <(jq -S 'del(.GRAFTYARD_SITES)' "$O/$STEP.edge-after.json") >/dev/null \
      && echo "every plain binding equals the row's before" || { echo "plain bindings DIFFER from the row's before"; rc=1; }; }
    exit $rc
  } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
okta-down) { KEEP_APP=1 $OKTA down "$WD" "$IDPF"; } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
pat) { node tests/m7/wp14/scim-seed.mjs down "https://$WD" "$W/bed.token" "$S"; rm -f "$S/admin.hdr" "$S/scimrow1.token"; } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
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
  part() {  # part <step> <when>: run <step> once when <when> holds and it has not passed
    grep -qx "$1 0" "$O/results" 2>/dev/null && return
    bash "$0" "$1" >"$O/down-$1.out" 2>&1; r=$?; echo "$1 $r" >>"$O/results"; mark "down: $1 exit $r"; [ $rc = 0 ] && rc=$r
  }
  [ -f "$O/auth.changed" ] && [ -s "$S/admin.token" ] && part scimseed-down
  [ -f "$O/auth.changed" ] && part restore-auth
  [ -f "$O/edge.started" ] && part edge-back
  [ -s "$IDPF" ] && part okta-down
  [ -s "$S/admin.token" ] && part pat
  part teardown
  bash "$0" cost >/dev/null 2>&1
  exit $rc ;;
chain)
  run=$O/run-$$.sh; cp "$0" "$run"
  export SCIM_ROOT=$REPO
  if [ -f "$O/chain.started" ] && [ ! -f "$O/chain.ended" ]; then
    mark "chain: an earlier chain never ended; down only"; bash "$run" down; rc=$?; touch "$O/chain.ended"; exit $rc
  fi
  [ -f "$O/chain.ended" ] && { mark "chain: already ended"; exit 0; }
  touch "$O/chain.started"; [ -s "$O/cost.from" ] || date -u +%s >"$O/cost.from"
  killtree() { local c; for c in $(pgrep -P "$1"); do killtree "$c"; done; kill -KILL "$1" 2>/dev/null; }
  trap 'exit 143' TERM HUP INT
  trap 'rc=$?; if [ $rc != 0 ]; then mark "chain: exit $rc, tearing down"; bash "$run" down; mark "chain: down exit $?"; fi; touch "$O/chain.ended"' EXIT
  cap=$(row_cap); mark "chain: row cap \$$cap"
  for s in state site edge seed okta config scimseed provisioning drive scimseed-down restore-auth validate edge-back okta-down pat teardown traps cost; do
    case $s in site) max=1500 ;; edge | edge-back) max=2400 ;; drive) max=2400 ;; provisioning) max=${PROV_MAX:-7800} ;; *) max=600 ;; esac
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
*) sed -n '2,47p' "$0"; exit 2 ;;
esac
