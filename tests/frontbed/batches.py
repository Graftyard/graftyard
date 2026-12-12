#!/usr/bin/env python3
"""Phase 2's front-bed numbers for one arm (`tests/m7/results/f334-front-plan.md`, "Phases", phase 2): the leader's
open client handlers (`clientBound.open` in each 10 s `/stats` poll of `watch.jsonl`, the leader's only), and the
fronts' windows (`frontBatch` lines in `front-dev.log` or `dev.log`: commands a window, and how it went: `many` as
one `/commit_many`, `one` alone, `each` sent again one `/commit` a command). Prints one JSON line.

    python3 tests/frontbed/batches.py $B/runs/<arm>
"""
import json
import os
import sys
from collections import Counter


def pct(xs, p):
    xs = sorted(xs)
    return xs[min(len(xs) - 1, int(len(xs) * p))] if xs else None


def main(run):
    opens = []
    for line in open(os.path.join(run, 'watch.jsonl')):
        w = json.loads(line).get('watch')
        if not w or 'bound' not in w:
            continue
        for (_, role, _), b in zip(w['roles'], w['bound']):
            if role == 'leader' and b:
                opens.append(b[0])
    sizes, how, ms = [], Counter(), []
    for name in ('front-dev.log', 'dev.log'):
        path = os.path.join(run, name)
        if not os.path.exists(path):
            continue
        for line in open(path, errors='replace'):
            if '"frontBatch"' not in line:
                continue
            b = json.loads(line[line.index('{'):])['frontBatch']
            sizes.append(b['n'])
            how[b['how']] += 1
            ms.append(b['ms'])
    print(json.dumps({
        'leaderOpen': {'n': len(opens), 'p50': pct(opens, .5), 'p99': pct(opens, .99), 'max': max(opens, default=None)},
        'windows': len(sizes), 'commands': sum(sizes), 'how': dict(how),
        'perWindow': {'p50': pct(sizes, .5), 'p99': pct(sizes, .99), 'max': max(sizes, default=None)},
        'sendMs': {'p50': pct(ms, .5), 'p99': pct(ms, .99)},
    }))


if __name__ == '__main__':
    main(sys.argv[1])
