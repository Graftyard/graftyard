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
Sites 0 and 1 are the warm pair and site 2 the record's other Full site. ORDER picks how an isolate orders the sites:
`main` puts a site with a live mark last; `lapse` (`cold-lapse`) keeps a site whose mark lapsed behind the unmarked
ones while another mark is live; `probe` orders as `main` and gives a first try on a site whose mark lapsed its hedge
whatever the budget; `pair` (`cold-warm-pair`, not merged) reorders only the pair, and site 2 goes first only when a
try failed on both. SLOW=0,1 makes the warm pair both slow (SLOW_PACKS packs each, no index).
graft-m7full20's shape: ISOLATES edge isolates (6), each with its own marks and budget, take validates in turn;
POOLS=1 puts a pool shard behind each of the pair (the same packs as its site), which takes about half its validates,
as rendezvous at k = 2 forwards them; MERGE_RATE merges a second go to site 2, the leader's site, which leases no pool,
and a probe validate there every 2 s shows what a first try on it waits; CPU=i:q,... runs server i at q% of one core.
Prints site 2's share of first tries and their wait, and the merges' p50/p90. `cold-lapse`'s table:
    CPU=0:70,1:70,2:70,3:70,4:70 RATE=30 DURATION=180 ORDER=lapse SLOW=0,1 SLOW_PACKS=1000 MERGE_RATE=11 \
        python3 tests/m7/wp4/refbed/hedgebed.py $BED/shard-server one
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
ORDER = os.environ.get("ORDER", "main")
ISOLATES, POOLS = int(os.environ.get("ISOLATES", "6")), os.environ.get("POOLS", "1") == "1"
MERGE_RATE = float(os.environ.get("MERGE_RATE", "0"))
# CPU=i:q,...: server i runs under a CPU quota of q% of one core (a cgroup through `sudo systemd-run`) instead of a
# pinned core, so five servers on a small machine each keep a container's own share; site 2's sets how much its merges
# leave its validates.
QUOTA = dict(x.split(":") for x in os.environ.get("CPU", "").split(",") if x)
# Pool shards of sites 0 and 1, as servers 3 and 4 (`POOLS`).
POOL_OF = {0: 3, 1: 4}
PORTS += [18703, 18704]
CPUS += ["3", "3"]
SLOW = {int(s) for s in os.environ.get("SLOW", "0").split(",")}
SLOW_PACKS = int(os.environ.get("SLOW_PACKS", str(HOME_PACKS)))
src = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "loadbed.py")).read().split("\nmain()\n")[0]


