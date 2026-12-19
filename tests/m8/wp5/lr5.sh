#!/bin/bash
# M8-WP5: LR-5's first half on graft-m3f (tests/m8/results/m8-wp5-lr5-plan.md; the lead's GO of 2026-12-19, $1 stop,
# 60-minute hard stop). One self-tearing chain: a stopped export feed must page, and the page must reach the pager
# destination within 5 minutes of the hold, exactly once. Run from the repository root, as an orb service:
#
#   amp orb service start lr5 --command 'bash tests/m8/wp5/lr5.sh'
#
# Steps: state, hook, pager, site, row, then teardown on any exit (EXIT/TERM trap), then the cost. Everything goes to
# tests/m8/raw/lr5/run.log through `scrub`; token and secret values stay in 0600 files under ~/.graft-m3f/lr5.
# - hook: the destination is a one-file Worker (`hook.mjs`) on the runner account, as LR-8b's was after F394 (a
#   workers.dev host on the install's own account answers graft-ops 404 1042). Deliveries are read with `wrangler tail`.
# - pager: graft-m3f-ops in executor mode with `pages`, the destination and a read token. The executor itself stays
#   inert: `exec_every_min` is a prime no minute of the window divides, and its two keys name a placeholder secret.
# - site: the three sites from HEAD's test-faults build (built before, `--skip-build`) with G32's live images, adding
#   `--pages graft_m3f_pages`; crons `[]` after. The edge and tools edge are not touched. The sites keep PAGES.
# - row: a write, a new export/ object (the feed is live), `/_bed/feed?hold=1`, six minutes watched, `hold=0`, a
#   write, a new export/ object.
# - teardown: hold 0, ops schedules [] and ops back to its version from `state`, the token revoked, the secrets and the
#   hook deleted, each read back.
set -uo pipefail
REPO=$(cd "$(dirname "$0")/../../.." && pwd); cd "$REPO"
source tests/am1/lf13/env-m3f.sh
source tests/fanout/live.sh
O=$REPO/tests/m8/raw/lr5; mkdir -p "$O"
W=$HOME/.graft-m3f/lr5; mkdir -p "$W"; chmod 700 "$W"
[ -e "$O/done" ] && exec sleep infinity
A=$CLOUDFLARE_ACCOUNT_ID RA=$CLOUDFLARE_RUNNER_ACCOUNT_ID
B="https://api.cloudflare.com/client/v4/accounts/$A"
api() { curl -s -m 120 -H "Authorization: Bearer $CLOUDFLARE_API_TOKEN" "$B$1" "${@:2}"; }
rapi() { curl -s -m 120 -H "Authorization: Bearer $CLOUDFLARE_RUNNER_API_TOKEN" "https://api.cloudflare.com/client/v4/accounts/$RA$1" "${@:2}"; }
STORE=$(api /secrets_store/stores | jq -r '.result[0].id')
WR() { npx --prefix "$REPO/tests/m0" wrangler "$@"; }
WRB=$REPO/tests/m0/node_modules/.bin/wrangler
RWR() { CLOUDFLARE_API_TOKEN=$CLOUDFLARE_RUNNER_API_TOKEN CLOUDFLARE_ACCOUNT_ID=$RA npx --prefix "$REPO/tests/m0" wrangler "$@"; }
scrub() { sed -e "s/$A/<install-account>/g" -e "s/$RA/<runner-account>/g" -e "s/$STORE/<store>/g" \
  -e "s/$CF_WORKERS_SUBDOMAIN/<sub>/g" -e "s/$CF_RUNNER_WORKERS_SUBDOMAIN/<runner-sub>/g" -e "s#$HOME/#~/#g"; }
log() { while IFS= read -r l; do echo "$(date -u +%T) $l"; done | scrub >>"$O/run.log"; }
say() { echo "$*" | log; }
bed() { curl -s -m 60 -H @<(printf 'x-bed-token: %s\n' "$(cat "$BED_TOKEN_FILE")") "$GRAFT_EDGE$1" "${@:2}"; }
now_s() { date +%s; }

