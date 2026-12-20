#!/usr/bin/env bash
# The calibration's `cal` step at $0, on its own command line (the lead's condition for the third row, 2026-12-07): the
# rerun's `cal` died on a token written to one directory and read from another, which the bed missed because it calls
# drive.mjs itself. This runs `bash tests/m7/wp4/run7.sh cal` unchanged, with every outside call local:
#   - `drive.mjs deploy` calls this script as its wrangler (WRANGLER_BIN): `r2 bucket list|create` answer as for a new
#     bucket, `deploy` keeps the config, and `secret put TOKEN` takes the token from stdin as wrangler does and serves
#     that config's client (`cal.mjs`, behind `fake.mjs`) in local workerd at STUB_HOST, with the token it was given.
#   - STUB_HOST is the edge (`/edge`, fake.mjs's stand-in: 201s, 200s, a 503 on every 7th release, and main's ref),
#     the tools edge (`/tools/member`, a leader that shed nothing) and the load client.
#   - The prefix meter is read for real (`acctcost.py`, read-only) under a prefix that owns nothing, so it reads $0 and
#     the fit keeps every step.
# Passes when `cal` exits 0, its `fit`, `step`, `refused`, `stepUsd` and `summary` lines are in <K>/row/cal.jsonl, the
# token was written and read in the same directory, and every user the edge saw is one of users.json's.
#   bash tests/m7/wp4/load/stub.sh            # from the repository root; leaves nothing running
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../../../.." && pwd)
W=$root/tests/m0/node_modules/.bin/wrangler
S=${STUB_DIR:-/tmp/bf62stub}; PORT=${STUB_PORT:-8851}

if [ "${1:-}" = r2 ]; then
  # `r2 bucket list` (no bucket yet) and `r2 bucket create`.
  [ "${3:-}" = create ] && echo "created $4"; exit 0
fi
if [ "${1:-}" = deploy ]; then
  cp "$3" "$S/deployed.json"; echo "deployed $(jq -r .name "$3")"; exit 0
fi
if [ "${1:-}" = secret ]; then
  tok=$(cat); [ -n "$tok" ] || { echo "no token on stdin"; exit 1; }
  # The deployed config with fake.mjs in front, its FakeEdge, the token as a var, and no global_fetch_strictly_public.
  jq --arg main "$here/fake.mjs" --arg tok "$tok" --arg abort "${STUB_ABORT:-}" '.main = $main | .vars = {TOKEN: $tok, EDGE_DELAY_MS: "100", STUB_ABORT: $abort}
    | .compatibility_flags = ["nodejs_compat"] | del(.workers_dev, .preview_urls)
    | .durable_objects.bindings += [{name: "EDGE", class_name: "FakeEdge"}]
    | .migrations[0].new_sqlite_classes += ["FakeEdge"]' "$S/deployed.json" >"$S/dev.json"
  # Detached from this call's pipes: drive.mjs's execFileSync returns only once every holder of its stdout closes it.
  # `setsid -f` makes it a session leader, so its pid is its group's, which `stop` kills.
  (cd "$S" && setsid -f sh -c 'echo $$ >dev.pid; exec "$0" dev --port "$1" -c dev.json --persist-to state' "$W" "$PORT" \
    >"$S/dev.log" 2>&1 </dev/null) >/dev/null 2>&1
  for _ in $(seq 60); do grep -q "Ready on" "$S/dev.log" && { echo "secret TOKEN put"; exit 0; }; sleep 1; done
  tail -20 "$S/dev.log"; exit 1
fi

# The check.
[ -x "$W" ] || { echo "no wrangler at $W (npm install in tests/m0)"; exit 1; }
rm -rf "$S"; mkdir -p "$S"
P=graft-m7stub K=$S/k L=$S/l
mkdir -p "$K/row" "$L"; chmod 700 "$K"
# Only the local workerd's own process group, never this script's, then anything still on its port's command line.
stop() {
  local g; g=$([ -f "$S/dev.pid" ] && ps -o pgid= "$(cat "$S/dev.pid")" | tr -d ' ')
  [ -n "$g" ] && [ "$g" != "$(ps -o pgid= $$ | tr -d ' ')" ] && kill -- -"$g" 2>/dev/null
  pkill -f "dev --port $PORT -c dev.json" 2>/dev/null
  return 0
}
trap stop EXIT
date -u +%FT%TZ >"$K/start.iso"
( umask 077; for f in tools.token bed.token; do openssl rand -hex 16 >"$K/$f"; done
  echo "ghp_stubownerpat000000000000000000000000" >"$K/row/m7w.pat" )
