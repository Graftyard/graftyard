#!/bin/bash
# BF-87 hosted on graft-m2b (tests/m7/results/bf87-plan.md), on the lead's GO of 2026-12-08: a $2 stop, a hard stop at
# 16:15Z and teardown by 16:30Z. The same shape as F229's row (tests/m7/wp12/f229row.sh): a new image, a site day from
# this tree with GC, inline GC and the change feed on, an edge day with the feed's EXPORT binding, a test-faults vault
# on the vault account, the row (tests/m7/wp15/bf87.mjs), then a site-off day with every variable the row added
# dropped, the edge rolled back, the export bucket emptied and deleted, and the vault Worker deleted. The vault
# bucket stays under its 35-day lock (the lead's ruling).
#
#   bash tests/m7/wp15/bf87row.sh state|image|exportbucket|site1|site1b|site2|edge|vaultrel|vault|siteoff|revert|vaultoff|exportoff|sweep|spend
#
# Logs go to tests/m7/raw/$RUN/<step>.log, scrubbed of both accounts, the subdomain, the customer key and home paths.
# The vault-only rerun (tests/m7/results/bf87-vault-rerun-plan.md) runs with RUN=bf87v VAULT=graft-m2b-vault2
# ROW_REPO=<bf87b> FEED1=0: site 1 without the feed, then site1b with it, so the feed first carries the row chain past
# its GcEvent::Start (F241).
# Needs CLOUDFLARE_*, CLOUDFLARE_VAULT_*, CF_WORKERS_SUBDOMAIN, ~/.graft-m2b and tests/m0's wrangler.
set -uo pipefail
STEP=${1:?step}
REPO=$(cd "$(dirname "$0")/../../.." && pwd); cd "$REPO"
RUN=${RUN:-bf87}
O=$REPO/tests/m7/raw/$RUN; mkdir -p "$O"
W=$HOME/.graft-$RUN; mkdir -p "$W"; chmod 700 "$W"
M=$HOME/.graft-m2b
EDGE=graft-m2b-edge; EH=$EDGE.$CF_WORKERS_SUBDOMAIN.workers.dev
SITES="graft-m2b-site-a graft-m2b-site-b graft-m2b-site-c"
EXPORT=graft-m2b-export; VAULT=${VAULT:-graft-m2b-vault}
ROW_REPO=${ROW_REPO:-65560}
STOP=${STOP:-2}; HARD=${HARD:-16:15}
# A stop the lead raised mid-row ($W/stop, a dollar figure): each step and spend check reads it, so the running row
# takes it without a restart, which would tear the row down.
[ -s "$W/stop" ] && STOP=$(tr -dc '0-9.' <"$W/stop")
B="https://api.cloudflare.com/client/v4/accounts/$CLOUDFLARE_ACCOUNT_ID"
api() { curl -s -m 120 -H "Authorization: Bearer $CLOUDFLARE_API_TOKEN" "$B$1" "${@:2}"; }
source "$REPO/tests/fanout/live.sh"
CK=$(live_settings $EDGE 2>/dev/null | jq -r '.result.bindings[] | select(.name == "GRAFTYARD_CUSTOMER_KEY") | .text' | cut -c1-8)
scrub() { sed -E -e "s/$CLOUDFLARE_ACCOUNT_ID/<install-account>/g" -e "s/$CLOUDFLARE_VAULT_ACCOUNT_ID/<vault-account>/g" \
  -e "s/$CF_WORKERS_SUBDOMAIN/<sub>/g" -e "s#$HOME/#~/#g" -e "s#$REPO/#<checkout>/#g" -e "s/${CK:-x^}[0-9a-f]*(\.\.\.)?/<customer-key>/g"; }
