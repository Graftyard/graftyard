#!/usr/bin/env python3
"""do_hours.py PREFIX FROM TO -> per hour, per site-script namespace matching PREFIX: DO activeTime (s), rows written, rows read, requests."""
import collections, json, os, sys, urllib.request
acct, tok = os.environ["CLOUDFLARE_ACCOUNT_ID"], os.environ["CLOUDFLARE_API_TOKEN"]
H = {"authorization": f"Bearer {tok}", "content-type": "application/json"}
pre, a, b = sys.argv[1], sys.argv[2], sys.argv[3]
def get(path):
    url = f"https://api.cloudflare.com/client/v4/accounts/{acct}/{path}"
    return json.load(urllib.request.urlopen(urllib.request.Request(url, headers=H), timeout=60))["result"]
ns = {n["id"]: (n.get("script") or "?", n.get("class") or n.get("name") or "?") for n in get("workers/durable_objects/namespaces?per_page=1000")}
want = {k: v for k, v in ns.items() if v[0].startswith(pre)}
q = """query($a: String!, $s: Time!, $e: Time!, $n: [String!]) { viewer { accounts(filter: {accountTag: $a}) {
  p: durableObjectsPeriodicGroups(limit: 10000, filter: {datetimeHour_geq: $s, datetimeHour_lt: $e, namespaceId_in: $n}) {
    sum { rowsWritten rowsRead activeTime } dimensions { namespaceId datetimeHour } } } } }"""
body = {"query": q, "variables": {"a": acct, "s": a, "e": b, "n": list(want)}}
v = json.load(urllib.request.urlopen(urllib.request.Request("https://api.cloudflare.com/client/v4/graphql", data=json.dumps(body).encode(), headers=H), timeout=120))
if v.get("errors"):
    print(json.dumps(v["errors"])[:1500]); sys.exit(1)
rows = v["data"]["viewer"]["accounts"][0]["p"]
out = collections.defaultdict(dict)
for r in rows:
    d, s = r["dimensions"], r["sum"]
    name = "/".join(want[d["namespaceId"]])
    out[d["datetimeHour"]][name] = {"active_s": round(s["activeTime"] / 1e6, 1), "w": s["rowsWritten"], "r": s["rowsRead"]}
for h in sorted(out):
    print(h, json.dumps(dict(sorted(out[h].items()))))
