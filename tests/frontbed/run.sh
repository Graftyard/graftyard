#!/usr/bin/env bash
# F334's front bed (`tests/m7/results/f334-front-plan.md`, "Phases"; `decisions/DECISIONS.md`, "`group-front`"): a
# fullbed (`tests/m7/wp4/load/fullbed.sh`, KEEP=1) with each site's `<site>-front` script (`workers/groupfront`) in a
# second `wrangler dev`, so the fronts run in their own workerd process and the members' process does only member and
# edge work. The edge reaches the fronts, and the fronts the members, through wrangler's dev registry
# (WRANGLER_REGISTRY_PATH), as separate scripts reach each other.
#   B=/dev/shm/<dir> bash tests/m7/wp4/load/fullbed.sh ... KEEP=1   # first: the bed, seeded
#   B=<same dir> bash tests/frontbed/run.sh up        # restart the bed's process with the edge bound to the fronts
#   B=<same dir> bash tests/frontbed/run.sh down      # restart it with today's edge config, no fronts
#   B=<same dir> SAME=1 bash tests/frontbed/run.sh up  # the control: the front scripts inside the members' process
#   B=<same dir> WINDOW_MS=100 bash tests/frontbed/run.sh up  # the fronts' FRONT_WINDOW in ms (phase 2's arms)
#   B=<same dir> bash tests/frontbed/run.sh audit     # the front build's edge, no fronts bound: every commit direct and
#                                                     # logged (`check.mjs` VIA=direct, the byte check's control)
# `up` builds workers/groupfront (test-faults) into $B/gf and workers/edge into $B/edge-front unless they exist
# (REBUILD=1 rebuilds), so the bed's own `$B/edge` build stays today's. Members keep their storage (`--persist-to`).
# Needs worker-build and tests/m0's wrangler. Run from the repository root.
set -uo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd); W=$root/tests/m0/node_modules/.bin/wrangler
B=${B:?set B to the fullbed directory}; P=${P:-8851}; FP=${FP:-8853}; what=${1:?up or down}
export WRANGLER_REGISTRY_PATH=$B/registry
# wrangler 4.153's local observability keeps every span and log line in a SQLite trace store under the persist dir: on
# the bed's tmpfs it grew to 2.5 GB in five arms and took the orb's memory, so the later arms measured a starved host.
export X_LOCAL_OBSERVABILITY=false X_LOCAL_EXPLORER=false
stop() {
  for port in "$@"; do
    pid=$(pgrep -f "wrangler.* dev --port $port " | head -1)
    [ -n "$pid" ] && kill -- -"$(ps -o pgid= "$pid" | tr -d ' ')" 2>/dev/null
  done
  sleep 2
}
ready() { for _ in $(seq 120); do grep -q "Ready on" "$1" && return 0; sleep 1; done; tail -30 "$1"; return 1; }
build() {
  [ -z "${REBUILD:-}" ] && [ -f "$2/index.js" ] && return 0
  rm -rf "$2"; (cd "$root/workers/$1" && worker-build --release --out-dir "$2" --features test-faults) >"$2.log" 2>&1 \
    || { tail -20 "$2.log"; exit 1; }
}
if [ "$what" != down ]; then
  build groupfront "$B/gf"; build edge "$B/edge-front"
fi
python3 - "$B" "$what" <<'PY'
import json, os, sys
b, what = sys.argv[1], sys.argv[2]
edge = json.load(open(f"{b}/w-edge0.json"))
site = json.load(open(f"{b}/w-site0.json"))
sites = json.loads(site["vars"]["GRAFTYARD_SITES"])
on = what == "up"
edge["main"] = f"{b}/edge/index.js" if what == "down" else f"{b}/edge-front/index.js"
edge["vars"] = {k: v for k, v in edge["vars"].items() if k != "FRONT_AUDIT"}
edge["durable_objects"]["bindings"] = [x for x in edge["durable_objects"]["bindings"] if not x["name"].startswith("GROUPFRONT_")]
if what != "down":
    edge["vars"]["FRONT_AUDIT"] = os.environ.get("FRONT_AUDIT", "1")
if on:
    edge["durable_objects"]["bindings"] += [
        {"name": f"GROUPFRONT_{s['id']}", "class_name": "GroupFront", "script_name": f"cw-front-{s['id']}"} for s in sites]
json.dump(edge, open(f"{b}/w-edge0-run.json", "w"))
# One `<site>-front` script per site: its class, and the members and registries of every site, as the edge binds them.
member = [x for x in edge["durable_objects"]["bindings"] if x["name"].split("_")[0] in ("MEMBER", "REGISTRY")]
for s in sites:
    json.dump({
        "name": f"cw-front-{s['id']}", "main": f"{b}/gf/index.js", "compatibility_date": "2026-10-01",
        "vars": {"GRAFTYARD_SITES": site["vars"]["GRAFTYARD_SITES"],
                 **({"FRONT_WINDOW_MS": os.environ["WINDOW_MS"]} if os.environ.get("WINDOW_MS") else {})},
        # The other sites' fronts too, for the bed's reset route (`/front/abort`), which resets a chain's every front.
        "durable_objects": {"bindings": [{"name": "GROUPFRONT", "class_name": "GroupFront"}] + member + [
            {"name": f"GROUPFRONT_{t['id']}", "class_name": "GroupFront", "script_name": f"cw-front-{t['id']}"}
            for t in sites if t["id"] != s["id"]]},
        "migrations": [{"tag": "v1", "new_sqlite_classes": ["GroupFront"]}],
    }, open(f"{b}/w-gf{s['id']}.json", "w"))
# The bed's driver (`w-front.json`) owns the port. With SAME=1 the fronts share its process, so its `/front/abort`
# goes to site 0's front script, which resets the chain's front on every site; the driver alone sends it to the edge.
front = json.load(open(f"{b}/w-front.json"))
front["main"] = f"{b}/driver-run.mjs"
front["services"] = [x for x in front["services"] if x["binding"] != "GF0"] + [{"binding": "GF0", "service": "cw-front-0"}]
json.dump(front, open(f"{b}/w-front-run.json", "w"))
open(f"{b}/driver-run.mjs", "w").write(
    'import driver from "./driver.mjs";\n'
    "export default { fetch(req, env) {\n"
    '  return new URL(req.url).pathname === "/front/abort" ? env.GF0.fetch(req) : driver.fetch(req, env);\n'
    "} };\n")
PY
stop "$P" "$FP"
cd "$B" || exit 1
same=(); drv=w-front.json
[ "$what" = up ] && [ -n "${SAME:-}" ] && same=(-c w-gf0.json -c w-gf1.json -c w-gf2.json) && drv=w-front-run.json
setsid "$W" dev --port "$P" --inspector-port $((P + 1000)) -c "$drv" -c w-site0.json -c w-site1.json -c w-site2.json \
  -c w-edge0-run.json "${same[@]}" --persist-to "$B/state" >"$B/dev.log" 2>&1 </dev/null &
ready "$B/dev.log" || exit 1
if [ "$what" = up ] && [ -z "${SAME:-}" ]; then
  setsid "$W" dev --port "$FP" --inspector-port $((FP + 1000)) -c w-gf0.json -c w-gf1.json -c w-gf2.json \
    --persist-to "$B/front-state" >"$B/front-dev.log" 2>&1 </dev/null &
  ready "$B/front-dev.log" || exit 1
fi
sleep 5
echo "frontbed $what on $P$([ "$what" = up ] && echo ", fronts on $([ -n "${SAME:-}" ] && echo $P || echo $FP)")"