N=$(ls "$O" | grep -c "^$STEP" || true)
L="$O/$STEP$( [ "$N" -gt 0 ] && echo "-$((N + 1))" ).log"
log() { { date -u +%FT%TZ; git rev-parse --short HEAD; cat; } | scrub >"$L"; cat "$L"; }
deployment() { api "/workers/scripts/$1/deployments" | jq -c --arg n "$1" '.result.deployments[0] | {script: $n, created_on, versions: [.versions[]? | "\(.version_id) \(.percentage)"]}'; }
plain() { live_settings "$1" | jq -c '[.result.bindings[] | select(.type == "plain_text") | {(.name): .text}] | add'; }
bindings() { live_settings "$1" | jq -S -c '[.result.bindings[] | {name, type} + (if .type == "plain_text" then {text} else {} end)] | sort_by(.name)'; }
# Cost from the row's own start ($W/since, written by `state`), else since midnight UTC, so a row that crosses
# midnight still counts from where it began.
since() { cat "$W/since" 2>/dev/null || date -u +%Y-%m-%dT00:00:00Z; }
cost() { PREFIX=graft-m2b python3 tests/fanout/acctcost.py "$(since)" | head -1 | jq -r '.prefix_usd // 0'; }
vcost() { CLOUDFLARE_ACCOUNT_ID=$CLOUDFLARE_VAULT_ACCOUNT_ID CLOUDFLARE_API_TOKEN=$CLOUDFLARE_VAULT_API_TOKEN \
  python3 tests/fanout/acctcost.py "$(since)" | head -1 | jq -r '.usd // .total_usd // 0'; }
spend() {
  local day v; day=$(cost); v=$(vcost 2>/dev/null || echo 0)
  if [ -s "$W/cost.start" ]; then
    local s vs row; s=$(cat "$W/cost.start"); vs=$(cat "$W/vcost.start" 2>/dev/null || echo 0)
    row=$(python3 -c "print(round(($day - $s) + ($v - $vs), 3))")
    echo "graft-m2b today \$$day, vault account today \$$v; the row \$$row (stop \$$STOP); now $(date -u +%H:%M) (hard stop $HARD)"
    python3 -c "import sys; sys.exit(0 if $row < $STOP else 1)" || echo "STOP: past \$$STOP"
    if [ -n "${HARD_EPOCH:-}" ]; then [ "$(date +%s)" -lt "$HARD_EPOCH" ] || echo "STOP: past $HARD"
    else [ "$(date -u +%H:%M)" \< "$HARD" ] || echo "STOP: past $HARD"; fi
  else echo "graft-m2b today \$$day, vault account today \$$v"; fi
}
stopped() { spend | tee /dev/stderr | grep -q "^STOP" && { echo "not run: past a stop"; return 0; }; return 1; }
running() { for a in $(api "/containers/applications" | jq -r '.result[] | select(.name | test("^graft-m2b-")) | .id'); do
  api "/containers/applications/$a/instances?per_page=1000" | jq -r '.result.instances[]? // .instances[]? | select(.status.state == "running") | .name'; done | wc -l; }
IMG() { sed "s/<install-account>/$CLOUDFLARE_ACCOUNT_ID/" "$O/image.txt"; }

