#!/usr/bin/env bash
# BM-7's self-hosted row, option (A), on graft-m7h (`tests/m7/results/m7-bm7-self-hosted-plan.md`; the lead's GO of
# 2026-12-08): a self-hosted install from Terraform through `graftyard seal`, then one release roll that graft-ops
# executes, `FormatsEnable 20.2` and a request that sends it (F247), then short journeys. One phase per call, each
# logging to tests/m7/raw/bm7sh/<phase>.log (a rerun to <phase>-2.log) through bf50.sh's `scrub`. Keys, tokens and the
# Terraform state stay under ~/.graft-m7h (0700) and reach tools only as files, headers or environment.
#
#   set -a; . <env file>; set +a; bash tests/m7/hosted/bm7sh.sh <phase>
#
# Phases, in order:
#   start      main checked out (e3799d36 or later: F247 and RestoredTo); nothing named graft-m7h in the install, vault or runner account;
#              the zone window (no Terraform between 16:30Z and 19:45Z on 2026-12-08, F309); the row starts
#   keys       customer and release keys, executor and drain seeds, the bed and bench tokens
#   image      containers/git from this tree, pushed as graft-m7h-gitshard:<sha>
#   tf         `terraform apply`: the zone imported (no change), three site buckets, export and release buckets, queues,
#              the two rate rules (the zone's http_ratelimit entrypoint, which it lacks before the row)
#   init       `init --mode self-hosted` with the vault and runner accounts; `sites add` x3 finding Terraform's buckets
#   sites      the site day: test-faults, --export-bucket, --ops graft-m7h-ops (bound once graft-ops exists)
#   genesis    `genesis --offline-keys` with no vendor key, `sign`; the test-faults edge with the journeys' formats minus
#              20.2, HOST the install's host, BED_TOKEN; `install --genesis` (the whole Tokens and Names precreate);
#              the edge again with --genesis-signed
#   ops        the bench; a customer-signed `Keys` naming the row's executor and drain keys, their seeds in the store;
#              the deploy token minted (Scripts, Containers and Secrets Store Write, A54) into the store; Workflows,
#              graft-ops (test-faults, every-minute cron, GATE=pass, 60 s dwells, the release bucket), graft-front;
#              `terraform apply` with front_script, so the host is graft-front's custom domain
#   vault      `vault init` in the vault account with an install-scoped export token
#   runkey     the second row only (BM7SH_ROW=2, F337): the run-service key into the store, the sites again with
#              --run-key and the edge with RUN_SERVICE_PUBLIC; run `seal` once before it, which must refuse
#   seal       `seal --executor`; then every deploy tool and `sites add` must refuse, with no new version
#   bundles    R1 from this tree's builds: site/, edge/, ops/, workflows/, and formats.txt = the edge's list plus 20.2
#   put        R1 into the release bucket
#   roll       `release roll R1` after each IntentDone until done (a step held 30 min stops the row)
#   tags       every script's deployed version and tag, and the view's site_release
#   before     the F247 line's control: `POST /user/keys` answers 503 naming 20.2 (needs `seed`)
#   enable     `FormatsEnable 20.2`, customer and release key, once every site reports R1
#   after      `POST /user/keys` answers 201 and `GET /user/keys` lists it; the edge's FORMATS_ENABLED still lacks 20.2
#   seed       the journeys' accounts, PATs, org, team and protected repository (bm7sh-journeys.mjs)
#   git, j2, j4  the journeys (bm7sh-journeys.mjs)
#   actions    one Actions job on an unmodified actions/runner in the orb (tests/m4/wp3/hosted-run.mjs's path)
#   revoke     graft-ops' deploy token deleted; it answers 401
#   teardown   M7-WP1's order: shards, consumers, scripts, container applications, buckets emptied, `terraform state
#              rm` the zone, `terraform destroy`, queues; the vault account; store secrets; the image; read-backs,
#              including that the zone has no http_ratelimit entrypoint
#   spend      the prefix's spend since the row's start
#
# Gaps the results must name (the lead's rulings, 2026-12-08): the edge lists no 21.5, so the Actions job runs without
# a job token and the job-token mint is not exercised on a sealed install; R1 has no front/ folder, so the roll skips
# FrontRoll and graft-front stays on its Wrangler version.
#
# Stops: $8 on the graft-m7h prefix from the row's start (the lead's GO), read before each phase and every 5 minutes in
# the roll loop; at the stop graft-ops' cron goes off and the row tears down. A roll step held 30 minutes stops the row.
# A 5xx is recorded once, never retried in a loop.
set -uo pipefail
PH=${1:?phase}
ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)
cd "$ROOT"
INSTALL=graft-m7h
ZONE=graftyard.dev
HOSTNAME_=git-m7h.$ZONE
# BM7SH_ROW=2 is the second row (F337's Actions rerun, the lead's ruling of 2026-12-08): the same prefix and host after
# the first row's teardown, with its own state under ~/.graft-m7h-2 and logs under tests/m7/raw/bm7sh-2.
ROW=${BM7SH_ROW:-}
# Row 3 (F337's second case, the lead's ruling): the sites also carry the install's host, which the Actions OAuth
# audience, run-service URLs, webhook payloads and emails name (`GRAFTYARD_HOST`), and every variable F337's audit
# found a wrong default for. Rows 1 and 2 ran without them.
# graft-ops also gets what the seal now requires of it: a read token and the wrap key's slot A, and no GATE or dwell
# overrides (the row runs no roll).
SITEVARS=""; R3=""
[ "${ROW:-1}" -ge 3 ] && { SITEVARS="--var GRAFTYARD_HOST=git-m7h.graftyard.dev"; R3=1; }
export W=$HOME/.$INSTALL${ROW:+-$ROW}
mkdir -p "$W" && chmod 700 "$W"
export EDGE=https://$INSTALL-edge.${CF_WORKERS_SUBDOMAIN:?}.workers.dev
export BENCH=https://$INSTALL-bench.${CF_WORKERS_SUBDOMAIN}.workers.dev
HOST_URL=https://$HOSTNAME_
# The orb's egress proxy answers 502 for graftyard.dev hosts; the install's host is reached directly.
export NO_PROXY=${NO_PROXY:+$NO_PROXY,}$HOSTNAME_ no_proxy=${no_proxy:+$no_proxy,}$HOSTNAME_
CFAPI0="https://api.cloudflare.com/client/v4/accounts/${CLOUDFLARE_ACCOUNT_ID:?}"
export CF_SECRETS_STORE_ID=${CF_SECRETS_STORE_ID:-$(curl -s -H "Authorization: Bearer $CLOUDFLARE_API_TOKEN" \
  "$CFAPI0/secrets_store/stores" | jq -r '.result[0].id')}
