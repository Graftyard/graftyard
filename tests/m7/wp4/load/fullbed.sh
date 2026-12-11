#!/usr/bin/env bash
# BF-62's full row at $0 (`tests/m7/results/m7-wp4-bf62.md`, "The full row's rate and cost"): its own drivers in local
# workerd on the site's and the edge's own builds (test-faults). tests/f276bed's members (`/m`) on tests/coldwrite's
# three site scripts and one edge, with BF-62's 70 formats and `GRAFTYARD_SPLIT_KEEP=1` on each site as the row's site
# day sets it; `users.mjs`'s users and ISSUES issues; then, each the row's own code through lib.mjs's MEMBER_FRONT:
#   - seedrows.mjs to TARGET bytes a member (default 451 MB);
#   - `splitAt` SPLIT_ROOM (3 MB; 0.5 MB at 4 a second) above the largest member, the stand-in for `SPLIT_AT`, with no `force`;
#   - the Worker load client (`cal.mjs`) at RATE (4) a second under `drive.mjs` UNTIL=dropped, which must see
#     `MetaSplit`, the seed and `MetaDropped` on its own and stop AFTER_MIN (1) after it;
#   - row.mjs `slim`, unloaded, to the slim's end, then row.mjs `halfcheck` over every moved row on every member;
#   - row.mjs `follow` from the pre-split feed cursor, every FOLLOW_EVERY (1) minutes from before the load to after
#     the check, as the row's `follow` step runs it, then stopped as `after` stops it (`follow.stop`).
# No git cache shard runs here, so the branch steps go as comments (MIX=nogit). There is no meter, so the stage pages
# are proven in cal.test.mjs, not here.
# Put B on tmpfs (/dev/shm): on the orb's disk each member's storage sync takes about 1 s, the leader's rounds take
# seconds, and the followers shed nearly every read, so the load never grows the leader (2026-12-09, at 2 to 8 a
# second). On tmpfs the bed answers RATE (4) with no 503 after the first minute. It proves the wiring, not a rate.
#   B=/dev/shm/<dir> bash tests/m7/wp4/load/fullbed.sh     # KEEP=1 leaves both workerds up
#   FROM=load B=<same dir> bash tests/m7/wp4/load/fullbed.sh   # the load on, against a bed already up and seeded
#   COLOS=LAX,ORD ...   # each request from one of these colos, so `suspect` reports can withhold (F354)
#   UNTIL= FROM=load ...  # a plain LOAD_S load with no split watch (F354's arms, `churnwatch.mjs`)
# Needs worker-build and tests/m0's wrangler. Run from the repository root.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../../../.." && pwd); wp4=$(dirname "$here")
B=${B:?set B to a directory, on tmpfs}; P=${P:-8851}; LP=$((P + 1)); W=$root/tests/m0/node_modules/.bin/wrangler
USERS=${USERS:-24}; N=${N:-6}; ISSUES=${ISSUES:-8}; RATE=${RATE:-4}; TARGET=${TARGET:-451000000}
mkdir -p "$B"
F=http://127.0.0.1:$P; K=$B/k
if [ "${FROM:-}" != load ]; then
python3 - "$root" "$B/cw-run.sh" <<'PY' || exit 1
import re, sys
root, out = sys.argv[1], sys.argv[2]
s = open(f"{root}/tests/coldwrite/run.sh").read()
fm = open(f"{root}/tests/m7/wp4/formats.txt").read().strip()
subs = [(r'formats = "[^"]*"', f'formats = "{fm}"'), (r'^here=.*$', f'here={root}/tests/coldwrite; root={root}'),
        (r'"PING_MS": ping_ms\[me\]\}', '"PING_MS": ping_ms[me], "GRAFTYARD_SPLIT_KEEP": "1"}')]
for a, b in subs:
    s, n = re.subn(a, b, s, flags=re.M)
    assert n == 1, a
