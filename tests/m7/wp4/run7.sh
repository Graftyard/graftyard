#!/usr/bin/env bash
# BF-62's seventh run (`tests/m7/results/m7-wp4-bf62.md`, "Run 7 plan"; the lead's GO, 2026-12-05): the sixth run's
# steps under a fresh prefix, then `row.mjs idle` (the stored feed ring across a 30-minute idle window) and
# `row.mjs write` (the first write after it), F310's route map, and the teardown. One step per call:
#   bash tests/m7/wp4/run7.sh <step>
# In order: prep build push init sites appsinit siteday genesis install (its edge-first check first) apps tools mint ops seed pre1 seedrows placement before
# split after idle write f310 down, and `users` and `cal` (BF-62's calibration load); `down` runs `voters` first (each
# voter's dup rows and `leadPhases`). `chain <step> ...` runs them in order, as an
# orb service:
#   amp orb service start run7 --command 'bash tests/m7/wp4/run7.sh chain prep build ... f310 down'
# The stop is the chain's own (the lead's GO): the prefix's spend is read before each step and every CHECK_S (120)
# seconds during one; a read over STOP (9.5, under the row's $10 because a read lags the meter by minutes) or a read
# that failed five times kills the step and the row. Every way out but `down` finishing runs `down` from the EXIT trap
# (any non-zero exit, SIGINT, SIGTERM, the stop, a step past `step_max`, or ROW_MAX, 6 hours after the chain started):
# Workers Logs saved first, then teardown.py --sweep and every resource under the prefix deleted, then the read-back.
# STUB=1 proves that at $0: the stub steps below stand in for the paid ones, `$L/spend.stub` for the spend read, and
# `down` runs for real against a prefix that holds nothing.
set -uo pipefail
root=${RUN7_ROOT:-$(cd "$(dirname "$0")/../../.." && pwd)}; cd "$root" || exit 1
# shellcheck disable=SC1091
set -a; . "$HOME/.env"; set +a
export P=${P:-graft-m7w7}
python3 tests/fanout/prodguard.py "$P" || exit 3  # production (graft-prod) shares the account: tests/fanout/prodguard.py
L=${L:-$HOME/.cache/${P#graft-}}; K=${K:-$HOME/.$P}; export L K M7W4=$K
mkdir -p "$L" "$K/row"; chmod 700 "$K"
export CARGO_INCREMENTAL=0
# Every Node step (the load driver, row.mjs, the deploys, the pollers started with this environment) dials IPv4 first:
# graft-m7full3's `before` died on ENETUNREACH when Node tried only a Worker's IPv6 addresses, which the orb cannot
# route. Added to any NODE_OPTIONS already set.
case " ${NODE_OPTIONS:-} " in *" --dns-result-order=ipv4first "*) ;; *) export NODE_OPTIONS="${NODE_OPTIONS:+$NODE_OPTIONS }--dns-result-order=ipv4first" ;; esac
G=$root/target/release/graftyard
STOP=${STOP:-9.5}; CHECK_S=${CHECK_S:-120}; ROW_MAX=${ROW_MAX:-21600}
# BF-62's full row (`tests/m7/results/m7-wp4-bf62.md`, "The full row's rate and cost"; FRAME.md, "Operator decision,
# 2026-12-09, BF-62's full row at a $130 stop"): STEP_PAGE ("users=4.5,seedrows=33") pages the lead once a step's own
# spend passes its figure (150% of the plan's high), as a `PAGE` mark that the row's check-ins forward; STEP_MAX
# ("seedrows=10800,load=16200") overrides `step_max`.
SUB=$CF_WORKERS_SUBDOMAIN
export GRAFT_EDGE=https://$P-edge.$SUB.workers.dev GRAFT_TOOLS_EDGE=https://$P-tools-edge.$SUB.workers.dev
# EDGE_VARS: more `--var K=V` for the edge's deploys (`genesis`, `ops`), such as phase 3's `--var FRONT_AUDIT=ack`.
# STUB_HOST: one local origin for the edge, the tools edge and the load client, so `cal` runs its own command line at $0
# against a stand-in (`tests/m7/wp4/load/stub.sh`).
[ -n "${STUB_HOST:-}" ] && export GRAFT_EDGE=$STUB_HOST/edge GRAFT_TOOLS_EDGE=$STUB_HOST/tools
LOAD_URL=${STUB_HOST:-https://$P-load.$SUB.workers.dev}
export SINK=https://$P-hooksink.$SUB.workers.dev
CF=https://api.cloudflare.com/client/v4/accounts/$CLOUDFLARE_ACCOUNT_ID
api() { local p=$1; shift; curl -s -m 60 -H "Authorization: Bearer $CLOUDFLARE_API_TOKEN" "$CF$p" "$@"; }
wrangler() { "$root/tests/m0/node_modules/.bin/wrangler" "$@"; }
ts() { awk '{ print strftime("%FT%TZ", systime(), 1), $0; fflush() }'; }
mark() { echo "$(date -u +%FT%TZ) MARK $*" | tee -a "$L/marks.log"; }
scrub() { sed -e "s/$CLOUDFLARE_ACCOUNT_ID/<acct>/g" -e "s/$SUB/<sub>/g" -e "s/$CF_ZONE_ID/<zone>/g"; }
store() { [ -s "$K/store" ] || api /secrets_store/stores | jq -r '.result[0].id' >"$K/store"; cat "$K/store"; }
tag() { cat "$K/tag" 2>/dev/null || echo none; }
# A first Worker deploy can upload and then read the new Worker back as 10007 ("does not exist"); a second converges
# (graft-m7full13's site a front, in `siteday`). Every deploy in setup runs under it, the site day too: before genesis
# the same scripts and config again change nothing that ran (`tests/m7/wp7/m7b.sh`, `site_day`).
# (`tests/m7/wp7/m7b.sh`). Hit at `tools` in run 12 and at `ops` in the fourth calibration row's first start.
twice() { "$@" && return 0; sleep 20; "$@"; }
# `wrangler secret put` reads the value from stdin, so each `twice` try opens the file again.
putsecret() { local f=$1; shift; wrangler secret put "$@" <"$f"; }
# `inbound-bound`'s edge-first read-back (`decisions/DECISIONS.md`): the deployed edge's own reading of a member's shed
# `/commit` (`/_bed/commit_shed`): four waits of 250 ms on the same member, then 503 `Retry-After: 1`, an Agent write's
# 429 and an Agent push's `ng`. The sites carry the member half from `sites` on, but serve no client call until
# `install`'s genesis, which runs only after this passes; `ops` redeploys the edge and checks again.
# graft-m7full9 failed it three times in 30 s right after `install`'s `secret put BED_TOKEN` made a new edge version,
# with nothing the edge logged and no status kept: it now tries for about 3 minutes and names each failed answer.
edgecheck() {
  local v r want='{"waits":[250,250,250,250,null],"human":[503,"1"],"agent":[429,"1"],"push":"agent admission full, retry after 1s","done":true}'
  for k in 1 2 3 4 5 6 7 8 9; do
    r=$(curl -s -m 30 -w '\n%{http_code}' -H "x-bed-token: $(cat "$K/bed.token")" "$GRAFT_EDGE/_bed/commit_shed")
    v=$(echo "$r" | sed '$d' | jq -cS 'del(.error)' 2>/dev/null)
    [ "$v" = "$(echo "$want" | jq -cS .)" ] && { echo "edgecheck: the edge takes a shed /commit as overloaded (try $k)"; return 0; }
    echo "edgecheck try $k: HTTP $(echo "$r" | tail -1), $(echo "$r" | sed '$d' | tr -d '\n' | cut -c1-160)"
    sleep 20
  done
  echo "edgecheck: the edge does not take a shed /commit as overloaded: ${v:-no answer}"; return 1
}

# The prefix's spend in dollars, or `unknown` after five failed reads (a transient API error is not JSON).
spend() {
  local o t
  if [ "${STUB:-}" = 1 ]; then cat "$L/spend.stub" 2>/dev/null || echo 0; return; fi
  [ -f "$K/start.iso" ] || { echo 0; return; }
  for t in 1 2 3 4 5; do
    o=$(PREFIX=$P- timeout 110 python3 tests/fanout/acctcost.py "$(cat "$K/start.iso")" 2>&1 | head -1)
    if echo "$o" | jq -e .prefix_usd >/dev/null 2>&1; then
      echo "$o" >>"$K/row/spend.jsonl"; echo "$o" | jq -r .prefix_usd; return
    fi
    echo "read $t failed: $(echo "${o:0:200}" | scrub)" | ts >>"$L/spend.log"; sleep 10
  done
  echo unknown
}
# ACCT_STOP (M8-WP6's Part 2, whose $200 prefix stop sits above the account's $180 a UTC day): the whole account's
# spend since this UTC day's midnight, read beside the prefix's; over ACCT_STOP stops the row as STOP does. A failed
# read stops nothing (the prefix read still holds). The read includes torn-down installs' spend from the spend ledger
# (tests/fanout/spendledger.py), which `down` writes and the meter forgets.
acct_over() {
  [ -n "${ACCT_STOP:-}" ] && [ "${STUB:-}" != 1 ] || return 1
  local a; a=$(timeout 110 python3 tests/fanout/acctcost.py "$(date -u +%FT00:00:00Z)" 2>/dev/null | head -1 | jq -r '.usd // empty' 2>/dev/null)
  echo "account today: \$${a:-unknown}" | ts >>"$L/spend.log"
  [ -n "$a" ] && python3 -c 'import sys; sys.exit(0 if float(sys.argv[1]) > float(sys.argv[2]) else 1)' "$a" "$ACCT_STOP" &&
    mark "STOP: account \$$a today (stop \$$ACCT_STOP)"
}
over() { [ "$1" = unknown ] || python3 -c 'import sys; sys.exit(0 if float(sys.argv[1]) > float(sys.argv[2]) else 1)' "$1" "$STOP"; }
# The salvage (the chain's `onexit`) can run: SALVAGE_S set, none run yet, the child restored, and the step (`s`)
# neither `halfcheck` nor `after`. It starts SALVAGE_MARGIN (8) dollars under STOP, so its halfcheck (about $5 to $8
# at USD_PER_M=171, the lead's ruling, 2026-12-14) fits under the stop: `early` is a read past that once it can run.
salvageable() {
  [ -n "${SALVAGE_S:-}" ] && [ ! -f "$K/row/salvage.done" ] && [ "${s:-}" != halfcheck ] && [ "${s:-}" != after ] &&
    grep -q '"split":{"dropped"' "$K/row/cal.jsonl" 2>/dev/null
}
salvage_at() { python3 -c 'import sys; print(round(float(sys.argv[1]) - float(sys.argv[2]), 2))' "$STOP" "${SALVAGE_MARGIN:-8}"; }
early() { [ "$1" != unknown ] && salvageable && python3 -c 'import sys; sys.exit(0 if float(sys.argv[1]) > float(sys.argv[2]) else 1)' "$1" "$(salvage_at)"; }
step_max() {
  local o; o=$(echo ",${STEP_MAX:-}," | grep -o ",$1=[0-9]*," | tr -dc 0-9); [ -n "$o" ] && { echo "$o"; return; }
  case $1 in
    build) echo 3000 ;; sites) echo 3600 ;; seedrows) echo 5400 ;; users) echo 5400 ;; cal) echo 2400 ;; split) echo 8400 ;; idle) echo 2700 ;;
    scale) echo 30000 ;; nets) echo 10800 ;;
    stub-hang) echo "${STUB_STEP_MAX:-3600}" ;; *) echo 1800 ;;
  esac
}
killtree() { local c; for c in $(pgrep -P "$1"); do killtree "$c"; done; kill -KILL "$1" 2>/dev/null; }
node_row() { node tests/m7/wp4/row.mjs "$1" >"$L/$1.log" 2>&1; local rc=$?; tail -n 1 "$K/row/bf62.jsonl" | cut -c1-3000 | scrub; return $rc; }

