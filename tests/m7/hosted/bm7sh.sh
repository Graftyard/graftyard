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
# Each phase's block exits with its step's own code, so `logto`'s pipe and row4.sh's `results` carry it: attempt 7
# (bm7sh-10) logged `seed exit 1` and `actions exit 1` while its results read 0, because the block ended in that echo.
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
SITEVARS=""; R3=""; R4=""
[ "${ROW:-1}" -ge 3 ] && { SITEVARS="--var GRAFTYARD_HOST=git-m7h.graftyard.dev"; R3=1; }
# Row 4 (R47's combined sealed row, the lead's GO of 2026-12-09; `tests/m7/results/m7-r47-sealed-plan.md`): as row 3,
# plus a spare (`SPARE`), a real `MintWrapKey` for job tokens, R0 recorded by `install --release`, the formats enabled
# with no roll, and R1 rolled on real gates at the floor dwells. `tests/m7/r47/row4.sh` drives it.
[ "${ROW:-1}" -ge 4 ] && R4=1
SPARE=$INSTALL-site-wnam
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
STOP=8; [ -n "$ROW" ] && STOP=5; [ "${ROW:-1}" = 3 ] && STOP=3
# F348's hosted check (BM7SH_ROW=11, the lead's GO of 2026-12-10; `tests/m7/results/m7-f348-front-roll.md`): row 4's
# chain with R1 changing only `front/`, so the roll is one graft-ops `FrontRoll`; $3 on the row, in the day's $10.
F348=""; [ "${ROW:-0}" -ge 11 ] && [ "${ROW:-0}" -le 15 ] && { F348=1; STOP=3; }
# F349's hosted row (BM7SH_ROW=13 and up, the lead's GO of 2026-12-12; `tests/m7/results/f349-front-probe-hosted.md`):
# F348's chain from f349-probe, with graft-ops binding FRONT and PROBE_HOST, and two front-only releases: R1 carries
# `front/f348.js`, so graft-ops' upload puts F348's `{ssh: true}` back on the front's EDGE binding (test-faults,
# `exec.rs`, `f348_bug`) and the probe must breach at 1% and page; then an Abort to R0 and R2, a correct front, which
# must pass its 1% step on the probe with Starved(0) counts. $5 on the row.
F349=""; [ "${ROW:-0}" -ge 13 ] && [ "${ROW:-0}" -le 15 ] && { F349=1; STOP=5; }
# M7's combined sealed row (BM7SH_ROW=16 and up; FRAME.md, "Operator decision, 2026-12-18, M7 closes after one combined
# sealed row, and M8 is added"): row 4's chain from a tree with the edge probe (DECISIONS "`edge-probe`"), graft-ops
# binding FRONT and PROBE_HOST so its EdgeRoll and FrontRoll are judged on probes of N+1, R1 changing every folder, and
# the journeys and the Actions job after the roll (`edgecheck` reads that the edge roll was probed). $5 on the row.
M7C=""; [ "${ROW:-0}" -ge 16 ] && M7C=1
stops() {
  local row day=0; row=$(spent "$(cat "$O/start.iso")")
  echo "spend: $INSTALL \$${row:-?} since $(cat "$O/start.iso") (stop \$$STOP)"
  # Row 4 runs on a UTC day no earlier row touched: the day is the prefix's spend since its midnight. Its cap is $10
  # (the lead raised it from $8 for attempt 4, 2026-12-09).
  # A rerun of row 4 (BM7SH_ROW=5, 6, ...) adds each earlier attempt's final figure, since a torn-down attempt's
  # scripts no longer count in the prefix's spend.
  if [ -n "$R4" ]; then
    local d0; d0=$(spent "$(date -u +%F)T00:00:00Z")
    # Only attempts that started on this UTC day count toward it (attempt 5 starts a fresh day, the lead's (d)).
    local before; before=$(for f in "$ROOT"/tests/m7/raw/bm7sh-[4-9]/final.usd "$ROOT"/tests/m7/raw/bm7sh-[1-9][0-9]/final.usd; do
        [ "$f" = "$O/final.usd" ] || ! grep -q "^$(date -u +%F)" "$(dirname "$f")/start.iso" 2>/dev/null || cat "$f"; echo
      done |
      python3 -c "import sys; print(round(sum(float(x) for x in sys.stdin.read().split()), 2))")
    day=$(python3 -c "print(round(float('${d0:-0}' or 0) + $before, 2))")
    echo "day: $INSTALL \$$day (this attempt \$${d0:-?} since $(date -u +%F)T00:00:00Z + earlier attempts \$$before) (stop \$10)"
    python3 -c "import sys; sys.exit(1 if float(sys.argv[1] or 0) >= float(sys.argv[2]) or float(sys.argv[3] or 0) >= 10 else 0)" \
      "${row:-0}" "$STOP" "${day:-0}"
    return
  fi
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
# deploy3 <label> <command...>: a deploy, put or push, tried 3 times 20 s apart, each try judged by its own exit; a third
# failure stops the phase. Attempt 6 (2026-12-10): wrangler uploaded a new graft-ops, then its own read of the Worker
# answered 10007 "does not exist" and it exited before the subdomain and the cron; a grep after it hid the exit, so
# graft-ops ran with no cron and R1 was never uploaded. Only for idempotent commands.
deploy3() {
  local i n=$1; shift
  for i in 1 2 3; do
    "$@" 2>&1 | grep -E "Current Version|Deployed|rror|sealed|Success|Pushed|digest" | tail -12
    [ "${PIPESTATUS[0]}" = 0 ] && return 0
    echo "deploy try $i failed: $n"; [ $i = 3 ] || sleep 20
  done
  echo "STOP: $n did not deploy"; exit 1
}
# wsecret <name> <script> <file>: a Worker secret from a file, the file opened again on each of deploy3's tries.
wsecret() { "$WRANGLER" secret put "$1" --name "$2" <"$3"; }
# A step whose failure stops the phase: `must <label> <exit>` after it, for an exit read off a pipeline.
must() { [ "$2" = 0 ] || { echo "STOP: $1 exit $2"; exit 1; }; }
# put_secret and mint (tests/m6/hosted/bf50.sh) print `"ok": .success`; anything else stops the phase.
secret() { local a; a=$(put_secret "$@"); echo "$a"; echo "$a" | grep -q '"ok":true' || { echo "STOP: $1 not stored"; exit 1; }; }
minted() { local a; a=$(mint "$@"); echo "$a"; echo "$a" | grep -q '"ok":true' || { echo "STOP: $1 not minted"; exit 1; }; }
edge_deploy() {
  deploy3 "$INSTALL-edge" node tests/m1/integ/deploy-edge.mjs "$W/sites.json" "$INSTALL-edge" --test-faults --anchor "$W/install.toml" \
    --ssh-off --export-bucket "$EXPORT" --var "FORMATS_ENABLED=$FORMATS" --var "HOST=$HOSTNAME_" \
    ${RUNKEY:+--var "RUN_SERVICE_PUBLIC=$(pub_hex "$K/run.seed")"} ${R3:+--var "RUN_SERVICE_PUBLIC=$(pub_hex "$K/run.seed")"} "$@"
  echo "edge exit 0"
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
  # F349: graft-ops binds graft-front as FRONT and probes a FrontRoll's N+1 on the install's host (`front-probe`), and
  # from row 16 an EdgeRoll's (`edge-probe`).
  if [ -n "$F349$M7C" ]; then
    jq --arg p "$INSTALL" --arg h "$HOSTNAME_" '.front = "\($p)-front" | .probe_host = $h' "$K/exec.json" >"$K/exec.json.new" &&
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
# Row 4: what R0 and R1 read. The journeys' list, 20.2, R47's 48.3 and F337 (a)'s 16.3, 17.3, 18.4 and 21.12 (32.19
# and 20.3 are in FORMATS); the release folder's builds are main's, which read all of them.
R4ADD="20.2 48.3 16.3 17.3 18.4 21.12"
R4ENABLE="48.3 32.19 20.3 16.3 17.3 18.4 21.12"
# mkrel <dir> <label>: release.json listing every file under <dir> with its SHA-256, signed by the release key.
mkrel() {
  python3 - "$1" "$2" <<'PY'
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
  openssl pkeyutl -sign -rawin -inkey "$W/release.key" -in "$1/release.json" -out "$1/release.sig" &&
    openssl pkeyutl -verify -rawin -pubin -inkey "$W/release.pub" -in "$1/release.json" -sigfile "$1/release.sig" >/dev/null
}
# fen <format>: one customer-signed FormatsEnable with the release key's half, `--entries` so 16.3 and 17.3 check the
# edge's release first (`flags-follow-enabled`); prints the edge's answer line.
fen() {
  local v; v=$(view 0) || return 1
  echo "$v" | jq -r .keys_entry | python3 -c "import sys; sys.stdout.buffer.write(bytes.fromhex(sys.stdin.read().strip()))" >"$K/keys.entry"
  echo "{\"FormatsEnable\": {\"format\": \"$1\", \"release_key\": \"$W/release.key\"}}" >"$K/spec.json"
  "$G" $C release entry "$K/spec.json" --out "$K/fe-$1.unsigned" --prev "$(echo "$v" | jq -r .prev)" \
    --keys "$K/keys.entry" --entries "$K/pages.json" 2>&1 | tail -1 &&
    "$G" sign "$K/fe-$1.unsigned" --out "$K/fe-$1.signed" --key "$W/customer.key" >/dev/null &&
    "$G" $C release post "$K/fe-$1.signed" --edge "$EDGE" 2>&1 | tail -1
}
install_r0() { timeout 5400 "$G" $C install --genesis "$W/genesis.signed" --edge "$EDGE" --release "$1" --executor "$K/exec.json" --key "$W/customer.key" 2>&1; }
[ "$PH" = start ] || [ -s "$O/start.iso" ] || { echo "run start first"; exit 2; }

case $PH in
start)
  { git fetch -q origin
    git merge-base --is-ancestor e3799d366 HEAD || { echo "STOP: HEAD lacks main e3799d36 (F247 and RestoredTo)"; exit 1; }
    [ -z "$R4" ] || git merge-base --is-ancestor 97b6b9c61 HEAD || { echo "STOP: HEAD lacks main 97b6b9c6 (R47 (1), F337 (a))"; exit 1; }
    # Row 4 runs from the main its GO named (attempts 2 to 4: 1796d7cd; attempt 5: cb3e3e99), not whatever main is now.
    BASE=origin/main; [ -n "$R4" ] && BASE=1796d7cd1; [ "${ROW:-0}" -ge 8 ] && BASE=cb3e3e990
    [ -n "$F348" ] && BASE=6c7d81cfa; [ "${ROW:-0}" -ge 12 ] && BASE=a81f8f583
    # F349's row runs from f349-probe's head, the branch the GO named (its product tree is the commit's own).
    [ -n "$F349$M7C" ] && BASE=HEAD
    [ -z "$M7C" ] || git merge-base --is-ancestor 10b4c57c7 HEAD || { echo "STOP: HEAD lacks main 10b4c57c (each journey phase exits with its code)"; exit 1; }
    git diff --quiet $BASE -- workers crates containers ${ROW:-cli} Cargo.lock \
      && echo "tree: product paths as $BASE $(git rev-parse --short $BASE); HEAD $(git rev-parse --short HEAD)" \
      || { echo "STOP: the product tree differs from $BASE"; exit 1; }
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
      (umask 077; jq -Rc '{value: (. | gsub("\\s"; ""))}' "$K/run.seed" >"$K/run.value"); secret "$INSTALL-run-service-key" "$K/run.value"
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
    sudo -n docker build -q -t "$INSTALL-gitshard:$T" containers/git | tail -1; must "docker build" "${PIPESTATUS[0]}"
    deploy3 "image push" sudo -n -E env "PATH=$PATH" "HOME=$HOME" npx --prefix tests/m0 wrangler containers push "$INSTALL-gitshard:$T"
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
    # Row 4's spare: its bucket and queue, in id order after the three sites.
    [ -n "$R4" ] && sed -i "s#^]\$#  { script = \"$SPARE\", region = \"wnam\" },\n]#" "$TFD/m7h.auto.tfvars"
    [ -e "$W/front.applied" ] && echo "front_script   = \"$FRONT\"" >>"$TFD/m7h.auto.tfvars" )
    tf init -no-color -input=false 2>&1 | grep -E "Terraform has been|rror|Installed" | tail -3; must "terraform init" "${PIPESTATUS[0]}"
    tf plan -no-color -input=false -out="$W/plan.out" 2>&1 | grep -E "^Plan:|import|rror|will be (created|destroyed|updated)" | tail -30
    must "terraform plan" "${PIPESTATUS[0]}"
    tf apply -no-color -input=false "$W/plan.out" 2>&1 | grep -E "Apply complete|rror|Import" | tail -5; must "terraform apply" "${PIPESTATUS[0]}"
    tf output -json buckets | jq -c .
    echo "zone http_ratelimit now: $(ratelimit)"
  } 2>&1 | logto ;;
