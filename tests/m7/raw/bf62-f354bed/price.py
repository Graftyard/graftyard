# Statements per command over one priced arm: the leader's `rowsBy` runs delta by statement kind, divided by the
# commands answered 2xx (cal.jsonl). `feed_ring` is a follower's feed and is left out, so a leader that led only part of
# the arm is not charged for it. Needs a build whose `commit_tx` clears its counts on an empty flush (`txn.rs`); an
# earlier build counted the transaction before an empty flush again. Usage: python3 price.py run-dir...
import json, os, sys

for d in sys.argv[1:]:
    snap = lambda n: json.load(open(os.path.join(d, f"rowsby-{n}.json")))["out"]
    b, a = snap("before"), snap("after")
    lead = next(x for x in a if x["role"] == "leader")
    pre = next(x for x in b if x["site"] == lead["site"])
    step = next(json.loads(l)["step"] for l in open(os.path.join(d, "cal.jsonl")) if '"step"' in l)
    ok = sum(c for k, v in step["kinds"].items() if k.startswith("cmd:") for code, c in v["codes"].items() if code.startswith("2"))
    was = (pre.get("rowsBy") or {"by": {}})["by"]
    runs = {k: v["runs"] - was.get(k, {}).get("runs", 0) for k, v in lead["rowsBy"]["by"].items()}
    runs = {k: n for k, n in runs.items() if n and "feed_ring" not in k}
    total = sum(runs.values())
    fts = sum(n for k, n in runs.items() if "_fts" in k)
    print(json.dumps({"arm": os.path.basename(d), "leader": lead["site"], "ok2xx": ok, "stmts": total,
                      "perCmd": round(total / ok, 2), "fts": fts, "ftsPerCmd": round(fts / ok, 2),
                      "byKind": dict(sorted(runs.items(), key=lambda x: -x[1]))}))