step=${1:-}
case "$step" in
prep)
  # Keys, tokens, the 70 formats the sixth run enabled (32.48 and 32.54 among them), and the meter's start.
  [ -f "$K/start.iso" ] && { echo "$K already prepared"; exit 0; }
  # Before any spend: no driver hides an import under a local (run 8's `let seed` sent 70% of its load to issue NaN).
  node --test tests/m7/wp4/shadow.test.mjs >"$L/shadow.log" 2>&1 || { echo "shadow test failed"; tail -n 20 "$L/shadow.log"; exit 1; }
  ( cd "$K" && umask 077 && for k in customer release; do
      openssl genpkey -algorithm ed25519 -out $k.key 2>/dev/null && openssl pkey -in $k.key -pubout -out $k.pub || exit 1
    done
    openssl rand -hex 32 | tr -d '\n' >bed.token && openssl rand -hex 32 | tr -d '\n' >tools.token ) || exit 1
  # formats.txt: the edge's FORMATS_ENABLED, the sixth run's 70 formats.
  cp tests/m7/wp4/formats.txt "$K/formats.txt" || exit 1
  date -u +%FT%TZ >"$K/start.iso"; git rev-parse --short=8 HEAD >"$K/tag"
  echo "prepared from $(cat "$K/tag"), $(tr ',' '\n' <"$K/formats.txt" | wc -l) formats, start $(cat "$K/start.iso")"
  ;;
build)
  sudo -n docker build -q -t "$P-gitshard:$(tag)" containers/git >"$L/docker.log" 2>&1 & d=$!
  cargo build -q --release -p graftyard >"$L/cli.log" 2>&1 || { echo "cli build failed"; tail -n 20 "$L/cli.log"; exit 1; }
  (cd workers/site && worker-build --release --features test-faults) >"$L/site-build.log" 2>&1 || { echo "site build failed"; tail -n 20 "$L/site-build.log"; exit 1; }
  wait $d || { echo "image build failed"; tail -n 20 "$L/docker.log"; exit 1; }
  # The digest this head's image has (its local id is its manifest digest), which `imagecheck` holds the shards to.
  sudo -n docker image inspect --format '{{.Id}}' "$P-gitshard:$(tag)" >"$K/built.digest" || exit 1
  echo "built $(tag): cli, site (test-faults), $P-gitshard"
  ;;
push)
  (cd tests/m0 && twice timeout 900 sudo -n -E env "PATH=$PATH" "HOME=$HOME" npx wrangler containers push "$P-gitshard:$(tag)") >"$L/push.log" 2>&1 || { tail -n 5 "$L/push.log" | scrub; exit 1; }
  dg=$(grep -o 'sha256:[0-9a-f]*' "$L/push.log" | tail -1); [ -n "$dg" ] || { echo "no digest"; exit 1; }
  echo "registry.cloudflare.com/$CLOUDFLARE_ACCOUNT_ID/$P-gitshard@$dg" >"$K/image"; echo "pushed ${dg:0:20}"
  ;;
