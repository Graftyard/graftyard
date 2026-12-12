#!/bin/bash
# F359's probe (`tests/m7/results/bf87-vault-13-plan.md`, step 0): does the schedules API keep `*/1 * * * *` apart from
# `* * * * *` on one Worker, so each fires its own invocation with `controller.cron` set to its own string? Uploads a
# throwaway Worker `graft-cronprobe` to the vault account whose `scheduled` logs `controller.cron`, sets both crons with
# the body `graftyard vault init` sends (`cli/src/cf.rs`, `put_schedules`), reads them back, waits MINUTES (default 3)
# and reads the Worker's logs. The Worker is deleted on any exit. Writes to OUT (default ~/.graft-vault13/cronprobe).
# Pass: the GET returns both strings unchanged, and every whole minute after the first invocation logs one invocation
# of each. A new trigger can take up to 15 minutes to start firing [doc: Workers, Cron Triggers, "Update
# configuration"], and a first run with MINUTES=3 logged nothing, so MINUTES defaults to 20.
# Needs CLOUDFLARE_VAULT_ACCOUNT_ID and CLOUDFLARE_VAULT_API_TOKEN; the token goes only into a header.
set -u
S=graft-cronprobe
O=${OUT:-$HOME/.graft-vault13/cronprobe}
mkdir -p "$O"
A="https://api.cloudflare.com/client/v4/accounts/$CLOUDFLARE_VAULT_ACCOUNT_ID"
H=(-H "Authorization: Bearer $CLOUDFLARE_VAULT_API_TOKEN")
gone() {
  curl -s -m 60 -X DELETE "${H[@]}" "$A/workers/scripts/$S?force=true" | jq -c '{deleted: .success, errors: [.errors[]?.code]}' >"$O/delete.json"
  echo "delete: $(cat "$O/delete.json")"
  curl -s -m 60 "${H[@]}" "$A/workers/scripts/$S" -o /dev/null -w 'after delete GET: %{http_code}\n'
}
trap gone EXIT

cat >"$O/probe.mjs" <<'EOF'
export default {
  async scheduled(controller) {
    console.log(`cronprobe cron=${JSON.stringify(controller.cron)} at=${controller.scheduledTime}`);
  },
};
EOF
meta='{"main_module":"probe.mjs","compatibility_date":"2026-11-01","observability":{"enabled":true}}'
curl -s -m 120 -X PUT "${H[@]}" "$A/workers/scripts/$S" -F "metadata=$meta;type=application/json" \
  -F "probe.mjs=@$O/probe.mjs;filename=probe.mjs;type=application/javascript+module" |
  jq -c '{uploaded: .success, errors: [.errors[]? | {code, message}]}' | tee "$O/upload.json"
jq -e .uploaded "$O/upload.json" >/dev/null || exit 1
curl -s -m 60 -X PUT "${H[@]}" -H 'content-type: application/json' -d '[{"cron":"* * * * *"},{"cron":"*/1 * * * *"}]' \
  "$A/workers/scripts/$S/schedules" | jq -c '{put: .success, result: .result, errors: [.errors[]? | {code, message}]}' | tee "$O/put.json"
curl -s -m 60 "${H[@]}" "$A/workers/scripts/$S/schedules" | jq -c '{get: .success, result: .result}' | tee "$O/get.json"
start=$(date +%s)
sleep $(( ${MINUTES:-20} * 60 + 75 ))
python3 - "$S" "$start" "$O/log.jsonl" <<'EOF'
import json, os, sys, urllib.request
s, start, out = sys.argv[1], int(sys.argv[2]) * 1000, sys.argv[3]
url = f"https://api.cloudflare.com/client/v4/accounts/{os.environ['CLOUDFLARE_VAULT_ACCOUNT_ID']}/workers/observability/telemetry/query"
body = {"queryId": "cronprobe", "timeframe": {"from": start - 60_000, "to": start + 3_600_000}, "view": "events", "limit": 1000,
        "parameters": {"filters": [{"key": "$workers.scriptName", "operation": "eq", "type": "string", "value": s}], "limit": 1000}}
req = urllib.request.Request(url, data=json.dumps(body).encode(), method="POST",
                             headers={"Authorization": f"Bearer {os.environ['CLOUDFLARE_VAULT_API_TOKEN']}", "Content-Type": "application/json"})
ev = json.load(urllib.request.urlopen(req, timeout=120))["result"]["events"]["events"]
rows = sorted(({"ts": x["timestamp"], "outcome": (x.get("$workers") or {}).get("outcome"),
                "msg": ((x.get("$metadata") or {}).get("message") or "")[:200]} for x in ev), key=lambda r: r["ts"])
with open(out, "w") as f:
    for r in rows:
        f.write(json.dumps(r) + "\n")
import collections, time
crons = collections.defaultdict(list)
for r in rows:
    if r["msg"].startswith("cronprobe"):
        print(time.strftime("%H:%M:%S", time.gmtime(r["ts"] / 1000)), r["msg"])
        at = int(r["msg"].split("at=")[1]) // 60_000
        crons[at].append(r["msg"].split("cron=")[1].split(" at=")[0])
whole = sorted(crons)[1:-1]
ok = bool(whole) and all(sorted(crons[m]) == ['"* * * * *"', '"*/1 * * * *"'] for m in whole)
print(json.dumps({"minutes": len(crons), "whole_minutes": len(whole), "per_minute": {str(m): crons[m] for m in sorted(crons)},
                  "pass": ok}))
EOF
echo "probe exit $?"
