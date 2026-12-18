#!/usr/bin/env bash
# F349's front probe against graft-front's own build in local workerd (DECISIONS "`front-probe`"): builds workers/front,
# serves it with the version metadata binding and a stub edge behind `EDGE`, and checks what `graft-ops`' probe of a
# `FrontRoll` reads (`graftyard_release::gate::judge_front_probe`):
# - a probe (`x-graftyard-report-version` and `x-graftyard-probe`) gets the front's own version as
#   `x-graftyard-front-version` and the edge's as `x-graftyard-edge-version`, with the edge's status and body as they
#   are: 200 and GHES's meta from a correct edge, and F348's `404 Not Found` from one that takes every request as an SSH
#   front's;
# - a client's request gets neither version header and the edge's answer unchanged;
# - a probe adds nothing to the front's `GATE_ERRORS` counts (`/_front/status`, `errorsPending`), and a client's request
#   does.
# Exits 1 on any failed check. Run from the repository root.
set -uo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd); P=${P:-8799}; W=$root/tests/m0/node_modules/.bin/wrangler
B=$(mktemp -d)
cd "$root/workers/front" && worker-build --release --out-dir "$B/out" >"$B/build.log" 2>&1 \
  || { tail -20 "$B/build.log"; exit 1; }
python3 - "$B" "$root" <<'PY'
import json, sys
b, root = sys.argv[1], sys.argv[2]
sites = json.load(open(f"{root}/tests/m3/finish/sites4.json"))
# No install anchor: the front reads no `Release` view, so nothing is pinned and every request takes the deployment's
# split, as on an install between rolls. No site is bound, so a flush of the counts fails and they stay pending.
json.dump({"name": "frontprobe", "main": f"{b}/out/index.js", "compatibility_date": "2026-10-01",
           "version_metadata": {"binding": "VERSION"},
           "services": [{"binding": "EDGE", "service": "frontprobe-edge"}],
           "vars": {"GRAFTYARD_SITES": json.dumps(sites), "EDGE_SCRIPT": "frontprobe-edge"}},
          open(f"{b}/front.json", "w"))
open(f"{b}/.dev.vars", "w").write("FRONT_TOKEN=frontprobe\n")
# The edge: GHES's meta with its version report to a front's request, or with `?f348=1`, F348's edge, which answered
# every request as an SSH front's with `404 Not Found` and no version.
open(f"{b}/edge.js", "w").write("""export default { async fetch(req) {
  const u = new URL(req.url);
  if (u.searchParams.has("f348")) return new Response("Not Found\\n", { status: 404 });
  // GHES's admission (`graftyard_wire::serve`): no User-Agent, 403. graft-ops' binding call sends none of its own.
  if (!(req.headers.get("user-agent") || "").trim()) return new Response("Request forbidden by administrative rules.", { status: 403 });
  const h = { "content-type": "application/json; charset=utf-8", "x-edge-own": "1" };
  if (req.headers.has("x-graftyard-front")) h["x-graftyard-edge-version"] = "edge-n";
  if (u.pathname !== "/api/v3/meta") return new Response("{}", { status: 404, headers: h });
  return new Response(JSON.stringify({ verifiable_password_authentication: false, installed_version: "3.22.0" }),
    { status: 200, headers: h });
} }
""")
json.dump({"name": "frontprobe-edge", "main": f"{b}/edge.js", "compatibility_date": "2026-10-01"},
          open(f"{b}/edge.json", "w"))