init)
  (cd "$K" && "$G" --config install.toml init --account "$CLOUDFLARE_ACCOUNT_ID" --zone "git-${P#graft-}.example" --customer-key customer.pub) 2>&1 | scrub | tail -n 3
  [ -f "$K/install.toml" ]
  ;;
sites)
  # Site a alone first (it is then site 0), then b and c, each tried three times 70 s apart.
  for s in a:enam b:weur c:apac; do
    n=${s%%:*}; r=${s##*:}; e=1
    for try in 1 2 3; do
      timeout 900 "$G" --config "$K/install.toml" sites add --script "$P-site-$n" --region "$r" --bundle workers/site/build --image "$(cat "$K/image")" >"$L/sites-$n-$try.log" 2>&1; e=$?
      echo "site $n try $try exit $e"; [ $e = 0 ] && break; tail -n 3 "$L/sites-$n-$try.log" | scrub | cut -c1-300; sleep 70
    done
    [ $e = 0 ] || exit 1
  done
  ;;
appsinit)
  api "/workers/scripts/$P-site-c/settings" | jq -r '.result.bindings[] | select(.name=="GRAFTYARD_SITES") | .text' >"$K/sites.json"
  [ "$(jq length "$K/sites.json")" = 3 ] || { echo "sites.json does not hold three sites"; exit 1; }
  "$G" --config "$K/install.toml" apps init --host "$P-edge.$SUB.workers.dev" --store "$(store)" --secret-prefix "$P-" --out "$K/apps" 2>&1 | scrub | tail -n 2
  [ -f "$K/apps/apps-claims.request.json" ]
  ;;
siteday)
  twice timeout 900 node workers/site/deploy.mjs "$K/sites.json" --skip-build --anchor "$K/install.toml" --image "$(cat "$K/image")" --ssh-off --test-faults \
    --insights "$(store)/$P-INSIGHTS_APP_KEY_A" --edge-origin "$GRAFT_EDGE" --var GRAFTYARD_SPLIT_KEEP=1 --var GRAFTYARD_LAST_PUSH=1 \
    ${SHARD_INSTANCE:+--var "SHARD_INSTANCE=$SHARD_INSTANCE"} >"$L/siteday.log" 2>&1; e=$?
  tail -n 3 "$L/siteday.log" | scrub | cut -c1-250; [ $e = 0 ] || exit $e
  # F334's calibration row (`tests/m7/results/f334-front-plan.md`): FRONTS=1 deploys each site's `<site>-front` script
  # in the same site day, before the edge binds them (`genesis` and `ops` pass `--fronts`), at FRONT_WINDOW_MS if set.
  if [ -n "${FRONTS:-}" ]; then
    twice timeout 900 node workers/groupfront/deploy.mjs "$K/sites.json" --test-faults ${FRONT_WINDOW_MS:+--var "FRONT_WINDOW_MS=$FRONT_WINDOW_MS"} \
      >"$L/fronts.log" 2>&1 || { tail -n 5 "$L/fronts.log" | scrub; exit 1; }
    echo "fronts deployed: $(jq -r '[.[] | select(.link.https == null) | .script + "-front"] | join(" ")' "$K/sites.json")"
  fi
  ;;
genesis)
  (cd "$K" && "$G" --config install.toml genesis --out genesis.unsigned --release-key release.pub --offline-keys && "$G" sign genesis.unsigned --out genesis.signed --key customer.key) 2>&1 | tail -n 2 || exit 1
  twice timeout 900 node tests/m1/integ/deploy-edge.mjs "$K/sites.json" "$P-edge" --test-faults ${FRONTS:+--fronts} --anchor "$K/install.toml" --var "FORMATS_ENABLED=$(cat "$K/formats.txt")" ${EDGE_VARS:+$EDGE_VARS} >"$L/edge.log" 2>&1 || { tail -n 5 "$L/edge.log" | scrub; exit 1; }
  echo "edge deployed"
  ;;
install)
  # `install` goes on to precreate shards, which this row does not want (bed.mjs creates them on first use): it is
  # stopped once the genesis committed.
  (cd tests/m0 && twice putsecret "$K/bed.token" BED_TOKEN --name "$P-edge") >"$L/bedtoken.log" 2>&1 || { echo "BED_TOKEN not set"; tail -n 5 "$L/bedtoken.log" | scrub; exit 1; }
  sleep 15
  edgecheck || exit 1
  # F334 row (3)'s first try: the genesis POST answered an empty 404 that the edge never logged, and the same commit
  # installed at once on the next try. One more try on that answer only; the edge takes a repeated genesis as its own
  # (`graftyard install` reads a 409 with this digest as installed).
  for try in 1 2; do
    "$G" --config "$K/install.toml" install --genesis "$K/genesis.signed" --edge "$GRAFT_EDGE" >"$L/install.log" 2>&1 & pid=$!
    for _ in $(seq 120); do grep -qE "^(already )?installed" "$L/install.log" && break; kill -0 $pid 2>/dev/null || break; sleep 5; done
    killtree $pid; wait $pid 2>/dev/null
    [ $try = 1 ] && grep -q "refused by the edge: HTTP 404 : $" "$L/install.log" || break
    echo "install: empty 404 from the edge; one more try in 20 s"; sleep 20
  done
  head -n 1 "$L/install.log" | scrub; grep -qE "^(already )?installed" "$L/install.log"
  ;;
apps)
  out=$(node tests/m7/wp4/bed.mjs "$GRAFT_EDGE" "$K/bed.token" file "$K/apps/apps-claims.request.json" 2>&1); e=$?; echo "$out" | cut -c1-200
  [ $e = 0 ] || exit 1
  ids=$(echo "$out" | grep -oE '"App":[0-9]+' | grep -oE '[0-9]+' | paste -sd,); [ "$(echo "$ids" | tr ',' '\n' | wc -l)" = 2 ] || { echo "no two App ids"; exit 1; }
  "$G" --config "$K/install.toml" apps init --app-ids "$ids" --out "$K/apps" 2>&1 | tail -n 1 | cut -c1-200
  echo "graftyard-mcp ${ids%,*} graftyard-insights ${ids#*,}" >"$K/app-ids"
  node tests/m7/wp4/bed.mjs "$GRAFT_EDGE" "$K/bed.token" file "$K/apps/apps-register.request.json" 2>&1 | cut -c1-160
  ;;
tools)
  SITES=$K/sites.json GENESIS=tests/m1/wp7/genesis.json EDGES=$P-tools-edge twice node tests/m1/wp7/deploy-edge.mjs >"$L/toolsedge.log" 2>&1 || { tail -n 5 "$L/toolsedge.log" | scrub; exit 1; }
  (cd tests/m1/wp7/.gen && twice putsecret "$K/tools.token" TOKEN -c "$P-tools-edge.jsonc") >"$L/toolstoken.log" 2>&1 || { echo "tools TOKEN not set"; tail -n 5 "$L/toolstoken.log" | scrub; exit 1; }
  # Every Cloudflare call in setup runs under `twice` and fails the step on its own exit code: graft-m7full10's upload went through and the API then answered "This Worker does
  # not exist on your account" (10007) for the same script.
  (cd tests/m7/wp4/hooksink && twice wrangler deploy -c wrangler.json --name "$P-hooksink") >"$L/hooksink.log" 2>&1 || { tail -n 5 "$L/hooksink.log" | scrub; exit 1; }
  echo "tools edge and hook sink deployed"
  ;;