init)
  { stops || exit 1
    [ -s "$W/install.toml" ] || "$G" $C init --account "$CLOUDFLARE_ACCOUNT_ID" --zone "$HOSTNAME_" --customer-key "$W/customer.pub" \
      --mode self-hosted --vault-account "$CLOUDFLARE_VAULT_ACCOUNT_ID" --runner-account "$CLOUDFLARE_RUNNER_ACCOUNT_ID" ||
      { echo "STOP: init failed"; exit 1; }
    grep -E '^(install|zone) |^\[mode\]|^kind|^sealed' "$W/install.toml"; anchor
    for s in a:enam b:weur c:apac; do
      grep -q "\"$INSTALL-site-${s%%:*}\"" "$W/install.toml" && { echo "site ${s%%:*} already added"; continue; }
      "$G" $C sites add --script "$INSTALL-site-${s%%:*}" --region "${s#*:}" --bundle workers/site/build --image "$(cat "$K/image")" 2>&1 | tail -6
      must "sites add $INSTALL-site-${s%%:*}" "${PIPESTATUS[0]}"
    done
    if [ -n "$R4" ]; then
      # A failed add rolls the spare back and leaves its bucket with Terraform, so it is tried again: attempt 2's
      # (2026-12-09) refused on one TLS connect timeout to the API during the spare's latency probe.
      for try in 1 2 3; do
        grep -q "\"$SPARE\"" "$W/install.toml" && { echo "spare recorded (try $try)"; break; }
        [ "$try" = 1 ] || { echo "spare add failed; try $try in 30 s"; sleep 30; }
        "$G" $C sites add-spare --regions wnam --prefix "$INSTALL-site" --bundle workers/site/build --image "$(cat "$K/image")" 2>&1 | tail -6
      done
      sites_json wnam
      [ "$(jq length "$W/sites.json")" = 4 ] || { echo "STOP: sites.json lists no 4 sites"; exit 1; }
    else
      sites_json c
    fi
  } 2>&1 | logto ;;
sites)
  { stops || exit 1
    # graft-ops does not exist yet: --ops binds it once it does (`ops` reruns this with OPS_BOUND=1).
    deploy3 "site day" node workers/site/deploy.mjs "$W/sites.json" --skip-build --test-faults --anchor "$W/install.toml" \
      --image "$(cat "$K/image")" --ssh-off --export-bucket "$EXPORT" ${OPS_BOUND:+--ops "$OPS"} \
      ${RUNKEY:+--run-key "$STORE/$INSTALL-run-service-key"} ${R3:+--run-key "$STORE/$INSTALL-run-service-key"} \
      ${SITEVARS:+$SITEVARS}
    echo "site day exit 0"
    for s in a b c; do dep "$INSTALL-site-$s"; done
  } 2>&1 | logto ;;