# A site day from this tree's build (--skip-build): every live plain-text var of site a but the ones deploy.mjs writes,
# minus $DROP, plus the arguments given; the bf87 image.
siteday() {
  live_guard $SITES
  [ "$STEP" = siteoff ] || ! stopped || exit 3
  [ -s workers/site/build/index.js ] || { echo "no site build: run worker-build --release --features test-faults in workers/site"; exit 1; }
  local img; img=$(IMG); [ -n "$img" ] || { echo "no image: run the image step"; exit 1; }
  for s in $SITES; do echo "before $(deployment $s) $(plain $s | jq -c 'del(.GRAFTYARD_INSTALL, .GRAFTYARD_SITES, .GRAFTYARD_CUSTOMER_KEY)')"; done
  local keep=()
  while IFS= read -r kv; do keep+=(--var "$kv"); done < <(plain graft-m2b-site-a | jq -r --arg d "${DROP:-^$}" \
    'to_entries[] | select(.key | test("^(SITE_ID|GRAFTYARD_INSTALL|GRAFTYARD_SITES|GRAFTYARD_CUSTOMER_KEY|GRAFTYARD_EXPORT)$") | not)
     | select(.key | test($d) | not) | "\(.key)=\(.value)"')
  keep+=("$@")
  echo "args: ${keep[*]}"
  echo "image: $(echo "$img" | sed 's/\(sha256:.\{12\}\).*/\1.../; s#registry.cloudflare.com/[^/]*/#registry/#')"
  (BED_TOKEN_FILE=$M/bed.token node workers/site/deploy.mjs "$M/sites.json" --test-faults --anchor "$M/install.toml" \
    --image "$img" --skip-build "${keep[@]}" >"$W/site.deploy.raw" 2>&1); local rc=$?; echo "deploy exit $rc"
  grep -E "Current Version|rror" "$W/site.deploy.raw" | sed 's/\x1b\[[0-9;]*m//g' | tail -8
  for s in $SITES; do echo "after $(deployment $s) $(plain $s | jq -c 'del(.GRAFTYARD_INSTALL, .GRAFTYARD_SITES, .GRAFTYARD_CUSTOMER_KEY)')"; done
  echo "site a EXPORT binding: $(live_settings graft-m2b-site-a | jq -c '[.result.bindings[] | select(.name == "EXPORT") | .bucket_name]')"
  [ "$rc" = 0 ] && python3 tests/m4/wp3/readers.py record m2b "$(git rev-parse HEAD)" $SITES
  sleep 10; echo "GET /api/v3/meta on m2b: $(curl -s -o /dev/null -w '%{http_code}' -H 'user-agent: graftyard-bf87/1' "https://$EH/api/v3/meta")"
  spend
}

case $STEP in
spend) { spend; } 2>&1 | log ;;
state)
  { echo "$(deployment $EDGE)"
    echo "  vars $(plain $EDGE | jq -c 'del(.GRAFTYARD_SITES, .GRAFTYARD_CUSTOMER_KEY, .LOGINS) | with_entries(.value |= .[0:60])')"
    for s in $SITES; do echo "$(deployment $s)"; echo "  vars $(plain $s | jq -c 'del(.GRAFTYARD_SITES, .GRAFTYARD_INSTALL, .GRAFTYARD_CUSTOMER_KEY)')"; done
    echo "shard containers running: $(running)"
    [ -s "$W/since" ] || date -u +%Y-%m-%dT%H:%M:%SZ >"$W/since"
    [ -s "$W/cost.start" ] || cost >"$W/cost.start"
    [ -s "$W/vcost.start" ] || { vcost >"$W/vcost.start" 2>/dev/null || echo 0 >"$W/vcost.start"; }
    [ -s "$W/edge.version" ] || live_version $EDGE >"$W/edge.version"
    [ -s "$W/edge.bindings.json" ] || bindings $EDGE >"$W/edge.bindings.json"
    echo "revert to $EDGE $(cat "$W/edge.version"), $(jq length "$W/edge.bindings.json") bindings saved"
    spend
  } 2>&1 | log ;;
image)
  { stopped && exit 3
    bin=$(mktemp -d); printf '#!/bin/sh\nexec sudo -n docker "$@"\n' >"$bin/docker"; chmod +x "$bin/docker"
    sudo -n docker build -q -t graft-m1-site-gitshard-git:bf87 containers/git && \
      (cd tests/m0 && WRANGLER_DOCKER_BIN="$bin/docker" npx wrangler containers push graft-m1-site-gitshard-git:bf87); echo "push exit $?"
    sudo -n docker inspect --format '{{join .RepoDigests "\n"}}' graft-m1-site-gitshard-git:bf87 | grep -E '^registry.cloudflare.com/' | head -1 \
      | sed "s/$CLOUDFLARE_ACCOUNT_ID/<install-account>/" >"$O/image.txt"
    cat "$O/image.txt"; rm -rf "$bin"
    spend
  } 2>&1 | log ;;
