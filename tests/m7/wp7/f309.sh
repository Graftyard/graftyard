#!/usr/bin/env bash
# F309: BM-7's SSH line through a planned graft-m3f window (`tests/m7/results/f309-window-plan.md`; `FRAME.md`,
# "Operator decision, 2026-12-06, F309 through a graft-m3f window"). A small restore pair on m7t.sh's steps, with no
# precreate and `restore apply --no-tokens`, then a window in which `ssh.graftyard.dev`'s one Spectrum app is
# repointed in place (PUT, through `graftyard ssh spectrum`) at the destination's edge: the kept key clones, the key
# removed after the cutoff is refused, and the app goes back to `graft-m3f-edge`. One step per call:
#   P=graft-m7f bash tests/m7/wp7/f309.sh <step>
# Steps: build, push (IMG and SIMG pinned), ssh-prep, src, src-genesis, vault, seed-a, cutoff, seed-b, s3,
# plan-wait, src-down, dst, apply, check, ready, canary, hold, window-pre, window, window-post, spend, down; `chain <steps...>` runs
# them under m7p.sh's chain (`$L/cap`, default $3; the step limits below; 3 hours; `down` on any failure). The window
# step's chain limit (660 s) is past WIN_MAX, so the window's own cap acts first.
# `revert` is the window's revert alone, and `watchdog <deadline epoch>` the separate service's loop.
# Revert layers: `window`'s EXIT trap (WIN_MAX, 600 s); the `f309-watchdog` orb service, which reverts at WATCH_MAX
# (720 s) after the PUT unless $L/reverted exists; an Amp schedule the operator of the row sets at +17 minutes; and
# `down`, which reverts first. Every revert is the same PUT back to the origin recorded in $L/spectrum-before.json,
# retried until a GET shows it. Nothing here DELETEs or POSTs a Spectrum app.
# Test seams for tests/m7/wp7/f309drill.sh: GRAFTYARD_CF_API (the stub Cloudflare API, read by the CLI and by `cfget`),
# GIT_CLONE (a stub clone), PROBE_KEYSCAN and PROBE_HTTP (stub host-key and info/refs reads), CANARY_DIR (where an
# option (1) member PAT and canary key live), WATCHDOG_START and WATCHDOG_STOP (the watchdog service).
set -uo pipefail
# An orb service starts without the accounts' tokens, so the watchdog service (and a chain run as one) reads them from
# the orb's env file; without them its revert could not authenticate.
[ -n "${CLOUDFLARE_API_TOKEN:-}" ] || [ ! -f "${ENV_FILE:-$HOME/.env}" ] ||
  eval "$(set -a; . "${ENV_FILE:-$HOME/.env}"; export -p | grep -E '^declare -x (CLOUDFLARE|CF)_[A-Z_]*=')"
