#!/usr/bin/env python3
"""The first git cache shard's `/validate` wall time per calibration step (the lead's ask for the fourth row, 2026-12-07).

  python3 tests/m7/wp4/valsteps.py SAMPLES.json.gz CAL.jsonl LOGDIR

SAMPLES is the client's `cal-samples.json.gz`, CAL its `cal.jsonl` (for the steps), LOGDIR the row's saved Workers Logs
(`run7.sh logs`: `validate-site-{a,b,c}.jsonl`, the /validate events alone, 2,000 a 10 s query). The load's start is the first command sample; step i runs from there plus the
earlier steps' seconds, and an event after the last step's end is `tail`. A first try is a `/validate` with `wait=15`
(the edge's first site; the hedge's later tries carry `wait=60`). Prints, per step, the first tries' count, wall p50 and
p99, statuses, and which site took them, then each site's first tries, then the later tries. A 10 s window that returned 2,000 events was
capped, so its counts are a sample; `logs.py` reports `capped`.
"""
import collections
import gzip
import json
import sys
import urllib.parse


def pct(v, q):
    return v[min(len(v) - 1, int(q * len(v)))] if v else None


def main(samples, cal, logdir):
    t0 = min(t for t, k, *_ in json.load(gzip.open(samples)) if k.startswith("cmd:"))
    steps = next(json.loads(l)["start"]["steps"] for l in open(cal) if '"start"' in l)
    edges, at = [], t0
    for rate, secs in steps:
        edges.append((f"{rate}/s", at, at + secs * 1000))
        at += secs * 1000
    def step_of(ts):
        if ts < t0:
            return None
        return next((name for name, a, b in edges if a <= ts < b), "tail")
    rows = collections.defaultdict(lambda: {"wall": [], "codes": collections.Counter(), "sites": collections.Counter()})
    for site in "abc":
        for line in open(f"{logdir}/validate-site-{site}.jsonl"):
            if "shard/validate" not in line:
                continue
            d = json.loads(line)
            w = d["$workers"]
            url = w.get("event", {}).get("request", {}).get("url", "")
            if "/validate" not in url:
                continue
            s = step_of(d["timestamp"])
            if s is None:
                continue
            q = dict(urllib.parse.parse_qsl(urllib.parse.urlsplit(url).query))
            kind = "first" if q.get("wait") == "15" else "later"
            for r in (rows[(s, kind)], rows[(s, f"{kind} on {site}")]):
                r["wall"].append(w.get("wallTimeMs", 0))
                r["codes"][str(w.get("event", {}).get("response", {}).get("status") or w.get("outcome"))] += 1
                r["sites"][site] += 1
    print(f"load start {t0} ms; steps {steps}")
    print("| Step | Tries | n (sample) | Wall p50 ms | Wall p99 ms | Statuses | Sites |")
    print("|---|---|---|---|---|---|---|")
    for kind in ("first", "first on a", "first on b", "first on c", "later"):
        for name in [e[0] for e in edges] + ["tail"]:
            r = rows.get((name, kind))
            if not r:
                continue
            v = sorted(r["wall"])
            print(f"| {name} | {kind} | {len(v)} | {pct(v, 0.5)} | {pct(v, 0.99)} | {dict(r['codes'])} | {dict(r['sites'])} |")


if __name__ == "__main__":
    if len(sys.argv) != 4:
        sys.exit(__doc__)
    main(*sys.argv[1:])
