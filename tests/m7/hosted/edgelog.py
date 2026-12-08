#!/usr/bin/env python3
"""BF-64's write judge for BM-7's move clause (`tests/m7/results/m7-wp5-bf64.md`, "BM-7 move retest"), from the
edge's own Workers Logs rather than the writer's clock (F246: the writer's clock lied once).

  edgelog.py fetch <edge script> <from ISO> <to ISO> <events.jsonl>
      Every request event of the script in the window, one line each: {t, wid, method, path, status, wall, ray}.
      `wid` is the request's `x-bf64-write` header (bf64-writer.mjs sets it on every request a write sends). Needs
      CLOUDFLARE_ACCOUNT_ID and CLOUDFLARE_API_TOKEN. Read-only and free; Workers Logs keep events for 7 days.
  edgelog.py judge <writes.jsonl> <events.jsonl> <view.json> [trace dir]
      The counted window runs from the `LeaveEvaluation` intent's commit to `IntentDone` (the view's entries). Prints
      one JSON object and exits 1 unless:
        - every failed write in the window that reached the edge (any event carries its id) is none;
        - the edge is never idle of writer requests for over GAP_MS (`idle`: none open, none starting), so the move
          ran under load through every step; a quiet over GAP_MS while requests stay open (`starts`, the install
          slow to answer) is flagged with those requests, not failed;
        - every acknowledged write in the window has an event (else the logs are incomplete and "never reached"
          cannot be judged).
      A failed write with no event never reached the edge: it is listed, excluded, and shown with its trace's last
      lines (the proxy CONNECT, TLS, and the last request it sent), when a trace dir holds them.
"""
import json
import os
import sys
import urllib.error
import urllib.request

GAP_MS = 5000


def query(acct, token, body):
    req = urllib.request.Request(
        f"https://api.cloudflare.com/client/v4/accounts/{acct}/workers/observability/telemetry/query",
        data=json.dumps(body).encode(), method="POST",
        headers={"Authorization": f"Bearer {token}", "Content-Type": "application/json"})
    return json.load(urllib.request.urlopen(req, timeout=120))["result"]["events"]["events"]


def fetch(script, start, end, out):
    from datetime import datetime
    ms = lambda s: int(datetime.fromisoformat(s.replace("Z", "+00:00")).timestamp() * 1000)
    acct, token = os.environ["CLOUDFLARE_ACCOUNT_ID"], os.environ["CLOUDFLARE_API_TOKEN"]
    a, b, step, n = ms(start), ms(end), 15000, 0
    with open(out, "w") as f:
        while a < b:
            e = min(b, a + step)
            body = {"queryId": "bf64-edgelog", "timeframe": {"from": a, "to": e}, "view": "events", "limit": 1000,
                    "parameters": {"filters": [
                        {"key": "$metadata.service", "operation": "eq", "type": "string", "value": script},
                        {"key": "$metadata.type", "operation": "eq", "type": "string", "value": "cf-worker-event"}]}}
            ev = query(acct, token, body)
            if len(ev) >= 1000 and step > 1000:  # the page may be cut: read the window again in halves
                step //= 2
                continue
            for x in sorted(ev, key=lambda x: x["timestamp"]):
                w = x.get("$workers", {})
                r = (w.get("event") or {}).get("request") or {}
                h = r.get("headers") or {}
                f.write(json.dumps({"t": x["timestamp"], "wid": h.get("x-bf64-write"), "method": r.get("method"),
                                    "path": (w.get("event") or {}).get("path"),
                                    "status": ((w.get("event") or {}).get("response") or {}).get("status"),
                                    "wall": w.get("wallTimeMs"), "ray": h.get("cf-ray")}) + "\n")
            n += len(ev)
            a, step = e, 15000
    print(json.dumps({"events": n, "out": out}))


def window(view):
    ents = view["entries"]
    start = [x["at"] for x in ents if x["entry"].startswith("LeaveEvaluation")][-1]
    done = [x["at"] for x in ents if x["entry"].startswith("IntentDone")][-1]
    steps = [(x["entry"], x["at"]) for x in ents if x.get("kind") == "IntentStep" and start <= x["at"] <= done]
    return start, done, steps


def tail(trace_dir, wid, n=6):
    if not trace_dir:
        return None
    try:
        lines = open(os.path.join(trace_dir, f"{wid}.log")).read().splitlines()
    except OSError:
        return None
    keep = [l for l in lines if "Send header: " in l and (" HTTP/" in l or "CONNECT" in l)
            or "Recv header: HTTP" in l or "Recv header: cf-ray" in l.lower() or "TLS handshake, Finished" in l
            or "Connected to" in l or "Trying" in l]
    return keep[-n:]


