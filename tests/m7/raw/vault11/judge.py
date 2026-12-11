"""vault11 judge: clause 1 (every invocation) and the snapshot rotation's lap lengths, from the vault's first pass
(07:22:04Z) to its last. `trygap.py` gives the try rule by the full count, the lead's verdict method.

A lap starts at a working pass and ends at the first later pass by which every chain owing snapshots at its start (the
last sample at or before it) was tried (an edge read of that chain between passes) or no longer owed. Lap lengths are
in working passes, for every start from the first working pass at or after 07:41:00Z (1796974860000) whose lap ends
inside the window."""
import bisect, collections, json, re, statistics, time

R0, STEADY = 1796973724543, 1796974860000
hm = lambda t: time.strftime('%H:%M:%S', time.gmtime(t / 1000))
L = [json.loads(l) for l in open('vlog-events.jsonl')]
inv = [x for x in L if x['outcome']]
P = [x for x in L if (x.get('msg') or '').startswith('vault pass')]
cpu = sorted(x['cpu'] for x in inv)
top = max(inv, key=lambda x: x['cpu'])
out = {'clause1': {'invocations': len(inv), 'outcomes': dict(collections.Counter(x['outcome'] for x in inv)),
                   'first': hm(inv[0]['ts']), 'last': hm(inv[-1]['ts']), 'median_cpu_ms': statistics.median(cpu),
                   'max_cpu_ms': top['cpu'], 'max_cpu_at': hm(top['ts'])}}
work = sorted(x['ts'] for x in P if ' leased' not in x['msg'] and ' failed' not in x['msg'] and x['ts'] >= R0)
out['passes'] = {'all': len(P), 'working': len(work), 'leased': sum(' leased' in x['msg'] for x in P),
                 'failed': [x['msg'] for x in P if ' failed' in x['msg']],
                 'lost': sum(1 for x in P if re.search(r' lost( |$)', x['msg']))}

tried = collections.defaultdict(set)
for r in map(json.loads, open('edge-reads.jsonl')):
    i = bisect.bisect_left(work, r['ts'])
    if r['turn'].startswith('chain:') and i < len(work):
        tried[r['turn'][6:]].add(i)
S = sorted((json.loads(l) for l in open('samples.jsonl')), key=lambda s: int(s['ts']))
ST = [int(s['ts']) for s in S]


def owed(t):
    i = bisect.bisect_right(ST, t) - 1
    if i < 0:
        return None
    v = S[i]['snaps']
    return set(v if isinstance(v, dict) else eval(v))


laps = []
for i, t in enumerate(work):
    if t < STEADY:
        continue
    want = owed(t)
    if not want:
        continue
    for j in range(i, len(work)):
        now = owed(work[j]) or set()
        want = {c for c in want if c in now and j not in tried[c]}
        if not want:
            laps.append((j - i + 1, hm(t), len(owed(t))))
            break
n = [l[0] for l in laps]
out['laps_from_0741'] = {'starts': len(laps), 'median': statistics.median(n), 'max': max(laps),
                         'by_length': dict(sorted(collections.Counter(n).items()))}
print(json.dumps(out, indent=1))
