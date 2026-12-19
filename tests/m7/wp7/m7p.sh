#!/usr/bin/env bash
# L0-10 at BM-7, hosted (`tests/m7/results/m7-wp7-l010-plan.md`): m7t.sh's precreated vault pair under graft-m7p, with
# l010.mjs's 10,000 replayed agent commits on the source, resolved before the cutoff and after the restore, and F309's
# SSH clone tried through a second Spectrum app on tcp/2222 of the Pro zone (option (a)). One step per call:
#   bash tests/m7/wp7/m7p.sh <step>
# In order: build, push (then set IMG and SIMG in $L/env.sh), ssh-prep, src, src-install, vault, seed-a, l010-setup,
# l010-push, resolve before, cutoff, seed-b, late, resolve late, s3, plan-wait, src-down, dst, apply, check, spectrum,
# resolve after, spend, down. Every m7t.sh step runs through m7t.sh with P=graft-m7p and SSH_DST=1.
# Stops (the lead's GO): $2.5 on the precreate (m7t.sh), $5 on the prefix while `l010-push` and `resolve before` run
# (the push is stopped and what was pushed is resolved), fewer than 5,000 commits 90 minutes into the push, and the
# row cap on the prefix and the vault account together at every step: $9.5, or the number in $L/cap, read at each
# check (`row_cap`). l010.mjs exits on any status it does not expect.
set -uo pipefail
root=${M7P_ROOT:-$(cd "$(dirname "$0")/../../.." && pwd)}; cd "$root" || exit 1
export P=${P:-graft-m7p} SSH_DST=1
python3 tests/fanout/prodguard.py "$P" || exit 3  # production (graft-prod) shares the account: tests/fanout/prodguard.py
L=${L:-$HOME/.cache/${P#graft-}}; K=${K:-$HOME/.$P}; export L K
mkdir -p "$L" "$K"; chmod 700 "$K"
# shellcheck disable=SC1091
[ -f "$L/env.sh" ] && . "$L/env.sh"
export IMG=${IMG:-} SIMG=${SIMG:-}
G=${G:-$root/target/release/graftyard}
HOSTNAME_SSH=ssh-${P#graft-}.graftyard.dev; PORT=2222
OUT=$K/src/l010
ts() { awk '{ print strftime("%FT%TZ", systime(), 1), $0; fflush() }'; }
log() { tee -a "$L/$1.log" | ts >>"$L/all.log"; }
mark() { echo "$(date -u +%FT%TZ) MARK $*" | tee -a "$L/marks.log"; }
api() { local p=$1; shift; curl -s -H "Authorization: Bearer $CLOUDFLARE_API_TOKEN" "https://api.cloudflare.com/client/v4/accounts/$CLOUDFLARE_ACCOUNT_ID$p" "$@"; }
zone() { curl -s -H "Authorization: Bearer $CLOUDFLARE_API_TOKEN" "https://api.cloudflare.com/client/v4/zones/$CF_ZONE_ID$1"; }
sub() { api /workers/subdomain | python3 -c 'import json,sys; print(json.load(sys.stdin)["result"]["subdomain"])'; }
edge() { echo "https://$P-$1-edge.$(sub).workers.dev"; }
m7t() { bash tests/m7/wp7/m7t.sh "$@"; }
# The row's spend: the prefix on the install account plus the source's last read once it is torn down (the prefix
# read drops deleted scripts), plus the prefix on the vault account. Prints dollars.
# One read, retried up to 5 times when the GraphQL answer is not JSON (a transient API error, which once tripped the
# $9.5 gate falsely at 04:17). When every try failed, spend prints `unknown`: that drains (no new session or step
# starts, the ones in flight finish, exit 6); only a real read over a cap kills.
read_cost() { # $1: install|vault
  local o t
  for t in 1 2 3 4 5; do
    if [ "$1" = vault ]; then
      o=$(CLOUDFLARE_ACCOUNT_ID=$CLOUDFLARE_VAULT_ACCOUNT_ID CLOUDFLARE_API_TOKEN=$CLOUDFLARE_VAULT_API_TOKEN PREFIX=$P \
        timeout 100 python3 tests/fanout/acctcost.py "$(cat "$L/start.iso")" 2>&1 | head -1)
    else
      o=$(PREFIX=$P timeout 100 python3 tests/fanout/acctcost.py "$(cat "$L/start.iso")" 2>&1 | head -1)
    fi
    echo "$o" | jq -e .prefix_usd >/dev/null 2>&1 && { echo "$o"; return; }
    echo "$1 read $t failed: ${o:0:200}" | ts >>"$L/spend.log"; sleep 10
  done
  echo unknown
}
spend() {
  local i v s
  i=$(read_cost install); v=$(read_cost vault)
  [ "$i" = unknown ] || [ "$v" = unknown ] && { echo "row spend unknown: a cost read failed 5 times" | ts >>"$L/spend.log"; echo unknown; return; }
  s=$(cat "$L/src-last" 2>/dev/null || echo 0)
  echo "install $i" | ts >>"$L/spend.log"; echo "vault $v" | ts >>"$L/spend.log"
  python3 -c 'import json,sys; print(round(json.loads(sys.argv[1])["prefix_usd"] + json.loads(sys.argv[2])["prefix_usd"] + float(sys.argv[3]), 2))' "$i" "$v" "$s" \
    || echo unknown
}
# The longest a chain step may run: the push's 90-minute clock plus its drain, the restore's apply four passes, the
# rest an hour.
# STEP_LIMITS ("step=seconds ...") and STEP_DEFAULT override these for a driver that reuses the chain (f309.sh).
step_max() {
  local v; for v in ${STEP_LIMITS:-}; do [ "${v%%=*}" = "$1" ] && { echo "${v#*=}"; return; }; done
  case $1 in l010-push) echo 7200 ;; apply) echo 14400 ;; *) echo "${STEP_DEFAULT:-3600}" ;; esac
}
killtree() { local c; for c in $(pgrep -P "$1"); do killtree "$c"; done; kill -KILL "$1" 2>/dev/null; }
over() { [ "$1" != unknown ] && python3 -c 'import sys; sys.exit(0 if float(sys.argv[1]) > float(sys.argv[2]) else 1)' "$1" "$2"; }
# The row cap: the dollars in $L/cap when it holds a number, else $1. Read at every check, so an operator's raise
# (`echo 20 >$L/cap`) applies to a running chain at its next check; graft-m7r2's $20 raise could not, because the
# chain compared with a literal 9.5 parsed at its start. A file that is not a number reads as the default.
row_cap() { local c; c=$(tr -d '[:space:]$' 2>/dev/null <"$L/cap"); [[ $c =~ ^[0-9]+([.][0-9]+)?$ ]] && echo "$c" || echo "$1"; }
rowgate() {
  local s c; s=$(spend); c=$(row_cap 9.5); echo "row spend \$$s (cap \$$c)" | log spend
  [ "$s" = unknown ] && { mark "DRAIN: spend unreadable before $1, not started"; exit 6; }
  ! over "$s" "$c" || { mark "GATE: $P past \$$c at $1"; exit 3; }
}
pushed() { python3 -c 'import json,sys; print(json.load(open(sys.argv[1])).get("pushed", 0))' "$OUT/l010.json" 2>/dev/null || echo 0; }
ssh_cmd() { # $1: key; the client orb's dead source ports held back and the dialer as ProxyCommand (F177)
  # shellcheck disable=SC1091
  . tests/m6/hosted/ssh-ports.sh "$L/ssh-ports.txt" >/dev/null
  echo "ssh -i $1 -o IdentitiesOnly=yes -o StrictHostKeyChecking=accept-new -o UserKnownHostsFile=$L/known -o BatchMode=yes -o ConnectTimeout=30 $SSH_DIAL"
}
spectrum_apps() { zone /spectrum/apps | python3 -c 'import json,sys; print(json.dumps([[a["dns"]["name"], a["protocol"]] for a in json.load(sys.stdin)["result"]]))'; }

