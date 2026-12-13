#!/usr/bin/env python3
# Usage: python3 tests/m7/raw/f334-p4/reads.py RUN_DIR... (each with cal.jsonl and deps.jsonl or deps.jsonl.gz)
# Phase 4's read line per arm: `entrytrace.py`'s split over the arm's load window only (cal.jsonl start to end).
import gzip, json, os, shutil, sys, tempfile
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', '..', 'wp4'))
import entrytrace as et

for d in sys.argv[1:]:
    cal = [json.loads(l) for l in open(os.path.join(d, 'cal.jsonl')) if l.strip()]
    ts = []
    for c in cal:
        at = c.get('at')
        if at:
            from datetime import datetime
            ts.append(int(datetime.fromisoformat(at.replace('Z', '+00:00')).timestamp() * 1000))
    lo, hi = min(ts) - 0, max(ts)
    deps = os.path.join(d, 'deps.jsonl')
    if not os.path.exists(deps):
        deps = tempfile.mktemp(suffix='.jsonl')
        with gzip.open(os.path.join(d, 'deps.jsonl.gz'), 'rb') as a, open(deps, 'wb') as b:
            shutil.copyfileobj(a, b)
    entries, applied = et.load(deps, lo, hi)
    rows = [et.split(e, r, applied) for e in entries for r in et.wants(e)]
    arr = [r['arrive'] for r in rows if r['arrive'] is not None]
    rtt = [r['rtt50'] for r in rows]
    sites = sorted({e['site'] for e in entries})
    q = lambda xs, p: et.pct(xs, p)
    print(json.dumps({'arm': os.path.basename(d), 'window_s': round((hi - lo) / 1000), 'leaderSites': sites,
                      'batches': len(rows), 'arriveP50': q(arr, .5), 'arriveP90': q(arr, .9), 'arriveP99': q(arr, .99),
                      'rttP50': q(rtt, .5), 'readsP50': q([r['reads'] for r in rows], .5),
                      'readsP90': q([r['reads'] for r in rows], .9), 'nP50': q([r['n'] for r in rows], .5),
                      'hedged': sum(r['hedged'] for r in rows), 'errors': sum(r['errors'] for r in rows)}))
