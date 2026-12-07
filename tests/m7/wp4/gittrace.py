#!/usr/bin/env python3
"""BF-62's git data trace (`tests/m7/results/m7-wp4-bf62.md`, "Git data trace"): where the calibration row's branch
steps waited, from the row's samples and its saved Workers Logs.

  python3 tests/m7/wp4/gittrace.py SAMPLES.json.gz LOGDIR T0_MS

SAMPLES is the client's `cal-samples.json.gz`; LOGDIR holds `edge.jsonl` and `site-{a,b,c}.jsonl` (`run7.sh logs`);
T0_MS is the load's start on Cloudflare's clock. Prints:
  1. per 30 s, the calls answered 2xx a second by kind, the git data writes (ref, tree, commit, patch) among them, and
     the branches created so far (each `ref` 201 adds one ref to the network);
  2. the edge's git data writes over 20 s: their `validate_tries`, `validate_hedge`, `v_walk` and `v_index`;
  3. per site and minute, the shard's `/validate` events: count, outcome, wall p50, and how many answered 200 after
     more than 60 s while another site followed (`next=1`), which no catch-up wait allows (it is bounded by `wait`).
The site logs stop at 2,000 events a minute, so 3 is a sample of each minute, not a count.
"""
import collections
import gzip
import json
import sys


def main(samples, logdir, t0):
    s = json.load(gzip.open(samples))
    kinds = ["comment", "issue", "ref", "tree", "commit", "patch", "pr", "merge", "release"]
    fin = collections.defaultdict(collections.Counter)
    refs_at = collections.Counter()
    for t, k, ms, code, _ in s:
        if k.startswith("cmd:") or k == "skipped" or not code.startswith("2"):
            continue
        b = int((t + ms - t0) // 30000)
        fin[b][k] += 1
        if k == "ref":
            refs_at[b] += 1
    print("1. answered 2xx a second, per 30 s from the load's start")
    print("   from_s " + " ".join(f"{k:>7}" for k in kinds) + "  gitdata  branches")
    made = 0
    for b in sorted(fin):
        made += refs_at[b]
        git = sum(fin[b][k] for k in ["ref", "tree", "commit", "patch"]) / 30
        print(f"   {b * 30:6} " + " ".join(f"{fin[b][k] / 30:7.1f}" for k in kinds) + f"  {git:7.1f}  {made:8}")

    print("2. the edge's git data writes over 20 s (apiTiming)")
    slow = collections.Counter()
    walk, index = [], []
    for line in open(f"{logdir}/edge.jsonl"):
        if "apiTiming" not in line:
            continue
        d = json.loads(line)
        a = d["source"].get("apiTiming")
        if not isinstance(a, dict) or a.get("total", 0) <= 20000 or "validate_tries" not in a:
            continue
        slow[(a["validate_tries"], a["validate_hedge"])] += 1
        (walk if a.get("v_walk", 0) > a.get("v_index", 0) else index).append(a.get("v_walk", 0) or a.get("v_index", 0))
    for (tries, hedge), n in sorted(slow.items()):
        print(f"   tries {tries} hedge {hedge}: {n}")
    for name, v in (("v_walk (ref writes)", walk), ("v_index (tree and commit)", index)):
        v.sort()
        if v:
            print(f"   {name}: n {len(v)}, p50 {v[len(v) // 2]} ms, max {v[-1]} ms")

    print("3. the shards' /validate events (a sample: 2,000 events a minute a script)")
    rows = collections.defaultdict(list)
    late_ok = collections.Counter()
    for site in "abc":
        for line in open(f"{logdir}/site-{site}.jsonl"):
            if "shard/validate" not in line:
                continue
            d = json.loads(line)
            ts = d["timestamp"]
            if not t0 <= ts <= t0 + 360000:
                continue
            w = d["$workers"]
            ev = w.get("event", {})
            url = ev.get("request", {}).get("url", "")
            status = ev.get("response", {}).get("status")
            key = (site, int((ts - t0) // 60000))
            rows[key].append((w.get("wallTimeMs", 0), status, w.get("outcome")))
            if status == 200 and "next=1" in url and w.get("wallTimeMs", 0) > 60000:
                late_ok[site] += 1
    for key in sorted(rows):
        v = rows[key]
        walls = sorted(x[0] for x in v)
        oc = collections.Counter(str(x[1] or x[2]) for x in v)
        print(f"   site {key[0]} min {key[1]}: n {len(v)}, wall p50 {walls[len(walls) // 2]} ms, {dict(oc)}")
    print(f"   200 after more than 60 s with another site to try: {dict(late_ok)}")


if __name__ == "__main__":
    if len(sys.argv) != 4:
        sys.exit(__doc__)
    main(sys.argv[1], sys.argv[2], int(sys.argv[3]))
