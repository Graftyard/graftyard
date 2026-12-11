#!/usr/bin/env python3
"""vault12 judge: clause 1 (every invocation) and the burst's chains, from the raw files here.

vault12 ran no `state/vault` sampler, so `trygap.py`'s full count has no owed sets to work from. The try rule is judged
on one state read instead: `state-final-snaps.json` (the harness's read at 16:33:56Z, the last before teardown) lists
each chain still owing snapshots. For each of the burst's 30 chains still owed there, this counts the working passes
from the first one after the vault's feed passed the burst (16:19:13Z: the 16:17:23Z pass read the feed to minute
29950094, 16:14Z) to the last before teardown (16:33:42Z) with no edge read of that chain between passes
(`edge-reads.jsonl`). No pass in that span tried every owed turn (all `copy_stop=budget`), so a chain owed at both ends
and never read was owed and untried at every pass between: the count is a lower bound on its gap."""
import collections, json, statistics, time

hm = lambda ms: time.strftime('%H:%M:%SZ', time.gmtime(ms / 1000))
FROM, TEARDOWN = 1797005953000, 1797006843000  # 16:19:13Z, the first pass that started knowing the burst; 16:34:03Z
BURST = ('65537 65539 65540 65545 65546 65554 65561 65562 131296 131392 131393 131396 131401 131402 131406 131408 '
         '131410 131412 131414 131415 327700 9043968 9043969 9043970 16318466 16318470 17170432 17432576 17432577 '
         '17629184').split()

L = [json.loads(l) for l in open('vlog-events.jsonl')]
inv = [x for x in L if x.get('outcome')]
cpu = sorted(x['cpu'] for x in inv)
top = max(inv, key=lambda x: x['cpu'])
P = [x for x in L if (x.get('msg') or '').startswith('vault pass')]
work = sorted(x['ts'] for x in P if ' leased' not in x['msg'] and ' failed' not in x['msg'] and x['ts'] < TEARDOWN)
out = {'clause1': {'invocations': len(inv), 'outcomes': dict(collections.Counter(x['outcome'] for x in inv)),
                   'first': hm(inv[0]['ts']), 'last': hm(inv[-1]['ts']), 'median_cpu_ms': statistics.median(cpu),
                   'max_cpu_ms': top['cpu'], 'max_cpu_at': hm(top['ts'])},
       'passes': {'all': len(P), 'working_before_teardown': len(work), 'first': hm(work[0]), 'last': hm(work[-1]),
                  'leased': sum(' leased' in x['msg'] for x in P),
                  'failed': [[hm(x['ts']), x['msg'][:120]] for x in P if ' failed' in x['msg']]}}

owed = json.load(open('state-final-snaps.json'))
reads = collections.defaultdict(list)
for r in map(json.loads, open('edge-reads.jsonl')):
    if r['turn'].startswith('chain:'):
        reads[r['turn'][6:]].append(r['ts'])
span = [p for p in work if p >= FROM]
burst = []
for b in BURST:
    c = 'repo:' + b
    rd = sorted(reads[c])
    if c not in owed:
        burst.append({'chain': c, 'owed_at_last_read': False, 'last_read': hm(rd[-1]) if rd else None})
        continue
    # The longest run of span passes with no read of the chain since the pass before.
    # A read between the previous working pass and this one counts as this pass trying the chain (trygap.py's rule).
    best = run = 0
    prev = max(p for p in work if p < FROM)
    for p in span:
        run = 0 if any(prev < t <= p for t in rd) else run + 1
        best, prev = max(best, run), p
    burst.append({'chain': c, 'owed_at_last_read': owed[c], 'untried_passes_from_1619': best,
                  'last_read_before_teardown': next((hm(t) for t in reversed(rd) if t < TEARDOWN), None)})
burst.sort(key=lambda x: -x.get('untried_passes_from_1619', -1))
out['burst'] = {'span': f'{hm(span[0])}-{hm(span[-1])}', 'span_passes': len(span),
                'owed_at_last_read': sum(1 for x in burst if x['owed_at_last_read']), 'chains': burst}
print(json.dumps(out, indent=1))
