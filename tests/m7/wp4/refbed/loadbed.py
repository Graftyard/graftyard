#!/usr/bin/env python3
"""The real shard server (containers/git/server) under BF-62's git mix at N refs.

One network (7) is seeded with main (200 commits) and N refs at distinct commits over ~218 packs, as the leader held
them (tags, refs/pull/*/head, load/*). Then for DURATION seconds, against the running server:
  - detail validates, as REST ref writes send them (tipsn=0, detailn, no pack): creates at main with disk=1, and
    PATCH-shaped fast-forwards to commits already on the disk, at DETAIL_RATE a second;
  - pack validates, as `POST git/trees` and `git/commits` send them (tipsn=1, a 3-object pack), at PACK_RATE;
  - a catch-up every CATCHUP_S: /ingest-batch of the packs validated since, then POST /refs with the period's
    creates, deletes and tags;
  - an upload-pack advertisement (/info-refs) every ADV_S.
Prints per-kind latency per 30 s window and the server's /load queue depth."""
import hashlib, http.client, json, os, random, shutil, subprocess, sys, threading, time

PORT = int(os.environ.get("PORT", "18080"))
# BED: scratch space for the repositories; SERVER: the shard-server binary (`go build -o $BED/shard-server .` in
# containers/git/server).
BED = os.environ.get("BED", "/tmp/refbed")
SERVER = os.environ.get("SERVER", f"{BED}/shard-server")
N = int(sys.argv[1])
DURATION = int(os.environ.get("DURATION", "300"))
DETAIL_RATE = float(os.environ.get("DETAIL_RATE", "15"))
PACK_RATE = float(os.environ.get("PACK_RATE", "15"))
CATCHUP_S = float(os.environ.get("CATCHUP_S", "2"))
ADV_S = float(os.environ.get("ADV_S", "5"))
PACKS = int(os.environ.get("PACKS", "218"))
REPACK = "" if os.environ.get("REPACK", "1") == "1" else "&repack=0"
DATA = f"{BED}/data{N}"
ZERO = "0" * 40


def git(*a, cwd=None, stdin=None, text=True):
    p = subprocess.run(["git", *a], cwd=cwd, input=stdin, capture_output=True, text=text)
    if p.returncode:
        raise SystemExit(f"git {a[:2]}: {p.stderr[:300]}")
    return p.stdout


def req(method, path, body=b"", timeout=300):
    c = http.client.HTTPConnection("127.0.0.1", PORT, timeout=timeout)
    c.request(method, path, body=body)
    r = c.getresponse()
    b = r.read()
    c.close()
    return r.status, b


