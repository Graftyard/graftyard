#!/bin/bash
# F318 on graft-m2b (decisions/OPEN-QUESTIONS.md, F318; the lead's GO of 2026-12-18, stop $1): the design alarms and
# the status pull reach the install's pager. One step per call, logged to tests/m8/raw/f318/<step>.log, scrubbed;
# `chain` runs them in order as one self-tearing row.
#
#   bash tests/m8/wp2/f318.sh state|setup|site|vault|bundle|runners|smoke|ops|watch|teardown|readback|spend|chain
#
#   state     versions and bindings of the sites and graft-m2b-ops, the vault account's scripts; the row's start
#   setup     a read token (Analytics Read, R2 and Workers Scripts Read, Containers Read), a webhook.site bin as the
#             pager destination, and an executor key that is no seed (so the executor never acts); each as a Secrets
#             Store secret named graft-m2b-f318-*, and the status token, all in 0600 files under ~/.graft-f318
#   site      a site day from this tree's test-faults build with every live var, the live image, and --pages
#             graft_m2b_pages (the sites' design alarms page through the pager)
#   vault     a new vault graft-m2b-vault14 (bucket and Worker) from `graftyard vault init --status-token-file`
#   bundle    graft-runners' bundle from this tree ($0): worker-build, deploy.mjs --config-only, wrangler --dry-run
#   runners   graft-runners in the runner account from `graftyard runners init` with the bundle, the image its live
#             version runs (unchanged), a new webhook secret and the status token; its version and bindings are
#             recorded first, so `versions deploy` back to it is the rollback. Then the App's hook gets the new secret
#             (GHES's PATCH /app/hook/config under the App JWT, the secret only, URL unchanged) and GET /status is read with the token
#             and without. The secret and token stay in ~/.graft-m4a/hosted (0600): they are graft-runners' live ones
#   smoke     one hosted smoke job on graft-m4a (tests/m5/a17/hrak.mjs) through the new version, then its repository
#             deleted and m4a's shards swept
#   ops       graft-m2b-ops as the executor Worker with PAGES, the read token, PAGER_DEST, VAULT_STATUS_* and
#             RUNNERS_STATUS_*
#   watch     for WATCH_MIN minutes: the vault's and graft-runners' GET /status with the token and without, and the
#             pages the bin got
#   fault     the status pull's page, forced: the vault Worker deleted while graft-m2b-ops still reads it, then up to
#             FAULT_MIN (8) minutes for a "vault status unread" page raised after it in the bin, and no graft-runners
#             page in the whole row
#   teardown  graft-m2b-ops back to the minting Worker it was (no cron), the vault Worker deleted and its bucket left
#             under its lock, the secrets deleted and the read token revoked, the bin deleted; the sites keep PAGES;
#             graft-runners keeps the new version (its rollback is `versions deploy` to runners.version)
#   readback  what is left by prefix on both accounts
# Never touches the zone, Terraform, graft-m7h-vault or graft-m2b-vault2.
set -uo pipefail
STEP=${1:?step}
REPO=$(cd "$(dirname "$0")/../../.." && pwd); cd "$REPO"
O=$REPO/tests/m8/raw/f318; mkdir -p "$O"
W=$HOME/.graft-f318; mkdir -p "$W"; chmod 700 "$W"
M=$HOME/.graft-m2b
EDGE=graft-m2b-edge; EH=$EDGE.$CF_WORKERS_SUBDOMAIN.workers.dev
SITES="graft-m2b-site-a graft-m2b-site-b graft-m2b-site-c"
VAULT=${VAULT:-graft-m2b-vault14}
case $VAULT in graft-m2b-vault2 | graft-m7h-vault) echo "refused: $VAULT is not this row's"; exit 2 ;; esac
P=graft-m2b-f318
STOP=${STOP:-1}; WALL=${WALL:-7200}
B="https://api.cloudflare.com/client/v4/accounts/$CLOUDFLARE_ACCOUNT_ID"
VB="https://api.cloudflare.com/client/v4/accounts/$CLOUDFLARE_VAULT_ACCOUNT_ID"
RB="https://api.cloudflare.com/client/v4/accounts/$CLOUDFLARE_RUNNER_ACCOUNT_ID"
H=$HOME/.graft-m4a/hosted
RUNNERS_URL=https://graft-runners.$CF_RUNNER_WORKERS_SUBDOMAIN.workers.dev
api() { curl -s -m 120 -H "Authorization: Bearer $CLOUDFLARE_API_TOKEN" "$B$1" "${@:2}"; }
vapi() { curl -s -m 120 -H "Authorization: Bearer $CLOUDFLARE_VAULT_API_TOKEN" "$VB$1" "${@:2}"; }
rapi() { curl -s -m 120 -H "Authorization: Bearer $CLOUDFLARE_RUNNER_API_TOKEN" "$RB$1" "${@:2}"; }
source "$REPO/tests/fanout/live.sh"
STORE=$(api /secrets_store/stores | jq -r '.result[] | select(.name | startswith("graft-ops-01m6")) | .id')
CK=$(live_settings $EDGE 2>/dev/null | jq -r '.result.bindings[] | select(.name == "GRAFTYARD_CUSTOMER_KEY") | .text' | cut -c1-8)
scrub() { sed -E -e "s/$CLOUDFLARE_ACCOUNT_ID/<install-account>/g" -e "s/$CLOUDFLARE_VAULT_ACCOUNT_ID/<vault-account>/g" \
  -e "s/$CLOUDFLARE_RUNNER_ACCOUNT_ID/<runner-account>/g" -e "s/$CF_RUNNER_WORKERS_SUBDOMAIN/<runner-sub>/g" \
  -e "s/$CF_WORKERS_SUBDOMAIN/<sub>/g" -e "s#$HOME/#~/#g" -e "s#$REPO/#<checkout>/#g" -e "s/${STORE:-x^}/<store>/g" \
  -e "s/${CK:-x^}[0-9a-f]*(\.\.\.)?/<customer-key>/g" -e "s#webhook.site/(token/)?[0-9a-f-]{36}#webhook.site/<bin>#g"; }