mint)
  ( cd "$K" && umask 077 && "$G" --config install.toml mint-key rotate --kid 1 --secret-out mint.secret --out mint-key.request.json ) 2>&1 | tail -n 1 | cut -c1-150
  jq -n --rawfile v "$K/mint.secret" --arg n "$P-mint-wrap-key" '[{"name":$n,"value":($v|rtrimstr("\n")),"scopes":["workers"]}]' |
    api "/secrets_store/stores/$(store)/secrets" -X POST -H "content-type: application/json" --data @- | jq -c '{success, errors}'
  shred -u "$K/mint.secret"
  # `mint-key rotate` writes an array of requests now (graft-m8scale's first Part 1 chain wrapped it again and sent
  # none); an older CLI wrote one object.
  node tests/m7/wp4/bed.mjs "$GRAFT_EDGE" "$K/bed.token" file <(jq 'if type == "array" then . else [.] end' "$K/mint-key.request.json") 2>&1 | cut -c1-150
  ;;
ops)
  twice node workers/ops/deploy.mjs "$P-ops" "$(store)" "$P-mint-wrap-key" >"$L/ops.log" 2>&1 || { tail -n 5 "$L/ops.log" | scrub; exit 1; }
  twice timeout 900 node tests/m1/integ/deploy-edge.mjs "$K/sites.json" "$P-edge" --test-faults ${FRONTS:+--fronts} --anchor "$K/install.toml" --genesis-signed "$K/genesis.signed" --ops "$P-ops" --var "FORMATS_ENABLED=$(cat "$K/formats.txt")" ${EDGE_VARS:+$EDGE_VARS} >"$L/edge-ops.log" 2>&1 || { tail -n 5 "$L/edge-ops.log" | scrub; exit 1; }
  edgecheck || exit 1
  echo "ops and the edge with --ops deployed"
  ;;
seed) node tests/m7/wp4/seed.mjs "$GRAFT_EDGE" "$K/bed.token" "$K/row" "$SINK" "$K/app-ids" "$K/apps/apps-register.request.json" >"$L/seed.log" 2>&1; e=$?; tail -n 2 "$L/seed.log" | scrub | cut -c1-250; exit $e ;;
# LR-6's networks (`tests/m8/wp6/nets.mjs`): NETS_N in all, the write repository, the linux monorepo from LINUX_BARE
# by LINUX_PLAN, and git/git networks from GIT_BARE. Resumable.
nets) node tests/m8/wp6/nets.mjs "$GRAFT_EDGE" "$K/bed.token" "$K/row" "${NETS_N:-100}" "$LINUX_BARE" "$LINUX_PLAN" "$GIT_BARE" >"$L/nets.log" 2>&1; e=$?
  tail -n 3 "$L/nets.log" | scrub | cut -c1-250; exit $e ;;
# K15's cold start (`tests/m8/wp6/cold.mjs`): each read network's first fetch after the `users` step, one at a time.
# A failed fetch is recorded, not a stop: the load measures the rest.
cold) node tests/m8/wp6/cold.mjs "$GRAFT_EDGE" "$K/row" 2>&1 | tail -n 1 | scrub | cut -c1-300; exit 0 ;;
pre1) for x in a1 a2 a3; do node tests/m7/wp4/push.mjs "$GRAFT_EDGE" "$K/row" $x pre1 || exit 1; done 2>&1 | tail -n 3 | cut -c1-250 ;;
seedrows) node tests/m7/wp4/seedrows.mjs "${SEED_TARGET:-400000000}" >"$L/seedrows.log" 2>&1; e=$?; tail -n 2 "$L/seedrows.log" | scrub | cut -c1-250; exit $e ;;
# BF-62's pre-load placement gate (`tests/m7/wp4/placement.mjs`; the lead's ruling, 2026-12-14): a site whose
# seedrows batch p50 is over 15% above the fastest site's, when it is the group's home or leader, hands both to the
# fastest site by the planned move, or a SLOW-SITE mark says why not; it never fails the row.
placement) MARKS=$L/marks.log node tests/m7/wp4/placement.mjs >"$L/placement.log" 2>&1; tail -n 1 "$L/placement.log" | scrub | cut -c1-300 ;;
before|after|idle|write) MARKS=$L/marks.log node_row "$step" ;;
# BF-62's full row: the unloaded slim after `load`, with its idle-pace warning, then `MetaHalf` over every moved row.
slim|halfcheck) MARKS=$L/marks.log node_row "$step" ;;
follow)
  # BF-62's feed follower (`row.mjs follow`, the lead's ruling, 2026-12-09): started after `before`, it polls the
  # pre-split cursor every 10 minutes, apart from the chain, until `after` stops it; `down` stops it on any other exit.
  rm -f "$K/row/follow.stop"
  MARKS=$L/marks.log setsid node tests/m7/wp4/row.mjs follow >"$L/follow.log" 2>&1 </dev/null & echo $! >"$K/row/follow.pid"
  sleep 20; kill -0 "$(cat "$K/row/follow.pid")" 2>/dev/null || { echo "follower died"; tail -n 3 "$L/follow.log" | scrub; exit 1; }
  grep '"poll"' "$K/row/bf62.jsonl" | tail -n 1 | scrub | cut -c1-300
  ;;
