#!/usr/bin/env python3
"""One line of the export feed's state for a WP7 row's plan-wait (`tests/m7/results/f309-window-plan.md`, "The
2026-12-07 starts"), read with the accounts' API tokens the row already holds, and written to stdout as JSON:

- `export`: the source's export bucket (`$P-src-export`): how many `export/` objects, the newest key, and whether
  `export-state` exists. Nothing there means the source wrote no round;
- `vault`: the vault bucket's `state/status` object (the vault's last pass: `at`, `lag_ms`, `error`) and its `feed/`
  count. Objects in `export` and none in `feed/` means the vault missed them;
- `logs`: from Workers Logs, site A's scheduled invocations (which crons fired) and its last `export feed` line since
  FROM_ISO. A cron that has not fired is a trigger not yet propagated (up to 15 minutes after a deploy [doc]).

    feeddiag.py PREFIX FROM_ISO

Needs CLOUDFLARE_ACCOUNT_ID, CLOUDFLARE_API_TOKEN, CLOUDFLARE_VAULT_ACCOUNT_ID and CLOUDFLARE_VAULT_API_TOKEN, sent
as headers only; GRAFTYARD_CF_API replaces the API's base (the drills' stub). Never fails: a read that fails is
recorded as its error.
"""
import datetime, json, os, subprocess, sys, urllib.request

P, FROM = sys.argv[1], sys.argv[2]
API = os.environ.get("GRAFTYARD_CF_API", "https://api.cloudflare.com/client/v4")
R2 = os.path.join(os.path.dirname(os.path.abspath(__file__)), "../../m5/vaulthosted/r2.py")
out = {"at": datetime.datetime.now(datetime.UTC).strftime("%Y-%m-%dT%H:%M:%SZ")}


def r2(acct_var, tok_var, bucket, *args):
    env = dict(os.environ, R2_ACCOUNT=os.environ[acct_var], R2_TOKEN_VAR=tok_var)
    return subprocess.run(["python3", R2, bucket, *args], env=env, capture_output=True, text=True, timeout=60)


def snap(acct_var, tok_var, bucket, path):
    r = r2(acct_var, tok_var, bucket, "snap", path)
    if r.returncode != 0 or not os.path.exists(path):
        raise RuntimeError((r.stdout + r.stderr).strip()[-200:])
    keys = json.load(open(path)); os.remove(path)
    return keys


tmp = f"/tmp/feeddiag-{os.getpid()}.json"
try:
    k = snap("CLOUDFLARE_ACCOUNT_ID", "CLOUDFLARE_API_TOKEN", f"{P}-src-export", tmp)
    ex = sorted(x for x in k if x.startswith("export/"))
    out["export"] = {"objects": len(ex), "newest": ex[-1] if ex else None, "state": "export-state" in k}
except Exception as e:
    out["export"] = {"error": str(e)[:200]}
try:
    k = snap("CLOUDFLARE_VAULT_ACCOUNT_ID", "CLOUDFLARE_VAULT_API_TOKEN", f"{P}-vault", tmp)
    v = {"feed": sum(x.startswith("feed/") for x in k), "objects": len(k)}
    if "state/status" in k:
        r2("CLOUDFLARE_VAULT_ACCOUNT_ID", "CLOUDFLARE_VAULT_API_TOKEN", f"{P}-vault", "get", "state/status", tmp)
        try:
            v["status"] = json.load(open(tmp))
        finally:
            os.path.exists(tmp) and os.remove(tmp)
    out["vault"] = v
except Exception as e:
    out["vault"] = {"error": str(e)[:200]}


def logs(filters):
    now = int(datetime.datetime.now(datetime.UTC).timestamp() * 1000)
    frm = int(datetime.datetime.fromisoformat(FROM.replace("Z", "+00:00")).timestamp() * 1000)
    body = {"queryId": "feeddiag", "timeframe": {"from": frm, "to": now}, "view": "events", "limit": 100,
            "parameters": {"filters": [{"key": "$metadata.service", "operation": "eq", "type": "string",
                                        "value": f"{P}-src-site-a"}, *filters]}}
    req = urllib.request.Request(f"{API}/accounts/{os.environ['CLOUDFLARE_ACCOUNT_ID']}/workers/observability/telemetry/query",
                                 data=json.dumps(body).encode(), method="POST",
                                 headers={"authorization": f"Bearer {os.environ['CLOUDFLARE_API_TOKEN']}",
                                          "content-type": "application/json"})
    ev = json.load(urllib.request.urlopen(req, timeout=60)).get("result", {}).get("events", {}).get("events", [])
    t = lambda e: datetime.datetime.fromtimestamp(e["timestamp"] / 1000, datetime.UTC).strftime("%H:%M:%S")
    return sorted(ev, key=lambda e: e["timestamp"]), t


try:
    ev, t = logs([{"key": "$workers.eventType", "operation": "eq", "type": "string", "value": "scheduled"}])
    crons = {}
    for e in ev:
        c = ((e.get("$workers") or {}).get("event") or {}).get("cron")
        if c:
            crons.setdefault(t(e), c)
    feed, t = logs([{"key": "$metadata.message", "operation": "includes", "type": "string", "value": "export feed"}])
    last = [e for e in feed if "idle" not in (e.get("$metadata") or {}).get("message", "")]
    out["logs"] = {"crons_fired": [f"{k} {v}" for k, v in sorted(crons.items())],
                   "export_rounds": len(feed),
                   "last_written": (f"{t(last[-1])} {last[-1]['$metadata']['message'][:160]}" if last else None)}
except Exception as e:
    out["logs"] = {"error": str(e)[:200]}
print(json.dumps(out, sort_keys=True))
