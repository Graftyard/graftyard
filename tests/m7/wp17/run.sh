#!/usr/bin/env bash
# BF-89 with BF-63 on graft-m7q (`tests/m7/results/m7-wp17-bf89-hosted-plan.md`, `m7-wp4-bf63-hosted-plan.md`; the
# lead's GO of 2026-12-08: a $6 stop, teardown on any non-zero exit). A fresh install by tests/m7/wp4/run7.sh's steps
# under the graft-m7q prefix, then BF-89's own: the anchor's entries, graft-ops with its executor, and the driver
# (tests/m7/wp17/bf89.mjs) step by step. One step per call, or `chain <step>...` as an orb service:
#   amp orb service start bf89 --command 'SERVICE=bf89 bash tests/m7/wp17/run.sh chain prep build push init sites \
#     appsinit siteday genesis install apps tools mint anchor ops seed hook seedrows t0 restore split1 reset-below \
#     check-below split2 reset-above check-above replaced room logs down'
# What it adds to run7.sh's steps:
#   siteday    GRAFTYARD_GC, GRAFTYARD_ROLLUP, GRAFTYARD_ACTIVITY and GRAFTYARD_SPLIT_KEEP on every site
#   genesis    the edge's FORMATS_ENABLED is formats.txt plus 32.64, 32.65 and 32.66
#   anchor     executor and drain seeds; a customer-signed `Keys` naming them; a `ReleaseUploaded` reading 32.64 to
#              32.66 (record signed by the release key); its `SiteRelease` for each site; `FormatsEnable` 32.65 and 32.66
#   ops        graft-ops with `--executor` (cron every minute, executor each minute) and its secrets; `wrangler tail` of
#              it into OPS_LOG, which the driver reads for graft-ops' `Restored`, `Reset` and `PAGE` lines
#   hook       the driver's push hook to the hook sink, before the seed rows (past ROWS_BYTES_MAX `POST hooks` is 503)
#   seedrows   about 20 MB a member (BF89_SEED), not 400 MB
#   t0 ... logs  `node tests/m7/wp17/bf89.mjs`, one step each
# The stop is run7.sh's: the prefix's spend before each step and every CHECK_S seconds; past STOP (6) the chain kills
# the step and tears down. Every way out but `down` finishing runs `down` from the EXIT trap. No step touches the
# graftyard.dev zone (`init` names git-m7q.example), so WP3's `tf.hold` does not apply.
set -uo pipefail
# The chain runs frozen copies from $L, so the root is the first call's and passes down; run7.sh takes RUN7_ROOT.
root=${BF89_ROOT:-$(cd "$(dirname "$0")/../../.." && pwd)}; cd "$root" || exit 1
export BF89_ROOT=$root RUN7_ROOT=$root
export P=${P:-graft-m7q} STOP=${STOP:-6} SERVICE=${SERVICE:-bf89}
python3 tests/fanout/prodguard.py "$P" || exit 3  # production (graft-prod) shares the account: tests/fanout/prodguard.py
export L=${L:-$HOME/.cache/${P#graft-}} K=${K:-$HOME/.$P}
# tests/m7/wp4/lib.mjs (seedrows.mjs) reads the row from $M7W4, which run7.sh exports for its own steps only.
export M7W4=$K
mkdir -p "$L" "$K/row"
# shellcheck disable=SC1091
set -a; . "$HOME/.env"; set +a
SUB=$CF_WORKERS_SUBDOMAIN
G=$root/target/release/graftyard
run7() { RUN7_ROOT=$root bash tests/m7/wp4/run7.sh "$@"; }
CF=https://api.cloudflare.com/client/v4/accounts/$CLOUDFLARE_ACCOUNT_ID
api() { local p=$1; shift; curl -s -m 60 -H "Authorization: Bearer $CLOUDFLARE_API_TOKEN" "$CF$p" "$@"; }
wrangler() { "$root/tests/m0/node_modules/.bin/wrangler" "$@"; }
scrub() { sed -e "s/$CLOUDFLARE_ACCOUNT_ID/<acct>/g" -e "s/$SUB/<sub>/g"; }
store() { [ -s "$K/store" ] || api /secrets_store/stores | jq -r '.result[0].id' >"$K/store"; cat "$K/store"; }
pub_hex() { python3 - "$1" <<'PY'
import sys
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from cryptography.hazmat.primitives import serialization
k = Ed25519PrivateKey.from_private_bytes(bytes.fromhex(open(sys.argv[1]).read().strip()))
print(k.public_key().public_bytes(serialization.Encoding.Raw, serialization.PublicFormat.Raw).hex())
PY
}
# BED_EDGE: the `anchor` step against tests/f276bed's front at $0 (`BF89_ANCHOR=run.sh` there), K being the bed's keys.
export GRAFT_EDGE=${BED_EDGE:-https://$P-edge.$SUB.workers.dev} GRAFT_TOOLS_EDGE=https://$P-tools-edge.$SUB.workers.dev
export SINK=https://$P-hooksink.$SUB.workers.dev
# The driver's environment: the install's CLI config, the customer key, the tools edge's token, graft-ops' tail.
export ROW=$K/row INSTALL_TOML=$K/install.toml CUSTOMER_KEY=$K/customer.key TOOLS_TOKEN_FILE=$K/tools.token
export OPS_LOG=$L/ops-tail.log GRAFTYARD=$G
driver() { node tests/m7/wp17/bf89.mjs "$GRAFT_EDGE" "$1" >"$L/bf89-$1.log" 2>&1; local rc=$?; tail -n 2 "$ROW/bf89.jsonl" | cut -c1-3000 | scrub; return $rc; }
# graft-ops' log lines, from `wrangler tail`, restarted if it ended.
tail_ops() {
  [ -f "$L/ops-tail.pid" ] && kill -0 "$(cat "$L/ops-tail.pid")" 2>/dev/null && return 0
  (cd tests/m0 && setsid npx wrangler tail "$P-ops" --format pretty >>"$OPS_LOG" 2>&1 & echo $! >"$L/ops-tail.pid")
  sleep 10
}
# One `Release` entry, signed by $3 (extra flags for `release entry` after it): bound to the group's last digest, which
# the edge's 409 names when PREV is not the last one, as `graftyard admin repo-reset` learns it.
# `release entry` requires --prev. Before this chain's first entry the group's last one is the genesis `install` posted,
# whose digest no step here records: a zero digest stands in, and the 409 names the real one.
PREV=$(cat "$K/release.prev" 2>/dev/null); PREV=${PREV:-$(printf '0%.0s' $(seq 64))}
entry() {
  local a d try
  echo "$1" >"$K/$2.json"
  for try in 1 2; do
    # Built again for each prev, not rebound with `sign --prev`: a rebind drops every earlier signature, among them
    # the release key's half of a `FormatsEnable` that `release entry` adds (422 WrongSigner otherwise).
    "$G" --config "$K/install.toml" release entry "$K/$2.json" --out "$K/$2.unsigned" --prev "$PREV" "${@:4}" >/dev/null || return 1
    "$G" sign "$K/$2.unsigned" --out "$K/$2.signed" --key "$3" >/dev/null || return 1
    a=$("$G" --config "$K/install.toml" release post "$K/$2.signed" --edge "$GRAFT_EDGE"); echo "$2: $a"
    d=$(echo "$a" | jq -r '.digest // empty' 2>/dev/null)
    if echo "$a" | grep -q '"status": *201'; then PREV=$d; echo "$PREV" >"$K/release.prev"; return 0; fi
    PREV=$(echo "$a" | jq -r '.prev // empty' 2>/dev/null); [ -n "$PREV" ] || return 1
  done
  return 1
}
# Mints $P-read with WP12's read permissions (once: kept while it exists) and stores it as the $P-read-token secret.
read_tok() {
  local pg ids
  if [ -z "$(api "/tokens?per_page=50" | jq -r --arg n "$P-read" '.result[]? | select(.name == $n) | .id')" ]; then
    pg=$(api /tokens/permission_groups)
    ids=$(echo "$pg" | jq -c '[.result[] | select(.name == ("Workers R2 Storage Read", "Account Analytics Read",
      "Workers Scripts Read", "Workers Containers Read")) | {id}]')
    [ "$(echo "$ids" | jq length)" = 4 ] || { echo "read token: permission groups not found"; return 1; }
    ( umask 077
      jq -nc --arg n "$P-read" --arg a "com.cloudflare.api.account.$CLOUDFLARE_ACCOUNT_ID" --argjson g "$ids" \
        '{name: $n, policies: [{effect: "allow", resources: {($a): "*"}, permission_groups: $g}]}' |
        api /tokens -X POST -H 'content-type: application/json' --data-binary @- >"$K/read.json" )
    jq -c '{mint: "read", ok: .success, errors: [.errors[]?.code]}' "$K/read.json"
    jq -e .success "$K/read.json" >/dev/null || return 1
    jq -c --arg n "$P-read-token" '[{name: $n, value: .result.value, scopes: ["workers"]}]' "$K/read.json" |
      api "/secrets_store/stores/$(store)/secrets" -X POST -H "content-type: application/json" --data @- >"$K/read.put"
    rm -f "$K/read.json"; jq -c '{success, errors}' "$K/read.put"; jq -e .success "$K/read.put" >/dev/null || return 1
  fi
}

step=${1:-}
case "$step" in
prep)
  run7 prep || exit 1
  # 32.64 (`MetaSeed` reseed), 32.65 (`RestoredTo`) and 32.66 (`ResetTo`) beside WP4's formats.
  grep -q '32.66' "$K/formats.txt" || printf ',32.64,32.65,32.66' >>"$K/formats.txt"
  for k in executor drain; do
    [ -s "$K/$k.seed" ] || (umask 077; python3 -c 'import os; print(os.urandom(32).hex())' >"$K/$k.seed")
  done
  echo "formats $(tr ',' '\n' <"$K/formats.txt" | wc -l); executor and drain seeds"
  ;;