N=$(ls "$O" | grep -c "^$STEP" || true)
L="$O/$STEP$( [ "$N" -gt 0 ] && echo "-$((N + 1))" ).log"
log() { { date -u +%FT%TZ; git rev-parse --short HEAD; cat; } | scrub >"$L"; cat "$L"; }
deployment() { api "/workers/scripts/$1/deployments" | jq -c --arg n "$1" '.result.deployments[0] | {script: $n, created_on, versions: [.versions[]? | "\(.version_id[0:8]) \(.percentage)"]}'; }
plain() { live_settings "$1" | jq -c '[.result.bindings[] | select(.type == "plain_text") | {(.name): .text}] | add'; }
names() { live_settings "$1" | jq -c '[.result.bindings[] | "\(.name):\(.type)"] | sort'; }
cost() { PREFIX=$1 python3 tests/fanout/acctcost.py "$(cat "$W/since")" | head -1 | jq -r '.prefix_usd // 0'; }
vcost() { CLOUDFLARE_ACCOUNT_ID=$CLOUDFLARE_VAULT_ACCOUNT_ID CLOUDFLARE_API_TOKEN=$CLOUDFLARE_VAULT_API_TOKEN \
  python3 tests/fanout/acctcost.py "$(cat "$W/since")" | head -1 | jq -r '.usd // .total_usd // 0'; }
rcost() { CLOUDFLARE_ACCOUNT_ID=$CLOUDFLARE_RUNNER_ACCOUNT_ID CLOUDFLARE_API_TOKEN=$CLOUDFLARE_RUNNER_API_TOKEN \
  python3 tests/fanout/acctcost.py "$(cat "$W/since")" | head -1 | jq -r '.usd // 0'; }
