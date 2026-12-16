#!/usr/bin/env python3
"""Pages each leader transaction writes, as a repository member's SQLite grows under BF-62's load (`run.sh`).

A Durable Object's `sync()` waits for the pages its transactions changed to reach storage, so the pages a transaction
dirties are what a slow sync could grow with. This bed replays a loaded leader's input transactions in a native
SQLite file in WAL mode with checkpoints off, and counts the WAL frames each commit adds: one frame per page it
changed, however many times it changed it.

- The DDL is the member's own: `workers/site/src/host.rs` `SCHEMA` for `log`, `request` and `raft_state`, and
  `workers/site/src/tier.rs` `create`, `ddl` and `write_stmt` for the tier tables, their stored named accounts and the
  metadata tier's FTS5 tables. ``run.sh` fails if any of the strings below is not in those files verbatim.
- The seed is BF-62's (`tests/m7/wp4/seedrows.mjs`, `workers/site/src/snap.rs` `bench_seed`): SEED comment rows of
  1,800 bytes of `words` on issue `1 + k % 200000` at key 2^40 + k, each with its FTS5 row, in transactions of 10,000.
- Each entry is one transaction holding the statements a graft-m7full16 leader ran per entry, by kind
  (`/stats` `rowsBy` over its term, 2026-12-16): about 10.4 comments, 2.7 pull requests opened, 1.5 releases, ref
  creates, updates and deletes, and 29.3 request rows, each a Poisson draw, so entries vary as the hosted ones did.
  Log rows are 450 bytes a command, against graft-m7full16's stored log, about 7 to 18 KB an entry.
- Variants, one change each: `automerge0` sets FTS5 `automerge` to 0 on both FTS5 tables after the seed; `archive`
  truncates the log to ARCHIVE_FLOOR whenever the stored log passes ARCHIVE_TRIGGER, as `Host::truncate` does after
  an archive; `seqrid` gives request rows a strictly increasing key in place of the edge's ULID (the time in ms,
  then 80 random bits, `graftyard_lookup::request_id`), which arrives up to RID_SKEW_MS out of order.

Prints one JSON line per WINDOW commits: WAL frames per commit (p50, p90, p99, max), the commit's wall ms, the
request rows, the stored log's bytes, and each FTS5 table's structure (levels, segments, the record's bytes).

  python3 bed.py base <dir>                  # seed <dir>/base.db
  python3 bed.py run <dir> <variant> [N]     # copy base.db, apply N entries (default 13000), print windows
"""
import json
import os
import random
import shutil
import sqlite3
import sys
import time

SEED = int(os.environ.get("SEED", "2340000"))
SEED_BATCH = 10_000
SEED_BYTES = 1800
WINDOW = int(os.environ.get("WINDOW", "250"))
ARCHIVE_TRIGGER = int(os.environ.get("ARCHIVE_TRIGGER", str(16 << 20)))
ARCHIVE_FLOOR = int(os.environ.get("ARCHIVE_FLOOR", str(12 << 20)))
RID_SKEW_MS = 3000
BURST = 300
ENTRY_MS = 300  # graft-m7full16's leader appended about 200 entries a minute

