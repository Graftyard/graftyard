#!/usr/bin/env python3
"""R47's row 4 (`tests/m7/hosted/bm7sh.sh`, BM7SH_ROW=4): one install's log lines that contain any of TERMS, from
Workers Logs (read only), for every script whose name starts with PREFIX-, in 10-minute windows. Prints one JSON line
per term: how many lines, and each distinct message (digits folded, so a repeat with another id counts once) with its
count and its first and last time. The row stops on any `PAGE ` line; `ALARM ` lines are the starved commits and the
gates' unversioned answers; `graft-ops gate` lines are each gate read and its verdict. Needs CLOUDFLARE_ACCOUNT_ID and
CLOUDFLARE_API_TOKEN (sent as a header only).

  logs.py PREFIX FROM_ISO TO_ISO TERM...
"""
import collections, json, os, re, sys, time, urllib.request
from datetime import datetime, timezone

acct, tok = os.environ["CLOUDFLARE_ACCOUNT_ID"], os.environ["CLOUDFLARE_API_TOKEN"]
URL = f"https://api.cloudflare.com/client/v4/accounts/{acct}/workers/observability/telemetry/query"
H = {"authorization": f"Bearer {tok}", "content-type": "application/json"}
ms = lambda s: int(datetime.fromisoformat(s.replace("Z", "+00:00")).timestamp() * 1000)
iso = lambda m: datetime.fromtimestamp(m / 1000, timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
WINDOW = 600_000


def query(prefix, term, a, b):
    body = {"queryId": "r47row4", "timeframe": {"from": a, "to": b}, "view": "events", "limit": 2000,
            "parameters": {"limit": 2000, "filters": [
                {"key": "$metadata.service", "operation": "starts_with", "type": "string", "value": f"{prefix}-"},
                {"key": "$metadata.message", "operation": "includes", "type": "string", "value": term}]}}
    for i in range(5):
        try:
            req = urllib.request.Request(URL, data=json.dumps(body).encode(), method="POST", headers=H)
            return json.load(urllib.request.urlopen(req, timeout=120))["result"].get("events", {}).get("events", [])
        except Exception as e:
            print(f"retry {i}: {e}", file=sys.stderr)
            time.sleep(3 + 3 * i)
    raise SystemExit(f"the logs query failed ({term})")


def main():
    prefix, a, b, terms = sys.argv[1], ms(sys.argv[2]), ms(sys.argv[3]), sys.argv[4:]
    for term in terms:
        seen, by = set(), collections.OrderedDict()
        t = a
        while t < b:
            for e in query(prefix, term, t, min(b, t + WINDOW)):
                meta = e.get("$metadata") or {}
                msg = (meta.get("message") or "").strip()
                key = (e["timestamp"], msg)
                if term not in msg or key in seen:
                    continue
                seen.add(key)
                svc = meta.get("service") or "?"
                fold = f"{svc}: " + re.sub(r"\d+", "#", msg)[:300]
                d = by.setdefault(fold, {"count": 0, "first": e["timestamp"], "last": e["timestamp"],
                                         "example": f"{svc}: {msg[:400]}"})
                d["count"] += 1
                d["first"], d["last"] = min(d["first"], e["timestamp"]), max(d["last"], e["timestamp"])
            t += WINDOW
        lines = sorted(by.values(), key=lambda d: d["first"])
        print(json.dumps({"term": term, "lines": sum(d["count"] for d in lines), "distinct": [
            {"count": d["count"], "first": iso(d["first"]), "last": iso(d["last"]), "example": d["example"]}
            for d in lines]}))


if __name__ == "__main__":
    main()