echo '{"name":"m7w/bf62","repo":196608,"issues":200}' >"$K/row/seed.json"
node -e '
const users = Array.from({ length: 720 }, (_, k) => ({ login: `cal-u${k}`, id: 7410001 + k, token: `ghp_stub${String(k).padStart(32, "0")}` }));
require("fs").writeFileSync(process.argv[1], JSON.stringify(users), { mode: 0o600 });' "$K/row/users.json"
# run7.sh's own `cal`, with the third row's 240 clients and small steps: the call path, not the load, is what is checked.
# ABORT=1: the BF-62 rerun's early abort at 0.75 minutes on a stub whose members change term every 4 s and confirm
# entries in 900 ms with a `Confirm` step-down, a 90 s step it must cut short, so `cal` exits 10 with an `earlyAbort`
# line naming the leader changes and the confirm (the fake edge answers well over 90%, so not the answered share), and
# an ABORT mark. `plan.mjs` `earlyAbort`'s own test covers each line's boundary.
# SCALE=1: M8-WP6's `scale` step (LR-6's mix) on the same command line, 30 requests a second for 12 s: it exits 0 and
# its client sent every kind of the mix to the stand-in edge as seeded users.
# GUARD=1: the next full row's rolling guard. The stub's term holds for 60 s, so the early abort at 0.25 minutes
# passes, then moves every 2 s, so the guard's leader-change line stops the 180 s step: `cal` exits 10 with a `guard`
# line and a GUARD mark. `plan.mjs` `rollingGuard`'s own test covers each line's boundary.
[ -n "${GUARD:-}" ] && ABORT=guard
[ -n "${SCALE:-}" ] && export STUB_STEP=scale SCALE_STEPS=${STUB_STEPS:-30:12}
# NETS=1 (with SCALE=1): LR-6's Part 2 load, four networks in nets.json and SCALE_MERGES=1, at 60 a second for 20 s so
# the rare kinds come up: reads reach every network, and a merge goes to the write repository.
if [ -n "${NETS:-}" ]; then
  export SCALE_MERGES=1 SCALE_STEPS=${STUB_STEPS:-60:20}
  echo '[{"repo":"m7w/bf62","main":null,"issues":196},{"repo":"m8scale/linux","main":"'"$(printf 'b%.0s' {1..40})"'","issues":0},
    {"repo":"m8scale/net2","main":"'"$(printf 'c%.0s' {1..40})"'","issues":0},{"repo":"m8scale/net3","main":"'"$(printf 'c%.0s' {1..40})"'","issues":0}]' >"$K/row/nets.json"
fi
abort=${ABORT:+0.75}
[ -n "${GUARD:-}" ] && abort=0.25
P=$P K=$K L=$L STUB_HOST=http://127.0.0.1:$PORT WRANGLER_BIN=$here/stub.sh STUB_DIR=$S STUB_PORT=$PORT LAG_S=5 \
  STUB_ABORT=${ABORT:-} ABORT_AFTER_MIN=$abort \
  CAL_N=240 CAL_STEPS=${STUB_STEPS:-$([ -n "${GUARD:-}" ] && echo 20:180 || { [ -n "$abort" ] && echo 20:90; } || echo 20:8,40:8)} CAL_IN_FLIGHT=40 \
  bash "$root/tests/m7/wp4/run7.sh" "${STUB_STEP:-cal}" >"$S/cal.out" 2>&1
e=$?
echo "run7.sh ${STUB_STEP:-cal}: exit $e"
fail=0
check() { if eval "$2"; then echo "ok   $1"; else echo "FAIL $1"; fail=1; fi; }
if [ -n "${GUARD:-}" ]; then
  check "cal exits 10 on the rolling guard" '[ $e = 10 ]'
  check "the early abort passed" 'jq -e "select(.earlyAbort) | (.earlyAbort.why | length) == 0" "$K/row/cal.jsonl" >/dev/null'
  check "the guard line names the leader changes" 'jq -e "select(.guard) | .guard.why == [.guard.why[0]] and (.guard.why[0] | test(\"leader changes in 10 min\"))" "$K/row/cal.jsonl" >/dev/null'
  check "a GUARD mark for the chain" 'grep -q "MARK GUARD:" "$L/marks.log"'
  check "the load stopped short of its 180 s step" 'jq -e "select(.summary) | .summary.stopped.guard | length == 1" "$K/row/cal.jsonl" >/dev/null'
  [ $fail = 0 ] || { echo "--- cal.out"; tail -20 "$S/cal.out"; echo "--- cal.log"; tail -20 "$L/cal.log"; }
  exit $fail