exportbucket)
  { stopped && exit 3
    api /r2/buckets -X POST -H 'content-type: application/json' -d "{\"name\":\"$EXPORT\",\"locationHint\":\"enam\"}" | jq -c '{created: .success, errors: [.errors[]?.code]}'
    spend
  } 2>&1 | log ;;
site1)
  { feed=(--export-bucket $EXPORT); [ "${FEED1:-1}" = 0 ] && feed=()
    siteday "${feed[@]}" --var GRAFTYARD_GC=1 --var GRAFTYARD_ROLLUP=1 --var GRAFTYARD_INLINE_GC=1 \
      --var "GRAFTYARD_GC_CHAINS=$ROW_REPO"; } 2>&1 | log ;;
site1b)
  # The rerun's second half of site 1: the same variables, now with the feed (the live ones carry over).
  { siteday --export-bucket $EXPORT; } 2>&1 | log ;;
site2)
  # Expiry's own switch, as BF-84's and gcon2's second site day (tests/m7/wp12/days.sh): without it a run writes the
  # cut objects to a cruft generation and never expires it. 32.53 is already enabled. The feed stays bound.
  { siteday --export-bucket $EXPORT --var GRAFTYARD_GC_EXPIRE=1; } 2>&1 | log ;;
siteoff)
  { DROP='^GRAFTYARD_(GC|ROLLUP|INLINE_GC|GC_CHAINS|GC_EXPIRE)$' siteday; } 2>&1 | log ;;
edge)
  { LIVE_SETTINGS_OK=1 live_guard $EDGE
    stopped && exit 3
    before=$(plain $EDGE)
    echo "$before" | jq -S 'del(.GRAFTYARD_SITES)' >"$W/edge.before.json"
    keep=()
    while IFS= read -r kv; do keep+=(--var "$kv"); done < <(echo "$before" | jq -r '
      to_entries[] | select(.key | test("^(GRAFTYARD_SITES|GRAFTYARD_INSTALL|GRAFTYARD_CUSTOMER_KEY|GRAFTYARD_GENESIS.*|OPS_SCRIPT|PLAN|SSH_OPTION|SSH_HOST_KEYS|EDGE_CAP_BYTES|PART_BYTES|HOST)$") | not)
      | "\(.key)=\(.value)"')
    echo "kept as live: $(printf '%s ' "${keep[@]}" | grep -o -- '--var [A-Z_0-9]*' | cut -c7- | tr '\n' ' ')"
    echo "before $(deployment $EDGE)"
    (unset CARGO_TARGET_DIR; CARGO_INCREMENTAL=0 node tests/m1/integ/deploy-edge.mjs "$M/sites.json" $EDGE --test-faults \
      --anchor "$M/install.toml" --ops graft-m2b-ops --pages graft_m2b_pages --traffic graft_m2b_traffic \
      --export-bucket $EXPORT "${keep[@]}" >"$W/edge.deploy.raw" 2>&1)
    echo "deploy exit $?"
    grep -E "Current Version|rror" "$W/edge.deploy.raw" | sed 's/\x1b\[[0-9;]*m//g' | tail -4
    plain $EDGE | jq -S 'del(.GRAFTYARD_SITES)' >"$W/edge.after.json"
    echo "plain-text diff (none expected):"; diff "$W/edge.before.json" "$W/edge.after.json" | grep '^[<>]' | cut -c1-300
    echo "binding names added or dropped: $(jq -nc --argjson a "$(cat "$W/edge.bindings.json")" --argjson b "$(bindings $EDGE)" \
      '{added: ([$b[].name] - [$a[].name]), dropped: ([$a[].name] - [$b[].name])}')"
    echo "after $(deployment $EDGE)"
    sleep 10; echo "GET /api/v3/meta on m2b: $(curl -s -o /dev/null -w '%{http_code}' -H 'user-agent: graftyard-bf87/1' "https://$EH/api/v3/meta")"
    spend
  } 2>&1 | log ;;
vaultrel)
  # The test-faults vault build (built first into $W/vaultbuild), as a release signed by graft-m2b's release key.
  { R=$W/vaultrel; rm -rf "$R"; mkdir -p "$R/vault"
    cp "$W/vaultbuild/index.js" "$R/vault/entry.js"; cp "$W/vaultbuild/index_bg.wasm" "$R/vault/"
    python3 - "$R" "bf87-vault $(git rev-parse --short HEAD) test-faults" <<'PY'
import hashlib, json, os, sys
d, label = sys.argv[1], sys.argv[2]
files = [{"name": os.path.relpath(os.path.join(r, n), d), "sha256": hashlib.sha256(open(os.path.join(r, n), "rb").read()).hexdigest()}
         for r, _, ns in os.walk(d) for n in ns if n not in ("release.json", "release.sig")]
open(f"{d}/release.json", "wb").write(json.dumps({"files": sorted(files, key=lambda f: f["name"]), "label": label}, sort_keys=True).encode())
PY
    openssl pkeyutl -sign -rawin -inkey "$M/release.key" -in "$R/release.json" -out "$R/release.sig" && echo "signed $(jq -c '[.files[].name]' "$R/release.json")"
  } 2>&1 | log ;;