def seed(rp):
    git("config", "gc.auto", "0", cwd=rp)
    fi, mark = [], 1
    fi.append("blob\nmark :1\ndata 2\nx\n"); mark = 2
    prev = None
    for i in range(200):
        msg = f"m{i}"
        c = f"commit refs/heads/main\nmark :{mark}\ncommitter a <a@b> {1700000000+i} +0000\ndata {len(msg)}\n{msg}\n"
        if prev:
            c += f"from :{prev}\n"
        c += f"M 100644 :1 main/f{i%50}\n"
        fi.append(c); prev = mark; mark += 1
    git("-c", "fastimport.unpackLimit=0", "fast-import", "--quiet", cwd=rp, stdin="".join(fi))
    main = git("rev-parse", "refs/heads/main", cwd=rp).strip()
    git("symbolic-ref", "HEAD", "refs/heads/main", cwd=rp)
    # N refs at their own commits, a third each tags, pull heads and load branches, in PACKS fast-import runs.
    kinds = ["refs/tags/cal-r{i:06d}", "refs/pull/{i}/head", "refs/heads/load/seed-{i:06d}"]
    per = max(1, N // PACKS)
    for start in range(0, N, per):
        fi = []
        for i in range(start, min(N, start + per)):
            ref = kinds[i % 3].format(i=i)
            fi.append(f"blob\nmark :{2*i+1}\ndata {len(str(i))+1}\n{i}\n\n")
            fi.append(f"commit {ref}\nmark :{2*i+2}\ncommitter a <a@b> {1710000000+i} +0000\n"
                      f"data 2\nb\nfrom {main}\nM 100644 :{2*i+1} load/b{i}.txt\n")
        git("-c", "fastimport.unpackLimit=0", "fast-import", "--quiet", cwd=rp, stdin="".join(fi))
    return main


def make_objects(main, n, scratch):
    """n commits off main, each with its own blob and tree, as thin 3-object packs, plus their ids."""
    shutil.rmtree(scratch, True)
    git("init", "-q", "--bare", scratch)
    git("fetch", "-q", f"{DATA}/7.git", "refs/heads/main:refs/heads/main", cwd=scratch)
    fi = []
    for i in range(n):
        fi.append(f"blob\nmark :{2*i+1}\ndata {len(str(i))+6}\nnew {i}\n\n")
        fi.append(f"commit refs/new/c{i}\nmark :{2*i+2}\ncommitter a <a@b> {1720000000+i} +0000\n"
                  f"data 2\nn\nfrom {main}\nM 100644 :{2*i+1} new/c{i}.txt\n")
    git("fast-import", "--quiet", cwd=scratch, stdin="".join(fi))
    out = []
    for l in git("for-each-ref", "--format=%(objectname) %(refname)", "refs/new/", cwd=scratch).splitlines():
        oid, _ = l.split()
        pack = subprocess.run(["git", "pack-objects", "--stdout", "--revs", "--thin", "-q"], cwd=scratch,
                              input=f"{oid}\n^{main}\n".encode(), capture_output=True, check=True).stdout
        out.append((oid, pack))
    return out


class Stats:
    def __init__(self):
        self.lock = threading.Lock()
        self.rows = []  # (t, kind, ms, status)

    def add(self, kind, ms, status):
        with self.lock:
            self.rows.append((time.time(), kind, ms, status))


def detail(updates, disk):
    body = "".join(f"{n} {o} {r}\n" for n, o, r in updates).encode()
    q = f"/validate?net=7&tipsn=0&detailn={len(body)}" + ("&disk=1" if disk else "")
    return req("POST", q, body)


def main():
    shutil.rmtree(DATA, True)
    os.makedirs(DATA)
    env = dict(os.environ, GRAFT_DATA=DATA, GRAFT_LISTEN=f"127.0.0.1:{PORT}", GRAFT_DISK_BYTES=str(64 << 30))
    srv = subprocess.Popen([SERVER], env=env, stdout=open(f"{DATA}.log", "w"), stderr=subprocess.STDOUT)
    try:
        for _ in range(50):
            try:
                req("GET", "/health"); break
            except OSError:
                time.sleep(0.1)
        assert req("POST", "/init?net=7")[0] == 200
        rp = f"{DATA}/7.git"
        t0 = time.time()
        main_oid = seed(rp)
        # MIDX=1: a multi-pack-index over the seeded packs, as a shard's ingests write one every 50 (midxAfterIngest).
        if os.environ.get("MIDX") == "1":
            git("multi-pack-index", "write", cwd=rp)
        npacks = len([f for f in os.listdir(f"{rp}/objects/pack") if f.endswith(".pack")])
        nrefs = len(git("for-each-ref", "--format=%(refname)", cwd=rp).splitlines())
        total = int((DETAIL_RATE + PACK_RATE) * DURATION) + 200
        objs = make_objects(main_oid, total, f"{BED}/scratch{N}")
        print(f"N={N} refs={nrefs} packs={npacks} seeded in {time.time()-t0:.0f}s, {len(objs)} new commits", flush=True)

        st = Stats()
        stop = time.time() + DURATION
        lk = threading.Lock()
        pending_packs = []   # (sha256, bytes, oid) validated, not yet ingested
        on_disk = []         # oids ingested and their refs set: PATCH targets
        pend_refs = []       # ref lines for the next catch-up
        branches = []        # load/* refs alive
        it = iter(objs)
        seq = [0]

        def nxt():
            with lk:
                return next(it, None)

        def paced(rate, fn):
            gap = 1.0 / rate
            t = time.time() + random.random() * gap
            ths = []
            while t < stop:
                time.sleep(max(0, t - time.time()))
                th = threading.Thread(target=fn, daemon=True); th.start(); ths.append(th)
                t += gap
            for th in ths:
                th.join(timeout=300)

        def one_detail():
            with lk:
                seq[0] += 1; k = seq[0]
                tgt = on_disk.pop() if (k % 2 == 0 and on_disk) else None
            t = time.time()
            if tgt is None:
                ref = f"refs/heads/load/run-{k:07d}"
                s, b = detail([(main_oid, ZERO, ref)], True)
                st.add("detail-create", (time.time() - t) * 1000, s)
                with lk:
                    pend_refs.append(f"{main_oid} {ref}\n"); branches.append(ref)
            else:
                oid, ref = tgt
                s, b = detail([(oid, main_oid, ref)], True)
                st.add("detail-ff", (time.time() - t) * 1000, s)

        def one_pack():
            o = nxt()
            if o is None:
                return
            oid, pack = o
            body = b"\n" + pack
            t = time.time()
            s, b = req("POST", "/validate?net=7&tipsn=1", body)
            st.add("pack", (time.time() - t) * 1000, s)
            if s == 200:
                with lk:
                    pending_packs.append((hashlib.sha256(pack).hexdigest(), pack, oid))

        def catchup():
            while time.time() < stop:
                time.sleep(CATCHUP_S)
                with lk:
                    packs, pending_packs[:] = pending_packs[:], []
                    lines, pend_refs[:] = pend_refs[:], []
                    # a merged or finished branch step deletes its branch: keep ~200 alive, as the fixed mix does
                    while len(branches) > 200:
                        lines.append(f"{ZERO} {branches.pop(0)}\n")
                if packs:
                    body = b"".join(f"{s} {len(p)}\n".encode() + p for s, p, _ in packs)
                    t = time.time()
                    s, b = req("POST", "/ingest-batch?net=7", body)
                    st.add("ingest-batch", (time.time() - t) * 1000, s)
                    for _, _, oid in packs:
                        # each new commit becomes a PR head (refs/pull/*/head) and a PATCH target branch
                        with lk:
                            seq[0] += 1; k = seq[0]
                        lines.append(f"{oid} refs/pull/r{k}/head\n")
                        ref = f"refs/heads/load/pt-{k:07d}"
                        lines.append(f"{main_oid} {ref}\n")
                        with lk:
                            on_disk.append((oid, ref)); branches.append(ref)
                # releases: 5 tags a second
                for _ in range(int(5 * CATCHUP_S)):
                    with lk:
                        seq[0] += 1; k = seq[0]
                    lines.append(f"{main_oid} refs/tags/cal-load-{k:07d}\n")
                if lines:
                    t = time.time()
                    s, b = req("POST", "/refs?net=7" + REPACK, "".join(lines).encode())
                    st.add("refs", (time.time() - t) * 1000, s)

        def adv():
            while time.time() < stop:
                time.sleep(ADV_S)
                t = time.time()
                s, b = req("GET", "/info-refs?net=7")
                st.add("advertise", (time.time() - t) * 1000, s)

        qd = []

        def load():
            while time.time() < stop:
                time.sleep(5)
                try:
                    s, b = req("GET", "/load", timeout=10)
                    qd.append((time.time(), json.loads(b).get("queue_depth")))
                except Exception:
                    pass

        ths = [threading.Thread(target=f, daemon=True) for f in (catchup, adv, load)]
        ths += [threading.Thread(target=paced, args=(DETAIL_RATE, one_detail), daemon=True),
                threading.Thread(target=paced, args=(PACK_RATE, one_pack), daemon=True)]
        t_start = time.time()
        for th in ths:
            th.start()
        for th in ths:
            th.join(timeout=DURATION + 400)
        end_refs = len(git("for-each-ref", "--format=%(refname)", cwd=rp).splitlines())
        rows = st.rows
        print(f"N={N} end refs={end_refs}", flush=True)
        kinds = sorted({r[1] for r in rows})
        for w in range(0, DURATION, 60):
            line = [f"t+{w:>3}s"]
            for k in kinds:
                v = sorted(r[2] for r in rows if r[1] == k and t_start + w <= r[0] < t_start + w + 60)
                bad = sum(1 for r in rows if r[1] == k and t_start + w <= r[0] < t_start + w + 60 and r[3] not in (200,))
                if v:
                    line.append(f"{k} n={len(v)} p50={v[len(v)//2]:.0f} p99={v[int(len(v)*.99)]:.0f} non200={bad}")
            q = [d for t, d in qd if t_start + w <= t < t_start + w + 60]
            line.append(f"queue_depth max={max(q) if q else '-'}")
            print("  ".join(line), flush=True)
        for k in kinds:
            v = sorted(r[2] for r in rows if r[1] == k)
            codes = {}
            for r in rows:
                if r[1] == k:
                    codes[r[3]] = codes.get(r[3], 0) + 1
            print(f"ALL {k}: n={len(v)} p50={v[len(v)//2]:.0f} p90={v[int(len(v)*.9)]:.0f} p99={v[int(len(v)*.99)]:.0f} max={v[-1]:.0f} codes={codes}", flush=True)
    finally:
        srv.terminate()


main()
