#!/usr/bin/env bash
# LR-4 (`build/BUILD-PLAN.md`, M8-WP4; `tests/oraclebed/README.md`, "LR-4: the hosted plan"; the lead's GO of
# 2026-12-18: $5 or 2 hours, workers.dev only, no Terraform and no zone call, teardown by sweep): every GHES oracle of
# `run.sh` against a fresh small hosted install, then F285's, F240's and G35's reproductions. One step per call:
#   bash tests/oraclebed/lr4.sh <step>
# Steps, in order: build, push, up (sites, site day, edge, BED_TOKEN: m7t.sh's `src`), genesis (`release post`, no
# precreate, as f309.sh's `src-genesis`), oracles, f285, f240, g35, spend, down. `row [steps]` runs them (default up to
# g35) under one chain with the stops below, and `down` on any way out; LR-4 ran `row up genesis`, then `row oracles
# f285 f240 g35` as tests/fanout/costrow.sh's ROW=cmd with `costrow.env`.
# The install is m7t.sh's source under prefix graft-m8lr4 (three sites a, b, c in enam, weur, apac, the test-faults
# edge on workers.dev, `--ssh-off`, and m7t.sh's export bucket), with FORMATS_ENABLED every format the site build reads
# (`workers/site/formats.txt`, 32.68 among them) less the test format 127.1. `init --zone` names a zone that is never
# called: nothing here reads or writes a zone.
# Stops: the prefix's spend (tests/fanout/acctcost.py, the only meter) read every 5 minutes, past $STOP (5) the step is
# killed and the row torn down; WALL (7200 s) from `up`'s start likewise; a Cloudflare API call that hangs (curl's -m)
# fails its step, which tears down and reports (no retry).
# Needs CLOUDFLARE_*, CF_WORKERS_SUBDOMAIN, docker under sudo -n, tests/m0's wrangler, gh, terraform (TERRAFORM) and
# run.sh's tools.
set -uo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd); cd "$root" || exit 1
export P=${P:-graft-m8lr4}; tag=${P#graft-}
python3 tests/fanout/prodguard.py "$P" || exit 3  # production (graft-prod) shares the account: tests/fanout/prodguard.py
export L=${L:-$HOME/.cache/$tag} K=${K:-$HOME/.$P}
mkdir -p "$L" "$K"; chmod 700 "$K"
STOP=${STOP:-5}; WALL=${WALL:-7200}
G=$root/target/release/graftyard
EDGE_HOST=$P-src-edge.$CF_WORKERS_SUBDOMAIN.workers.dev; EDGE=https://$EDGE_HOST
ts() { awk '{ print strftime("%FT%TZ", systime(), 1), $0; fflush() }'; }
log() { tee -a "$L/$1.log" | ts >>"$L/all.log"; }
mark() { echo "$(date -u +%FT%TZ) MARK $*" | tee -a "$L/marks.log"; }
m7t() { bash tests/m7/wp7/m7t.sh "$@"; }
spend() { # the prefix's dollars, or `unknown` after 3 failed reads
  local o t
  for t in 1 2 3; do
    o=$(PREFIX=$P timeout 100 python3 tests/fanout/acctcost.py "$(cat "$L/start.iso")" 2>&1 | head -1)
    jq -e .prefix_usd >/dev/null 2>&1 <<<"$o" && { jq -r .prefix_usd <<<"$o"; return; }
    sleep 10
  done
  echo unknown
}
killtree() { local c; for c in $(pgrep -P "$1"); do killtree "$c"; done; kill -KILL "$1" 2>/dev/null; }
over() { [ "$1" != unknown ] && python3 -c 'import sys; sys.exit(0 if float(sys.argv[1]) >= float(sys.argv[2]) else 1)' "$1" "$2"; }

step=${1:-}
case "$step" in
build)
  # m7t.sh's build less the vault: the release CLI, the site's test-faults build (workers/site/build, which `sites add`
  # uploads; SKIP_SITE=1 when it is already this tree's), the release key and the gitshard image.
  cargo build -q --release -p graftyard 2>&1 | log build || exit 1
  [ -n "${SKIP_SITE:-}" ] || { (cd workers/site && worker-build --release --features test-faults) 2>&1 | tail -3 | log build || exit 1; }
  [ -f "$K/release.key" ] || { openssl genpkey -algorithm ed25519 -out "$K/release.key" 2>/dev/null; openssl pkey -in "$K/release.key" -pubout -out "$K/release.pub" 2>/dev/null; }
  git rev-parse --short HEAD >"$L/image.tag"
  sudo -n docker build -q -t "$P-gitshard:$(cat "$L/image.tag")" containers/git 2>&1 | log build || exit 1
  ;;