# The lead's $1 stop counts graft-m2b, graft-m4a (the smoke job's install), the vault account and the whole runner
# account together.
spend() {
  [ -s "$W/since" ] || { echo "no row start: run state"; return; }
  local c a v r el; c=$(cost graft-m2b); a=$(cost graft-m4a); v=$(vcost 2>/dev/null || echo 0)
  r=$(rcost 2>/dev/null || echo 0); el=$(( $(date +%s) - $(cat "$W/t.start") ))
  local row; row=$(python3 -c "print(round($c + $a + $v + $r, 3))")
  echo "the row: graft-m2b \$$c, graft-m4a \$$a, vault account \$$v, runner account \$$r, \$$row (stop \$$STOP); ${el} s of ${WALL} s"
  python3 -c "import sys; sys.exit(0 if $row < $STOP else 1)" || echo "STOP: past \$$STOP"
  [ "$el" -lt "$WALL" ] || echo "STOP: past ${WALL} s"
}
stopped() { spend | tee /dev/stderr | grep -q "^STOP" && { echo "not run: past a stop"; return 0; }; return 1; }
secret_id() { api "/secrets_store/stores/$STORE/secrets?per_page=100" | jq -r --arg n "$1" '.result[] | select(.name == $n) | .id'; }
# put_secret <name> <file holding the value>: the value goes up on stdin's JSON, never in argv or a log.
put_secret() {
  [ -n "$(secret_id "$1")" ] && { echo "{\"secret\": \"$1\", \"kept\": true}"; return; }
  jq -Rsc --arg n "$1" '[{name: $n, value: (. | rtrimstr("\n")), scopes: ["workers"]}]' "$2" |
    api "/secrets_store/stores/$STORE/secrets" -X POST -H 'content-type: application/json' --data-binary @- |
    jq -c --arg n "$1" '{secret: $n, ok: .success, errors: [.errors[]?.code]}'
}
IMG() { sed "s/<install-account>/$CLOUDFLARE_ACCOUNT_ID/" "$REPO/tests/m7/raw/vault13/image.txt"; }
VURL() { echo "https://$VAULT.$(vapi /workers/subdomain | jq -r .result.subdomain).workers.dev"; }
bin_requests() { curl -s -m 30 "https://webhook.site/token/$(jq -r .uuid "$W/webhook.json")/requests?per_page=50&sorting=newest"; }
# The pager's webhook body is {"install", "page": {"source", "line", "id", "at"}} (graftyard_release::pager::Dest::send).
bin_pages() { bin_requests | jq -c '[.data[]? | .content | fromjson? | {source: .page.source, at: .page.at, line: (.page.line // "" | .[0:160])}]'; }

case $STEP in
spend) { spend; } 2>&1 | log ;;
state)
  { for s in $SITES graft-m2b-ops; do echo "$(deployment $s)"; echo "  bindings $(names $s)"; done
    echo "ops crons: $(api /workers/scripts/graft-m2b-ops/schedules | jq -c '[.result.schedules[]?.cron]')"
    echo "vault account scripts: $(vapi /workers/scripts | jq -c '[.result[].id]')"
    echo "vault account buckets: $(vapi '/r2/buckets?per_page=1000' | jq -c '[.result.buckets[].name]')"
    [ -s "$W/since" ] || date -u +%Y-%m-%dT%H:%M:%SZ >"$W/since"
    [ -s "$W/t.start" ] || date +%s >"$W/t.start"
    [ -s "$W/ops.version" ] || live_version graft-m2b-ops >"$W/ops.version"
    rd=$(rapi /workers/scripts/graft-runners/deployments | jq -c '.result.deployments[0]')
    [ -s "$W/runners.version" ] || echo "$rd" | jq -r '.versions[0].version_id' >"$W/runners.version"
    [ -s "$W/runners.image" ] || rapi "/workers/scripts/graft-runners/versions/$(cat "$W/runners.version")" |
      jq -r '.result.resources.script_runtime.containers[0].images.runner' >"$W/runners.image"
    rapi /workers/scripts/graft-runners/settings | jq -c '{bindings: [.result.bindings[] | {name, type} + (if .type == "plain_text" then {text} else {} end)]}' >"$W/runners.bindings"
    [ -s "$W/runners.json" ] || jq '{script: "graft-runners", graftyard_url: (.bindings[] | select(.name == "GRAFTYARD_URL") | .text),
        app_id: (.bindings[] | select(.name == "HOSTED_RUNNERS_APP_ID") | .text | tonumber),
        owners: (.bindings[] | select(.name == "HOSTED_OWNERS") | .text | fromjson),
        account_vcpu: (.bindings[] | select(.name == "ACCOUNT_VCPU") | .text | tonumber),
        app_key: "unused/HostedRunnersAppKey"}' "$W/runners.bindings" >"$W/runners.json"
    echo "graft-runners $(echo "$rd" | jq -c '{created_on, versions: [.versions[] | "\(.version_id[0:8]) \(.percentage)"]}'), image $(sed 's/.*@//' "$W/runners.image" | cut -c1-19)"
    echo "  bindings $(jq -c '[.bindings[] | "\(.name):\(.type)"] | sort' "$W/runners.bindings")"
    echo "  rollback: wrangler versions deploy $(cat "$W/runners.version")@100% --name graft-runners"
    echo "graft-m2b-ops revert to $(cat "$W/ops.version")"
    spend
  } 2>&1 | log ;;
