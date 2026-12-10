"""vault9 judge: clause 1 (every invocation), clause 2's progress rule, and the try rule over 20:48:44-22:48:44Z."""
import json, re, bisect, collections, statistics, time, sys
R0, R1 = 1796935724000, 1796935724000 + 2 * 3600 * 1000
hm = lambda t: time.strftime('%H:%M:%S', time.gmtime(t / 1000))
inv = json.load(open('invocations.json'))
L = [json.loads(l) for l in open('vlog-events.jsonl')]
P = [x for x in L if (x.get('msg') or '').startswith('vault pass')]
g = lambda m, k: (re.search(' ' + k + r'=(\S+)', m) or [0, None])[1]
out = {}
out['clause1'] = {'invocations': len(inv), 'outcomes': dict(collections.Counter(x['outcome'] for x in inv)),
                  'first': hm(inv[0]['ts']), 'last': hm(inv[-1]['ts']), 'max_cpu_ms': max(x['cpu'] for x in inv)}
by = collections.defaultdict(list)
for x in inv:
    by[x['ver']].append(x['cpu'])
out['cpu_by_version'] = {v: {'n': len(c), 'median': statistics.median(c), 'max': max(c)} for v, c in by.items()}
work = [x for x in P if ' leased' not in x['msg']]
out['passes'] = {'all': len(P), 'leased': len(P) - len(work), 'lost': sum(1 for x in P if re.search(r' lost( |$)', x['msg']))}
# Progress: a pass moved if it completed a copy or the copying state moved (parts aren't in the line; use tried>0 with
# copy_budget>0 as the offset proxy) -- two working passes in a row with neither fail.
moved = []
for x in work:
    m = x['msg']
    done = sum(int(g(m, k) or 0) for k in ('packs', 'snapshots', 'existed', 'missed'))
    moved.append((x['ts'], done, int(g(m, 'tried') or 0)))
stalls = [(hm(a[0]), hm(b[0])) for a, b in zip(moved, moved[1:]) if a[1] == 0 and b[1] == 0 and a[2] == 0 and b[2] == 0]
out['clause2_progress'] = {'working_passes': len(work), 'two_in_a_row_without_copy_or_try': stalls[:5], 'count': len(stalls)}
# Try rule.
win = sorted(x['ts'] for x in work if R0 <= x['ts'] <= R1)
reads = [json.loads(l) for l in open('edge-reads.jsonl')]
tried = collections.defaultdict(set)
for r in reads:
    if R0 <= r['ts'] <= R1 + 120000:
        i = bisect.bisect_left(win, r['ts'])
        if i < len(win):
            tried[r['turn']].add(i)
owed_turns = set()
s = json.load(open("state-final.json"))
owed_turns |= set(json.load(open('owed-turns.json'))['turns'])
worst = []
for t in owed_turns:
    hit = sorted(tried.get(t, ()))
    if not hit and t not in owed_turns:
        continue
    pts = [-1] + hit + [len(win)]
    worst.append((max(b - a - 1 for a, b in zip(pts, pts[1:])), t, len(hit)))
worst.sort(reverse=True)
out['try_rule'] = {'window': f"{hm(R0)}-{hm(R1)}", 'passes': len(win), 'turns': len(worst), 'worst': worst[:8],
                   'over_10': [w for w in worst if w[0] >= 10]}
print(json.dumps(out, indent=1))
