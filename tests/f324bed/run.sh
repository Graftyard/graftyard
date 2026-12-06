#!/usr/bin/env bash
# f324bed: OPEN-QUESTIONS F324's edge half through the edge's and the site's own wasm in local workerd, at $0. It uses
# coldwrite's bed (`tests/coldwrite`: three site scripts on the site's head build, its seed) with one edge script on
# the head build, FORMATS_ENABLED adding the forks formats, F324's Authz 18.25 and repository 32.62, and the write
# formats the probes send (32.13 repository update, 32.29 REST issue create, 32.37 milestones, 20.2 SSH keys).
# `drive.mjs` forks the seeded `cw/r` with the edge killed after the commit point (`x-graft-kill: after_fork`), so
# the fork stays pending with no `created` row, and checks: every client write kind answers 404 (REST PATCH, issue
# create, GraphQL mutation, task API policy write, git receive-pack advertisement and POST over HTTPS, and the same
# over the SSH front's path), while `GET /repos` answers `fork: true` with `parent` and `source`; then it finishes the
# fork through the site's `Audit` consumer and checks writes go through. Kept REST replies go to
# `$GRAFTYARD_REPLIES` for `crates/api/gh/validate.py`.
#   bash tests/f324bed/run.sh              # build site and edge, serve, seed, drive, stop
#   B=<dir> bash tests/f324bed/run.sh      # reuse builds already in <dir>/{site,edge}
# Needs worker-build, git and tests/m0's wrangler. Run from the repository root.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../.." && pwd); cw=$root/tests/coldwrite
P=${P:-8794}; W=${WRANGLER:-$root/tests/m0/node_modules/.bin/wrangler}
[ -x "$W" ] || { echo "no wrangler at $W"; exit 1; }
B=${B:-$(mktemp -d)}; cp "$cw/site.mjs" "$B/"
build() { (cd "$root/workers/$1" && worker-build --release --out-dir "$B/$1" --features test-faults) >"$B/build-$1.log" 2>&1 \
  || { tail -20 "$B/build-$1.log"; exit 1; }; }
[ -f "$B/site/index.js" ] || build site
[ -f "$B/edge/index.js" ] || build edge
ln -sfn "$B/site" "$B/out"
python3 - "$cw" "$B" "$root" <<'PY' || exit 1
import sys
cw, b, root = sys.argv[1:]
def edit(text, old, new):
    assert text.count(old) == 1, f"not found once: {old!r}"
    return text.replace(old, new)
d = open(f"{cw}/driver.mjs").read()
# `/api/` under the edge's host; `x-cw-ssh` reaches the edge as the SSH front's service binding does.
d = edit(d, "    return env[`EDGE${n}`].fetch(req);\n",
         '    if (req.headers.get("x-cw-ssh")) { url.hostname = "git.graft"; '
         "return env[`SSH${n}`].fetch(new Request(url, req)); }\n"
         '    if (url.pathname.startsWith("/api/")) { url.hostname = "cw.example"; '
         "return env[`EDGE${n}`].fetch(new Request(url, req)); }\n    return env[`EDGE${n}`].fetch(req);\n")
open(f"{b}/driver.mjs", "w").write(d)
r = open(f"{cw}/run.sh").read()
r = edit(r, '32.12,32.14,18.3"', '32.12,32.14,18.3,18.16,16.4,33.1,32.34,18.25,32.62,32.13,32.29,32.37,20.2"')
r = edit(r, '"PING_MS": ping_ms[me]}', '"PING_MS": ping_ms[me], "GRAFTYARD_AUDIT": "1"}')
# The front binds each edge twice: plainly, and with the SSH front's props.
r = edit(r, '+ [{"binding": f"EDGE{n}", "service": f"cw-edge-{n}"} for n in range(edges)]',
         '+ [{"binding": f"EDGE{n}", "service": f"cw-edge-{n}"} for n in range(edges)]'
         ' + [{"binding": f"SSH{n}", "service": f"cw-edge-{n}", "props": {"ssh": True}} for n in range(edges)]')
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
echo "f324bed: $([ $r = 0 ] && echo 'a pending fork takes no write and renders as a fork' || echo FAIL)"
[ $r = 0 ]