# `edge-probe`'s bed, a second instance: graft-ops' stand-in calls the front over `FRONT` with graft-ops' props, or over
# `PLAIN` with none, as a client's request arrives. Local workerd has no gradual deployments, so the edge plays both
# versions by the override it receives: one naming it and N+1 answers as N+1 (F348's 404 with `?bad=1`), anything
# else as N, the deployment split's version.
N, N1 = "00000000-0000-4000-8000-00000000000a", "00000000-0000-4000-8000-00000000000b"
open(f"{b}/edge2.js", "w").write(f"""export default {{ async fetch(req) {{
  const u = new URL(req.url);
  const n1 = (req.headers.get("cloudflare-workers-version-overrides") || "") === 'frontprobe-edge2="{N1}"';
  const h = {{ "content-type": "application/json; charset=utf-8", "x-graftyard-edge-version": n1 ? "{N1}" : "{N}" }};
  if (n1 && u.searchParams.has("bad")) return new Response("Not Found", {{ status: 404, headers: h }});
  return new Response(JSON.stringify({{ installed_version: "3.22.0" }}), {{ status: 200, headers: h }});
}} }}
""")
open(f"{b}/ops.js", "w").write("""export default { async fetch(req, env) {
  const u = new URL(req.url);
  const h = new Headers({ "user-agent": "graft-ops-probe", "x-graftyard-probe": "1", "x-graftyard-report-version": "1" });
  h.set("cloudflare-workers-version-overrides", u.searchParams.get("override"));
  const via = u.searchParams.has("plain") ? env.PLAIN : env.FRONT;
  const r = await via.fetch(`https://git.example/api/v3/meta${u.searchParams.has("bad") ? "?bad=1" : ""}`, { headers: h });
  return Response.json({ status: r.status, body: await r.text(), headers: Object.fromEntries(r.headers) });
} }
""")
front = json.load(open(f"{b}/front.json"))
front.update(name="frontprobe2", services=[{"binding": "EDGE", "service": "frontprobe-edge2"}])
front["vars"]["EDGE_SCRIPT"] = "frontprobe-edge2"
json.dump(front, open(f"{b}/front2.json", "w"))
json.dump({"name": "frontprobe-edge2", "main": f"{b}/edge2.js", "compatibility_date": "2026-10-01"},
          open(f"{b}/edge2.json", "w"))
json.dump({"name": "frontprobe-ops", "main": f"{b}/ops.js", "compatibility_date": "2026-10-01",
           "services": [{"binding": "FRONT", "service": "frontprobe2", "props": {"probe": True}},
                        {"binding": "PLAIN", "service": "frontprobe2"}]}, open(f"{b}/ops.json", "w"))