export G=$ROOT/target/release/graftyard
export OPS=$INSTALL-ops
# shellcheck source=/dev/null
source "$ROOT/tests/m6/hosted/bf50.sh" 2>/dev/null
source "$ROOT/tests/fanout/live.sh"
anchor() { F=$(grep -E '^(install|customer_key) ' "$W/install.toml" | sed -E 's/.*= *"([^"]*)"/\1/'); }
[ -s "$W/install.toml" ] && anchor
O=$ROOT/tests/m7/raw/bm7sh${ROW:+-$ROW}; mkdir -p "$O"
O1=$ROOT/tests/m7/raw/bm7sh
K=$W/row; mkdir -p "$K"; chmod 700 "$K"
B=$W/bundles; mkdir -p "$B"; chmod 700 "$B"
C="--config $W/install.toml"
WF=$INSTALL-workflows; FRONT=$INSTALL-front; EXPORT=$INSTALL-export; RELEASES=$INSTALL-releases
VAULT=$INSTALL-vault; DEPLOY_NAME=$INSTALL-deploy
N=$(ls "$O" | grep -c "^$PH\(-[0-9]*\)\?\.log$" || true)
L="$O/$PH$( [ "$N" -gt 0 ] && echo "-$((N + 1))" ).log"
logto() { { date -u +%FT%TZ; git rev-parse --short HEAD; cat; date -u +%FT%TZ; } | scrub | scrub2 >"$L"; cat "$L"; }
# The vault and runner accounts' ids, and IP addresses, off every log line too.
scrub2() { sed -e "s/${CLOUDFLARE_VAULT_ACCOUNT_ID:-NOVAULT}/<vault-account>/g" -e "s/${CLOUDFLARE_RUNNER_ACCOUNT_ID:-NORUNNER}/<runner-account>/g" \
  -e "s/${CF_RUNNER_WORKERS_SUBDOMAIN:-NORUNNERSUB}/<runner-subdomain>/g" -E -e 's/\b([0-9]{1,3}\.){3}[0-9]{1,3}\b/<ip>/g'; }