def site(i):
    ns = {"__name__": "lb"}
    argv = sys.argv
    sys.argv = ["x", "15000"]
    slow = i in SLOW or any(p == i and s in SLOW for s, p in POOL_OF.items())
    os.environ["PORT"], os.environ["PACKS"] = str(PORTS[i]), str(SLOW_PACKS if slow else 220)
    exec(compile(src, "loadbed", "exec"), ns)
    sys.argv = argv
    data = f"{BED}/hedge{i}"
    ns["DATA"] = data
    shutil.rmtree(data, True)
    os.makedirs(data)
    env = dict(os.environ, GRAFT_DATA=data, GRAFT_LISTEN=f"127.0.0.1:{PORTS[i]}", GRAFT_DISK_BYTES=str(64 << 30))
    cmd = ["taskset", "-c", CPUS[i], SERVER]
    if str(i) in QUOTA:
        cmd = ["sudo", "systemd-run", "--scope", "-q", f"--uid={os.getuid()}", f"--gid={os.getgid()}",
               "-p", f"CPUQuota={QUOTA[str(i)]}%", "env", *[f"{k}={v}" for k, v in env.items() if k.startswith("GRAFT_")],
               SERVER]
    srv = subprocess.Popen(cmd, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.STDOUT)
    for _ in range(50):
        try:
            ns["req"]("GET", "/health")
            break
        except OSError:
            time.sleep(0.1)
    ns["req"]("POST", "/init?net=7")
    main = ns["seed"](f"{data}/7.git")
    if slow and os.environ.get("HOME_MIDX") == "1":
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
    srvs, mains = zip(*[site(i) for i in range(5 if POOLS else 3)])
    assert len(set(mains)) == 1, "the sites' seeds differ"
    main_oid = mains[0]
    rows, qd, lk, merges = [], [], threading.Lock(), []
    # Per isolate: its hedge budget, and each site's mark (until when, 0 for none) and whether a try failed on it.
    isolates = [(Budget(), [0.0, 0.0, 0.0], [False, False, False]) for _ in range(ISOLATES)]
    stop = time.time() + DURATION

    def one(k):
        budget, cold, failed = isolates[k % ISOLATES]
        body = f"{main_oid} {'0' * 40} refs/heads/load/h{k:07d}\n".encode()
        q = f"/validate?net=7&tipsn=0&detailn={len(body)}&disk=1"
        done, conns, cv, ended = [], {}, threading.Condition(), [False]

        now = time.time()
        late = lambda i: cold[i] > now
        if ORDER == "pair" and not all(late(i) and failed[i] for i in (0, 1)):
            order = sorted((0, 1), key=late) + [2]
        elif ORDER == "lapse" and any(late(i) for i in range(3)):
            order = sorted(range(3), key=lambda i: cold[i] > 0)
        else:
            order = sorted(range(3), key=late)
        # ORDER=probe: main's order, and a first try on a site whose mark lapsed hedges past the budget.
        probe = ORDER == "probe" and 0 < cold[order[0]] <= now
        # A first shard of the pair forwards about half its validates to its pool shard (rendezvous at k = 2).
        server = lambda s: POOL_OF[s] if POOLS and s in POOL_OF and hash((k, s)) % 2 else s

        def go(i):
            ts = time.time()
            c = http.client.HTTPConnection("127.0.0.1", PORTS[server(order[i])], timeout=300)
            with cv:
                conns[i] = c
            try:
                c.request("POST", q, body=body)
                r = c.getresponse()
                r.read()
                st = r.status
            except (OSError, http.client.HTTPException):
                st = 0
            # An answer within the hedge of its own try's start warms its site; a later one passes it (`validate_seen`,
            # timed from each try's start as the edge's `start` does). A failure
            # marks it cold and failed (`Seen::Failed`); a pass keeps a live failure's mark (`note`).
            # A try another decided is dropped, as the edge drops its future, and notes nothing.
            s = order[i]
            if ended[0]:
                pass
            elif st in (200, 422) and time.time() - ts <= HEDGE_S:
                cold[s], failed[s] = 0.0, False
            elif st in (200, 422):
                passed(s)
            elif st != 429:
                cold[s], failed[s] = time.time() + COLD_S, True
            with cv:
                done.append((i, st))
                cv.notify_all()

        def passed(s):
            failed[s] = failed[s] and cold[s] > time.time()
            cold[s] = time.time() + COLD_S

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
                    if RULE == "all":  # main before `validate-hedge`'s amendment
                        passed(order[started - 1])
                        cv.release()
                        while started < 3:
                            start()
                        cv.acquire()
                    else:
                        # One site a hedge within the budget; the slow site is marked cold either way.
                        passed(order[started - 1])
                        if (probe and started == 1) or budget.take():
                            cv.release(); start(); cv.acquire(); due = time.time() + HEDGE_S
                        else:
                            due = float("inf")
            ended[0] = True
            for i, c in conns.items():
                if i != winner[0] and c.sock:
                    try:
                        c.sock.shutdown(socket.SHUT_RDWR)
                    except OSError:
                        pass
        with lk:
            rows.append((t0, time.time() - t0, started, winner[1], order[winner[0]] if winner[0] >= 0 else -1, order[0]))

    s2probe = []

    def probe2():
        # One detail validate on site 2 alone every 2 s: what a first try sent there waits, whoever sends it.
        j = 0
        while time.time() < stop:
            time.sleep(2)
            j += 1
            body = f"{main_oid} {'0' * 40} refs/heads/load/p{j:07d}\n".encode()
            t = time.time()
            try:
                c = http.client.HTTPConnection("127.0.0.1", PORTS[2], timeout=300)
                c.request("POST", f"/validate?net=7&tipsn=0&detailn={len(body)}&disk=1", body=body)
                c.getresponse().read()
            except (OSError, http.client.HTTPException):
                pass
            s2probe.append(time.time() - t)

    def load():
        while time.time() < stop + 20:
            time.sleep(5)
            d = []
            for p in PORTS[:len(srvs)]:
                try:
                    c = http.client.HTTPConnection("127.0.0.1", p, timeout=10)
                    c.request("GET", "/load")
                    d.append(json.loads(c.getresponse().read())["queue_depth"])
                except Exception:
                    d.append(None)
            qd.append((time.time(), d))

    def merge_load():
        # Merges on site 2, the leader's site, as `merge_plan` sends them: main into a seeded pull request head.
        heads = [l.split()[0] for l in subprocess.run(
            ["git", "for-each-ref", "--format=%(objectname)", "refs/pull/"], cwd=f"{BED}/hedge2/7.git",
            capture_output=True, text=True, check=True).stdout.splitlines()]

        def m(j):
            t = time.time()
            try:
                c = http.client.HTTPConnection("127.0.0.1", PORTS[2], timeout=300)
                c.request("POST", f"/merge?net=7&base={main_oid}&head={heads[j % len(heads)]}")
                st = c.getresponse().status
            except (OSError, http.client.HTTPException):
                st = 0
            with lk:
                merges.append((t, time.time() - t, st))

        j, nxt = 0, time.time()
        while nxt < stop:
            time.sleep(max(0, nxt - time.time()))
            threading.Thread(target=m, args=(j,), daemon=True).start()
            j += 1
            nxt += 1 / MERGE_RATE

    threading.Thread(target=load, daemon=True).start()
    if MERGE_RATE:
        threading.Thread(target=merge_load, daemon=True).start()
        threading.Thread(target=probe2, daemon=True).start()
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
        qmax = [max((x[i] or 0) for x in q) if q else "-" for i in range(len(srvs))]
        print(f"{RULE} t+{w:>3}s n={len(win)} p50={pct(ms, .5):.0f} p90={pct(ms, .9):.0f} ms "
              f"2 tries {sum(r[2] == 2 for r in win) / n:.0%} 3 tries {sum(r[2] == 3 for r in win) / n:.0%} "
              f"ok {sum(r[3] == 200 for r in win) / n:.0%} home answered {sum(r[4] == 0 for r in win) / n:.0%} "
              f"site 2 first {sum(r[5] == 2 for r in win) / n:.0%} "
              f"queues max {qmax}", flush=True)
    ms = sorted(r[1] * 1000 for r in rows)
    n = max(1, len(rows))
    print(f"{RULE} ALL n={len(rows)} p50={pct(ms, .5):.0f} p90={pct(ms, .9):.0f} p99={pct(ms, .99):.0f} ms "
          f"over 1 try {sum(r[2] > 1 for r in rows) / n:.1%} ok {sum(r[3] == 200 for r in rows) / n:.1%} "
          f"first tries on site 2 {sum(r[5] == 2 for r in rows) / n:.1%} answered by site 2 {sum(r[4] == 2 for r in rows) / n:.1%} "
          f"queues after {qd[-1][1] if qd else '-'}", flush=True)
    mm = sorted(r[1] * 1000 for r in merges)
    if mm:
        print(f"{RULE} MERGES n={len(mm)} p50={pct(mm, .5):.0f} p90={pct(mm, .9):.0f} ms "
              f"ok {sum(r[2] == 200 for r in merges) / len(merges):.1%}", flush=True)
        pv = sorted(x * 1000 for x in s2probe)
        print(f"{RULE} SITE2PROBE n={len(pv)} p50={pct(pv, .5):.0f} p90={pct(pv, .9):.0f} ms", flush=True)
    # Site 2's own first tries: what a validate sent there first waited.
    s2 = sorted(r[1] * 1000 for r in rows if r[5] == 2)
    print(f"{RULE} SITE2FIRST n={len(s2)} p50={pct(s2, .5):.0f} p90={pct(s2, .9):.0f} ms", flush=True)
    for s in srvs:
        s.terminate()
    # A quota's server runs under sudo, which a terminate may not reach: stop every server on the bed's ports.
    subprocess.run(["sudo", "fuser", "-k", "-TERM", *[f"{p}/tcp" for p in PORTS]], capture_output=True)


main()
