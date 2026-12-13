#!/usr/bin/env python3
"""F334 phase 3's arm (a) line (`tests/m7/results/f334-front-plan.md`, "Phases", phase 3): after each leader transfer
(`transfers.jsonl`, `transfer.mjs`), the first command answered from the new leader, and how long after the transfer
began (`firstMs`) and after the new leader first reported leading (`afterLedMs`, `transfer.mjs`'s `led`). A command's
answer names the member that answered (`ok.ack.site`) and that member's clock when it answered (`ok.ack.sentAt`),
from the edge's `frontCommit` lines in `dev.log`, the run's kept `answers.jsonl.gz`, or a hosted row's `frontAck` lines
in `logs/edge.jsonl` (`FRONT_AUDIT=ack`), through the front or direct.
A transfer passes when the new leader answers a command within LIMIT_MS (2 s) of its election (the lead's ruling,
2026-12-12). `oldFrontAfterLed` counts commands the old leader answered through a front after that election, the
`group-front` flip's case. On the bed every script runs in one host's workerd, so the leader's clock and
`transfer.mjs`'s are one clock to within a turn; hosted, the leader's clock may trail the poller's by its turn
(F360), which makes `afterLedMs` read short, never long. A transfer the leader refused (`Err`) is listed, not judged.
Prints one JSON line.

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
    elif os.path.exists(os.path.join(run, 'dev.log')):
        for line in open(os.path.join(run, 'dev.log'), errors='replace'):
            if '"frontCommit"' not in line:
                continue
            c = json.loads(line[line.index('{'):])['frontCommit']
            ack = ((c.get('r', {}).get('ok') or {}).get('ok') or {}).get('ack')
            if ack:
                answers.append((ack['sentAt'], ack['site'], c['via']))
    else:
        # A hosted row: the edge's Workers Logs (`run7.sh logs`), which parse each `FRONT_AUDIT=ack` line into `source`;
        # `edge-load.jsonl`, pulled a second at a time, when the row has it, since a minute's pull caps at 2,000 events.
        logs = os.path.join(run, 'logs', 'edge-load.jsonl')
        for line in open(logs if os.path.exists(logs) else os.path.join(run, 'logs', 'edge.jsonl')):
            a = (json.loads(line).get('source') or {}).get('frontAck')
            if a and a.get('sentAt') is not None:
                answers.append((a['sentAt'], a['site'], a['via']))
    answers.sort()
    rows = []
    for m in moves:
        nxt = [a for a in answers if a[1] == m['to'] and a[0] >= m['at']]
        first = nxt[0] if nxt else None
        ms = first[0] - m['at'] if first else None
        led = (m.get('led') or {}).get('at')
        after_led = first[0] - led if first and led else None
        # Answers between the transfer and the new leader's first, by the site that answered and the path: a command
        # the old leader answered through its site's front after the election is the flip's case.
        gap = [a for a in answers if m['at'] <= a[0] < (first[0] if first else m['at'] + 10_000)]
        old_front = sum(1 for a in gap if a[1] == m['from'] and a[2] == 'front' and led and a[0] >= led)
        rows.append({'at': m['at'], 'from': m['from'], 'to': m['to'], 'led': led - m['at'] if led else None,
                     'firstMs': ms, 'afterLedMs': after_led, 'firstVia': first[2] if first else None,
                     'oldFrontAfterLed': old_front,
                     'pass': after_led is not None and after_led <= LIMIT_MS})
    print(json.dumps({'transfers': len(rows), 'refused': [m['answer'] for m in refused], 'passed': sum(r['pass'] for r in rows), 'limitMs': LIMIT_MS,
                      'answers': len(answers), 'rows': rows}))


if __name__ == '__main__':
    main(sys.argv[1])