setup)
  { stopped && exit 3
    PG=$(api /tokens/permission_groups)
    pg() { for n in "$@"; do echo "$PG" | jq -r --arg n "$n" '.result[] | select(.name == $n) | .id'; done; }
    if ! jq -e .success "$W/read.json" >/dev/null 2>&1; then
      groups=$(printf '{"id":"%s"},' $(pg "Workers R2 Storage Read" "Account Analytics Read" "Workers Scripts Read" "Workers Containers Read"))
      ( umask 077; jq -nc --arg n "$P-read" --arg a "com.cloudflare.api.account.$CLOUDFLARE_ACCOUNT_ID" --argjson g "[${groups%,}]" \
          '{name: $n, policies: [{effect: "allow", resources: {($a): "*"}, permission_groups: $g}]}' |
        api /tokens -X POST -H 'content-type: application/json' --data-binary @- >"$W/read.json" )
    fi
    jq -c '{read_token: .success, errors: [.errors[]?.code]}' "$W/read.json"
    ( umask 077
      jq -r .result.value "$W/read.json" >"$W/read.value"
      [ -s "$W/webhook.json" ] || curl -s -m 30 -X POST https://webhook.site/token -H 'content-type: application/json' \
        --data '{"default_status": 200, "expiry": false}' >"$W/webhook.json"
      jq -c '{kind: "webhook", url: "https://webhook.site/\(.uuid)"}' "$W/webhook.json" | jq -r tojson | jq -r . >"$W/dest.value"
      echo "not-a-seed: the executor pages and acts on nothing" >"$W/trip.value"
      [ -s "$W/status.token" ] || openssl rand -hex 32 >"$W/status.token" )
    put_secret $P-read-token "$W/read.value"
    put_secret $P-pager-dest "$W/dest.value"
    put_secret $P-executor-trip "$W/trip.value"
    put_secret $P-vault-status "$W/status.token"
    ( umask 077; [ -s "$H/runners-status.token" ] || openssl rand -hex 32 >"$H/runners-status.token" )
    put_secret $P-runners-status "$H/runners-status.token"
    echo "bin: $(jq -r '.uuid | length' "$W/webhook.json") chars"
  } 2>&1 | log ;;
site)
  { live_guard $SITES
    stopped && exit 3
    [ -s workers/site/build/index.js ] || { echo "no site build: worker-build --release --features test-faults in workers/site"; exit 1; }
    img=$(IMG); [ -n "$img" ] || { echo "no image"; exit 1; }
    for s in $SITES; do echo "before $(deployment $s)"; done
    keep=()
    while IFS= read -r kv; do keep+=(--var "$kv"); done < <(plain graft-m2b-site-a | jq -r \
      'to_entries[] | select(.key | test("^(SITE_ID|GRAFTYARD_INSTALL|GRAFTYARD_SITES|GRAFTYARD_CUSTOMER_KEY)$") | not) | "\(.key)=\(.value)"')
    echo "vars: ${keep[*]}"
    (BED_TOKEN_FILE=$M/bed.token node workers/site/deploy.mjs "$M/sites.json" --test-faults --anchor "$M/install.toml" \
      --image "$img" --skip-build --pages graft_m2b_pages "${keep[@]}" >"$W/site.deploy.raw" 2>&1); rc=$?; echo "deploy exit $rc"
    grep -E "Current Version|rror" "$W/site.deploy.raw" | sed 's/\x1b\[[0-9;]*m//g' | tail -8
    for s in $SITES; do echo "after $(deployment $s) PAGES: $(live_settings $s | jq -c '[.result.bindings[] | select(.name == "PAGES") | .dataset]')"; done
    [ "$rc" = 0 ] && python3 tests/m4/wp3/readers.py record m2b "$(git rev-parse HEAD)" $SITES
    sleep 10; echo "GET /api/v3/meta on m2b: $(curl -s -o /dev/null -w '%{http_code}' -H 'user-agent: graftyard-f318/1' "https://$EH/api/v3/meta")"
    spend
    [ "$rc" = 0 ] || exit 1
  } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