siteday)
  timeout 900 node workers/site/deploy.mjs "$K/sites.json" --skip-build --anchor "$K/install.toml" --image "$(cat "$K/image")" --ssh-off --test-faults \
    --insights "$(store)/$P-INSIGHTS_APP_KEY_A" --edge-origin "$GRAFT_EDGE" --var GRAFTYARD_SPLIT_KEEP=1 --var GRAFTYARD_LAST_PUSH=1 \
    --var GRAFTYARD_GC=1 --var GRAFTYARD_ROLLUP=1 --var GRAFTYARD_ACTIVITY=1 >"$L/siteday.log" 2>&1; e=$?
  tail -n 3 "$L/siteday.log" | scrub | cut -c1-250; exit $e
  ;;
anchor)
  # The bed's anchor entries (tests/f276bed/anchor.sh), on the hosted `Release` group.
  entry "{\"Keys\": {\"executor\": \"$(pub_hex "$K/executor.seed")\", \"drain\": \"$(pub_hex "$K/drain.seed")\"}}" keys1 "$K/customer.key" --keys "$K/genesis.signed" || exit 1
  READS='["32.64", "32.65", "32.66"]'
  python3 - "$K" "$READS" <<'PY'
import hashlib, json, sys
k, reads = sys.argv[1], json.loads(sys.argv[2])
text = "".join(f"{f}\n" for f in reads)
rec = {"label": "graft-m7q bf89", "files": [{"name": "formats.txt", "sha256": hashlib.sha256(text.encode()).hexdigest()}]}
open(f"{k}/release.json", "wb").write(json.dumps(rec, sort_keys=True).encode())
PY
  openssl pkeyutl -sign -rawin -inkey "$K/release.key" -in "$K/release.json" -out "$K/release.sig" || exit 1
  REL=$(sha256sum "$K/release.json" | cut -c1-64)
  entry "{\"ReleaseUploaded\": {\"record\": \"$K/release.json\", \"record_sig\": \"$(od -An -tx1 -v "$K/release.sig" | tr -d ' \n')\",
    \"versions\": [[\"Edge\", \"00000000-0000-4000-8000-0000000002f6\"]], \"reads\": $READS}}" upload "$K/executor.seed" || exit 1
  for s in 0 1 2; do entry "{\"SiteRelease\": {\"site\": $s, \"release\": \"$REL\"}}" "site$s" "$K/executor.seed" || exit 1; done
  for f in 32.65 32.66; do
    entry "{\"FormatsEnable\": {\"format\": \"$f\", \"release_key\": \"$K/release.key\"}}" "enable${f#32.}" "$K/customer.key" || exit 1
  done
  ;;