open(out, "w").write(s)
PY
KEEP=1 EDGES=1 CALL_MS=0,0,0 B=$B P=$P bash "$B/cw-run.sh" || exit 1
devpid=$(pgrep -f "wrangler.* dev --port $P" | head -1)
# f276bed's site entry (`/m`), and a front that sends `/m` to site 0 and sets the edge's host (`cw.example`).
cp "$root/tests/f276bed/site.mjs" "$B/site.mjs"
sed -e 's#if (url.pathname === "/mk") return#if (["/mk", "/m"].includes(url.pathname)) return#' \
  -e 's#const n = req.headers.get("x-cw-edge") ?? "0";#const n = req.headers.get("x-cw-edge") ?? "0";\n    if (url.hostname !== "cw.example") { url.hostname = "cw.example"; url.port = ""; req = new Request(url, req); }#' \
  "$root/tests/coldwrite/driver.mjs" >"$B/driver.mjs"
# COLOS (F354): local workerd gives every request colo LAX, so the edge's `suspect` reports name one colo and no
# follower ever withholds (SUSPECT needs two). COLOS=LAX,ORD gives each request one of them at random, as the hosted
# load arrived from several. Unset leaves the front as it was.
if [ -n "${COLOS:-}" ]; then
  sed -i "s#return env\[\`EDGE\${n}\`\].fetch(req);#const colos = \"$COLOS\".split(\",\");\n    req = new Request(req, { cf: { ...(req.cf ?? {}), colo: colos[Math.floor(Math.random() * colos.length)] } });\n    return env[\`EDGE\${n}\`].fetch(req);#" "$B/driver.mjs"
  grep -q "const colos" "$B/driver.mjs" || { echo "COLOS: the front was not changed"; exit 1; }
fi
sleep 8
fi
cleanup() { [ -n "${lpid:-}" ] && kill -- -"$lpid" 2>/dev/null; [ -n "$devpid" ] && kill -- -"$(ps -o pgid= "$devpid" | tr -d ' ')" 2>/dev/null; }
devpid=$(pgrep -f "wrangler.* dev --port $P" | head -1)
[ -n "${KEEP:-}" ] || trap cleanup EXIT
export M7W4=$K MEMBER_FRONT=$F GRAFT_EDGE=$F
if [ "${FROM:-}" != load ]; then
# The row's files as lib.mjs reads them (`M7W4`): the owner's PAT as m7w's, and the bed's repository as seed.json's.
mkdir -p "$K/row"; chmod 700 "$K"
node -e "require('fs').writeFileSync('$K/row/m7w.pat', require('$B/seed.json').token, {mode: 0o600})"
printf %s cw-bed >"$K/bed.token"; printf %s bed-tools >"$K/tools.token"; chmod 600 "$K/bed.token" "$K/tools.token"
echo "{\"repo\":65536,\"name\":\"cw/r\",\"issues\":$((ISSUES + 4)),\"agents\":{}}" >"$K/row/seed.json"
curl -s -o /dev/null -w "advertisement %{http_code}\n" -u "x:$(cat "$K/row/m7w.pat")" "$F/cw/r.git/info/refs?service=git-upload-pack"
node "$here/users.mjs" "$F" "$K/bed.token" "$K/row" cw/r "$K/row/m7w.pat" "$USERS" || exit 1
for k in $(seq "$ISSUES"); do
  curl -s -o /dev/null -w "issue %{http_code}\n" -H "authorization: token $(cat "$K/row/m7w.pat")" -H "user-agent: bed" \
    -X POST "$F/api/v3/repos/cw/r/issues" -d "{\"title\":\"bed issue $k\"}"