genesis)
  { stops || exit 1
    if [ ! -s "$W/genesis.signed" ]; then
      # A self-hosted genesis names no vendor key; the account's one Secrets Store is another install's (C25).
      "$G" $C genesis --out "$W/genesis.unsigned" --release-key "$W/release.pub" --offline-keys || { echo "STOP: genesis failed"; exit 1; }
      "$G" $C sign "$W/genesis.unsigned" --out "$W/genesis.signed" --key "$W/customer.key" | tail -3; must "genesis sign" "${PIPESTATUS[0]}"
    fi
    edge_deploy
    deploy3 BED_TOKEN wsecret BED_TOKEN "$INSTALL-edge" "$W/bed.token"
    sleep 20
    echo "meta $(curl -s -o /dev/null -w '%{http_code}' "$EDGE/api/v3/meta")"
    echo "install start $(date -u +%FT%TZ)"
    # Rows 1 and 2 each left a few Tokens ranges for a rerun; row 4 reruns up to twice (create is idempotent).
    for try in 1 2 3; do
      timeout 5400 "$G" $C install --genesis "$W/genesis.signed" --edge "$EDGE" 2>&1 | tail -6
      rc=${PIPESTATUS[0]}; echo "install exit $rc $(date -u +%FT%TZ)"
      { [ "$rc" = 0 ] || [ -z "$R4" ]; } && break
    done
    [ -z "$R4" ] || [ "$rc" = 0 ] || { echo "STOP: install did not finish"; exit 1; }
    edge_deploy --genesis-signed "$W/genesis.signed"
    stops
  } 2>&1 | logto ;;
ops)
  { stops || exit 1
    deploy3 "$INSTALL-bench" node tests/m6/hosted/bf50-deploy.mjs "$W/sites.json" "$INSTALL-bench"
    deploy3 "bench TOKEN" wsecret TOKEN "$INSTALL-bench" "$W/bf50.token"
    sleep 15
    v=$(view 0) || { echo "STOP: no view through the bench"; exit 1; }
    echo "$v" | jq -c '{count, keys: (.keys | {generation, vendor, executor: .executor[0:12], drain: .drain[0:12]})}'
    if [ "$(echo "$v" | jq -r .keys.executor)" != "$(pub_hex "$K/executor.seed")" ]; then
      a=$(customer "{\"Keys\": {\"executor\": \"$(pub_hex "$K/executor.seed")\", \"drain\": \"$(pub_hex "$K/drain.seed")\"}}" keys-1)
      echo "$a"; echo "$a" | grep -q '"status":201' || { echo "STOP: Keys not committed"; exit 1; }
    fi
    for k in executor drain; do
      (umask 077; jq -Rc '{value: (. | gsub("\\s"; ""))}' "$K/$k.seed" >"$K/$k.value"); secret "$INSTALL-$k-key" "$K/$k.value"; shred -u "$K/$k.value"
    done
    # The deploy token: Scripts, Containers and Secrets Store Write (A54), into the store, never on disk afterwards.
    SECRETS_WRITE=adc8fa2bc6124928a8b3314dc63a1235
    [ -s "$K/$DEPLOY_NAME.json" ] || minted $DEPLOY_NAME $SCRIPTS_WRITE $CONTAINERS_WRITE $SECRETS_WRITE
    ( umask 077; jq -c '{value: .result.value}' "$K/$DEPLOY_NAME.json" >"$K/deploy-token.value" )
    secret "$INSTALL-deploy-token" "$K/deploy-token.value"; shred -u "$K/deploy-token.value"
    if [ -n "$R3" ]; then
      # The read token and SecretsWrapKey's slot A, a fresh `WrapKeySlot` naming slot 0, both into the store. The read
      # token holds deploy/install/README.md's four permissions, by name as tests/m7/wp12/gcon.sh resolves them: without
      # Workers Containers Read, graft-ops' vCPU cron pages a 403 every minute (row 4 attempt 3; OPEN-QUESTIONS F279).
      PG=$(api /tokens/permission_groups)
      pg() { for n in "$@"; do echo "$PG" | jq -r --arg n "$n" '.result[] | select(.name == $n) | .id'; done; }
      ids=$(pg "Workers R2 Storage Read" "Account Analytics Read" "Workers Scripts Read" "Workers Containers Read")
      [ "$(echo "$ids" | grep -c .)" = 4 ] || { echo "STOP: the read token's four permission groups not all found"; exit 1; }
      [ -s "$K/$INSTALL-read.json" ] || minted "$INSTALL-read" $ids
      ( umask 077; jq -c '{value: .result.value}' "$K/$INSTALL-read.json" >"$K/read-token.value" )
      secret "$INSTALL-read-token" "$K/read-token.value"; shred -u "$K/read-token.value"
      ( umask 077; python3 -c 'import json, os; print(json.dumps({"value": json.dumps({"slot": 0, "key": os.urandom(32).hex()})}))' >"$K/wrap-a.value" )
      secret "$INSTALL-wrap-key-a" "$K/wrap-a.value"; shred -u "$K/wrap-a.value"
    fi
    exec_json; jq -c '{scripts, releases, gate, cron, test_faults}' "$K/exec.json"
    deploy3 "$WF" node workers/workflows/deploy.mjs "$WF" "$W/sites.json" --anchor "$W/install.toml"
    # F349: graft-ops' FRONT binding needs graft-front to exist first.
    [ -n "$F349$M7C" ] && deploy3 "$FRONT" node workers/front/deploy.mjs "$W/sites.json" "$FRONT" --edge "$INSTALL-edge" --anchor "$W/install.toml"
    deploy3 "$OPS" env CARGO_TARGET_DIR="$HOME/.cache/bm7/ops-target" node workers/ops/deploy.mjs "$OPS" "$STORE" \
      "$INSTALL-executor-key" ${R3:+"$INSTALL-wrap-key-a"} --executor "$K/exec.json"
    cron=$(api "/workers/scripts/$OPS/schedules" | jq -c '[.result.schedules[]?.cron]'); echo "ops cron $cron"
    [ "$cron" = '["* * * * *"]' ] || { echo "STOP: graft-ops has no every-minute cron"; exit 1; }
    [ -n "$F349$M7C" ] || deploy3 "$FRONT" node workers/front/deploy.mjs "$W/sites.json" "$FRONT" --edge "$INSTALL-edge" --anchor "$W/install.toml"
    # The sites now bind graft-ops (`--ops`); the edge binds it too.
    OPS_BOUND=1 bash "$0" sites | tail -6; must "sites with --ops" "${PIPESTATUS[0]}"
    edge_deploy --genesis-signed "$W/genesis.signed" --ops "$OPS"
    for s in "$WF" "$OPS" "$FRONT" "$INSTALL-edge"; do dep "$s"; done
    summary
  } 2>&1 | logto ;;
front)
  # The custom domain: Terraform again, with front_script (outside F309's window).
  { stops || exit 1; zone_ok || exit 1
    touch "$W/front.applied"
    bash "$0" tf | tail -12; must "tf with front_script" "${PIPESTATUS[0]}"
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
    must "vault init" "${PIPESTATUS[0]}"
  } 2>&1 | logto ;;
runkey)
  # F337 on the second row: the run-service key into the store, then the sites with `--run-key` and the edge with
  # RUN_SERVICE_PUBLIC, as `ops` last deployed them (OPS_BOUND, --ops), so `seal` finds the Actions bindings.
  { stops || exit 1
    [ -s "$K/run.seed" ] || (umask 077; python3 -c 'import os; print(os.urandom(32).hex())' >"$K/run.seed")
    echo "run-service public: $(pub_hex "$K/run.seed" | cut -c1-12)…"
    (umask 077; jq -Rc '{value: (. | gsub("\\s"; ""))}' "$K/run.seed" >"$K/run.value"); secret "$INSTALL-run-service-key" "$K/run.value"
    shred -u "$K/run.value"
    OPS_BOUND=1 RUNKEY=1 bash "$0" sites | tail -6; must "sites with --run-key" "${PIPESTATUS[0]}"
    RUNKEY=1 edge_deploy --genesis-signed "$W/genesis.signed" --ops "$OPS"
    for s in $(jq -r '.[].script' "$W/sites.json") "$INSTALL-edge"; do
      echo "$s: $(live_settings "$s" | jq -c '[.result.bindings[].name | select(startswith("RUN_SERVICE"))]')"
    done
  } 2>&1 | logto ;;