ops)
  # graft-ops with its executor (bf64.sh's `exec_json`): its secrets from the seeds, then the deploy, then the edge
  # with `--ops` (run7.sh's `ops`), then the tail the driver reads.
  for k in executor drain; do
    jq -Rc --arg n "$P-$k-key" '[{name: $n, value: (. | gsub("\\s"; "")), scopes: ["workers"]}]' "$K/$k.seed" |
      api "/secrets_store/stores/$(store)/secrets" -X POST -H "content-type: application/json" --data @- | jq -c '{success, errors}'
  done
  jq -n --arg n "$P-deploy-token" '[{name: $n, value: "unused: BF-89 calls no Cloudflare API", scopes: ["workers"]}]' |
    api "/secrets_store/stores/$(store)/secrets" -X POST -H "content-type: application/json" --data @- | jq -c '{success, errors}'
  # The read token graft-ops' vcpu cron (`GET /containers/usage`) and daily jobs read with: WP12's four permissions
  # (tests/m7/wp12/gcon.sh, `tests/m7/results/gcon.md`). Without it every run paged "vcpu: ... READ_TOKEN"; minted under
  # $P-read so `down` revokes it, the value straight from the mint's answer into the store, never into argv or a log.
  read_tok || exit 1
  s=$(jq -c --arg p "$P" 'map({("site/\(.id)"): .script}) | add | . + {edge: "\($p)-edge", ops: "\($p)-ops"}' "$K/sites.json")
  jq -n --arg sites "$K/sites.json" --arg anchor "$K/install.toml" --argjson scripts "$s" --arg p "$P" '{
    sites: $sites, anchor: $anchor, scripts: $scripts, deploy_token: "\($p)-deploy-token", executor_key: "\($p)-executor-key",
    drain_key: "\($p)-drain-key", read_token: "\($p)-read-token", gate: "pass", test_faults: true, cron: "* * * * *", exec_every_min: 1}' >"$K/exec.json"
  node workers/ops/deploy.mjs "$P-ops" "$(store)" "$P-mint-wrap-key" --executor "$K/exec.json" >"$L/ops.log" 2>&1 ||
    { sleep 20; node workers/ops/deploy.mjs "$P-ops" "$(store)" "$P-mint-wrap-key" --executor "$K/exec.json" >>"$L/ops.log" 2>&1; } ||
    { tail -n 5 "$L/ops.log" | scrub; exit 1; }
  echo "ops cron $(api "/workers/scripts/$P-ops/schedules" | jq -c '[.result.schedules[]?.cron]')"
  timeout 900 node tests/m1/integ/deploy-edge.mjs "$K/sites.json" "$P-edge" --test-faults --anchor "$K/install.toml" --genesis-signed "$K/genesis.signed" \
    --ops "$P-ops" --var "FORMATS_ENABLED=$(cat "$K/formats.txt")" >"$L/edge-ops.log" 2>&1 || { tail -n 5 "$L/edge-ops.log" | scrub; exit 1; }
  tail_ops; echo "graft-ops tail in $OPS_LOG"
  ;;
