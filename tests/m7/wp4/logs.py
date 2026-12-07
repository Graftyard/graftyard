#!/usr/bin/env python3
"""BF-62's Workers Logs saved before a teardown (`tests/m7/wp4/run7.sh`, `logs`): every event of one script between
two times, a minute at a time, one JSON line each, to OUT. A minute that returned the query's 2,000-event cap is
counted as capped. Needs CLOUDFLARE_ACCOUNT_ID and CLOUDFLARE_API_TOKEN (sent as a header only).

  logs.py FROM_ISO TO_ISO SCRIPT OUT [STEP_MS=60000] [TRIGGER]

TRIGGER keeps only events whose trigger includes it, such as `/validate`, so a busy minute's 2,000 are all of that kind
(the fourth calibration row's per-step validate walls, `valsteps.py`).
"""
import json, os, sys, urllib.request
from datetime import datetime

acct, tok = os.environ["CLOUDFLARE_ACCOUNT_ID"], os.environ["CLOUDFLARE_API_TOKEN"]
URL = f"https://api.cloudflare.com/client/v4/accounts/{acct}/workers/observability/telemetry/query"


def ms(s):
    return int(datetime.fromisoformat(s.replace("Z", "+00:00")).timestamp() * 1000)


a, b, svc, out = ms(sys.argv[1]), ms(sys.argv[2]), sys.argv[3], sys.argv[4]
step = int(sys.argv[5]) if len(sys.argv) > 5 else 60_000
only = [{"key": "$metadata.trigger", "operation": "includes", "type": "string", "value": sys.argv[6]}] if len(sys.argv) > 6 else []
n = capped = failed = 0
with open(out, "w") as f:
    for t in range(a, b, step):
        body = {"queryId": "q", "timeframe": {"from": t, "to": min(b, t + step)}, "view": "events", "limit": 2000,
                "parameters": {"filters": [{"key": "$metadata.service", "operation": "eq", "type": "string", "value": svc}] + only,
                               "limit": 2000}}
        req = urllib.request.Request(URL, data=json.dumps(body).encode(), method="POST",
                                     headers={"authorization": f"Bearer {tok}", "content-type": "application/json"})
        try:
            ev = json.load(urllib.request.urlopen(req, timeout=60))["result"]["events"]["events"]
        except Exception:  # noqa: BLE001 - a failed minute is counted, the rest are still saved
            failed += 1
            continue
        capped += len(ev) >= 2000
        for e in ev:
            f.write(json.dumps(e) + "\n")
            n += 1
print(json.dumps({"script": svc, "events": n, "capped": capped, "failed": failed}))