open(f"{b}/versions", "w").write(f"{N} {N1}\n")
PY
"$W" dev --port $P -c "$B/front.json" -c "$B/edge.json" >"$B/dev.log" 2>&1 & DEV=$!
trap 'kill $DEV 2>/dev/null; wait $DEV 2>/dev/null; rm -rf "$B"' EXIT
for _ in $(seq 90); do grep -q "Ready on" "$B/dev.log" && break; sleep 1; done
ok=1
fail() { echo "  FAIL: $*"; ok=0; }
U="http://127.0.0.1:$P"
# get NAME PATH [curl args...]: the status in $c, headers in $B/NAME.h, body in $B/NAME.b.
get() { local n=$1 p=$2; shift 2; c=$(curl -s -m 30 -D "$B/$n.h" -o "$B/$n.b" -w '%{http_code}' "$@" "$U$p"); }
hdr() { grep -i "^$2:" "$B/$1.h" | head -1 | cut -d' ' -f2- | tr -d '\r'; }
# The front's own answers counted and not yet sent: each forwarded request is one, under the front's version
# (`gate::count`). With no site bound every flush fails, so they stay.
pending() { curl -s -m 30 -H 'x-front-token: frontprobe' "$U/_front/status" | python3 -c '
import json, sys
p = json.load(sys.stdin)["errorsPending"]
print(sum(a["answers"] for k, e in p.items() if k == "front" for a in [*e["versions"].values(), e["unversioned"]]))'; }
# The first count flushes at once (`FLUSH_MS` from 0); later ones within the minute stay pending.
get warm /api/v3/meta
# graft-ops' probe headers as `gate::front_probe_headers` sends them, with curl's own User-Agent taken off.
probe=(-A '' -H 'user-agent: graft-ops-probe' -H 'x-graftyard-report-version: 1' -H 'x-graftyard-probe: 1')
before=$(pending); echo "pending answers after the first request: $before"
get good /api/v3/meta "${probe[@]}"
fv=$(hdr good x-graftyard-front-version); ev=$(hdr good x-graftyard-edge-version)
echo "probe, correct edge: $c front=$fv edge=$ev $(head -c 100 "$B/good.b")"
[ "$c" = 200 ] || fail "want 200"
[ -n "$fv" ] || fail "no x-graftyard-front-version on a probe"
[ "$ev" = edge-n ] || fail "no edge version on a probe"
grep -q '"installed_version":"3.22.0"' "$B/good.b" || fail "not GHES's meta"
get noua /api/v3/meta -A '' -H 'x-graftyard-report-version: 1' -H 'x-graftyard-probe: 1'
echo "probe with no User-Agent: $c"; [ "$c" = 403 ] || fail "the stub edge took a request with no User-Agent"
get bad "/api/v3/meta?f348=1" "${probe[@]}"
echo "probe, F348's edge: $c front=$(hdr bad x-graftyard-front-version) edge=$(hdr bad x-graftyard-edge-version) $(head -c 40 "$B/bad.b" | tr -d '\n')"
[ "$c" = 404 ] || fail "want F348's 404 passed on"
[ "$(cat "$B/bad.b")" = "Not Found" ] || fail "want F348's body passed on"
[ -n "$(hdr bad x-graftyard-front-version)" ] || fail "no front version on F348's answer"
[ -z "$(hdr bad x-graftyard-edge-version)" ] || fail "F348's edge reported a version"
after=$(pending); echo "pending answers after two probes: $after"
[ "$after" = "$before" ] || fail "a probe was counted ($before -> $after)"
get client /api/v3/meta
echo "client: $c front=$(hdr client x-graftyard-front-version) edge=$(hdr client x-graftyard-edge-version) own=$(hdr client x-edge-own)"
[ "$c" = 200 ] || fail "want 200"
[ -z "$(hdr client x-graftyard-front-version)$(hdr client x-graftyard-edge-version)" ] || fail "a client got a version header"
[ "$(hdr client x-edge-own)" = 1 ] || fail "the edge's own header was taken off"
cmp -s "$B/client.b" "$B/good.b" || fail "a client's body differs from the probe's"
counted=$(pending); echo "pending answers after a client's request: $counted"
[ "$counted" = $((after + 1)) ] || fail "a client's request was not counted ($after -> $counted)"
# `edge-probe`: an EdgeRoll's probe of the edge's N+1 through the front. The front passes graft-ops' override to the
# edge only on a call with graft-ops' props, and says so with `x-graftyard-probe-override`; a client's override (no
# props) and one that names another script never reach the edge.
P2=$((P + 1)); U2="http://127.0.0.1:$P2"
"$W" dev --port $P2 -c "$B/ops.json" -c "$B/front2.json" -c "$B/edge2.json" >"$B/dev2.log" 2>&1 & DEV2=$!
trap 'kill $DEV $DEV2 2>/dev/null; wait $DEV $DEV2 2>/dev/null; rm -rf "$B"' EXIT
for _ in $(seq 90); do grep -q "Ready on" "$B/dev2.log" && break; sleep 1; done
read -r N N1 <"$B/versions"
# edge NAME QUERY: the stand-in's call; prints status, the edge's version, and whether the front sent the override.
edge() { curl -s -m 30 "$U2/?$2" >"$B/$1.json"; python3 -c '
import json, sys
a = json.load(open(sys.argv[1])); h = a["headers"]
print(a["status"], h.get("x-graftyard-edge-version", "-"), h.get("x-graftyard-probe-override", "-"))' "$B/$1.json"; }
o1="override=frontprobe-edge2%3D%22$N1%22"
r=$(edge e1 "$o1"); echo "edge probe, graft-ops' props, override names N+1: $r"
[ "$r" = "200 $N1 1" ] || fail "want 200 from N+1 with the override reported sent"
r=$(edge e2 "$o1&bad=1"); echo "edge probe of a bad N+1 (404): $r"
[ "$r" = "404 $N1 1" ] || fail "want N+1's own 404, reported sent"
r=$(edge e3 "$o1&plain=1"); echo "the same override with no props (a client's): $r"
[ "$r" = "200 $N -" ] || fail "a client's override reached the edge"
r=$(edge e4 "override=frontprobe2%3D%22$N1%22"); echo "graft-ops' props, override names the front, not the edge: $r"
[ "$r" = "200 $N -" ] || fail "an override naming another script reached the edge"
r=$(edge e5 "override=frontprobe-edge2%3D%22$N1%22%2C%20frontprobe2%3D%22$N%22"); echo "graft-ops' props, an override naming two scripts: $r"
[ "$r" = "200 $N -" ] || fail "an override naming more than the edge reached it"
if [ $ok = 1 ]; then echo "frontprobe: PASS"; else echo "frontprobe: FAIL"; tail -30 "$B/dev.log"; exit 1; fi