push)
  m7t push || exit 1
  d=$(awk -v r="/$P-gitshard]" 'index($0, "The push refers to repository") { on = index($0, r) > 0 }
    on && match($0, /digest: sha256:[0-9a-f]+/) { d = substr($0, RSTART + 8, RLENGTH - 8) } END { print d }' "$L/build.log")
  [ -n "$d" ] || { echo "no digest for gitshard"; exit 1; }
  echo "export IMG=\"registry.cloudflare.com/\$CLOUDFLARE_ACCOUNT_ID/$P-gitshard@$d\"" >"$L/env.sh"
  ;;
up)
  # shellcheck disable=SC1091
  . "$L/env.sh"; export IMG
  [ -f "$L/up.start" ] || date +%s >"$L/up.start"
  grep -vx '127.1' workers/site/formats.txt | paste -sd, >"$L/formats.txt"
  grep -qx 32.68 workers/site/formats.txt || { echo "formats.txt has no 32.68"; exit 1; }
  m7t src
  curl -s -m 30 -o /dev/null -w '%{http_code}\n' "$EDGE/api/v3/meta" | log src
  ;;
genesis)
  d=$K/src
  [ -f "$d/genesis.signed" ] || (cd "$d" && "$G" --config install.toml genesis --out genesis.unsigned --release-key "$K/release.pub" --offline-keys \
    && "$G" --config install.toml sign genesis.unsigned --out genesis.signed --key customer.key) 2>&1 | log src || exit 1
  out=$(cd "$d" && "$G" --config install.toml release post genesis.signed --edge "$EDGE" 2>&1)
  echo "$out" | log src
  echo "$out" | grep -q '"status":201\|"status":409' || exit 1
  ;;
oracles)
  # run.sh's HOSTED mode: every oracle through the recording front, which dials the edge's own address.
  B=$L/ob; mkdir -p "$B"
  HOSTED=$EDGE_HOST BED_TOKEN_FILE=$K/src/bed.token B=$B TERRAFORM=${TERRAFORM:-$(command -v terraform)} \
    bash tests/oraclebed/run.sh 2>&1 | log oracles
  exit "${PIPESTATUS[0]}"
  ;;
f285)
  # capbed's control round against the hosted edge: 16 clients of capa uncapped beside capb, one round (HOSTED=1, no
  # PUSH_CAPS on this edge). Pass: no capb or capa push fails "did not receive expected object".
  S=$L/capbed; mkdir -p "$S"; chmod 700 "$S"
  node tests/m7/bf86/seed.mjs "$EDGE" "$K/src/bed.token" "$S" 2>&1 | log f285 || exit 1
  HOSTED=1 KINDS=control ROUNDS=1 CLIENTS=16 BED_TOKEN_FILE=$K/src/bed.token \
    timeout 900 python3 tests/capbed/driver.py "$EDGE" "$S" 2097152 3 2>&1 | log f285
  n=$(python3 -c 'import json,sys; r=json.load(open(sys.argv[1]))["rounds"]
print(sum("did not receive expected object" in e for x in r for e in x["b_errors"] + [y for y in x.get("a_unnamed", [])] + [x.get("a_refusal_sample", "")]))' "$S/capbed.json")
  b=$(jq '[.rounds[].b_failed] | add' "$S/capbed.json"); a=$(jq '[.rounds[] | select(.kind == "control") | .a_refused] | add' "$S/capbed.json")
  echo "f285: \"did not receive expected object\" $n; capb failed $b; capa failed in control $a" | log f285
  [ "$n" = 0 ]
  ;;
f240)
  # l010's base fetches 8 at once beside squash merges, each failed fetch's request ids logged (L010_FETCH_TRACE).
  # Pass: 0 "error processing acks". N commits (default 600) in sessions of 5 to 15, half squash-merged.
  OUT=$L/l010; mkdir -p "$OUT"
  [ -f "$OUT/l010.json" ] || node tests/m7/wp7/l010.mjs setup "$EDGE" "$K/src/bed.token" "$OUT" 2>&1 | log f240
  L010_PAR=8 L010_FETCH_TRACE=1 timeout 2400 node tests/m7/wp7/l010.mjs push "$EDGE" "$OUT" "${N:-600}" 2>&1 | log f240
  rc=${PIPESTATUS[0]}
  n=$(grep -c "error processing acks" "$L/f240.log")
  echo "f240: exit $rc, \"error processing acks\" $n, fetch retries $(jq '.fetchRetries // 0' "$OUT/l010.json"), merged $(jq '.merged // 0' "$OUT/l010.json")" | log f240
  [ "$n" = 0 ]
  ;;
g35)
  # Workers Logs from `up` to now on the three sites and the edge: any `body changed in transit` line, and the
  # validate 422s that name a bad update line (G35's old symptom).
  python3 - "$P" "$(cat "$L/start.iso")" <<'PY' 2>&1 | log g35
