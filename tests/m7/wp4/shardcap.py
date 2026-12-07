#!/usr/bin/env python3
"""Ops/s of the git cache container for BF-62's git data writes, on N CPUs (taskset), at a given ref count
(`tests/m7/results/m7-wp4-bf62.md`, "Git data trace").

  (cd containers/git/server && go build -o /tmp/gs .)
  [GRAPH=1] python3 tests/m7/wp4/shardcap.py /tmp/gs --cpus 0 --refs 0,3000 --secs 10 --conc 4,8 [--ops ref,pack]

Runs the container's server natively on the CPUs `--cpus` names (`taskset -c`), seeds network 1 with a 50-commit main
and R branch refs (one commit each, as BF-62's load leaves them), with GRAPH=1 a commit-graph over them, then
measures each op alone at each concurrency: `ref` (a detail-only `disk=1` validate, as a REST ref write sends), `pack`
(a one-commit pack validate, as `POST git/trees` and `git/commits` send), `ingest` (a committed pack with its body, as
each other site's catch-up ingests it) and `refs` (POST /refs of one ref, as a catch-up applies it).
"""
import argparse, hashlib, json, os, subprocess, tempfile, threading, time, urllib.request

ZERO = "0" * 40

def git(cwd, *a, stdin=None):
    return subprocess.run(["git", *a], cwd=cwd, input=stdin, capture_output=True, check=True,
                          env={**os.environ, "GIT_AUTHOR_NAME": "b", "GIT_AUTHOR_EMAIL": "b@b",
                               "GIT_COMMITTER_NAME": "b", "GIT_COMMITTER_EMAIL": "b@b"}).stdout

def post(url, body=b"", method="POST"):
    r = urllib.request.Request(url, data=body, method=method)
    with urllib.request.urlopen(r, timeout=300) as x:
        return x.status, x.read()

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("bin"); ap.add_argument("--cpus", default="0"); ap.add_argument("--refs", default="0")
    ap.add_argument("--secs", type=float, default=15); ap.add_argument("--conc", default="4,8")
    ap.add_argument("--ops", default="ref,pack,ingest,refs")
    a = ap.parse_args()
    for nrefs in [int(x) for x in a.refs.split(",")]:
        run(a, nrefs)

def run(a, nrefs):
    wt = tempfile.mkdtemp(prefix="shardcap-")
    git(wt, "init", "-q", "-b", "main")
    imp, mark = [], 0
    for i in range(50):
        mark += 1
        d = f"file {i}\n".encode() * 20
        imp.append(f"commit refs/heads/main\nmark :{mark}\ncommitter b <b@b> {1700000000+i} +0000\ndata 2\nc\n"
                   f"{f'from :{mark-1}' + chr(10) if i else ''}M 644 inline src/f{i%20}.txt\ndata {len(d)}\n".encode() + d + b"\n")
    main_mark = mark
    # The seeded branches (BF-62's load/<run>-<i>-<n>), each one commit off main, and 4,000 more for the ops below.
    total = nrefs + 4000
    for j in range(total):
        d = f"b{j}\n".encode()
        imp.append(f"commit refs/heads/load/x{j}\ncommitter b <b@b> {1700001000+j} +0000\ndata 2\np\nfrom :{main_mark}\n"
                   f"M 644 inline load/x{j}.txt\ndata {len(d)}\n".encode() + d + b"\n")
    git(wt, "fast-import", "--quiet", stdin=b"".join(imp))
    tip_main = git(wt, "rev-parse", "main").decode().strip()
    tips = dict(l.split()[::-1] for l in git(wt, "for-each-ref", "--format=%(objectname) %(refname)", "refs/heads/load").decode().split("\n") if l)
    names = [f"refs/heads/load/x{j}" for j in range(total)]
    seeded, spare = names[:nrefs], names[nrefs:]
    seed_revs = (tip_main + "\n" + "\n".join(tips[n] for n in seeded) + "\n").encode()
    seed = git(wt, "pack-objects", "--stdout", "--revs", "-q", stdin=seed_revs)
    # One pack a spare branch: its commit, tree and blob, not thin (as /objects writes for a tree or commit).
    packs = [git(wt, "pack-objects", "--stdout", "--revs", "-q", stdin=f"{tips[n]}\n^{tip_main}\n".encode()) for n in spare]

    data = tempfile.mkdtemp(prefix="shardcap-data-")
    port = 19000 + os.getpid() % 500
    srv = subprocess.Popen(["taskset", "-c", a.cpus, a.bin], env={**os.environ, "GRAFT_DATA": data, "GRAFT_LISTEN": f"127.0.0.1:{port}"},
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    base = f"http://127.0.0.1:{port}"
    try:
        for _ in range(100):
            try: post(base + "/health", method="GET"); break
            except Exception: time.sleep(0.1)
        post(base + "/init?net=1")
        post(base + f"/ingest?net=1&sha256={hashlib.sha256(seed).hexdigest()}", seed)
        post(base + "/refs?net=1", (f"{tip_main} refs/heads/main\n" + "".join(f"{tips[n]} {n}\n" for n in seeded)).encode(), "PUT")
        if os.environ.get("GRAPH"):
            git(os.path.join(data, "1.git"), "commit-graph", "write", "--reachable", "--split", "--no-progress")
        nxt = [0]; lock = threading.Lock()
        for op in a.ops.split(","):
            for conc in [int(c) for c in a.conc.split(",")]:
                lat, errs = [], []
                stop = time.monotonic() + a.secs
                def one():
                    with lock:
                        i = nxt[0] % len(spare); nxt[0] += 1
                    n, p = spare[i], packs[i]
                    if op == "ref":
                        det = f"{tip_main} {ZERO} {n}-r{nxt[0]}\n".encode()
                        post(base + f"/validate?net=1&tipsn=0&detailn={len(det)}&disk=1", det)
                    elif op == "pack":
                        post(base + "/validate?net=1&tipsn=1&disk=1", b"\n" + p)
                    elif op == "ingest":
                        post(base + f"/ingest?net=1&sha256={hashlib.sha256(p).hexdigest()}", p)
                    else:
                        post(base + "/refs?net=1", f"{tip_main} {n}-f{nxt[0]}\n".encode())
                def worker():
                    while time.monotonic() < stop:
                        t = time.monotonic()
                        try: one()
                        except Exception as e: errs.append(str(e)[:120]); continue
                        lat.append(time.monotonic() - t)
                t0 = time.monotonic()
                ts = [threading.Thread(target=worker) for _ in range(conc)]
                [t.start() for t in ts]; [t.join() for t in ts]
                wall = time.monotonic() - t0
                lat.sort()
                q = lambda f: round(lat[min(len(lat)-1, int(f*len(lat)))]*1000) if lat else None
                print(json.dumps({"cpus": a.cpus, "refs": nrefs, "op": op, "conc": conc, "n": len(lat), "errors": len(errs),
                                  "err": errs[:1], "per_s": round(len(lat)/wall, 1), "p50_ms": q(.5), "p99_ms": q(.99)}), flush=True)
    finally:
        srv.terminate(); srv.wait()
        subprocess.run(["rm", "-rf", wt, data])

if __name__ == "__main__":
    main()
