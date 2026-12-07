#!/usr/bin/env python3
"""F334 (the lead's ask on row (5)): one install's Durable Object usage by class and minute, and its costliest objects,
read before teardown (`run7.sh`, `logs`), because the account's metrics drop a namespace's rows once it is deleted
(row (4)'s `users` step, $1.5 over row (3), could not be split afterwards). Priced as `tests/fanout/acctcost.py` prices
it. Needs CLOUDFLARE_ACCOUNT_ID and CLOUDFLARE_API_TOKEN (sent as a header only).

  docost.py FROM_ISO TO_ISO PREFIX OUT

OUT gets one JSON line per class and minute ({min, script, class, w, r, activeS, cpuS, req, usd}), then one line per object
among the 40 costliest without requests ({object, script, class, w, r, activeS, usd}); stdout the totals by class.
"""
import collections, json, os, sys, urllib.request

acct, tok = os.environ["CLOUDFLARE_ACCOUNT_ID"], os.environ["CLOUDFLARE_API_TOKEN"]
H = {"authorization": f"Bearer {tok}", "content-type": "application/json"}
a, b, pre, out = sys.argv[1:5]


def get(path):
    url = f"https://api.cloudflare.com/client/v4/accounts/{acct}/{path}"
    return json.load(urllib.request.urlopen(urllib.request.Request(url, headers=H), timeout=60))["result"]


def gql(dims, table="durableObjectsPeriodicGroups", sums="rowsWritten rowsRead activeTime cpuTime"):
    q = """query($a: String!, $s: Time!, $e: Time!, $n: [String!]) { viewer { accounts(filter: {accountTag: $a}) {
  p: %s(limit: 10000, filter: {datetime_geq: $s, datetime_lt: $e, namespaceId_in: $n}) {
    sum { %s } dimensions { namespaceId %s } } } } }""" % (table, sums, dims)
    v = json.load(urllib.request.urlopen(urllib.request.Request("https://api.cloudflare.com/client/v4/graphql",
        data=json.dumps({"query": q, "variables": {"a": acct, "s": a, "e": b, "n": list(ns)}}).encode(), headers=H), timeout=120))
    if v.get("errors"):
        sys.exit(json.dumps(v["errors"])[:800])
    return v["data"]["viewer"]["accounts"][0]["p"]


def usd(s):
    return s["rowsWritten"] / 1e6 + s["rowsRead"] / 1e9 + s["activeTime"] / 1e6 * 0.125 * 15 / 1e6


ns = {n["id"]: (n["script"], n.get("class") or "?") for n in get("workers/durable_objects/namespaces?per_page=1000")
      if (n.get("script") or "").startswith(pre)}
tot = collections.Counter()
req = collections.Counter()
for x in gql("datetimeMinute", "durableObjectsInvocationsAdaptiveGroups", "requests"):
    req[(x["dimensions"]["datetimeMinute"], x["dimensions"]["namespaceId"])] += x["sum"]["requests"]
with open(out, "w") as f:
    for x in sorted(gql("datetimeMinute"), key=lambda x: x["dimensions"]["datetimeMinute"]):
        s, (script, cls) = x["sum"], ns[x["dimensions"]["namespaceId"]]
        n = req[(x["dimensions"]["datetimeMinute"], x["dimensions"]["namespaceId"])]
        u = usd(s) + n * 0.15 / 1e6
        tot[(script, cls)] += u
        f.write(json.dumps({"min": x["dimensions"]["datetimeMinute"][11:16], "script": script, "class": cls,
                            "w": s["rowsWritten"], "r": s["rowsRead"], "activeS": round(s["activeTime"] / 1e6, 1),
                            "cpuS": round(s["cpuTime"] / 1e6, 2), "req": n, "usd": round(u, 4)}) + "\n")
    objs = gql("objectId")
    for x in sorted(objs, key=lambda x: -usd(x["sum"]))[:40]:
        s, (script, cls) = x["sum"], ns[x["dimensions"]["namespaceId"]]
        f.write(json.dumps({"object": x["dimensions"]["objectId"][:16], "script": script, "class": cls,
                            "w": s["rowsWritten"], "r": s["rowsRead"], "activeS": round(s["activeTime"] / 1e6, 1),
                            "usd": round(usd(s), 4)}) + "\n")
for (script, cls), x in tot.most_common():
    print(f"{script:24} {cls:16} ${x:.3f}")
print(f"total ${sum(tot.values()):.3f} over {len(ns)} namespaces")