vault)
  { stopped && exit 3
    R=$W/vaultrel; rm -rf "$R"; mkdir -p "$R/vault"
    cp "$W/vaultbuild/index.js" "$R/vault/entry.js"; cp "$W/vaultbuild/index_bg.wasm" "$R/vault/"
    python3 - "$R" "f318-vault $(git rev-parse --short HEAD)" <<'PY'
import hashlib, json, os, sys
d, label = sys.argv[1], sys.argv[2]
files = [{"name": os.path.relpath(os.path.join(r, n), d), "sha256": hashlib.sha256(open(os.path.join(r, n), "rb").read()).hexdigest()}
         for r, _, ns in os.walk(d) for n in ns if n not in ("release.json", "release.sig")]
open(f"{d}/release.json", "wb").write(json.dumps({"files": sorted(files, key=lambda f: f["name"]), "label": label}, sort_keys=True).encode())
PY
    openssl pkeyutl -sign -rawin -inkey "$M/release.key" -in "$R/release.json" -out "$R/release.sig" && echo "signed"
    (cd "$M" && "$G" --config install.toml vault init --account "$CLOUDFLARE_VAULT_ACCOUNT_ID" --key customer.key \
      --release "$R" --release-key release.pub --bucket $VAULT --script $VAULT --edge "https://$EH" --days 2 \
      --status-token-file "$W/status.token")
    rc=$?; echo "vault init exit $rc"
    echo "vault scripts: $(vapi /workers/scripts | jq -c '[.result[].id]')"
    sleep 5; echo "GET /status without the token: $(curl -s -o /dev/null -w '%{http_code}' "$(VURL)/status")"
    spend
    [ "$rc" = 0 ] || exit 1
  } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
bundle)
  # graft-runners' bundle from this tree, at $0: the Rust build, the config, then wrangler's dry run.
  { [ -s workers/runners/build/index.js ] || (cd workers/runners && worker-build --release) >"$W/runners.build.raw" 2>&1
    node workers/runners/deploy.mjs "$W/runners.json" --config-only >/dev/null && \
      (cd workers/runners && "${WRANGLER:-$REPO/tests/m0/node_modules/.bin/wrangler}" deploy -c .gen/graft-runners.jsonc --dry-run \
        --containers-rollout=none --outdir "$W/runners-bundle" >"$W/runners.bundle.raw" 2>&1)
    rc=$?; echo "bundle exit $rc: $(ls "$W/runners-bundle" 2>/dev/null | tr '\n' ' ')"
    [ "$rc" = 0 ] || { tail -5 "$W/runners.bundle.raw"; exit 1; }
  } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
