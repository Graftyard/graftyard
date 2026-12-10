#!/usr/bin/env python3
"""R47 row 4's Workflows day (attempt 5, the lead's (b)): each `graft-ops gate workflows` probe read from Workers Logs,
joined with the deployment that held then (`workflows-deps.log`, written by `bm7sh.sh roll4` once a minute, or the
`created_on` of the R0 deployment in `ops.log` before it). Prints one JSON line per read: its time, N+1, the versions
that answered, whether every answer named N+1 (the override reached N+1 through the service binding), the deployment's
split, and the read's seconds since that deployment's `created_on`, which measures `OVERRIDE_SETTLE`. Needs
CLOUDFLARE_ACCOUNT_ID and CLOUDFLARE_API_TOKEN (sent as a header only).

  probes.py PREFIX FROM_ISO TO_ISO RAW_DIR
"""
import json, os, re, sys

sys.path.insert(0, os.path.dirname(__file__))
import logs  # noqa: E402

prefix, a, b, raw = sys.argv[1:5]
ms = logs.ms

deps = []
dl = os.path.join(raw, "workflows-deps.log")
for line in open(dl) if os.path.exists(dl) else []:
    t, _, js = line.partition(" ")
    try:
        d = json.loads(js)
    except ValueError:
        continue
    deps.append((ms(t), d))
for line in open(os.path.join(raw, "ops.log")) if os.path.exists(os.path.join(raw, "ops.log")) else []:
    if '"script":"' in line and "-workflows" in line:
        d = json.loads(line[line.index("{"):])
        deps.insert(0, (ms(d["created_on"]), d))

reads = []
t = ms(a)
while t < ms(b):
    for e in logs.query(prefix, "graft-ops gate workflows: probes", t, min(ms(b), t + logs.WINDOW)):
        msg = (e.get("$metadata") or {}).get("message") or ""
        if "probes of N+1" in msg:
            reads.append((e["timestamp"], msg))
    t += logs.WINDOW
for ts, msg in sorted(set(reads)):
    n1 = re.search(r"probes of N\+1 ([0-9a-f-]{36})", msg).group(1)
    answered = re.findall(r'version\\?":\\?"([0-9a-f-]{36})', msg)
    verdict = msg.rsplit("-> ", 1)[-1]
    held = [d for (seen, d) in deps if seen <= ts]
    d = held[-1] if held else None
    since = round((ts - ms(d["created_on"])) / 1000) if d and d.get("created_on") else None
    print(json.dumps({"at": logs.iso(ts), "n1": n1[:8], "answered": sorted({v[:8] for v in answered}),
                      "reached_n1": bool(answered) and all(v == n1 for v in answered), "verdict": verdict.split("(")[0],
                      "deployment": d and d.get("versions"), "s_since_deploy": since}))