SITES="graft-m3f-site-a graft-m3f-site-b graft-m3f-site-c"
OPS=graft-m3f-ops HOOK=graft-m3f-lr5-hook DATASET=graft_m3f_pages
TOKEN=graft-m3f-lr5-read SREAD=graft-m3f-lr5-read-token SDEST=graft-m3f-lr5-pager-dest STRIP=graft-m3f-lr5-trip
HOOK_URL=https://$HOOK.$CF_RUNNER_WORKERS_SUBDOMAIN.workers.dev
IMG=registry.cloudflare.com/$A/graft-m3f-gitshard@sha256:6d1dd16a70aea41dd4f004807d08f7ad89c6603db0f22fa78e049379de351a19
SIMG=registry.cloudflare.com/$A/graft-m3f-sshfront@sha256:aedb012e08d27d9c34168b70b26159acaea0369e8ba3614d51c22728dae33637
REPO_NAME=m3-member/g32-223006
STOP_USD=${STOP_USD:-1}
START=$(now_s); START_ISO=$(date -u -d "@$START" +%FT%TZ); HARD=$((START + 3600)); WORK_END=$((START + 50 * 60))
echo "$START_ISO" >"$O/start.iso"
PIDS=()

spend() { INSTALL=graft-m3f timeout 120 python3 tests/fanout/m2bcost.py "$START_ISO" "$(date -u +%FT%TZ)" 2>&1 | head -1; }
# gate <step>: the spend and the clock before each step; a stop ends the chain, and the trap tears down.
gate() {
  local s usd; s=$(spend); usd=$(echo "$s" | jq -r '.usd // empty' 2>/dev/null)
  say "gate $1: spend ${usd:-unread} since $START_ISO; $(( ($(now_s) - START) / 60 )) min in"
  [ -n "$usd" ] || { say "STOP: the spend did not read: $s"; echo spend-unread >"$O/stop.reason"; exit 3; }
  awk -v u="$usd" -v s="$STOP_USD" 'BEGIN { exit !(u >= s) }' && { say "STOP: spend \$$usd at the \$$STOP_USD stop"; echo spend >"$O/stop.reason"; exit 3; }
  [ "$(now_s)" -lt "$WORK_END" ] || { say "STOP: 50 minutes in, teardown before the hard stop"; echo clock >"$O/stop.reason"; exit 3; }
}
deployment() { api "/workers/scripts/$1/deployments" | jq -c --arg n "$1" '.result.deployments[0] | {script: $n, created_on, versions: [.versions[]? | "\(.version_id[0:8]) \(.percentage)"]}'; }
crons() { api "/workers/scripts/$1/schedules" | jq -c '[.result.schedules[]?.cron]'; }
secret_id() { api "/secrets_store/stores/$STORE/secrets?per_page=100" | jq -r --arg n "$1" '.result[] | select(.name == $n) | .id'; }
put_secret() {
  [ -n "$(secret_id "$1")" ] && { say "secret $1 kept"; return; }
  jq -c --arg n "$1" '[{name: $n, value: .value, scopes: ["workers"]}]' "$2" |
    api "/secrets_store/stores/$STORE/secrets" -X POST -H 'content-type: application/json' --data-binary @- |
    jq -c --arg n "$1" '{secret: $n, ok: .success, errors: [.errors[]?.code]}' | log
}
token_id() { api "/tokens?per_page=50" | jq -r --arg n "$TOKEN" '.result[] | select(.name == $n) | .id'; }
# The newest export/ object's key and time, from the hour-sized key prefixes (minutes since the epoch) of the run.
newest_export() {
  local p1 p2; p1=$(printf '%012d' $((START / 60)) | cut -c1-10); p2=$(printf '%012d' $(( $(now_s) / 60 )) | cut -c1-10)
  for p in $(printf '%s\n' "$p1" "$p2" | sort -u); do
    api "/r2/buckets/graft-m3f-export/objects?prefix=export/$p&per_page=1000" | jq -c '.result[]? | {key, last_modified}'
  done | jq -sc 'sort_by(.last_modified) | last // {}'
}
# write <tag>: one issue on the G32 repository, a commit on its chain that its leader reports to the feed.
write() {
  local code; code=$(curl -s -m 60 -o "$W/write.json" -w '%{http_code}' -X POST \
    -H @<(printf 'authorization: token %s\n' "$(sed -n 's/^member //p' "$M3_STATE/m3-tokens.txt" | head -1)") \
    -H 'content-type: application/json' "$GRAFT_EDGE/api/v3/repos/$REPO_NAME/issues" -d "{\"title\": \"lr5 $1\"}")
  say "write $1: HTTP $code issue $(jq -r '.number // .message // empty' "$W/write.json" 2>/dev/null)"
}
# wait_export <after epoch s> <limit s>: an export/ object written after the time, within the limit.
wait_export() {
  local until=$(( $(now_s) + $2 )) n
  while [ "$(now_s)" -lt "$until" ]; do
    n=$(newest_export)
    if [ "$(echo "$n" | jq -r '.last_modified // "1970-01-01T00:00:00Z" | sub("\\.[0-9]+Z$"; "Z") | fromdate')" -gt "$1" ]; then
      say "export object $n, $(( $(echo "$n" | jq -r '.last_modified | sub("\\.[0-9]+Z$"; "Z") | fromdate') - $1 )) s after the write"; return 0
    fi
    sleep 10
  done
  say "no export/ object within $2 s of the write (newest $(newest_export))"; return 1
}