import datetime, json, os, sys, urllib.request
p, a = sys.argv[1], sys.argv[2]
acct, tok = os.environ["CLOUDFLARE_ACCOUNT_ID"], os.environ["CLOUDFLARE_API_TOKEN"]
url = f"https://api.cloudflare.com/client/v4/accounts/{acct}/workers/observability/telemetry/query"
ms = lambda s: int(datetime.datetime.fromisoformat(s.replace("Z", "+00:00")).timestamp() * 1000)
end = int(datetime.datetime.now(datetime.UTC).timestamp() * 1000)
found = {}
for needle in ("body changed in transit", "bad update line"):
    n = 0
    for svc in [f"{p}-src-site-{c}" for c in "abc"] + [f"{p}-src-edge"]:
        body = {"queryId": "q", "timeframe": {"from": ms(a), "to": end}, "view": "calculations", "limit": 10,
                "parameters": {"filters": [{"key": "$metadata.service", "operation": "eq", "type": "string", "value": svc},
                                           {"key": "$metadata.message", "operation": "includes", "type": "string", "value": needle}],
                               "calculations": [{"operator": "count"}]}}
        req = urllib.request.Request(url, data=json.dumps(body).encode(), method="POST",
                                     headers={"authorization": f"Bearer {tok}", "content-type": "application/json"})
        c = json.load(urllib.request.urlopen(req, timeout=60))["result"]["calculations"]
        n += int(c[0]["aggregates"][0]["value"]) if c and c[0]["aggregates"] else 0
    found[needle] = n
print("g35:", json.dumps(found))
sys.exit(1 if found["body changed in transit"] or found["bad update line"] else 0)
PY
  exit "${PIPESTATUS[0]}"
  ;;
spend) echo "spend \$$(spend) on $P since $(cat "$L/start.iso")" | log spend ;;
down)
  # The sweep (tests/fanout/teardown.py --sweep through the test edge), then every kind under the prefix deleted and
  # read back (tests/m7/wp7/teardown.sh): it exits 1 naming anything left.
  echo "before teardown: \$$(spend)" | log spend
  bash tests/m7/wp7/teardown.sh "$P-src" "$K/src/bed.token" "$EDGE" 2>&1 | log teardown
  rc=${PIPESTATUS[0]}
  echo "after teardown: \$$(spend) (a read after the scripts are gone drops their usage; the row's cost is the read before)" | log spend
  exit "$rc"
  ;;
row)
  # Each step in order under the stops; any failure but an oracle's or a reproduction's ends the row. Every way out
  # tears down.
  # The steps named after `row`, or all of them. costrow.sh's stop sends SIGTERM, which ends the row the same way.
  shift; steps=${*:-up genesis oracles f285 f240 g35}; pid=""
  trap 'exit 143' TERM
  # NO_DOWN=1 keeps the install up after a row that passed (the first half, before costrow.sh runs the rest).
  trap 'rc=$?; [ -n "$pid" ] && killtree $pid; [ $rc = 0 ] && [ -n "${NO_DOWN:-}" ] && { mark "row: passed, kept up"; exit 0; }; mark "row: exit $rc, tearing down"; bash "$0" down >"$L/down.out" 2>&1; echo "down exit $?" | tee -a "$L/down.out"; tail -4 "$L/teardown.log"' EXIT
  # Each step's own limit, so a call that hangs (the stall rule) ends its step long before WALL.
  limit() { case $1 in up) echo 1800 ;; genesis|g35) echo 600 ;; oracles) echo 2700 ;; f285) echo 1200 ;; f240) echo 2700 ;; esac; }
  t0=$(date +%s); res=""
  for s in $steps; do
    mark "row: $s"; bash "$0" "$s" >"$L/$s.out" 2>&1 &
    pid=$!; tc=$(date +%s); ts0=$tc
    while kill -0 $pid 2>/dev/null; do
      sleep 15
      if [ $(( $(date +%s) - tc )) -ge 300 ]; then
        tc=$(date +%s); sp=$(spend); echo "row $s: \$$sp (stop \$$STOP)" | log spend
        if [ "$sp" = unknown ] || over "$sp" "$STOP"; then mark "STOP: spend $sp during $s"; killtree $pid; wait $pid; exit 3; fi
      fi
      [ -f "$L/up.start" ] && [ $(( $(date +%s) - $(cat "$L/up.start") )) -ge "$WALL" ] && { mark "STOP: $WALL s during $s"; killtree $pid; wait $pid; exit 4; }
      [ $(( $(date +%s) - ts0 )) -ge "$(limit "$s")" ] && { mark "STOP: $s past $(limit "$s") s (a hung call?)"; killtree $pid; wait $pid; exit 7; }
    done
    wait $pid; rc=$?; pid=""; mark "row: $s exit $rc"; res="$res $s=$rc"
    case $s in up|genesis) [ $rc = 0 ] || exit $rc ;; esac
  done
  mark "row:$res; $(( $(date +%s) - t0 )) s"
  ;;
*) echo "usage: lr4.sh build|push|up|genesis|oracles|f285|f240|g35|spend|down|row"; exit 1 ;;
esac