root=${M7P_ROOT:-$(cd "$(dirname "$0")/../../.." && pwd)}; cd "$root" || exit 1
export P=${P:-graft-m7f} SSH_DST=1 NO_TOKENS=1 BIG_PUSHES=0
L=${L:-$HOME/.cache/${P#graft-}}; K=${K:-$HOME/.$P}; export L K
mkdir -p "$L" "$K"; chmod 700 "$K"
# shellcheck disable=SC1091
[ -f "$L/env.sh" ] && . "$L/env.sh"
G=${G:-$root/target/release/graftyard}; export G
CF=${GRAFTYARD_CF_API:-https://api.cloudflare.com/client/v4}
HOST=${SSH_HOST:-ssh.graftyard.dev}; PROD=${PROD_EDGE:-graft-m3f-edge}; DST=$P-dst-edge
# Production (graft-prod) shares the account, and from WP9 step 4 serves ssh.graftyard.dev, so the window refuses that
# host unless GRAFTYARD_CF_API names a stub (tests/m7/wp7/f309drill.sh), where no real app moves.
python3 tests/fanout/prodguard.py "$P" || exit 3
[ -n "${GRAFTYARD_CF_API:-}" ] || python3 tests/fanout/prodguard.py "$HOST" || exit 3
CANARY_DIR=${CANARY_DIR:-$HOME/.graft-m3f/f309}; CANARY_REPO=${CANARY_REPO:-m3-member/bf46-ssh}
WIN_MAX=${WIN_MAX:-600}; WATCH_MAX=${WATCH_MAX:-720}; W1_MAX=${W1_MAX:-180}; POST_MAX=${POST_MAX:-300}
ts() { awk '{ print strftime("%FT%TZ", systime(), 1), $0; fflush() }'; }
log() { tee -a "$L/$1.log" | ts >>"$L/all.log"; }
mark() { echo "$(date -u +%FT%TZ) MARK $*" | tee -a "$L/marks.log"; }
# shellcheck source=tests/m7/wp7/cfclock.sh
. "$root/tests/m7/wp7/cfclock.sh"
# cfget <path>: one Cloudflare API read, retried: a read that times out or answers anything but success:true with a
# result is tried again, APP_TRIES (3) reads APP_SLEEP (10 s) apart, each logged raw to window.log with curl's code
# and time. Prints the body, or nothing and returns 2 after the last read. graft-m7f's ninth start (2026-12-08) read
# the zone's apps as nothing at window-pre, after exactly curl's 30 s, and judged an unchanged app "not one app".
cfget() {
  local i r meta body n=${APP_TRIES:-3}
  for i in $(seq "$n"); do
    r=$(curl -s -m "${APP_MAX:-30}" -w '\n%{http_code} %{time_total}' -H "Authorization: Bearer $CLOUDFLARE_API_TOKEN" "$CF$1")
    meta=${r##*$'\n'}; body=${r%$'\n'*}
    echo "read $i/$n $1 at $(date -u +%TZ): http ${meta% *} in ${meta#* } s, $(printf %s "$body" | tr '\n' ' ' | head -c 300)" | log window
    echo "$body" | jq -e '.success == true and .result != null' >/dev/null 2>&1 && { echo "$body"; return 0; }
    [ "$i" -lt "$n" ] && sleep "${APP_SLEEP:-10}"
  done
  return 2
}
# app: $HOST's apps on the zone as a JSON array; nothing and 2 when the zone's apps are unreadable after cfget's reads.
app() { local b; b=$(cfget "/zones/$CF_ZONE_ID/spectrum/apps") || return 2; echo "$b" | jq -c --arg h "$HOST" '[.result[] | select(.dns.name == $h)]'; }
# The one app's config as the PUT writes it: what before and after must match.
# Keys sorted, since the API need not answer them in the order the record holds (the drill's stub reorders `dns`).
conf() { jq -cS '{id, protocol, dns, traffic_type, origin_worker_id}'; }
# A script's workers.dev URL (EDGE_URL_BASE for the drill).
edge_url() { echo "${EDGE_URL_BASE:-https://$1.${CF_WORKERS_SUBDOMAIN:?}.workers.dev}"; }
# The CLI's own GET and PUT have no read timeout, so a hung call is ended at SPECTRUM_MAX (120 s): in a revert that is
# one failed try, and the loop tries again.
spectrum() { timeout "${SPECTRUM_MAX:-120}" "$G" ssh spectrum --account "$CLOUDFLARE_ACCOUNT_ID" --zone "$CF_ZONE_ID" --hostname "$HOST" --edge "$1"; }
m7p() { bash tests/m7/wp7/m7p.sh "$@"; }
m7t() { bash tests/m7/wp7/m7t.sh "$@"; }
sshc() { # $1 key, $2 known_hosts: stock OpenSSH, the slot-A host key pinned
  echo "ssh -i $1 -o IdentitiesOnly=yes -o StrictHostKeyChecking=yes -o UserKnownHostsFile=$2 -o BatchMode=yes -o ConnectTimeout=30 ${SSH_DIAL:-}"
}
clone() { # $1 key, $2 repo, $3 dir: rc and git's output
  if [ -n "${GIT_CLONE:-}" ]; then "$GIT_CLONE" "$1" "$2" "$3"; return; fi
  GIT_SSH_COMMAND="$(sshc "$1" "$L/known")" GIT_TERMINAL_PROMPT=0 timeout 120 git clone -q "git@$HOST:$2.git" "$3" 2>&1
}
# The production probe (the lead's ruling (3), 2026-12-06): no graft-m3f credential is reachable, so the default canary
# needs none. Each must hold before the window and after the revert:
#   - the host key served is the one pinned at window-pre (slot A);
#   - a session with a fresh random key gets "Permission denied (publickey)" from graft-m3f's sshd, which reaches it
#     only after the edge's key lookup answered 404 (containers/ssh/server/main.go, `authenticate`);
#   - the Spectrum app GET matches the recorded object, origin graft-m3f-edge (after: once reverted);
#   - an anonymous HTTPS read of CANARY_REPO's info/refs through graft-m3f's edge answers 200 with a HEAD line.
# With $CANARY_DIR/member.pat (option (1)), the full clone with the canary key also runs. Prints one line per check
# and exits 0 only if all hold. GIT_CLONE, PROBE_KEYSCAN and PROBE_HTTP are the drill's seams.
probe() { # $1: before|after
  local w ok=0 out rc fp
  w=$(mktemp -d)
  if [ -n "${PROBE_KEYSCAN:-}" ]; then fp=$("$PROBE_KEYSCAN"); else
    ssh-keyscan -T 15 -t ed25519 "$HOST" 2>/dev/null >"$w/k"; fp=$(ssh-keygen -lf "$w/k" 2>/dev/null | awk '{print $2}'); fi
  if [ "$1" = before ]; then echo "$fp" >"$L/hostkey.pin"; [ -n "${GIT_CLONE:-}" ] || cp "$w/k" "$L/known"; fi
  [ -n "$fp" ] && [ "$fp" = "$(cat "$L/hostkey.pin")" ] && [ "$fp" = "${HOST_FP:-SHA256:TMEOnXhyIwFeNgR39+c4dKwYPTRbXGjPtP2AM3twOoU}" ] \
    && echo "probe $1: host key $fp (pinned)" || { echo "probe $1: host key ${fp:-none}, pinned $(cat "$L/hostkey.pin")"; ok=1; }
  ssh-keygen -q -t ed25519 -N "" -C "f309-random" -f "$w/r"
  out=$(clone "$w/r" "$CANARY_REPO" "$w/c"); rc=$?
  [ $rc != 0 ] && echo "$out" | grep -q "Permission denied (publickey)" \
    && echo "probe $1: random key refused by sshd" || { echo "probe $1: random key: rc $rc $(echo "$out" | tr '\n' ' ' | cut -c1-160)"; ok=1; }
  if a=$(app); then out=$(echo "$a" | jq -c '.[0]' | conf); else out="unreadable after ${APP_TRIES:-3} reads"; fi
  [ "$out" = "$(jq -c '.[0]' "$L/spectrum-before.json" | conf)" ] \
    && echo "probe $1: spectrum app as recorded ($PROD)" || { echo "probe $1: spectrum app $out"; ok=1; }
  if [ -n "${PROBE_HTTP:-}" ]; then out=$("$PROBE_HTTP"); else
    out=$(curl -s -m 60 -w '\n%{http_code}' "$(edge_url "$PROD")/$CANARY_REPO.git/info/refs?service=git-upload-pack" | tr -d '\0' | head -c 65536); fi
  [ "$(echo "$out" | tail -1)" = 200 ] && echo "$out" | grep -q " HEAD" \
    && echo "probe $1: anonymous info/refs 200, HEAD $(echo "$out" | grep -o '[0-9a-f]\{40\} HEAD' | cut -c1-12)" \
    || { echo "probe $1: info/refs $(echo "$out" | tail -1)"; ok=1; }
  if [ -f "$CANARY_DIR/member.pat" ] && [ -s "$CANARY_DIR/canary.id" ]; then
    rm -rf "$w/c"; out=$(clone "$CANARY_DIR/canary.key" "$CANARY_REPO" "$w/c") \
      && echo "probe $1: canary clone (member key) ok" || { echo "probe $1: canary clone $(echo "$out" | tr '\n' ' ' | cut -c1-160)"; ok=1; }
  fi
  rm -rf "$w"; return $ok
}
# The revert: a PUT of the recorded origin, until a GET shows the recorded config. Idempotent: an app already there
# is `Kept`, which sends nothing.
revert() {
  local want got i
  want=$(jq -c '.[0]' "$L/spectrum-before.json" | conf) || { echo "revert: no spectrum-before.json"; return 1; }
  for i in $(seq "${REVERT_TRIES:-40}"); do
    echo "revert try $i: $(spectrum "$PROD" 2>&1 | tail -1)" | log window
    # An unreadable GET (cfget's reads all failed) is a try that did not confirm, not a revert that failed.
    if a=$(app); then got=$(echo "$a" | jq -c '.[0]' | conf); else got="unreadable"; fi
    if [ "$got" = "$want" ]; then mark "reverted: $HOST origin is $PROD again"; touch "$L/reverted"; return 0; fi
    sleep "${REVERT_SLEEP:-15}"
  done
  mark "REVERT FAILED after ${REVERT_TRIES:-40} tries: $got"; return 1
}

step=${1:-}
case "$step" in
build|push|ssh-prep|spend)
  # m7p.sh's: build (CLI, site, vault), both images pinned by digest, the store and graft-m3f's public host keys.
  m7p "$step"
  ;;
src|vault|seed-a|cutoff|seed-b|s3|plan-wait|dst|apply|check)
  # m7t.sh's steps under m7p.sh's rowgate (the row cap). `seed-a` with BIG_PUSHES=0; `apply` with --no-tokens.
  m7p "$step"
  ;;
src-genesis)
  # The source's genesis posted with `release post`, as tests/m7/wp7/l010bed.sh installs its source: no precreate
  # (F306's $1.7). Tokens and Names shards are created on first use.
  d=$K/src
  [ -f "$d/genesis.signed" ] || (cd "$d" && "$G" --config install.toml genesis --out genesis.unsigned --release-key "$K/release.pub" --offline-keys \
    && "$G" --config install.toml sign genesis.unsigned --out genesis.signed --key customer.key) 2>&1 | log src || exit 1
  out=$(cd "$d" && "$G" --config install.toml release post genesis.signed --edge "$(edge_url "$P-src-edge")" 2>&1)
  echo "$out" | log src
  echo "$out" | grep -q '"status":201\|"status":409' || exit 1
  ;;
src-down) m7p src-down ;;
ready)
  # The line means something only if the destination holds the removal: the `late` key's Tokens row reads
  # sshRemoved, and the `keep` key's names m7ra (read through the destination's /_bed/identity).
  s=$K/src/seed; e=$(edge_url "$DST")
  for k in keep late; do
    # The fingerprint is the SHA-256 of the key's wire blob (containers/ssh/server/main.go, `authenticate`).
    fp=$(awk '{print $2}' "$s/$k.key.pub" | base64 -d | sha256sum | cut -c1-64)
    sh=$(python3 -c 'import hashlib,sys; h=hashlib.sha256(b"graftyard/fingerprint/"+bytes.fromhex(sys.argv[1])).digest(); print(int.from_bytes(h[:4],"big") % 3072)' "$fp")
    r=$(curl -s -m 120 -X POST -H "x-bed-token: $(cat "$K/dst/bed.token")" "$e/_bed/identity" \
      --data "{\"chain\":\"tokens:$sh\",\"read\":{\"sshKey\":\"$fp\"}}" | jq -c '.value')
    echo "$k: tokens:$sh $r" | log window
    case $k in
      keep) echo "$r" | jq -e '.sshKey.account == 7310001' >/dev/null || { mark "ready: keep's row does not name m7ra"; exit 1; } ;;
      late) echo "$r" | jq -e '.sshKey == null and .sshRemoved == true' >/dev/null || { mark "ready: late's row is not removed"; exit 1; } ;;
    esac
  done
  m=$(curl -s -m 30 "$e/api/graftyard/v1/meta/ssh" | jq -c '[.slots[][].fingerprint] | sort')
  p=$(curl -s -m 30 "$(edge_url "$PROD")/api/graftyard/v1/meta/ssh" | jq -c '[.slots[][].fingerprint] | sort')
  [ "$m" = "$p" ] && [ "$m" != "[]" ] || { mark "ready: the destination's host keys are not graft-m3f's"; exit 1; }
  mark "ready: keep names m7ra, late removed, host keys match graft-m3f's"
  ;;