seal)
  { stops || exit 1
    for s in $(jq -r '.[].script' "$W/sites.json") "$INSTALL-edge" "$WF" "$OPS" "$FRONT"; do dep "$s"; done >"$K/before-seal.jsonl"
    "$G" $C seal --executor "$K/exec.json" 2>&1 | tail -3; rc=${PIPESTATUS[0]}
    grep -E '^sealed' "$W/install.toml"
    # Unsealed (F337's refusal), the deploy tools below would deploy: they run only on a sealed install. Row 4 needs
    # the seal, so there an unsealed install stops the row; rows 1 to 3 recorded the refusal and went on.
    grep -qE '^sealed *= *true' "$W/install.toml" || { echo "not sealed (seal exit $rc): no deploy tool runs"; exit "${R4:-0}"; }
    t() { "$@" >"$K/refuse.out" 2>&1; local rc=$?; echo "rc $rc: $(grep -oE 'this install is sealed[^.]*' "$K/refuse.out" | head -1)"; }
    echo "site deploy: $(t node workers/site/deploy.mjs "$W/sites.json" --skip-build --test-faults --anchor "$W/install.toml" --image "$(cat "$K/image")")"
    echo "edge deploy: $(t node tests/m1/integ/deploy-edge.mjs "$W/sites.json" "$INSTALL-edge" --test-faults --anchor "$W/install.toml")"
    echo "workflows deploy: $(t node workers/workflows/deploy.mjs "$WF" "$W/sites.json" --anchor "$W/install.toml")"
    echo "ops deploy: $(t node workers/ops/deploy.mjs "$OPS" "$STORE" "$INSTALL-executor-key" --executor "$K/exec.json")"
    echo "front deploy: $(t node workers/front/deploy.mjs "$W/sites.json" "$FRONT" --edge "$INSTALL-edge" --anchor "$W/install.toml")"
    echo "sites add: $(t "$G" $C sites add --script "$INSTALL-site-d" --region weur --bundle workers/site/build --image "$(cat "$K/image")")"
    for s in $(jq -r '.[].script' "$W/sites.json") "$INSTALL-edge" "$WF" "$OPS" "$FRONT"; do dep "$s"; done >"$K/after-seal.jsonl"
    diff -q "$K/before-seal.jsonl" "$K/after-seal.jsonl" && echo "PASS: no script got a new version" || { echo "FAIL: a version changed"; exit 1; }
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
      "$WRANGLER" r2 object put "$RELEASES/bm7sh-r1/$f" --file "$f" --remote >/dev/null 2>&1 && echo "put bm7sh-r1/$f" || { echo "PUT FAILED bm7sh-r1/$f"; exit 1; }
    done) || exit 1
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
  J seed "$HOST_URL" "$EDGE" "$W/bed.token" "$K"; rc=$?; echo "seed exit $rc"; exit $rc; } 2>&1 | logto ;;
before) { stops || exit 1; J keys "$HOST_URL" "$K" before; rc=$?; echo "exit $rc"; exit $rc; } 2>&1 | logto ;;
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
    rc=1; for i in 1 2 3 4 5 6; do J keys "$HOST_URL" "$K" after && { echo "after: passed on try $i"; rc=0; break; }; sleep 10; done
    exit $rc
  } 2>&1 | logto ;;
git) { stops || exit 1; J git "$HOST_URL" "$K"; rc=$?; echo "exit $rc"; exit $rc; } 2>&1 | logto ;;
j2) { stops || exit 1; J j2 "$HOST_URL" "$K"; rc=$?; echo "exit $rc"; exit $rc; } 2>&1 | logto ;;
j4) { stops || exit 1; J j4 "$HOST_URL" "$K"; rc=$?; echo "exit $rc"; exit $rc; } 2>&1 | logto ;;
actions)
  # One job on an unmodified actions/runner 2.338.2 in the orb, registered through the repository's admin route as
  # BF-54's runners were (the lead's ruling 1). hosted-run.mjs reads graft-m1's state, so its steps run here inline.
  { stops || exit 1
    node tests/m7/hosted/bm7sh-actions.mjs "$HOST_URL" "$K" "$HOME/.cache/bm7/runner" tests/m4/wp3/workflows/02-short.yml 2>&1 |
      sed -e "s#$EDGE#<edge>#g"
    rc=${PIPESTATUS[0]}; echo "actions exit $rc"; exit $rc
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
    # C25 (main bdb07f24): a genesis without --offline-keys names its seeds graftyard-<install id>-drain-0 and
    # -executor-0 in the account's one store. This row's genesis is offline, so none is expected; any is removed.
    GID=graftyard-$(sed -nE 's/^install *= *"([^"]*)".*/\1/p' "$W/install.toml" | tr 'A-Z' 'a-z')-
    for id in $(api "/secrets_store/stores/$STORE/secrets?per_page=100" | jq -r --arg g "$GID" '.result[] | select(.name | startswith($g)) | .id'); do
      api "/secrets_store/stores/$STORE/secrets/$id" -X DELETE | jq -c '{c25_secret_deleted: .success}'
    done
    # Every token the install minted, by prefix; a list that fails or a token left fails the phase.
    left=""; sweep_tokens "$INSTALL" || left=1
    for f in "$K/$DEPLOY_NAME.json" "$K/$INSTALL-read.json"; do [ -s "$f" ] && shred -u "$f"; done
    sudo -n -E env "PATH=$PATH" "HOME=$HOME" npx --prefix tests/m0 wrangler containers images delete "$INSTALL-gitshard:$(cat "$K/image.tag")" 2>&1 | tail -1
    sleep 10
    # The read-back fails the phase when any class lists something, or any read did not answer a list.
    rb=$(jq -nc --argjson scripts "$(names)" \
      --argjson containers "$(api /containers/applications | jq -c --arg p "$INSTALL" '[.result[] | select(.name | startswith($p)) | .name]')" \
      --argjson buckets "$(api "/r2/buckets?per_page=1000" | jq -c --arg p "$INSTALL" '[.result.buckets[] | select(.name | startswith($p)) | .name]')" \
      --argjson queues "$(api "/queues?per_page=1000" | jq -c --arg p "$INSTALL" '[.result[] | select(.queue_name | startswith($p)) | .queue_name]')" \
      --argjson workflows "$(api "/workflows?per_page=100" | jq -c --arg p "$INSTALL" '[.result[] | select(.name | startswith($p)) | .name]')" \
      --argjson secrets "$(api "/secrets_store/stores/$STORE/secrets?per_page=100" | jq -c --arg p "$INSTALL" --arg g "$GID" '[.result[] | select((.name | startswith($p)) or (.name | startswith($g))) | .name]')" \
      --argjson tokens "$(tokens | jq -c --arg p "$INSTALL" '[.[] | select(.name | startswith($p)) | .name]')" '$ARGS.named')
    echo "read-back: $(jq -r 'to_entries | map("\(.key) \(.value | tojson)") | join(" ")' <<<"$rb")"
    jq -e 'all(.[]; . == [])' >/dev/null 2>&1 <<<"$rb" || { echo "STOP: the read-back is not empty or did not answer"; left=1; }
    echo "custom domains on the host: $(api "/workers/domains?hostname=$HOSTNAME_" | jq -c '[.result[]?.hostname]')"
    echo "zone http_ratelimit after: $(ratelimit) (want none)"
    stops; st=$?
    [ "$st" = 0 ] && [ -z "$left" ]
  } 2>&1 | logto ;;
spend)
  { stops; PREFIX=$INSTALL python3 tests/fanout/acctcost.py "$(cat "$O/start.iso")" | sed -n '1,6p' | grep -E "prefix|$INSTALL" | head -6; } 2>&1 | logto ;;
