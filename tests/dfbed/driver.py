#!/usr/bin/env python3
"""dfbed's driver (`run.sh`): `detail-fanout`'s spread and its same-ref ordering, on a local bed.

    python3 tests/dfbed/driver.py <front url> <bed dir>

Pushes `main` to capa/r with git (two commits), reads the repository's leader from each site's `/status`, and asks it
for k = K (`/bench_seed {"fanout": K}`, default 4). It then sends, from WORKERS threads for N rounds (default 4 and 30),
BF-62's branch writes: `POST git/refs` at main's tip, `POST git/trees` and `POST git/commits` on main, and
`PATCH git/refs` to that commit, the write the git cache's `behind` holds for a catch-up. Then RACES times (default 20)
it creates a branch at main, makes two commits on main, and sends both `PATCH`es from the same old tip at once.

Counts come from site 0's first shard's test-faults `fanoutFwd` lines in workerd's log (`<bed>/dev.log`): each names
the pool shard object, whether it was a REST ref write (`detail`), and the status the pool shard answered. Writes
`<bed>/dfbed.json` and prints a summary. Exit 1 unless:
  - every branch write answered 2xx (a 503 retried at most twice, as the load's client does);
  - REST ref writes were forwarded to at least min(2, K - 1) pool shards, with no pool shard over 75% of them;
  - under 10% of their forwards came back (409 or 503);
  - no race applied both PATCHes: at most one answered 200, and the branch reads that one's commit (or main when
    neither did). The summary counts the races whose two validates went to two shard objects (`races_split`).
"""
import hashlib, json, os, re, subprocess, sys, tempfile, threading, time, urllib.error, urllib.parse, urllib.request

F, B = sys.argv[1], sys.argv[2]
K = int(os.environ.get("K", "4"))
WORKERS, N, RACES = int(os.environ.get("WORKERS", "4")), int(os.environ.get("N", "30")), int(os.environ.get("RACES", "20"))
seed = json.load(open(f"{B}/seed.json"))["capa"]
V3 = f"{F}/api/v3/repos/capa/{seed['repo']}"
UA = "graftyard-dfbed/1"


def call(method, url, body=None, retries=2):
    data = None if body is None else json.dumps(body).encode()
    for i in range(retries + 1):
        req = urllib.request.Request(url, data=data, method=method, headers={
            "authorization": f"token {seed['token']}", "user-agent": UA, "content-type": "application/json"})
        try:
            with urllib.request.urlopen(req, timeout=120) as r:
                return r.status, json.loads(r.read() or b"null")
        except urllib.error.HTTPError as e:
            text = e.read().decode(errors="replace")
            if e.code == 503 and i < retries:
                time.sleep(1 + i)
                continue
            return e.code, text[:300]
    return 0, None


def member(site, path, body=None):
    url = f"{F}/m?site={site}&chain=repo:{seed['id']}&path={urllib.parse.quote(path)}"
    req = urllib.request.Request(url, data=None if body is None else json.dumps(body).encode(),
                                 method="GET" if body is None else "POST", headers={"user-agent": UA})
    with urllib.request.urlopen(req, timeout=60) as r:
        return json.loads(r.read())


def push_main():
    d = tempfile.mkdtemp()
    ask = os.path.join(d, "askpass.sh")
    with open(ask, "w") as f:
        f.write(f"#!/bin/sh\ncase \"$1\" in Username*) echo capa;; *) cat {B}/token.txt;; esac\n")
    os.chmod(ask, 0o700)
    with open(f"{B}/token.txt", "w") as f:
        f.write(seed["token"])
    os.chmod(f"{B}/token.txt", 0o600)
    env = dict(os.environ, GIT_ASKPASS=ask, GIT_TERMINAL_PROMPT="0", GIT_AUTHOR_NAME="df", GIT_AUTHOR_EMAIL="df@x",
               GIT_COMMITTER_NAME="df", GIT_COMMITTER_EMAIL="df@x")
    g = lambda *a: subprocess.run(["git", "-C", d, *a], env=env, capture_output=True, text=True, check=True)
    g("init", "-q", "-b", "main")
    for i in range(2):
        open(os.path.join(d, f"f{i}"), "w").write(f"{i}\n")
        g("add", "-A")
        g("commit", "-qm", f"c{i}")
    g("push", "-q", f"{F}/capa/{seed['repo']}.git", "main")
    return g("rev-parse", "HEAD").stdout.strip()


def commit_on(main, name):
    s, t = call("POST", f"{V3}/git/trees", {"base_tree": main, "tree": [
        {"path": f"load/{name}.txt", "mode": "100644", "type": "blob", "content": f"{name}\n"}]})
    if s != 201:
        return s, None
    s, c = call("POST", f"{V3}/git/commits", {"message": name, "tree": t["sha"], "parents": [main]})
    return s, (c or {}).get("sha") if s == 201 else None


