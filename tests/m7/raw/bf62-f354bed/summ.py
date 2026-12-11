# One row per F354 arm: knobs, terms and changes, the client's answers, the leader's waits, the mechanism counts and
# the workerd main thread's CPU. Usage: python3 summ.py run-dir...
import json, sys, statistics as st, os

def lines(p):
    out = []
    for l in open(p):
        try:
            out.append(json.loads(l))
        except Exception:
            pass
    return out

for d in sys.argv[1:]:
    w = lines(os.path.join(d, 'watch.jsonl'))
    summ = next((x['summary'] for x in w if 'summary' in x), None)
    load = lines(os.path.join(d, 'cal.jsonl'))
    step = next((x['step'] for x in load if 'step' in x), None)
    if not summ or not step:
        print(d, 'incomplete'); continue
    secs = step['seconds']
    cmds = {k: v for k, v in step['kinds'].items() if k.startswith('cmd:')}
    n = sum(v['n'] for v in cmds.values())
    ok = sum(c for v in cmds.values() for code, c in v['codes'].items() if code.startswith('2'))
    s503 = sum(v['codes'].get('503', 0) for v in cmds.values())
    mech = [x['mech'] for x in w if 'mech' in x]
    rows = [(i, r) for m in mech for i, e in enumerate(m['elect']) for r in (e or [])]
    reports = sum(1 for _, r in rows if r[1] == 6)
    started = sum(1 for _, r in rows if r[1] == 6 and r[5] == 1)
    granted_pre = sum(1 for _, r in rows if r[1] == 2 and r[4] == 0 and r[5] == 1)
    rw = mech[-1]['raftWait'] if mech else []
    lead = [x['watch'] for x in w if 'watch' in x]
    fol = [r for r in rw if r and r['transit']['p50'] is not None]
    cpu = [int(l.split()[2]) for l in open(os.path.join(d, 'cpumain.txt'))] if os.path.exists(os.path.join(d, 'cpumain.txt')) else []
    cpu = [c for c in cpu if c > 0]
    L = summ.get('leader') or {}
    g = lambda k, q: (L.get(k) or {}).get(q)
    print(json.dumps({
        'arm': os.path.basename(d), 'knobs': summ['knobs'], 'terms': summ['terms'], 'changes': summ['changes'],
        'cmds': n, 'ok2xx': ok, 'okPerS': round(ok / secs, 2), 's503': s503, 'share503': round(s503 / n, 2) if n else None,
        'cmdP50': cmds['cmd:comment']['p50'], 'cmdP99': cmds['cmd:comment']['p99'],
        'leader': {'deps': [g('depsMs', 'all') and L['depsMs']['all'].get('p50'), L.get('depsMs', {}).get('all', {}) and L['depsMs']['all'].get('p99')],
                   'confirm': [g('confirmMs', 'p50'), g('confirmMs', 'p99')], 'round': [g('roundMs', 'p50'), g('roundMs', 'p99')],
                   'cycle': [g('cycleMs', 'p50'), g('cycleMs', 'p99')], 'commit': [g('commitMs', 'p50'), g('commitMs', 'p99')]},
        'raft': [[r['transit']['p50'], r['transit']['p99'], r['senderGateTxs']['p50'], r['senderGateOldest']['p50'], r['senderInbound']['p50'], r['slow']] for r in fol],
        'suspectReports': reports, 'reportsStartedPrevote': started, 'preVotesGranted': granted_pre,
        'cpuMain': [st.median(cpu), sorted(cpu)[int(len(cpu) * 0.9)], max(cpu)] if cpu else None,
    }))
