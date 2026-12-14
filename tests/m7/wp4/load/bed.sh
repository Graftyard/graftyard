#!/usr/bin/env bash
# BF-62's load client against the edge's and the site's own builds (test-faults) in local workerd, before any hosted
# row: tests/coldwrite's bed (three site scripts, one edge, seeded with owner `cw`, repository `cw/r` and its PAT),
# then `users.mjs` makes USERS users and joins them to cw/r as collaborators, ISSUES issues are opened, and the client
# (`cal.mjs`) runs in a second local workerd with N clients over STEPS against the bed's front. No git cache shard runs
# in this bed, so the branch steps' git data calls answer 5xx here and are left out (MIX=nogit sends their share as
# comments); comments, issues and releases go through the real edge and members. Prints the per-step table.
#   B=<dir on disk> bash tests/m7/wp4/load/bed.sh     # KEEP=1 leaves both workerds up
# Needs worker-build and tests/m0's wrangler. Run from the repository root.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../../../.." && pwd)
B=${B:?set B to a directory on disk}; P=${P:-8831}; LP=$((P + 1)); W=$root/tests/m0/node_modules/.bin/wrangler
USERS=${USERS:-24}; N=${N:-6}; STEPS=${STEPS:-4:20,8:20}; ISSUES=${ISSUES:-8}
mkdir -p "$B"
# coldwrite's edge enables graft-m1's 16 formats; the load needs BF-62's rows' 70 (tests/m7/wp4/formats.txt), so
# coldwrite's run.sh runs from a copy that writes them into the edge config.
python3 - "$root" "$B/cw-run.sh" <<'PY' || exit 1
import re, sys
root, out = sys.argv[1], sys.argv[2]
s = open(f"{root}/tests/coldwrite/run.sh").read()
fm = open(f"{root}/tests/m7/wp4/formats.txt").read().strip()
s, n = re.subn(r'formats = "[^"]*"', f'formats = "{fm}"', s)
s, m = re.subn(r'^here=.*$', f'here={root}/tests/coldwrite; root={root}', s, flags=re.M)
assert n == 1 and m == 1, (n, m)
open(out, "w").write(s)
PY
KEEP=1 EDGES=1 CALL_MS=0,0,0 PING_MS=${PING_MS:-0,0,0} B=$B P=$P bash "$B/cw-run.sh" || exit 1
devpid=$(pgrep -f "wrangler.* dev --port $P" | head -1)
# The edge routes its API by the request's host (`cw.example`), and Node's and workerd's fetch send the URL's: the
# front (coldwrite's driver.mjs, which wrangler reloads) sets the URL's host before it forwards.
sed -i 's#const n = req.headers.get("x-cw-edge") ?? "0";#const n = req.headers.get("x-cw-edge") ?? "0";\n    if (url.hostname !== "cw.example") { url.hostname = "cw.example"; url.port = ""; req = new Request(url, req); }#' "$B/driver.mjs"
sleep 5
F=http://127.0.0.1:$P
cleanup() { [ -n "${lpid:-}" ] && kill -- -"$lpid" 2>/dev/null; [ -n "$devpid" ] && kill -- -"$(ps -o pgid= "$devpid" | tr -d ' ')" 2>/dev/null; }
[ -n "${KEEP:-}" ] || trap cleanup EXIT
node -e "require('fs').writeFileSync('$B/owner.pat', require('$B/seed.json').token, {mode: 0o600})"
printf %s cw-bed >"$B/bed.token"; chmod 600 "$B/bed.token"
# The repository's group exists once a git advertisement makes it (`ensure_group`), as tests/f276bed does.
curl -s -o /dev/null -w "advertisement %{http_code}\n" -u "x:$(cat "$B/owner.pat")" "$F/cw/r.git/info/refs?service=git-upload-pack"
node "$here/users.mjs" "$F" "$B/bed.token" "$B" cw/r "$B/owner.pat" "$USERS" || exit 1
for k in $(seq "$ISSUES"); do
  curl -s -o /dev/null -w "issue %{http_code}\n" -H "authorization: token $(cat "$B/owner.pat")" -H "user-agent: bed" \
    -X POST "$F/api/v3/repos/cw/r/issues" -d "{\"title\":\"bed issue $k\"}"
done | sort | uniq -c
# The client in its own workerd, as `<prefix>-load` runs it, without global_fetch_strictly_public (the bed is local).
node --input-type=module -e "
import { config } from '$here/plan.mjs';
const c = { ...config({ name: 'bf62cal-bed', flags: ['nodejs_compat'] }), main: '$here/cal.mjs', vars: { TOKEN: 'bed-load-token' } };
delete c.workers_dev; delete c.preview_urls;
(await import('node:fs')).writeFileSync('$B/w-load.json', JSON.stringify(c));
"
printf %s bed-load-token >"$B/load.token"
(cd "$B" && setsid "$W" dev --port "$LP" -c "$B/w-load.json" --persist-to "$B/load-state" >"$B/load-dev.log" 2>&1 & echo $! >"$B/load.pid")
lpid=$(cat "$B/load.pid")
for _ in $(seq 60); do grep -q "Ready on" "$B/load-dev.log" && break; sleep 1; done
grep -q "Ready on" "$B/load-dev.log" || { tail -20 "$B/load-dev.log"; exit 1; }
LOAD=http://127.0.0.1:$LP EDGE=$F REPO=cw/r MAIN=0000000000000000000000000000000000000000 USERS=$B/users.json N=$N STEPS=$STEPS \
  ISSUES=$ISSUES FIRST_ISSUE=1 ISSUE_CAP=1 MIX=${MIX:-nogit} node "$here/drive.mjs" run "$B"