main = push_main()
leader = next(s for s in (0, 1, 2) if member(s, "/status").get("role") == "leader")
# k steps only onto pool slots that answer warm (`warm_step`); a cold slot catches up once asked, so ask again.
for _ in range(30):
    ask = member(leader, "/bench_seed", {"fanout": K})
    if ask.get("k") == K:
        break
    time.sleep(2)
print(json.dumps({"main": main, "leader": leader, "fanout": ask}))
if ask.get("k") != K:
    sys.exit(f"k stayed {ask.get('k')}, not {K}")
# The first shard reads k at its next catch-up and its slots from its next report or renewal: the first push does both.
codes, lock = {}, threading.Lock()


def note(kind, s):
    with lock:
        codes.setdefault(kind, {}).setdefault(str(s), 0)
        codes[kind][str(s)] += 1


def branch_writes(w):
    for i in range(N):
        b = f"df/w{w}-{i}"
        s, _ = call("POST", f"{V3}/git/refs", {"ref": f"refs/heads/{b}", "sha": main})
        note("ref", s)
        s, sha = commit_on(main, b.replace("/", "-"))
        note("commit", s)
        if sha:
            s, _ = call("PATCH", f"{V3}/git/refs/heads/{b}", {"sha": sha})
            note("patch", s)


ts = [threading.Thread(target=branch_writes, args=(w,)) for w in range(WORKERS)]
[t.start() for t in ts]
[t.join() for t in ts]

races = []
for r in range(RACES):
    b = f"df/race{r}"
    s, _ = call("POST", f"{V3}/git/refs", {"ref": f"refs/heads/{b}", "sha": main})
    (_, x), (_, y) = commit_on(main, f"race{r}x"), commit_on(main, f"race{r}y")
    got = {}
    pair = [threading.Thread(target=lambda sha=sha: got.__setitem__(sha, call("PATCH", f"{V3}/git/refs/heads/{b}",
                                                                           {"sha": sha}, retries=0)[0]))
            for sha in (x, y)]
    [t.start() for t in pair]
    [t.join() for t in pair]
    s, ref = call("GET", f"{V3}/git/ref/heads/{b}")
    tip = (ref or {}).get("object", {}).get("sha") if s == 200 else None
    # The id the edge names each PATCH's validate with (`detailid`): its detail line's SHA-256, cut to 20 bytes.
    ids = {k: hashlib.sha256(f"{sha} {main} refs/heads/{b}\n".encode()).hexdigest()[:40] for k, sha in (("x", x), ("y", y))}
    races.append({"create": s, "x": got.get(x), "y": got.get(y), "ids": ids,
                  "tip_is": "x" if tip == x else "y" if tip == y else "main" if tip == main else tip})

fwd = []
for line in open(f"{B}/dev.log", errors="replace"):
    m = re.search(r'\{"fanoutFwd":.*\}', line)
    if m:
        fwd.append(json.loads(m.group(0))["fanoutFwd"])
detail = [f for f in fwd if f["detail"] and f["net"] == seed["id"]]
per = {}
for f in detail:
    per.setdefault(f["to"], {}).setdefault(str(f["status"]), 0)
    per[f["to"]][str(f["status"])] += 1
back = sum(1 for f in detail if f["status"] in (0, 409, 503))
ok_writes = all(all(c.startswith("2") for c in v) for v in codes.values())
spread_ok = len(per) >= min(2, K - 1) and bool(detail) and max(sum(v.values()) for v in per.values()) <= 0.75 * len(detail)
back_ok = bool(detail) and back < 0.1 * len(detail)
# A wrong accept: both PATCHes answered 200, or one answered 200 and the branch holds the other's commit (or main).
def wrong(r):
    oks = [k for k in ("x", "y") if r[k] == 200]
    return len(oks) > 1 or (len(oks) == 1 and r["tip_is"] != oks[0]) or r["tip_is"] not in ("x", "y", "main")
bad_races = [r for r in races if wrong(r)]
# Where each race's two validates went: a race counts as split when they went to two shard objects.
to = {f["id"]: f["to"] for f in fwd if f.get("id")}
for r in races:
    r["shards"] = [to.get(r["ids"][k], "first") for k in ("x", "y")]
split = sum(1 for r in races if r["shards"][0] != r["shards"][1])
out = {"codes": codes, "forwards": {"detail": len(detail), "back": back, "per_shard": per,
                                    "pack": sum(1 for f in fwd if not f["detail"])},
       "races": races, "bad_races": bad_races, "races_split": split,
       "races_one_200": sum(1 for r in races if [r["x"], r["y"]].count(200) == 1),
       "pass": {"writes": ok_writes, "spread": spread_ok, "back": back_ok, "races": not bad_races}}
json.dump(out, open(f"{B}/dfbed.json", "w"), indent=1)
print(json.dumps({k: out[k] for k in ("codes", "forwards", "races_split", "races_one_200", "pass")}, indent=1))
print(json.dumps({"races": [(r["x"], r["y"], r["tip_is"], *r["shards"]) for r in races]}))
sys.exit(0 if all(out["pass"].values()) else 1)