spent() { PREFIX=$INSTALL python3 "$ROOT/tests/fanout/acctcost.py" "$1" "$(date -u +%FT%TZ)" 2>/dev/null | head -1 | jq -r .prefix_usd; }
# The first row stops at $8; the second at $5 for itself and $8 for the prefix's day from the first row's start.
STOP=8; [ -n "$ROW" ] && STOP=5; [ "${ROW:-1}" -ge 3 ] && STOP=3
stops() {
  local row day=0; row=$(spent "$(cat "$O/start.iso")")
  echo "spend: $INSTALL \$${row:-?} since $(cat "$O/start.iso") (stop \$$STOP)"
  # The first row's scripts are gone, and the prefix's spend no longer counts them: the day is that row's final
  # figure, read before its teardown, plus this row's.
  # Every earlier row's final figure (tests/m7/raw/bm7sh*/final.usd) plus this row's.
  if [ -n "$ROW" ]; then
    local before; before=$(cat "$ROOT"/tests/m7/raw/bm7sh{,-[0-9]}/final.usd 2>/dev/null | grep -v "^$" | grep -vx "" |
      python3 -c "import sys; print(round(sum(float(x) for x in sys.stdin.read().split()), 2))")
    [ -s "$O/final.usd" ] && before=$(python3 -c "print(round($before - float(open('$O/final.usd').read()), 2))")
    day=$(python3 -c "print(round($before + float('${row:-0}' or 0), 2))")
    echo "day: $INSTALL \$$day (earlier rows \$$before + this row) (stop \$8)"; fi
  python3 -c "import sys; sys.exit(1 if float(sys.argv[1] or 0) >= float(sys.argv[2]) or float(sys.argv[3] or 0) >= 8 else 0)" \
    "${row:-0}" "$STOP" "${day:-0}"
}
names() { api "/workers/scripts?per_page=1000" | jq -c --arg p "$INSTALL" '[.result[].id | select(startswith($p))]'; }
summary() { view 0 | jq -c '{count, current, drained, site_release, uploads, enabled, sealed: .keys.vendor}'; }
dep() { api "/workers/scripts/$1/deployments" | jq -c --arg s "$1" '.result.deployments[0] | {script: $s, created_on, versions: [.versions[] | "\(.version_id[0:8]) \(.percentage)"]}'; }
tag_of() {
  local d; d=$(api "/workers/scripts/$1/deployments" | jq -c '.result.deployments[0].versions')
  for v in $(echo "$d" | jq -r '.[] | "\(.version_id)/\(.percentage)"'); do
    api "/workers/scripts/$1/versions/${v%/*}" | jq -c --arg s "$1" --arg p "${v#*/}" \
      '(.result.annotations // {}) as $a | {script: $s, version: .result.id[0:8], percentage: ($p|tonumber), tag: (($a["workers/tag"] // "") | .[0:14])}'
  done
}
live() { live_settings "$1" | jq -r --arg n "$2" '.result.bindings[] | select(.name == $n) | .text'; }
rid() { sha256sum "$1/release.json" | cut -c1-64; }
# The Terraform working copy and state live under $W, outside the repository.
TFD=$W/tf
tf() { (cd "$TFD" && TF_DATA_DIR=$W/tfdata terraform "$@"); }
# F309's window: no Terraform touches the zone from 16:30Z to 19:45Z on 2026-12-08 (the lead's GO), unless the window
# was cancelled (BM7SH_NO_WINDOW=1: the lead cancelled it at 17:19Z on 2026-12-08, its destination failed bring-up).
zone_ok() {
  local now; now=$(date -u +%s)
  # F309's eighth window (WP7): ~/.graft-m7h/tf.hold exists while it is open, and no Terraform step runs.
  # One hold for both rows: ~/.graft-m7h/tf.hold, set while another thread's window on the zone is pending or open.
  [ -e "$HOME/.$INSTALL/tf.hold" ] && { echo "STOP: a zone window is pending or open (tf.hold): no Terraform"; return 1; }
  [ "${BM7SH_NO_WINDOW:-}" = 1 ] && return 0
  if [ "$now" -ge "$(date -u -d 2026-12-08T16:30:00Z +%s)" ] && [ "$now" -lt "$(date -u -d 2026-12-08T19:45:00Z +%s)" ]; then
    echo "STOP: F309's zone window (16:30Z to 19:45Z): no Terraform now"; return 1
  fi
}
# The zone's http_ratelimit entrypoint: "none" when the zone has none.
ratelimit() {
  curl -s -H "Authorization: Bearer $CLOUDFLARE_API_TOKEN" \
    "https://api.cloudflare.com/client/v4/zones/$CF_ZONE_ID/rulesets/phases/http_ratelimit/entrypoint" |
    jq -c 'if .success then {entrypoint: .result.id[0:8], rules: [.result.rules[]?.ref]} else {entrypoint: "none", errors: [.errors[]?.code]} end'
}
# The formats the journeys send (graft-m4a's live list, as tests/m7/hosted/bf64.sh's FORMATS) minus 20.2, which only
# `FormatsEnable` turns on after the seal, and minus 21.5: with it every job acquire mints a `GITHUB_TOKEN` through
# graft-ops, and this row has no real `MintWrapKey` (`gh-token`). 20.2's readers are in every site's build.
FORMATS="32.1,32.4,32.5,32.6,32.7,32.9,32.11,32.13,16.2,17.2,18.2,20.1,32.8,32.12,32.14,18.3,32.18,32.16,32.19,20.3,32.22,32.23,18.12,32.24,18.13,21.6,18.14,21.7,21.8,32.28,21.9,32.29,21.10,18.15,32.30,21.13,32.32,32.33,21.14,32.35,32.36,32.37,32.38,18.11,32.17,18.16,16.4,33.1,32.34,32.39,18.17,20.4,17.4,32.48"
case ",$FORMATS," in *,20.2,*) echo "FORMATS must not list 20.2"; exit 2 ;; esac
sites_json() {
  live "$INSTALL-site-${1:-a}" GRAFTYARD_SITES >"$W/sites.json.new" && jq -e 'length > 0' "$W/sites.json.new" >/dev/null &&
    mv "$W/sites.json.new" "$W/sites.json" && echo "sites.json: $(jq -c '[.[] | {id, script, region}]' "$W/sites.json")"
}
edge_deploy() {
  node tests/m1/integ/deploy-edge.mjs "$W/sites.json" "$INSTALL-edge" --test-faults --anchor "$W/install.toml" \
    --ssh-off --export-bucket "$EXPORT" --var "FORMATS_ENABLED=$FORMATS" --var "HOST=$HOSTNAME_" \
    ${RUNKEY:+--var "RUN_SERVICE_PUBLIC=$(pub_hex "$K/run.seed")"} ${R3:+--var "RUN_SERVICE_PUBLIC=$(pub_hex "$K/run.seed")"} "$@" 2>&1 |
    grep -E "Current Version|Deployed|rror|sealed" | tail -4
  echo "edge exit ${PIPESTATUS[0]}"
}
exec_json() {
  local s; s=$(jq -c --arg p "$INSTALL" 'map({("site/\(.id)"): .script}) | add |
    . + {edge: "\($p)-edge", ops: "\($p)-ops", workflows: "\($p)-workflows", front: "\($p)-front"}' "$W/sites.json")
  jq -n --arg sites "$W/sites.json" --arg anchor "$W/install.toml" --argjson scripts "$s" --arg p "$INSTALL" --arg r "$RELEASES" '{
    sites: $sites, anchor: $anchor, scripts: $scripts, deploy_token: "\($p)-deploy-token", executor_key: "\($p)-executor-key",
    drain_key: "\($p)-drain-key", workflows: "\($p)-workflows", releases: $r, gate: "pass", test_faults: true,
    cron: "* * * * *", step_dwell_ms: 60000, first_day_ms: 60000}' >"$K/exec.json"
  if [ -n "$R3" ]; then
    jq --arg p "$INSTALL" 'del(.gate, .step_dwell_ms, .first_day_ms) | .read_token = "\($p)-read-token"' "$K/exec.json" >"$K/exec.json.new" &&
      mv "$K/exec.json.new" "$K/exec.json"
  fi
}
pub_hex() { python3 - "$1" <<'PY'
import sys
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from cryptography.hazmat.primitives import serialization
k = Ed25519PrivateKey.from_private_bytes(bytes.fromhex(open(sys.argv[1]).read().strip()))
print(k.public_key().public_bytes(serialization.Encoding.Raw, serialization.PublicFormat.Raw).hex())
PY
}
J() { node tests/m7/hosted/bm7sh-journeys.mjs "$@" 2>&1 | sed -e "s#$EDGE#<edge>#g"; return "${PIPESTATUS[0]}"; }
[ "$PH" = start ] || [ -s "$O/start.iso" ] || { echo "run start first"; exit 2; }