# Verbatim from workers/site/src/host.rs SCHEMA (run.sh checks each).
HOST_DDL = [
    "CREATE TABLE IF NOT EXISTS raft_state (id INTEGER PRIMARY KEY CHECK (id = 1), row BLOB NOT NULL)",
    "CREATE TABLE IF NOT EXISTS log (idx INTEGER PRIMARY KEY, term INTEGER NOT NULL, digest BLOB NOT NULL, row BLOB NOT NULL)",
    "CREATE TABLE IF NOT EXISTS request (rid TEXT PRIMARY KEY, idx INTEGER NOT NULL, at INTEGER NOT NULL, events BLOB NOT NULL)",
    "CREATE INDEX IF NOT EXISTS request_at ON request (at)",
]
# Verbatim from workers/site/src/txn.rs and host.rs.
REQUEST_INSERT = "INSERT INTO request (rid, idx, at, events) VALUES (?, ?, ?, ?) ON CONFLICT (rid) DO NOTHING"
REQUEST_CUT = "DELETE FROM request WHERE at < ?"
# workers/site/src/tier.rs `create` (key arity n > 0, and 0), `named_table`'s DDL, `ddl`'s FTS5 tables, and
# `write_stmt`, `search_in`: the format strings, with Rust's `{k}`-style holes (run.sh checks each verbatim).
TIER_CREATE = 'CREATE TABLE IF NOT EXISTS \\"{t}\\" ({k}, written INTEGER NOT NULL, v BLOB NOT NULL, PRIMARY KEY ({k}))'
TIER_CREATE0 = 'CREATE TABLE IF NOT EXISTS \\"{t}\\" (one INTEGER PRIMARY KEY CHECK (one = 0), written INTEGER NOT NULL, v BLOB NOT NULL)'
NAMED_CREATE = '(k INTEGER PRIMARY KEY, n INTEGER NOT NULL)'
FTS_ISSUE = "USING fts5(title, body, content='', contentless_delete=1)"
FTS_COMMENT = "USING fts5(body, content='', contentless_delete=1)"
WRITE = 'INSERT OR REPLACE INTO \\"{t}\\" ({k}, written, v) VALUES ({marks}, ?, ?)'
WRITE0 = 'INSERT OR REPLACE INTO \\"{t}\\" (one, written, v) VALUES (0, ?, ?)'
FTS_DELETE = "DELETE FROM {fts} WHERE rowid = ?"
FTS_INSERT2 = "INSERT INTO {fts} (rowid, title, body) VALUES (?, ?, ?)"
FTS_INSERT1 = "INSERT INTO {fts} (rowid, body) VALUES (?, ?)"


def rust(s):
    """A Rust format string above as the SQL it formats to (its escaped quotes unescaped)."""
    return s.replace('\\"', '"')


# The tables the load writes, with their key arity (crates/git/src/tiers.rs).
TABLES = {
    "c_counter": 0, "c_ids": 0, "c_open_head": 2, "c_pull_by_head": 3, "c_pull_head": 1, "c_ref": 1,
    "c_mergeability": 1, "c_consumer_cursor": 1, "c_hook_cursor": 0, "c_pull_pusher": 1, "c__fold": 0,
    "c__digest": 1,
    "m_comment": 1, "m_comment_by_issue": 2, "m_ids": 0, "m_issue": 1, "m_issue_by_id": 1, "m_issue_order": 3,
    "m_pull": 1, "m_release": 1, "m_release_by_tag": 1, "m__fold": 0, "m__digest": 1,
}


def ddl(db):
    for q in HOST_DDL:
        db.execute(q)
    for t, n in TABLES.items():
        k = ", ".join(f"k{i}" for i in range(n))
        db.execute(rust(TIER_CREATE0).format(t=t) if n == 0 else rust(TIER_CREATE).format(t=t, k=k))
    for t in ("c__named", "m__named"):
        db.execute(f'CREATE TABLE IF NOT EXISTS "{t}" {NAMED_CREATE}')
    db.execute(f"CREATE VIRTUAL TABLE IF NOT EXISTS m_issue_fts {FTS_ISSUE}")
    db.execute(f"CREATE VIRTUAL TABLE IF NOT EXISTS m_comment_fts {FTS_COMMENT}")
    db.execute("CREATE TABLE IF NOT EXISTS feed_ring (seq INTEGER PRIMARY KEY, row BLOB NOT NULL)")


def write(db, t, key, v, written):
    n = TABLES[t]
    if n == 0:
        q = rust(WRITE0).format(t=t)
    else:
        q = rust(WRITE).format(t=t, k=", ".join(f"k{i}" for i in range(n)), marks=", ".join("?" * n))
    db.execute(q, [*key, written, v])


def words(k, n):
    """`workers/site/src/snap.rs` `words`: the seed's text for comment k."""
    m = (1 << 64) - 1
    x = ((k * 0x9E3779B97F4A7C15) & m) | 1
    out = []
    size = 0
    while size < n:
        x ^= (x << 13) & m
        x ^= x >> 7
        x ^= (x << 17) & m
        w = x % 4096
        ln = 3 + w % 7
        word = []
        for _ in range(ln):
            word.append(chr(ord("a") + w % 26))
            w = w // 26 + 7
        s = "".join(word) + " "
        out.append(s)
        size += len(s)
    return "".join(out)[:n]