vault)
  { stopped && exit 3
    (cd "$M" && "$REPO/target/release/graftyard" --config install.toml vault init --account "$CLOUDFLARE_VAULT_ACCOUNT_ID" --key customer.key \
      --release "$W/vaultrel" --release-key release.pub --bucket $VAULT --script $VAULT --edge "https://$EH" --days 2)
    echo "vault init exit $?"
    lock=$(R2_ACCOUNT=$CLOUDFLARE_VAULT_ACCOUNT_ID R2_TOKEN_VAR=CLOUDFLARE_VAULT_API_TOKEN python3 tests/m5/vaulthosted/r2.py $VAULT lock-get | tail -1)
    echo "$lock"
    spend
    # Every prefix the vault writes is locked, `stripped/` among them (the first rerun's stale CLI wrote 4).
    echo "$lock" | jq -e '[.rules[]?.prefix] | sort == ["entries/","feed/","pack/","snapshot/","stripped/"]' >/dev/null \
      && echo "lock rules: 5, stripped/ included" || { echo "STOP: the vault's lock rules are not the 5 LOCKED prefixes"; exit 4; }
  } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
running)
  # graft-m2b's running shard containers outside the row network (KEEP_NET), unlogged: the rerun's watch reads it
  # every minute. The row network has one shard per site, which the reaper keeps.
  for a in $(api "/containers/applications" | jq -r '.result[] | select(.name | test("^graft-m2b-")) | .id'); do
    api "/containers/applications/$a/instances?per_page=1000" | jq -r '.result.instances[]? // .instances[]? | select(.status.state == "running") | .name'
  done | grep -v "#net:${KEEP_NET:-${ROW_REPO:-x}}$" | wc -l ;;
vaultcronoff)
  # The vault's cron only, first in teardown, so no pass runs while the rest comes down.
  { curl -s -X PUT -H "Authorization: Bearer $CLOUDFLARE_VAULT_API_TOKEN" -H 'content-type: application/json' -d '[]' \
      "https://api.cloudflare.com/client/v4/accounts/$CLOUDFLARE_VAULT_ACCOUNT_ID/workers/scripts/$VAULT/schedules" |
      jq -c '{schedules_cleared: .success, errors: [.errors[]?.code]}'
  } 2>&1 | log ;;