split) MAX_MIN=120 node_row split ;;
users)
  # The calibration's users (`tests/m7/wp4/load/users.mjs`): CAL_USERS joined to m7w/bf62, CAL_PAR at once. Resumable.
  # Each voter's sheds by gate (`shedBy`) before and after, so the seed's own 503s name their cap and member, and its
  # rows written by statement (`rowsBy`, F334), so the step's do_rows divides by joins.
  shedby() { CHAIN=repo:$(jq -r .repo "$K/row/seed.json") node --input-type=module -e '
    const { statuses, voter } = await import(process.cwd() + "/tests/m7/wp4/lib.mjs");
    for (const s of await statuses(process.env.CHAIN)) {
      const st = (await voter(process.env.CHAIN, s.site, "/stats?summary=1", undefined, 15_000).catch(() => ({ v: {} }))).v ?? {};
      console.log(JSON.stringify({ tag: process.argv[1], site: s.site, role: s.role ?? null, shedReads: st.shedReads ?? null, shedBy: st.shedBy ?? null, rowsBy: st.rowsBy ?? null }));
    }' "$1" >>"$K/row/shedby.jsonl" 2>>"$L/shedby.log" || true; }
  shedby users-before
  trap 'shedby users-after' EXIT
  PAR=${CAL_PAR:-8} node tests/m7/wp4/load/users.mjs "$GRAFT_EDGE" "$K/bed.token" "$K/row" "$(jq -r .name "$K/row/seed.json")" "$K/row/m7w.pat" "${CAL_USERS:-960}" >"$L/users.log" 2>&1 ||
    { tail -n 5 "$L/users.log" | scrub; exit 1; }
  tail -n 1 "$L/users.log"
  ;;
cal)
  # BF-62's calibration (`tests/m7/results/m7-wp4-bf62.md`, "Calibration row"; the lead's GO, 2026-12-06): the Worker
  # load client (`tests/m7/wp4/load/`) as `$P-load`, with the `users` step's users, then BF-62's mix at
  # CAL_STEPS. Its stop, CAL_STOP_LOAD dollars, is on the prefix's total since the row's start: before the load it drops
  # steps from the top that would not fit (`plan.mjs` `fitSteps`), and during it stops the load there. The chain's STOP
  # still holds. 960 users over 240 clients keep each user at 39.4 writes a minute at 300/s with deleteMerged's 2.10 writes
  # a command, under the driver's 50 and DEMOTE_PER_MIN's 60; 720 (52.5 a minute) is refused before any load.
  # One directory for both: deploy writes load.token there and run reads it (the rerun's cal died on two).
  D=$K/row
  twice node tests/m7/wp4/load/drive.mjs deploy "$P" "$D" >"$L/load-deploy.log" 2>&1 || { tail -n 5 "$L/load-deploy.log" | scrub; exit 1; }
  main=$(curl -s -m 60 -H "authorization: token $(cat "$K/row/m7w.pat")" -H "user-agent: graftyard-bf62cal" "$GRAFT_EDGE/api/v3/repos/$(jq -r .name "$K/row/seed.json")/git/ref/heads/main" | jq -r .object.sha)
  [ ${#main} = 40 ] || { echo "no main: $main"; exit 1; }
  LOAD=$LOAD_URL EDGE=$GRAFT_EDGE REPO=$(jq -r .name "$K/row/seed.json") MAIN=$main USERS=$K/row/users.json \
    N=${CAL_N:-240} STEPS=${CAL_STEPS:-50:45,100:45,200:45,300:30} MAX_IN_FLIGHT=${CAL_IN_FLIGHT:-12} ISSUES=196 FIRST_ISSUE=4 \
    STOP_LOAD=${CAL_STOP_LOAD:-7} CHAIN=repo:$(jq -r .repo "$K/row/seed.json") ABORT_AFTER_MIN=${ABORT_AFTER_MIN:-} MARKS=$L/marks.log \
    node tests/m7/wp4/load/drive.mjs run "$D" >"$L/cal.log" 2>&1; e=$?
  grep -E '"(step|refused|earlyAbort|summary)"' "$D/cal.jsonl" | scrub | cut -c1-2500; exit $e
  ;;
scale)
  # M8-WP6's LR-6 load (`tests/m8/results/m8-wp6-plan.md`, Part 1 and Part 2): the `cal` step's Worker load client and
  # users at the scale mix (`plan.mjs` `scaleKind`, cost.py's workload per thousand requests), SCALE_STEPS in requests a
  # second (Part 1: 300 developers at 3x peak, 26/s for 2 h; Part 2: 2,000 at 3x, 180/s for 6 h). WEB is graft-front's
  # origin for the web pages. Its stop, SCALE_STOP dollars on the prefix since the row's start, sits under the chain's
  # STOP so the drain and teardown fit, and is priced at SCALE_USD_PER_M (Part 1 measures it).
  D=$K/row
  twice node tests/m7/wp4/load/drive.mjs deploy "$P" "$D" >"$L/load-deploy.log" 2>&1 || { tail -n 5 "$L/load-deploy.log" | scrub; exit 1; }
  main=$(curl -s -m 60 -H "authorization: token $(cat "$K/row/m7w.pat")" -H "user-agent: graftyard-scale" "$GRAFT_EDGE/api/v3/repos/$(jq -r .name "$K/row/seed.json")/git/ref/heads/main" | jq -r .object.sha)
  [ ${#main} = 40 ] || { echo "no main: $main"; exit 1; }
  # Part 2: the `nets` step's networks, the write repository's main as read now, and MERGES (one comment slot a merge).
  nets=""
  if [ -s "$K/row/nets.json" ]; then nets=$D/nets.run.json; jq --arg m "$main" '.[0].main = $m' "$K/row/nets.json" >"$nets" || exit 1; fi
  NETS=$nets MERGES=${SCALE_MERGES:-} \
  LOAD=$LOAD_URL EDGE=$GRAFT_EDGE WEB=${WEB:-} REPO=$(jq -r .name "$K/row/seed.json") MAIN=$main USERS=$K/row/users.json MIX=scale \
    N=${CAL_N:-240} STEPS=${SCALE_STEPS:-26:7200} MAX_IN_FLIGHT=${CAL_IN_FLIGHT:-12} ISSUES=196 FIRST_ISSUE=4 ISSUE_CAP=0 \
    STOP_LOAD=${SCALE_STOP:-13} USD_PER_M=${SCALE_USD_PER_M:-20} CHAIN=repo:$(jq -r .repo "$K/row/seed.json") \
    ABORT_AFTER_MIN=${ABORT_AFTER_MIN:-} MARKS=$L/marks.log FLUSH_S=${FLUSH_S:-120} \
    node tests/m7/wp4/load/drive.mjs run "$D" >"$L/scale.log" 2>&1; e=$?
  grep -E '"(step|refused|earlyAbort|summary)"' "$D/cal.jsonl" | scrub | cut -c1-2500; exit $e
  ;;
load)
  # BF-62's full row (the lead's GO and the operator's $130 stop, 2026-12-09): the `cal` step's Worker load client and
  # users at LOAD_RATE (50) a second, with no `splitAt` and no `force`, so the leader crosses `SPLIT_AT` on its own;
  # the load holds through `MetaSplit`, the seed and the child's restore, and stops AFTER_MIN (5) after `MetaDropped`
  # (`drive.mjs` UNTIL=dropped). LOAD_S (10800, the plan's 2.4 h and a quarter) bounds it; a load that ends without `MetaDropped` exits 9. Its stop,
  # LOAD_STOP dollars on the prefix since the row's start, is below the chain's STOP so the drain and teardown fit.
  # ABORT_AFTER_MIN (the BF-62 rerun's 10): that far into the load `drive.mjs` judges the early abort (`plan.mjs`
  # `earlyAbort`), and on a failing load stops the clients and exits 10, so the chain tears down. From then on each watch
  # judges the rolling guard over the last 10 minutes (`plan.mjs` `rollingGuard`: leader changes, answered share, a
  # Confirm step-down with slow confirms, `PATCH git/refs` p50) and stops the same way. Each watch also keeps every
  # leader entry's storage confirm with its size in $K/row/entry-confirms.jsonl.
  D=$K/row
  twice node tests/m7/wp4/load/drive.mjs deploy "$P" "$D" >"$L/load-deploy.log" 2>&1 || { tail -n 5 "$L/load-deploy.log" | scrub; exit 1; }
  main=$(curl -s -m 60 -H "authorization: token $(cat "$K/row/m7w.pat")" -H "user-agent: graftyard-bf62cal" "$GRAFT_EDGE/api/v3/repos/$(jq -r .name "$K/row/seed.json")/git/ref/heads/main" | jq -r .object.sha)
  [ ${#main} = 40 ] || { echo "no main: $main"; exit 1; }
  LOAD=$LOAD_URL EDGE=$GRAFT_EDGE REPO=$(jq -r .name "$K/row/seed.json") MAIN=$main USERS=$K/row/users.json \
    N=${CAL_N:-240} STEPS=${LOAD_RATE:-50}:${LOAD_S:-10800} MAX_IN_FLIGHT=${CAL_IN_FLIGHT:-12} ISSUES=196 FIRST_ISSUE=4 \
    STOP_LOAD=${LOAD_STOP:-115} USD_PER_M=${USD_PER_M:-101} CHAIN=repo:$(jq -r .repo "$K/row/seed.json") \
    UNTIL=dropped AFTER_MIN=${AFTER_MIN:-5} STAGE_PAGE=${STAGE_PAGE:-load=50,restore=89} MARKS=$L/marks.log FLUSH_S=${FLUSH_S:-300} \
    ABORT_AFTER_MIN=${ABORT_AFTER_MIN:-} node tests/m7/wp4/load/drive.mjs run "$D" >"$L/load.log" 2>&1; e=$?
  grep -E '"(split|untilStop|untilFailed|earlyAbort|guard|page|step|refused|summary)"' "$D/cal.jsonl" | scrub | cut -c1-2500; exit $e
  ;;
imagecheck)
  # Before `cal` (the lead's GO for the fourth calibration row): the shard image that runs is the one `build` made from
  # this head, so it carries snapshotNamed. The digest `build` recorded, the one `push` pinned in $K/image (what the site
  # day deployed), and every git shard instance's under the prefix must be one (the prefix is fresh, so each instance
  # was started by this row; a sleeping one still names its image), and at least one must exist; else the step fails
  # and the chain tears down.
  built=$(cat "$K/built.digest"); pinned=$(cat "$K/image"); pinned=${pinned##*@}
  echo "built  $built"; echo "pinned $pinned"
  n=0; bad=0
  for a in $(api /containers/applications | jq -r --arg p "$P-site-" '.result[]? | select(.name | startswith($p)) | .id'); do
    while read -r name img; do
      n=$((n + 1)); echo "instance $name ${img##*@}"; [ "${img##*@}" = "$built" ] || bad=$((bad + 1))
      # SHARD_INSTANCE=standard-4 runs 4 vCPU; a shard on another size counts as wrong too.
      [ "${SHARD_INSTANCE:-}" != standard-4 ] || [ "${name##*vcpu=}" = 4 ] || bad=$((bad + 1))
    done < <(api "/containers/applications/$a/instances?per_page=1000" | jq -r '.result.instances[]? | "\(.name)/\(.status.state)/vcpu=\(.configuration.vcpu) \(.image)"')
  done
  echo "instances $n, on another image or size $bad"
  [ ${#built} = 71 ] && [ "$built" = "$pinned" ] && [ $n -gt 0 ] && [ $bad = 0 ] || { echo "image check failed"; exit 1; }
  ;;
voters)
  # Each voter's `/audit` dup rows (`tests/frontbed/check.mjs`) and its leaderships' phases (`leadPhases`, F361), read
  # while the members still stand: `down` runs this first.
  CHAIN=repo:$(jq -r .repo "$K/row/seed.json") timeout 600 node --input-type=module -e '
    const { voter } = await import(process.cwd() + "/tests/m7/wp4/lib.mjs");
    for (const s of [0, 1, 2]) {
      const a = await voter(process.env.CHAIN, s, "/audit", undefined, 120_000).then((r) => r.v, (e) => ({ error: String(e).slice(0, 160) }));
      const st = await voter(process.env.CHAIN, s, "/status", undefined, 15_000).then((r) => r.v, (e) => ({ error: String(e).slice(0, 160) }));
      console.log(JSON.stringify({ site: s, at: new Date().toISOString(), dup: a?.dupRows ? a.dupRows.length : null, auditError: a?.dupRows ? undefined : JSON.stringify(a).slice(0, 160),
        role: st?.role ?? null, term: st?.term ?? null, leadPhases: st?.leadPhases ?? null }));
    }' >>"$K/row/voters.jsonl" 2>>"$L/voters.log"; e=$?
  tail -n 3 "$K/row/voters.jsonl" | jq -c '{site, dup, role, term, phases: (.leadPhases // [] | length)}'; exit $e ;;
f310) node tests/m7/wp4/f310.mjs 3 >"$L/f310.log" 2>&1; e=$?; tail -n 14 "$L/f310.log" | scrub | cut -c1-160; exit $e ;;
logs)
  # Every script's Workers Logs since the row started (LOG_FROM), before anything is deleted.
  mkdir -p "$L/logs"; to=$(date -u +%FT%TZ); from=${LOG_FROM:-$(cat "$K/start.iso" 2>/dev/null || date -u -d "-45 min" +%FT%TZ)}
  for s in edge site-a site-b site-c; do timeout 600 python3 tests/m7/wp4/logs.py "$from" "$to" "$P-$s" "$L/logs/$s.jsonl" & done
  # FRONTS=1: each front's `frontBatch` and `frontOutcomes` lines, 10 s at a time from the load's start so the cap of
  # 2,000 a query keeps every one at 50/s.
  cf=$(grep -m1 '"start"' "$K/row/cal.jsonl" 2>/dev/null | jq -r .at); cf=${cf:-$from}
  if [ -n "${FRONTS:-}" ]; then
    for s in site-a-front site-b-front site-c-front; do
      timeout 900 python3 tests/m7/wp4/logs.py "$cf" "$to" "$P-$s" "$L/logs/$s.jsonl" 10000 &
    done
    # The edge's `frontAck` lines a second at a time (about 400 events a second at 50/s), for `transfers.py`'s (a):
    # the minute pull above caps at 2,000 and kept no event from the 26 s after an election (the term-5 row).
    # Capped at EDGE_LOAD_S (300) from the load's start: the rerun of BF-62's full row pulled 38 minutes of it a second
    # at a time, still going after 8 minutes while the install billed.
    ce=$(python3 -c 'import sys,datetime as d; a=d.datetime.fromisoformat(sys.argv[1].replace("Z","+00:00")); b=d.datetime.fromisoformat(sys.argv[2].replace("Z","+00:00")); print(min(b, a+d.timedelta(seconds=float(sys.argv[3]))).strftime("%Y-%m-%dT%H:%M:%SZ"))' "$cf" "$to" "${EDGE_LOAD_S:-300}")
    timeout 600 python3 tests/m7/wp4/logs.py "$cf" "$ce" "$P-edge" "$L/logs/edge-load.jsonl" 1000 &
  fi
  # F361's rerun: the sites' lines again from the load's start, 10 s at a time, so a minute at 50/s past the cap of
  # 2,000 a query loses none of them.
  for s in site-a site-b site-c; do
    timeout 1200 python3 tests/m7/wp4/logs.py "$cf" "$to" "$P-$s" "$L/logs/load-$s.jsonl" 10000 &
  done
  # The shards' /validate events alone, 10 s at a time, so the cap of 2,000 a query keeps every one (`valsteps.py`).
  for s in site-a site-b site-c; do
    timeout 900 python3 tests/m7/wp4/logs.py "$from" "$to" "$P-$s" "$L/logs/validate-$s.jsonl" 10000 /validate &
  done
  # Durable Object usage by class and minute, and the costliest objects (F334's row (5)): the account's metrics drop a
  # namespace's rows once `down` deletes it.
  timeout 300 python3 tests/m7/wp4/docost.py "$from" "$to" "$P-" "$L/docost.jsonl" >"$L/docost.txt" 2>&1 &
  wait
  ;;
down)
  # Logs, the last spend read (the prefix meter drops deleted applications), then deploy/install/README.md's order:
  # shards (teardown.py --sweep), queue consumers, scripts (force), container applications, buckets (multipart
  # uploads aborted, emptied, deleted), queues, the prefix's secrets, Durable Object namespaces, the image; then a
  # read-back of every kind. Every call has a timeout (a queue delete with none hung 4 minutes in the sixth run).
  mark "down: start"
  # The feed follower, if the chain left it running.
  [ -f "$K/row/follow.pid" ] && kill -- -"$(cat "$K/row/follow.pid")" 2>/dev/null && echo "follower stopped"
  [ -f "$K/row/seed.json" ] && { bash "$0" voters || echo "voters exit $?"; }
  # The shard containers first: they bill while idle, and neither the logs nor the voters need them (the rerun of
  # BF-62's full row idled 15 of them for 8 minutes, about $5, behind the logs save). The sweep goes through the bed
  # edge, which stays until the scripts go below, after the logs.
  INSTALL=$P GRAFT_EDGE=$GRAFT_EDGE BED_TOKEN_FILE=$K/bed.token timeout 600 python3 tests/fanout/teardown.py --sweep 2>&1 | tail -n 3
  echo "sweep exit ${PIPESTATUS[0]}"
  bash "$0" logs; echo "last read before teardown: \$$(spend)"
  # The prefix's spend by script and application, while the meter still names them (M8-WP6's line-by-line bill).
  [ "${STUB:-}" = 1 ] || [ ! -f "$K/start.iso" ] || BY=1 PREFIX=$P- timeout 110 python3 tests/fanout/acctcost.py "$(cat "$K/start.iso")" 2>/dev/null |
    grep '^{"by"' >>"$K/row/by.jsonl" || echo "by-component read failed"
  # The meter forgets the prefix once it is deleted, its past included: the ledger keeps its spend for costok.sh's and
  # ACCT_STOP's account reads (acctcost.py adds it back), from the readings above.
  [ "${STUB:-}" = 1 ] || [ ! -f "$K/row/spend.jsonl" ] || timeout 60 python3 tests/fanout/spendledger.py put "$P-" "$K/row/spend.jsonl" ||
    echo "spend ledger write failed"
  queues() { api "/queues?per_page=1000" | jq -r --arg p "$P-" '.result[]? | select(.queue_name | startswith($p)) | .queue_id'; }
  for q in $(queues); do for c in $(api "/queues/$q/consumers" | jq -r '.result[]?.consumer_id'); do
    echo "consumer $c: $(api "/queues/$q/consumers/$c" -X DELETE | jq -c .success)"; done; done
  for s in $(api /workers/scripts | jq -r --arg p "$P-" '.result[]?.id | select(startswith($p))'); do
    echo "script $s: $(api "/workers/scripts/$s?force=true" -X DELETE | jq -c .success)"; done
  for a in $(api /containers/applications | jq -r --arg p "$P-" '.result[]? | select(.name | startswith($p)) | .id'); do
    echo "container app $a: $(api "/containers/applications/$a" -X DELETE | jq -c .success)"; done
  bk=$(api "/r2/buckets?per_page=1000" | jq -r --arg p "$P-" '.result.buckets[]? | select(.name | startswith($p)) | .name')
  if [ -n "$bk" ]; then
    AWS_ACCESS_KEY_ID=$(api /tokens/verify | jq -r '.result.id // empty'); [ -n "$AWS_ACCESS_KEY_ID" ] ||
      AWS_ACCESS_KEY_ID=$(curl -s -m 30 -H "Authorization: Bearer $CLOUDFLARE_API_TOKEN" https://api.cloudflare.com/client/v4/user/tokens/verify | jq -r .result.id)
    export AWS_ACCESS_KEY_ID AWS_SECRET_ACCESS_KEY=$(printf %s "$CLOUDFLARE_API_TOKEN" | sha256sum | cut -d' ' -f1) AWS_DEFAULT_REGION=auto
    ep=https://$CLOUDFLARE_ACCOUNT_ID.r2.cloudflarestorage.com
    for b in $bk; do
      timeout 60 aws s3api list-multipart-uploads --endpoint-url "$ep" --bucket "$b" --output json 2>/dev/null | jq -r '.Uploads[]? | "\(.Key)\t\(.UploadId)"' |
        while IFS=$'\t' read -r k u; do timeout 60 aws s3api abort-multipart-upload --endpoint-url "$ep" --bucket "$b" --key "$k" --upload-id "$u" && echo "$b: aborted an upload"; done
      echo "$b: $(R2_ACCOUNT=$CLOUDFLARE_ACCOUNT_ID R2_TOKEN_VAR=CLOUDFLARE_API_TOKEN timeout 600 python3 tests/m5/vaulthosted/r2.py "$b" empty | tail -1)"
      echo "$b: $(R2_ACCOUNT=$CLOUDFLARE_ACCOUNT_ID R2_TOKEN_VAR=CLOUDFLARE_API_TOKEN timeout 60 python3 tests/m5/vaulthosted/r2.py "$b" bucket-delete | tail -1)"
    done
  fi
  for q in $(queues); do echo "queue $q: $(api "/queues/$q" -m 25 -X DELETE | jq -c .success)"; done
  st=$(store)
  for id in $(api "/secrets_store/stores/$st/secrets?per_page=100" | jq -r --arg p "$P-" '.result[]? | select(.name | startswith($p)) | .id'); do
    echo "secret $id: $(api "/secrets_store/stores/$st/secrets/$id" -m 15 -X DELETE | jq -c .success)"; done
  for n in $(api "/workers/durable_objects/namespaces?per_page=1000" | jq -r --arg p "$P-" '.result[]? | select((.script // "") | startswith($p)) | .id'); do
    echo "do namespace $n: $(api "/workers/durable_objects/namespaces/$n" -X DELETE | jq -c .success)"; done
  [ "$(tag)" = none ] || (cd tests/m0 && timeout 60 sudo -n -E env "PATH=$PATH" "HOME=$HOME" npx wrangler containers images delete "$P-gitshard:$(tag)" 2>&1 | tail -n 1)
  sleep 10
  rb=$(jq -cn --argjson s "$(api /workers/scripts | jq -c --arg p "$P-" '[.result[]?.id | select(startswith($p))]')" \
    --argjson c "$(api /containers/applications | jq -c --arg p "$P-" '[.result[]? | select(.name | startswith($p)) | .name]')" \
    --argjson b "$(api "/r2/buckets?per_page=1000" | jq -c --arg p "$P-" '[.result.buckets[]? | select(.name | startswith($p)) | .name]')" \
    --argjson q "$(api "/queues?per_page=1000" | jq -c --arg p "$P-" '[.result[]? | select(.queue_name | startswith($p)) | .queue_name]')" \
    --argjson k "$(api "/secrets_store/stores/$st/secrets?per_page=100" | jq -c --arg p "$P-" '[.result[]? | select(.name | startswith($p)) | .name]')" \
    --argjson d "$(api "/workers/durable_objects/namespaces?per_page=1000" | jq -c --arg p "$P-" '[.result[]? | select((.script // "") | startswith($p)) | .class]')" \
    '{scripts: $s, containers: $c, buckets: $b, queues: $q, secrets: $k, do: $d}')
  echo "read-back $P: $rb"
  echo "$rb" | jq -e 'to_entries | all(.value == [])' >/dev/null || { mark "down: resources left"; exit 2; }
  touch "$L/down.done"; mark "down: done"
  ;;
spend) echo "\$$(spend)" ;;
stub-ok) sleep 3 ;;
# The salvage check at $0: `stub-dropped` writes drive.mjs's `MetaDropped` line, and `stub-slim` sets the stub's
# spend to STUB_SPEND (999, over STOP) and waits STUB_SLEEP (600) seconds, so the chain's next read stops it during
# the step, as a stop in the slim would.
stub-dropped) echo '{"split":{"dropped":"2026-12-14T00:00:00Z","lead":0,"dbBytes":1,"min":1}}' >>"$K/row/cal.jsonl" ;;
stub-slim) echo "${STUB_SPEND:-999}" >"$L/spend.stub"; sleep "${STUB_SLEEP:-600}" ;;
stub-salvage) sleep 2; echo salvaged ;;
stub-fail) sleep 3; exit 1 ;;
stub-hang) sleep 3600 ;;
# What a chain step's Node sees (the lead's $0 check for `ipv4first`): its NODE_OPTIONS and DNS order, to the step's out.
stub-node) node -e 'const dns = require("node:dns"); console.log(JSON.stringify({ nodeOptions: process.env.NODE_OPTIONS, dnsOrder: dns.getDefaultResultOrder() }))' ;;
chain)
  # Each step runs from a copy of this script taken now, so an edit during the run changes no step.
  # Once only: a supervisor that restarts the service (after a SIGKILL or an orb pause, which no trap sees) must not
  # start the row again; it tears down instead, unless a teardown already finished (the lock stays after the row).
  # The orb's supervisor restarts a service whatever its exit (`Restart=always`), so a chain run as service SERVICE
  # (default run7) stops its unit once nothing is left to do, as `amp orb service stop` does (`systemctl stop` of
  # `amp-svc-<name>.service`), queued with --no-block since the stop ends this process.
  stop_service() {
    [ -n "${INVOCATION_ID:-}" ] || return 0
    mark "chain: stopping orb service ${SERVICE:-run7}"
    trap '' TERM
    sudo -n systemctl stop --no-block "amp-svc-${SERVICE:-run7}.service" ||
      mark "chain: could not stop orb service ${SERVICE:-run7}; stop it by hand"
  }
  if [ -e "$L/chain.lock" ]; then
    [ -f "$L/down.done" ] && { mark "chain: restarted after the teardown, nothing to do"; stop_service; exit 0; }
    mark "chain: restarted with no teardown done, tearing down"
    # The killed chain's step outlives it: stop every process its frozen copy started first.
    for x in $(pgrep -f "$L/run7-"); do killtree "$x"; done
    bash "$0" down >"$L/down.out" 2>&1; echo "exit $?" >>"$L/down.out"; mark "chain: teardown $(tail -n 1 "$L/down.out")"
    stop_service; exit 0  # whatever the teardown said; marks.log has the result
  fi
  date -u +%FT%TZ >"$L/chain.lock"
  shift; run=$L/run7-$$.sh; cp "$0" "$run"; t_row=$(date +%s); cur=""
  rm -f "$L/down.done"
  onexit() {
    rc=$?
    [ -n "$cur" ] && kill -0 "$cur" 2>/dev/null && killtree "$cur"
    # A stop after the child restored (`MetaDropped`, as drive.mjs's `split` line names it) keeps the split's result:
    # `salvage` runs `halfcheck` over what has moved before `down` (the lead's ruling, 2026-12-14), for at most
    # SALVAGE_S seconds and killed by a read over STOP, as a step is. Not once `halfcheck` or `after` has started: the
    # check already ran or is the step stopped. Any other exit tears down at once. SALVAGE_S unset: no salvage.
    # SALVAGE_STEP (STUB=1's $0 check) runs another step. A signal during it ends the salvage, not the teardown.
    if [ ! -f "$L/down.done" ] && [ "$rc" = 3 ] && salvageable; then
      mark "chain: salvage (halfcheck over the moved rows, at most $SALVAGE_S s) before teardown"
      trap '[ -n "$cur" ] && killtree "$cur"' INT TERM
      RUN7_ROOT=$root bash "$run" "${SALVAGE_STEP:-halfcheck}" >"$L/salvage.out" 2>&1 & cur=$!
      t0=$(date +%s); t=$t0
      while kill -0 "$cur" 2>/dev/null; do
        sleep 5
        [ $(( $(date +%s) - t0 )) -ge "$SALVAGE_S" ] && { mark "chain: salvage ran past $SALVAGE_S s, killed"; killtree "$cur"; break; }
        if [ $(( $(date +%s) - t )) -ge "$CHECK_S" ]; then
          t=$(date +%s); sp=$(spend); echo "during salvage: \$$sp" | ts >>"$L/spend.log"
          over "$sp" && { mark "STOP: spend \$$sp during the salvage (stop \$$STOP), killed"; killtree "$cur"; break; }
        fi
      done
      wait "$cur"; echo "exit $?" >>"$L/salvage.out"; cur=""
      touch "$K/row/salvage.done"; mark "chain: salvage $(tail -n 1 "$L/salvage.out")"
    fi
    if [ ! -f "$L/down.done" ]; then
      mark "chain: exit $rc, tearing down"
      RUN7_ROOT=$root bash "$run" down >"$L/down.out" 2>&1; echo "exit $?" >>"$L/down.out"
      mark "chain: teardown $(tail -n 1 "$L/down.out")"
    fi
    stop_service
  }
  trap onexit EXIT
  trap 'mark "chain: SIGINT"; exit 130' INT
  trap 'mark "chain: SIGTERM"; exit 143' TERM
  for s in "$@"; do
    if [ "$s" != down ]; then
      sp=$(spend); echo "before $s: \$$sp" | ts >>"$L/spend.log"
      over "$sp" && { mark "STOP: spend \$$sp before $s (stop \$$STOP)"; exit 3; }
      acct_over && exit 3
      early "$sp" && { mark "STOP: spend \$$sp before $s, past the salvage's \$$(salvage_at) (stop \$$STOP)"; exit 3; }
    fi
    mark "chain: $s"; RUN7_ROOT=$root bash "$run" "$s" >"$L/$s.out" 2>&1 & cur=$!
    t0=$(date +%s); t=$t0; sp0=${sp:-unknown}
    pg=$(echo ",${STEP_PAGE:-}," | grep -o ",$s=[0-9.]*," | tr -d ',' | cut -d= -f2); paged=""
    while kill -0 $cur 2>/dev/null; do
      sleep 5
      [ "$s" = down ] && continue
      if [ $(( $(date +%s) - t )) -ge "$CHECK_S" ]; then
        t=$(date +%s); sp=$(spend); echo "during $s: \$$sp" | ts >>"$L/spend.log"
        over "$sp" && { mark "STOP: spend \$$sp during $s (stop \$$STOP), killed"; exit 3; }
        acct_over && exit 3
        early "$sp" && { mark "STOP: spend \$$sp during $s, past the salvage's \$$(salvage_at) (stop \$$STOP), killed"; exit 3; }
        if [ -n "$pg" ] && [ -z "$paged" ] && [ "$sp" != unknown ] && [ "$sp0" != unknown ] &&
          python3 -c 'import sys; sys.exit(0 if float(sys.argv[1]) - float(sys.argv[2]) > float(sys.argv[3]) else 1)' "$sp" "$sp0" "$pg"; then
          paged=1; mark "PAGE: $s at \$$(python3 -c 'import sys; print(round(float(sys.argv[1]) - float(sys.argv[2]), 2))' "$sp" "$sp0"), past \$$pg (150% of its plan); prefix \$$sp"
        fi
      fi
      [ $(( $(date +%s) - t0 )) -ge "$(step_max "$s")" ] && { mark "chain: $s ran past $(step_max "$s") s, killed"; exit 7; }
      [ $(( $(date +%s) - t_row )) -ge "$ROW_MAX" ] && { mark "chain: ROW_MAX ($ROW_MAX s) reached during $s, killed"; exit 8; }
    done
    wait $cur; rc=$?; cur=""; echo "exit $rc" >>"$L/$s.out"
    [ $rc = 0 ] || { mark "chain: $s exit $rc"; exit $rc; }
  done
  mark "chain: done"
  ;;
*) echo "usage: run7.sh prep|build|push|init|sites|appsinit|siteday|genesis|install|apps|tools|mint|ops|seed|pre1|seedrows|placement|before|split|after|idle|write|users|imagecheck|cal|load|slim|halfcheck|follow|f310|logs|down|spend|chain <step>..."; exit 1 ;;
esac
