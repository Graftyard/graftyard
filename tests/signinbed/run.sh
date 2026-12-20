#!/usr/bin/env bash
# signinbed: M7-WP10's sign-in, OAuth pages, and org two-factor requirement through the edge's own wasm in local
# workerd, at $0. It reuses coldwrite's bed (`tests/coldwrite`: three site scripts on the site's head build, its member
# stand-in and front) with one edge script on the head build, with FORMATS_ENABLED adding Tokens 0x11.2, Authz 0x12.19,
# Identity 0x14.7, REST issue create's 32.29, F374's hashed sessions, Identity 0x14.13, and for F62's token page
# Tokens 0x11.6 (classic scopes), Identity 0x14.15 (the listing) and Authz 0x12.31 (the OAuth Apps page), and Authz 0x12.32 (an account's own delete), Authz 0x12.21 and 0x12.33 (the GitHub Apps page), and Authz 0x12.34 (installations), and Authz 0x12.37 with GRAFTYARD_MEMBERS on the sites (F62 group 9), and Identity 0x14.9 (the site admin's suspend, for F62's stafftools), with a stand-in
# `graft-ops` (`OPS`) that answers `/mint` with a fake token, as tenantbed's does. `drive.mjs` seeds an org, two users and a collaborator through the edge's `/_bed/identity`, then
# drives the private web API (`/_t/ui/`) as the pages do and checks every answer (see its header). Exits 1 on any other.
#   bash tests/signinbed/run.sh            # build site and edge, serve, drive, stop
#   B=<dir> bash tests/signinbed/run.sh    # reuse builds already in <dir>/{site,edge}
# Needs worker-build and tests/m0's wrangler. Run from the repository root.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../.." && pwd); cw=$root/tests/coldwrite
P=${P:-8793}; W=${WRANGLER:-$root/tests/m0/node_modules/.bin/wrangler}
[ -x "$W" ] || { echo "no wrangler at $W"; exit 1; }
B=${B:-$(mktemp -d)}; cp "$cw/site.mjs" "$B/"
build() { (cd "$root/workers/$1" && worker-build --release --out-dir "$B/$1" --features test-faults) >"$B/build-$1.log" 2>&1 \
  || { tail -20 "$B/build-$1.log"; exit 1; }; }
[ -f "$B/site/index.js" ] || build site
[ -f "$B/edge/index.js" ] || build edge
ln -sfn "$B/site" "$B/out"
cat >"$B/ops.mjs" <<'EOF'
// The bed's `graft-ops`, as tenantbed's: `/mint` answers a fake token that names the grant it was sent.
export default {
  async fetch(req) {
    if (new URL(req.url).pathname !== "/mint") return new Response("{}", { status: 404 });
    const g = await req.json();
    return Response.json({ token: `ghs_bed_${g.installation}_${g.app}`, expires_at: Date.now() + 3600000, jti: "bed" });
  },
};
EOF
python3 - "$cw" "$B" "$root" <<'PY' || exit 1
import json, sys
cw, b, root = sys.argv[1:]
def edit(text, old, new):
    assert text.count(old) == 1, f"not found once: {old!r}"
    return text.replace(old, new)
d = open(f"{cw}/driver.mjs").read()
d = edit(d, "    return env[`EDGE${n}`].fetch(req);\n",
         '    if (req.headers.get("x-cw-host")) { url.hostname = "cw.example"; '
         "return env[`EDGE${n}`].fetch(new Request(url, req)); }\n    return env[`EDGE${n}`].fetch(req);\n")
open(f"{b}/driver.mjs", "w").write(d)
r = open(f"{cw}/run.sh").read()
r = edit(r, '32.12,32.14,18.3"', '32.12,32.14,18.3,17.2,18.19,20.7,32.29,20.13,17.6,20.15,18.31,18.32,18.21,18.33,18.34,18.37,20.9"')
# F62 group 9: the sites run the `Members` consumer (`workers/site/src/members.rs`), as a site day sets it.
r = edit(r, '"vars": {"SITE_ID": str(me),', '"vars": {"SITE_ID": str(me), "GRAFTYARD_MEMBERS": "1",')
json.dump({"name": "sb-ops", "main": f"{b}/ops.mjs", "compatibility_date": "2026-10-01"}, open(f"{b}/w-ops.json", "w"))
r = edit(r, '        "r2_buckets": buckets,\n    }, open(f"{b}/w-edge{n}.json", "w"))',
         '        "r2_buckets": buckets, "services": [{"binding": "OPS", "service": "sb-ops"}],\n'
         '    }, open(f"{b}/w-edge{n}.json", "w"))')
r = edit(r, 'for n in $(seq 0 $((EDGES - 1))); do cfgs+=(-c "$B/w-edge$n.json"); done',
         'for n in $(seq 0 $((EDGES - 1))); do cfgs+=(-c "$B/w-edge$n.json"); done\ncfgs+=(-c "$B/w-ops.json")')
r = edit(r, 'here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../.." && pwd)', f"here={cw}; root={root}")
r = edit(r, 'B=${B:-$(mktemp -d)}; cp "$here"/site.mjs "$here"/driver.mjs "$B/"', 'B=${B:-$(mktemp -d)}')
open(f"{b}/bed.sh", "w").write(r)
PY
rm -rf "$B/state" "$B/seed.json"
P=$P B=$B EDGES=1 KEEP=1 bash "$B/bed.sh" >"$B/bed.log" 2>&1; tail -3 "$B/bed.log"
pid=$(pgrep -f -n "wrangler dev --port $P ")
stop() { [ -n "$pid" ] && { kill -- -"$pid" 2>/dev/null || kill "$pid" 2>/dev/null; }; }
trap stop EXIT
[ -f "$B/seed.json" ] || { echo "the bed did not seed"; exit 1; }
node "$here/drive.mjs" "http://127.0.0.1:$P" "$B"; r=$?
echo "signinbed: $([ $r = 0 ] && echo PASS || echo FAIL)"
[ $r = 0 ]