runners)
  # graft-runners from `graftyard runners init`, the image unchanged (the live version's), a new webhook secret and the
  # status token; then the App's hook secret, then GET /status with the token and without.
  { stopped && exit 3
    [ -s "$W/runners.version" ] || { echo "no recorded version: run state"; exit 1; }
    img=$(cat "$W/runners.image"); echo "image ${img##*@} (unchanged), rollback to $(cut -c1-8 "$W/runners.version")"
    ( umask 077; [ -s "$H/webhook.secret" ] || openssl rand -hex 32 >"$H/webhook.secret"
      [ -s "$H/runners-status.token" ] || openssl rand -hex 32 >"$H/runners-status.token" )
    ("$G" --config "$HOME/.graft-m4a/install.toml" runners init --account "$CLOUDFLARE_RUNNER_ACCOUNT_ID" \
      --spec "$W/runners.json" --bundle "$W/runners-bundle" --image "$img" --webhook-secret "$H/webhook.secret" \
      --status-token-file "$H/runners-status.token") 2>&1; rc=$?; echo "runners init exit $rc"
    echo "after $(rapi /workers/scripts/graft-runners/deployments | jq -c '.result.deployments[0] | [.versions[] | "\(.version_id[0:8]) \(.percentage)"]')"
    echo "bindings $(rapi /workers/scripts/graft-runners/settings | jq -c '[.result.bindings[] | "\(.name):\(.type)"] | sort')"
    [ "$rc" = 0 ] || exit 1
    # The hook's URL stays graft-runners'; only its secret changes, through GHES's own PATCH under the App JWT.
    # tests/m4/wp4/app.mjs's PATCH alone: app.mjs would also rewrite the App's record (key id, client secret).
    (source tests/am1/lf13/env-m4a.sh && HOOK=$RUNNERS_URL PEM=$H/app.pem SECRET_FILE=$H/webhook.secret node --input-type=module -e '
      import { createSign } from "node:crypto"; import { readFileSync } from "node:fs";
      const b = (x) => Buffer.from(x).toString("base64url"), now = Math.floor(Date.now() / 1000);
      const h = b(JSON.stringify({ alg: "RS256", typ: "JWT" })), p = b(JSON.stringify({ iat: now - 30, exp: now + 540, iss: 1835008 }));
      const jwt = `${h}.${p}.${b(createSign("RSA-SHA256").update(`${h}.${p}`).sign(readFileSync(process.env.PEM)))}`;
      const r = await fetch(`${process.env.GRAFT_EDGE}/api/v3/app/hook/config`, { method: "PATCH",
        headers: { authorization: `Bearer ${jwt}`, accept: "application/vnd.github+json", "content-type": "application/json" },
        body: JSON.stringify({ secret: readFileSync(process.env.SECRET_FILE, "utf8").trim() }) });
      const v = await r.json().catch(() => null);
      console.log(JSON.stringify({ patch: r.status, url_kept: v?.url === process.env.HOOK, secret: v?.secret }));
      if (r.status !== 200 || v?.url !== process.env.HOOK || v?.secret !== "********") process.exit(1);'); hk=$?
    echo "hook exit $hk"
    sleep 5
    for i in $(seq 8); do
      code=$(curl -s -o "$W/runners.status" -w '%{http_code}' -m 20 -H "Authorization: Bearer $(cat "$H/runners-status.token")" "$RUNNERS_URL/status")
      [ "$code" = 200 ] && break; sleep 60
    done
    echo "GET /status with the token: $code $(jq -c . "$W/runners.status" 2>/dev/null | head -c 200)"
    echo "GET /status without the token: $(curl -s -o /dev/null -w '%{http_code}' -m 20 "$RUNNERS_URL/status")"
    spend
    [ "$hk" = 0 ] && [ "$code" = 200 ] || exit 1
  } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
smoke)
  # One hosted job on graft-m4a through the new graft-runners version: hrak.mjs's smoke.yml, one dispatch.
  { stopped && exit 3
    SR=$W/smoke; rm -rf "$SR"; mkdir -p "$SR"
    ( source tests/am1/lf13/env-m4a.sh; export HRAK_REPO=f318-smoke-$(date -u +%H%M%S)
      echo "$HRAK_REPO" >"$W/smoke.repo"
      node tests/m5/a17/hrak.mjs repo 2>&1 | tail -1
      ( sleep 30; touch "$SR/stop" ) &
      timeout 1500 node tests/m5/a17/hrak.mjs jobs "$SR" "$SR/stop" 2>&1 | tail -1
      node tests/m5/a17/hrak.mjs unrepo 2>&1 | tail -1
      python3 tests/fanout/teardown.py --sweep --shardkill 2>&1 | tail -2 )
    cp "$SR/jobs.jsonl" "$O/smoke-jobs.jsonl" 2>/dev/null
    jq -c 'select(.state or .done)' "$SR/jobs.jsonl" 2>/dev/null | tail -6
    spend
    jq -e 'select(.done) | .by.Success == 1 and .runs == 1' "$SR/jobs.jsonl" >/dev/null || exit 1
  } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
fault)
  # The status pull's page, forced: graft-m2b-ops still reads the vault after its Worker is gone.
  { vapi "/workers/scripts/$VAULT/schedules" -X PUT -H 'content-type: application/json' --data '[]' | jq -c '{vault_crons_cleared: .success}'
    vapi "/workers/scripts/$VAULT?force=true" -X DELETE | jq -c --arg s $VAULT '{script: $s, deleted: .success}'
    t0=$(date +%s%3N); echo "$t0" >"$W/fault.ms"; echo "vault Worker deleted at $(date -u +%FT%TZ)"
    # Only pages raised after the deletion count: the vault answers 503 before its first pass, which pages too.
    for i in $(seq "${FAULT_MIN:-8}"); do
      sleep 60; p=$(bin_pages | jq -c --argjson t "$t0" '[.[] | select((.at // 0) >= $t or (.line | test("runners status|graft-runners")))]')
      echo "$(date -u +%H:%M:%S) bin $(echo "$p" | jq length) pages: $(echo "$p" | jq -c '[.[] | select(.line | test("status")) | .line]')"
      echo "$p" | jq -e 'any(.[]; .line | test("vault status unread"))' >/dev/null && break
    done
    echo "$p" | jq -e 'any(.[]; .line | test("vault status unread"))' >/dev/null && echo "VERDICT vault page PASS" || echo "VERDICT vault page FAIL"
    echo "$p" | jq -e 'any(.[]; .line | test("runners status|graft-runners"))' >/dev/null && echo "VERDICT runners quiet FAIL" || echo "VERDICT runners quiet PASS"
    spend
    echo "$p" | jq -e 'any(.[]; .line | test("vault status unread")) and (any(.[]; .line | test("runners status|graft-runners")) | not)' >/dev/null || exit 1
  } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