step=${1:-}
case "$step" in
build|src|vault|seed-a|cutoff|seed-b|s3|plan-wait|dst|apply|check)
  [ "$step" = build ] || rowgate "$step"
  m7t "$step"
  ;;
push)
  # Both images, then IMG and SIMG pinned by the digests the pushes printed.
  m7t push || exit 1
  for c in gitshard:IMG sshfront:SIMG; do
    d=$(awk -v r="/$P-${c%%:*}]" 'index($0, "The push refers to repository") { on = index($0, r) > 0 }
      on && match($0, /digest: sha256:[0-9a-f]+/) { d = substr($0, RSTART + 8, RLENGTH - 8) } END { print d }' "$L/build.log")
    [ -n "$d" ] || { echo "no digest for ${c%%:*}"; exit 1; }
    sed -i "/^export ${c#*:}=/d" "$L/env.sh" 2>/dev/null
    echo "export ${c#*:}=\"registry.cloudflare.com/\$CLOUDFLARE_ACCOUNT_ID/$P-${c%%:*}@$d\"" >>"$L/env.sh"
  done
  ;;
src-install)
  # One rerun when ranges did not start (install's "run install again"; graft-m7p's first pass lost 2 of 192 to a
  # client-side EAGAIN): the genesis is kept, so install retries every range. A $2.5 trip (3) ends the row.
  rowgate "$step"; m7t src-install; rc=$?
  if [ $rc = 1 ] && grep -q "did not start" "$L/src-install.log"; then mark "precreate: ranges did not start, rerun"; m7t src-install; rc=$?; fi
  exit $rc
  ;;