r0)
  # Row 4: R0 is the folder of the very builds the tools deployed (`install-release`). Control 1: R0 with one module
  # changed refuses, naming it, and commits nothing. Control 2: a FormatsEnable with only the three sites' SiteRelease
  # refuses NotReported for the spare (R0's ReleaseUploaded and the sites' SiteReleases posted by hand, in install's
  # order, and the spare's withheld). Then `install --release R0`, which records the rest and is idempotent.
  { stops || exit 1
    ( tr ' ' '\n' <<<"$R4ADD"; echo "$FORMATS" | tr , '\n' ) | grep . | sort -t. -k1,1n -k2,2n -u >"$B/formats.txt"
    d=$B/r0; rm -rf "$d"; mkdir -p "$d"/{site,edge,front,ops,workflows}; cp "$B/formats.txt" "$d/"
    cp workers/site/build/index.js workers/site/build/index_bg.wasm "$d/site/"
    cp workers/edge/build/index.js workers/edge/build/index_bg.wasm "$d/edge/"
    cp workers/front/build/index.js workers/front/build/index_bg.wasm "$d/front/"
    cp workers/ops/build/index.js workers/ops/build/index_bg.wasm "$d/ops/"
    cp workers/workflows/entry.mjs workers/workflows/move.mjs "$d/workflows/"
    mkrel "$d" "bm7sh-r0 $(git rev-parse --short HEAD)" || { echo "STOP: R0 not signed"; exit 1; }
    echo "R0 $(rid "$d"): $(jq -c '[.files[].name]' "$d/release.json"); formats.txt $(wc -l <"$B/formats.txt") lines"
    c=$B/r0-changed; rm -rf "$c"; cp -r "$d" "$c"; printf '\n// changed\n' >>"$c/edge/index.js"; mkrel "$c" "bm7sh-r0 changed"
    out=$(install_r0 "$c"); echo "control 1 (edge/index.js changed): $(echo "$out" | tail -1 | cut -c1-300)"
    echo "$out" | grep -q 'graft-m7h-edge version .* is not R0: index.js is' && echo "PASS control 1: refused naming edge's index.js" \
      || { echo "FAIL control 1"; exit 1; }
    echo "after control 1: $(summary)"
    summary | jq -e '.uploads == []' >/dev/null || { echo "FAIL control 1 committed an upload"; exit 1; }
    # Control 2 needs R0's upload and the three sites' SiteReleases without the spare's, which `install --release`
    # commits together. So R0's ReleaseUploaded (each script's deployed version) and sites 0 to 2's SiteRelease are
    # posted by hand under the customer key first; `install --release` then finds R0 uploaded and adds the spare's.
    ver() { api "/workers/scripts/$1/deployments" | jq -r '.result.deployments[0].versions[0].version_id'; }
    vs=$(for s in $(jq -r '.[] | "\(.id):\(.script)"' "$W/sites.json"); do echo "[\"Site${s%%:*}\", \"$(ver "${s#*:}")\"]"; done | paste -sd,)
    vs="[$vs,[\"Edge\",\"$(ver "$INSTALL-edge")\"],[\"Front\",\"$(ver "$FRONT")\"],[\"Ops\",\"$(ver "$OPS")\"],[\"Workflows\",\"$(ver "$WF")\"]]"
    reads=$(jq -Rsc 'split("\n") | map(select(. != ""))' "$B/formats.txt")
    sig=$(od -An -tx1 "$d/release.sig" | tr -d ' \n')
    a=$(customer "{\"ReleaseUploaded\": {\"record\": \"$d/release.json\", \"record_sig\": \"$sig\", \"versions\": $vs, \"reads\": $reads}}" r0-upload)
    echo "$a"; echo "$a" | grep -q '"status":201' || { echo "FAIL R0's ReleaseUploaded by hand"; exit 1; }
    R0=$(rid "$d")
    for s in 0 1 2; do
      a=$(customer "{\"SiteRelease\": {\"site\": $s, \"release\": \"$R0\"}}" "r0-site-$s"); echo "$a"
      echo "$a" | grep -q '"status":201' || { echo "FAIL site $s's SiteRelease by hand"; exit 1; }
    done
    echo "before the spare's SiteRelease: $(summary | jq -c '{uploads, site_release}')"
    pages; a=$(fen 48.3); echo "control 2 (FormatsEnable 48.3, the spare unreported): $a"
    echo "$a" | grep -q '"refusal":"NotReported"' && echo "$a" | grep -q 'site 3' && echo "PASS control 2: NotReported, naming the spare (site 3)" ||
      { echo "FAIL control 2"; exit 1; }
    # The rest through `install --release`: the read-back of every deployed module against R0, then R0 already
    # uploaded, then every site's SiteRelease (the three again, which changes nothing, and the spare's).
    out=$(install_r0 "$d"); echo "$out" | tail -8
    # Attempt 17: a TLS connect to the API stalled 20 minutes and failed the row. `install` resumes where it stopped, so
    # a connection failure (never a refusal) gets one more run.
    if ! echo "$out" | grep -q 'recorded with every site' && echo "$out" | grep -q 'Connection Failed'; then
      echo "install --release: connection failure, once more"; out=$(install_r0 "$d"); echo "$out" | tail -8
    fi
    echo "$out" | grep -q 'recorded with every site' || { echo "FAIL install --release"; exit 1; }
    v=$(summary); echo "after install --release: $v"
    echo "$v" | jq -e --arg r "${R0:0:8}" '[.site_release[]] | length == 4 and all(. == $r)' >/dev/null \
      && echo "PASS R0: 4 SiteReleases (3 sites, 1 spare) name R0" || { echo "FAIL R0's SiteReleases"; exit 1; }
    echo "$R0" >"$K/r0.id"
  } 2>&1 | logto ;;
enable4)
  # Row 4: FormatsEnable for the plan's seven formats, with no roll before them, each 201.
  { stops || exit 1
    pages; echo "before: $(summary | jq -c '{count, current, enabled}')"
    for f in $R4ENABLE; do
      pages; a=$(fen "$f"); echo "FormatsEnable $f: $a"
      echo "$a" | grep -q '"status":201' || { echo "FAIL FormatsEnable $f"; exit 1; }
    done
    pages; v=$(view 0); echo "after: $(echo "$v" | jq -c '{count, current, enabled_formats}')"
    echo "$v" | jq -e '.current == null' >/dev/null && echo "PASS: 7 formats enabled with no intent ever current" ||
      { echo "FAIL: an intent is current"; exit 1; }
  } 2>&1 | logto ;;
r1)
  # Row 4: R1 = R0's files plus a marker module per folder, so every script's files differ and each is rolled; into
  # the release bucket for graft-ops (`bundle`).
  { stops || exit 1
    d=$B/r1; rm -rf "$d"; cp -r "$B/r0" "$d"; rm -f "$d/release.json" "$d/release.sig"
    # graft-ops' upload takes `index.js`, `entry.js` or `worker.js` as the main module (`workers/ops/src/exec.rs`).
    mv "$d/workflows/entry.mjs" "$d/workflows/entry.js"
    for w in site edge front ops workflows; do echo "export const BM7SH = \"bm7sh-r1 $w\";" >"$d/$w/marker.js"; done
    # F348's row: R1 holds front/ and formats.txt only, so its ReleaseUploaded names the front alone and the roll is one
    # FrontRoll. Attempt 8 kept the other folders, and the rename above made workflows/ differ from R0's, so the roll
    # opened with a Workflows day.
    [ -n "$F348" ] && rm -rf "$d/site" "$d/edge" "$d/ops" "$d/workflows"
    # F349's R1 is the bad front: `f348.js` makes graft-ops' upload bind its EDGE with F348's {ssh: true}.
    [ -n "$F349" ] && mv "$d/front/marker.js" "$d/front/f348.js"
    mkrel "$d" "bm7sh-r1 $(git rev-parse --short HEAD)" || { echo "STOP: R1 not signed"; exit 1; }
    echo "R1 $(rid "$d"): $(jq -c '[.files[].name]' "$d/release.json")"
    (cd "$d" && find . -type f | sed 's#^\./##' | sort | while read -r f; do
      "$WRANGLER" r2 object put "$RELEASES/bm7sh-r1/$f" --file "$f" --remote >/dev/null 2>&1 && echo "put bm7sh-r1/$f" || { echo "PUT FAILED bm7sh-r1/$f"; exit 1; }
    done) || exit 1
    # graft-ops uploads R1's versions and commits its ReleaseUploaded on its next runs.
    for i in $(seq 1 30); do
      summary | jq -e --arg r "$(rid "$d" | cut -c1-8)" '.uploads | index($r)' >/dev/null && { echo "R1 uploaded by graft-ops after ${i} min"; break; }
      sleep 60
    done
    summary | jq -e --arg r "$(rid "$d" | cut -c1-8)" '.uploads | index($r)' >/dev/null || { echo "FAIL: no ReleaseUploaded for R1 in 30 min"; exit 1; }
  } 2>&1 | logto ;;
