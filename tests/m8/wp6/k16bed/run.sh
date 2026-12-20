#!/usr/bin/env bash
# K16 at $0: why a site `Member` object bills seconds of Durable Object duration per request. Runs the site script's own
# build (test-faults) as three scripts in local workerd, as tests/exportbed does. One group is joined and led from site
# 0, then PUTS commits and PUTS reads are sent GAP_MS apart, and after each the bed prints each site's timer time over
# its window (`driver.mjs`). A member is billed while a timer it set is pending
# (https://developers.cloudflare.com/durable-objects/concepts/durable-object-lifecycle/), so that time is the member's
# billable idle time per request.
#   OUT=/tmp/k16/base/out bash tests/m8/wp6/k16bed/run.sh      # OUT: a worker-build --features test-faults out dir
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../../../.." && pwd)
P=${P:-8796}; W=${WRANGLER:-$root/tests/m0/node_modules/.bin/wrangler}; PUTS=${PUTS:-10}; GAP_MS=${GAP_MS:-8000}
B=$(mktemp -d); cp "$here/driver.mjs" "$B/"; ln -s "${OUT:?OUT is a site build}" "$B/out"
python3 - "$B" "$root" <<'PY'
import json, sys
b, root = sys.argv[1], sys.argv[2]
sites = json.load(open(f"{root}/tests/m3/finish/sites4.json"))[:3]
for s in sites:
    s["script"] = f"k16bed-{s['id']}"
classes = [("MEMBER", "Member"), ("REGISTRY", "Registry"), ("SHARD", "GitShard"), ("HOOKSEQ", "HookSequencer"),
           ("SEARCH", "SearchShard"), ("INBOX", "Inbox"), ("LOGRELAY", "LogRelay"), ("BROKER", "RunnerBroker")]
for s in sites:
    me = s["id"]
    json.dump({
        "name": s["script"], "main": f"{b}/driver.mjs", "compatibility_date": "2026-10-01",
        "vars": {"SITE_ID": str(me), "GRAFTYARD_SITES": json.dumps(sites)},
        "durable_objects": {"bindings": [
            {"name": f"{n}_{t['id']}", "class_name": c, **({} if t["id"] == me else {"script_name": t["script"]})}
            for n, c in classes for t in sites]},
        "r2_buckets": [{"binding": f"BUCKET_{t['id']}", "bucket_name": f"k16bed-{t['id']}"} for t in sites],
        "services": [{"binding": f"SITE_{t['id']}", "service": t["script"]} for t in sites if t["id"] != me],
        "migrations": [{"tag": "v1", "new_sqlite_classes": [c for _, c in classes]}],
    }, open(f"{b}/wrangler{me}.json", "w"))
PY
setsid "$W" dev --port $P -c "$B/wrangler0.json" -c "$B/wrangler1.json" -c "$B/wrangler2.json" \
  --persist-to "$B/state" >"$B/dev.log" 2>&1 & DEV=$!
trap 's=$?; kill -- -$DEV 2>/dev/null; wait $DEV 2>/dev/null; [ -n "${KEEP:-}" ] && cp "$B/dev.log" "$KEEP"; rm -rf "$B"; exit $s' EXIT
for _ in $(seq 120); do grep -q "Ready on" "$B/dev.log" && break; sleep 1; done
u() { curl -s -m 60 "http://127.0.0.1:$P$1"; }
echo "setup: $(u /setup)"; sleep 12
# Each site's timer time over each request's GAP_MS window, from its send: the member's billable idle time per request.
# PUTS commits, then PUTS reads (`/get`: one leader read and one follower read-index read).
for kind in put get; do
  for i in $(seq "$PUTS"); do
    t=$(date +%s%3N); echo "$kind $i: $(u /$kind)"; sleep "$(python3 -c "print($GAP_MS/1000)")"
    for s in 0 1 2; do echo "timers $kind $i site $s: $(u "/timers?site=$s&from=$t&to=$((t + GAP_MS))")"; done
  done
done