def judge(writes_path, events_path, view_path, trace_dir=None):
    writes = [json.loads(l) for l in open(writes_path) if l.strip()]
    events = [json.loads(l) for l in open(events_path) if l.strip()]
    start, done, steps = window(json.load(open(view_path)))
    inw = [w for w in writes if start <= w["at"] <= done]
    if any("wid" not in w for w in inw):
        sys.exit("judge: writes without a write id (`wid`): a log from the writer before F246's retest cannot be judged")
    by_wid = {}
    for e in events:
        if e.get("wid"):
            by_wid.setdefault(e["wid"], []).append(e)
    failed = [w for w in inw if not w["ok"]]
    reached = [w for w in failed if w.get("wid") in by_wid]
    never = [w for w in failed if w.get("wid") not in by_wid]
    acked = [w for w in inw if w["ok"]]
    unlogged = [w["wid"] for w in acked if w.get("wid") not in by_wid]
    # A Workers Logs event's timestamp is its request's end, not its start: graft-m7ev2's 274 comments over 2.5 s were
    # sent `wall` ms before their event within 0.4 s (median), against 1.2 s spread when read as the start (F246).
    # So each request is open from `t - wall` to `t`. Two kinds of quiet over GAP_MS:
    # - `idle`: no writer request open at the edge at all, so the move ran without load (F246's two minutes); a fail;
    # - `starts`: no new request, but some stayed open, so the install answered slowly under load; flagged, with the
    #   open requests, since the writer waits on each answer before it sends the next.
    span = lambda e: (e["t"] - (e["wall"] or 0), e["t"])
    mine = sorted(span(e) for e in events if e.get("wid") and start <= e["t"] <= done)
    idle, starts, busy, last = [], [], start, start
    for a, b in mine:
        if a - busy > GAP_MS:
            idle.append({"from": busy, "to": a, "ms": a - busy})
        if a - last > GAP_MS:
            open_ = [e for e in events if e.get("wid") and span(e)[0] <= last < span(e)[1]]
            starts.append({"from": last, "to": a, "ms": a - last,
                           "open": [{k: e[k] for k in ("wid", "path", "wall")} for e in open_][:5]})
        busy, last = max(busy, b), a
    if done - busy > GAP_MS:
        idle.append({"from": busy, "to": done, "ms": done - busy})
    # Per step: the writer's requests at the edge between one step's commit and the next.
    bounds = [("intent", start)] + steps + [("IntentDone", done)]
    per_step = []
    for (name, a), (_, b) in zip(bounds, bounds[1:]):
        mine = sorted(span(e)[0] for e in events if e.get("wid") and a <= span(e)[0] < b)
        mins = max(1, (b - a) // 60000)
        worst = max((e["wall"] or 0 for e in events if e.get("wid") and a <= span(e)[0] < b), default=None)
        per_step.append({"after": name, "ms": b - a, "requests": len(mine), "per_min": round(len(mine) / ((b - a) / 60000), 1)
                         if b > a else None, "max_gap_ms": max((y - x for x, y in zip(mine, mine[1:])), default=None),
                         "slowest_wall_ms": worst, "minutes": mins})
    out = {
        "window": [start, done], "writes": len(inw), "acked": len(acked), "failed": len(failed),
        "failed_reached_edge": [{k: w.get(k) for k in ("kind", "repo", "n", "wid", "at", "ms", "status", "err")}
                                | {"edge": by_wid[w["wid"]]} for w in reached],
        "never_reached_edge": [{k: w.get(k) for k in ("kind", "repo", "n", "wid", "at", "ms", "err")}
                               | {"trace": tail(trace_dir, w.get("wid"))} for w in never],
        "acked_without_event": {"count": len(unlogged), "first": unlogged[:10]},
        "idle_over_5s": idle, "starts_gap_over_5s": starts, "steps": per_step,
    }
    out["pass"] = not reached and not idle and not unlogged
    print(json.dumps(out, indent=1))
    return 0 if out["pass"] else 1


if __name__ == "__main__":
    if len(sys.argv) == 6 and sys.argv[1] == "fetch":
        fetch(*sys.argv[2:])
    elif len(sys.argv) in (5, 6) and sys.argv[1] == "judge":
        sys.exit(judge(*sys.argv[2:]))
    else:
        sys.exit(__doc__)
