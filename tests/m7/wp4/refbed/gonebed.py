#!/usr/bin/env python3
"""Callers that give up, on one container (`decisions/DECISIONS.md`, `gone-validate`): REST ref writes' detail validates
at RATE a second for DURATION s (RATE2 from BURST_S on, when set), each caller giving up after GIVEUP s (the edge's
hedge moved on, or the client's timeout), against SERVER (main's build or the fix's, named `*fix*`) pinned to CPUS
(taskset), at N refs. Prints, per 30 s, the share answered 200 within GIVEUP and the server's queue depth.
    python3 gonebed.py $BED/shard-server 15000            # CPUS=0-2 RATE=200 BURST_S=30 RATE2=30 DURATION=150"""
import http.client, os, shutil, socket, subprocess, sys, threading, time

SERVER, N = sys.argv[1], int(sys.argv[2])
PORT = int(os.environ.get("PORT", "18500"))
BURST_S, RATE2 = int(os.environ.get("BURST_S", "0")), float(os.environ.get("RATE2", "0"))
RATE, DURATION, GIVEUP = float(os.environ.get("RATE", "60")), int(os.environ.get("DURATION", "180")), float(os.environ.get("GIVEUP", "2"))
BED = os.environ.get("BED", "/tmp/refbed")
DATA = f"{BED}/gone{PORT}"
src = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "loadbed.py")).read().split("\nmain()\n")[0]
ns = {"__name__": "lb"}
argv = sys.argv; sys.argv = ["x", str(N)]; os.environ["PORT"] = str(PORT)
exec(compile(src, "loadbed", "exec"), ns)
sys.argv = argv
ns["DATA"] = DATA
shutil.rmtree(DATA, True); os.makedirs(DATA)
# GOMAXPROCS/taskset: the container's vCPUs; validateSlots follows NumCPU.
cpus = os.environ.get("CPUS", "0")
env = dict(os.environ, GRAFT_DATA=DATA, GRAFT_LISTEN=f"127.0.0.1:{PORT}", GRAFT_DISK_BYTES=str(64 << 30))
srv = subprocess.Popen(["taskset", "-c", cpus, SERVER], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.STDOUT)
rows, qd, lk = [], [], threading.Lock()
try:
    for _ in range(50):
        try:
            ns["req"]("GET", "/health"); break
        except OSError:
            time.sleep(0.1)
    ns["req"]("POST", "/init?net=7")
    main = ns["seed"](f"{DATA}/7.git")
    stop = time.time() + DURATION

    def one(k):
        body = f"{main} {'0'*40} refs/heads/load/g{k:07d}\n".encode()
        t = time.time()
        try:
            c = http.client.HTTPConnection("127.0.0.1", PORT, timeout=GIVEUP)
            c.request("POST", f"/validate?net=7&tipsn=0&detailn={len(body)}&disk=1", body=body)
            r = c.getresponse(); r.read(); c.close()
            st = r.status
        except (socket.timeout, TimeoutError, OSError):
            st = "gone"
        with lk:
            rows.append((t, time.time() - t, st))

    def load():
        while time.time() < stop + 30:
            time.sleep(5)
            try:
                s, b = ns["req"]("GET", "/load", timeout=10)
                import json
                qd.append((time.time(), json.loads(b)["queue_depth"]))
            except Exception:
                pass
    threading.Thread(target=load, daemon=True).start()
    t0, k, ths = time.time(), 0, []
    nxt = t0
    while nxt < stop:
        time.sleep(max(0, nxt - time.time()))
        th = threading.Thread(target=one, args=(k,), daemon=True); th.start(); ths.append(th)
        k += 1; nxt += 1 / (RATE2 if BURST_S and nxt - t0 >= BURST_S else RATE)
    for th in ths:
        th.join()
    time.sleep(5)
    name = "fix" if "fix" in SERVER else "main"
    for w in range(0, DURATION, 30):
        win = [r for r in rows if t0 + w <= r[0] < t0 + w + 30]
        ok = sum(1 for r in win if r[2] == 200)
        q = [d for t, d in qd if t0 + w <= t < t0 + w + 30]
        print(f"{name} N={N} t+{w:>3}s sent {len(win)} answered {ok} ({100*ok/max(1,len(win)):.0f}%) queue max {max(q) if q else '-'}", flush=True)
    q = [d for t, d in qd if t > stop]
    print(f"{name} after the load: queue {q[-1] if q else '-'}", flush=True)
finally:
    srv.terminate()
