#!/usr/bin/env python3
"""logq.py PREFIX FROM TO TERM [WINDOW_MS]: count Workers Logs lines with TERM for scripts PREFIX-*, by message, read only."""
import collections, json, os, re, sys, urllib.request
from datetime import datetime, timezone
acct, tok = os.environ["CLOUDFLARE_ACCOUNT_ID"], os.environ["CLOUDFLARE_API_TOKEN"]
URL = f"https://api.cloudflare.com/client/v4/accounts/{acct}/workers/observability/telemetry/query"
H = {"authorization": f"Bearer {tok}", "content-type": "application/json"}
ms = lambda s: int(datetime.fromisoformat(s.replace("Z", "+00:00")).timestamp() * 1000)
pre, a, b, term = sys.argv[1], ms(sys.argv[2]), ms(sys.argv[3]), sys.argv[4]
W = int(sys.argv[5]) if len(sys.argv) > 5 else 3_600_000
by, n, t, windows, full = collections.Counter(), 0, a, 0, 0
while t < b:
    body = {"queryId": "wp2step1", "timeframe": {"from": t, "to": min(b, t + W)}, "view": "events", "limit": 2000,
            "parameters": {"limit": 2000, "filters": [
                {"key": "$metadata.service", "operation": "starts_with", "type": "string", "value": f"{pre}-"},
                {"key": "$metadata.message", "operation": "includes", "type": "string", "value": term}]}}
    r = urllib.request.Request(URL, data=json.dumps(body).encode(), method="POST", headers=H)
    ev = json.load(urllib.request.urlopen(r, timeout=60))["result"].get("events", {}).get("events", [])
    windows += 1; full += len(ev) >= 2000
    for e in ev:
        m = (e.get("$metadata") or {}); msg = m.get("message") or ""
        if term in msg:
            n += 1; by[(m.get("service") or "?") + ": " + re.sub(r"\d+", "#", msg)[:200]] += 1
    t += W
print(json.dumps({"prefix": pre, "term": term, "windows": windows, "full_windows": full, "lines": n, "by": by.most_common(10)}))