done | sort | uniq -c
node "$wp4/seedrows.mjs" "$TARGET" >"$B/seedrows.log" 2>&1 || { tail -5 "$B/seedrows.log"; exit 1; }
tail -1 "$B/seedrows.log" | cut -c1-300
# `splitAt` SPLIT_ROOM above the largest member: the load, not a `force`, takes the leader across it.
node --input-type=module -e "
const { voter } = await import('$wp4/lib.mjs');
const sz = await Promise.all([0, 1, 2].map(async (s) => (await voter('repo:65536', s, '/bench_seed', { b030: { size: true } }, 60_000)).v.dbBytes));
const at = Math.max(...sz) + Number(process.env.SPLIT_ROOM ?? 3e6);
for (const s of [0, 1, 2]) console.log('splitAt', s, JSON.stringify((await voter('repo:65536', s, '/bench_seed', { splitAt: at })).v), 'dbBytes', sz[s]);
" || exit 1
fi
# The pre-split feed cursor (`before.json`, as `before` writes it) and its follower.
c=$(curl -s -m 60 -H "authorization: token $(cat "$K/row/m7w.pat")" -H "user-agent: bed" "$F/api/graftyard/v1/repos/cw/r/activity?wait=0" | jq -r .cursor)
[ ${#c} = 23 ] || { echo "no feed cursor: $c"; exit 1; }
echo "{\"cursor\":\"$c\"}" >"$K/row/before.json"; rm -f "$K/row/follow.stop"
FOLLOW_EVERY=${FOLLOW_EVERY:-1} MARKS=$B/marks.log node "$wp4/row.mjs" follow >"$B/follow.log" 2>&1 & fpid=$!
lpid=$(pgrep -f "dev --port $LP" | head -1); [ -n "$lpid" ] && kill -- -"$(ps -o pgid= "$lpid" | tr -d ' ')" 2>/dev/null; rm -f "$K/row/cal.jsonl"
node --input-type=module -e "
import { config } from '$here/plan.mjs';
const c = { ...config({ name: 'bf62full-bed', flags: ['nodejs_compat'] }), main: '$here/cal.mjs', vars: { TOKEN: 'bed-load-token' } };
delete c.workers_dev; delete c.preview_urls;
(await import('node:fs')).writeFileSync('$B/w-load.json', JSON.stringify(c));
"
printf %s bed-load-token >"$K/row/load.token"
(cd "$B" && setsid "$W" dev --port "$LP" -c "$B/w-load.json" --persist-to "$B/load-state" >"$B/load-dev.log" 2>&1 & echo $! >"$B/load.pid")
lpid=$(cat "$B/load.pid")
for _ in $(seq 60); do grep -q "Ready on" "$B/load-dev.log" && break; sleep 1; done
grep -q "Ready on" "$B/load-dev.log" || { tail -20 "$B/load-dev.log"; exit 1; }
P= LOAD=http://127.0.0.1:$LP EDGE=$F REPO=cw/r MAIN=0000000000000000000000000000000000000000 USERS=$K/row/users.json N=$N \
  STEPS=$RATE:${LOAD_S:-5400} ISSUES=$ISSUES FIRST_ISSUE=1 ISSUE_CAP=1 MIX=nogit CHAIN=repo:65536 UNTIL=${UNTIL-dropped} \
  AFTER_MIN=${AFTER_MIN:-1} FLUSH_S=${FLUSH_S:-60} LAG_S=0 node "$here/drive.mjs" run "$K/row" >"$B/load.log" 2>&1
e=$?; grep -E '"(split|untilStop|untilFailed|step|summary)"' "$K/row/cal.jsonl" | cut -c1-600; [ $e = 0 ] || exit $e
# A plain load (UNTIL empty) ends here: there is no split to slim or check.
[ -n "${UNTIL-dropped}" ] || { touch "$K/row/follow.stop"; wait $fpid; exit 0; }
SLIM_EVERY=${SLIM_EVERY:-1} node "$wp4/row.mjs" slim >"$B/slim.log" 2>&1 || { tail -5 "$B/slim.log"; exit 1; }
tail -2 "$K/row/bf62.jsonl" | cut -c1-400
node "$wp4/row.mjs" halfcheck >"$B/halfcheck.log" 2>&1; e=$?
grep -E '"(half|summary)"' "$K/row/bf62.jsonl" | grep -E 'halfcheck' | cut -c1-400
touch "$K/row/follow.stop"; wait $fpid; f=$?
grep '"line":"follow"' "$K/row/bf62.jsonl" | grep -E '"summary"|"page"' | cut -c1-400
grep -q '"follow":{[^}]*"pass":true' "$K/row/bf62.jsonl" || f=1
[ $e = 0 ] && [ $f = 0 ]