def open_db(path):
    db = sqlite3.connect(path, isolation_level=None)
    db.execute("PRAGMA journal_mode=WAL")
    db.execute("PRAGMA wal_autocheckpoint=0")
    db.execute("PRAGMA synchronous=OFF")
    db.execute("PRAGMA cache_size=-262144")
    return db


def base(d):
    os.makedirs(d, exist_ok=True)
    path = f"{d}/base.db"
    for p in (path, path + "-wal", path + "-shm"):
        if os.path.exists(p):
            os.remove(p)
    db = open_db(path)
    ddl(db)
    t0 = time.time()
    for start in range(0, SEED, SEED_BATCH):
        db.execute("BEGIN")
        for k in range(start, min(SEED, start + SEED_BATCH)):
            body = words(k, SEED_BYTES)
            key = k + (1 << 40)
            # The comment row's postcard: target, no author, the body, no reply, unresolved, created and updated.
            write(db, "m_comment", [key], b"\x00" + (1 + k % 200_000).to_bytes(4, "little") + body.encode() + b"\x00" * 12, 2)
            db.execute(rust(FTS_INSERT1).format(fts="m_comment_fts"), [key, body])
        db.execute("COMMIT")
        db.execute("PRAGMA wal_checkpoint(TRUNCATE)")
        if (start // SEED_BATCH) % 20 == 0:
            print(json.dumps({"seed": start + SEED_BATCH, "s": round(time.time() - t0), "dbBytes": os.path.getsize(path)}), flush=True)
    # The load's 196 issues (`ISSUES=196 FIRST_ISSUE=4`) and its main ref.
    db.execute("BEGIN")
    for n in range(1, 200):
        write(db, "m_issue", [n], os.urandom(240), 3)
        write(db, "m_issue_by_id", [1000 + n], n.to_bytes(4, "little"), 3)
        db.execute(rust(FTS_INSERT2).format(fts="m_issue_fts"), [n, f"bed issue {n}", "opened by the seed"])
    write(db, "c_ref", [b"refs/heads/main"], os.urandom(40), 3)
    db.execute("COMMIT")
    db.execute("PRAGMA wal_checkpoint(TRUNCATE)")
    db.close()
    print(json.dumps({"seeded": SEED, "s": round(time.time() - t0), "dbBytes": os.path.getsize(path)}), flush=True)


def poisson(rng, lam):
    # Knuth's method; the rates here are under 40.
    import math
    l, k, p = math.exp(-lam), 0, 1.0
    while True:
        p *= rng.random()
        if p <= l:
            return k
        k += 1


def varint(b, i):
    """An SQLite varint at b[i]: its value and the next offset."""
    v = 0
    for j in range(9):
        c = b[i + j]
        if j == 8:
            return (v << 8) | c, i + 9
        v = (v << 7) | (c & 0x7F)
        if c < 0x80:
            return v, i + j + 1
    return v, i + 9


def structure(db, fts):
    """An FTS5 table's structure record (`%_data` rowid 10): levels, segments and the record's bytes."""
    r = db.execute(f"SELECT block FROM {fts}_data WHERE id = 10").fetchone()
    if not r:
        return None
    b = r[0]
    # A 4-byte cookie, then FTS5_STRUCTURE_V2's 4-byte marker when present.
    i = 8 if b[4:8] == b"\xff\x00\x00\x01" else 4
    levels, i = varint(b, i)
    segs, i = varint(b, i)
    return {"levels": levels, "segments": segs, "bytes": len(b)}


def ulid(ms, rng):
    return f"{ms:012x}{rng.getrandbits(80):020x}"


def run(d, variant, n_entries):
    path = f"{d}/run-{variant}.db"
    for p in (path, path + "-wal", path + "-shm"):
        if os.path.exists(p):
            os.remove(p)
    shutil.copyfile(f"{d}/base.db", path)
    db = open_db(path)
    if variant == "automerge0":
        for fts in ("m_issue_fts", "m_comment_fts"):
            db.execute(f"INSERT INTO {fts}({fts}, rank) VALUES('automerge', 0)")
    wal = path + "-wal"
    rng = random.Random(62)
    next_comment, next_n, next_release, next_issue_id = 1_000_000, 200, 1, 10_000
    live_refs, ref_seq, seq_rid, feed = [], 0, 0, 0
    log_bytes, log_lo = 0, 1
    frames, walls = [], []
    accounts = list(range(1, 961))
    at0 = 1_797_400_000_000
    print(json.dumps({"variant": variant, "entries": n_entries, "seed": SEED}), flush=True)

    def size():
        return os.path.getsize(wal) if os.path.exists(wal) else 0

    for e in range(1, n_entries + 1):
        at = at0 + e * ENTRY_MS
        comments = poisson(rng, 10.413)
        pulls = poisson(rng, 2.738)
        releases = poisson(rng, 1.486)
        ref_new = poisson(rng, 2.829)
        ref_upd = poisson(rng, 7.629)
        ref_del = min(len(live_refs), poisson(rng, 2.829))
        requests = max(comments + pulls + releases, poisson(rng, 29.273))
        cmds = requests
        w0 = size()
        t0 = time.perf_counter()
        db.execute("BEGIN")
        # Write::Append: the entry's log row (`log`), and the term's state.
        row = os.urandom(450 * cmds)
        db.execute("INSERT INTO log (idx, term, digest, row) VALUES (?, ?, ?, ?)", [e + 4656, 9, os.urandom(32), row])
        log_bytes += len(row)
        db.execute("INSERT OR REPLACE INTO raft_state (id, row) VALUES (1, ?)", [os.urandom(120)])
        if rng.random() < 0.617:
            db.execute("INSERT OR REPLACE INTO raft_state (id, row) VALUES (1, ?)", [os.urandom(120)])
        # Write::Apply: retention's cut, then each request's row.
        db.execute(REQUEST_CUT, [at - 48 * 3600 * 1000])
        for _ in range(requests):
            if variant == "seqrid":
                seq_rid += 1
                rid = f"{seq_rid:032x}"
            else:
                rid = ulid(at - rng.randrange(RID_SKEW_MS), rng)
            db.execute(REQUEST_INSERT, [rid, e, at, os.urandom(rng.randrange(120, 480))])
        w = e + 4656
        for _ in range(comments):
            n = 4 + rng.randrange(196)
            cid = next_comment
            next_comment += 1
            body = f"load comment calmxppqy59 {cid}"
            write(db, "m_comment", [cid], b"\x01" + body.encode() + os.urandom(24), w)
            write(db, "m_comment_by_issue", [n, cid], b"", w)
            db.execute(rust(FTS_INSERT1).format(fts="m_comment_fts"), [cid, body])
            write(db, "m_issue", [n], os.urandom(240), w)
            db.execute('INSERT OR REPLACE INTO "m__named" (k, n) VALUES (?, ?)', [rng.choice(accounts), e])
        for _ in range(pulls):
            n = next_n
            next_n += 1
            branch = f"refs/heads/load/calmxppqy59-{rng.randrange(240)}-{n}".encode()
            sha = os.urandom(20)
            write(db, "m_pull", [n], os.urandom(160), w)
            write(db, "m_issue", [n], os.urandom(240), w)
            write(db, "m_issue_by_id", [next_issue_id], n.to_bytes(4, "little"), w)
            next_issue_id += 1
            write(db, "m_issue_order", [1, 1, -n], b"", w)
            db.execute(rust(FTS_INSERT2).format(fts="m_issue_fts"), [n, f"load/calmxppqy59 {n}", ""])
            write(db, "c_pull_head", [n], os.urandom(120), w)
            write(db, "c_open_head", [sha, n], b"", w)
            write(db, "c_pull_by_head", [196608, branch, n], b"", w)
        for _ in range(releases):
            rid = next_release
            next_release += 1
            write(db, "m_release", [-rid], os.urandom(200), w)
            write(db, "m_release_by_tag", [f"refs/tags/v{rid}".encode()], rid.to_bytes(8, "little"), w)
        for _ in range(ref_new):
            ref_seq += 1
            name = f"refs/heads/load/calmxppqy59-{rng.randrange(240)}-{ref_seq}".encode()
            live_refs.append(name)
            write(db, "c_ref", [name], os.urandom(40), w)
        for _ in range(ref_upd):
            name = rng.choice(live_refs) if live_refs and rng.random() < 0.8 else b"refs/heads/main"
            write(db, "c_ref", [name], os.urandom(40), w)
        for _ in range(ref_del):
            name = live_refs.pop(rng.randrange(len(live_refs)))
            db.execute('DELETE FROM "c_ref" WHERE k0 = ?', [name])
        for t, rate in (("c_mergeability", 0.564), ("c_consumer_cursor", 0.264), ("c_pull_pusher", 0.106)):
            for _ in range(poisson(rng, rate)):
                write(db, t, [rng.randrange(200, next_n)], os.urandom(60), w)
        for t, rate in (("c_counter", 0.639), ("m_ids", 0.836), ("c_ids", 0.764), ("c_hook_cursor", 0.056)):
            if rng.random() < rate:
                write(db, t, [], os.urandom(48), w)
        for _ in range(poisson(rng, 15.635 - 10.413)):
            db.execute('INSERT OR REPLACE INTO "m__named" (k, n) VALUES (?, ?)', [rng.choice(accounts), e])
        for _ in range(poisson(rng, 1.102)):
            db.execute('INSERT OR REPLACE INTO "c__named" (k, n) VALUES (?, ?)', [rng.choice(accounts), e])
        for t in ("c", "m"):
            write(db, f"{t}__fold", [], os.urandom(160), w)
            write(db, f"{t}__digest", [w], os.urandom(40), w)
        if rng.random() < 0.41:
            feed += 1
            db.execute("INSERT INTO feed_ring (seq, row) VALUES (?, ?)", [feed, os.urandom(200)])
            db.execute("DELETE FROM feed_ring WHERE seq <= ?", [feed - 10_000])
        # An archive's truncation (`Host::truncate`): the stored log down to the floor, once past the trigger.
        if variant == "archive" and log_bytes > ARCHIVE_TRIGGER:
            cut = log_lo
            gone = 0
            for (i, ln) in db.execute("SELECT idx, length(row) FROM log WHERE idx >= ? ORDER BY idx", [log_lo]):
                if log_bytes - gone <= ARCHIVE_FLOOR:
                    break
                gone += ln
                cut = i
            db.execute("DELETE FROM log WHERE idx <= ?", [cut])
            log_bytes -= gone
            log_lo = cut + 1
        db.execute("COMMIT")
        walls.append((time.perf_counter() - t0) * 1000)
        frames.append((size() - w0) // (4096 + 24))
        if e % WINDOW == 0:
            f = sorted(frames)
            wl = sorted(walls)
            q = lambda a, p: a[min(len(a) - 1, int(len(a) * p))]
            out = {
                "entry": e,
                "frames": [q(f, 0.5), q(f, 0.9), q(f, 0.99), f[-1]],
                "framesMean": round(sum(f) / len(f), 1),
                # Commits that changed over BURST pages: an FTS5 merge's work, or anything else that size.
                "bursts": sum(1 for x in f if x > BURST),
                "wallMs": [round(q(wl, 0.5), 2), round(q(wl, 0.99), 2), round(wl[-1], 2)],
                "requests": db.execute("SELECT COUNT(*) FROM request").fetchone()[0],
                "logBytes": log_bytes,
                "fts": {t: structure(db, t) for t in ("m_comment_fts", "m_issue_fts")},
            }
            print(json.dumps(out), flush=True)
            frames, walls = [], []
            # A transaction appends one frame per page it changed whether or not the WAL was checkpointed, so a
            # checkpoint between windows changes no count and keeps the WAL off the disk.
            db.execute("PRAGMA wal_checkpoint(TRUNCATE)")
    db.close()
    for p in (path, path + "-wal", path + "-shm"):
        if os.path.exists(p):
            os.remove(p)


if __name__ == "__main__":
    if sys.argv[1] == "base":
        base(sys.argv[2])
    else:
        run(sys.argv[2], sys.argv[3], int(sys.argv[4]) if len(sys.argv) > 4 else 13_000)