ssh-prep)
  # The store holding SSH_HOST_KEY_A and B, and the public host keys graft-m3f's edge serves (R60: read only, never
  # hostkeys.mjs, never a secret write).
  st=${CF_SECRETS_STORE_ID:-$(api /secrets_store/stores | jq -r '.result[0].id')}
  api /workers/scripts/graft-m3f-edge/settings | jq -r '.result.bindings[] | select(.name == "SSH_HOST_KEYS") | .text' >"$K/hostkeys.json"
  jq -e 'length > 0' "$K/hostkeys.json" >/dev/null || { echo "no SSH_HOST_KEYS on graft-m3f-edge"; exit 1; }
  grep -q '^export STORE=' "$L/env.sh" 2>/dev/null || echo "export STORE=$st" >>"$L/env.sh"
  echo "store and host keys ready" | log src
  ;;
l010-setup) rowgate "$step"; node tests/m7/wp7/l010.mjs setup "$(edge src)" "$K/src/bed.token" "$OUT" 2>&1 | log l010 ;;
l010-push)
  rowgate "$step"
  # PUSH_AFTER=<file>: the push waits until <file> holds a line PASS (a local bed proving this driver), at most 30
  # minutes, and fails on FAIL or the wait running out (the trap then tears the row down).
  if [ -n "${PUSH_AFTER:-}" ]; then
    for _ in $(seq 180); do grep -qx "PASS\|FAIL" "$PUSH_AFTER" 2>/dev/null && break; sleep 10; done
    grep -qx PASS "$PUSH_AFTER" || { mark "push held: $PUSH_AFTER did not PASS"; exit 1; }
    mark "push released: $PUSH_AFTER PASS"
  fi
  [ -f "$L/push-start" ] || date +%s >"$L/push-start"
  # L010_PAR sessions at once (8). A stop sends SIGTERM, which drains: no new session starts, and the ones in flight
  # push to their end, so every acknowledged commit is expected. At 60 minutes, under 5,000 commits with no admission
  # 429 after at least 5 minutes at 8, the driver is raised to 16 sessions (`$OUT/par`).
  L010_PAR=${L010_PAR:-8} node tests/m7/wp7/l010.mjs push "$(edge src)" "$OUT" 10000 > >(log l010) 2>&1 &
  pid=$!; next=$(( ($(pushed) / 1000 + 1) * 1000 )); ps=$(date +%s)
  while kill -0 $pid 2>/dev/null; do
    sleep 20; n=$(pushed); el=$(( $(date +%s) - $(cat "$L/push-start") ))
    if [ -f "$L/drain" ]; then mark "DRAIN: $(cat "$L/drain"), push draining at $n"; kill $pid; wait $pid; mark "drained at $(pushed)"; exit 6; fi
    if [ "$n" -ge "$next" ]; then
      s=$(spend); echo "push gate at $n commits: \$$s" | log spend; next=$(( (n / 1000 + 1) * 1000 ))
      [ "$s" = unknown ] && { mark "DRAIN: spend unreadable at $n commits, push draining"; kill $pid; wait $pid; mark "drained at $(pushed)"; exit 6; }
      over "$s" 5 && { mark "GATE: \$5 at $n commits, push draining"; kill $pid; wait $pid; mark "drained at $(pushed)"; exit 3; }
    fi
    if [ $el -ge 3600 ] && [ $(( $(date +%s) - ps )) -ge 300 ] && [ ! -f "$OUT/par" ] && [ "$n" -lt 5000 ] && [ "$(jq '.admission // 0' "$OUT/l010.json")" = 0 ]; then
      echo 16 >"$OUT/par"; mark "60 minutes: $n commits, no admission 429s, sessions at once raised to 16"
    fi
    if [ $el -ge 5400 ] && [ "$n" -lt 5000 ]; then
      mark "STOP: $n commits after 90 minutes, push draining"; kill $pid; wait $pid; mark "drained at $(pushed)"; exit 4
    fi
  done
  wait $pid; rc=$?; mark "push exit $rc at $(pushed) commits"; exit $rc
  ;;