fi
if [ -n "$abort" ]; then
  check "cal exits 10 on the early abort" '[ $e = 10 ]'
  check "the earlyAbort line names the leader changes and the confirm" 'jq -e "select(.earlyAbort) | .earlyAbort | (.why | length == 2) and (.why[0] | test(\"leader changes\")) and (.why[1] | test(\"confirm p50 900\")) and .calls > 0" "$K/row/cal.jsonl" >/dev/null'
  check "an ABORT mark for the chain" 'grep -q "MARK ABORT:" "$L/marks.log"'
  check "the load stopped short of its 90 s step" 'jq -e "select(.summary) | .summary.stopped.abort | length == 2" "$K/row/cal.jsonl" >/dev/null'
  check "entry confirms were kept with their size" 'jq -e "select(.confirmMs) | .bytes == 120000 and .commands == 3" "$K/row/entry-confirms.jsonl" >/dev/null'
  [ $fail = 0 ] || { echo "--- cal.out"; tail -20 "$S/cal.out"; echo "--- cal.log"; tail -20 "$L/cal.log"; }
  exit $fail
fi
if [ -n "${SCALE:-}" ]; then
  check "scale exits 0" '[ $e = 0 ]'
  check "the run used the scale mix" 'jq -e "select(.summary) | .summary.commands > 0" "$K/row/cal.jsonl" >/dev/null'
  kinds=$(jq -c 'select(.step) | .step.kinds | keys' "$K/row/cal.jsonl" | head -1)
  for k in read graphql web ci; do check "the $k kind reached the edge" "echo '$kinds' | jq -e 'index(\"$k\")' >/dev/null"; done
  check "every kind answered 2xx" 'jq -e "select(.step) | .step.kinds | to_entries | all(.value.codes | keys | all(startswith(\"2\")))" "$K/row/cal.jsonl" >/dev/null'
  seen=$(curl -s "http://127.0.0.1:$PORT/edge/_fake/log" | jq '[.[].who] | unique')
  check "every request went as a seeded user" "[ \"\$(echo '$seen' | jq '[.[] | select(startswith(\"bad:\"))] | length')\" = 0 ]"
  check "no token in the row's lines" '! grep -q "ghp_stub" "$K/row/cal.jsonl" "$S/cal.out"'
  if [ -n "${NETS:-}" ]; then
    log=$(curl -s "http://127.0.0.1:$PORT/edge/_fake/log")
    for r in m7w/bf62 m8scale/linux m8scale/net2 m8scale/net3; do
      check "requests reached $r" "echo '$log' | jq -e '[.[] | select(.path | contains(\"/$r\"))] | length > 0' >/dev/null"
    done
    check "a merge went to the write repository" "echo '$log' | jq -e '[.[] | select(.method == \"PUT\" and (.path | test(\"/repos/m7w/bf62/pulls/[0-9]+/merge\$\")))] | length > 0' >/dev/null"
    check "no write went to a read network" "echo '$log' | jq -e '[.[] | select(.method != \"GET\" and (.path | contains(\"/m8scale/\")) and (.path | endswith(\"git-upload-pack\") | not))] | length == 0' >/dev/null"
    check "the start line names the merges and four networks" "grep -q '\"merges\":true,\"nets\":4' \"$K/row/cal.jsonl\""
  fi
  [ $fail = 0 ] || { echo "--- cal.out"; tail -20 "$S/cal.out"; echo "--- scale.log"; tail -20 "$L/scale.log"; }
  exit $fail
fi
check "cal exits 0" '[ $e = 0 ]'
check "deploy wrote load.token where run read it" '[ -s "$K/row/load.token" ] && [ ! -e "$K/load.token" ]'
for x in fit step refused stepUsd summary; do
  check "a $x line" 'grep -q "\"$x\"" "$K/row/cal.jsonl"'
done
check "the fit kept every step at \$0" 'jq -e "select(.fit) | .fit.dropped == []" "$K/row/cal.jsonl" >/dev/null'
check "commands were sent and answered" 'jq -e "select(.summary) | .summary.commands > 0" "$K/row/cal.jsonl" >/dev/null'
check "the 503s counted are the fake edge's releases" 'jq -e "select(.refused) | .refused.s503 >= 0" "$K/row/cal.jsonl" >/dev/null'
seen=$(curl -s "http://127.0.0.1:$PORT/edge/_fake/log" | jq '[.[].who] | unique')
check "every request went as a seeded user" "[ \"\$(echo '$seen' | jq '[.[] | select(startswith(\"bad:\"))] | length')\" = 0 ]"
check "no token in the row's lines" '! grep -q "ghp_stub" "$K/row/cal.jsonl" "$S/cal.out"'
[ $fail = 0 ] || { echo "--- cal.out"; tail -20 "$S/cal.out"; echo "--- cal.log"; tail -20 "$L/cal.log"; }
exit $fail
