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
#           cutoff by Cloudflare's time and the stub's check.mjs fails as the real one did (3 of 14);
#   holdfor no WINDOW_AT: the window opens HOLD_FOR after the pair reaches hold, and only once HOLD_GO's file exists;
#   slowread, unreadable, slowrevert   Spectrum reads that time out: at window-pre twice (the window still opens), three
#           times (exit 9, no PUT), and in the revert (it still confirms);
#   joinfail, rttmiss, rttnever   the destination's bring-up through m7t.sh, as DRIVER=f309b's cases of those names
#           run it through m7b.sh (below): graft-m7f's seventh start (2026-12-08) reached genesis after a join's 500.
# The stub check.mjs pushes to m7ra/own after the restore, as the real one does, so w1 and w3 must expect the
# destination's main after that push, not set A's (graft-m7f's sixth start stopped at w1 on set A's head).
# Each case must end with the app's origin as recorded and no POST or DELETE of an app. Prints each case's marks,
# then PASS or FAIL. About 4 minutes (each `cutoff` waits for the next whole minute).
# DRIVER=f309b runs f309b.sh's chain instead (BM-7 clause 4's lifeboat SSH pair, graft-m7l): m7b.sh's lifeboat steps
# against a stub lifeboat admin (/status, /pass) and the stub edge's export endpoint, then the same window. Cases:
#   clean     the chain runs to `chain: done`: the lifeboat catches up, holds set B, the source is lost and torn
#             down, the export restores, the window opens and reverts;
#   wait      WINDOW_AT 200 s after the start: hold waits and the window opens no earlier than WINDOW_AT;
#   toolate   WINDOW_AT 2 s after the start and WINDOW_GRACE 1 s, so the pair reaches `hold` past it: no window, and
#             the chain tears down;
#   w2fail    the destination accepts the removed key: as above, `down` runs window-post first;
#   notcaught the lifeboat never catches up: `caught` stops the row, and `down` still tears the source down;
#   noseb     set B's chains never reach the lifeboat: `caught-b` stops the row before the loss;
#   endby     END_BY 1000 s away and WINDOW_AT 600 s away: refused before any step;
#   joinfail  the destination's site c add fails every time (a join's 500): dst stops after 3 tries, no genesis;
#   rttmiss   the first latency check leaves a pair unmeasured: one more `sites add` measures it, the row runs on;
#   rttnever  the pair is never measured: dst stops after 2 more checks, no genesis;
#   afterhold WINDOW_AFTER_HOLD 20 s and a zone clearance file written 5 s into hold's wait: the window opens after
#             both, and reverts;
#   nozone    no clearance (a stale one removed at the start): no window, no PUT, teardown;
#   nobuild   a new state dir without the release key pair `build` writes: preflight refuses before any step;
#   siteday   the source's site day fails once on 10013 after uploading: deployed once more, the row runs on;
#   siteday2  a site day fails on another error: no second deploy, the row stops before genesis;
#   tdretry, tdleak   teardown.sh itself: a queue delete that fails twice is retried; one that always fails is named
#             and the teardown exits 1.
#   DRIVER=f309b bash tests/m7/wp7/chaindrill.sh       (G= the graftyard binary; default target/release/graftyard)
set -uo pipefail
src=$(cd "$(dirname "$0")/../../.." && pwd)
REAL_G=${G:-$src/target/release/graftyard}; [ -x "$REAL_G" ] || { echo "no graftyard binary at $REAL_G (cargo build --release -p graftyard)"; exit 1; }
REAL_CURL=$(command -v curl)
D=$(mktemp -d); R=$D/root
cleanup() { for f in "$D"/*/wd.pid; do [ -f "$f" ] && kill -- -"$(cat "$f")" 2>/dev/null; done; [ -n "${SRV:-}" ] && kill "$SRV" 2>/dev/null; rm -rf "$D"; }
trap cleanup EXIT
mkdir -p "$R/tests/m7/wp7" "$R/tests/fanout" "$R/tests/m5/vaulthosted" "$R/tests/m0" "$D/bin"
cp "$src"/tests/m7/wp7/{f309,f309b,m7b,m7p,m7t}.sh "$src/tests/m7/wp7/formats.txt" "$R/tests/m7/wp7/"
[ -f "$src/tests/m7/wp7/cfclock.sh" ] && cp "$src/tests/m7/wp7/cfclock.sh" "$R/tests/m7/wp7/"
cp "$src/tests/fanout/prodguard.py" "$R/tests/fanout/"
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
echo "$PWD $*" >>"$S/g.calls"
case "$1 ${2:-}" in
  "sites add")
    # One site recorded in install.toml; once three are, each pair still missing measured, as `missing_pairs` does.
    # SITE_FAIL=<side>-<letter> fails that site's add every time (a join's 500); RTT_MISS=<side> leaves pair 1-2
    # unmeasured at the first measuring add on that side, RTT_MISS=<side>-always at every one.
    sc=$(echo "$@" | grep -o -- '--script [^ ]*' | cut -d' ' -f2); side=${sc%-site-*}; side=${side##*-}
    case ",${SITE_FAIL:-}," in *",$side-${sc##*-},"*) echo "graftyard: refused: join on site 2: HTTP 500: internal error"; exit 1 ;; esac
    python3 "$SITES_PY" "$sc" "$side" "${RTT_MISS:-}" "$S" ;;
  "ssh spectrum") exec "$REAL_G" "$@" ;;
  "restore plan")
    out=$(echo "$@" | grep -o -- '--out [^ ]*' | cut -d' ' -f2)
    n=$(cat "$S/plan.n" 2>/dev/null || echo 0); echo $((n + 1)) >"$S/plan.n"
    case $PLAN in
      nopull) echo "graftyard: the bucket has no state/vault: is it a vault bucket?"; exit 1 ;;
      dir) touch "$S/pulled"; echo '{"chains": {"tokens:1": {"index": 4}, "repo:65536": {"index": 7}}}' >"$out"
        echo "read 3 chains from the export; 2 chains to cutoff: 11 rows, 1 packs; wrote $out"; exit 0 ;;
      empty) touch "$S/pulled"; echo '{"chains": {}}' >"$out"; echo "read 1 objects; 0 chains to cutoff: 0 rows, 0 packs"; exit 0 ;;
    esac
    [ "$n" -lt 2 ] && { echo "graftyard: the bucket has no state/vault: is it a vault bucket?"; exit 1; }
    touch "$S/pulled"; echo '{"chains": {"tokens:1": {"index": 4}, "repo:65536": {"index": 7}}}' >"$out"
    echo "read 3 objects; 2 chains to cutoff: 11 rows, 1 packs; wrote $out" ;;
  "release post") echo '{"digest":"d","index":3,"status":201}' ;;
  "lifeboat init")
    # As the real one: refused unless install.toml names the genesis it is given (`cli/src/lifeboat.rs`, `init`).
    g=$(echo "$@" | grep -o -- '--genesis [^ ]*' | cut -d' ' -f2)
    grep -qx "genesis = \"$(sha256sum "$g" | cut -c1-64)\"" install.toml || { echo "graftyard: $g is not the genesis install.toml names"; exit 1; }
    echo "LifeboatAdd: {\"status\":201}" ;;
  "lifeboat export") out=$(echo "$@" | grep -o -- '--out [^ ]*' | cut -d' ' -f2); mkdir -p "$out/state"; echo drill >"$out/state/vault"; echo "exported 3 chains" ;;
  "genesis "*|"sign "*|"vault token") out=$(echo "$@" | grep -o -- '--out [^ ]*' | cut -d' ' -f2); echo drill >"$out"; echo "wrote $out" ;;
  *) echo "graftyard (drill): $*" ;;
esac
EOF
# The stub `sites add`'s install.toml (the fields `measured` in m7b.sh reads), kept as JSON beside it.
cat >"$D/sites.py" <<'EOF'
import json, os, sys
sc, side, miss, S = sys.argv[1:]
st = json.load(open("install.json")) if os.path.exists("install.json") else {"sites": [], "rtt": []}
if sc not in [x["script"] for x in st["sites"]]:
    st["sites"].append({"id": len(st["sites"]), "script": sc})
if len(st["sites"]) == 3:
    skip = miss == f"{side}-always" or (miss == side and not os.path.exists(f"{S}/rttmissed-{side}"))
    if skip:
        open(f"{S}/rttmissed-{side}", "w").close()
    have = {(r["from"], r["peer"]) for r in st["rtt"]}
    for a, b in ((0, 1), (0, 2), (1, 2)):
        if (a, b) not in have and not (skip and (a, b) == (1, 2)):
            st["rtt"].append({"from": a, "peer": b, "median_ms": 90 + a + b, "at": 1})
            print(f"  rtt {a} -> {b}: {90 + a + b} ms")
json.dump(st, open("install.json", "w"))
with open("install.toml", "w") as f:
    for x in st["sites"]:
        f.write(f'[[sites]]\nid = {x["id"]}\nscript = "{x["script"]}"\n')
    for r in st["rtt"]:
        f.write(f'[[rtt]]\nfrom = {r["from"]}\npeer = {r["peer"]}\nmedian_ms = {r["median_ms"]}\nat = 1\n')
print(f"recorded site {sc}")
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
      echo "{\"users\":{\"m7ra\":{\"id\":7310001,\"keepShard\":5,\"lateShard\":9}},\"keys\":{\"keep\":1,\"late\":2},\"repos\":{\"own\":{\"id\":65536,\"full\":\"m7ra/own\",\"heads\":[\"fec436f8\",\"$HEAD_SHA\"]}}}" >"$dir/seed.json"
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
      # The destination's main after the push: a real commit, so w1's clone is a real repository and its fsck runs.
      rm -rf "$S/dstrepo"; git init -q "$S/dstrepo"; date +%s%N >"$S/dstrepo/a1.txt"; git -C "$S/dstrepo" add a1.txt
      git -C "$S/dstrepo" -c user.name=drill -c user.email=drill@example.invalid commit -q -m push
      h=$(git -C "$S/dstrepo" rev-parse HEAD); echo "$h" >"$S/dst.head"
      [ -n "${NO_PUSH_LINE:-}" ] || echo "$(date -u +%FT%T.000Z) PASS m7ra/own takes a push after the restore: main $h (pushed $h)"
      echo "every check passed (set B at Cloudflare $(date -u -d "@$b" +%T), cutoff $(cat "$L/cutoff"))"; exit 0
    fi
    echo "FAIL m7ra/own main is set B's: set B at Cloudflare $(date -u -d "@$b" +%T), before the cutoff $(cat "$L/cutoff")"; echo "3 checks failed"; exit 1 ;;
  *workers/site/deploy.mjs)
    # DEPLOY_FAIL=10013: the first site day uploads its scripts and fails on a queue consumer's 10013, as graft-m7l's
    # fourth start's did; DEPLOY_FAIL=other: every site day fails on another error.
    n=$(( $(cat "$S/deploy.n" 2>/dev/null || echo 0) + 1 )); echo $n >"$S/deploy.n"
    case "${DEPLOY_FAIL:-}" in
      10013) [ $n = 1 ] && { echo 'Trigger configuration for "x-site-b" was only partially updated: [code: 10013]'; exit 1; } ;;
      other) echo "Error: Command failed: wrangler deploy (code: 10021, a script validation error)"; exit 1 ;;
    esac
    echo "site day (drill): $*" ;;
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
TAGS = {"graft-m3f-edge": "tag-prod", "graft-m7f-dst-edge": "tag-dst", "graft-m7l-dst-edge": "tag-dst"}
import time
# DRIVER=f309b: the chains the stub edge's export endpoint served, which the stub lifeboat then holds ($S/boat: ok,
# never (owed forever), noseb (holds none of them)).
SERVED = set()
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
        m = re.fullmatch(r"/edge/api/graftyard/v1/export/chains/([^/]+)/entries", p)
        if m:
            # One row per chain (a 4-byte length, 100 bytes that are not a noop, 32 bytes), then none.
            SERVED.add(m.group(1)); frm = int(self.path.split("from=")[1]) if "from=" in self.path else 1
            b = (100).to_bytes(4, "big") + b"\x01" * 100 + b"\x00" * 32 if frm == 1 else b""
            self.send_response(200); self.send_header("content-length", str(len(b))); self.end_headers(); return self.wfile.write(b)
        if p in ("/status", "/pass"):
            mode = open(S + "/boat").read().strip() if os.path.exists(S + "/boat") else "ok"
            held = {"ids": 1, **({} if mode == "noseb" else {c: 1 for c in SERVED})}
            return self.out(200, {"current_at": int(time.time() * 1000), "owed": 1 if mode == "never" else 0, "unserved": 0,
                                  "packs": 1, "halted": [], "gone": [], "held": held})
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
        if re.fullmatch(r"/accounts/[^/]+/workers/scripts", p):
            # A prefix the stub teardown was called for is gone, as the real teardown deletes its scripts.
            tc = S + "/teardown.calls"; gone = [l.split()[1] for l in open(tc)] if os.path.exists(tc) else []
            return ok([{"id": k, "tag": v} for k, v in TAGS.items() if not any(k.startswith(g + "-") for g in gone)])
        # $S/queues.json (teardown's cases): each queue's delete fails `fail` times first, always when -1.
        if re.fullmatch(r"/accounts/[^/]+/queues", p):
            qs = json.load(open(S + "/queues.json")) if os.path.exists(S + "/queues.json") else []
            return ok([{"queue_id": q["id"], "queue_name": q["name"]} for q in qs])
        if re.fullmatch(r"/accounts/[^/]+/queues/[^/]+/consumers", p): return ok([])
        m = re.fullmatch(r"/accounts/[^/]+/queues/([^/]+)", p)
        if m and self.command == "DELETE":
            qs = json.load(open(S + "/queues.json")); q = next(x for x in qs if x["id"] == m.group(1))
            open(S + "/qdel.calls", "a").write(q["name"] + "\n")
            if q["fail"] != 0:
                q["fail"] -= q["fail"] > 0; json.dump(qs, open(S + "/queues.json", "w"))
                return self.out(500, {"success": False, "errors": [{"code": 10013, "message": "drill: an unknown error"}]})
            json.dump([x for x in qs if x is not q], open(S + "/queues.json", "w")); return ok(None)
        if re.fullmatch(r"/accounts/[^/]+/secrets_store/stores", p): return ok([{"id": "store1"}])
        if re.fullmatch(r"/accounts/[^/]+/tokens(/[^/]+)?", p):
            return ok({"id": "tok1", "value": "v"} if self.command == "POST" else [] if self.command == "GET" else None)
        if re.fullmatch(r"/accounts/[^/]+/r2/buckets", p): return ok({"buckets": []})
        if re.fullmatch(r"/accounts/[^/]+/containers/applications", p): return ok([])
        if re.fullmatch(r"/zones/[^/]+/spectrum/apps", p) and self.command == "GET":
            # $S/hang holds N: the next N reads of the zone's apps answer nothing for HANG_S, past the reader's timeout.
            n = int(open(S + "/hang").read() or 0) if os.path.exists(S + "/hang") else 0
            if n > 0:
                open(S + "/hang", "w").write(str(n - 1)); open(S + "/reqs", "a").write("HUNG GET\n")
                time.sleep(float(os.environ.get("HANG_S", "5"))); return
            return ok([st["app"]] if st["app"] else [])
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
[ "$o" = tag-dst ] && { [ "$(basename "$1")" = keep.key ] || [ -n "${LATE_OK:-}" ]; } && { git clone -q "$S/dstrepo" "$3" 2>&1; exit; }
echo "git@ssh.graftyard.dev: Permission denied (publickey)."; exit 128
EOF
printf '#!/usr/bin/env bash\n(cd "$ROOT" && exec setsid bash -c "$1") >"$L/watchdog.out" 2>&1 </dev/null & echo $! >"$L/wd.pid"\necho "watchdog started"\n' >"$D/bin/wdstart"
printf '#!/usr/bin/env bash\n[ -f "$L/wd.pid" ] && kill -- -"$(cat "$L/wd.pid")" 2>/dev/null; rm -f "$L/wd.pid"; echo "watchdog stopped"\n' >"$D/bin/wdstop"
printf '#!/usr/bin/env bash\necho SHA256:TMEOnXhyIwFeNgR39+c4dKwYPTRbXGjPtP2AM3twOoU\n' >"$D/bin/keyscan"
printf '#!/usr/bin/env bash\nprintf "0000014c8b9f9ba3eb2c90a29508f3bc1a00be800fc5e642 HEAD multi_ack\\n0000\\n200"\n' >"$D/bin/http"
printf '#!/usr/bin/env bash\necho "amp (drill): $*" >>"$S/amp.calls"; echo "amp (drill): $1 $2 $3 $4"\n' >"$D/bin/amp"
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
  CHAIN_POLL=1 CHECK_EVERY=5 APP_MAX=2 APP_SLEEP=1 PLAN_SLEEP=1 PLAN_WAIT_MAX=25 HEAD_SHA=f32a5329a580b45f652cba58ac1ebe6a442b11cd \
  BOAT_ADMIN_PORT=${API##*:} HOSTS_FILE=$D/hosts CAUGHT_SLEEP=1 CAUGHT_MAX=8 SITES_RETRY_SLEEP=1 SITES_PY=$D/sites.py \
  SITE_DAY_RETRY_SLEEP=1 TEARDOWN_RETRY_SLEEP=1
APP='{"id":"app1","protocol":"tcp/22","dns":{"type":"CNAME","name":"ssh.graftyard.dev"},"traffic_type":"worker","origin_worker_id":"tag-prod","origin_worker_name":"graft-m3f-edge"}'
STEPS="push ssh-prep src src-genesis vault seed-a cutoff seed-b s3 plan-wait src-down dst apply check ready hold window-pre window window-post spend down"
fail=0
run() { # $1 case, $2 PLAN, $3 VAULT_FEED; a clean state dir (set by `fresh`) and a fresh stub
  mkdir -p "$L"; echo drilltag >"$L/image.tag"
  rm -f "$S"/{hang,plan.n,pulled,reqs,teardown.calls,formats.seen,fps.json,dst.head,g.calls,rttmissed-*}; echo "{\"app\": $APP}" >"$S/state.json"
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
  grep -q "teardown $P-src " "$S/teardown.calls" 2>/dev/null || { echo "  the source was not torn down"; ok=0; }
  echo "== $1: chain exit $rc, origin $(origin), Spectrum PUTs $(cat "$S/reqs" 2>/dev/null | grep -c '^PUT'), POST/DELETE $(cat "$S/reqs" 2>/dev/null | grep -cE '^(POST|DELETE)'), plan reads $(cat "$S/plan.n" 2>/dev/null || echo 0) -> $([ $ok = 1 ] && echo ok || echo FAIL)"
  sed 's/^[^ ]* MARK /  /' "$L/marks.log" | grep -v "^  chain: [a-z0-9-]*$"
  [ $ok = 1 ] || fail=1
}

if [ "${DRIVER:-f309}" = f309b ]; then
  export P=graft-m7l
  STEPS="push ssh-prep src src-genesis boat up caught seed-a cutoff seed-b caught-b loss export s3 dst apply check ready hold window-pre window window-post spend down"
  # What `build` would have written (f309b's chain runs m7b.sh's preflight before any step without it).
  mkdir -p "$R/tests/m0/node_modules/.bin" "$R/workers/site/build"; echo drill >"$R/workers/site/build/index.js"
  printf '#!/usr/bin/env bash\necho workerd-drill\n' >"$R/tests/m0/node_modules/.bin/workerd"; chmod +x "$R/tests/m0/node_modules/.bin/workerd"
  built() { # the release key pair and the lifeboat builds under this case's $K and $L
    mkdir -p "$K" "$L"; echo drilltag >"$L/image.tag"; for w in site edge lifeboat; do mkdir -p "$L/lifeboat/$w"; echo drill >"$L/lifeboat/$w/index.js"; done
    cp "$R/tests/m0/node_modules/.bin/workerd" "$L/lifeboat/graft-blob"
    [ -f "$K/release.key" ] || { openssl genpkey -algorithm ed25519 -out "$K/release.key" 2>/dev/null; openssl pkey -in "$K/release.key" -pubout -out "$K/release.pub" 2>/dev/null; }
  }
  runb() { # $1 case, $2 boat mode
    [ -n "${NOT_BUILT:-}" ] || built
    mkdir -p "$L"; echo drilltag >"$L/image.tag"; echo "$2" >"$S/boat"; : >"$D/hosts"
    rm -f "$S"/{plan.n,pulled,reqs,teardown.calls,formats.seen,fps.json,dst.head,amp.calls,g.calls,rttmissed-*,deploy.n,queues.json,qdel.calls}
    echo "{\"app\": $APP}" >"$S/state.json"
    (cd "$R" && PLAN=dir timeout 900 bash tests/m7/wp7/f309b.sh chain $STEPS >"$D/$1.chain.out" 2>&1); echo $?
  }
  # The lifeboat's services started at `up` and stopped at `down`, the hosts lines gone, and the source torn down by
  # `loss` (a src-last read) or, before it, by `down`.
  boat_ok() { # $1 case, $2 whether `up` ran
    if [ "$2" = 1 ]; then
      grep -q "service start m7l-boat" "$S/amp.calls" && grep -q "service stop m7l-boat" "$S/amp.calls" && grep -q "service stop m7l-blob" "$S/amp.calls" \
        || { echo "  $1: the lifeboat services were not started and stopped"; fail=1; }
    fi
    [ -s "$D/hosts" ] && { echo "  $1: hosts lines left: $(cat "$D/hosts")"; fail=1; }
    [ -s "$L/src-last" ] || { echo "  $1: no src-last read before the source's teardown"; fail=1; }
    [ "$(grep -c "teardown graft-m7l-src " "$S/teardown.calls")" = 1 ] || { echo "  $1: the source was torn down $(grep -c "teardown graft-m7l-src " "$S/teardown.calls") times"; fail=1; }
    grep -q "teardown graft-m7l-dst " "$S/teardown.calls" || { echo "  $1: the destination was not torn down"; fail=1; }
  }
  win="w0: PUT|w1: keep clone ok|w2: late key refused twice|w3: keep clone ok, head|reverted: ssh.graftyard.dev origin is graft-m3f-edge again|window-post: probe ok"

  fresh clean; rc=$(runb clean ok)
  check clean 0 "boat caught up|caught-b|loss: source torn down|apply done on run 1 (--no-tokens)|ready: keep names m7ra, late removed|$win|chain: done" "" "$rc"
  boat_ok clean 1
  [ "$(grep -c '^PUT' "$S/reqs")" = 2 ] || { echo "  clean: want exactly 2 PUTs"; fail=1; }
  grep -q "with --no-tokens\|--no-tokens" "$L/apply-1.log" || { echo "  clean: apply ran without --no-tokens"; fail=1; }
  python3 -c 'import json,sys; c=json.load(open(sys.argv[1])); sys.exit(0 if {"authz:7310001","identity:7310001","tokens:5","tokens:9","repo:65536"} <= set(c) else 1)' "$L/setb-chains.json" \
    && echo "  caught-b: $(python3 -c 'import json,sys; print(len(json.load(open(sys.argv[1]))))' "$L/setb-chains.json") set-B chains read and held" \
    || { echo "  clean: caught-b's set-B chains: $(cat "$L/setb-chains.json")"; fail=1; }
  grep -q -- "--ssh store1" "$L/dst.log" 2>/dev/null || grep -q "deploy.mjs.*--ssh store1" "$L/all.log" \
    || { echo "  clean: the destination's site day had no --ssh (stub node logs: $(grep -c 'deploy.mjs' "$L/all.log"))"; fail=1; }

  fresh wait; at=$(date -u -d "@$(( $(date +%s) + 200 ))" +%FT%TZ)
  rc=$(WINDOW_AT=$at STEP_LIMITS="hold=5" runb wait ok)
  check wait 0 "hold: until $at|hold: released|$win|chain: done" "ran past" "$rc"
  boat_ok wait 1
  w0=$(grep -m1 'MARK w0: PUT' "$L/marks.log" | cut -c1-20)
  if [ -z "$w0" ]; then echo "  wait: no window"; fail=1
  elif [ "$(date -u -d "$w0" +%s)" -ge "$(date -u -d "$at" +%s)" ]; then echo "  wait: w0 at $w0, WINDOW_AT $at"
  else echo "  wait: the window opened at $w0, before WINDOW_AT $at"; fail=1; fi

  fresh toolate; at=$(date -u -d "@$(( $(date +%s) + 2 ))" +%FT%TZ)
  rc=$(WINDOW_AT=$at WINDOW_GRACE=1 runb toolate ok)
  check toolate 1 "past WINDOW_AT $at; no window|chain: exit 1, tearing down" "w0: PUT|window-pre:" "$rc"
  boat_ok toolate 1
  [ -s "$S/reqs" ] && grep -q '^PUT' "$S/reqs" && { echo "  toolate: a PUT was sent"; fail=1; }

  fresh w2fail; rc=$(LATE_OK=1 runb w2fail ok)
  check w2fail 1 "w1: keep clone ok|w2: late key not refused|reverted: ssh.graftyard.dev origin is graft-m3f-edge again|chain: exit 5, tearing down|down: the window failed after w0; window-post first|window-post: probe ok|window-post: control refused" "w3: keep clone ok" "$rc"
  boat_ok w2fail 1

  fresh notcaught; rc=$(runb notcaught never)
  check notcaught 1 "STOP: the lifeboat did not catch up|chain: exit 3, tearing down" "chain: seed-a|w0: PUT" "$rc"
  boat_ok notcaught 1

  fresh noseb; rc=$(runb noseb noseb)
  check noseb 1 "STOP: set B is not on the lifeboat|chain: exit 3, tearing down" "loss: edge and feed blocked|w0: PUT" "$rc"
  boat_ok noseb 1

  # The destination's bring-up (F309's seventh start, 2026-12-08: a join's 500 and a pair unmeasured reached genesis).
  # joinfail: site c's add fails every time; the row stops at dst after 3 tries, no destination genesis.
  dg() { grep -c "/k-$1/dst genesis" "$S/g.calls"; }
  tries() { grep -c "sites add --script graft-m7l-dst-site-c" "$S/g.calls"; }
  fresh joinfail; rc=$(SITE_FAIL=dst-c runb joinfail ok)
  check joinfail 1 "dst: sites add graft-m7l-dst-site-c failed 3 times; no genesis|chain: exit 1, tearing down" "MARK T2|w0: PUT" "$rc"
  boat_ok joinfail 1
  [ "$(tries)" = 3 ] && [ "$(dg joinfail)" = 0 ] && echo "  joinfail: 3 tries of site c, no destination genesis" \
    || { echo "  joinfail: $(tries) tries of site c, $(dg joinfail) geneses"; fail=1; }
  # rttmiss: the first latency check leaves pair 1-2 unmeasured; one more `sites add` measures it and the row runs on.
  fresh rttmiss; rc=$(RTT_MISS=dst runb rttmiss ok)
  check rttmiss 0 "MARK T2|w0: PUT|chain: done" "unmeasured" "$rc"
  boat_ok rttmiss 1
  grep -q "measured: 0-1 91 ms, 0-2 92 ms, 1-2 93 ms" "$L/dst.log" && [ "$(tries)" = 2 ] && [ "$(dg rttmiss)" = 1 ] \
    && echo "  rttmiss: pair 1-2 measured by a second add of site c, then one genesis" \
    || { echo "  rttmiss: $(grep measured: "$L/dst.log" | tail -1), $(tries) adds of site c, $(dg rttmiss) geneses"; fail=1; }
  # rttnever: pair 1-2 never measured: the row stops after two more checks, no destination genesis.
  fresh rttnever; rc=$(RTT_MISS=dst-always runb rttnever ok)
  check rttnever 1 "dst: a site pair is still unmeasured after 2 more latency checks; no genesis|chain: exit 1, tearing down" "MARK T2|w0: PUT" "$rc"
  boat_ok rttnever 1
  [ "$(tries)" = 3 ] && [ "$(dg rttnever)" = 0 ] || { echo "  rttnever: $(tries) adds of site c, $(dg rttnever) geneses"; fail=1; }

  # afterhold: the window 20 s after the pair reaches hold (WINDOW_AFTER_HOLD), opened only once the zone's clearance
  # file appears; the stub operator writes it 5 s after hold starts waiting for it. w0 must come after both.
  fresh afterhold; Z=$D/zone-afterhold
  ( for _ in $(seq 900); do grep -q "waiting for the zone's clearance" "$L/marks.log" 2>/dev/null && break; sleep 1; done
    sleep 5; echo "WP3: no terraform on the zone until the window closes" >"$Z" ) &
  rc=$(WINDOW_AFTER_HOLD=20 ZONE_OK=$Z runb afterhold ok)
  check afterhold 0 "hold: window set to|hold: zone cleared: WP3|hold: released|$win|chain: done" "no window" "$rc"
  boat_ok afterhold 1
  wa=$(cat "$L/window-at" 2>/dev/null); w0=$(grep -m1 'MARK w0: PUT' "$L/marks.log" | cut -c1-20); zc=$(grep -m1 'zone cleared' "$L/marks.log" | cut -c1-20)
  hs=$(grep -m1 'MARK hold: window set' "$L/marks.log" | cut -c1-20)
  if [ -n "$wa" ] && [ -n "$w0" ] && [ "$(date -u -d "$w0" +%s)" -ge "$(date -u -d "$wa" +%s)" ] && [ "$(date -u -d "$w0" +%s)" -ge "$(date -u -d "$zc" +%s)" ] \
    && [ $(( $(date -u -d "$wa" +%s) - $(date -u -d "$hs" +%s) )) -ge 19 ]; then
    echo "  afterhold: hold at $hs, window $wa, cleared $zc, w0 $w0"
  else echo "  afterhold: hold ${hs:-none}, window ${wa:-none}, cleared ${zc:-none}, w0 ${w0:-none}"; fail=1; fi
  # nozone: no clearance by the window's time and grace: no window, no PUT, teardown; a stale clearance from an earlier
  # run is removed at the chain's start and opens nothing.
  fresh nozone; Z=$D/zone-nozone; echo stale >"$Z"
  rc=$(WINDOW_AFTER_HOLD=3 WINDOW_GRACE=3 ZONE_OK=$Z runb nozone ok)
  check nozone 1 "hold: waiting for the zone's clearance|no zone clearance by|chain: exit 1, tearing down" "w0: PUT|window-pre:|zone cleared" "$rc"
  boat_ok nozone 1

  # siteday: the source's site day fails once on 10013 after uploading (graft-m7l's fourth start): one more deploy,
  # and the row runs on; siteday2: a site day fails on another error: no second deploy, the row stops before genesis.
  fresh siteday; rc=$(DEPLOY_FAIL=10013 runb siteday ok)
  check siteday 0 "site day: a deploy failed on 10013|$win|chain: done" "" "$rc"
  [ "$(cat "$S/deploy.n")" = 3 ] && echo "  siteday: 3 site days (source twice, destination once)" || { echo "  siteday: $(cat "$S/deploy.n") site days"; fail=1; }
  fresh siteday2; rc=$(DEPLOY_FAIL=other runb siteday2 ok)
  check siteday2 1 "chain: exit 1, tearing down" "site day: a deploy failed|w0: PUT|loss:" "$rc"
  [ "$(cat "$S/deploy.n")" = 1 ] && echo "  siteday2: 1 site day, no retry" || { echo "  siteday2: $(cat "$S/deploy.n") site days"; fail=1; }

  # teardown.sh itself (not the chain's stub) against the stub API: a queue whose delete fails twice is deleted on a
  # retry and the read-back passes; one whose delete always fails is named and the teardown exits 1, where graft-m7l's
  # fourth start left prsync-c and exited 0.
  tdrun() { (cd "$R" && timeout 120 bash "$src/tests/m7/wp7/teardown.sh" graft-m7l-src "$D/none.token" "$API/edge" 2>&1); }
  rm -f "$S"/{teardown.calls,qdel.calls}
  echo '[{"id": "q1", "name": "graft-m7l-src-prsync-a", "fail": 0}, {"id": "q2", "name": "graft-m7l-src-prsync-c", "fail": 2}]' >"$S/queues.json"
  out=$(tdrun); rc=$?
  if [ $rc = 0 ] && [ "$(grep -c prsync-c "$S/qdel.calls")" = 3 ] && grep -q 'queues \[\]' <<<"$out"; then echo "== tdretry: prsync-c deleted on its third try, read-back empty -> ok"
  else echo "== tdretry: rc $rc, $(grep -c prsync-c "$S/qdel.calls") deletes: $(tail -3 <<<"$out") -> FAIL"; fail=1; fi
  rm -f "$S/qdel.calls"; echo '[{"id": "q2", "name": "graft-m7l-src-prsync-c", "fail": -1}]' >"$S/queues.json"
  out=$(tdrun); rc=$?
  if [ $rc != 0 ] && [ "$(grep -c prsync-c "$S/qdel.calls")" = 4 ] && grep -q 'LEFT after the teardown of graft-m7l-src' <<<"$out" \
    && grep -q 'queues \["graft-m7l-src-prsync-c"\]' <<<"$out"; then echo "== tdleak: 4 deletes, prsync-c named, exit $rc -> ok"
  else echo "== tdleak: rc $rc, $(grep -c prsync-c "$S/qdel.calls") deletes: $(tail -3 <<<"$out") -> FAIL"; fail=1; fi
  rm -f "$S"/{queues.json,qdel.calls}

  # nobuild: a new state dir with no release key pair (graft-m7l's third start, 2026-12-08): refused before any step.
  fresh nobuild; rc=$(NOT_BUILT=1 runb nobuild ok)
  if [ "$rc" != 0 ] && grep -q "preflight: missing the release key pair" "$D/nobuild.chain.out" && [ ! -s "$L/marks.log" ] \
    && [ ! -s "$S/g.calls" ]; then echo "== nobuild: refused before any step -> ok"
  else echo "== nobuild: rc $rc, $(head -3 "$D/nobuild.chain.out") -> FAIL"; fail=1; fi

  fresh endby; built
  out=$(cd "$R" && END_BY=$(date -u -d "@$(( $(date +%s) + 1000 ))" +%FT%TZ) WINDOW_AT=$(date -u -d "@$(( $(date +%s) + 600 ))" +%FT%TZ) \
    timeout 60 bash tests/m7/wp7/f309b.sh chain $STEPS 2>&1); rc=$?
  if [ $rc != 0 ] && echo "$out" | grep -q "is past CHAIN_MAX" && [ ! -s "$L/marks.log" ]; then echo "== endby: refused before any step ($out) -> ok"
  else echo "== endby: rc $rc, $out -> FAIL"; fail=1; fi

  [ $fail = 0 ] && echo PASS || echo FAIL
  exit $fail
fi

fresh clean; rc=$(run clean clean 1)
[ "$(grep -c '"vault"' "$L/feeddiag.jsonl" 2>/dev/null)" -ge 3 ] && echo "  feeddiag: $(wc -l <"$L/feeddiag.jsonl") lines, last $(tail -1 "$L/feeddiag.jsonl" | cut -c1-160)" \
  || { echo "  clean: plan-wait wrote no feeddiag line per read"; fail=1; }
check clean 0 "src-down: the vault holds 1 feed/ objects, the plan reaches index 7|w0: PUT|w1: keep clone ok|w1: fsck --strict clean|from check.log|w2: late key refused twice|w3: keep clone ok, head|reverted: ssh.graftyard.dev origin is graft-m3f-edge again|window-post: probe ok|chain: done" "" "$rc"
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

# holdfor: no WINDOW_AT; the window opens HOLD_FOR (20 s) after the pair reaches hold by Cloudflare's clock, and not
# before HOLD_GO's file exists, written 40 s after hold is reached (the zone's other row's answer).
fresh holdfor; go=$D/holdfor.go
( until grep -q "MARK hold: reached" "$L/marks.log" 2>/dev/null; do sleep 1; done; sleep 40; date -u +%s >"$go" ) & GOW=$!
rc=$(HOLD_FOR=20 HOLD_GO=$go run holdfor clean 1); kill "$GOW" 2>/dev/null
check holdfor 0 "hold: reached at Cloudflare|hold: waiting for $go|hold: released|w0: PUT|w3: keep clone ok, head|chain: done" "" "$rc"
w0=$(grep -m1 'MARK w0: PUT' "$L/marks.log" | cut -c1-20)
[ -n "$w0" ] && [ -f "$go" ] && [ "$(date -u -d "$w0" +%s)" -ge "$(cat "$go")" ] && echo "  holdfor: w0 at $w0, after the go file" \
  || { echo "  holdfor: the window opened before the go file (w0 ${w0:-none})"; fail=1; }

# The destination's bring-up through m7t.sh (F309's seventh start, 2026-12-08), as DRIVER=f309b's cases run it through
# m7b.sh: joinfail, site c's add fails every time, dst stops after 3 tries with no genesis; rttmiss, the first latency
# check leaves pair 1-2 unmeasured and one more `sites add` measures it; rttnever, it never is, and dst stops after 2 more.
dg() { grep -c "/k-$1/dst genesis" "$S/g.calls"; }
tries() { grep -c "sites add --script graft-m7f-dst-site-c" "$S/g.calls"; }
fresh joinfail; rc=$(SITE_FAIL=dst-c run joinfail clean 1)
check joinfail 1 "dst: sites add graft-m7f-dst-site-c failed 3 times; no genesis|chain: exit 1, tearing down" "MARK T1|w0: PUT" "$rc"
[ "$(tries)" = 3 ] && [ "$(dg joinfail)" = 0 ] && echo "  joinfail: 3 tries of site c, no destination genesis" \
  || { echo "  joinfail: $(tries) tries of site c, $(dg joinfail) geneses"; fail=1; }
fresh rttmiss; rc=$(RTT_MISS=dst run rttmiss clean 1)
check rttmiss 0 "T2|w0: PUT|chain: done" "unmeasured" "$rc"
grep -q "measured: 0-1 91 ms, 0-2 92 ms, 1-2 93 ms" "$L/dst.log" && [ "$(tries)" = 2 ] && [ "$(dg rttmiss)" = 1 ] \
  && echo "  rttmiss: pair 1-2 measured by a second add of site c, then one genesis" \
  || { echo "  rttmiss: $(grep measured: "$L/dst.log" | tail -1), $(tries) adds of site c, $(dg rttmiss) geneses"; fail=1; }
fresh rttnever; rc=$(RTT_MISS=dst-always run rttnever clean 1)
check rttnever 1 "dst: a site pair is still unmeasured after 2 more latency checks; no genesis|chain: exit 1, tearing down" "MARK T1|w0: PUT" "$rc"
[ "$(tries)" = 3 ] && [ "$(dg rttnever)" = 0 ] || { echo "  rttnever: $(tries) adds of site c, $(dg rttnever) geneses"; fail=1; }

# Spectrum reads that time out (graft-m7f's ninth start, 2026-12-08: window-pre's one read of the zone's apps came back
# empty after curl's 30 s and stopped the row). hang(): once <mark> appears, the stub's next <n> reads of the zone's
# apps hang past APP_MAX. slowread: window-pre's first two reads hang, the third reads, and the window opens and
# reverts; unreadable: all three hang, window-pre exits 9 and no PUT is sent; slowrevert: the revert's first two
# confirming reads hang, and it still confirms graft-m3f-edge.
hang() { ( for _ in $(seq 3000); do grep -qF -- "$1" "$L/marks.log" 2>/dev/null && break; sleep 0.1; done; echo "$2" >"$S/hang" ) & }
hung() { grep -c "^HUNG GET" "$S/reqs" 2>/dev/null; }
fresh slowread; hang "MARK chain: window-pre" 2; rc=$(run slowread clean 1)
check slowread 0 "window-pre: ssh.graftyard.dev on graft-m3f-edge recorded|w0: PUT|w3: keep clone ok, head|reverted: ssh.graftyard.dev origin is graft-m3f-edge again|chain: done" "unreadable" "$rc"
grep -q "read 1/3 /zones/z/spectrum/apps .*: http 000 " "$L/window.log" && grep -q "read 3/3 /zones/z/spectrum/apps .*: http 200 " "$L/window.log" \
  && [ "$(hung)" = 2 ] && echo "  slowread: 2 reads timed out (http 000), the third read the app" \
  || { echo "  slowread: $(hung) hung reads; $(grep -c '^read ' "$L/window.log" 2>/dev/null) reads logged"; fail=1; }
fresh unreadable; hang "MARK chain: window-pre" 3; rc=$(run unreadable clean 1)
check unreadable 1 "window-pre: ssh.graftyard.dev's Spectrum apps unreadable after 3 reads (window.log); no window|chain: window-pre exit 9|chain: exit 9, tearing down" "w0: PUT|not one tcp/22 app" "$rc"
grep -q '^PUT' "$S/reqs" && { echo "  unreadable: a PUT was sent"; fail=1; }
[ "$(hung)" = 3 ] && [ "$(grep -c "http 000 " "$L/window.log")" = 3 ] && echo "  unreadable: 3 reads timed out and logged, no PUT" \
  || { echo "  unreadable: $(hung) hung reads, $(grep -c "http 000 " "$L/window.log" 2>/dev/null) logged"; fail=1; }
fresh slowrevert; hang "MARK w3: keep clone ok" 2; rc=$(run slowrevert clean 1)
check slowrevert 0 "w3: keep clone ok, head|reverted: ssh.graftyard.dev origin is graft-m3f-edge again|w4: window closed|window-post: control refused|chain: done" "REVERT FAILED" "$rc"
[ "$(hung)" = 2 ] && echo "  slowrevert: the revert's reads hung twice, it confirmed graft-m3f-edge" || { echo "  slowrevert: $(hung) hung reads"; fail=1; }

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