late) rowgate "$step"; node tests/m7/wp7/l010.mjs late "$(edge src)" "$OUT" 2>&1 | log l010 ;;
resolve)
  label=${2:?before|late|after}; rowgate "resolve $label"
  side=src; [ "$label" = after ] && side=dst
  if [ "$label" = after ]; then export LATE_ABSENT=1; fi
  node tests/m7/wp7/l010.mjs resolve "$(edge $side)" "$OUT" "$label" > >(log l010) 2>&1 &
  pid=$!; t=$(date +%s)
  while kill -0 $pid 2>/dev/null; do
    sleep 20
    if [ $(( $(date +%s) - t )) -ge 300 ]; then
      t=$(date +%s); s=$(spend); lim=$(row_cap 9.5); [ "$label" = before ] && lim=5
      echo "resolve $label: \$$s (cap \$$lim)" | log spend
      [ "$s" = unknown ] && { mark "DRAIN: spend unreadable during resolve $label; it runs to its end, then the row stops"; touch "$L/stop-after"; }
      over "$s" "$lim" && { mark "GATE: \$$lim during resolve $label"; [ "$label" = before ] || { kill $pid; wait $pid; exit 3; }; }
    fi
  done
  wait $pid; rc=$?; mark "resolve $label exit $rc"; exit $rc
  ;;
src-down)
  # Never against an empty vault (graft-m7f, 2026-12-07: plan-wait took two "no state/vault" errors for a stable plan
  # and the source went down with 0 objects in the vault): the vault bucket must hold a `feed/` object and
  # $L/plan.json a chain past index 0, whatever plan-wait decided. `down` sets SRC_DOWN_FORCE=1: a row that is ending
  # tears its source down whatever the vault holds.
  if [ -z "${SRC_DOWN_FORCE:-}" ]; then
    n=$(R2_ACCOUNT=$CLOUDFLARE_VAULT_ACCOUNT_ID R2_TOKEN_VAR=CLOUDFLARE_VAULT_API_TOKEN python3 tests/m5/vaulthosted/r2.py "$P-vault" snap "$L/vault-pre-down.json" >/dev/null 2>&1 &&
      python3 -c 'import json,sys; print(sum(k.startswith("feed/") for k in json.load(open(sys.argv[1]))))' "$L/vault-pre-down.json" 2>/dev/null)
    ix=$(python3 -c 'import json,sys; print(max([c.get("index", 0) for c in json.load(open(sys.argv[1]))["chains"].values()] or [0]))' "$L/plan.json" 2>/dev/null)
    [ "${n:-0}" -gt 0 ] && [ "${ix:-0}" -gt 0 ] || { mark "src-down: refused, the vault holds ${n:-0} feed/ objects and the plan's highest index is ${ix:-none}"; exit 1; }
    mark "src-down: the vault holds $n feed/ objects, the plan reaches index $ix"
  fi
  PREFIX=$P timeout 100 python3 tests/fanout/acctcost.py "$(cat "$L/start.iso")" 2>&1 | head -1 | tee -a "$L/spend.log" |
    python3 -c 'import json,sys; print(json.load(sys.stdin)["prefix_usd"])' >"$L/src-last" || exit 1
  echo "source's last read: \$$(cat "$L/src-last")" | log spend
  m7t src-down
  ;;
