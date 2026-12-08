#!/usr/bin/env python3
"""F334: every Workers Logs invocation event of one Durable Object between two times, read STEP ms at a time so no
window reaches the query's 2,000-event cap, one JSON line each to OUT: {t, kind, path, cpu, wall, outcome, status,
client, rid}, and the object's log lines as {t, msg, rid}. Needs CLOUDFLARE_ACCOUNT_ID and CLOUDFLARE_API_TOKEN (sent
as a header only). An event is kept once by request id, event type and timestamp: `$metadata.id` is not unique per
event, and keyed by it the row (6) leader's pull kept 5,501 of 44,916 invocations.

  doev.py SCRIPT DO_ID FROM_ISO TO_ISO OUT [STEP_MS=1000]
"""
import json, os, sys, urllib.request
from datetime import datetime
acct, tok = os.environ["CLOUDFLARE_ACCOUNT_ID"], os.environ["CLOUDFLARE_API_TOKEN"]
URL = f"https://api.cloudflare.com/client/v4/accounts/{acct}/workers/observability/telemetry/query"
ms = lambda s: int(datetime.fromisoformat(s.replace("Z", "+00:00")).timestamp() * 1000)
script, do, a, b, out = sys.argv[1], sys.argv[2], ms(sys.argv[3]), ms(sys.argv[4]), sys.argv[5]
step = int(sys.argv[6]) if len(sys.argv) > 6 else 1000
seen, n, capped, failed = set(), 0, 0, 0
def q(t0, t1):
    body = {"queryId": "q", "timeframe": {"from": t0, "to": t1}, "view": "events", "limit": 2000,
            "parameters": {"filters": [
                {"key": "$metadata.service", "operation": "eq", "type": "string", "value": script},
                {"key": "$workers.durableObjectId", "operation": "eq", "type": "string", "value": do}], "limit": 2000}}
    req = urllib.request.Request(URL, data=json.dumps(body).encode(), method="POST",
                                 headers={"authorization": f"Bearer {tok}", "content-type": "application/json"})
    return json.load(urllib.request.urlopen(req, timeout=60))["result"]["events"]["events"]
with open(out, "w") as f:
    t = a
    while t < b:
        try:
            ev = q(t, min(b, t + step))
        except Exception as e:  # noqa: BLE001
            failed += 1; print("failed", t, str(e)[:120], file=sys.stderr); t += step; continue
        if len(ev) >= 2000 and step > 100:
            capped += 1; print("capped", t, file=sys.stderr)
        for e in ev:
            m, w = e.get("$metadata", {}), e.get("$workers", {})
            if "cpuTimeMs" not in w:
                if m.get("message"):
                    k = (m.get("requestId"), e.get("timestamp"), m.get("message"))
                    if k in seen: continue
                    seen.add(k)
                    f.write(json.dumps({"t": e.get("timestamp"), "msg": m.get("message")[:600], "rid": m.get("requestId")}) + "\n")
                continue
            k = (m.get("requestId"), w.get("eventType"), e.get("timestamp"))
            if k in seen: continue
            seen.add(k)
            ev_ = w.get("event", {})
            h = (ev_.get("request") or {}).get("headers") or {}
            f.write(json.dumps({"t": e.get("timestamp"), "kind": w.get("eventType"), "path": ev_.get("path"),
                                "cpu": w.get("cpuTimeMs"), "wall": w.get("wallTimeMs"), "outcome": w.get("outcome"),
                                "status": (ev_.get("response") or {}).get("status"), "client": "x-graft-client" in h,
                                "rid": m.get("requestId")}) + "\n")
            n += 1
        t += step
print(json.dumps({"events": n, "capped": capped, "failed": failed}))