case $PH in
start)
  { git fetch -q origin
    git merge-base --is-ancestor e3799d366 HEAD || { echo "STOP: HEAD lacks main e3799d36 (F247 and RestoredTo)"; exit 1; }
    git diff --quiet origin/main -- workers crates containers ${ROW:-cli} Cargo.lock \
      && echo "tree: product paths as origin/main $(git rev-parse --short origin/main); HEAD $(git rev-parse --short HEAD)" \
      || { echo "STOP: the product tree differs from origin/main"; exit 1; }
    [ -n "$ROW" ] && echo "cli/ beyond origin/main: $(git diff --shortstat origin/main -- cli)"
    # The hold only blocks Terraform: `tf` checks it again, so the phases before it run during another thread's window.
    zone_ok || echo "(the tf phase waits for the hold)"
    [ "$(names)" = "[]" ] || { echo "STOP: scripts named $INSTALL exist: $(names)"; exit 1; }
    for a in VAULT RUNNER; do
      id=CLOUDFLARE_${a}_ACCOUNT_ID; tk=CLOUDFLARE_${a}_API_TOKEN
      n=$(curl -s -H "Authorization: Bearer ${!tk}" "https://api.cloudflare.com/client/v4/accounts/${!id}/workers/scripts" |
        jq -c --arg p "$INSTALL" '[.result[]?.id | select(startswith($p))]')
      echo "$a account scripts named $INSTALL: $n"; [ "$n" = "[]" ] || { echo "STOP"; exit 1; }
    done
    echo "zone http_ratelimit before: $(ratelimit)"
    for b in "$G" tests/m3/hosted/tools/target/release/relview target/release/examples/jitconfig workers/site/build/index_bg.wasm \
      workers/edge/build/index_bg.wasm workers/ops/build/index_bg.wasm "$HOME/.cache/bm7/vaultbuild/index_bg.wasm"; do
      [ -s "$b" ] || { echo "STOP: no build at $b"; exit 1; }
    done
    command -v terraform >/dev/null || { echo "STOP: no terraform"; exit 1; }
    [ -s "$O/start.iso" ] || date -u +%FT%TZ >"$O/start.iso"
    echo "row start $(cat "$O/start.iso")"
    stops || exit 1
  } 2>&1 | logto ;;
keys)
  { for k in customer release; do
      [ -s "$W/$k.key" ] || { (umask 077; openssl genpkey -algorithm ed25519 -out "$W/$k.key"); openssl pkey -in "$W/$k.key" -pubout -out "$W/$k.pub"; }
      echo "$k: $(openssl pkey -in "$W/$k.key" -pubout -outform DER | tail -c 32 | od -An -tx1 | tr -d ' \n' | cut -c1-12)…"
    done
    for k in executor drain; do
      [ -s "$K/$k.seed" ] || (umask 077; python3 -c 'import os; print(os.urandom(32).hex())' >"$K/$k.seed")
      echo "$k: $(pub_hex "$K/$k.seed" | cut -c1-12)…"
    done
    if [ -n "$R3" ]; then
      [ -s "$K/run.seed" ] || (umask 077; python3 -c 'import os; print(os.urandom(32).hex())' >"$K/run.seed")
      (umask 077; jq -Rc '{value: (. | gsub("\\s"; ""))}' "$K/run.seed" >"$K/run.value"); put_secret "$INSTALL-run-service-key" "$K/run.value"
      shred -u "$K/run.value"; echo "run-service public: $(pub_hex "$K/run.seed" | cut -c1-12)…"
    fi
    for t in bed bf50; do
      [ -s "$W/$t.token" ] || (umask 077; python3 -c 'import secrets; print(secrets.token_hex(24), end="")' >"$W/$t.token")
    done
    ls -l "$W" "$K" | awk 'NR > 1 && NF > 2 {print $1, $NF}'
  } 2>&1 | logto ;;
image)
  { stops || exit 1
    T=$(git rev-parse --short HEAD)
    sudo -n docker build -q -t "$INSTALL-gitshard:$T" containers/git | tail -1
    sudo -n -E env "PATH=$PATH" "HOME=$HOME" npx --prefix tests/m0 wrangler containers push "$INSTALL-gitshard:$T" 2>&1 | grep -E "sha256|rror|Pushed|digest" | tail -3
    img=$(sudo -n docker inspect --format '{{join .RepoDigests "\n"}}' "$INSTALL-gitshard:$T" | grep "registry.cloudflare.com/$CLOUDFLARE_ACCOUNT_ID/$INSTALL-gitshard@" | head -1)
    [ -n "$img" ] || { echo "STOP: no digest-pinned name in the registry"; exit 1; }
    echo "$img" >"$K/image"; echo "$T" >"$K/image.tag"; echo "image ${img##*@} from $T"
  } 2>&1 | logto ;;