spectrum)
  # F309 (a): a Worker-origin app on tcp/2222 for the destination's edge, five minutes to clone through it with
  # m7ra's kept key and to be refused with the key removed after the cutoff; then the app is deleted.
  rowgate "$step"; mark "spectrum try start"
  echo "apps before: $(spectrum_apps)" | log spectrum
  out=$("$G" ssh spectrum --account "$CLOUDFLARE_ACCOUNT_ID" --zone "$CF_ZONE_ID" --hostname "$HOSTNAME_SSH" \
    --edge "$P-dst-edge" --port $PORT 2>&1); rc=$?
  echo "create: rc $rc $out" | log spectrum
  if [ $rc = 0 ]; then
    repo=$(jq -r '.repos.own.full' "$K/src/seed/seed.json")
    keep=$(ssh_cmd "$K/src/seed/keep.key"); late=$(ssh_cmd "$K/src/seed/late.key")
    w=$(mktemp -d); t0=$(date +%s); ok=""
    while [ $(( $(date +%s) - t0 )) -lt 300 ]; do
      rm -rf "$w/c"
      if out=$(GIT_SSH_COMMAND="$keep" GIT_TERMINAL_PROMPT=0 timeout 120 git clone -q "ssh://git@$HOSTNAME_SSH:$PORT/$repo.git" "$w/c" 2>&1); then
        ok=1; break
      fi
      echo "clone (kept key) not yet: $(echo "$out" | tr '\n' ' ' | cut -c1-300)" | log spectrum; sleep 20
    done
    if [ -n "$ok" ]; then
      echo "clone (kept key): ok, head $(git -C "$w/c" rev-parse HEAD), fsck $(git -C "$w/c" fsck --strict >/dev/null 2>&1 && echo clean || echo FAILED)" | log spectrum
      echo "source's own heads: $(jq -c '.repos.own.heads' "$K/src/seed/seed.json")" | log spectrum
      rm -rf "$w/r"
      out=$(GIT_SSH_COMMAND="$late" GIT_TERMINAL_PROMPT=0 timeout 120 git clone -q "ssh://git@$HOSTNAME_SSH:$PORT/$repo.git" "$w/r" 2>&1)
      echo "clone (removed key): rc $? $(echo "$out" | tr '\n' ' ' | cut -c1-300)" | log spectrum
    else
      echo "clone (kept key): no success in 5 minutes" | log spectrum
    fi
    rm -rf "$w"
  fi
  "$G" ssh spectrum --account "$CLOUDFLARE_ACCOUNT_ID" --zone "$CF_ZONE_ID" --hostname "$HOSTNAME_SSH" \
    --edge "$P-dst-edge" --port $PORT --delete 2>&1 | log spectrum
  echo "apps after: $(spectrum_apps)" | log spectrum
  mark "spectrum try end"
  ;;
gate) rowgate "${2:-gate}" ;;   # the row gate alone, for a driver's own steps (f309b.sh)
spend) echo "row spend \$$(spend) (install prefix + source's last read + vault prefix)" | log spend; tail -2 "$L/spend.log" ;;
down)
  "$G" ssh spectrum --account "$CLOUDFLARE_ACCOUNT_ID" --zone "$CF_ZONE_ID" --hostname "$HOSTNAME_SSH" \
    --edge "$P-dst-edge" --port $PORT --delete 2>&1 | log teardown
  [ -f "$L/src-last" ] || SRC_DOWN_FORCE=1 bash "$0" src-down
  m7t down
  echo "spectrum apps left: $(spectrum_apps)" | log teardown
  api "/tokens?per_page=100" | python3 -c 'import json,sys; print("tokens left:", [t["name"] for t in json.load(sys.stdin)["result"] if t["name"].startswith(sys.argv[1])])' "$P" | log teardown
  CLOUDFLARE_ACCOUNT_ID=$CLOUDFLARE_VAULT_ACCOUNT_ID CLOUDFLARE_API_TOKEN=$CLOUDFLARE_VAULT_API_TOKEN api "/tokens?per_page=100" |
    python3 -c 'import json,sys; print("vault tokens left:", [t["name"] for t in json.load(sys.stdin)["result"] if t["name"].startswith(sys.argv[1])])' "$P" | log teardown
  tail -12 "$L/teardown.log"
  ;;