hook) driver hook ;;
seedrows) node tests/m7/wp4/seedrows.mjs "${BF89_SEED:-20000000}" >"$L/seedrows.log" 2>&1; e=$?; tail -n 2 "$L/seedrows.log" | scrub | cut -c1-250; exit $e ;;
t0|restore|split1|reset-below|check-below|split2|reset-above|check-above|replaced|room|logs) tail_ops; driver "$step" ;;
down)
  [ -f "$L/ops-tail.pid" ] && kill "$(cat "$L/ops-tail.pid")" 2>/dev/null
  # STUB=1 (the wrapper's $0 proof): no teardown call, only the marker a finished `down` leaves.
  if [ "${STUB:-}" = 1 ]; then touch "$L/down.done"; echo "stub down"; exit 0; fi
  run7 down; e=$?
  for id in $(api "/tokens?per_page=50" | jq -r --arg n "$P-read" '.result[]? | select(.name == $n) | .id'); do
    echo "token $P-read: $(api "/tokens/$id" -m 15 -X DELETE | jq -c .success)"; done
  left=$(api "/tokens?per_page=50" | jq -c --arg n "$P-read" '[.result[]? | select(.name == $n) | .name]')
  echo "read-back tokens: $left"; [ "$left" = "[]" ] || exit 2
  exit $e
  ;;