tf)
  { stops || exit 1; zone_ok || exit 1
    mkdir -p "$TFD"; cp deploy/install/*.tf "$TFD/"
    ( umask 077; cat >"$TFD/m7h.auto.tfvars" <<EOF
account_id     = "$CLOUDFLARE_ACCOUNT_ID"
zone           = "$ZONE"
zone_id        = "$CF_ZONE_ID"
host           = "$HOSTNAME_"
export_bucket  = "$EXPORT"
release_bucket = "$RELEASES"
sites = [
  { script = "$INSTALL-site-a", region = "enam" },
  { script = "$INSTALL-site-b", region = "weur" },
  { script = "$INSTALL-site-c", region = "apac" },
]
EOF
    [ -e "$W/front.applied" ] && echo "front_script   = \"$FRONT\"" >>"$TFD/m7h.auto.tfvars" )
    tf init -no-color -input=false 2>&1 | grep -E "Terraform has been|rror|Installed" | tail -3
    tf plan -no-color -input=false -out="$W/plan.out" 2>&1 | grep -E "^Plan:|import|rror|will be (created|destroyed|updated)" | tail -30
    tf apply -no-color -input=false "$W/plan.out" 2>&1 | grep -E "Apply complete|rror|Import" | tail -5
    tf output -json buckets | jq -c .
    echo "zone http_ratelimit now: $(ratelimit)"
  } 2>&1 | logto ;;
init)
  { stops || exit 1
    [ -s "$W/install.toml" ] || "$G" $C init --account "$CLOUDFLARE_ACCOUNT_ID" --zone "$HOSTNAME_" --customer-key "$W/customer.pub" \
      --mode self-hosted --vault-account "$CLOUDFLARE_VAULT_ACCOUNT_ID" --runner-account "$CLOUDFLARE_RUNNER_ACCOUNT_ID"
    grep -E '^(install|zone) |^\[mode\]|^kind|^sealed' "$W/install.toml"; anchor
    for s in a:enam b:weur c:apac; do
      grep -q "\"$INSTALL-site-${s%%:*}\"" "$W/install.toml" && { echo "site ${s%%:*} already added"; continue; }
      "$G" $C sites add --script "$INSTALL-site-${s%%:*}" --region "${s#*:}" --bundle workers/site/build --image "$(cat "$K/image")" 2>&1 | tail -6
    done
    sites_json c
  } 2>&1 | logto ;;
sites)
  { stops || exit 1
    # graft-ops does not exist yet: --ops binds it once it does (`ops` reruns this with OPS_BOUND=1).
    node workers/site/deploy.mjs "$W/sites.json" --skip-build --test-faults --anchor "$W/install.toml" --image "$(cat "$K/image")" \
      --ssh-off --export-bucket "$EXPORT" ${OPS_BOUND:+--ops "$OPS"} ${RUNKEY:+--run-key "$STORE/$INSTALL-run-service-key"} \
      ${R3:+--run-key "$STORE/$INSTALL-run-service-key"} \
      ${SITEVARS:+$SITEVARS} 2>&1 |
      grep -E "Current Version|Deployed|rror|exit|sealed" | tail -12
    echo "site day exit ${PIPESTATUS[0]}"
    for s in a b c; do dep "$INSTALL-site-$s"; done
  } 2>&1 | logto ;;
genesis)
  { stops || exit 1
    if [ ! -s "$W/genesis.signed" ]; then
      # A self-hosted genesis names no vendor key; the account's one Secrets Store is another install's (C25).
      "$G" $C genesis --out "$W/genesis.unsigned" --release-key "$W/release.pub" --offline-keys
      "$G" $C sign "$W/genesis.unsigned" --out "$W/genesis.signed" --key "$W/customer.key" | tail -3
    fi
    edge_deploy
    "$WRANGLER" secret put BED_TOKEN --name "$INSTALL-edge" <"$W/bed.token" 2>&1 | grep -iE "success|rror" | tail -1
    sleep 20
    echo "meta $(curl -s -o /dev/null -w '%{http_code}' "$EDGE/api/v3/meta")"
    echo "install start $(date -u +%FT%TZ)"
    timeout 5400 "$G" $C install --genesis "$W/genesis.signed" --edge "$EDGE" 2>&1 | tail -6
    echo "install exit ${PIPESTATUS[0]} $(date -u +%FT%TZ)"
    edge_deploy --genesis-signed "$W/genesis.signed"
    stops
  } 2>&1 | logto ;;
ops)
  { stops || exit 1
    node tests/m6/hosted/bf50-deploy.mjs "$W/sites.json" "$INSTALL-bench" 2>&1 | grep -E "Current Version|rror" | tail -2
    "$WRANGLER" secret put TOKEN --name "$INSTALL-bench" <"$W/bf50.token" 2>&1 | grep -iE "success|rror" | tail -1
    sleep 15
    v=$(view 0); echo "$v" | jq -c '{count, keys: (.keys | {generation, vendor, executor: .executor[0:12], drain: .drain[0:12]})}'
    if [ "$(echo "$v" | jq -r .keys.executor)" != "$(pub_hex "$K/executor.seed")" ]; then
      customer "{\"Keys\": {\"executor\": \"$(pub_hex "$K/executor.seed")\", \"drain\": \"$(pub_hex "$K/drain.seed")\"}}" keys-1
    fi
    for k in executor drain; do
      (umask 077; jq -Rc '{value: (. | gsub("\\s"; ""))}' "$K/$k.seed" >"$K/$k.value"); put_secret "$INSTALL-$k-key" "$K/$k.value"; shred -u "$K/$k.value"
    done
    # The deploy token: Scripts, Containers and Secrets Store Write (A54), into the store, never on disk afterwards.
    SECRETS_WRITE=adc8fa2bc6124928a8b3314dc63a1235
    [ -s "$K/$DEPLOY_NAME.json" ] || mint $DEPLOY_NAME $SCRIPTS_WRITE $CONTAINERS_WRITE $SECRETS_WRITE
    ( umask 077; jq -c '{value: .result.value}' "$K/$DEPLOY_NAME.json" >"$K/deploy-token.value" )
    put_secret "$INSTALL-deploy-token" "$K/deploy-token.value"; shred -u "$K/deploy-token.value"
    if [ -n "$R3" ]; then
      # The read token (Analytics Read and R2 Read: the daily jobs' location and SQL reads) and SecretsWrapKey's slot A,
      # a fresh `WrapKeySlot` naming slot 0, both into the store.
      [ -s "$K/$INSTALL-read.json" ] || mint "$INSTALL-read" b89a480218d04ceb98b4fe57ca29dc1f b4992e1108244f5d8bfbd5744320c2e1
      ( umask 077; jq -c '{value: .result.value}' "$K/$INSTALL-read.json" >"$K/read-token.value" )
      put_secret "$INSTALL-read-token" "$K/read-token.value"; shred -u "$K/read-token.value"
      ( umask 077; python3 -c 'import json, os; print(json.dumps({"value": json.dumps({"slot": 0, "key": os.urandom(32).hex()})}))' >"$K/wrap-a.value" )
      put_secret "$INSTALL-wrap-key-a" "$K/wrap-a.value"; shred -u "$K/wrap-a.value"
    fi
    exec_json; jq -c '{scripts, releases, gate, cron, test_faults}' "$K/exec.json"
    node workers/workflows/deploy.mjs "$WF" "$W/sites.json" --anchor "$W/install.toml" 2>&1 | grep -E "Current Version|rror" | tail -2
    CARGO_TARGET_DIR=$HOME/.cache/bm7/ops-target node workers/ops/deploy.mjs "$OPS" "$STORE" "$INSTALL-executor-key" \
      ${R3:+"$INSTALL-wrap-key-a"} --executor "$K/exec.json" 2>&1 | grep -E "Current Version|rror" | tail -3
    echo "ops cron $(api "/workers/scripts/$OPS/schedules" | jq -c '[.result.schedules[]?.cron]')"
    node workers/front/deploy.mjs "$W/sites.json" "$FRONT" --edge "$INSTALL-edge" --anchor "$W/install.toml" 2>&1 |
      grep -E "Current Version|rror" | tail -2
    # The sites now bind graft-ops (`--ops`); the edge binds it too.
    OPS_BOUND=1 bash "$0" sites | tail -6
    edge_deploy --genesis-signed "$W/genesis.signed" --ops "$OPS"
    for s in "$WF" "$OPS" "$FRONT" "$INSTALL-edge"; do dep "$s"; done
    summary
  } 2>&1 | logto ;;
front)
  # The custom domain: Terraform again, with front_script (outside F309's window).
  { stops || exit 1; zone_ok || exit 1
    touch "$W/front.applied"
    bash "$0" tf | tail -12
    sleep 30
    echo "GET $HOST_URL/api/v3/meta: $(curl -s -o /dev/null -w '%{http_code}' "$HOST_URL/api/v3/meta")"
    echo "GET $HOST_URL/nobody/x.git/info/refs: $(curl -s -o /dev/null -w '%{http_code}' "$HOST_URL/nobody/x.git/info/refs?service=git-upload-pack")"
  } 2>&1 | logto ;;
vault)
  { stops || exit 1
    R=$W/vaultrel; rm -rf "$R"; mkdir -p "$R/vault"
    cp "$HOME/.cache/bm7/vaultbuild/index.js" "$R/vault/entry.js"; cp "$HOME/.cache/bm7/vaultbuild/index_bg.wasm" "$R/vault/"
    python3 - "$R" "bm7sh-vault $(git rev-parse --short HEAD)" <<'PY'
import hashlib, json, os, sys
d, label = sys.argv[1], sys.argv[2]
files = [{"name": os.path.relpath(os.path.join(r, n), d), "sha256": hashlib.sha256(open(os.path.join(r, n), "rb").read()).hexdigest()}
         for r, _, ns in os.walk(d) for n in ns if n not in ("release.json", "release.sig")]
open(f"{d}/release.json", "wb").write(json.dumps({"files": sorted(files, key=lambda f: f["name"]), "label": label}, sort_keys=True).encode())
PY
    openssl pkeyutl -sign -rawin -inkey "$W/release.key" -in "$R/release.json" -out "$R/release.sig" || exit 1
    "$G" $C vault init --account "$CLOUDFLARE_VAULT_ACCOUNT_ID" --key "$W/customer.key" --release "$R" \
      --release-key "$W/release.pub" --bucket "$VAULT" --script "$VAULT" --edge "$EDGE" --days 2 2>&1 | tail -8
  } 2>&1 | logto ;;
runkey)
  # F337 on the second row: the run-service key into the store, then the sites with `--run-key` and the edge with
  # RUN_SERVICE_PUBLIC, as `ops` last deployed them (OPS_BOUND, --ops), so `seal` finds the Actions bindings.
  { stops || exit 1
    [ -s "$K/run.seed" ] || (umask 077; python3 -c 'import os; print(os.urandom(32).hex())' >"$K/run.seed")
    echo "run-service public: $(pub_hex "$K/run.seed" | cut -c1-12)…"
    (umask 077; jq -Rc '{value: (. | gsub("\\s"; ""))}' "$K/run.seed" >"$K/run.value"); put_secret "$INSTALL-run-service-key" "$K/run.value"
    shred -u "$K/run.value"
    OPS_BOUND=1 RUNKEY=1 bash "$0" sites | tail -6
    RUNKEY=1 edge_deploy --genesis-signed "$W/genesis.signed" --ops "$OPS"
    for s in $(jq -r '.[].script' "$W/sites.json") "$INSTALL-edge"; do
      echo "$s: $(live_settings "$s" | jq -c '[.result.bindings[].name | select(startswith("RUN_SERVICE"))]')"
    done
  } 2>&1 | logto ;;
seal)
  { stops || exit 1
    for s in $(jq -r '.[].script' "$W/sites.json") "$INSTALL-edge" "$WF" "$OPS" "$FRONT"; do dep "$s"; done >"$K/before-seal.jsonl"
    "$G" $C seal --executor "$K/exec.json" 2>&1 | tail -3
    grep -E '^sealed' "$W/install.toml"
    # Unsealed (F337's refusal), the deploy tools below would deploy: they run only on a sealed install.
    grep -qE '^sealed *= *true' "$W/install.toml" || { echo "not sealed: no deploy tool runs"; exit 0; }
    t() { "$@" >"$K/refuse.out" 2>&1; local rc=$?; echo "rc $rc: $(grep -oE 'this install is sealed[^.]*' "$K/refuse.out" | head -1)"; }
    echo "site deploy: $(t node workers/site/deploy.mjs "$W/sites.json" --skip-build --test-faults --anchor "$W/install.toml" --image "$(cat "$K/image")")"
    echo "edge deploy: $(t node tests/m1/integ/deploy-edge.mjs "$W/sites.json" "$INSTALL-edge" --test-faults --anchor "$W/install.toml")"
    echo "workflows deploy: $(t node workers/workflows/deploy.mjs "$WF" "$W/sites.json" --anchor "$W/install.toml")"
    echo "ops deploy: $(t node workers/ops/deploy.mjs "$OPS" "$STORE" "$INSTALL-executor-key" --executor "$K/exec.json")"
    echo "front deploy: $(t node workers/front/deploy.mjs "$W/sites.json" "$FRONT" --edge "$INSTALL-edge" --anchor "$W/install.toml")"
    echo "sites add: $(t "$G" $C sites add --script "$INSTALL-site-d" --region weur --bundle workers/site/build --image "$(cat "$K/image")")"
    for s in $(jq -r '.[].script' "$W/sites.json") "$INSTALL-edge" "$WF" "$OPS" "$FRONT"; do dep "$s"; done >"$K/after-seal.jsonl"
    diff -q "$K/before-seal.jsonl" "$K/after-seal.jsonl" && echo "PASS: no script got a new version" || echo "FAIL: a version changed"
  } 2>&1 | logto ;;
bundles)
  { stops || exit 1
    ( echo "$FORMATS" | tr , '\n'; echo 20.2 ) | sort -t. -k1,1n -k2,2n -u >"$B/formats.txt"
    grep -qx 20.2 "$B/formats.txt" || { echo "STOP: formats.txt lacks 20.2"; exit 1; }
    d=$B/r1; rm -rf "$d"; mkdir -p "$d"/{site,workflows,edge,ops}; cp "$B/formats.txt" "$d/"
    cp workers/site/build/index.js workers/site/build/index_bg.wasm "$d/site/"
    cp workers/edge/build/index.js workers/edge/build/index_bg.wasm "$d/edge/"
    cp workers/ops/build/index.js workers/ops/build/index_bg.wasm "$d/ops/"
    cp workers/workflows/entry.mjs "$d/workflows/entry.js"; cp workers/workflows/move.mjs "$d/workflows/"
    for w in site workflows edge ops; do echo "export const BM7SH = \"bm7sh-r1 $w\";" >"$d/$w/marker.js"; done
    python3 - "$d" "bm7sh-r1 $(git rev-parse --short HEAD)" <<'PY'
import hashlib, json, os, sys
d, label = sys.argv[1], sys.argv[2]
files = []
for root, _, names in os.walk(d):
    for n in names:
        p = os.path.join(root, n); rel = os.path.relpath(p, d)
        if rel not in ("release.json", "release.sig"):
            files.append({"name": rel, "sha256": hashlib.sha256(open(p, "rb").read()).hexdigest()})
open(f"{d}/release.json", "wb").write(json.dumps({"files": sorted(files, key=lambda f: f["name"]), "label": label}, sort_keys=True).encode())
PY
    openssl pkeyutl -sign -rawin -inkey "$W/release.key" -in "$d/release.json" -out "$d/release.sig"
    openssl pkeyutl -verify -rawin -pubin -inkey "$W/release.pub" -in "$d/release.json" -sigfile "$d/release.sig" >/dev/null \
      && echo "r1 $(rid "$d") signed and verified: $(jq -c '[.files[].name]' "$d/release.json")"
    echo "formats.txt: $(wc -l <"$B/formats.txt") formats, 20.2 included"
  } 2>&1 | logto ;;
put)
  { stops || exit 1
    (cd "$B/r1" && find . -type f | sed 's#^\./##' | sort | while read -r f; do
      "$WRANGLER" r2 object put "$RELEASES/bm7sh-r1/$f" --file "$f" --remote >/dev/null 2>&1 && echo "put bm7sh-r1/$f" || echo "PUT FAILED bm7sh-r1/$f"
    done)
    echo "R1 $(rid "$B/r1")"
  } 2>&1 | logto ;;
roll)
  R=$(rid "$B/r1"); RL=$O/roll.log
  say() { echo "$(date -u +%FT%TZ) $*" | scrub | scrub2 | tee -a "$RL"; }
  say "release roll r1 $R"
  i=0; held=""; since=$(date +%s)
  while true; do
    v=$(summary 2>&1) || { say "view: $(echo "$v" | tail -1)"; sleep 30; continue; }
    if [ $((i % 5)) -eq 0 ]; then
      s=$(stops); ok=$?; say "$s; $v"
      [ $ok -eq 0 ] || { say "STOP: the \$8 stop; graft-ops' cron off"; cronoff | scrub | tee -a "$RL"; exit 1; }
    fi
    i=$((i + 1))
    cur=$(echo "$v" | jq -c .current)
    if [ "$cur" = null ]; then
      held=""
      pages
      a=$("$G" $C release roll "$R" --entries "$K/pages.json" --key "$W/customer.key" --edge "$EDGE" 2>&1)
      say "roll: $(echo "$a" | tr '\n' ' ')"
      echo "$a" | grep -q '"roll": *"done"' && { say "$(summary)"; say "DONE"; exit 0; }
    elif [ "$cur" != "$held" ]; then held=$cur; since=$(date +%s)
    elif [ $(($(date +%s) - since)) -gt 1800 ]; then say "STALL: $cur held 30 min; the row stops"; cronoff | scrub | tee -a "$RL"; exit 2
    fi
    sleep 60
  done ;;
tags)
  { for s in $(jq -r '.[].script' "$W/sites.json") "$WF" "$INSTALL-edge" "$OPS" "$FRONT"; do tag_of "$s"; done
    summary; echo "edge FORMATS_ENABLED has 20.2: $(live "$INSTALL-edge" FORMATS_ENABLED | tr , '\n' | grep -cx 20.2)"; stops
  } 2>&1 | logto ;;
seed) { stops || exit 1; echo "{\"edge\": \"$EDGE\", \"bed\": \"$W/bed.token\"}" >"$K/bed.json"
  J seed "$HOST_URL" "$EDGE" "$W/bed.token" "$K"; echo "seed exit $?"; } 2>&1 | logto ;;
before) { stops || exit 1; J keys "$HOST_URL" "$K" before; echo "exit $?"; } 2>&1 | logto ;;
enable)
  { stops || exit 1
    v=$(summary); echo "$v"
    want=$(rid "$B/r1" | cut -c1-8)
    echo "$v" | jq -e --arg r "$want" '[.site_release["0","1","2"]] | all(. == $r)' >/dev/null \
      || { echo "STOP: not every site reports R1 $want"; exit 1; }
    customer "{\"FormatsEnable\": {\"format\": \"20.2\", \"release_key\": \"$W/release.key\"}}" formats-enable-20.2
    summary | jq -c '{count, enabled}'
  } 2>&1 | logto ;;
after)
  { stops || exit 1
    echo "edge FORMATS_ENABLED has 20.2: $(live "$INSTALL-edge" FORMATS_ENABLED | tr , '\n' | grep -cx 20.2) (want 0)"
    # POINTER_TTL is 5 s: an isolate's view takes the entry within seconds. Up to six tries 10 s apart, each logged.
    for i in 1 2 3 4 5 6; do J keys "$HOST_URL" "$K" after && { echo "after: passed on try $i"; break; }; sleep 10; done
  } 2>&1 | logto ;;
git) { stops || exit 1; J git "$HOST_URL" "$K"; echo "exit $?"; } 2>&1 | logto ;;
j2) { stops || exit 1; J j2 "$HOST_URL" "$K"; echo "exit $?"; } 2>&1 | logto ;;
j4) { stops || exit 1; J j4 "$HOST_URL" "$K"; echo "exit $?"; } 2>&1 | logto ;;
actions)
  # One job on an unmodified actions/runner 2.338.2 in the orb, registered through the repository's admin route as
  # BF-54's runners were (the lead's ruling 1). hosted-run.mjs reads graft-m1's state, so its steps run here inline.
  { stops || exit 1
    node tests/m7/hosted/bm7sh-actions.mjs "$HOST_URL" "$K" "$HOME/.cache/bm7/runner" tests/m4/wp3/workflows/02-short.yml 2>&1 |
      sed -e "s#$EDGE#<edge>#g"
    echo "actions exit ${PIPESTATUS[0]}"
  } 2>&1 | logto ;;
revoke)
  { f=$K/$DEPLOY_NAME.json
    code() { curl -s -o /dev/null -w '%{http_code}' -H "Authorization: Bearer $(jq -r .result.value "$f")" "$CFAPI/tokens/verify"; }
    echo "deploy token before: $(code) (want 200)"
    revoke $DEPLOY_NAME; sleep 5
    c=$(code); echo "deploy token after: $c (want 401)"
    shred -u "$f"; echo "token file shredded"
    [ "$c" = 401 ]
  } 2>&1 | logto ;;
teardown)
  { zone_ok || exit 1
    cronoff
    INSTALL=$INSTALL GRAFT_EDGE=$EDGE BED_TOKEN_FILE=$W/bed.token python3 tests/fanout/teardown.py --sweep --shardkill 2>&1 | tail -4
    for q in $(api "/queues?per_page=1000" | jq -r --arg p "$INSTALL" '.result[] | select(.queue_name | startswith($p)) | .queue_id'); do
      for c in $(api "/queues/$q/consumers" | jq -r '.result[]?.consumer_id'); do api "/queues/$q/consumers/$c" -X DELETE | jq -c '{consumer_delete: .success}'; done
    done
    for s in $(names | jq -r '.[]'); do api "/workers/scripts/$s?force=true" -X DELETE | jq -c --arg s "$s" '{script: $s, deleted: .success, errors: [.errors[]?.code]}'; done
    for a in $(api /containers/applications | jq -r --arg p "$INSTALL" '.result[] | select(.name | startswith($p)) | .id'); do
      api "/containers/applications/$a" -X DELETE | jq -c '{container_app_deleted: .success}'
    done
    for b in $(api "/r2/buckets?per_page=1000" | jq -r --arg p "$INSTALL" '.result.buckets[] | select(.name | startswith($p)) | .name'); do
      o=$(R2_ACCOUNT=$CLOUDFLARE_ACCOUNT_ID R2_TOKEN_VAR=CLOUDFLARE_API_TOKEN python3 tests/m5/vaulthosted/r2.py "$b" empty 2>&1 | tail -1); echo "$b: $o"
      grep -q '"left": 0' <<<"$o" || { sleep 10; echo "$b: second empty $(R2_ACCOUNT=$CLOUDFLARE_ACCOUNT_ID R2_TOKEN_VAR=CLOUDFLARE_API_TOKEN python3 tests/m5/vaulthosted/r2.py "$b" empty 2>&1 | tail -1)"; }
    done
    # Terraform owns the buckets, queues, lifecycle rules, ruleset and custom domain; the zone stays.
    tf state rm cloudflare_zone.install 2>&1 | tail -1
    tf destroy -auto-approve -no-color -input=false 2>&1 | grep -E "Destroy complete|rror" | tail -6
    tf state list 2>&1 | head -5
    for q in $(api "/queues?per_page=1000" | jq -r --arg p "$INSTALL" '.result[] | select(.queue_name | startswith($p)) | .queue_id'); do
      api "/queues/$q" -X DELETE | jq -c '{queue_deleted: .success}'
    done
    for w in $(api "/workflows?per_page=100" | jq -r --arg p "$INSTALL" '.result[] | select(.name | startswith($p)) | .name'); do
      api "/workflows/$w" -X DELETE | jq -c --arg w "$w" '{workflow: $w, deleted: .success}'
    done
    bash tests/m7/wp7/teardown.sh vault "$VAULT" "$VAULT" 2>&1 | tail -4
    for n in deploy-token executor-key drain-key run-service-key read-token wrap-key-a; do
      id=$(secret_id "$INSTALL-$n"); [ -n "$id" ] && api "/secrets_store/stores/$STORE/secrets/$id" -X DELETE | jq -c --arg n "$n" '{secret: $n, deleted: .success}'
    done
    [ -s "$K/$DEPLOY_NAME.json" ] && { revoke $DEPLOY_NAME; shred -u "$K/$DEPLOY_NAME.json"; }
    [ -s "$K/$INSTALL-read.json" ] && { revoke "$INSTALL-read"; shred -u "$K/$INSTALL-read.json"; }
    sudo -n -E env "PATH=$PATH" "HOME=$HOME" npx --prefix tests/m0 wrangler containers images delete "$INSTALL-gitshard:$(cat "$K/image.tag")" 2>&1 | tail -1
    sleep 10
    echo "read-back: scripts $(names) containers $(api /containers/applications | jq -c --arg p "$INSTALL" '[.result[] | select(.name | startswith($p)) | .name]')" \
      "buckets $(api "/r2/buckets?per_page=1000" | jq -c --arg p "$INSTALL" '[.result.buckets[] | select(.name | startswith($p)) | .name]')" \
      "queues $(api "/queues?per_page=1000" | jq -c --arg p "$INSTALL" '[.result[] | select(.queue_name | startswith($p)) | .queue_name]')" \
      "workflows $(api "/workflows?per_page=100" | jq -c --arg p "$INSTALL" '[.result[] | select(.name | startswith($p)) | .name]')" \
      "secrets $(api "/secrets_store/stores/$STORE/secrets?per_page=100" | jq -c --arg p "$INSTALL" '[.result[] | select(.name | startswith($p)) | .name]')" \
      "tokens $(api "/tokens?per_page=50" | jq -c --arg p "$INSTALL" '[.result[] | select(.name | startswith($p)) | .name]')"
    echo "custom domains on the host: $(api "/workers/domains?hostname=$HOSTNAME_" | jq -c '[.result[]?.hostname]')"
    echo "zone http_ratelimit after: $(ratelimit) (want none)"
    stops
  } 2>&1 | logto ;;
spend)
  { stops; PREFIX=$INSTALL python3 tests/fanout/acctcost.py "$(cat "$O/start.iso")" | sed -n '1,6p' | grep -E "prefix|$INSTALL" | head -6; } 2>&1 | logto ;;
*) echo "phase: start keys image tf init sites genesis ops front vault seal bundles put roll tags seed before enable after git j2 j4 actions revoke teardown spend"; exit 2 ;;
esac
