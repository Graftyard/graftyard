#!/usr/bin/env python3
"""The BF-87 vault rerun's view of its vault Worker (`tests/m7/results/bf87-vault-rerun-plan.md`, clauses 1 and 2), from
the vault account's Workers Logs: every invocation's outcome, CPU and wall time, and every pass line, in a window.

    bf87vlog.py <script> <minutes back> <out.jsonl>

Writes one line per event ({t, outcome, cpu, wall, msg}) and prints a summary: outcomes counted, the first and last
`exceededCpu` or `exception`, and the last pass line. Exits 1 when any invocation ended `exceededCpu` or `exception`.
Needs CLOUDFLARE_VAULT_ACCOUNT_ID and CLOUDFLARE_VAULT_API_TOKEN; the token goes only into a header.
"""
import collections
import json
import os
import sys
import time
import urllib.request

script, back, out = sys.argv[1], int(sys.argv[2]), sys.argv[3]
acct, token = os.environ["CLOUDFLARE_VAULT_ACCOUNT_ID"], os.environ["CLOUDFLARE_VAULT_API_TOKEN"]
url = f"https://api.cloudflare.com/client/v4/accounts/{acct}/workers/observability/telemetry/query"


def query(a, b):
    body = {"queryId": "bf87v-vlog", "timeframe": {"from": a, "to": b}, "view": "events", "limit": 1000,
            "parameters": {"filters": [{"key": "$workers.scriptName", "operation": "eq", "type": "string",
                                        "value": script}], "limit": 1000}}
    req = urllib.request.Request(url, data=json.dumps(body).encode(), method="POST",
                                 headers={"Authorization": f"Bearer {token}", "Content-Type": "application/json"})
    return json.load(urllib.request.urlopen(req, timeout=120))["result"]["events"]["events"]


now = int(time.time() * 1000)
a, rows, step = now - back * 60_000, [], 10 * 60_000
while a < now:
    b = min(now, a + step)
    ev = query(a, b)
    if len(ev) >= 1000 and step > 60_000:
        step //= 2
        continue
    for x in ev:
        w = x.get("$workers") or {}
        m = x.get("$metadata") or {}
        rows.append({"t": time.strftime("%H:%M:%S", time.gmtime(x["timestamp"] / 1000)), "ts": x["timestamp"],
                     "outcome": w.get("outcome"), "cpu": w.get("cpuTimeMs"), "wall": w.get("wallTimeMs"),
                     "msg": (m.get("message") or "")[:600]})
    a = b
rows.sort(key=lambda r: r["ts"])
with open(out, "w") as f:
    for r in rows:
        f.write(json.dumps(r) + "\n")
outcomes = collections.Counter(r["outcome"] for r in rows if r["outcome"])
bad = [r for r in rows if r["outcome"] in ("exceededCpu", "exception")]
passes = [r for r in rows if r["msg"].startswith("vault pass")]
# `vault-copy-cron`: the copy invocation's lines say `kind=copy`, the feed's `kind=feed`; the copy lines are the passes
# the try rule counts.
copy = [r for r in passes if " kind=copy " in r["msg"]]
print(json.dumps({"events": len(rows), "outcomes": outcomes, "bad": len(bad),
                  "first_bad": bad[0]["t"] if bad else None, "last_bad": bad[-1]["t"] if bad else None,
                  "max_cpu": max((r["cpu"] or 0 for r in rows), default=0),
                  "passes": len(passes), "copy_passes": len(copy), "last_pass": passes[-1]["msg"] if passes else None,
                  "last_copy_pass": copy[-1]["msg"] if copy else None,
                  "errors": [r["msg"][:200] for r in rows if "failed" in r["msg"]][-3:]}))
sys.exit(1 if bad else 0)