ops)
  { stopped && exit 3
    echo "before $(deployment graft-m2b-ops) $(names graft-m2b-ops)"
    ( umask 077
      jq -n --arg sites "$M/sites.json" --arg anchor "$M/install.toml" --arg p "$P" --arg vurl "$(VURL)" --arg runners "$RUNNERS_URL" '{
        sites: $sites, anchor: $anchor,
        scripts: {"site/0": "graft-m2b-site-a", "site/1": "graft-m2b-site-b", "site/2": "graft-m2b-site-c", edge: "graft-m2b-edge", ops: "graft-m2b-ops"},
        deploy_token: "\($p)-executor-trip", executor_key: "\($p)-executor-trip", read_token: "\($p)-read-token",
        pages: "graft_m2b_pages", pager_dest: "\($p)-pager-dest", traffic: "graft_m2b_traffic",
        exec_every_min: 1440, test_faults: true,
        vault_status: {url: $vurl, token: "\($p)-vault-status"}}
        + (if $runners != "" then {runners_status: {url: $runners, token: "\($p)-runners-status"}} else {} end)' >"$W/ops.json" )
    jq -c 'del(.sites, .anchor)' "$W/ops.json"
    (node workers/ops/deploy.mjs graft-m2b-ops "$STORE" graft-m2b-mint-wrap-key --executor "$W/ops.json" >"$W/ops.deploy.raw" 2>&1)
    rc=$?; echo "deploy exit $rc"
    grep -E "Current Version|rror" "$W/ops.deploy.raw" | sed 's/\x1b\[[0-9;]*m//g' | tail -4
    echo "after $(deployment graft-m2b-ops) $(names graft-m2b-ops)"
    echo "status vars: $(plain graft-m2b-ops | jq -c '{VAULT_STATUS_URL, RUNNERS_STATUS_URL, PAGES_DATASET, OPS_EXEC_EVERY_MIN}')"
    echo "crons: $(api /workers/scripts/graft-m2b-ops/schedules | jq -c '[.result.schedules[]?.cron]')"
    spend
    [ "$rc" = 0 ] || exit 1
  } 2>&1 | log; exit "${PIPESTATUS[0]}" ;;
watch)
  # The vault's status with and without the token, and the pages that reached the bin, once a minute.
  { for i in $(seq "${WATCH_MIN:-12}"); do
      s=$(curl -s -m 20 -H "Authorization: Bearer $(cat "$W/status.token")" "$(VURL)/status")
      bare=$(curl -s -o /dev/null -w '%{http_code}' -m 20 "$(VURL)/status")
      rs=$(curl -s -m 20 -H "Authorization: Bearer $(cat "$H/runners-status.token")" "$RUNNERS_URL/status" | jq -c '{at, errors, stop}' 2>/dev/null)
      rbare=$(curl -s -o /dev/null -w '%{http_code}' -m 20 "$RUNNERS_URL/status")
      pages=$(bin_pages)
      echo "$(date -u +%H:%M:%S) status $(echo "$s" | jq -c '{ended: .ended_ms, lag: .feed_lag_ms, behind: .behind_ms, error: .error}' 2>/dev/null || echo "$s" | head -c 80); without token $bare; runners $rs, without token $rbare; bin $(echo "$pages" | jq length) pages: $(echo "$pages" | jq -c '[.[] | .line]')"
      spend | grep -q "^STOP" && { echo "STOP"; break; }
      sleep 60
    done
    spend
  } 2>&1 | log ;;
