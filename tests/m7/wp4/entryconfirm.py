#!/usr/bin/env python3
"""BF-62's rerun (`tests/m7/results/f334-front-plan.md`, "The BF-62 full-size rerun"): does a bigger entry trip
`Confirm`? From `entrypoll.mjs`'s pulls (kinds 35 and 36), each leader `Events` entry's storage confirm against its
size, and every `STEP_DOWN` trip with the confirms before it. $0: it reads a file.

  entryconfirm.py POLL.jsonl [FROM_MS TO_MS]

POLL.jsonl is `entrypoll.mjs`'s output or the load's `entry-confirms.jsonl` (`load/drive.mjs`), one decoded row a line.

Kind 35 (`Trace::EntryConfirm`), one per entry: `peer` the entries in its transaction, `batch` the entry's commands
(low 16 bits) and bytes (the rest), `index` the entry, `ms` its transaction's start to `sync()`'s end, which
`STEP_DOWN`'s confirm rule judges (500 ms p99 with 6 slow). Kind 36 (`Trace::StepDown`): `peer` the transfer target
(255 none), `batch` the cause (1 CommitErrors, 2 Confirm, 3 LoopLag), `index` Confirm's p99 and `ms` its slow count.

Prints one JSON line: the confirm's p50 and p99 by entry size (bytes and commands) and by entries a transaction, the
Spearman rank correlation of size with confirm, and each trip with the p50 confirm and entry size of the 10 s before
it on the same member.
"""
import json
import sys

SIZES = [(0, 10_000), (10_000, 50_000), (50_000, 100_000), (100_000, 300_000), (300_000, 1 << 40)]
COMMANDS = [(0, 2), (2, 5), (5, 10), (10, 20), (20, 1 << 20)]
WHY = {1: "CommitErrors", 2: "Confirm", 3: "LoopLag"}


def load(path, lo, hi):
    """Each site's kind-35 rows as dicts, deduped by (site, index), and its kind-36 rows, in time order."""
    entries, trips = {}, {}
    for line in open(path):
        d = json.loads(line)
        if "confirmMs" in d or "stepDown" in d:  # `drive.mjs`'s entry-confirms.jsonl, one row a line
            if not lo <= d["at"] <= hi:
                continue
            if "confirmMs" in d:
                entries[(d["site"], d["entry"])] = {"site": d["site"], "at": d["at"], "index": d["entry"],
                                                    "inTx": d["inTx"], "commands": d["commands"],
                                                    "bytes": d["bytes"], "ms": d["confirmMs"]}
            else:
                trips[(d["site"], d["at"])] = {"site": d["site"], "at": d["at"], "why": d["stepDown"],
                                               "to": d["to"], "p99": d["p99"], "slow": d["slow"]}
            continue
        for r in d.get("trace") or []:
            at, kind, peer, batch, index, ms = (int(x) for x in r)
            if not lo <= at <= hi:
                continue
            if kind == 35:
                entries[(d["site"], index)] = {"site": d["site"], "at": at, "index": index, "inTx": peer,
                                               "commands": batch & 0xFFFF, "bytes": batch >> 16, "ms": ms}
            elif kind == 36:
                trips[(d["site"], at)] = {"site": d["site"], "at": at, "why": WHY.get(batch, batch),
                                          "to": None if peer == 255 else peer, "p99": index, "slow": ms}
    return sorted(entries.values(), key=lambda e: e["at"]), sorted(trips.values(), key=lambda t: t["at"])


def pct(xs, p):
    xs = sorted(xs)
    return xs[min(len(xs) - 1, int(p * len(xs)))] if xs else None


def ranks(xs):
    order = sorted(range(len(xs)), key=lambda i: xs[i])
    r = [0.0] * len(xs)
    i = 0
    while i < len(order):
        j = i
        while j + 1 < len(order) and xs[order[j + 1]] == xs[order[i]]:
            j += 1
        for k in range(i, j + 1):
            r[order[k]] = (i + j) / 2
        i = j + 1
    return r


def spearman(xs, ys):
    if len(xs) < 3:
        return None
    a, b = ranks(xs), ranks(ys)
    ma, mb = sum(a) / len(a), sum(b) / len(b)
    num = sum((x - ma) * (y - mb) for x, y in zip(a, b))
    den = (sum((x - ma) ** 2 for x in a) * sum((y - mb) ** 2 for y in b)) ** 0.5
    return round(num / den, 3) if den else None


def by(entries, key, bounds):
    out = {}
    for lo, hi in bounds:
        ms = [e["ms"] for e in entries if lo <= e[key] < hi]
        if ms:
            out[f"{lo}-{hi if hi < 1 << 20 else 'max'}"] = {"n": len(ms), "p50": pct(ms, 0.5), "p99": pct(ms, 0.99),
                                                             "over500": sum(m > 500 for m in ms)}
    return out


def main(argv):
    lo, hi = (int(argv[1]), int(argv[2])) if len(argv) > 2 else (0, 1 << 62)
    entries, trips = load(argv[0], lo, hi)
    for t in trips:
        before = [e for e in entries if e["site"] == t["site"] and t["at"] - 10_000 <= e["at"] <= t["at"]]
        t["before"] = {"entries": len(before), "confirmP50": pct([e["ms"] for e in before], 0.5),
                       "bytesP50": pct([e["bytes"] for e in before], 0.5)}
    print(json.dumps({
        "entries": len(entries),
        "confirmP50": pct([e["ms"] for e in entries], 0.5), "confirmP99": pct([e["ms"] for e in entries], 0.99),
        "byBytes": by(entries, "bytes", SIZES), "byCommands": by(entries, "commands", COMMANDS),
        "byEntriesInTx": by(entries, "inTx", [(1, 2), (2, 4), (4, 8), (8, 1 << 20)]),
        "rankBytesConfirm": spearman([e["bytes"] for e in entries], [e["ms"] for e in entries]),
        "rankCommandsConfirm": spearman([e["commands"] for e in entries], [e["ms"] for e in entries]),
        "trips": trips,
    }))


if __name__ == "__main__":
    main(sys.argv[1:])
