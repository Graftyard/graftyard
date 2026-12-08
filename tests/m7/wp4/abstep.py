#!/usr/bin/env python3
"""F334 row (8): each load step's answered rate, 503 share, leader CPU, and the leader's commit, queue, round, cycle
and dependency times from its 10 s polls, beside follower transit and the commands of each entry it decided
(`decisions/DECISIONS.md`, "`leader-drain`"). $0: it reads only what the row saved.

  abstep.py RAW STEP=FROM,TO [STEP=FROM,TO ...] [--offset-ms 61198]

RAW and each STEP as in `drain.py` (windows on Cloudflare's clock). `--offset-ms` moves the poll's orb clock to
Cloudflare's; `abpoll.mjs` records it. Timings are the median of the step's 10 s p50s; entry sizes come from the
leader's `work <n> l cmds <c> entries 1` lines, which only a member with `work=1` logs.
"""
import datetime
import gzip
import json
import re
import statistics as st
import sys

WORK = re.compile(r"work \d+ l cmds (\d+) entries 1 .*bytes (\d+)")


def main(argv):
    raw, steps, off = argv[0], [], 61_198
    args = iter(argv[1:])
    for a in args:
        if a == "--offset-ms":
            off = int(next(args))
        else:
            name, w = a.split("=")
            steps.append((name, *w.split(",")))
    samples = json.load(gzip.open(f"{raw}/cal-samples.json.gz"))
    lead = [json.loads(x) for x in gzip.open(f"{raw}/leader-events.jsonl.gz", "rt")]
    inv = [e for e in lead if "path" in e]
    work = [(e["t"], int(m[1]), int(m[2])) for e in lead if (m := WORK.search(e.get("msg", "")))]
    poll = [p for x in gzip.open(f"{raw}/poll.jsonl.gz", "rt") if "role" in (p := json.loads(x))]
    day = datetime.datetime.fromtimestamp(inv[0]["t"] / 1000, datetime.UTC).date().isoformat()

    def ms(hms):
        return datetime.datetime.fromisoformat(f"{day}T{hms}+00:00").timestamp() * 1000

    def p50(ps, get):
        return st.median([v for p in ps if (v := get(p)) is not None] or [0])

    for name, a, b in steps:
        A, B = ms(a), ms(b)
        secs = (B - A) / 1000
        inw = [s for s in samples if A <= s[0] < B]
        cmd = [s for s in inw if s[1].startswith("cmd:")]
        ok = [s for s in inw if s[3][0] in "24"]
        cmds = sum(1 for s in ok if s[1].startswith("cmd:"))
        calls = len(ok) - cmds
        s503 = sum(1 for s in cmd if s[3] == "503")
        e = [x for x in inv if A <= x["t"] < B]
        cpu = sum(x["cpu"] or 0 for x in e)
        held = [x for x in e if x["client"] or x["path"] in ("/outcome", "/outcome_by_request")]
        open_ = sum(x["wall"] or 0 for x in held) / 1000 / secs
        lp = [p for p in poll if p["role"] == "leader" and A <= p["t"] - off < B + 5000]
        fp = [p for p in poll if p["role"] == "follower" and A <= p["t"] - off < B + 5000]
        tm = {k: p50(lp, lambda p, k=k: (p.get(k) or {}).get("p50")) for k in ("commitMs", "queueMs", "roundMs", "cycleMs")}
        deps = p50(lp, lambda p: ((p.get("depsMs") or {}).get("all") or {}).get("p50"))
        transit = p50(fp, lambda p: (((p.get("inputWait") or {}).get("raft") or {}).get("transit") or {}).get("p50"))
        entries = sum(p.get("entries") or 0 for p in lp) / (len(lp) * 10 or 1)
        w = [(c, by) for t, c, by in work if A <= t < B]
        print(f"== {name} ({a} to {b}Z, {secs:.0f} s)")
        print(f"   answered: {calls / secs:.1f} write calls/s, {cmds / secs:.1f} harness commands/s; "
              f"commands 503: {s503}/{len(cmd)} ({s503 / max(len(cmd), 1):.0%})")
        print(f"   leader CPU {cpu / secs:.0f} ms/s = {cpu / max(calls, 1):.2f} ms/call; "
              f"open client and /outcome handlers {open_:.0f}")
        print("   leader polls: " + " ".join(f"{k} {v:g}" for k, v in tm.items())
              + f" deps:all {deps:g}; entries {entries:.1f}/s; follower transit {transit:g}")
        if w:
            print(f"   entries decided {len(w)}: commands p50 {st.median(c for c, _ in w):g} max {max(c for c, _ in w)}, "
                  f"bytes p50 {st.median(by for _, by in w):g}")


if __name__ == "__main__":
    main(sys.argv[1:])
