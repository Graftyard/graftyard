#!/usr/bin/env python3
"""F334's read split (`tests/m7/results/f334-front-plan.md`, "Where the 477 ms goes"): a calibration row's dependency
reads split into what each clock can measure alone, from `entrypoll.mjs`'s pull (ENTRY, gzip or plain) and the load's
start (`cal.jsonl`'s `start` line, whose `at` plus 30 s is the load's t0). $0: it reads files.

  readsplit.py ENTRY CAL_LINES [SECONDS=90]

For the reads posted while idle (the 10 minutes before the load) and under load, all reads and each batch's first:
- `arrive`, the callee's handler start less the leader's `posted`: two machines' clocks, as `entrytrace.py` prints it;
- `rtt`, `posted` to `answered`, on the leader's clock alone; `callee`, handler start to reply, on the callee's alone;
- `offset`, ((arrive) - (answered - reply)) / 2, the leader's clock behind the callee's if both legs take the same
  time, and `oneWay`, (rtt - callee) / 2, one leg's time on that assumption.
An `offset` that rises from idle to load on the same callees is the leader's clock trailing real time under load
(Workers' `Date.now()` is the time of the isolate's last I/O and does not move while a turn runs), not transit.
"""
import collections
import datetime
import gzip
import json
import sys


def opener(path):
    return gzip.open(path, "rt") if path.endswith(".gz") else open(path)


def pct(xs, p):
    xs = sorted(xs)
    return xs[min(len(xs) - 1, int(p * len(xs)))] if xs else None


def main():
    entry, cal = sys.argv[1], sys.argv[2]
    seconds = float(sys.argv[3]) if len(sys.argv) > 3 else 90
    start = next(json.loads(line) for line in opener(cal) if '"start"' in line)
    t0 = datetime.datetime.fromisoformat(start["at"].replace("Z", "+00:00")).timestamp() * 1000 + 30_000
    windows = {"idle": (t0 - 600_000, t0 - 5_000), "load": (t0, t0 + seconds * 1000)}
    seen, reads = set(), {k: [] for k in windows}
    for line in opener(entry):
        d = json.loads(line)
        for r in d.get("deps") or []:
            if (d["site"], r["seq"]) in seen:
                continue
            seen.add((d["site"], r["seq"]))
            for x in r["reads"]:
                at = x.get("at")
                if "posted" not in x or not (isinstance(at, list) and len(at) == 3):
                    continue
                for k, (lo, hi) in windows.items():
                    if lo <= x["posted"] <= hi:
                        reads[k].append(dict(x, site=d["site"], index=r["index"]))
    for k, rs in reads.items():
        by = collections.defaultdict(list)
        for x in rs:
            by[(x["site"], x["index"], x["want"])].append(x)
        first = [min(v, key=lambda r: (r["posted"], r.get("k", 0))) for v in by.values()]
        for name, xs in (("all", rs), ("first", first)):
            arrive = [x["at"][0] - x["posted"] for x in xs]
            rtt = [x["answered"] - x["posted"] for x in xs]
            callee = [x["at"][2] - x["at"][0] for x in xs]
            offset = [((x["at"][0] - x["posted"]) - (x["answered"] - x["at"][2])) / 2 for x in xs]
            one = [(a - c) / 2 for a, c in zip(rtt, callee)]
            q = lambda v: {"p50": pct(v, 0.5), "p90": pct(v, 0.9)}
            print(json.dumps({"window": k, "reads": name, "n": len(xs), "arrive": q(arrive), "rtt": q(rtt),
                              "callee": q(callee), "offset": q(offset), "oneWay": q(one)}))
        kinds = collections.defaultdict(list)
        for x in rs:
            kinds[x["chain"].split(":")[0]].append(((x["at"][0] - x["posted"]) - (x["answered"] - x["at"][2])) / 2)
        by_k = collections.defaultdict(list)
        for x in rs:
            by_k[x.get("k")].append(x["answered"] - x["posted"])
        print(json.dumps({"window": k, "offsetByKind": {c: pct(v, 0.5) for c, v in sorted(kinds.items())},
                          "rttByIssueOrder": {n: pct(by_k[n], 0.5) for n in (1, 2, 5, 10, 20, 30) if by_k[n]}}))


if __name__ == "__main__":
    main()