hold)
  # The window does not open before the slot the lead holds graft-m3f's other SSH rows for: wait until WINDOW_AT
  # (an ISO time, such as 2026-12-07T16:00:00Z); unset, no wait. The chain's spend checks run during the wait.
  # HOLD_FOR=<s> in place of WINDOW_AT (the operator's ruling, 2026-12-08: the eighth window as soon as the pair is
  # ready): WINDOW_AT is the time the pair reaches hold, on Cloudflare's clock, plus HOLD_FOR. HOLD_GO=<file>: then
  # wait until <file> exists too, written by the operator of the row once the zone's other row (WP3's terraform)
  # answers that nothing is in progress. The step's own limit ends a hold that never gets it.
  [ -n "${WINDOW_AT:-}" ] || [ -n "${HOLD_FOR:-}" ] || exit 0
  # On Cloudflare's clock, as the operator's slot is wall time and this orb's clock can run ahead (cfclock.sh); an
  # unreadable Date header waits and reads again, so the window never opens early on the orb's clock.
  if [ -z "${WINDOW_AT:-}" ]; then
    until t=$(cf_now); do sleep 5; done
    WINDOW_AT=$(date -u -d "@$(( t + HOLD_FOR ))" +%FT%TZ); mark "hold: reached at Cloudflare $(date -u -d "@$t" +%TZ); WINDOW_AT is $HOLD_FOR s on"
  fi
  at=$(date -u -d "$WINDOW_AT" +%s) || exit 1; mark "hold: until $WINDOW_AT (Cloudflare's clock)${HOLD_GO:+, and $HOLD_GO}"
  while :; do t=$(cf_now) && [ "$t" -ge "$at" ] && break; sleep 10; done
  [ -z "${HOLD_GO:-}" ] || { [ -f "$HOLD_GO" ] || mark "hold: waiting for $HOLD_GO"; until [ -f "$HOLD_GO" ]; do sleep 5; done; }
  mark "hold: released at Cloudflare $(date -u -d "@$(cf_now || echo "$t")" +%TZ), orb $(date -u +%TZ)"
  ;;
