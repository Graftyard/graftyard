"""vault10 judge: clause 1 (every invocation) and the try rule by vault9's fixed method, from the vault's first pass
(02:07:58Z) to its last working pass, over the turns owed at both ends (`owed-turns.json`). `trygap.py` gives the full
count, the lead's verdict method."""
import json, re, bisect, collections, time
R0 = 1796954878494
hm = lambda t: time.strftime('%H:%M:%S', time.gmtime(t / 1000))
L = [json.loads(l) for l in open('vlog-events.jsonl')]
inv = [x for x in L if x['outcome']]
P = [x for x in L if (x.get('msg') or '').startswith('vault pass')]
out = {'clause1': {'invocations': len(inv), 'outcomes': dict(collections.Counter(x['outcome'] for x in inv)),
                   'first': hm(inv[0]['ts']), 'last': hm(inv[-1]['ts']), 'max_cpu_ms': max(x['cpu'] for x in inv)}}
work = [x for x in P if ' leased' not in x['msg'] and ' failed' not in x['msg']]
out['passes'] = {'all': len(P), 'leased': sum(' leased' in x['msg'] for x in P),
                 'failed': [x['msg'] for x in P if ' failed' in x['msg']],
                 'lost': sum(1 for x in P if re.search(r' lost( |$)', x['msg']))}
win = sorted(x['ts'] for x in work if x['ts'] >= R0)
tried = collections.defaultdict(set)
for r in map(json.loads, open('edge-reads.jsonl')):
    if win[0] - 120000 <= r['ts'] <= win[-1] + 120000:
        i = bisect.bisect_left(win, r['ts'])
        if i < len(win):
            tried[r['turn']].add(i)
worst = []
for t in json.load(open('owed-turns.json'))['turns']:
    hit = sorted(tried.get(t, ()))
    pts = [-1] + hit + [len(win)]
    g, a = max((b - a - 1, a) for a, b in zip(pts, pts[1:]))
    worst.append((g, t, len(hit), hm(win[a + 1]) if g else None))
worst.sort(reverse=True)
out['try_rule_fixed'] = {'window': f"{hm(win[0])}-{hm(win[-1])}", 'passes': len(win), 'turns': len(worst),
                         'worst': worst[:8], 'at_10_or_more': [w for w in worst if w[0] >= 10]}
print(json.dumps(out, indent=1))
