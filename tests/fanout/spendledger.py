#!/usr/bin/env python3
"""The spend a teardown would hide. Once a test install's scripts, Durable Object namespaces and container applications
are deleted, the account's GraphQL meter stops returning their rows, for the past as well: after graft-m8scale's Part 1
teardown, acctcost.py read the account's day as $4.16 against $15.74 an hour before (`tests/m8/results/m8-wp6-part1.md`).
So `down` keeps the install's spend, read while the meter still named it, in the R2 bucket BUCKET, one object per row:

    python3 tests/fanout/spendledger.py put PREFIX SPEND_JSONL

SPEND_JSONL is a chain's `row/spend.jsonl`: acctcost.py's first lines with PREFIX, each the prefix's spend from the
row's start to its `to`. The object holds that spend per UTC hour, the increase between readings spread evenly between
them, under `spend/<start>/<prefix>.json`. acctcost.py adds it back (`added`), so `costok.sh` and run7.sh's ACCT_STOP
see a torn-down install's spend for the rest of its day.

    python3 tests/fanout/spendledger.py show FROM_ISO TO_ISO

prints each record's dollars in the window, before the live meter's share is taken off. Account and token from the
environment; the R2 calls go through the account API with the same token."""
import datetime
import json
import os
import sys
import urllib.request

BUCKET = "graftyard-spend-ledger"
HOUR = 3600


def ts(iso):
    return datetime.datetime.fromisoformat(iso.replace("Z", "+00:00")).timestamp()


def iso(t):
    return datetime.datetime.fromtimestamp(t, datetime.UTC).strftime("%Y-%m-%dT%H:%M:%SZ")


def _api(path, method="GET", body=None):
    acct, tok = os.environ["CLOUDFLARE_ACCOUNT_ID"], os.environ["CLOUDFLARE_API_TOKEN"]
    req = urllib.request.Request(f"https://api.cloudflare.com/client/v4/accounts/{acct}/r2/buckets/{BUCKET}/{path}",
                                 data=body, method=method,
                                 headers={"authorization": f"Bearer {tok}", "content-type": "application/json"})
    with urllib.request.urlopen(req, timeout=30) as r:
        return r.read()


def hourly(readings):
    """Cumulative readings `[(t, usd)]` from one start (the first at 0), oldest first, to `{hour_start_iso: usd}`."""
    out = {}
    (pt, pu), rest = readings[0], readings[1:]
    for t, u in rest:
        if t <= pt:
            continue
        d, a = max(0.0, u - pu), pt
        while a < t:
            b = min(t, (a // HOUR + 1) * HOUR)
            h = iso(a // HOUR * HOUR)
            out[h] = out.get(h, 0.0) + d * (b - a) / (t - pt)
            a = b
        pt, pu = t, max(pu, u)
    return {h: round(x, 4) for h, x in sorted(out.items())}


def put(prefix, path):
    rows = [json.loads(l) for l in open(path) if l.lstrip().startswith("{")]
    rows = [r for r in rows if r.get("prefix") == prefix and "prefix_usd" in r]
    if not rows:
        sys.exit(f"no reading for {prefix} in {path}")
    start = rows[0]["from"]
    rows = [r for r in rows if r["from"] == start]
    rec = {"prefix": prefix, "from": start, "to": rows[-1]["to"], "usd": rows[-1]["prefix_usd"],
           "hours": hourly([(ts(start), 0.0)] + [(ts(r["to"]), r["prefix_usd"]) for r in rows])}
    key = f"spend/{start}/{prefix}.json"
    _api(f"objects/{key}", "PUT", json.dumps(rec).encode())
    print(f"ledger {key}: ${rec['usd']} over {len(rec['hours'])} hours")


def records(a, b):
    """Every record whose span overlaps [a, b]: listed by start date, from two days before a to b."""
    out, day = [], datetime.date.fromisoformat(a[:10]) - datetime.timedelta(days=2)
    while day.isoformat() <= b[:10]:
        for o in json.loads(_api(f"objects?prefix=spend/{day.isoformat()}&per_page=1000"))["result"] or []:
            r = json.loads(_api(f"objects/{o['key']}"))
            if r["from"] < b and r["to"] > a:
                out.append(r)
        day += datetime.timedelta(days=1)
    return out


def in_window(rec, a, b):
    """The record's dollars within [a, b], partial hours prorated."""
    ta, tb = ts(a), ts(b)
    return sum(u * max(0.0, min(tb, ts(h) + HOUR) - max(ta, ts(h))) / HOUR for h, u in rec["hours"].items())


def added(a, b, live):
    """What the ledger adds to a meter read of [a, b], by prefix: each record's dollars in the window less what the live
    meter still names under its prefix (`live(prefix)`), never below 0. While the install exists the meter names its
    spend and this adds about 0; once it is deleted, nearly all of it."""
    by = {}
    for r in records(a, b):
        by[r["prefix"]] = by.get(r["prefix"], 0.0) + in_window(r, a, b)
    return {p: round(max(0.0, x - live(p)), 4) for p, x in by.items()}


if __name__ == "__main__":
    if sys.argv[1:2] == ["put"] and len(sys.argv) == 4:
        put(sys.argv[2], sys.argv[3])
    elif sys.argv[1:2] == ["show"] and len(sys.argv) == 4:
        print(json.dumps({r["prefix"]: round(in_window(r, sys.argv[2], sys.argv[3]), 2) for r in records(sys.argv[2], sys.argv[3])}))
    else:
        sys.exit(__doc__)
