#!/usr/bin/env python3
"""wlogs.py PREFIX FROM TO [STEP_MS] -> step 3's Workers Logs reads on graft-m3f, read only (M8-WP2).

Per site script and step window: Member invocations (wakes: distinct `durableObjectId`s with any event), their summed
`cpuTimeMs`, and the export feed's queue invocations with their `wallTimeMs` (a round's duration, F341). With
`--alarms CHAIN_OBJECT_ID`, the alarm events of that one object instead: each `cpuTimeMs` (F172's archive alarm).
One JSON line per window. Token only in a header."""
import collections, json, os, sys, urllib.request
from datetime import datetime, timezone

acct, tok = os.environ["CLOUDFLARE_ACCOUNT_ID"], os.environ["CLOUDFLARE_API_TOKEN"]
URL = f"https://api.cloudflare.com/client/v4/accounts/{acct}/workers/observability/telemetry/query"
H = {"authorization": f"Bearer {tok}", "content-type": "application/json"}
ms = lambda s: int(datetime.fromisoformat(s.replace("Z", "+00:00")).timestamp() * 1000)
iso = lambda t: datetime.fromtimestamp(t / 1000, timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
args = [a for a in sys.argv[1:] if not a.startswith("--")]
alarm_obj = sys.argv[sys.argv.index("--alarms") + 1] if "--alarms" in sys.argv else None
if alarm_obj:
    args.remove(alarm_obj)
pre, a, b = args[0], ms(args[1]), ms(args[2])
step = int(args[3]) if len(args) > 3 else 600_000


def events(t0, t1, filters):
    """Every event in [t0, t1), in 2,000-event pages split by halving the window when one is full."""
    body = {"queryId": "m8s3", "timeframe": {"from": t0, "to": t1}, "view": "events", "limit": 2000,
            "parameters": {"limit": 2000, "filters": filters}}
    r = urllib.request.Request(URL, data=json.dumps(body).encode(), method="POST", headers=H)
    ev = json.load(urllib.request.urlopen(r, timeout=120))["result"].get("events", {}).get("events", [])
    if len(ev) >= 2000 and t1 - t0 > 2_000:
        m = (t0 + t1) // 2
        return events(t0, m, filters) + events(m, t1, filters)
    return ev


svc = {"key": "$metadata.service", "operation": "starts_with", "type": "string", "value": f"{pre}-site-"}
t = a
while t < b:
    e = min(b, t + step)
    if alarm_obj:
        ev = events(t, e, [svc, {"key": "$workers.durableObjectId", "operation": "eq", "type": "string", "value": alarm_obj},
                           {"key": "$workers.eventType", "operation": "eq", "type": "string", "value": "alarm"}])
        cpu = sorted(x["$workers"].get("cpuTimeMs", 0) for x in ev if x.get("$workers"))
        out = {"from": iso(t), "to": iso(e), "alarms": len(cpu), "cpu_ms": cpu[-20:],
               "p50": cpu[len(cpu) // 2] if cpu else None, "max": cpu[-1] if cpu else None}
    else:
        ev = events(t, e, [svc, {"key": "$workers.entrypoint", "operation": "eq", "type": "string", "value": "Member"}])
        objs, cpu = collections.defaultdict(set), collections.Counter()
        for x in ev:
            w = x.get("$workers") or {}
            s = w.get("scriptName", "?")[-1]
            objs[s].add(w.get("durableObjectId"))
            cpu[s] += w.get("cpuTimeMs", 0) or 0
        q = events(t, e, [svc, {"key": "$workers.eventType", "operation": "eq", "type": "string", "value": "queue"}])
        walls = sorted((x.get("$workers") or {}).get("wallTimeMs", 0) for x in q)
        out = {"from": iso(t), "to": iso(e), "member_events": len(ev),
               "woken": {s: len(v) for s, v in sorted(objs.items())}, "member_cpu_ms": dict(sorted(cpu.items())),
               "queue_rounds": len(walls), "round_wall_ms_max": walls[-1] if walls else None,
               "rounds_over_10s": sum(1 for w in walls if w > 10_000)}
    print(json.dumps(out), flush=True)
    t = e
