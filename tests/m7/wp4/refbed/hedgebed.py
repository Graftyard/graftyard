#!/usr/bin/env python3
"""`validate-hedge` against three real shard servers (`decisions/DECISIONS.md`, "`validate-hedge`", amended 2026-12-14):
REST ref writes' detail validates at RATE a second for DURATION s, each sent the way the edge's `hedged` sends it under
RULE: `all` (main before the amendment: at 1 s unanswered every site left starts) or `one` (one more site a hedge, each
try its own hedge, at most HEDGE_MAX hedges among the last HEDGE_WINDOW validates). A losing try's connection is shut
when another decides, as the edge's AbortOnDrop does. Site 0, the home, holds HOME_PACKS packs with no
multi-pack-index on HOME_CPUS, as graft-m7full4's site 0 held 2,155 at 05:11 (HOME_MIDX=1 writes one, as `midx-adopt`
keeps); sites 1 and 2 hold 220 on their own CPUs. As the edge does, a passed site is tried last for COLD_S (30), and
only an answer within the hedge clears its mark (`shard_order`, `validate_seen`). Prints, per 30 s, the client p50/p90, the share with 2 and 3 tries, and each server's queue depth.
    python3 tests/m7/wp4/refbed/hedgebed.py $BED/shard-server one     # RATE=23 DURATION=240
"""
import http.client, json, os, shutil, socket, subprocess, sys, threading, time
from collections import deque

SERVER, RULE = sys.argv[1], sys.argv[2]
RATE, DURATION = float(os.environ.get("RATE", "23")), int(os.environ.get("DURATION", "240"))
HOME_PACKS, HOME_CPUS = int(os.environ.get("HOME_PACKS", "2500")), os.environ.get("HOME_CPUS", "0")
HEDGE_S, HEDGE_WINDOW, HEDGE_MAX, COLD_S = 1.0, 100, 10, 30.0
BED = os.environ.get("BED", "/tmp/refbed")
PORTS = [18700, 18701, 18702]
CPUS = [HOME_CPUS, "1", "2"]
src = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "loadbed.py")).read().split("\nmain()\n")[0]


def site(i):
    ns = {"__name__": "lb"}
    argv = sys.argv
    sys.argv = ["x", "15000"]
    os.environ["PORT"], os.environ["PACKS"] = str(PORTS[i]), str(HOME_PACKS if i == 0 else 220)
    exec(compile(src, "loadbed", "exec"), ns)
    sys.argv = argv
    data = f"{BED}/hedge{i}"
    ns["DATA"] = data
    shutil.rmtree(data, True)
    os.makedirs(data)
    env = dict(os.environ, GRAFT_DATA=data, GRAFT_LISTEN=f"127.0.0.1:{PORTS[i]}", GRAFT_DISK_BYTES=str(64 << 30))
    srv = subprocess.Popen(["taskset", "-c", CPUS[i], SERVER], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.STDOUT)
    for _ in range(50):
        try:
            ns["req"]("GET", "/health")
            break
        except OSError:
            time.sleep(0.1)
    ns["req"]("POST", "/init?net=7")
    main = ns["seed"](f"{data}/7.git")
    if i == 0 and os.environ.get("HOME_MIDX") == "1":
        ns["git"]("multi-pack-index", "write", cwd=f"{data}/7.git")
    return srv, main


class Budget:
    def __init__(self):
        self.seen, self.hedges, self.lk = 0, deque(), threading.Lock()

    def validate(self):
        with self.lk:
            self.seen += 1

    def take(self):
        with self.lk:
            while self.hedges and self.hedges[0] + HEDGE_WINDOW <= self.seen:
                self.hedges.popleft()
            if len(self.hedges) >= HEDGE_MAX:
                return False
            self.hedges.append(self.seen)
            return True