window-pre)
  # Production untouched. The app recorded and checked, the host key pinned, the canary through graft-m3f.
  # The window opens only while the row reads under WINDOW_UNDER ($2).
  m7p spend >/dev/null 2>&1; sp=$(grep -o 'row spend \$[0-9.]*' "$L/spend.log" | tail -1 | tr -dc '0-9.')
  python3 -c 'import sys; sys.exit(0 if sys.argv[1] and float(sys.argv[1]) < float(sys.argv[2]) else 1)' "$sp" "${WINDOW_UNDER:-2}" \
    || { mark "window-pre: row spend \$${sp:-unknown} is not under \$${WINDOW_UNDER:-2}; no window"; exit 1; }
  # Unreadable after cfget's reads is its own exit (9), apart from an app that reads and is wrong (1).
  rm -f "$L/spectrum-before.json"
  a=$(app) || { mark "window-pre: $HOST's Spectrum apps unreadable after ${APP_TRIES:-3} reads (window.log); no window"; exit 9; }
  echo "before: $a (row \$$sp)" | log window
  tag=$(cfget "/accounts/$CLOUDFLARE_ACCOUNT_ID/workers/scripts") \
    || { mark "window-pre: $PROD's script tag unreadable after ${APP_TRIES:-3} reads (window.log); no window"; exit 9; }
  tag=$(echo "$tag" | jq -r --arg s "$PROD" '.result[] | select(.id == $s) | .tag')
  echo "$a" | jq -e --arg t "$tag" 'length == 1 and .[0].protocol == "tcp/22" and .[0].traffic_type == "worker"
    and .[0].origin_worker_id == $t and $t != ""' >/dev/null || { mark "window-pre: $HOST is not one tcp/22 app on $PROD"; exit 1; }
  echo "$a" >"$L/spectrum-before.json"
  out=$(probe before); rc=$?; echo "$out" | log window
  [ $rc = 0 ] || { mark "window-pre: the graft-m3f probe failed; no window ($(echo "$out" | grep -v ': .*(pinned)\|refused by sshd\|as recorded\|200, HEAD\|clone (member key) ok' | tr '\n' ' ' | cut -c1-200))"; exit 1; }
  rm -f "$L/reverted" "$L/w0-sent" "$L/post-ran"; mark "window-pre: $HOST on $PROD recorded, probe passed ($(echo "$out" | wc -l) checks)"
  ;;
