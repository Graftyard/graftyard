#!/usr/bin/env python3
"""F334: where a loaded leader's time goes per answered command, from one row's raw files (`decisions/DECISIONS.md`,
"`leader-drain`"). $0: it reads only what the row saved.

  drain.py RAW STEP=FROM,TO [STEP=FROM,TO ...] [--offset-s 63]

RAW is a row's raw directory (`tests/m7/raw/bf62-f334f`). Each STEP names a load step's window on Cloudflare's clock,
such as `50=03:51:13,03:51:58`. It reads:
- `leader-events.jsonl.gz`: every Workers Logs invocation of the leader's object (`doev.py`), with the
  `webhooks cursor` lines, whose index is the group's applied index as the hook sequencer reads it;
- `cal-samples.json.gz`: the load's answered commands (2xx and 4xx), on Cloudflare's clock;
- `poll.jsonl.gz`: each voter's `/stats` every 10 s, on the orb's clock, which `--offset-s` moves to Cloudflare's.

It prints, per step: answered write calls a second (each a member command) and the harness's commands; the leader's
CPU, invocations and mean open handlers (wall over the window) by route, per answered call; the client `/commit`s
admitted and shed per answered call (the poll's counters); the hook cursor's read index at the step's two ends, whose
rate is the entry rate when its lag is alike at both; and, over every follower sample, follower transit against the
leader's open inbound handlers and its output gate's oldest transaction.
"""
import collections
import datetime
import gzip
import json
import re
import statistics as st
import sys


def day_ms(day, hms):
    return datetime.datetime.fromisoformat(f"{day}T{hms}+00:00").timestamp() * 1000


def route(e):
    p, c = e["path"] or e["kind"], e["client"]
    if p == "/commit":
        return "client /commit" if c else "member /commit"
    if p in ("/outcome", "/outcome_by_request"):
        return "/outcome, /outcome_by_request"
    if p == "/read":
        return "client /read" if c else "member /read"
    return p if p in ("/raft", "/entries", "alarm") else "other"


def main(argv):
    raw, steps, off = argv[0], [], 63_000
    args = iter(argv[1:])
    for a in args:
        if a == "--offset-s":
            off = int(next(args)) * 1000
        else:
            name, w = a.split("=")
            steps.append((name, *w.split(",")))
    lead = [json.loads(x) for x in gzip.open(f"{raw}/leader-events.jsonl.gz", "rt")]
    inv = [e for e in lead if "path" in e]
    cursor = sorted({(e["t"], int(m.group(1)), int(m.group(2)))
                     for e in lead if (m := re.search(r"cursor \d+ read (\d+) lag (\d+)ms", e.get("msg", "")))})
    samples = json.load(gzip.open(f"{raw}/cal-samples.json.gz"))
    # `abpoll.mjs` also writes its clock offset and switch time, rows with no voter.
    poll = [p for x in gzip.open(f"{raw}/poll.jsonl.gz", "rt") if "role" in (p := json.loads(x))]
    day = datetime.datetime.fromtimestamp(inv[0]["t"] / 1000, datetime.UTC).date().isoformat()
    lp = [p for p in poll if p["role"] == "leader"]
    for name, a, b in steps:
        A, B = day_ms(day, a), day_ms(day, b)
        secs = (B - A) / 1000
        ok = [s for s in samples if A <= s[0] < B and s[3][0] in "24"]
        cmds = sum(1 for s in ok if s[1].startswith("cmd:"))
        calls = len(ok) - cmds
        ev = [e for e in inv if A <= e["t"] < B]
        by = collections.defaultdict(lambda: [0, 0, 0])
        for e in ev:
            r = by[route(e)]
            r[0] += 1
            r[1] += e["cpu"] or 0
            r[2] += e["wall"] or 0
        cpu = sum(r[1] for r in by.values())
        print(f"== step {name} ({a} to {b}Z, {secs:.0f} s): {calls / secs:.1f} answered write calls/s"
              f" ({cmds / secs:.1f} harness commands/s)")
        print(f"   leader CPU {cpu / secs:.0f} ms/s = {cpu / calls:.2f} ms/call; {len(ev) / secs:.0f} invocations/s"
              f" = {len(ev) / calls:.1f}/call")
        for k, (n, c, w) in sorted(by.items(), key=lambda x: -x[1][1]):
            print(f"   {k:30} {n / secs:6.1f}/s  {c / calls:5.2f} ms CPU/call  {c / cpu:4.0%}"
                  f"  {w / 1000 / secs:5.0f} open on average")
        adm = shed = 0
        for p0, p1 in zip(lp, lp[1:]):
            t0, t1 = p0["t"] - off, p1["t"] - off
            if A <= t0 and t1 <= B + 10_000:
                adm += ((p1.get("inputWait") or {}).get("commit") or {}).get("transit", {}).get("n", 0)
                shed += p1["clientBound"]["shed"] - p0["clientBound"]["shed"]
        out = by["/outcome, /outcome_by_request"][0]
        print(f"   per answered call: {adm / calls:.2f} client /commits admitted, {shed / calls:.2f} shed,"
              f" {out / calls:.2f} /outcome calls")
        cs = [c for c in cursor if A - 2_000 <= c[0] <= B + 2_000]
        if len(cs) >= 2:
            (t0, i0, l0), (t1, i1, l1) = cs[0], cs[-1]
            ent = (i1 - i0) / ((t1 - t0) / 1000)
            print(f"   hook cursor read {i0} (lag {l0} ms) to {i1} (lag {l1} ms): {ent:.1f} entries/s,"
                  f" {calls / secs / ent:.0f} answered calls an entry")
    xs = []
    for p in poll:
        r = (p.get("inputWait") or {}).get("raft") or {}
        if p["role"] != "leader" and r.get("transit", {}).get("n", 0) >= 5:
            xs.append((r["senderInbound"]["p50"], r["transit"]["p50"], r["senderGateOldest"]["p50"]))
    x, y = [v[0] for v in xs], [v[1] for v in xs]
    slope, icpt = st.linear_regression(x, y)
    print(f"== follower transit p50 = {icpt:.0f} ms + {slope:.2f} ms x leader's open inbound handlers p50"
          f" (r {st.correlation(x, y):.2f}, {len(xs)} follower samples); against the gate's oldest transaction:"
          f" r {st.correlation(y, [v[2] for v in xs]):.2f}")


if __name__ == "__main__":
    main(sys.argv[1:])
