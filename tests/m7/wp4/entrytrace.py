#!/usr/bin/env python3
"""F334's single-entry trace (`tests/m7/results/m7-wp4-bf62.md`, "One leader's speed on BF-62's mix", step 1): where
a repository leader's dependency reads spend their time, from `entrypoll.mjs`'s pulls of each voter's test-faults
`/deps_log` and its `Cut` (29), `AppendQueued` (12) and `Applied` (4) trace rows. $0: it reads a file.

  entrytrace.py POLL.jsonl [FROM_MS TO_MS] [--entry INDEX]

Each `/deps_log` row is one entry the leader appended, `at` its append, with the reads that decided it. Each read
(`Host::read_deps`) carries its `DepsWanted` id (`want`), `k` (its place in the batch's issue order), and on the
leader's clock `emitted` (the ask), `began` (the batch's reads' start), `posted` (the turn that issued it: every post
of a batch leaves in one turn, whose clock does not move, unless a record lookup comes first) and `answered`; and
`at`, the callee's clock at its handler's start, its read's start and its reply. Per `DepsWanted` it prints one line:

- `spawn`, emitted to began; `issue`, began to the last read's `posted` (record lookups before a post);
- `arrive`, the first read's handler start less its `posted`, and `arriveSpread`, the last handler start less the
  first: one batch's posts reaching their callees spaced out, on the callees' clocks [the leader's and the callees'
  clocks are different machines' `Date.now()`, so `arrive` carries their skew; `arriveSpread` compares callees'];
- `callee` p50 and max, a read's handler start to its reply on its callee's clock (no clock between two objects);
- `back` p50, the reply on the callee's clock to the answer on the leader's (skew again);
- `answerSpread`, the first answer to the last, and `rtt` p50, `posted` to `answered`, on the leader's clock;
- `reads`, the batch's last answer less `began`; `append`, the last answer to the entry's append (`deps_log.at`);
  `commit`, the append to the leader's first `Applied` at or past the entry.

Then each against the batch's reads, as `a + perRead × reads` and r. Where the 8.7 ms a read goes: in `issue`, the
leader's own work before its posts; in `arriveSpread` with `callee` flat, the posts leaving the leader one after
another (plan (ii-a)); in `callee`, the shard leaders answering slowly (plan (ii-b)); in `answerSpread` with
`arriveSpread` and `callee` flat, the answers queuing back into the leader's isolate.
`--entry INDEX` prints that entry's timeline, each read in issue order, relative to its `emitted`.
"""
import json
import statistics
import sys


def load(path, lo, hi):
    """The leader's `/deps_log` rows (deduped by site and `seq`) and each site's `Applied` rows, by time."""
    deps, applied = {}, {}
    for line in open(path):
        d = json.loads(line)
        for r in d.get("deps") or []:
            if lo <= r["at"] <= hi:
                deps[(d["site"], r["seq"])] = dict(r, site=d["site"])
        for row in d.get("trace") or []:
            if int(row[1]) == 4:
                applied.setdefault(d["site"], set()).add((int(row[0]), int(row[4])))
    return sorted(deps.values(), key=lambda r: r["at"]), {s: sorted(v) for s, v in applied.items()}


def wants(entry):
    """One entry's reads, grouped by `DepsWanted` id, each group in post order; reads without the trace's fields
    (a build before it) are left out."""
    by = {}
    for r in entry["reads"]:
        if "posted" in r:
            by.setdefault(r["want"], []).append(r)
    return [sorted(v, key=lambda r: r.get("k", 0)) for _, v in sorted(by.items())]


def pct(xs, p):
    xs = sorted(xs)
    return xs[min(len(xs) - 1, int(p * len(xs)))] if xs else None


def stamps(r):
    """The callee's [handler start, read start, reply], or None for a read with no answer."""
    at = r.get("at")
    return at if isinstance(at, list) and len(at) == 3 else None