vaultsnap)
  { R2_ACCOUNT=$CLOUDFLARE_VAULT_ACCOUNT_ID R2_TOKEN_VAR=CLOUDFLARE_VAULT_API_TOKEN python3 tests/m5/vaulthosted/r2.py $VAULT snap "$W/vault-snap.json" | tail -1
    jq -c 'to_entries | group_by(.key | split("/")[0]) | map({(.[0].key | split("/")[0]): length}) | add' "$W/vault-snap.json"
    jq -r 'keys[] | select(startswith("stripped/") or startswith("feed/"))' "$W/vault-snap.json"
  } 2>&1 | log ;;
revert)
  { v=$(cat "$W/edge.version"); echo "rollback $EDGE to $v"
    (cd tests/m0 && npx wrangler rollback "$v" --name $EDGE --message "BF-87 row revert" -y >"$W/edge.rollback.raw" 2>&1)
    echo "rollback exit $?"
    echo "after $(deployment $EDGE)"
    echo "bindings same as before the row: $( [ "$(bindings $EDGE)" = "$(cat "$W/edge.bindings.json")" ] && echo yes || echo NO)"
    spend
  } 2>&1 | log ;;
vaultoff)
  # The vault Worker only: its cron stops. The bucket stays under its lock (the lead's ruling), its keys listed.
  { curl -s -X DELETE -H "Authorization: Bearer $CLOUDFLARE_VAULT_API_TOKEN" \
      "https://api.cloudflare.com/client/v4/accounts/$CLOUDFLARE_VAULT_ACCOUNT_ID/workers/scripts/$VAULT?force=true" |
      jq -c --arg s $VAULT '{script: $s, deleted: .success, errors: [.errors[]?.code]}'
    R2_ACCOUNT=$CLOUDFLARE_VAULT_ACCOUNT_ID R2_TOKEN_VAR=CLOUDFLARE_VAULT_API_TOKEN python3 tests/m5/vaulthosted/r2.py $VAULT snap "$W/vault-final.json" | tail -1
    jq -c 'to_entries | group_by(.key | split("/")[0]) | map({(.[0].key | split("/")[0]): length}) | add' "$W/vault-final.json"
    R2_ACCOUNT=$CLOUDFLARE_VAULT_ACCOUNT_ID R2_TOKEN_VAR=CLOUDFLARE_VAULT_API_TOKEN python3 tests/m5/vaulthosted/r2.py $VAULT lock-get | tail -1
  } 2>&1 | log ;;
exportoff)
  { r2() { R2_ACCOUNT=$CLOUDFLARE_ACCOUNT_ID R2_TOKEN_VAR=CLOUDFLARE_API_TOKEN python3 tests/m5/vaulthosted/r2.py $EXPORT "$@" 2>&1 | tail -1; }
    o=$(r2 empty); echo "empty: $o"; grep -q '"left": 0' <<<"$o" || { sleep 10; echo "second empty: $(r2 empty)"; }
    echo "delete: $(r2 bucket-delete)"
    sleep 5; echo "left: $(api "/r2/buckets?per_page=1000" | jq -c --arg b $EXPORT '[.result.buckets[].name | select(. == $b)]')"
  } 2>&1 | log ;;
sweep)
  { GRAFT_EDGE=https://$EH INSTALL=graft-m2b BED_TOKEN_FILE=$M/bed.token python3 tests/fanout/teardown.py --sweep
    rc=$?; echo "sweep exit $rc"
    left=$(running); echo "shard containers running: $left"
    spend
    [ "$rc" = 0 ] && [ "$left" = 0 ] || { echo "SWEEP FAILED: $left shard containers still running"; exit 2; }
  } 2>&1 | log ;;
*) echo "step: state image exportbucket site1 site1b site2 edge vaultrel vault vaultcronoff vaultsnap siteoff revert vaultoff exportoff sweep spend"; exit 2 ;;
esac
