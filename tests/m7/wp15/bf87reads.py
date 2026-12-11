#!/usr/bin/env python3
"""BF-87's edge reads for trygap.py (vault10's gap.py fetch, vault11's reads.py): every copy read the install's edge
logged from FROM_MS to now, as `{ts, turn, status, from}` lines (`net:N` from a pack read's `network`, `chain:C` from a
snapshot read's path). Refetches the whole window each run, since Workers Logs arrive late (vault11: 31 reads at
07:32Z appeared after a later fetch had passed them).

    bf87reads.py <edge script> <from ms> <out.jsonl>

Needs CLOUDFLARE_ACCOUNT_ID and CLOUDFLARE_API_TOKEN (the install account).
"""
import json, os, sys, time, urllib.request

script, since, out = sys.argv[1], int(sys.argv[2]), sys.argv[3]
a, t = os.environ['CLOUDFLARE_ACCOUNT_ID'], os.environ['CLOUDFLARE_API_TOKEN']
url = f'https://api.cloudflare.com/client/v4/accounts/{a}/workers/observability/telemetry/query'
now = int(time.time() * 1000)
rows = []
for kind in ('/export/packs/', '/snapshots'):
    f = [{'key': '$workers.scriptName', 'operation': 'eq', 'type': 'string', 'value': script},
         {'key': '$workers.event.request.url', 'operation': 'includes', 'type': 'string', 'value': kind}]
    at, step = since, 5 * 60000
    while at < now:
        b = min(now, at + step)
        body = {'queryId': 'bf87-reads', 'timeframe': {'from': at, 'to': b}, 'view': 'events', 'limit': 1000,
                'parameters': {'filters': f, 'limit': 1000}}
        r = urllib.request.Request(url, data=json.dumps(body).encode(), method='POST',
                                   headers={'Authorization': f'Bearer {t}', 'Content-Type': 'application/json'})
        ev = json.load(urllib.request.urlopen(r, timeout=120))['result']['events']['events']
        if len(ev) >= 1000 and step > 60000:
            step //= 2
            continue
        for e in ev:
            w = e['$workers']['event']
            s = w.get('search', {})
            u = (w.get('request') or {}).get('url', '')
            if kind == '/snapshots':
                if '/export/chains/' not in u:
                    continue
                turn = 'chain:' + u.split('/export/chains/')[1].split('/')[0].replace('%3A', ':')
            else:
                turn = f"net:{s.get('network')}"
            rows.append({'ts': e['timestamp'], 'turn': turn, 'status': (w.get('response') or {}).get('status'),
                         'from': s.get('from')})
        at = b
rows.sort(key=lambda r: r['ts'])
open(out, 'w').write(''.join(json.dumps(r) + '\n' for r in rows))
print(json.dumps({'reads': len(rows), 'from': since, 'to': now}))
