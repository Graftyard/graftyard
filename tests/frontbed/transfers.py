#!/usr/bin/env python3
"""F334 phase 3's arm (a) line (`tests/m7/results/f334-front-plan.md`, "Phases", phase 3): after each leader transfer
(`transfers.jsonl`, `transfer.mjs`), the first command answered from the new leader, and how long after the transfer
began. A command's answer names the member that answered (`ok.ack.site`) and that member's clock when it answered
(`ok.ack.sentAt`), from the edge's `frontCommit` lines in `dev.log` (or the run's kept `answers.jsonl.gz`), through
the front or direct. A transfer passes
when the new leader answers a command within LIMIT_MS (2 s) of the transfer's start. The bed runs every script in one
host's workerd, so the leader's clock and `transfer.mjs`'s are one clock to within a turn. A transfer the leader
refused (`Err`) is listed, not judged. Prints one JSON line.

    python3 tests/frontbed/transfers.py $B/runs/<arm>
"""
import gzip
import json
import os
import sys

LIMIT_MS = 2_000


def main(run):
    moves = [json.loads(line) for line in open(os.path.join(run, 'transfers.jsonl')) if line.strip()]
    refused = [m for m in moves if 'to' in m and 'Ok' not in (m.get('answer') or {}).get('transfer', {})]
    moves = [m for m in moves if 'to' in m and 'Ok' in (m.get('answer') or {}).get('transfer', {})]
    answers = []
    kept = os.path.join(run, 'answers.jsonl.gz')
    if os.path.exists(kept):
        for line in gzip.open(kept, 'rt'):
            a = json.loads(line)
            if a['sentAt'] is not None:
                answers.append((a['sentAt'], a['site'], a['via']))
    else:
        for line in open(os.path.join(run, 'dev.log'), errors='replace'):
            if '"frontCommit"' not in line:
                continue
            c = json.loads(line[line.index('{'):])['frontCommit']
            ack = ((c.get('r', {}).get('ok') or {}).get('ok') or {}).get('ack')
            if ack:
                answers.append((ack['sentAt'], ack['site'], c['via']))
    answers.sort()
    rows = []
    for m in moves:
        nxt = [a for a in answers if a[1] == m['to'] and a[0] >= m['at']]
        first = nxt[0] if nxt else None
        ms = first[0] - m['at'] if first else None
        rows.append({'at': m['at'], 'from': m['from'], 'to': m['to'], 'led': (m.get('led') or {}).get('at', 0) - m['at']
                     if m.get('led') else None, 'firstMs': ms, 'firstVia': first[2] if first else None,
                     'pass': ms is not None and ms <= LIMIT_MS})
    print(json.dumps({'transfers': len(rows), 'refused': [m['answer'] for m in refused], 'passed': sum(r['pass'] for r in rows), 'limitMs': LIMIT_MS,
                      'answers': len(answers), 'rows': rows}))


if __name__ == '__main__':
    main(sys.argv[1])
