#!/usr/bin/env bash
# $0 drill for f309.sh's window (`tests/m7/results/f309-window-plan.md`, "The $0 drill"): the real `window-pre`,
# `window`, `window-post`, `revert` and `watchdog` steps and the real `graftyard ssh spectrum` against a stub
# Cloudflare API (a local HTTP server holding one Spectrum app and recording every request) and stub clones whose
# answer depends on the app's origin: `keep` clones only through the destination's edge, `late` and a random key
# never (refused by whichever sshd answers); the host key and graft-m3f's anonymous info/refs are stubbed too, and
# PROBE_FAIL=hostkey|http breaks one of them. The production probe is option (3): no member PAT. No Cloudflare call is
# made. Six cases:
#   clean    window-pre, window, window-post: one PUT out, one back, the probe before and after, control refused;
#   kill9    the window's process tree killed with -9 at w1: the watchdog reverts at its deadline;
#   hang     w1's clone hangs past WIN_MAX: the window's cap reverts, and the watchdog finds it reverted;
#   badput   the first six PUTs back answer 500: the CLI's own retries (5 tries, `cli/src/cf.rs`) all fail, so the
#            revert loop tries again, and its second call lands after one more 500;
#   missing  no app at window-pre (refused), then an app recorded and gone before the window (refused, no PUT);
#   probe    the host key changes and then info/refs fails at window-pre: no PUT; and after a clean window, a
#            window-post whose probe keeps failing exits non-zero, with the app reverted.
# Every case must end with the app's origin as recorded (or no app, in `missing`), and no POST or DELETE of an app
# in any case. Prints each case's marks and requests, then PASS or FAIL.
#   bash tests/m7/wp7/f309drill.sh       (G= the graftyard binary; default target/release/graftyard)
set -uo pipefail
src=$(cd "$(dirname "$0")/../../.." && pwd)
G=${G:-$src/target/release/graftyard}; [ -x "$G" ] || { echo "no graftyard binary at $G (cargo build --release -p graftyard)"; exit 1; }
D=$(mktemp -d); R=$D/root
cleanup() { for f in "$D"/*/wd.pid; do [ -f "$f" ] && kill -- -"$(cat "$f")" 2>/dev/null; done; [ -n "${SRV:-}" ] && kill "$SRV" 2>/dev/null; pkill -f "$D/hang" 2>/dev/null; rm -rf "$D"; }
trap cleanup EXIT
mkdir -p "$R/tests/m7/wp7" "$R/tests/fanout" "$D/bin"
cp "$src/tests/m7/wp7/f309.sh" "$src/tests/m7/wp7/m7p.sh" "$src/tests/m7/wp7/m7t.sh" "$R/tests/m7/wp7/"
cp "$src/tests/fanout/prodguard.py" "$R/tests/fanout/"
# f309.sh sources cfclock.sh at its top; only `hold` calls it, and no case here runs `hold`.
cp "$src/tests/m7/wp7/cfclock.sh" "$R/tests/m7/wp7/"
cat >"$R/tests/fanout/acctcost.py" <<'EOF'
import json, os
print(json.dumps({"usd": 0.4, "prefix": os.environ["PREFIX"], "prefix_usd": 0.0 if os.environ["CLOUDFLARE_ACCOUNT_ID"] == "vault" else 0.4}))
EOF
# The stub API. State in $STATE (the app or null, and how many PUTs back to the production tag fail); every request
# appended to $REQS as "METHOD path".
cat >"$D/api.py" <<'EOF'
import json, os, re, sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
TAGS = {"graft-m3f-edge": "tag-prod", "graft-m7f-dst-edge": "tag-dst"}
class H(BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def out(self, code, v):
        b = json.dumps(v).encode(); self.send_response(code); self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(b))); self.end_headers(); self.wfile.write(b)
    def handle_any(self):
        st_path, reqs = os.environ["STATE"], os.environ["REQS"]
        st = json.load(open(st_path))
        n = int(self.headers.get("content-length") or 0); body = json.loads(self.rfile.read(n) or b"null")
        open(reqs, "a").write(f"{self.command} {self.path}\n")
        p = self.path.split("?")[0]
        if re.fullmatch(r"/accounts/[^/]+/workers/scripts", p):
            return self.out(200, {"success": True, "result": [{"id": k, "tag": v} for k, v in TAGS.items()]})
        if re.fullmatch(r"/accounts/[^/]+/tokens", p):
            return self.out(200, {"success": True, "result": []})
        if re.fullmatch(r"/zones/[^/]+/spectrum/apps", p) and self.command == "GET":
            return self.out(200, {"success": True, "result": [st["app"]] if st["app"] else []})
        m = re.fullmatch(r"/zones/[^/]+/spectrum/apps/([^/]+)", p)
        if m and self.command == "PUT" and st["app"] and st["app"]["id"] == m.group(1):
            if body["origin_worker_id"] == "tag-prod" and st.get("fail_back", 0) > 0:
                st["fail_back"] -= 1; json.dump(st, open(st_path, "w"))
                return self.out(500, {"success": False, "errors": [{"code": 10000, "message": "drill: refused"}]})
            a = st["app"]; a.update({k: body[k] for k in ("protocol", "dns", "traffic_type", "origin_worker_id")})
            a["origin_worker_name"] = {v: k for k, v in TAGS.items()}[body["origin_worker_id"]]
            json.dump(st, open(st_path, "w")); return self.out(200, {"success": True, "result": a})
        return self.out(404, {"success": False, "errors": [{"code": 7003, "message": f"drill: no route {self.command} {p}"}]})
    do_GET = do_PUT = do_POST = do_DELETE = handle_any
s = ThreadingHTTPServer(("127.0.0.1", 0), H); print(s.server_address[1], flush=True); s.serve_forever()
EOF
# A stub clone: $1 key, $2 repo, $3 dir. Its answer follows the app's origin at the moment of the clone.
cat >"$D/bin/clone" <<'EOF'
#!/usr/bin/env bash
o=$(curl -s "$GRAFTYARD_CF_API/zones/z/spectrum/apps" | jq -r '.result[0].origin_worker_id // "none"')
case "$(basename "$1")" in
  late.key) [ -f "$L/slow" ] && sleep 30 ;;
  keep.key) [ -f "$L/hang" ] && exec -a "$D/hang" sleep 600
            [ "$o" = tag-dst ] && { mkdir -p "$3"; echo "$HEAD_SHA" >"$3/HEAD"; exit 0; } ;;
esac
echo "git@ssh.graftyard.dev: Permission denied (publickey)."; echo "fatal: Could not read from remote repository."; exit 128
EOF
# A supervised service in the drill: its own session and no fd shared with the window's pipes, as `amp orb service
# start` runs it under systemd.
printf '#!/usr/bin/env bash\n(cd "$ROOT" && exec setsid bash -c "$1") >"$L/watchdog.out" 2>&1 </dev/null & echo $! >"$L/wd.pid"\necho "watchdog started"\n' >"$D/bin/wdstart"
printf '#!/usr/bin/env bash\n[ -f "$L/wd.pid" ] && kill -- -"$(cat "$L/wd.pid")" 2>/dev/null; rm -f "$L/wd.pid"; echo "watchdog stopped"\n' >"$D/bin/wdstop"
printf '#!/usr/bin/env bash\n[ "${PROBE_FAIL:-}" = hostkey ] && echo SHA256:other || echo SHA256:TMEOnXhyIwFeNgR39+c4dKwYPTRbXGjPtP2AM3twOoU\n' >"$D/bin/keyscan"
printf '#!/usr/bin/env bash\n[ "${PROBE_FAIL:-}" = http ] && { printf "503"; exit; }\nprintf "001e# service=git-upload-pack\\n0000014c8b9f9ba3eb2c90a29508f3bc1a00be800fc5e642 HEAD multi_ack thin-pack side-band side-band-64k ofs-delta shallow deepen-since deepen-not deepen-relative no-progress include-tag multi_ack_detailed allow-tip-sha1-in-want allow-reachable-sha1-in-want no-done symref=HEAD:refs/heads/main filter object-format=sha1 agent=git/graftyard\\n003f8b9f9ba3eb2c90a29508f3bc1a00be800fc5e642 refs/heads/main\\n0000\\n200"\n' >"$D/bin/http"
chmod +x "$D/bin/"*
export STATE=$D/state.json REQS=$D/reqs D ROOT=$R
python3 "$D/api.py" >"$D/port" 2>"$D/api.err" & SRV=$!
for _ in $(seq 50); do [ -s "$D/port" ] && break; sleep 0.1; done
export GRAFTYARD_CF_API=http://127.0.0.1:$(cat "$D/port") G CLOUDFLARE_ACCOUNT_ID=acct CLOUDFLARE_API_TOKEN=x \
  CLOUDFLARE_VAULT_ACCOUNT_ID=vault CLOUDFLARE_VAULT_API_TOKEN=x CF_ZONE_ID=z P=graft-m7f GIT_CLONE=$D/bin/clone \
  WATCHDOG_START=$D/bin/wdstart WATCHDOG_STOP=$D/bin/wdstop REVERT_SLEEP=2 PROBE_KEYSCAN=$D/bin/keyscan PROBE_HTTP=$D/bin/http HEAD_SHA=f32a5329a580b45f652cba58ac1ebe6a442b11cd
APP='{"id":"app1","protocol":"tcp/22","dns":{"type":"CNAME","name":"ssh.graftyard.dev"},"traffic_type":"worker","origin_worker_id":"tag-prod","origin_worker_name":"graft-m3f-edge","origin_worker_status":"available"}'
fail=0
setup() { # $1 case: fresh state dirs, the app on graft-m3f's edge, the seed's keys and heads
  export L=$D/$1 K=$D/k-$1 CANARY_DIR=$D/c-$1; mkdir -p "$L" "$K/src/seed" "$CANARY_DIR"
  date -u +%FT%TZ >"$L/start.iso"; : >"$REQS"
  echo "{\"app\": $APP, \"fail_back\": ${2:-0}}" >"$STATE"
  touch "$K/src/seed/keep.key" "$K/src/seed/late.key"
  echo "{\"repos\":{\"own\":{\"full\":\"m7ra/own\",\"heads\":[\"fec436f8\",\"$HEAD_SHA\",\"91819d0e\"]}}}" >"$K/src/seed/seed.json"
  echo "PASS m7ra/own takes a push after the restore: main $HEAD_SHA (pushed $HEAD_SHA)" >"$L/check.log"
}
f() { (cd "$R" && bash tests/m7/wp7/f309.sh "$@"); }
origin() { curl -s "$GRAFTYARD_CF_API/zones/z/spectrum/apps" | jq -r '.result[0].origin_worker_id // "none"'; }
check() { # $1 case, $2 want origin, $3 marks that must appear (|-separated)
  local o; o=$(origin); local ok=1
  [ "$o" = "$2" ] || ok=0
  grep -qE '^(POST|DELETE) /zones/' "$REQS" && ok=0
  IFS='|' read -ra need <<<"$3"; for n in "${need[@]}"; do grep -qF -- "$n" "$L/marks.log" 2>/dev/null || { echo "  missing mark: $n"; ok=0; }; done
  echo "== $1: origin $o (want $2); requests to the app: $(grep -cE '^PUT /zones/' "$REQS") PUT, $(grep -cE '^(POST|DELETE) /zones/' "$REQS") POST/DELETE -> $([ $ok = 1 ] && echo ok || echo FAIL)"
  sed 's/^[^ ]* MARK /  /' "$L/marks.log" 2>/dev/null
  [ $ok = 1 ] || fail=1
}
killtree() { local c; for c in $(pgrep -P "$1"); do killtree "$c"; done; kill -KILL "$1" 2>/dev/null; }

# 1. clean
setup clean
f window-pre && f window && f window-post
check clean tag-prod "window-pre: ssh.graftyard.dev on graft-m3f-edge recorded, probe passed (4 checks)|w0: PUT|w1: keep clone ok|w2: late key refused twice|w3: keep clone ok|reverted: ssh.graftyard.dev origin is graft-m3f-edge again|w4: window closed|window-post: probe ok|window-post: control refused"
grep -c "^probe \(before\|after\): \(host key SHA256:TMEO.*(pinned)\|random key refused by sshd\|spectrum app as recorded\|anonymous info/refs 200\)" "$L/window.log" | grep -qx 8 \
  || { echo "  clean: want the 4 probe checks before and after"; fail=1; }
grep "^probe" "$L/window.log" | sed 's/^/  /'
[ "$(grep -c '^PUT /zones/' "$REQS")" = 2 ] || { echo "  clean: want exactly 2 PUTs"; fail=1; }

# 2. kill9: the whole window tree killed at w1; only the watchdog service is left
setup kill9; touch "$L/slow"   # w2's clones take 30 s, so the kill lands inside the window
f window-pre
(cd "$R" && WATCH_MAX=20 exec bash tests/m7/wp7/f309.sh window) & w=$!
for _ in $(seq 100); do grep -q "w1: keep clone ok" "$L/marks.log" 2>/dev/null && break; sleep 0.2; done
killtree $w; wait $w 2>/dev/null; echo "  killed the window at w1 (origin $(origin))"
for _ in $(seq 60); do [ "$(origin)" = tag-prod ] && [ -f "$L/reverted" ] && break; sleep 1; done
check kill9 tag-prod "w1: keep clone ok|watchdog: armed|watchdog: deadline passed, reverting|reverted: ssh.graftyard.dev origin is graft-m3f-edge again"
grep -q "w2:" "$L/marks.log" && { echo "  kill9: the window ran past w1"; fail=1; }
L=$L bash "$D/bin/wdstop" >/dev/null

# 3. hang: w1's clone never returns; the window's cap reverts at WIN_MAX
setup hang; touch "$L/hang"
f window-pre
t0=$(date +%s); (cd "$R" && WIN_MAX=12 WATCH_MAX=40 W1_MAX=300 bash tests/m7/wp7/f309.sh window); rc=$?
echo "  window exit $rc after $(( $(date +%s) - t0 )) s"
check hang tag-prod "w0: PUT|window: WIN_MAX 12 s, reverting|reverted: ssh.graftyard.dev origin is graft-m3f-edge again"
[ $rc != 0 ] || { echo "  hang: the window exited 0"; fail=1; }
for _ in $(seq 20); do grep -q "watchdog: window reverted, disarmed" "$L/marks.log" && break; sleep 1; done
grep -q "watchdog: window reverted, disarmed" "$L/marks.log" || { echo "  hang: the watchdog did not disarm"; fail=1; }
L=$L bash "$D/bin/wdstop" >/dev/null; pkill -f "$D/hang" 2>/dev/null

# 4. badput: the first six PUTs back are refused. Since the CLI retries a PUT 5 times itself (06fff46e), two refusals
# never reached the revert loop; six exhaust one CLI call, so the loop's own retry is what lands the revert.
setup badput 6
f window-pre && f window; rc=$?
check badput tag-prod "w3: keep clone ok|reverted: ssh.graftyard.dev origin is graft-m3f-edge again|w4: window closed"
n=$(grep -c "revert try" "$L/window.log"); echo "  revert tries: $n; $(grep 'revert try' "$L/window.log" | head -2 | cut -c1-120 | tr '\n' ' ')"
# Try 1 is one CLI call whose 5 PUTs all answer 500; try 2 lands after one more. A loop that stops after its first
# failed call, or a revert that never retries, leaves the app on the destination and fails the origin check too.
grep -q "revert try 1: .*HTTP 500" "$L/window.log" && [ "$n" -ge 2 ] && [ $rc = 0 ] ||
  { echo "  badput: want revert try 1 to fail on 500, 2 or more tries, and exit 0"; fail=1; }
L=$L bash "$D/bin/wdstop" >/dev/null

# 5. missing: no app at window-pre; then an app recorded and gone before the window
setup missing; echo '{"app": null}' >"$STATE"
f window-pre; rc1=$?
echo "{\"app\": $APP}" >"$STATE"; f window-pre; echo '{"app": null}' >"$STATE"
f window; rc2=$?
check missing none "window-pre: ssh.graftyard.dev is not one tcp/22 app on graft-m3f-edge|window: no recorded app ssh.graftyard.dev; no PUT"
echo "  window-pre exit $rc1, window exit $rc2"
[ $rc1 != 0 ] && [ $rc2 != 0 ] && ! grep -q '^PUT /zones/' "$REQS" || { echo "  missing: want both refused and no PUT"; fail=1; }

# 6. probe: production checks that fail hold the window shut, or fail window-post after the revert
setup probe
PROBE_FAIL=hostkey f window-pre; rc1=$?
PROBE_FAIL=http f window-pre; rc2=$?
n0=$(grep -c '^PUT /zones/' "$REQS")
f window-pre && f window; (PROBE_FAIL=http POST_MAX=3 f window-post); rc3=$?
check probe tag-prod "window-pre: the graft-m3f probe failed; no window|reverted: ssh.graftyard.dev origin is graft-m3f-edge again|window-post: PROBE FAILED for 3 s after the revert"
grep "^probe" "$L/window.log" | grep -v "(pinned)\|refused by sshd\|as recorded\|200, HEAD" | sort -u | sed 's/^/  /'
echo "  window-pre exits $rc1 (host key) and $rc2 (info/refs), PUTs before the good window-pre $n0, window-post exit $rc3"
[ $rc1 != 0 ] && [ $rc2 != 0 ] && [ "$n0" = 0 ] && [ $rc3 != 0 ] || { echo "  probe: want both window-pres refused with no PUT, and window-post failed"; fail=1; }
L=$L bash "$D/bin/wdstop" >/dev/null

[ $fail = 0 ] && echo PASS || echo FAIL
exit $fail
