#!/usr/bin/env python3
"""F334 speed plan: every dependency read one leader isolate sent, as its callees' Workers Logs saw it, from a row's
site scripts between two times, one JSON line each to OUT: {site, t, do, wall, cpu, stamp, status}. A test install's
member call carries `x-graft-sent-by` (the sending isolate * 16 + lookup step) and `x-graft-clock` (the sender's
`Date.now()` at the post, `graftyard_lookup::call_headers`), so every read of one `DepsWanted` shares the leader's
isolate id. `t` is the invocation's end on Cloudflare's clock, so its start is `t - wall`. Read WINDOW_MS at a time
(250 by default) so no query reaches the 2,000-event cap; a capped or failed window is named on stderr. Needs
CLOUDFLARE_ACCOUNT_ID and CLOUDFLARE_API_TOKEN (sent as a header only).

  depreads.py PREFIX SENT_BY FROM_ISO TO_ISO OUT [WINDOW_MS] [SITES=abc]

PREFIX is the install's script prefix (`graft-m7cal`), SENT_BY the leader isolate's `x-graft-sent-by` value as the
pull of one known read shows it. $0: it reads logs only.
"""
import json
import os
import sys
import urllib.request
from datetime import datetime

acct, tok = os.environ["CLOUDFLARE_ACCOUNT_ID"], os.environ["CLOUDFLARE_API_TOKEN"]
URL = f"https://api.cloudflare.com/client/v4/accounts/{acct}/workers/observability/telemetry/query"


def ms(s):
    return int(datetime.fromisoformat(s.replace("Z", "+00:00")).timestamp() * 1000)


def query(script, sent_by, t0, t1):
    filters = [
        {"key": "$metadata.service", "operation": "eq", "type": "string", "value": script},
        {"key": "$workers.event.request.url", "operation": "eq", "type": "string", "value": "https://member/read"},
        {"key": "$workers.event.request.headers.x-graft-sent-by", "operation": "eq", "type": "string", "value": sent_by},
    ]
    body = {"queryId": "q", "timeframe": {"from": t0, "to": t1}, "view": "events", "limit": 2000,
            "parameters": {"filters": filters, "limit": 2000}}
    req = urllib.request.Request(URL, data=json.dumps(body).encode(), method="POST",
                                 headers={"authorization": f"Bearer {tok}", "content-type": "application/json"})
    return json.load(urllib.request.urlopen(req, timeout=60))["result"]["events"]["events"]


def main(argv):
    prefix, sent_by, a, b, out = argv[0], argv[1], ms(argv[2]), ms(argv[3]), argv[4]
    step = int(argv[5]) if len(argv) > 5 else 250
    sites = argv[6] if len(argv) > 6 else "abc"
    seen, n, capped, failed = set(), 0, 0, 0
    with open(out, "w") as f:
        for site in sites:
            t = a
            while t < b:
                ev = None
                for _ in range(3):
                    try:
                        ev = query(f"{prefix}-site-{site}", sent_by, t, min(b, t + step))
                        break
                    except Exception:  # noqa: BLE001
                        continue
                if ev is None:
                    failed += 1
                    print("failed", site, t, file=sys.stderr)
                    t += step
                    continue
                if len(ev) >= 2000:
                    capped += 1
                    print("capped", site, t, file=sys.stderr)
                for e in ev:
                    m, w = e.get("$metadata", {}), e.get("$workers", {})
                    k = (m.get("requestId"), e.get("timestamp"))
                    if "cpuTimeMs" not in w or k in seen:
                        continue
                    seen.add(k)
                    h = ((w.get("event") or {}).get("request") or {}).get("headers") or {}
                    if "x-graft-clock" not in h:
                        continue
                    f.write(json.dumps({
                        "site": site, "t": e.get("timestamp"), "do": (w.get("durableObjectId") or "")[:16],
                        "wall": w.get("wallTimeMs"), "cpu": w.get("cpuTimeMs"), "stamp": int(h["x-graft-clock"]),
                        "status": ((w.get("event") or {}).get("response") or {}).get("status"),
                    }, separators=(",", ":")) + "\n")
                    n += 1
                t += step
    print(json.dumps({"events": n, "capped": capped, "failed": failed}))


if __name__ == "__main__":
    main(sys.argv[1:])