chain)
  # The steps named after it, in order (`resolve:<label>` for a resolve), each into $L/<step>.out; stops at the first
  # that fails. A tripped push gate (3) or wall-clock stop (4) still resolves what was pushed, then stops.
  # Each step runs from a copy of this script taken now, so an edit to it during the run changes no step; the row cap
  # ($L/cap) is the one setting read live. CHECK_EVERY (300 s) spaces the spend checks.
  # Every way out but success tears the row down (`down`), so a stopped chain never leaves the installs billing: on
  # graft-m7p a push that exited 1 at 04:34 left the source's 12 gitshards running ten idle hours ($10.92).
  # CHAIN_SCRIPT names another driver whose steps the chain runs (f309.sh, which passes the steps it does not own
  # back to this script); CHAIN_MAX ends the row that many seconds after the chain starts.
  shift; run=$L/m7p-run-$$.sh; cp "${CHAIN_SCRIPT:-$0}" "$run"; c0=$(date +%s)
  trap 'rc=$?; if [ $rc != 0 ]; then mark "chain: exit $rc, tearing down"; M7P_ROOT=$root bash "$run" down >"$L/down.out" 2>&1; echo "exit $?" >>"$L/down.out"; fi' EXIT
  cap=$(row_cap 9.5); mark "chain: row cap \$$cap"
  for s in "$@"; do
    mark "chain: $s"; M7P_ROOT=$root bash "$run" ${s/:/ } >"$L/${s/:/-}.out" 2>&1 &
    pid=$!; t=$(date +%s); t0=$t
    # The row's spend against the row cap every CHECK_EVERY seconds inside each step (down excepted).
    while kill -0 $pid 2>/dev/null; do
      sleep "${CHAIN_POLL:-15}"
      if [ "$s" != down ] && [ $(( $(date +%s) - t )) -ge "${CHECK_EVERY:-300}" ]; then
        c=$(row_cap 9.5); [ "$c" = "$cap" ] || { mark "chain: row cap now \$$c (was \$$cap)"; cap=$c; }
        t=$(date +%s); sp=$(spend); echo "chain $s: row \$$sp (cap \$$cap)" | log spend
        # Unreadable: the step drains (a push stops starting sessions) and the chain stops after it. Over: killed.
        [ "$sp" = unknown ] && [ ! -f "$L/stop-after" ] && { mark "DRAIN: spend unreadable during $s; draining"; echo "spend unreadable" >"$L/drain"; touch "$L/stop-after"; }
        over "$sp" "$cap" && { mark "GATE: \$$cap during $s, killed"; killtree $pid; wait $pid; echo "exit 3" >>"$L/${s/:/-}.out"; exit 3; }
      fi
      # A step past its time (`step_max`), or the row 6 hours after the push started, ends like a failed step.
      if [ "$s" != down ] && [ $(( $(date +%s) - t0 )) -ge "$(step_max "$s")" ]; then
        mark "chain: $s ran past $(step_max "$s") s, killed"; killtree $pid; wait $pid; echo "exit 7" >>"$L/${s/:/-}.out"; exit 7
      fi
      if [ "$s" != down ] && [ -n "${CHAIN_MAX:-}" ] && [ $(( $(date +%s) - c0 )) -ge "$CHAIN_MAX" ]; then
        mark "chain: $CHAIN_MAX s since the chain started, killed during $s"; killtree $pid; wait $pid; echo "exit 8" >>"$L/${s/:/-}.out"; exit 8
      fi
      if [ "$s" != down ] && [ -f "$L/push-start" ] && [ $(( $(date +%s) - $(cat "$L/push-start") )) -ge "${ROW_MAX:-21600}" ]; then
        mark "chain: 6 hours since the push started, killed during $s"; killtree $pid; wait $pid; echo "exit 8" >>"$L/${s/:/-}.out"; exit 8
      fi
    done
    wait $pid; rc=$?; echo "exit $rc" >>"$L/${s/:/-}.out"
    [ -f "$L/stop-after" ] && [ "$s" != down ] && { rm -f "$L/drain" "$L/stop-after"; mark "chain: stopped after $s (spend unreadable), exit $rc"; exit 6; }
    [ $rc = 0 ] && continue
    mark "chain: $s exit $rc"
    if [ "$s" = l010-push ] && { [ $rc = 3 ] || [ $rc = 4 ] || [ $rc = 6 ]; }; then
      M7P_ROOT=$root bash "$run" resolve before >"$L/resolve-before.out" 2>&1; echo "exit $?" >>"$L/resolve-before.out"
    fi
    exit $rc
  done
  mark "chain: done"; exit 0
  ;;
*) echo "usage: m7p.sh build|push|ssh-prep|src|src-install|vault|seed-a|l010-setup|l010-push|resolve <label>|cutoff|seed-b|late|s3|plan-wait|src-down|dst|apply|check|spectrum|spend|down"; exit 1 ;;
esac
