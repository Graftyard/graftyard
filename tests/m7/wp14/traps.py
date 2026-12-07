#!/usr/bin/env python3
"""traps.py PREFIX FROM_ISO TO_ISO: wasm traps in an install's edge and site scripts' Workers Logs (read only), as
`tests/m7/wp4/f276logs.py` counts them: `unreachable`, `out of bounds`, `null function`, `RuntimeError`, and "Module
terminated", in 15-minute windows on <PREFIX>-edge and <PREFIX>-site-{a,b,c}. Prints counts per script and pattern and
the first match of each; exits 1 when any trap is found, 2 when a window could not be read. Token from the
environment, only as a header.
"""
import collections, json, os, sys, time, urllib.request
from datetime import datetime, timezone

acct, tok = os.environ["CLOUDFLARE_ACCOUNT_ID"], os.environ["CLOUDFLARE_API_TOKEN"]
URL = f"https://api.cloudflare.com/client/v4/accounts/{acct}/workers/observability/telemetry/query"
H = {"authorization": f"Bearer {tok}", "content-type": "application/json"}
ms = lambda s: int(datetime.fromisoformat(s.replace("Z", "+00:00")).timestamp() * 1000)
iso = lambda m: datetime.fromtimestamp(m / 1000, timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
PATTERNS = ["unreachable", "out of bounds", "null function", "RuntimeError", "Module terminated"]
STEP = 15 * 60_000


def window(svc, t, needle):
    f = [{"key": "$metadata.service", "operation": "eq", "type": "string", "value": svc}]
    body = {"queryId": "traps", "timeframe": {"from": t, "to": t + STEP}, "view": "events", "limit": 2000,
            "parameters": {"filters": f, "needle": {"value": needle, "isRegex": False, "matchCase": True}, "limit": 2000}}
    for i in range(5):
        try:
            req = urllib.request.Request(URL, data=json.dumps(body).encode(), method="POST", headers=H)
            return json.load(urllib.request.urlopen(req, timeout=120))["result"].get("events", {}).get("events", [])
        except Exception as e:
            print("retry", i, e, file=sys.stderr)
            time.sleep(3 + 3 * i)
    return None


def main():
    prefix, a, b = sys.argv[1], ms(sys.argv[2]), ms(sys.argv[3])
    counts, first, unread = collections.Counter(), {}, []
    for svc in [f"{prefix}-edge"] + [f"{prefix}-site-{s}" for s in "abc"]:
        t = a
        while t < b:
            for p in PATTERNS:
                ev = window(svc, t, p)
                if ev is None:
                    unread.append(f"{svc} {iso(t)} {p}")
                    continue
                for e in ev:
                    if p not in json.dumps(e):
                        continue
                    k = f"{svc} {p}"
                    counts[k] += 1
                    first.setdefault(k, {"at": iso(e["timestamp"]), "text": json.dumps(e.get("source") or "")[:200]})
            t += STEP
    print(json.dumps({"from": iso(a), "to": iso(b), "traps": sum(counts.values()), "counts": dict(sorted(counts.items())),
                      "first": first, "unread": unread}, indent=1))
    sys.exit(2 if unread else 1 if counts else 0)


main()