def main():
    srvs, mains = zip(*[site(i) for i in range(3)])
    assert len(set(mains)) == 1, "the sites' seeds differ"
    main_oid = mains[0]
    budget, rows, qd, lk = Budget(), [], [], threading.Lock()
    cold = [0.0, 0.0, 0.0]
    stop = time.time() + DURATION

    def one(k):
        body = f"{main_oid} {'0' * 40} refs/heads/load/h{k:07d}\n".encode()
        q = f"/validate?net=7&tipsn=0&detailn={len(body)}&disk=1"
        done, conns, cv = [], {}, threading.Condition()

        now = time.time()
        order = sorted(range(3), key=lambda i: cold[i] > now)

        def go(i):
            c = http.client.HTTPConnection("127.0.0.1", PORTS[order[i]], timeout=300)
            with cv:
                conns[i] = c
            try:
                c.request("POST", q, body=body)
                r = c.getresponse()
                r.read()
                st = r.status
            except (OSError, http.client.HTTPException):
                st = 0
            # An answer warms its site only within the hedge; a later one keeps it cold (`validate_seen`).
            if st in (200, 422) and time.time() - t0 <= HEDGE_S:
                cold[order[i]] = 0.0
            with cv:
                done.append((i, st))
                cv.notify_all()

        t0, started = time.time(), 0

        def start():
            nonlocal started
            threading.Thread(target=go, args=(started,), daemon=True).start()
            started += 1

        budget.validate()
        start()
        winner, due = None, t0 + HEDGE_S
        with cv:
            while winner is None:
                ok = [d for d in done if d[1] in (200, 422)]
                if ok:
                    winner = ok[0]
                    break
                if len(done) == started and started < 3:
                    cv.release(); start(); cv.acquire(); due = time.time() + HEDGE_S
                    continue
                if len(done) == started == 3:
                    winner = (-1, 0)
                    break
                cv.wait(min(1, max(0.01, due - time.time())))
                if started < 3 and time.time() >= due and not [d for d in done if d[1] in (200, 422)]:
                    if RULE == "all":
                        cold[order[started - 1]] = time.time() + COLD_S
                        cv.release()
                        while started < 3:
                            start()
                        cv.acquire()
                    else:
                        # One site a hedge within the budget; the slow site is marked cold either way.
                        cold[order[started - 1]] = time.time() + COLD_S
                        if budget.take():
                            cv.release(); start(); cv.acquire(); due = time.time() + HEDGE_S
                        else:
                            due = float("inf")
            for i, c in conns.items():
                if i != winner[0] and c.sock:
                    try:
                        c.sock.shutdown(socket.SHUT_RDWR)
                    except OSError:
                        pass
        with lk:
            rows.append((t0, time.time() - t0, started, winner[1], order[winner[0]] if winner[0] >= 0 else -1))

    def load():
        while time.time() < stop + 20:
            time.sleep(5)
            d = []
            for p in PORTS:
                try:
                    c = http.client.HTTPConnection("127.0.0.1", p, timeout=10)
                    c.request("GET", "/load")
                    d.append(json.loads(c.getresponse().read())["queue_depth"])
                except Exception:
                    d.append(None)
            qd.append((time.time(), d))

    threading.Thread(target=load, daemon=True).start()
    t0, k, nxt, ths = time.time(), 0, time.time(), []
    while nxt < stop:
        time.sleep(max(0, nxt - time.time()))
        th = threading.Thread(target=one, args=(k,), daemon=True)
        th.start()
        ths.append(th)
        k += 1
        nxt += 1 / RATE
    for th in ths:
        th.join(timeout=320)
    time.sleep(6)
    pct = lambda v, p: v[min(len(v) - 1, int(p * len(v)))] if v else 0
    for w in range(0, DURATION, 30):
        win = [r for r in rows if t0 + w <= r[0] < t0 + w + 30]
        ms = sorted(r[1] * 1000 for r in win)
        n = max(1, len(win))
        q = [d for t, d in qd if t0 + w <= t < t0 + w + 30]
        qmax = [max((x[i] or 0) for x in q) if q else "-" for i in range(3)]
        print(f"{RULE} t+{w:>3}s n={len(win)} p50={pct(ms, .5):.0f} p90={pct(ms, .9):.0f} ms "
              f"2 tries {sum(r[2] == 2 for r in win) / n:.0%} 3 tries {sum(r[2] == 3 for r in win) / n:.0%} "
              f"ok {sum(r[3] == 200 for r in win) / n:.0%} home answered {sum(r[4] == 0 for r in win) / n:.0%} "
              f"queues max {qmax}", flush=True)
    ms = sorted(r[1] * 1000 for r in rows)
    n = max(1, len(rows))
    print(f"{RULE} ALL n={len(rows)} p50={pct(ms, .5):.0f} p90={pct(ms, .9):.0f} p99={pct(ms, .99):.0f} ms "
          f"over 1 try {sum(r[2] > 1 for r in rows) / n:.1%} ok {sum(r[3] == 200 for r in rows) / n:.1%} "
          f"queues after {qd[-1][1] if qd else '-'}", flush=True)
    for s in srvs:
        s.terminate()


main()
