#!/usr/bin/env python3
"""BF-87's read of what the archive wrote (tests/m7/results/bf87-plan.md, step 2): every `archive/repo:<id>/` object's
header format and whether buckets a and b hold the same bytes, and every `inline/repo:<id>/` object against the inline
pack the leader's stored log named at that index (`/_bed/log`, saved by the caller to LOG.json). Install account's token
in a header only; prints keys, formats, sizes and verdicts.

    python3 tests/m7/wp15/bf87objs.py 65560 LOG.json
"""
import base64
import json
import os
import sys
import urllib.parse
import urllib.request

ACCT, TOK = os.environ["CLOUDFLARE_ACCOUNT_ID"], os.environ["CLOUDFLARE_API_TOKEN"]
API = f"https://api.cloudflare.com/client/v4/accounts/{ACCT}/r2/buckets"


def req(path):
    r = urllib.request.Request(API + path, headers={"authorization": f"Bearer {TOK}"})
    return urllib.request.urlopen(r, timeout=120).read()


def keys(bucket, prefix):
    q = urllib.parse.urlencode({"prefix": prefix, "per_page": 1000})
    return [o["key"] for o in json.loads(req(f"/{bucket}/objects?{q}"))["result"]]


def get(bucket, key):
    return req(f"/{bucket}/objects/{urllib.parse.quote(key, safe='')}")


repo, log_path = sys.argv[1], sys.argv[2]
chain = f"repo:{repo}"
a, b = "graft-m2b-site-a-packs", "graft-m2b-site-b-packs"
for k in keys(a, f"archive/{chain}/"):
    x, y = get(a, k), get(b, k)
    print(json.dumps({"archive": k.split("/")[-1][:41], "format": int.from_bytes(x[8:10], "big"), "bytes": len(x),
                      "b_same": x == y}))
packs = {e["index"]: base64.b64decode(e["packs"][0]["inline"]) for e in json.load(open(log_path))
         if e.get("packs") and "inline" in e["packs"][0]}
same = 0
ks = keys(a, f"inline/{chain}/")
for k in ks:
    i = int(k.split("/")[-1].split("-")[0])
    ok = [get(bk, k) == packs.get(i) for bk in (a, b)]
    same += all(ok)
    print(json.dumps({"inline": k.split("/")[-1], "bytes": len(packs.get(i, b"")), "a": ok[0], "b": ok[1]}))
print(json.dumps({"inline_keys": len(ks), "equal_to_the_log_in_a_and_b": same}))