def split(entry, reads, applied):
    """One `DepsWanted`'s split, as the module docstring names it."""
    first = reads[0]
    answered = [r["answered"] for r in reads]
    rtt = [r["answered"] - r["posted"] for r in reads]
    got = [(r, stamps(r)) for r in reads if stamps(r)]
    arrivals = [at[0] for _, at in got]
    commit = next((t for t, i in applied.get(entry["site"], []) if i >= entry["index"] and t >= entry["at"]), None)
    return {
        "index": entry["index"], "want": first["want"], "n": len(reads),
        "hedged": sum(1 for r in reads if r.get("hedge")), "errors": sum(1 for r in reads if "error" in r),
        "spawn": first["began"] - first["emitted"], "issue": max(r["posted"] for r in reads) - first["began"],
        "arrive": min(arrivals) - first["posted"] if arrivals else None,
        "arriveSpread": max(arrivals) - min(arrivals) if arrivals else None,
        "callee50": pct([at[2] - at[0] for _, at in got], 0.5),
        "calleeMax": max((at[2] - at[0] for _, at in got), default=None),
        "back50": pct([r["answered"] - at[2] for r, at in got], 0.5),
        "answerSpread": max(answered) - min(answered), "rtt50": pct(rtt, 0.5),
        "reads": max(answered) - first["began"], "append": entry["at"] - max(answered),
        "commit": None if commit is None else commit - entry["at"],
    }


def fit(xs, ys):
    """Least squares y = a + b x, and r."""
    if len(xs) < 3 or len(set(xs)) < 2:
        return None
    mx, my = statistics.fmean(xs), statistics.fmean(ys)
    sxx = sum((x - mx) ** 2 for x in xs)
    sxy = sum((x - mx) * (y - my) for x, y in zip(xs, ys))
    syy = sum((y - my) ** 2 for y in ys)
    b = sxy / sxx
    r = sxy / (sxx * syy) ** 0.5 if syy else 0.0
    return {"a": round(my - b * mx, 1), "perRead": round(b, 2), "r": round(r, 2), "n": len(xs)}


def timeline(entry, applied):
    for reads in wants(entry):
        t0 = reads[0]["emitted"]
        print(f"entry {entry['index']} want {reads[0]['want']}: {len(reads)} reads, began +{reads[0]['began'] - t0}")
        for r in reads:
            at = stamps(r)
            seen = f"arrived +{at[0] - t0:>5} replied +{at[2] - t0:>5}" if at else "no answer"
            print(f"  {r.get('k', '?'):>3} {r['chain']:>24} posted +{r['posted'] - t0:>5} {seen}"
                  f" answered +{r['answered'] - t0:>5} hedge {r.get('hedge')} {r.get('error', '')}")
        print(f"  append +{entry['at'] - t0}", json.dumps(split(entry, reads, applied)))


def main(argv):
    target = None
    if "--entry" in argv:
        k = argv.index("--entry")
        target, argv = int(argv[k + 1]), argv[:k] + argv[k + 2:]
    lo, hi = (int(argv[1]), int(argv[2])) if len(argv) > 2 else (0, 1 << 62)
    entries, applied = load(argv[0], lo, hi)
    if target is not None:
        for e in entries:
            if e["index"] == target:
                timeline(e, applied)
        return
    rows = [split(e, reads, applied) for e in entries for reads in wants(e)]
    for r in rows:
        print(json.dumps(r))
    keys = ("issue", "arrive", "arriveSpread", "callee50", "back50", "answerSpread", "rtt50", "reads", "append")
    summary = {}
    for k in keys:
        pts = [(r["n"], r[k]) for r in rows if r[k] is not None]
        summary[k] = fit([x for x, _ in pts], [y for _, y in pts])
    print(json.dumps({"summary": summary, "wants": len(rows), "entries": len(entries)}))


if __name__ == "__main__":
    main(sys.argv[1:])