roll4)
  # Row 4: `release roll R1` with the floor dwells (signed in each intent), on real gates. Stops: the prefix's $5 and
  # the day's $8 (every 5 min); a step held 30 min past its dwell (STEP_DWELL 600 s, first day 3600 s); the 1% step's
  # projection (the lead's ruling: once the first intent's 1% step commits, the spend's rate since the roll started,
  # carried over the plan's 8 h, past $5 stops the row there).
  R=$(rid "$B/r1"); RL=$O/roll.log
  say() { echo "$(date -u +%FT%TZ) $*" | scrub | scrub2 | tee -a "$RL"; }
  say "release roll r1 $R (step dwell 600 s, first day 3600 s)"
  t0=$(date +%s); s0=$(spent "$(cat "$O/start.iso")"); i=0; held=""; since=$(date +%s); projected=""
  while true; do
    v=$(summary 2>&1) || { say "view: $(echo "$v" | tail -1)"; sleep 30; continue; }
    if [ $((i % 5)) -eq 0 ]; then
      s=$(stops); ok=$?; say "$(echo "$s" | tr '\n' ' '); $v"
      [ $ok -eq 0 ] || { say "STOP: the spend stop; graft-ops' cron off"; cronoff | scrub | tee -a "$RL"; exit 3; }
    fi
    i=$((i + 1))
    cur=$(echo "$v" | jq -c .current)
    # The first time any intent's 1% step committed (next >= 2 on a site day: drain, 1%), project the roll's spend.
    if [ -z "$projected" ] && echo "$v" | jq -e '.current.next >= 2' >/dev/null 2>&1; then
      now=$(spent "$(cat "$O/start.iso")"); el=$(( $(date +%s) - t0 ))
      # The plan's 8 h roll; F348's single FrontRoll at the floor dwells takes about 70 min, so 2 h there (attempt 8
      # carried a Workflows day's rate over 8 h, $5.37, past its $3 stop).
      hz=$((8 * 3600)); [ -n "$F348" ] && hz=7200
      p=$(python3 -c "print(round($now + ($now - ${s0:-0}) / max($el, 1) * ($hz - $el), 2))")
      projected=$p; say "PROJECTION at the first 1% step's commit: \$$now now, \$$(python3 -c "print(round($now - ${s0:-0}, 2))") over ${el} s of roll, \$$p at $((hz / 3600)) h (stop \$$STOP)"
      echo "$p" >"$O/projection.usd"
      python3 -c "import sys; sys.exit(0 if $p < $STOP else 1)" || { say "STOP: the projection passes \$$STOP"; cronoff | scrub | tee -a "$RL"; exit 4; }
    fi
    # The Workflows day (attempt 5, the lead's (b)): its deployment once a minute, which `tests/m7/r47/probes.py` joins
    # with graft-ops' probe lines, so each probe's answering version and its time since the deployment are measured.
    echo "$cur" | jq -e '.intent | test("target: Workflows")' >/dev/null 2>&1 &&
      echo "$(date -u +%FT%TZ) $(dep "$WF")" >>"$O/workflows-deps.log"
    if [ "$cur" = null ]; then
      held=""
      pages
      a=$("$G" $C release roll "$R" --entries "$K/pages.json" --key "$W/customer.key" --edge "$EDGE" --step-dwell-s 600 --first-day-s 3600 2>&1)
      say "roll: $(echo "$a" | tr '\n' ' ')"
      # F348's row rolls one FrontRoll and nothing else (the lead's terms for attempt 9): any other intent stops the row
      # at once, with graft-ops' cron off, and the chain tears down.
      if [ -n "$F348" ] && echo "$a" | grep -q 'release roll: intent' && ! echo "$a" | grep -q 'release roll: intent [0-9A-Z]* FrontRoll '; then
        say "STOP: the roll's intent is not a FrontRoll"; cronoff | scrub | tee -a "$RL"; exit 8
      fi
      echo "$a" | grep -q '"roll": *"done"' && { say "$(summary)"; say "DONE"; exit 0; }
    elif [ "$cur" != "$held" ]; then held=$cur; since=$(date +%s)
    else
      # Held 30 min past its dwell: a site day's first-day hold (step 6) and an ops or front roll's 1% step (step 0)
      # dwell 3600 s; every other step 600 s, twice that when starved.
      lim=$((1200 + 1800))
      echo "$cur" | jq -e '(.intent | test("SiteDay \\{ target: Site")) and .next == 6 or (.intent | test("^(OpsRoll|FrontRoll)")) and .next == 0' \
        >/dev/null && lim=$((3600 + 1800))
      [ $(($(date +%s) - since)) -gt $lim ] && { say "STALL: $cur held ${lim} s; the row stops"; cronoff | scrub | tee -a "$RL"; exit 2; }
    fi
    sleep 60
  done ;;
meta0)
  # F348's control: the unauthenticated GET /api/v3/meta through graft-front on its Wrangler version (R0), before any
  # roll. 200 here and after graft-ops' FrontRoll; attempt 7's rolled front answered 404 to every request off git's paths.
  { stops || exit 1
    echo "front before the roll: $(dep "$FRONT")"; tag_of "$FRONT"
    tag_of "$FRONT" | jq -se 'any(.[]; .tag | test("^[0-9]+-"))' >/dev/null && { echo "STOP: the front already runs a graft-ops version"; exit 1; }
    c=$(curl -s -o "$K/meta0.body" -w '%{http_code}' -m 60 "$HOST_URL/api/v3/meta"); echo "GET $HOST_URL/api/v3/meta (R0 front): $c $(head -c 80 "$K/meta0.body" | tr -d '\n')"
    [ "$c" = 200 ]
  } 2>&1 | logto; exit "${PIPESTATUS[0]}" ;;
f348)
  # F348 after the FrontRoll: the front serves graft-ops' upload of R1 at 100%, the same GET /api/v3/meta answers 200,
  # and the journeys through the host gate the row (the seed's org repository create, an issue and its comment, clone,
  # push and clone). The deployed version's EDGE binding is read too, but no version read returns props (F288), so
  # the read cannot tell a bound {ssh:true} from none: the requests are the evidence.
  { stops || exit 1; fail=0
    R=$(rid "$B/r1" | cut -c1-16)
    echo "front after the roll: $(dep "$FRONT")"
    v=$(api "/workers/scripts/$FRONT/deployments" | jq -r '.result.deployments[0] | select(.versions | length == 1 and .[0].percentage == 100) | .versions[0].version_id')
    [ -n "$v" ] || { echo "FAIL: the front is not one version at 100%"; fail=1; }
    one=$(api "/workers/scripts/$FRONT/versions/$v")
    echo "$one" | jq -c '{version: .result.id[0:8], tag: .result.annotations["workers/tag"][0:24], message: .result.annotations["workers/message"]}'
    echo "$one" | jq -e --arg r "$R" '.result.annotations["workers/message"] == "graft-ops upload" and (.result.annotations["workers/tag"] | test("^[0-9]+-" + $r))' >/dev/null &&
      echo "PASS the front serves graft-ops' upload of R1 $R" || { echo "FAIL: the front's version is not graft-ops' upload of R1"; fail=1; }
    echo "EDGE binding, versions read: $(echo "$one" | jq -c '[.result.resources.bindings[] | select(.name == "EDGE")]')"
    echo "EDGE binding, beta workers read: $(api "/workers/workers/$FRONT/versions/$v" | jq -c '[.result.bindings[]? | select(.name == "EDGE")]')"
    echo "(no version read returns props, F288: these show the binding, not its props)"
    c=$(curl -s -o "$K/meta1.body" -w '%{http_code}' -m 60 "$HOST_URL/api/v3/meta"); echo "GET $HOST_URL/api/v3/meta (R1 front, graft-ops): $c $(head -c 80 "$K/meta1.body" | tr -d '\n')"
    [ "$c" = 200 ] && echo "PASS GET /api/v3/meta 200 after the FrontRoll" || { echo "FAIL: GET /api/v3/meta $c after the FrontRoll"; fail=1; }
    for j in seed issue git; do
      case $j in seed) J seed "$HOST_URL" "$EDGE" "$W/bed.token" "$K" ;; *) J "$j" "$HOST_URL" "$K" ;; esac
      r=$?; echo "journey $j exit $r"; [ $r = 0 ] || fail=1
    done
    echo "F348 row: $([ $fail = 0 ] && echo PASS || echo FAIL)"
    [ $fail = 0 ]
  } 2>&1 | logto; exit "${PIPESTATUS[0]}" ;;
