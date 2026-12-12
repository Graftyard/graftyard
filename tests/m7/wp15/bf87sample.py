#!/usr/bin/env python3
"""BF-87's state sampler, run by bf87v.sh beside its watch loop (vault10 and vault11 ran it as a service of its own;
vault12 ran none, so trygap.py had no owed sets). Reads only: every EVERY seconds (default 120) it gets the vault's
`state/vault` and `state/copy` and appends one line to OUT, which trygap.py reads as samples.jsonl. Under
`vault-copy-cron` a copy is owed while `state/vault` lists it and `state/copy` has not finished it (`done`, `missed`);
`copying` is `state/copy`'s, or `state/vault`'s on a vault from before the split:

    {t, ts, owed, turns, owed_turns, snaps: {chain: [at...]}, copying: [[kind, key, len, parts]...]}

    bf87sample.py <vault bucket> <out.jsonl> <work dir>

Needs CLOUDFLARE_VAULT_ACCOUNT_ID and CLOUDFLARE_VAULT_API_TOKEN, and runs from the repository root
(tests/m5/vaulthosted/r2.py). A failed read appends nothing; bf87v.sh stops the row once OUT is older than 10 minutes.
"""
import json, os, subprocess, sys, time

vault, out, work = sys.argv[1], sys.argv[2], sys.argv[3]
every = int(os.environ.get('EVERY', '120'))
env = dict(os.environ, R2_ACCOUNT=os.environ['CLOUDFLARE_VAULT_ACCOUNT_ID'], R2_TOKEN_VAR='CLOUDFLARE_VAULT_API_TOKEN')
tmp, ctmp = os.path.join(work, 'sample.tmp'), os.path.join(work, 'sample-copy.tmp')
key = lambda c: json.dumps(c, sort_keys=True)
turn = lambda c: f"net:{c['pack']['network']}" if 'pack' in c else f"chain:{c['snapshot']['chain']}"
while True:
    t = int(time.time() * 1000)
    p = subprocess.run(['python3', 'tests/m5/vaulthosted/r2.py', vault, 'get', 'state/vault', tmp], env=env, capture_output=True)
    if p.returncode == 0:
        s = json.load(open(tmp))
        q = subprocess.run(['python3', 'tests/m5/vaulthosted/r2.py', vault, 'get', 'state/copy', ctmp], env=env,
                           capture_output=True)
        cs = json.load(open(ctmp)) if q.returncode == 0 else {}
        finished = {key(c) for c in (cs.get('done') or []) + (cs.get('missed') or [])}
        s['copies'] = [c for c in s['copies'] if key(c) not in finished]
        s['copying'] = cs.get('copying') if 'copying' in cs else s.get('copying')
        snaps = {}
        for c in s['copies']:
            if 'snapshot' in c:
                snaps.setdefault(c['snapshot']['chain'], []).append(c['snapshot']['at'])
        owed = sorted({turn(c) for c in s['copies']})
        line = {'t': time.strftime('%H:%M:%S', time.gmtime(t / 1000)), 'ts': t, 'owed': len(s['copies']),
                'turns': len(owed), 'owed_turns': owed, 'snaps': snaps,
                'copying': [[c['key'].split('/')[0], c['key'].split('/')[-1][:40], c.get('len'), len(c.get('parts', []))]
                            for c in (s.get('copying') or [])]}
        with open(out, 'a') as f:
            f.write(json.dumps(line) + '\n')
    time.sleep(every)
