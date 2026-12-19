#!/usr/bin/env python3
"""F90's token scope check, run by a node action in the private caller's job (`tests/m8/hosted/f90.mjs`), which hands
it the step's environment: a `run:` step gets no job token, an action gets `ACTIONS_RUNTIME_TOKEN`. It asks the launch
service for ACTION (`owner/repo`) at v1 under that token, as the runner does, and then uses the reply's
`authentication.token`: it must read ACTION and its archive, must not read OTHER (a private repository of the same
owner), must not write to ACTION, and must expire about an hour out. Prints statuses only, never a token; exits 1 on
any miss."""
import base64, json, os, sys, time, urllib.error, urllib.request

srv = os.environ["GITHUB_SERVER_URL"].rstrip("/")
action, other = os.environ["ACTION"], os.environ["OTHER"]
# The job token's `orch_id` claim is `{plan}.{job}.{attempt}` (`graftyard_actions::runsvc::orch_id`).
claims = os.environ["ACTIONS_RUNTIME_TOKEN"].split(".")[1]
plan, job, _attempt = json.loads(base64.urlsafe_b64decode(claims + "=" * (-len(claims) % 4)))["orch_id"].rsplit(".", 2)
h = format(int(job), "015x")
path = f"/actions/build/{plan}/jobs/00000000-0000-4001-8{h[:3]}-{h[3:]}/runnerresolve/actions"


def call(method, url, auth, body=None):
    req = urllib.request.Request(url, method=method, data=None if body is None else json.dumps(body).encode())
    req.add_header("authorization", auth)
    req.add_header("user-agent", "graftyard-f90-scope")
    if body is not None:
        req.add_header("content-type", "application/json")
    try:
        with urllib.request.urlopen(req, timeout=60) as r:
            return r.status, r.read()
    except urllib.error.HTTPError as e:
        return e.code, e.read()


s, b = call("POST", srv + path, "Bearer " + os.environ["ACTIONS_RUNTIME_TOKEN"],
            {"actions": [{"action": action, "version": "v1"}]})
out = {"launch": s}
info = json.loads(b).get("actions", {}).get(f"{action}@v1", {}) if s == 200 else {}
auth = info.get("authentication") or {}
tok = auth.get("token")
out["authentication"] = bool(tok)
ok = s == 200 and bool(tok)
if tok:
    exp = auth.get("expires_at", "")
    left = time.mktime(time.strptime(exp[:19], "%Y-%m-%dT%H:%M:%S")) - time.mktime(time.gmtime())
    t = "token " + tok
    out["expires_in_s"] = round(left)
    out["read_action"] = call("GET", f"{srv}/api/v3/repos/{action}", t)[0]
    # As the runner sends it (`ActionManager.cs` `CreateAuthHeader`).
    out["archive"] = call("GET", info["tar_url"], "Bearer " + tok)[0]
    out["read_other"] = call("GET", f"{srv}/api/v3/repos/{other}", t)[0]
    out["write_action"] = call("PUT", f"{srv}/api/v3/repos/{action}/contents/f90-scope.txt", t,
                               {"message": "f90 scope", "content": "eA=="})[0]
    # An hour from the mint, read against the orb's clock: m4a's first run measured 3602 s, the orb about 2 s behind
    # the edge, so the bound allows a minute of skew either way.
    ok = (3300 < left <= 3660 and out["read_action"] == 200 and out["archive"] == 200
          and out["read_other"] == 404 and out["write_action"] in (403, 404))
print("f90-scope " + json.dumps(out, sort_keys=True))
print("f90-scope " + ("PASS" if ok else "FAIL"))
sys.exit(0 if ok else 1)