teardown() {
  trap - EXIT TERM INT
  say "teardown"
  say "hold 0: $(bed '/_bed/feed?hold=0' -X POST)"
  for p in "${PIDS[@]}"; do kill "$p" 2>/dev/null; done
  say "ops schedules: $(api /workers/scripts/$OPS/schedules -X PUT -H 'content-type: application/json' --data '[]' | jq -c '{ok: .success, schedules: .result.schedules}')"
  if [ -s "$W/ops.prev" ] && [ "$(api /workers/scripts/$OPS/deployments | jq -r '.result.deployments[0].versions[0].version_id')" != "$(cat "$W/ops.prev")" ]; then
    WR versions deploy "$(cat "$W/ops.prev")@100%" --name $OPS --message "M8-WP5 LR-5 teardown: back to the version before the row" -y >"$W/ops-rollback.raw" 2>&1
    say "ops rollback exit $?"
  fi
  say "ops now $(deployment $OPS) crons $(crons $OPS)"
  local id; id=$(token_id); [ -n "$id" ] && say "revoke $TOKEN: $(api "/tokens/$id" -X DELETE | jq -c .success)"
  for n in $SREAD $SDEST $STRIP; do
    id=$(secret_id "$n"); [ -n "$id" ] && say "delete $n: $(api "/secrets_store/stores/$STORE/secrets/$id" -X DELETE | jq -c .success)"
  done
  say "delete $HOOK: $(rapi "/workers/scripts/$HOOK" -X DELETE | jq -c .success)"
  rm -f "$W"/*.value "$W/$TOKEN.json"
  # Read back: each must be gone.
  say "readback token: $( [ -z "$(token_id)" ] && echo gone || echo PRESENT)"
  for n in $SREAD $SDEST $STRIP; do say "readback $n: $( [ -z "$(secret_id "$n")" ] && echo gone || echo PRESENT)"; done
  say "readback $HOOK: HTTP $(curl -s -m 30 -o /dev/null -w '%{http_code}' -H "Authorization: Bearer $CLOUDFLARE_RUNNER_API_TOKEN" "https://api.cloudflare.com/client/v4/accounts/$RA/workers/scripts/$HOOK/settings")"
  say "readback hold: $(bed /_bed/feed -X POST)"
  say "readback ops: $(deployment $OPS) crons $(crons $OPS)"
  for s in $SITES; do say "readback $s: $(deployment "$s") crons $(crons "$s") PAGES $(live_settings "$s" 2>/dev/null | jq -c '[.result.bindings[] | select(.name == "PAGES") | .dataset]')"; done
  INSTALL=graft-m3f timeout 180 python3 tests/fanout/teardown.py --sweep 2>&1 | tail -3 | log
  say "containers running: $(api '/containers/applications' | jq -c '[.result[] | select(.name | test("graft-m3f")) | {name, instances: .instances}]')"
  say "final spend $(spend)"
  say "end; $(( ($(now_s) - START) / 60 )) min after start"
  touch "$O/done"
}
trap teardown EXIT
trap 'say "TERM: hard stop"; exit 4' TERM INT
( sleep $((HARD - START - 240)); kill -TERM $$ ) & PIDS+=($!)

# ---- state
say "start $START_ISO head $(git rev-parse --short HEAD); stop \$$STOP_USD; hard stop $(date -u -d "@$HARD" +%TZ)"
gate state
for s in $SITES graft-m3f-edge graft-m3f-tools-edge $OPS; do say "$(deployment "$s") crons $(crons "$s")"; done
api "/workers/scripts/$OPS/deployments" | jq -r '.result.deployments[0].versions[0].version_id' >"$W/ops.prev"
say "ops prior version $(cut -c1-8 "$W/ops.prev")"
for s in $SITES; do live_settings "$s" 2>/dev/null | jq -c '[.result.bindings[].name] | sort' >"$W/$s.before"; done
say "export newest $(newest_export)"
say "hold now: $(bed /_bed/feed -X POST)"

# ---- hook
gate hook
jq -n --arg m "$REPO/tests/m8/wp5/hook.mjs" --arg n "$HOOK" \
  '{name: $n, main: $m, compatibility_date: "2026-10-01", workers_dev: true, observability: {enabled: true}}' >"$W/hook.json"
RWR deploy -c "$W/hook.json" >"$W/hook-deploy.raw" 2>&1; say "hook deploy exit $?"
for _ in $(seq 40); do c=$(curl -s -m 20 -o /dev/null -w '%{http_code}' "$HOOK_URL/probe"); [ "$c" = 200 ] && break; sleep 3; done
say "hook probe HTTP $c"; [ "$c" = 200 ] || { say "FAIL: the hook does not answer"; exit 1; }

# ---- pager
gate pager
PG=$(api /tokens/permission_groups)
pg() { for n in "$@"; do echo "$PG" | jq -r --arg n "$n" '.result[] | select(.name == $n) | .id'; done; }
if [ -z "$(token_id)" ]; then
  groups=$(printf '{"id":"%s"},' $(pg "Account Analytics Read" "Workers R2 Storage Read" "Workers Containers Read")); groups="[${groups%,}]"
  ( umask 077; jq -nc --arg n "$TOKEN" --arg a "com.cloudflare.api.account.$A" --argjson g "$groups" \
      '{name: $n, policies: [{effect: "allow", resources: {($a): "*"}, permission_groups: $g}]}' |
      api /tokens -X POST -H 'content-type: application/json' --data-binary @- >"$W/$TOKEN.json" )
  say "mint $TOKEN: $(jq -c '{ok: .success, errors: [.errors[]?.code]}' "$W/$TOKEN.json")"
fi
( umask 077
  jq -c '{value: .result.value}' "$W/$TOKEN.json" >"$W/read.value"
  jq -nc --arg u "$HOOK_URL" '{value: ({kind: "webhook", url: "\($u)/in", heartbeat: "\($u)/hb"} | tojson)}' >"$W/dest.value"
  echo '{"value": "lr5: not a seed; the executor does not run in this row"}' >"$W/trip.value" )
put_secret $SREAD "$W/read.value"; put_secret $SDEST "$W/dest.value"; put_secret $STRIP "$W/trip.value"
for n in $SREAD $SDEST $STRIP; do [ -n "$(secret_id $n)" ] || { say "FAIL: secret $n was not created"; exit 1; }; done
jq -n --arg s "$HOME/.graft-m3f/sites.json" --arg a "$HOME/.graft-m3f/install.toml" --arg t $STRIP --arg r $SREAD \
  --arg d $SDEST --arg p $DATASET \
  '{sites: $s, anchor: $a, scripts: {"site/0": "graft-m3f-site-a", "site/1": "graft-m3f-site-b", "site/2": "graft-m3f-site-c",
    edge: "graft-m3f-edge"}, deploy_token: $t, executor_key: $t, read_token: $r, pages: $p, pager_dest: $d,
    exec_every_min: 104729, gate: "pending"}' >"$W/ops.json"
node workers/ops/deploy.mjs $OPS "$STORE" graft-m3f-mint-wrap-key --executor "$W/ops.json" >"$W/ops-deploy.raw" 2>&1
say "ops deploy exit $?: $(grep -E 'Current Version|rror' "$W/ops-deploy.raw" | tail -2 | tr '\n' ' ')"
say "ops now $(deployment $OPS) crons $(crons $OPS) vars $(live_settings $OPS 2>/dev/null | jq -c '[.result.bindings[] | select(.name | test("PAGES|PAGER|READ|EXEC_EVERY")) | {name, v: (.text // .dataset // .secret_name)}]')"
grep -q "Current Version" "$W/ops-deploy.raw" || { say "FAIL: ops did not deploy"; exit 1; }

# ---- site day
gate site
node workers/site/deploy.mjs ~/.graft-m3f/sites.json --skip-build --test-faults --anchor ~/.graft-m3f/install.toml \
  --image "$IMG" --vars ~/.graft-m3f/site-vars.json --ssh "$STORE" --ssh-image "$SIMG" --edge graft-m3f-edge \
  --export-bucket graft-m3f-export --pages $DATASET >"$W/site-deploy.raw" 2>&1
rc=$?; say "site deploy exit $rc: $(grep -E 'Current Version' "$W/site-deploy.raw" | tr '\n' ' ')"
[ $rc = 0 ] || { grep -E "rror" "$W/site-deploy.raw" | tail -5 | log; say "FAIL: the site day"; exit 1; }
for try in 1 2 3 4; do
  for s in $SITES; do
    api "/workers/scripts/$s/schedules" -X PUT -H 'content-type: application/json' -d '[{"cron":"0 0 1 1 *"}]' >/dev/null; sleep 3
    api "/workers/scripts/$s/schedules" -X PUT -H 'content-type: application/json' -d '[]' >/dev/null
  done
  left=0; for s in $SITES; do [ "$(crons "$s")" = "[]" ] || left=1; done; [ $left = 0 ] && break; sleep 10
done
for s in $SITES; do
  live_settings "$s" 2>/dev/null | jq -c '[.result.bindings[].name] | sort' >"$W/$s.after"
  say "$(deployment "$s") crons $(crons "$s") bindings added $(jq -nc --slurpfile a "$W/$s.after" --slurpfile b "$W/$s.before" '$a[0] - $b[0]') removed $(jq -nc --slurpfile a "$W/$s.after" --slurpfile b "$W/$s.before" '$b[0] - $a[0]')"
done

# ---- row
gate row
( CLOUDFLARE_API_TOKEN=$CLOUDFLARE_RUNNER_API_TOKEN CLOUDFLARE_ACCOUNT_ID=$RA exec "$WRB" tail $HOOK --format json \
    >"$W/hook.tail" 2>"$W/hook.tail.err" ) & PIDS+=($!)
( exec "$WRB" tail graft-m3f-site-a --format json --search "export feed" >"$W/site.tail" 2>"$W/site.tail.err" ) & PIDS+=($!)
sleep 15
T0=$(now_s); write live1
wait_export "$T0" 180 || { say "FAIL: the feed is not live after the site day; a different finding, stopping"; exit 1; }
gate hold
sleep 12   # one round period, so the hold starts after a granted claim
H=$(now_s); say "HOLD at $(date -u -d "@$H" +%TZ): $(bed '/_bed/feed?hold=1' -X POST)"
echo "$H" >"$O/hold.at"
while [ "$(now_s)" -lt $((H + 360)) ]; do sleep 30
  say "watch +$(( $(now_s) - H )) s: site lines $(grep -c 'export feed stopped' "$W/site.tail") hook pages $(grep -c 'export feed stopped' "$W/hook.tail") heartbeats $(grep -c '\\"lr9hook\\":\\"/hb' "$W/hook.tail")"
  [ "$(now_s)" -lt "$WORK_END" ] || break
done
R=$(now_s); say "RELEASE at $(date -u -d "@$R" +%TZ): $(bed '/_bed/feed?hold=0' -X POST)"
sleep 20; T1=$(now_s); write resume1
wait_export "$T1" 120 && say "RESUME pass" || say "RESUME fail"
sleep 20
python3 - "$W/site.tail" "$W/hook.tail" "$H" <<'PY' 2>&1 | log
import json, sys
site, hook, hold = sys.argv[1], sys.argv[2], int(sys.argv[3])
def events(path):
    text, out, i, dec = open(path, errors="replace").read(), [], 0, json.JSONDecoder()
    while (i := text.find("{", i)) >= 0:
        try:
            v, i = dec.raw_decode(text, i)
            out.append(v)
        except ValueError:
            i += 1
    return out
pages = []
for e in events(site):
    for l in e.get("logs", []):
        m = " ".join(str(x) for x in l.get("message", []))
        if "export feed" in m: pages.append((l.get("timestamp", 0) / 1000, m))
for t, m in pages: print(f"site +{t - hold:.0f} s: {m[:200]}")
got = []
for e in events(hook):
    for l in e.get("logs", []):
        for x in l.get("message", []):
            try: h = json.loads(x)
            except Exception: continue
            if h.get("lr9hook") == "/in":
                body = json.loads(h["body"] or "{}")
                got.append((l.get("timestamp", 0) / 1000, body.get("page", {})))
for t, p in got: print(f"hook +{t - hold:.0f} s: {p.get('source')} {p.get('id')} {p.get('line', '')[:160]}")
stop = [(t, p) for t, p in got if "export feed stopped" in p.get("line", "")]
first_page = next((t for t, m in pages if "export feed stopped" in m), None)
print(json.dumps({"page_line_s": None if first_page is None else round(first_page - hold),
                  "delivered_s": [round(t - hold) for t, _ in stop], "deliveries": len(stop),
                  "pass": len(stop) == 1 and stop[0][0] - hold <= 300}))
PY
# The pages as the dataset holds them (the account token reads Analytics Engine): every page and sent marker since the hold.
curl -s -m 60 -H "Authorization: Bearer $CLOUDFLARE_API_TOKEN" "$B/analytics_engine/sql" --data \
  "SELECT index1 AS source, blob1 AS id, substring(blob2, 1, 120) AS line, double1 AS at FROM $DATASET WHERE timestamp >= toDateTime($((H - 600))) ORDER BY double1 FORMAT JSON" |
  jq -c --argjson h "$H" '.data[]? | {source, id, s: (((.at | tonumber) / 1000 - $h) | floor), line}' | log
