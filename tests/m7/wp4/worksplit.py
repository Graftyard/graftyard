#!/usr/bin/env python3
"""F334: a loaded leader's CPU per answered write call split by the member work each invocation did, from one row's
`leader-events.jsonl.gz` (`doev.py`, kept with the `work` lines that `/stats?work=1` turns on, test installs;
`decisions/DECISIONS.md`, "`leader-drain`"). $0: it reads only what the row saved.

  worksplit.py RAW STEP=FROM,TO,CALLS [STEP=...]

Each STEP is a load step's window on Cloudflare's clock and its answered write calls a second (`drain.py`), such as
`100=09:52:50,09:54:20,151.8`. Workers Logs files a `work` line under the invocation that ran it, so each invocation
is classed by its lines: `apply` (applied an entry, with the replies it resolved and rendered), `decide` (appended an
entry: the leader's `decide`s), `render` (rendered replies only), `reads`, or request-only by route (no member work:
admission, the hold, a shed, an `/outcome` wait). It prints each class's CPU per answered call and share, then a
least-squares fit of each invocation's CPU on its route and counts, whose `render` and `cmds` terms price one reply
rendered and one command decided wherever they ran.
"""
import collections
import datetime
import gzip
import json
import re
import sys

COUNTS = ["cmds", "entries", "applied", "events", "resolved"]
WORK = re.compile(r"work \d+ \w cmds (\d+) entries (\d+) applied (\d+) events (\d+) resolved (\d+)")


def route(e):
    p = e["path"] or e["kind"]
    if p == "/commit":
        return "client /commit" if e["client"] else "member /commit"
    if p in ("/outcome", "/outcome_by_request"):
        return "/outcome"
    if p in ("/read", "/entries"):
        return "reads"
    return p if p in ("/raft", "alarm") else "other"


def kind(e, w):
    if w["applied"]:
        return "apply"
    if w["entries"]:
        return "decide"
    if route(e) == "reads":
        return "reads"
    if w["render"]:
        return "render"
    return "request-only " + route(e)


def lstsq(X, y):
    n = len(X[0])
    M = [[sum(r[i] * r[j] for r in X) for j in range(n)] + [sum(r[i] * t for r, t in zip(X, y))] for i in range(n)]
    for i in range(n):
        p = max(range(i, n), key=lambda k: abs(M[k][i]))
        M[i], M[p] = M[p], M[i]
        for k in range(n):
            if k != i and M[i][i]:
                f = M[k][i] / M[i][i]
                M[k] = [a - f * b for a, b in zip(M[k], M[i])]
    return [M[i][n] / M[i][i] if M[i][i] else 0.0 for i in range(n)]


def main(argv):
    raw, steps = argv[0], [a.split("=") for a in argv[1:]]
    inv, work = {}, collections.defaultdict(collections.Counter)
    for x in gzip.open(f"{raw}/leader-events.jsonl.gz", "rt"):
        j = json.loads(x)
        if "msg" not in j:
            inv[(j["rid"], j["kind"], j["t"])] = j
        elif j["msg"].startswith("work ") and j["msg"].endswith(" render"):
            work[j["rid"]]["render"] += 1
        elif m := WORK.match(j["msg"]):
            work[j["rid"]].update(dict(zip(COUNTS, map(int, m.groups()))))
    day = datetime.datetime.fromtimestamp(next(iter(inv.values()))["t"] / 1000, datetime.UTC).date().isoformat()
    ms = lambda h: datetime.datetime.fromisoformat(f"{day}T{h}+00:00").timestamp() * 1000
    routes = sorted({route(e) for e in inv.values()})
    for name, w in steps:
        a, b, calls = w.split(",")
        A, B, calls = ms(a), ms(b), float(calls)
        secs = (B - A) / 1000
        rows = [(e, work.get(e["rid"], collections.Counter())) for e in inv.values() if A <= e["t"] < B]
        cpu = sum(e["cpu"] or 0 for e, _ in rows)
        long = sum(e["cpu"] for e, _ in rows if (e["cpu"] or 0) >= 50)
        print(f"== step {name} ({a} to {b}Z): {calls} answered calls/s, leader CPU {cpu / secs:.0f} ms/s ="
              f" {cpu / secs / calls:.2f} ms/call; invocations of 50 ms or more {long / cpu:.0%} of it")
        by = collections.defaultdict(lambda: [0, 0, collections.Counter()])
        for e, w in rows:
            r = by[kind(e, w)]
            r[0] += 1
            r[1] += e["cpu"] or 0
            r[2].update(w)
        for k, (n, c, t) in sorted(by.items(), key=lambda x: -x[1][1]):
            note = ""
            if k == "apply":
                note = (f"  {c / t['applied']:.1f} ms an entry of {t['events'] / t['applied']:.0f} events,"
                        f" {t['resolved'] / t['applied']:.0f} resolved, {t['render'] / t['applied']:.0f} rendered")
            elif k == "decide":
                note = f"  {c / t['cmds']:.2f} ms a command decided, {t['cmds'] / t['entries']:.0f} an entry"
            elif k == "render":
                note = f"  {c / t['render']:.2f} ms a reply rendered"
            print(f"   {k:28} {n / secs:6.1f}/s {c / secs / calls:5.2f} ms/call {c / cpu:4.0%}{note}")
        tot = collections.Counter()
        for _, w in rows:
            tot.update(w)
        F = ["cmds", "applied", "resolved", "render"]
        X = [[1.0 if route(e) == r else 0.0 for r in routes] + [w[f] for f in F] for e, w in rows]
        beta = lstsq(X, [e["cpu"] or 0 for e, _ in rows])[len(routes):]
        print("   fit: " + "; ".join(f"{f} {c:.2f} ms each x {tot[f] / secs / calls:.2f}/call = {c * tot[f] / cpu:.0%}"
                                     for f, c in zip(F, beta)))


if __name__ == "__main__":
    main(sys.argv[1:])