f349a)
  # F349 step 1 (the lead's GO of 2026-12-12): `release roll R1`, the bad front. graft-ops deploys it at 1%, its probe
  # reads F348's 404 and breaches once the deployment is OVERRIDE_SETTLE old, and, a FrontRoll carrying no undo, it
  # pages. Then the customer's Abort to R0 returns the front to R0 at 100%. No breach in 30 min stops the row, and
  # step 2 does not run.
  R=$(rid "$B/r1"); R0=$(cat "$K/r0.id"); RL=$O/roll1.log
  say() { echo "$(date -u +%FT%TZ) $*" | scrub | scrub2 | tee -a "$RL"; }
  t0=$(date -u +%FT%TZ); echo "$t0" >"$O/step1.iso"
  pages
  a=$("$G" $C release roll "$R" --entries "$K/pages.json" --key "$W/customer.key" --edge "$EDGE" --step-dwell-s 600 --first-day-s 3600 2>&1)
  say "roll R1: $(echo "$a" | tr '\n' ' ')"
  id=$(echo "$a" | grep -oE 'release roll: intent [0-9A-Z]+ FrontRoll ' | awk '{print $4}')
  [ -n "$id" ] || { say "STOP: R1's roll is not a FrontRoll"; cronoff | scrub | tee -a "$RL"; exit 8; }
  echo "$id" >"$K/intent1.id"
  paged=""
  for i in $(seq 1 30); do
    sleep 60
    say "$(dep "$FRONT") $(summary | jq -c '{current: (.current | if . then {next, state} else null end)}')"
    python3 tests/m7/r47/logs.py "$INSTALL" "$t0" "$(date -u +%FT%TZ)" "graft-ops gate Front" "PAGE graft-ops" >"$O/step1-logs.json" 2>/dev/null || continue
    jq -c '{term, lines, distinct: [.distinct[] | {count, first, last, example: .example[0:400]}]}' "$O/step1-logs.json" | scrub | tee -a "$RL" >/dev/null
    # The breach the row is for: N+1's own 404. A GATE_PROBE page on another answer (N's version: the override did not
    # reach N+1) is a breach too, but not this one, so it stops the row as no breach does.
    if jq -e 'select(.term == "PAGE graft-ops") | .distinct[] | select(.example | test("GATE_PROBE"))' "$O/step1-logs.json" >/dev/null; then
      paged=1
      jq -e 'select(.term == "PAGE graft-ops") | .distinct[] | select(.example | test("GATE_PROBE: Front N\\+1 [0-9a-f-]+ answered 404"))' \
        "$O/step1-logs.json" >/dev/null && paged=404
      break
    fi
  done
  [ "$paged" = 404 ] || { say "STOP: no GATE_PROBE page on N+1's 404 in 30 min (paged: ${paged:-no}); step 2 does not run"; cronoff | scrub | tee -a "$RL"; exit 1; }
  say "PASS step 1: R1 paged on GATE_PROBE"
  # The return to N: the customer's Abort to R0, which graft-ops runs to R0 at 100% and IntentDone.
  a=$(customer "{\"Abort\": {\"intent\": \"$id\", \"target\": \"$R0\"}}" abort1); say "$a"
  echo "$a" | grep -q '"status":201' || { say "STOP: the Abort did not commit"; cronoff | scrub | tee -a "$RL"; exit 1; }
  for i in $(seq 1 20); do
    sleep 60
    v=$(summary); say "$(dep "$FRONT") $(echo "$v" | jq -c '{current: (.current | if . then {next, state} else null end)}')"
    echo "$v" | jq -e '.current == null' >/dev/null && break
  done
  summary | jq -e '.current == null' >/dev/null || { say "STOP: the Abort did not end in 20 min"; cronoff | scrub | tee -a "$RL"; exit 1; }
  c=$(curl -s -o "$K/meta-abort.body" -w '%{http_code}' -m 60 "$HOST_URL/api/v3/meta"); say "GET /api/v3/meta after the Abort: $c"
  [ "$c" = 200 ] || { say "STOP: meta $c after the Abort"; exit 1; }
  say "DONE step 1" ;;