teardown)
  { echo "ops: graft-m2b-ops back to $(cat "$W/ops.version")"
    api /workers/scripts/graft-m2b-ops/schedules -X PUT -H 'content-type: application/json' --data '[]' | jq -c '{crons_cleared: .success}'
    (cd tests/m0 && npx wrangler rollback "$(cat "$W/ops.version")" --name graft-m2b-ops --message "F318 row teardown" -y >"$W/ops.rollback.raw" 2>&1)
    echo "rollback exit $?; after $(deployment graft-m2b-ops) $(names graft-m2b-ops)"
    echo "ops crons: $(api /workers/scripts/graft-m2b-ops/schedules | jq -c '[.result.schedules[]?.cron]')"
    vapi "/workers/scripts/$VAULT/schedules" -X PUT -H 'content-type: application/json' --data '[]' | jq -c '{vault_crons_cleared: .success}'
    vapi "/workers/scripts/$VAULT?force=true" -X DELETE | jq -c --arg s $VAULT '{script: $s, deleted: .success, errors: [.errors[]?.code]}'
    for n in $P-read-token $P-pager-dest $P-executor-trip $P-vault-status $P-runners-status; do
      id=$(secret_id "$n"); [ -n "$id" ] && api "/secrets_store/stores/$STORE/secrets/$id" -X DELETE | jq -c --arg n "$n" '{delete: $n, ok: .success}'
    done
    id=$(api "/tokens?per_page=50" | jq -r --arg n "$P-read" '.result[] | select(.name == $n) | .id')
    [ -n "$id" ] && api "/tokens/$id" -X DELETE | jq -c '{revoke_read_token: .success}'
    [ -s "$W/webhook.json" ] && bin_requests | jq '.data' >"$W/bin-final.json" && \
      jq -c '[.[] | .content | fromjson? | {source: .page.source, line: (.page.line // "" | .[0:200])}]' "$W/bin-final.json" | scrub >"$O/bin-pages.json"
    [ -s "$W/webhook.json" ] && curl -s -m 30 -o /dev/null -w '{"bin_delete": %{http_code}}\n' -X DELETE "https://webhook.site/token/$(jq -r .uuid "$W/webhook.json")"
    rm -f "$W/read.value" "$W/dest.value" "$W/trip.value" "$W/read.json" "$W/webhook.json" "$W/status.token"
  } 2>&1 | log ;;
readback)
  { echo "ops $(deployment graft-m2b-ops) $(names graft-m2b-ops)"
    echo "ops crons: $(api /workers/scripts/graft-m2b-ops/schedules | jq -c '[.result.schedules[]?.cron]')"
    echo "secrets $P*: $(api "/secrets_store/stores/$STORE/secrets?per_page=100" | jq -c --arg p "$P" '[.result[].name | select(startswith($p))]')"
    echo "tokens $P*: $(api '/tokens?per_page=50' | jq -c --arg p "$P" '[.result[].name | select(startswith($p))]')"
    echo "vault account scripts: $(vapi /workers/scripts | jq -c '[.result[].id]')"
    echo "graft-runners $(rapi /workers/scripts/graft-runners/deployments | jq -c '[.result.deployments[0].versions[] | "\(.version_id[0:8]) \(.percentage)"]'), runner scripts $(rapi /workers/scripts | jq -c '[.result[].id]'), apps $(rapi /containers/applications | jq -c '[.result[].name]')"
    echo "graft-runners GET /status without the token: $(curl -s -o /dev/null -w '%{http_code}' -m 20 "$RUNNERS_URL/status")"
    echo "vault2 untouched: $(vapi '/r2/buckets?per_page=1000' | jq -c '[.result.buckets[].name | select(. == "graft-m2b-vault2")]')"
    for s in $SITES; do echo "$s PAGES: $(live_settings $s | jq -c '[.result.bindings[] | select(.name == "PAGES") | .dataset]')"; done
    spend
  } 2>&1 | log ;;
chain)
  # One self-tearing row: any step that fails, or a stop, runs teardown and readback.
  down() {
    echo "f318: teardown ($1)"
    # A failed runners or smoke step puts graft-runners back on the version it ran. That version's WEBHOOK_SECRET is
    # the old one, so the App's deliveries fail their signature until the hook is set again; the */5 sweep still runs.
    case $1 in runners* | smoke*)
      (cd tests/m0 && CLOUDFLARE_API_TOKEN=$CLOUDFLARE_RUNNER_API_TOKEN CLOUDFLARE_ACCOUNT_ID=$CLOUDFLARE_RUNNER_ACCOUNT_ID \
        npx wrangler versions deploy "$(cat "$W/runners.version")@100%" --name graft-runners -y --message "F318 rollback" 2>&1 |
        grep -E "Deployed|rror" | tail -2) | scrub ;;
    esac
    bash "$0" teardown >/dev/null 2>&1; bash "$0" readback | tail -12; exit 1
  }
  for s in state bundle setup site vault runners smoke ops watch fault; do
    bash "$0" "$s" >/dev/null 2>&1; e=$?; echo "f318: $s exit $e"
    [ $e -eq 0 ] || down "$s failed"
    bash "$0" spend | grep -q "^STOP" && down "past a stop"
  done
  bash "$0" teardown >/dev/null 2>&1; echo "f318: teardown exit $?"
  bash "$0" readback | tail -12 ;;
*) echo "step: state setup site vault bundle runners smoke ops watch fault teardown readback spend chain"; exit 2 ;;
esac
