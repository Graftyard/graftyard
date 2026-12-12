#!/usr/bin/env python3
"""BF-87's try rule by the full count (the lead's ruling of 2026-12-11): every owed turn's worst gap at any point in the
window, recomputed from the raw files, not only for turns owed at both ends.

    trygap.py <reads.jsonl> <vlog.jsonl> <samples.jsonl> <from ms> [<to ms>]

reads.jsonl: the edge's copy reads ({ts, turn, status, from}; `net:N` from a pack read's `network`, `chain:C` from a
snapshot read's path). vlog.jsonl: the vault's Workers Logs ({ts, msg}); a working pass is a `vault pass` line without
`leased`. samples.jsonl: the vault's `state/vault` every 120 s ({ts, snaps: {chain: [...]}, owed_turns?: [...]}).

Under `vault-copy-cron` (`decisions/DECISIONS.md`) a working pass is a `vault pass kind=copy` line without `leased`,
the copy invocation's, and the samples' owed sets are `state/vault`'s less what `state/copy` finished
(`tests/m7/wp15/bf87sample.py`). On a log with no `kind=` field, every `vault pass` line counts, as on vault10 to
vault12, whose copies of this script stay in `tests/m7/raw/`.

A turn's gap runs over working passes. It restarts at a pass whose copies tried the turn (a read between the previous
pass and this one), at a pass the turn is known not owed in, and at a pass that tried every owed turn (copy_stop
`done`, or `turns` with at most 40 turns owed, with `held=0`: `in_turns` takes one copy per owed turn round the turns) without it. A turn is known
owed or not at a pass by the last sample at or before the pass that lists owed turns: every sample for snapshot
chains (`snaps`), and samples with `owed_turns` for networks. Where no sample says, the turn counts as owed only
between two of its reads with no full pass between them. Prints JSON: the window, the passes, the worst gap per turn,
and every turn at 8 or more with where its worst gap ran.
"""
import bisect, json, re, sys, time

reads_f, vlog_f, samples_f, lo = sys.argv[1], sys.argv[2], sys.argv[3], int(sys.argv[4])
hi = int(sys.argv[5]) if len(sys.argv) > 5 else 1 << 62
hm = lambda ms: time.strftime('%H:%M:%SZ', time.gmtime(ms / 1000))
fld = lambda m, k: (re.search(' ' + k + r'=(\S+)', m) or [0, None])[1]

passes = {}
for l in open(vlog_f):
    try:
        x = json.loads(l)
    except ValueError:
        continue
    m = x.get('msg') or ''
    if m.startswith('vault pass') and ' leased' not in m and lo <= x['ts'] <= hi:
        passes[x['ts']] = m
# A split vault's feed lines are not copy passes.
if any(' kind=copy ' in m for m in passes.values()):
    passes = {t: m for t, m in passes.items() if ' kind=copy ' in m}
P = sorted(passes)
S = sorted((json.loads(l) for l in open(samples_f)), key=lambda s: s['ts'])
turns_at = lambda t: next((s['turns'] for s in reversed(S) if s['ts'] <= t), 1 << 30)
# `done`: every ready copy was taken and started. `turns`: COPIES_PER_PASS (40) were taken, one per turn round the
# turns, so every owed turn only while 40 or fewer were owed (the last sample's count before the pass).
full = {i for i, t in enumerate(P) if fld(passes[t], 'held') == '0' and (fld(passes[t], 'copy_stop') == 'done'
        or (fld(passes[t], 'copy_stop') == 'turns' and turns_at(t) <= 40))}

tried = {}
for l in open(reads_f):
    r = json.loads(l)
    if lo <= r['ts'] <= hi + 120_000:
        i = bisect.bisect_left(P, r['ts'])
        if i < len(P):
            tried.setdefault(r['turn'], set()).add(i)

chain_samples = [(s['ts'], {'chain:' + c for c in s['snaps']}) for s in S]
net_samples = [(s['ts'], {t for t in s['owed_turns'] if t.startswith('net:')}) for s in S if 'owed_turns' in s]
turns = set(tried) | {t for _, o in chain_samples for t in o} | {t for _, o in net_samples for t in o}


def known(turn, t):
    """True or False when a sample at or before `t` says whether `turn` was owed, else None."""
    ss = chain_samples if turn.startswith('chain:') else net_samples
    i = bisect.bisect_right([s[0] for s in ss], t) - 1
    return None if i < 0 else turn in ss[i][1]


out = {}
for turn in turns:
    hit = tried.get(turn, set())
    worst, run, start = 0, 0, None
    best = (0, None, None)
    for i, t in enumerate(P):
        k = known(turn, t)
        if i in hit or k is False or (i in full and i not in hit):
            run, start = 0, None
            continue
        if k is None:
            # No sample: owed only between two of its reads with no full pass between.
            later = [j for j in hit if j > i]
            if not later or any(f in full for f in range(i, min(later))) or not any(j < i for j in hit):
                run, start = 0, None
                continue
        run += 1
        start = start if start is not None else t
        if run > best[0]:
            best = (run, start, t)
    out[turn] = best

worst = sorted(((g, turn, a, b) for turn, (g, a, b) in out.items()), reverse=True)
print(json.dumps({
    'window': f'{hm(P[0])}-{hm(P[-1])}' if P else None, 'passes': len(P), 'full_passes': len(full),
    'turns': len(out),
    'worst_snapshot_chain': next(([g, t] for g, t, _, _ in worst if t.startswith('chain:')), None),
    'worst_network': next(([g, t] for g, t, _, _ in worst if t.startswith('net:')), None),
    'at_8_or_more': [{'turn': t, 'passes': g, 'from': hm(a), 'to': hm(b)} for g, t, a, b in worst if g >= 8],
}, indent=1))