f349b)
  # F349 step 2: R2 = R0's front with a marker, a correct front; graft-ops uploads it, and `release roll R2` must pass
  # its 1% step on the probe with Starved(0) counts and its 100% step with no STEP_MIN_ENTRIES alarm.
  { stops || exit 1
    d=$B/r2; rm -rf "$d"; mkdir -p "$d/front"; cp "$B/formats.txt" "$d/"
    cp "$B/r0/front/index.js" "$B/r0/front/index_bg.wasm" "$d/front/"
    echo 'export const BM7SH = "bm7sh-r2 front";' >"$d/front/marker.js"
    mkrel "$d" "bm7sh-r2 $(git rev-parse --short HEAD)" || { echo "STOP: R2 not signed"; exit 1; }
    echo "R2 $(rid "$d"): $(jq -c '[.files[].name]' "$d/release.json")"
    (cd "$d" && find . -type f | sed 's#^\./##' | sort | while read -r f; do
      "$WRANGLER" r2 object put "$RELEASES/bm7sh-r2/$f" --file "$f" --remote >/dev/null 2>&1 && echo "put bm7sh-r2/$f" || { echo "PUT FAILED bm7sh-r2/$f"; exit 1; }
    done) || exit 1
    for i in $(seq 1 30); do
      summary | jq -e --arg r "$(rid "$d" | cut -c1-8)" '.uploads | index($r)' >/dev/null && { echo "R2 uploaded by graft-ops after ${i} min"; break; }
      sleep 60
    done
    summary | jq -e --arg r "$(rid "$d" | cut -c1-8)" '.uploads | index($r)' >/dev/null || { echo "FAIL: no ReleaseUploaded for R2 in 30 min"; exit 1; }
  } 2>&1 | logto; [ "${PIPESTATUS[0]}" = 0 ] || exit 1
  R=$(rid "$B/r2"); RL=$O/roll2.log
  say() { echo "$(date -u +%FT%TZ) $*" | scrub | scrub2 | tee -a "$RL"; }
  t0=$(date -u +%FT%TZ); echo "$t0" >"$O/step2.iso"; held=""; since=$(date +%s)
  while true; do
    v=$(summary 2>&1) || { say "view: $(echo "$v" | tail -1)"; sleep 30; continue; }
    cur=$(echo "$v" | jq -c .current)
    if [ "$cur" = null ]; then
      pages
      a=$("$G" $C release roll "$R" --entries "$K/pages.json" --key "$W/customer.key" --edge "$EDGE" --step-dwell-s 600 --first-day-s 3600 2>&1)
      say "roll R2: $(echo "$a" | tr '\n' ' ')"
      if echo "$a" | grep -q 'release roll: intent' && ! echo "$a" | grep -q 'release roll: intent [0-9A-Z]* FrontRoll '; then
        say "STOP: R2's intent is not a FrontRoll"; cronoff | scrub | tee -a "$RL"; exit 8
      fi
      echo "$a" | grep -q '"roll": *"done"' && break
    elif [ "$cur" != "$held" ]; then held=$cur; since=$(date +%s); say "$(dep "$FRONT") $(echo "$cur" | jq -c '{next, state}')"
    elif [ $(($(date +%s) - since)) -gt 5400 ]; then say "STALL: $cur held 5400 s"; cronoff | scrub | tee -a "$RL"; exit 2
    fi
    sleep 60
  done
  sleep 90
  python3 tests/m7/r47/logs.py "$INSTALL" "$t0" "$(date -u +%FT%TZ)" "graft-ops gate Front" "PAGE " "ALARM " >"$O/step2-logs.json"
  jq -c '{term, lines, distinct: [.distinct[] | {count, first, last, example: .example[0:400]}]}' "$O/step2-logs.json" | scrub | tee -a "$RL"
  g=$(jq -r 'select(.term == "graft-ops gate Front") | .lines' "$O/step2-logs.json")
  # The lead's line for step 2 (2026-12-12): no starved verdict, no breach on any read once the deployment holds N+1,
  # and every probe after that 200 from N+1's own version. Reads before the 1% deployment, or younger than
  # `OVERRIDE_SETTLE` (60 s) after it, are not taken (`ops::unread`; the lead's ruling on attempt 15, whose read 0.3 s
  # after the deployment reached N), so the check starts 60 s after the deployment's `created_on` in roll2.log.
  bad=$(jq -r 'select(.term == "graft-ops gate Front") | [.distinct[] | select(.example | test("roll: probe .* -> Starved"))] | length' "$O/step2-logs.json")
  dep_at=$(date -u -d "$(grep -o '"created_on":"[^"]*"' "$RL" | head -1 | cut -d'"' -f4 | cut -c1-19)Z + 61 seconds" +%FT%T)
  python3 tests/m7/r47/logs.py "$INSTALL" "${dep_at}Z" "$(date -u +%FT%TZ)" "graft-ops gate Front roll" >"$O/step2-after.json"
  n1=$(grep -o '"versions":\["[0-9a-f]\{8\} 1"' "$RL" | head -1 | grep -o '[0-9a-f]\{8\}')
  br=$(jq -r '[.distinct[] | select(.example | test("-> Breach")) | .count] | add // 0' "$O/step2-after.json")
  python3 tests/m7/r47/probereads.py "$INSTALL" "${dep_at}Z" "$(date -u +%FT%TZ)" "$n1" >"$O/step2-reads.jsonl"; pr=$?
  notok=$([ "$pr" = 0 ] && echo 0 || tail -1 "$O/step2-reads.jsonl")
  say "step 2 from ${dep_at}Z, OVERRIDE_SETTLE after the deployment (N+1 $n1): breaches $br, probe reads not all 200 from N+1 $notok"
  pass=$(jq -r 'select(.term == "graft-ops gate Front") | [.distinct[] | select(.example | test("probe Some\\(Pass\\) count Starved\\(0\\) -> Pass"))] | length' "$O/step2-logs.json")
  pg=$(jq -r 'select(.term == "PAGE ") | .lines' "$O/step2-logs.json"); al=$(jq -r 'select(.term == "ALARM ") | [.distinct[] | select(.example | test("STEP_MIN|unjudged"))] | length' "$O/step2-logs.json")
  c=$(curl -s -o "$K/meta2.body" -w '%{http_code}' -m 60 "$HOST_URL/api/v3/meta")
  say "step 2: gate lines $g, Starved verdicts $bad, Pass on the probe over Starved(0) $pass; PAGE $pg; STEP_MIN alarms $al; meta $c; front $(dep "$FRONT")"
  [ "${bad:-1}" = 0 ] && [ "${pass:-0}" -ge 1 ] && [ "${pg:-1}" = 0 ] && [ "${al:-1}" = 0 ] && [ "$c" = 200 ] \
    && [ "${br:-1}" = 0 ] && [ "${notok:-1}" = 0 ] && [ -n "$n1" ] \
    && say "PASS step 2" || { say "FAIL step 2"; exit 1; } ;;
edgecheck)
  # Row 16: the EdgeRoll and the FrontRoll were judged on graft-ops' probes of N+1 (`edge-probe`, `front-probe`): each
  # has a gate read `probe Some(Pass)`, none `probe None` (a front or N+1 with no version report, judged on counts
  # alone), no breach graft-ops took, and no `committed unjudged` alarm for either. Every `graft-ops gate` line from the
  # row's start, from Workers Logs (`tests/m7/r47/logs.py`).
  { python3 tests/m7/r47/logs.py "$INSTALL" "$(cat "$O/start.iso")" "$(date -u +%FT%TZ)" "graft-ops gate Edge" \
      "graft-ops gate Front" "committed unjudged" >"$O/edgecheck.json" || { echo "STOP: the logs query failed"; exit 1; }
    jq -c '{term, lines, distinct: [.distinct[] | {count, first, last, example: (.example[0:300])}]}' "$O/edgecheck.json"
    fail=0
    for s in Edge Front; do
      n() { jq -r --arg t "graft-ops gate $s" --arg re "$1" 'select(.term == $t) | [.distinct[] | select(.example | test($re)) | .count] | add // 0' "$O/edgecheck.json"; }
      pass=$(n " roll: probe Some\\(Pass\\)"); none=$(n " roll: probe None"); taken=$(n " roll: .* -> Breach\\(")
      echo "$s roll: reads that passed on the probe $pass, with no probe verdict $none, breaches taken $taken"
      [ "${pass:-0}" -ge 1 ] && [ "${none:-1}" = 0 ] && [ "${taken:-1}" = 0 ] || { echo "FAIL: the $s roll was not judged on its probe"; fail=1; }
    done
    u=$(jq -r 'select(.term == "committed unjudged") | [.distinct[] | select(.example | test("(Edge|Front).s [0-9]+% step")) | .count] | add // 0' "$O/edgecheck.json")
    echo "Edge or Front steps committed unjudged: $u"; [ "${u:-1}" = 0 ] || fail=1
    echo "edgecheck: $([ $fail = 0 ] && echo PASS || echo FAIL)"; [ $fail = 0 ]
  } 2>&1 | logto; exit "${PIPESTATUS[0]}" ;;
pagescan)
  # Row 4: every PAGE and ALARM line and each gate verdict since the row's start (`tests/m7/r47/logs.py`); exit 1 on a PAGE.
  { python3 tests/m7/r47/logs.py "$INSTALL" "$(cat "$O/start.iso")" "$(date -u +%FT%TZ)" "PAGE " "ALARM " "graft-ops gate" >"$O/pagescan.json"
    jq -c '{term, lines, distinct: [.distinct[] | {count, first, last, example: (.example[0:220])}]}' "$O/pagescan.json"
    n=$(jq -r 'select(.term == "PAGE ") | .lines' "$O/pagescan.json"); echo "PAGE lines: ${n:-?}"
    if [ -n "$F349" ]; then
      # F349: the only pages are step 1's probe breach of R1.
      o=$(jq -r 'select(.term == "PAGE ") | [.distinct[] | select(.example | test("GATE_PROBE") | not)] | length' "$O/pagescan.json")
      echo "PAGE lines other than step 1's GATE_PROBE breach: ${o:-?}"; [ "${o:-1}" = 0 ] && [ "${n:-0}" -ge 1 ]
    else [ "${n:-1}" = 0 ]; fi
  } 2>&1 | logto; exit "${PIPESTATUS[0]}" ;;
*) echo "phase: start keys image tf init sites genesis ops front vault seal bundles put roll tags seed before enable after git j2 j4 actions revoke teardown spend; row 4: r0 enable4 r1 roll4 pagescan; row 16: edgecheck"; exit 2 ;;
esac
