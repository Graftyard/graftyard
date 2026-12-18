#!/usr/bin/env bash
# dfbed: `detail-fanout` in local workerd, at $0 (`decisions/DECISIONS.md`, "`detail-fanout`"). Three site scripts of
# the site's own build (test-faults), each serving each `GitShard` from its own local `shard-server`
# (containers/git/server) through `tests/shardrouter` and the test-faults `SHARD_URL` seam, as tests/capbed does, and
# one edge script of the edge's own build (test-faults). `seed.mjs` (capbed's) makes owner `capa` with repository `r`
# and a PAT; `driver.py` pushes `main` with git, asks the repository leader for k (`/bench_seed {"fanout": K}`), then
# makes REST ref writes as BF-62's load does (`POST git/refs` at main, `POST git/trees` and `git/commits`, `PATCH
# git/refs` to that commit) and races pairs of PATCHes from one old tip to two new commits. The spread is counted per
# shard object, from the first shard's test-faults `fanoutFwd` lines in workerd's log. Pass (the driver's docstring):
# REST ref writes reach at least two pool shards, their forwards come back (409 or 503) under 10%, no race lets both
# writes of a pair apply, and workerd logs no wasm trap.
#   bash tests/dfbed/run.sh                 # build, serve, seed, drive, stop
#   B=<dir> bash tests/dfbed/run.sh         # reuse builds in <dir>/{site,edge}
# Needs worker-build, go, git, python3 and tests/m0's wrangler. Run from the repository root.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../.." && pwd)
P=${P:-8796}; W=${WRANGLER:-$root/tests/m0/node_modules/.bin/wrangler}; SP=${SP:-8860}
[ -x "$W" ] || { echo "no wrangler at $W (npm ci in tests/m0)"; exit 1; }
B=${B:-$(mktemp -d)}; cp "$here"/site.mjs "$here"/front.mjs "$B/"
export X_LOCAL_OBSERVABILITY=false X_LOCAL_EXPLORER=false
for w in site edge; do
  if [ ! -f "$B/$w/index.js" ]; then
    (cd "$root/workers/$w" && worker-build --release --out-dir "$B/$w" --features test-faults) >"$B/$w.log" 2>&1 \
      || { tail -20 "$B/$w.log"; exit 1; }
  fi
done
(cd "$root/containers/git/server" && go build -o "$B/shard-server" .) || exit 1
(cd "$root/tests/shardrouter" && go build -o "$B/shardrouter" .) || exit 1
ln -sfn "$B/site" "$B/out"
# Each run seeds from nothing: the members' storage and the shard servers' disks of an earlier run go.
rm -rf "$B/state" "$B"/data[012]
pids=()
for s in 0 1 2; do
  mkdir -p "$B/data$s"
  "$B/shardrouter" -listen "127.0.0.1:$((SP + s))" -root "$B/data$s" -server "$B/shard-server" >"$B/shard$s.log" 2>&1 &
  pids+=($!)
done
python3 - "$B" "$root" "$SP" <<'PY'
import json, sys
b, root, sp = sys.argv[1], sys.argv[2], int(sys.argv[3])
sites = json.load(open(f"{root}/tests/m3/finish/sites4.json"))[:3]
for s in sites:
    s["script"] = f"df-site-{s['id']}"
    s["bucket"] = f"df-packs-{s['id']}"
genesis = json.load(open(f"{root}/tests/m1/wp7/genesis.json"))["placements"]
classes = [("MEMBER", "Member"), ("REGISTRY", "Registry"), ("SHARD", "GitShard"), ("HOOKSEQ", "HookSequencer"),
           ("SEARCH", "SearchShard"), ("INBOX", "Inbox"), ("LOGRELAY", "LogRelay"), ("BROKER", "RunnerBroker"),
           ("RATE", "RateCounter")]
buckets = [{"binding": f"BUCKET_{t['id']}", "bucket_name": t["bucket"]} for t in sites]
formats = open(f"{root}/tests/m7/wp4/formats.txt").read().strip()
json.dump({"name": "df-front", "main": f"{b}/front.mjs", "compatibility_date": "2026-10-01",
           "services": [{"binding": "SITE0", "service": "df-site-0"}, {"binding": "EDGE0", "service": "df-edge-0"}]},
          open(f"{b}/w-front.json", "w"))
for s in sites:
    me = s["id"]
    json.dump({
        "name": s["script"], "main": f"{b}/site.mjs", "compatibility_date": "2026-10-01",
        "vars": {"SITE_ID": str(me), "GRAFTYARD_SITES": json.dumps(sites), "GRAFTYARD_GENESIS": json.dumps(genesis),
                 "SHARD_URL": f"http://127.0.0.1:{sp + me}/o/{{object}}"},
        "durable_objects": {"bindings": [
            {"name": f"{n}_{t['id']}", "class_name": c, **({} if t["id"] == me else {"script_name": t["script"]})}
            for n, c in classes for t in sites]},
        "r2_buckets": buckets,
        "migrations": [{"tag": "v1", "new_sqlite_classes": [c for _, c in classes]}],
    }, open(f"{b}/w-site{me}.json", "w"))
v = {"PLAN": "pro", "SSH_OPTION": "off", "EDGE_CAP_BYTES": "80000000", "FORMATS_ENABLED": formats,
     "PART_BYTES": "5242880", "HOST": "cb.example", "GRAFTYARD_SITES": json.dumps(sites),
     "GRAFTYARD_GENESIS": json.dumps(genesis), "LOGINS": "{}"}
json.dump({
    "name": "df-edge-0", "main": f"{b}/edge/index.js", "compatibility_date": "2026-10-01", "vars": v,
    "durable_objects": {"bindings": [{"name": f"{c}_{t['id']}", "class_name": k, "script_name": t["script"]}
                                     for c, k in classes for t in sites]},
    "r2_buckets": buckets,
}, open(f"{b}/w-edge0.json", "w"))
open(f"{b}/.dev.vars", "w").write("BED_TOKEN=cb-bed\n")
PY
cfgs=(-c "$B/w-front.json" -c "$B/w-site0.json" -c "$B/w-site1.json" -c "$B/w-site2.json" -c "$B/w-edge0.json")
cd "$B" && { setsid "$W" dev --port $P "${cfgs[@]}" --persist-to "$B/state" >"$B/dev.log" 2>&1 & DEV=$!; cd - >/dev/null; }
stop() { kill -- -$DEV 2>/dev/null; wait $DEV 2>/dev/null; kill "${pids[@]}" 2>/dev/null; }
[ -z "${KEEP:-}" ] && trap 's=$?; stop; exit $s' EXIT
for _ in $(seq 120); do grep -q "Ready on" "$B/dev.log" && break; sleep 1; done
grep -q "Ready on" "$B/dev.log" || { tail -30 "$B/dev.log"; exit 1; }
echo "bed up on $P in $B"
F=http://127.0.0.1:$P
node "$root/tests/capbed/seed.mjs" "$F" cb-bed "$B" || { tail -30 "$B/dev.log"; exit 1; }
[ -n "${KEEP:-}" ] && { echo "KEEP: dev pid $DEV, shard servers ${pids[*]}"; exit 0; }
ok=0
python3 "$here/driver.py" "$F" "$B" || ok=1
if grep -qE "memory access out of bounds|RuntimeError: unreachable" "$B/dev.log"; then echo "FAIL: wasm trap in workerd's log"; ok=1; fi
exit $ok