chain)
  # run7.sh's chain loop, shortened: a copy of this script and of run7.sh taken now runs each step, so an edit during
  # the run changes no step. Before each step and every CHECK_S seconds the prefix's spend (`run7.sh spend`); past
  # STOP, a step past STEP_MAX, a non-zero exit, SIGINT or SIGTERM runs `down` from the EXIT trap. Once only: a
  # restarted service with no teardown done tears down.
  # ROW_MAX: the lead's 6-hour wall clock. STEP_MAX: `sites` alone may take three 900 s tries per site.
  CHECK_S=${CHECK_S:-120}; STEP_MAX=${STEP_MAX:-5400}; ROW_MAX=${ROW_MAX:-21600}
  mark() { echo "$(date -u +%FT%TZ) MARK $*" | tee -a "$L/marks.log"; }
  stop_service() { [ -n "${INVOCATION_ID:-}" ] && sudo -n systemctl stop --no-block "amp-svc-$SERVICE.service"; true; }
  killtree() { local c; for c in $(pgrep -P "$1"); do killtree "$c"; done; kill -KILL "$1" 2>/dev/null; }
  spent() { bash "$frozen7" spend 2>/dev/null | tr -d '$'; }
  over() { [ "$1" = unknown ] || python3 -c 'import sys; sys.exit(0 if float(sys.argv[1]) > float(sys.argv[2]) else 1)' "$1" "$STOP"; }
  frozen=$L/bf89-$$.sh; frozen7=$L/run7-bf89-$$.sh
  cp "$0" "$frozen"; cp tests/m7/wp4/run7.sh "$frozen7"
  sed -i "s#tests/m7/wp4/run7.sh#$frozen7#" "$frozen"
  if [ -e "$L/chain.lock" ]; then
    [ -f "$L/down.done" ] && { mark "chain: restarted after the teardown"; stop_service; exit 0; }
    mark "chain: restarted with no teardown done, tearing down"
    bash "$frozen" down >"$L/down.out" 2>&1; mark "chain: teardown exit $?"; stop_service; exit 0
  fi
  date -u +%FT%TZ >"$L/chain.lock"; rm -f "$L/down.done"; shift; t_row=$(date +%s); cur=""
  onexit() {
    rc=$?
    [ -n "$cur" ] && kill -0 "$cur" 2>/dev/null && killtree "$cur"
    if [ ! -f "$L/down.done" ]; then
      mark "chain: exit $rc, tearing down"; bash "$frozen" down >"$L/down.out" 2>&1; mark "chain: teardown exit $?"
    fi
    stop_service
  }
  trap onexit EXIT; trap 'mark "chain: SIGINT"; exit 130' INT; trap 'mark "chain: SIGTERM"; exit 143' TERM
  for s in "$@"; do
    if [ "$s" != down ]; then sp=$(spent); mark "before $s: \$$sp"; over "$sp" && { mark "STOP: \$$sp before $s"; exit 3; }; fi
    mark "chain: $s"; bash "$frozen" "$s" >"$L/$s.out" 2>&1 & cur=$!
    t0=$(date +%s); t=$t0
    while kill -0 $cur 2>/dev/null; do
      sleep 5
      [ "$s" = down ] && continue
      if [ $(( $(date +%s) - t )) -ge "$CHECK_S" ]; then
        t=$(date +%s); sp=$(spent); over "$sp" && { mark "STOP: \$$sp during $s, killed"; exit 3; }
      fi
      [ $(( $(date +%s) - t0 )) -ge "$STEP_MAX" ] && { mark "chain: $s ran past $STEP_MAX s, killed"; exit 7; }
      [ $(( $(date +%s) - t_row )) -ge "$ROW_MAX" ] && { mark "chain: ROW_MAX reached during $s, killed"; exit 8; }
    done
    wait $cur; rc=$?; cur=""; echo "exit $rc" >>"$L/$s.out"; tail -n 3 "$L/$s.out" | scrub | cut -c1-400
    [ $rc = 0 ] || { mark "chain: $s exit $rc"; exit $rc; }
  done
  mark "chain: done"
  ;;
*) run7 "$step" ;;
esac