window)
  # w0 to w4, capped at WIN_MAX; any exit reverts. The watchdog starts before the PUT.
  # Only a recorded app that is still there, under the recorded id: the PUT never becomes a create.
  id=$(jq -r 'if length == 1 then .[0].id else empty end' "$L/spectrum-before.json" 2>/dev/null)
  [ -n "$id" ] || { mark "window: no recorded app $HOST; no PUT"; exit 1; }
  a=$(app) || { mark "window: $HOST's Spectrum apps unreadable after ${APP_TRIES:-3} reads; no PUT"; exit 9; }
  [ "$(echo "$a" | jq -r '.[0].id // empty')" = "$id" ] || { mark "window: no recorded app $HOST; no PUT"; exit 1; }
  # The head w1 and w3 expect: the destination's main, which check.mjs moves past set A's with its push after the
  # restore (graft-m7f's sixth start, 2026-12-07, cloned check's f21ccc0b at w1 and stopped, expecting set A's
  # 41fe16c4). From check.log; else read from the destination over HTTPS with the keep PAT, before the PUT. Neither:
  # no window.
  s=$K/src/seed; repo=$(jq -r '.repos.own.full' "$s/seed.json")
  head=$(sed -n "s|.*PASS $repo takes a push after the restore: main \([0-9a-f]\{40\}\) .*|\1|p" "$L/check.log" 2>/dev/null | tail -1)
  from=check.log
  if [ -z "$head" ]; then
    from=HTTPS
    head=$(curl -s -m 60 -K - "$(edge_url "$DST")/$repo.git/info/refs?service=git-upload-pack" \
      <<<"user = \"x:$(cat "$s/${repo%%/*}-keep.pat" 2>/dev/null)\"" | tr -d '\0' | grep -ao '[0-9a-f]\{40\} refs/heads/main' | head -1 | cut -c1-40)
  fi
  [ -n "$head" ] || { mark "window: no destination main for $repo in check.log or over HTTPS; no PUT"; exit 1; }
  trap 'rc=$?; [ -n "${cap:-}" ] && { pkill -P "$cap" 2>/dev/null; kill "$cap" 2>/dev/null; }; [ -f "$L/reverted" ] || revert; exit $rc' EXIT
  # The cap reverts itself, then ends the window, so a step blocked in a clone cannot hold it.
  me=$$; ( sleep "$WIN_MAX"; [ -f "$L/reverted" ] && exit 0; mark "window: WIN_MAX $WIN_MAX s, reverting"
    bash "$0" revert; kill -TERM "$me" 2>/dev/null ) & cap=$!
  ${WATCHDOG_START:-amp orb service start f309-watchdog --cwd "$root" --command} \
    "env P=$P L=$L K=$K bash tests/m7/wp7/f309.sh watchdog $(( $(date +%s) + WATCH_MAX ))" 2>&1 | log window
  mark "w0: PUT $HOST -> $DST"; touch "$L/w0-sent"
  o=$(spectrum "$DST" 2>&1); echo "w0: $o" | log window
  echo "$o" | grep -qx "Rewritten(\"$id\")" || { mark "w0: not a rewrite of $id ($o)"; exit 2; }
  w=$(mktemp -d); t0=$(date +%s); ok=""
  while [ $(( $(date +%s) - t0 )) -lt "$W1_MAX" ]; do
    rm -rf "$w/k"; out=$(clone "$s/keep.key" "$repo" "$w/k") && { ok=1; break; }
    echo "w1 not yet: $(echo "$out" | tr '\n' ' ' | cut -c1-200)" | log window; sleep 10
  done
  [ -n "$ok" ] || { mark "w1: no destination answer in $W1_MAX s"; exit 3; }
  got=$(git -C "$w/k" rev-parse HEAD 2>/dev/null || cat "$w/k/HEAD" 2>/dev/null)
  mark "w1: keep clone ok in $(( $(date +%s) - t0 )) s, head $got (the destination's main $head, from $from)"
  [ "$got" = "$head" ] || { mark "w1: head is not the destination's main"; exit 4; }
  # fsck's own output goes to window.log, and there is no -q: git 2.56 refuses `fsck -q` (exit 129), which stopped
  # graft-m7f's eighth window at w1 on a clone that was right (2026-12-08). A drill's stub clone that is no repository
  # skips it; chaindrill's is a real clone, so it runs there as here.
  if [ -z "${GIT_CLONE:-}" ] || [ -d "$w/k/.git" ]; then
    git -C "$w/k" fsck --strict 2>&1 | log window; [ "${PIPESTATUS[0]}" = 0 ] || { mark "w1: fsck failed (window.log)"; exit 4; }
    mark "w1: fsck --strict clean"
  fi
  for i in 1 2; do
    rm -rf "$w/l"; out=$(clone "$s/late.key" "$repo" "$w/l"); rc=$?
    echo "w2.$i late: rc $rc $(echo "$out" | tr '\n' ' ' | cut -c1-200)" | log window
    [ $rc != 0 ] && echo "$out" | grep -q "Permission denied (publickey)" || { mark "w2: late key not refused"; exit 5; }
  done
  mark "w2: late key refused twice"
  rm -rf "$w/k2"; clone "$s/keep.key" "$repo" "$w/k2" >/dev/null || { mark "w3: keep clone failed after w2"; exit 6; }
  got=$(git -C "$w/k2" rev-parse HEAD 2>/dev/null || cat "$w/k2/HEAD" 2>/dev/null)
  [ "$got" = "$head" ] || { mark "w3: keep clone head $got is not the destination's main $head"; exit 6; }
  mark "w3: keep clone ok, head $got"; rm -rf "$w"
  revert || exit 7
  mark "w4: window closed"
  ;;
window-post)
  # Production back: the same probe as window-pre, retried for POST_MAX, then the destination's key refused.
  # `down` runs it too when the window sent its PUT and failed before this step ran.
  touch "$L/post-ran"
  t0=$(date +%s); ok=""
  while [ $(( $(date +%s) - t0 )) -lt "$POST_MAX" ]; do
    out=$(probe after) && ok=1; echo "$out" | log window
    [ -n "$ok" ] && break; sleep 10
  done
  [ -n "$ok" ] || { mark "window-post: PROBE FAILED for $POST_MAX s after the revert"; exit 1; }
  mark "window-post: probe ok $(( $(date +%s) - t0 )) s after the revert; production SSH is on $PROD"
  w=$(mktemp -d); repo=$(jq -r '.repos.own.full' "$K/src/seed/seed.json")
  out=$(clone "$K/src/seed/keep.key" "$repo" "$w/k"); rc=$?; rm -rf "$w"
  echo "control: rc $rc $(echo "$out" | tr '\n' ' ' | cut -c1-200)" | log window
  [ $rc != 0 ] || { mark "window-post: the destination's key still clones through $HOST"; exit 1; }
  ${WATCHDOG_STOP:-amp orb service stop f309-watchdog} 2>&1 | log window
  bash "$0" canary-del
  mark "window-post: control refused, watchdog stopped"
  ;;
canary)
  # Option (1), only when the member's PAT reached this orb: a new ed25519 key on graft-m3f's m3-member, through HTTPS with the member's PAT ($CANARY_DIR/member.pat, 0600,
  # never in git): it authenticates only where graft-m3f's Tokens rows answer, so its clone proves the origin.
  [ -f "$CANARY_DIR/member.pat" ] || { echo "no member PAT: the probe runs without the clone (option (3))"; exit 0; }
  mkdir -p "$CANARY_DIR"; chmod 700 "$CANARY_DIR"
  [ -f "$CANARY_DIR/canary.key" ] || ssh-keygen -q -t ed25519 -N "" -C "f309-canary-$P" -f "$CANARY_DIR/canary.key"
  [ -s "$CANARY_DIR/canary.id" ] && { echo "canary key already added: $(cat "$CANARY_DIR/canary.id")"; exit 0; }
  printf 'Authorization: token %s\nUser-Agent: graftyard-f309\ncontent-type: application/json\n' "$(cat "$CANARY_DIR/member.pat")" >"$CANARY_DIR/h"
  code=$(curl -s -m 60 -o "$CANARY_DIR/body" -w '%{http_code}' -H @"$CANARY_DIR/h" -X POST "$(edge_url "$PROD")/api/v3/user/keys" \
    --data-binary "{\"title\":\"f309 canary $P\",\"key\":\"$(cat "$CANARY_DIR/canary.key.pub")\"}")
  jq -r '.id // empty' "$CANARY_DIR/body" >"$CANARY_DIR/canary.id"; rm -f "$CANARY_DIR/h"
  echo "canary key add: $code id $(cat "$CANARY_DIR/canary.id")" | log window
  [ "$code" = 201 ] || exit 1
  ;;
canary-del)
  [ -s "$CANARY_DIR/canary.id" ] && [ -f "$CANARY_DIR/member.pat" ] || exit 0
  printf 'Authorization: token %s\nUser-Agent: graftyard-f309\n' "$(cat "$CANARY_DIR/member.pat")" >"$CANARY_DIR/h"
  code=$(curl -s -m 60 -o /dev/null -w '%{http_code}' -H @"$CANARY_DIR/h" -X DELETE "$(edge_url "$PROD")/api/v3/user/keys/$(cat "$CANARY_DIR/canary.id")")
  rm -f "$CANARY_DIR/h"; echo "canary key delete: $code" | log window
  [ "$code" = 204 ] && rm -f "$CANARY_DIR/canary.id"
  ;;
revert) revert ;;
watchdog)
  # The f309-watchdog service: at the deadline, unless the window reverted, revert until a GET matches.
  dl=${2:?deadline}; mark "watchdog: armed for $(date -u -d "@$dl" +%TZ)"
  while [ "$(date +%s)" -lt "$dl" ]; do [ -f "$L/reverted" ] && { mark "watchdog: window reverted, disarmed"; exec sleep infinity; }; sleep 5; done
  [ -f "$L/reverted" ] || { mark "watchdog: deadline passed, reverting"; revert; }
  exec sleep infinity
  ;;
down)
  # The Spectrum app first, if the window opened and did not revert; then the pair. Not m7p.sh's down, which deletes
  # its row's own tcp/2222 app by hostname: nothing here deletes an app.
  [ -f "$L/spectrum-before.json" ] && [ ! -f "$L/reverted" ] && revert
  # A window that failed after w0 ends the chain before window-post: its probes still run, before the teardown
  # (graft-m7f's sixth start, 2026-12-07, stopped at w1 and its window-post ran by hand).
  [ -f "$L/w0-sent" ] && [ ! -f "$L/post-ran" ] && { mark "down: the window failed after w0; window-post first"; bash "$0" window-post; }
  bash "$0" canary-del
  [ -f "$L/src-last" ] || SRC_DOWN_FORCE=1 m7p src-down
  m7t down
  echo "spectrum: $(app || echo "unreadable after ${APP_TRIES:-3} reads")" | log teardown
  for a in "$CLOUDFLARE_ACCOUNT_ID:CLOUDFLARE_API_TOKEN" "$CLOUDFLARE_VAULT_ACCOUNT_ID:CLOUDFLARE_VAULT_API_TOKEN"; do
    t=${a#*:}; curl -s -H "Authorization: Bearer ${!t}" "$CF/accounts/${a%%:*}/tokens?per_page=100" |
      jq -c --arg p "$P" '{tokens_left: [.result[]?.name | select(startswith($p))]}' | log teardown
  done
  tail -14 "$L/teardown.log"
  ;;
chain)
  # CHAIN_SCRIPT: another driver whose steps the chain runs with this one's hold sizing and limits (f309b.sh).
  shift
  export CHAIN_SCRIPT=${CHAIN_SCRIPT:-$root/tests/m7/wp7/f309.sh} CHAIN_MAX=${CHAIN_MAX:-10800} STEP_DEFAULT=900
  export STEP_LIMITS=${STEP_LIMITS:-"build=1800 apply=1800 plan-wait=2700 hold=3600 window=660 check=1800"}
  # hold's limit follows WINDOW_AT: the time from now until it, plus 900 s, and never less than the configured one.
  # graft-m7f's fifth start (2026-12-07) reached hold at 19:47Z for a 21:15Z window under a fixed 3600 s limit, which
  # would have killed hold, and torn the row down, at 20:47Z. A window the chain cannot reach is refused at the start.
  if [ -n "${WINDOW_AT:-}" ]; then
    until_w=$(( $(date -u -d "$WINDOW_AT" +%s) - $(date +%s) ))
    h=$(sed -n 's/.*hold=\([0-9]*\).*/\1/p' <<<"$STEP_LIMITS"); h=$(( until_w + 900 > ${h:-0} ? until_w + 900 : ${h:-0} ))
    STEP_LIMITS="$(sed 's/hold=[0-9]*//' <<<"$STEP_LIMITS") hold=$h"
    [ $(( until_w + 1800 )) -lt "$CHAIN_MAX" ] || { echo "WINDOW_AT $WINDOW_AT is past CHAIN_MAX ($CHAIN_MAX s) less the window and down"; exit 1; }
  fi
  [ -f "$L/cap" ] || echo 3 >"$L/cap"
  M7P_ROOT=$root bash tests/m7/wp7/m7p.sh chain "$@"
  ;;
*) echo "usage: f309.sh build|push|ssh-prep|src|src-genesis|vault|seed-a|cutoff|seed-b|s3|plan-wait|src-down|dst|apply|check|ready|canary|canary-del|hold|window-pre|window|window-post|spend|down|revert|watchdog <epoch>|chain <steps...>"; exit 1 ;;
esac
