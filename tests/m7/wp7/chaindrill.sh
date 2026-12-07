#!/usr/bin/env bash
# $0 drill of f309.sh's whole chain from a clean state dir (`tests/m7/results/f309-window-plan.md`): every step from
# push to down runs as the row runs it (m7p.sh's chain over f309.sh, m7p.sh and m7t.sh), against a stub graftyard CLI
# (only `ssh spectrum` is the real binary), a stub Cloudflare API and edge, and shims for node, npx, sudo and curl
# (curl's api.cloudflare.com and *.workers.dev URLs go to the stub). No Cloudflare call is made. It covers the fresh
# prefix's path that graft-m7f's two 2026-12-07 starts missed:
#   clean   the vault answers "no state/vault" twice before its first pull, then the plan reads: the chain runs to
#           `chain: done`, src-down's vault check passes, the window opens and reverts, and the edge's FORMATS_ENABLED
#           is the committed list (the stub's seed-a refuses a repository create without 32.13, as the edge does);
#   empty   the plan reads but the vault holds no `feed/` object: src-down refuses, the chain tears down, the source
#           is still torn down (by `down`), and no Spectrum request is sent;
#   nopull  the vault never pulls: plan-wait fails at PLAN_WAIT_MAX (25 s here), the chain tears down, no Spectrum
#           request;
#   late    WINDOW_AT 150 s after the chain starts, with hold's configured limit 5 s (STEP_LIMITS): the chain must
#           size hold's limit from WINDOW_AT and open the window no earlier than WINDOW_AT, as graft-m7f's fifth
#           start's 3600 s limit would have killed a hold for a window 88 minutes away; its check.log has no push
#           line, so w1 and w3 expect the destination's main read over HTTPS before the PUT;
#   w2fail  the destination accepts the removed key: w2 fails after w0's PUT, the window reverts, and `down` runs
#           window-post's probes and control before the teardown;
#   skew    this orb's clock 65 s ahead of Cloudflare's (the stub's Date header, SKEW=65), as graft-m7f's on
#           2026-12-07: the cutoff must be taken and waited for on Cloudflare's clock, or set B lands before the
#           cutoff by Cloudflare's time and the stub's check.mjs fails as the real one did (3 of 14).
# The stub check.mjs pushes to m7ra/own after the restore, as the real one does, so w1 and w3 must expect the
# destination's main after that push, not set A's (graft-m7f's sixth start stopped at w1 on set A's head).
# Each case must end with the app's origin as recorded and no POST or DELETE of an app. Prints each case's marks,
# then PASS or FAIL. About 4 minutes (each `cutoff` waits for the next whole minute).
#   bash tests/m7/wp7/chaindrill.sh       (G= the graftyard binary; default target/release/graftyard)
set -uo pipefail
src=$(cd "$(dirname "$0")/../../.." && pwd)
REAL_G=${G:-$src/target/release/graftyard}; [ -x "$REAL_G" ] || { echo "no graftyard binary at $REAL_G (cargo build --release -p graftyard)"; exit 1; }
REAL_CURL=$(command -v curl)
D=$(mktemp -d); R=$D/root
cleanup() { for f in "$D"/*/wd.pid; do [ -f "$f" ] && kill -- -"$(cat "$f")" 2>/dev/null; done; [ -n "${SRV:-}" ] && kill "$SRV" 2>/dev/null; rm -rf "$D"; }
trap cleanup EXIT
mkdir -p "$R/tests/m7/wp7" "$R/tests/fanout" "$R/tests/m5/vaulthosted" "$R/tests/m0" "$D/bin"
cp "$src"/tests/m7/wp7/{f309,m7p,m7t}.sh "$src/tests/m7/wp7/formats.txt" "$R/tests/m7/wp7/"
[ -f "$src/tests/m7/wp7/cfclock.sh" ] && cp "$src/tests/m7/wp7/cfclock.sh" "$R/tests/m7/wp7/"
[ -f "$src/tests/m7/wp7/feeddiag.py" ] && cp "$src/tests/m7/wp7/feeddiag.py" "$R/tests/m7/wp7/"
cat >"$R/tests/fanout/acctcost.py" <<'EOF'
import json, os
v = 0.0 if os.environ["CLOUDFLARE_ACCOUNT_ID"] == "vault" else 0.3
print(json.dumps({"usd": v, "prefix": os.environ["PREFIX"], "prefix_usd": v}))
EOF
# The vault bucket: `feed/` objects once the vault has pulled ($S/pulled), none when VAULT_FEED=0.
cat >"$R/tests/m5/vaulthosted/r2.py" <<'EOF'
import json, os, sys
op, rest = sys.argv[2], sys.argv[3:]
pulled = os.path.exists(os.environ["S"] + "/pulled") and os.environ.get("VAULT_FEED") != "0"
keys = {"state/vault": {"size": 10}, "feed/000000000001/0000000000": {"size": 900}} if pulled else {}
if op == "snap": json.dump(keys, open(rest[0], "w"))
elif op == "get": open(rest[1], "w").write('{"at": 0, "lag_ms": null, "drill": true}' if sys.argv[1].endswith("-vault") else "")
EOF
printf 'print("compare: ok (drill)")\n' >"$R/tests/m7/wp7/compare.py"
printf '#!/usr/bin/env bash\necho "teardown $*" >>"$S/teardown.calls"; echo "{\\"teardown\\": \\"$1\\"}"\n' >"$R/tests/m7/wp7/teardown.sh"
# The stub CLI. `restore plan` follows the case: PLAN=clean answers "no state/vault" for the first two reads (the
# vault's first pull not yet done), then reads; PLAN=empty reads with no chains; PLAN=nopull never reads.
cat >"$D/bin/graftyard" <<'EOF'
#!/usr/bin/env bash
[ "${1:-}" = --config ] && shift 2
case "$1 ${2:-}" in
  "ssh spectrum") exec "$REAL_G" "$@" ;;
  "restore plan")
    out=$(echo "$@" | grep -o -- '--out [^ ]*' | cut -d' ' -f2)
    n=$(cat "$S/plan.n" 2>/dev/null || echo 0); echo $((n + 1)) >"$S/plan.n"
    case $PLAN in
      nopull) echo "graftyard: the bucket has no state/vault: is it a vault bucket?"; exit 1 ;;
      empty) touch "$S/pulled"; echo '{"chains": {}}' >"$out"; echo "read 1 objects; 0 chains to cutoff: 0 rows, 0 packs"; exit 0 ;;
    esac
    [ "$n" -lt 2 ] && { echo "graftyard: the bucket has no state/vault: is it a vault bucket?"; exit 1; }
    touch "$S/pulled"; echo '{"chains": {"tokens:1": {"index": 4}, "repo:65536": {"index": 7}}}' >"$out"
    echo "read 3 objects; 2 chains to cutoff: 11 rows, 1 packs; wrote $out" ;;
  "release post") echo '{"digest":"d","index":3,"status":201}' ;;
  "genesis "*|"sign "*) out=$(echo "$@" | grep -o -- '--out [^ ]*' | cut -d' ' -f2); echo drill >"$out"; echo "wrote $out" ;;
  *) echo "graftyard (drill): $*" ;;
esac
EOF
# node: seed.mjs writes the seed's keys and heads (set A refuses a repository create, as the edge does, unless the
# edge was deployed with 32.13); deploy-edge.mjs records FORMATS_ENABLED; the rest succeed.
cat >"$D/bin/node" <<'EOF'
#!/usr/bin/env bash
case "$1" in
  *deploy-edge.mjs) a=$(printf '%s\n' "$@" | grep '^FORMATS_ENABLED=' | head -1); echo "${a#FORMATS_ENABLED=}" >"$S/formats.seen"; echo "deployed $3" ;;
  *seed.mjs)
    dir=$5; mkdir -p "$dir"
    if [ "$2" = a ]; then
      tr ',' '\n' <"$S/formats.seen" | grep -qx 32.13 || { echo "Error: create own: 503 record format 32.13, which FormatsEnable has not enabled"; exit 1; }
      for k in keep late; do ssh-keygen -q -t ed25519 -N "" -C "drill-$k" -f "$dir/$k.key"; done
      python3 - "$dir" "$S/fps.json" <<'PY'
import base64, hashlib, json, sys
d, out = sys.argv[1], sys.argv[2]
fp = lambda k: hashlib.sha256(base64.b64decode(open(f"{d}/{k}.key.pub").read().split()[1])).hexdigest()
json.dump({fp("keep"): "keep", fp("late"): "late"}, open(out, "w"))
PY
      echo "{\"repos\":{\"own\":{\"full\":\"m7ra/own\",\"heads\":[\"fec436f8\",\"$HEAD_SHA\"]}}}" >"$dir/seed.json"
      echo "repository m7ra/own = repo:65536 (201)"
    else
      # Set B's writes carry Cloudflare's time, as committed rows do: the stub's Date header.
      d=$(curl -s -o /dev/null -D - "$GRAFTYARD_CF_API/" | tr -d '\r' | sed -n 's/^[Dd]ate: //p'); date -u -d "$d" +%s >"$S/setb.cf"
      echo "set B at Cloudflare $(date -u -d "$d" +%T)"
    fi ;;
  *check.mjs)
    c=$(date -u -d "$(cat "$L/cutoff")" +%s); b=$(cat "$S/setb.cf")
    # The real check.mjs pushes to m7ra/own after the restore, so the destination's main moves past set A's.
    if [ "$b" -ge "$c" ]; then
      h=$(date +%s%N | sha1sum | cut -c1-40); echo "$h" >"$S/dst.head"
      [ -n "${NO_PUSH_LINE:-}" ] || echo "$(date -u +%FT%T.000Z) PASS m7ra/own takes a push after the restore: main $h (pushed $h)"
      echo "every check passed (set B at Cloudflare $(date -u -d "@$b" +%T), cutoff $(cat "$L/cutoff"))"; exit 0
    fi
    echo "FAIL m7ra/own main is set B's: set B at Cloudflare $(date -u -d "@$b" +%T), before the cutoff $(cat "$L/cutoff")"; echo "3 checks failed"; exit 1 ;;
  *) echo "node (drill): $*" ;;
esac
EOF
cat >"$D/bin/npx" <<'EOF'
#!/usr/bin/env bash
case "$*" in
  "wrangler containers push "*) n=${4%%:*}; echo "The push refers to repository [registry.example/acct/$n]"; echo "${4#*:}: digest: sha256:$(printf %064d 7) size: 536" ;;
  *) cat >/dev/null; echo "npx (drill): $*" ;;
esac
EOF
printf '#!/usr/bin/env bash\nwhile [ "${1:-}" = -n ] || [ "${1:-}" = -E ]; do shift; done\nexec "$@"\n' >"$D/bin/sudo"
cat >"$D/bin/curl" <<EOF
#!/usr/bin/env bash
a=(); for x in "\$@"; do
  x=\${x//https:\/\/api.cloudflare.com\/client\/v4/\$GRAFTYARD_CF_API}
  [[ \$x =~ ^https://[^/]+\.workers\.dev(.*)$ ]] && x=\$GRAFTYARD_CF_API/edge\${BASH_REMATCH[1]}
  a+=("\$x"); done
exec $REAL_CURL "\${a[@]}"
EOF
# The stub API and edge: the Spectrum app and its PUTs (recorded in $REQS), the account reads the steps make, and the
# destination's /_bed/identity and meta/ssh.
cat >"$D/api.py" <<'EOF'
import json, os, re
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
TAGS = {"graft-m3f-edge": "tag-prod", "graft-m7f-dst-edge": "tag-dst"}
import time
from email.utils import formatdate
class H(BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def date_time_string(self, timestamp=None):
        return formatdate(time.time() - int(os.environ.get("SKEW", "0")), usegmt=True)
    def out(self, code, v):
        b = json.dumps(v).encode(); self.send_response(code); self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(b))); self.end_headers(); self.wfile.write(b)
    def handle_any(self):
        S = os.environ["S"]; st = json.load(open(S + "/state.json"))
        n = int(self.headers.get("content-length") or 0); raw = self.rfile.read(n)
        p = self.path.split("?")[0]
        if "/spectrum/" in p: open(S + "/reqs", "a").write(f"{self.command} {p}\n")
        ok = lambda r: self.out(200, {"success": True, "result": r})
        if p == "/edge/_bed/identity":
            fp = json.loads(raw)["read"]["sshKey"]; who = json.load(open(S + "/fps.json")).get(fp)
            v = {"sshKey": {"account": 7310001}} if who == "keep" else {"sshKey": None, "sshRemoved": True} if who == "late" else None
            return self.out(200, {"value": v})
        if p == "/edge/m7ra/own.git/info/refs":
            h = open(S + "/dst.head").read().strip()
            b = f"001e# service=git-upload-pack\n0000{h} HEAD\0side-band-64k\n{h} refs/heads/main\n0000".encode()
            self.send_response(200); self.send_header("content-length", str(len(b))); self.end_headers(); return self.wfile.write(b)
        if p == "/edge/api/graftyard/v1/meta/ssh":
            return self.out(200, {"slots": {"a": [{"fingerprint": "SHA256:TMEOnXhyIwFeNgR39+c4dKwYPTRbXGjPtP2AM3twOoU"}]}})
        if re.fullmatch(r"/accounts/[^/]+/workers/subdomain", p): return ok({"subdomain": "drill"})
        m = re.fullmatch(r"/accounts/[^/]+/workers/scripts/([^/]+)/settings", p)
        if m:
            if m.group(1) == "graft-m3f-edge": return ok({"bindings": [{"name": "SSH_HOST_KEYS", "text": "[{\"slot\": \"A\"}]"}]})
            return ok({"bindings": [{"name": "GRAFTYARD_SITES", "text": "{\"sites\": []}"}]})
        if re.fullmatch(r"/accounts/[^/]+/workers/scripts", p): return ok([{"id": k, "tag": v} for k, v in TAGS.items()])
        if re.fullmatch(r"/accounts/[^/]+/secrets_store/stores", p): return ok([{"id": "store1"}])
        if re.fullmatch(r"/accounts/[^/]+/tokens(/[^/]+)?", p):
            return ok({"id": "tok1", "value": "v"} if self.command == "POST" else [] if self.command == "GET" else None)
        if re.fullmatch(r"/accounts/[^/]+/r2/buckets", p): return ok({"buckets": []})
        if re.fullmatch(r"/accounts/[^/]+/(containers/applications|queues)", p): return ok([])
        if re.fullmatch(r"/zones/[^/]+/spectrum/apps", p) and self.command == "GET": return ok([st["app"]] if st["app"] else [])
        m = re.fullmatch(r"/zones/[^/]+/spectrum/apps/([^/]+)", p)
        if m and self.command == "PUT" and st["app"] and st["app"]["id"] == m.group(1):
            body = json.loads(raw); a = st["app"]; a.update({k: body[k] for k in ("protocol", "dns", "traffic_type", "origin_worker_id")})
            a["origin_worker_name"] = {v: k for k, v in TAGS.items()}[body["origin_worker_id"]]
            json.dump(st, open(S + "/state.json", "w")); return ok(a)
        return self.out(404, {"success": False, "errors": [{"code": 7003, "message": f"drill: no route {self.command} {p}"}]})
    do_GET = do_PUT = do_POST = do_DELETE = handle_any
s = ThreadingHTTPServer(("127.0.0.1", 0), H); print(s.server_address[1], flush=True); s.serve_forever()
EOF
cat >"$D/bin/clone" <<'EOF'
#!/usr/bin/env bash
o=$(curl -s "$GRAFTYARD_CF_API/zones/z/spectrum/apps" | jq -r '.result[0].origin_worker_id // "none"')
[ "$o" = tag-dst ] && { [ "$(basename "$1")" = keep.key ] || [ -n "${LATE_OK:-}" ]; } && { mkdir -p "$3"; cat "$S/dst.head" >"$3/HEAD"; exit 0; }
echo "git@ssh.graftyard.dev: Permission denied (publickey)."; exit 128
EOF
printf '#!/usr/bin/env bash\n(cd "$ROOT" && exec setsid bash -c "$1") >"$L/watchdog.out" 2>&1 </dev/null & echo $! >"$L/wd.pid"\necho "watchdog started"\n' >"$D/bin/wdstart"
printf '#!/usr/bin/env bash\n[ -f "$L/wd.pid" ] && kill -- -"$(cat "$L/wd.pid")" 2>/dev/null; rm -f "$L/wd.pid"; echo "watchdog stopped"\n' >"$D/bin/wdstop"
printf '#!/usr/bin/env bash\necho SHA256:TMEOnXhyIwFeNgR39+c4dKwYPTRbXGjPtP2AM3twOoU\n' >"$D/bin/keyscan"
printf '#!/usr/bin/env bash\nprintf "0000014c8b9f9ba3eb2c90a29508f3bc1a00be800fc5e642 HEAD multi_ack\\n0000\\n200"\n' >"$D/bin/http"
chmod +x "$D/bin/"* "$R/tests/m7/wp7/teardown.sh"
mkdir -p "$D/srv"; export S=$D/srv
echo '{"app": null}' >"$S/state.json"
python3 "$D/api.py" >"$D/port" 2>"$D/api.err" & SRV=$!
for _ in $(seq 50); do [ -s "$D/port" ] && break; sleep 0.1; done
API=http://127.0.0.1:$(cat "$D/port")
export PATH=$D/bin:$PATH REAL_G GRAFTYARD_CF_API=$API G=$D/bin/graftyard EDGE_URL_BASE=$API/edge ROOT=$R \
  CLOUDFLARE_ACCOUNT_ID=acct CLOUDFLARE_API_TOKEN=x CLOUDFLARE_VAULT_ACCOUNT_ID=vault CLOUDFLARE_VAULT_API_TOKEN=x \
  CF_ZONE_ID=z CF_WORKERS_SUBDOMAIN=drill P=graft-m7f GIT_CLONE=$D/bin/clone WATCHDOG_START=$D/bin/wdstart \
  WATCHDOG_STOP=$D/bin/wdstop PROBE_KEYSCAN=$D/bin/keyscan PROBE_HTTP=$D/bin/http REVERT_SLEEP=1 POST_MAX=20 \
  CHAIN_POLL=1 CHECK_EVERY=5 PLAN_SLEEP=1 PLAN_WAIT_MAX=25 HEAD_SHA=f32a5329a580b45f652cba58ac1ebe6a442b11cd
APP='{"id":"app1","protocol":"tcp/22","dns":{"type":"CNAME","name":"ssh.graftyard.dev"},"traffic_type":"worker","origin_worker_id":"tag-prod","origin_worker_name":"graft-m3f-edge"}'
STEPS="push ssh-prep src src-genesis vault seed-a cutoff seed-b s3 plan-wait src-down dst apply check ready hold window-pre window window-post spend down"
fail=0
run() { # $1 case, $2 PLAN, $3 VAULT_FEED; a clean state dir (set by `fresh`) and a fresh stub
  mkdir -p "$L"; echo drilltag >"$L/image.tag"
  rm -f "$S"/{plan.n,pulled,reqs,teardown.calls,formats.seen,fps.json,dst.head}; echo "{\"app\": $APP}" >"$S/state.json"
  (cd "$R" && PLAN=$2 VAULT_FEED=$3 timeout 900 bash tests/m7/wp7/f309.sh chain $STEPS >"$D/$1.chain.out" 2>&1); echo $?
}
fresh() { export L=$D/$1 K=$D/k-$1 CANARY_DIR=$D/c-$1; }
origin() { curl -s "$API/zones/z/spectrum/apps" | jq -r '.result[0].origin_worker_id // "none"'; }
check() { # $1 case, $2 chain exit wanted (0 or nonzero), $3 marks that must appear (|-separated), $4 marks that must not
  local rc=$5 ok=1
  [ "$(origin)" = tag-prod ] || ok=0
  grep -qE '^(POST|DELETE) ' "$S/reqs" 2>/dev/null && ok=0
  if [ "$2" = 0 ]; then [ "$rc" = 0 ] || ok=0; else [ "$rc" != 0 ] || ok=0; fi
  IFS='|' read -ra need <<<"$3"; for n in "${need[@]}"; do grep -qF -- "$n" "$L/marks.log" || { echo "  missing mark: $n"; ok=0; }; done
  IFS='|' read -ra not <<<"${4:-}"; for n in "${not[@]}"; do [ -n "$n" ] && grep -qF -- "$n" "$L/marks.log" && { echo "  unexpected mark: $n"; ok=0; }; done
  grep -q "teardown graft-m7f-src " "$S/teardown.calls" 2>/dev/null || { echo "  the source was not torn down"; ok=0; }
  echo "== $1: chain exit $rc, origin $(origin), Spectrum PUTs $(cat "$S/reqs" 2>/dev/null | grep -c '^PUT'), POST/DELETE $(cat "$S/reqs" 2>/dev/null | grep -cE '^(POST|DELETE)'), plan reads $(cat "$S/plan.n" 2>/dev/null || echo 0) -> $([ $ok = 1 ] && echo ok || echo FAIL)"
  sed 's/^[^ ]* MARK /  /' "$L/marks.log" | grep -v "^  chain: [a-z0-9-]*$"
  [ $ok = 1 ] || fail=1
}

fresh clean; rc=$(run clean clean 1)
[ "$(grep -c '"vault"' "$L/feeddiag.jsonl" 2>/dev/null)" -ge 3 ] && echo "  feeddiag: $(wc -l <"$L/feeddiag.jsonl") lines, last $(tail -1 "$L/feeddiag.jsonl" | cut -c1-160)" \
  || { echo "  clean: plan-wait wrote no feeddiag line per read"; fail=1; }
check clean 0 "src-down: the vault holds 1 feed/ objects, the plan reaches index 7|w0: PUT|w1: keep clone ok|from check.log|w2: late key refused twice|w3: keep clone ok, head|reverted: ssh.graftyard.dev origin is graft-m3f-edge again|window-post: probe ok|chain: done" "" "$rc"
cmp -s <(tr -d '\n' <"$S/formats.seen") <(tr -d '\n' <"$src/tests/m7/wp7/formats.txt") \
  && echo "  edge FORMATS_ENABLED: the committed list ($(tr ',' '\n' <"$S/formats.seen" | grep -c .) formats)" || { echo "  edge FORMATS_ENABLED is not the committed list"; fail=1; }
[ "$(grep -c '^PUT' "$S/reqs")" = 2 ] || { echo "  clean: want exactly 2 PUTs"; fail=1; }

fresh empty; rc=$(run empty empty 0)
check empty 1 "src-down: refused, the vault holds 0 feed/ objects|chain: exit 1, tearing down" "w0: PUT|chain: dst" "$rc"
[ -s "$S/reqs" ] && grep -q '^PUT' "$S/reqs" && { echo "  empty: a PUT was sent"; fail=1; }

fresh nopull; rc=$(run nopull nopull 1)
check nopull 1 "plan-wait: no stable plan in 25 s|chain: exit 1, tearing down" "chain: src-down|w0: PUT" "$rc"
[ -s "$S/reqs" ] && grep -q '^PUT' "$S/reqs" && { echo "  nopull: a PUT was sent"; fail=1; }

fresh late; at=$(date -u -d "@$(( $(date +%s) + 150 ))" +%FT%TZ)
rc=$(WINDOW_AT=$at STEP_LIMITS="hold=5" NO_PUSH_LINE=1 run late clean 1)
check late 0 "hold: until $at|hold: released|w0: PUT|from HTTPS|w3: keep clone ok, head|reverted: ssh.graftyard.dev origin is graft-m3f-edge again|chain: done" "ran past" "$rc"
w0=$(grep -m1 'MARK w0: PUT' "$L/marks.log" | cut -c1-20)
if [ -z "$w0" ]; then echo "  late: no window"; fail=1
elif [ "$(date -u -d "$w0" +%s)" -ge "$(date -u -d "$at" +%s)" ]; then echo "  late: w0 at $w0, WINDOW_AT $at"
else echo "  late: the window opened at $w0, before WINDOW_AT $at"; fail=1; fi

# The destination accepts the removed key: w2 fails after w0, the chain ends, and `down` runs window-post's probes
# before the teardown, as graft-m7f's sixth start had to by hand.
fresh w2fail; rc=$(LATE_OK=1 run w2fail clean 1)
check w2fail 1 "w1: keep clone ok|w2: late key not refused|reverted: ssh.graftyard.dev origin is graft-m3f-edge again|chain: exit 5, tearing down|down: the window failed after w0; window-post first|window-post: probe ok|window-post: control refused" "w3: keep clone ok" "$rc"

# The stub's API restarts with its Date header 65 s behind this orb's clock.
kill "$SRV"; wait "$SRV" 2>/dev/null; SKEW=65 python3 "$D/api.py" >"$D/port" 2>"$D/api.err" & SRV=$!
for _ in $(seq 50); do [ -s "$D/port" ] && [ "$(cat "$D/port")" != "${API##*:}" ] && break; sleep 0.1; done
API=http://127.0.0.1:$(cat "$D/port"); export GRAFTYARD_CF_API=$API EDGE_URL_BASE=$API/edge
fresh skew; rc=$(run skew clean 1)
check skew 0 "cutoff passed: Cloudflare|w0: PUT|reverted: ssh.graftyard.dev origin is graft-m3f-edge again|chain: done" "" "$rc"
grep -h "set B at\|checks\? \(passed\|failed\)\|FAIL m7ra" "$L"/seed.log "$L"/check.log 2>/dev/null | sed 's/^/  /'
grep -q "every check passed" "$L/check.log" || { echo "  skew: check.mjs failed (set B before the cutoff by Cloudflare's clock)"; fail=1; }
grep -q "every check passed" "$L/check.log" || ! grep -q "w0: PUT" "$L/marks.log" || { echo "  skew: the window opened after a failed check"; fail=1; }
grep -o "orb ahead by [0-9-]* s" "$L/marks.log" | grep -qE "by 6[4-6] s" && echo "  $(grep -o 'MARK cutoff .*' "$L/marks.log" | head -1 | cut -c6-)" \
  || { echo "  skew: the cutoff mark does not show the 65 s skew"; fail=1; }

[ $fail = 0 ] && echo PASS || echo FAIL
exit $fail
