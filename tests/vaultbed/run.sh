#!/usr/bin/env bash
# The vault Worker end to end in local workerd, at $0. Four builds run as one install and one vault account:
# exportbed's three site scripts (workers/site, test-faults, `tests/exportbed/driver.mjs` in front of site 0) write the
# change feed; the edge's own build (workers/edge, test-faults) serves the export endpoints from them, with the
# install's anchor and a real `jti` row; and the vault's own build (workers/vault) pulls through `front.mjs`, which
# stands in for the internet between the accounts, under an install-scoped token from `graftyard vault token`.
#
# Before the feed's first round the bed also plants one object of a repository chain whose two entries name stored
# packs, with the packs and their `Committed` markers in site 0's bucket: one pack's bytes are the entry's (9 MiB, two
# of the vault's upload parts), the other's are not. Two more entries promote both into the first pack and archive
# entry 1 whole and entry 2 stripped (F418), and four more are a month-old GC run (F232) that pushed a third pack
# (planted in site 0) and consumed one no bucket holds, so the chain's cursor reaches 8 and the first pass probes both
# replaced packs: the consumed one gone, the pushed one served. The round folds it in as an object written before its state.
#
# Each `/_cron` is one vault minute as its two Cron Triggers run it (`decisions/DECISIONS.md`, `vault-copy-cron`): the
# feed's `* * * * *`, then the copies' `*/1 * * * *`, then the feed's again, so the copies' work reaches `state/vault`
# in the same call; the vault's own wrangler.json carries both crons, as `graftyard vault init` sets them.
#
# Passes only if the vault's pass stores every `export/` object byte for byte under `feed/`, the leader-led chain's
# cursor at its commit, the good pack with the entry's SHA-256, never the bad one (counted missed), and a later round's
# object on its next pass; then, after `DELETE export/token` and READ_CACHE, a pass fails with the 401 named and stores
# nothing new; the vault's `GET /status` answers only its token, with each invocation's totals and the 401 that stopped
# the revoked pass (`decisions/DECISIONS.md`, `status-pull`); `export/chains` (F342) lists every chain with a group
# under the token and none after the revocation, and the vault's first pass leaves no listed chain unheld, a chain the
# feed has not carried (the `jti`'s `Tokens` shard, created while the feed is held) filled from entry 1 to its commit,
# and nothing of it filled twice after the feed runs again; F406: a site admin's early delete purges an account through
# the members, the vault trusts both chains' `Purged` markers, erases them once the export's 404 held its 120 s test
# window (no `entries/` or `snapshot/` object left), and two more accounts' four purges trip the brake, which holds them past the
# window and shows in `/status` until `graftyard vault purge --release-brake` lifts it, after which both accounts'
# chains are erased; and workerd logs no wasm trap. Exits 1 otherwise.
# Needs worker-build, tests/m0's wrangler, and openssl. PREBUILT=<dir> takes site/, edge/, and vault/ builds from
# <dir> instead (each `worker-build --release --out-dir <dir>/<name>`, each with test-faults). Run from the
# repository root.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../.." && pwd)
P=${P:-8796}; W=${WRANGLER:-$root/tests/m0/node_modules/.bin/wrangler}
[ -x "$W" ] || { echo "no wrangler at $W (npm ci in tests/m0, or WRANGLER=)"; exit 1; }
B=$(mktemp -d); mkdir -p "$B/fx" "$B/keys"
cp "$here/front.mjs" "$B/"; cp "$root/tests/exportbed/driver.mjs" "$B/"
build() { (cd "$root/workers/$1" && worker-build --release --out-dir "$B/$1" "${@:2}") >"$B/build-$1.log" 2>&1 \
  || { tail -20 "$B/build-$1.log"; exit 1; }; }
if [ -n "${PREBUILT:-}" ]; then
  cp -r "$PREBUILT/site" "$PREBUILT/edge" "$PREBUILT/vault" "$B/"
else
  build site --features test-faults; build edge --features test-faults; build vault --features test-faults
fi
ln -s "$B/site" "$B/out"   # driver.mjs imports ./out/index.js
cd "$root" || exit 1
# The install: a customer key, install.toml, and an install-scoped export token, as the operator makes them.
openssl genpkey -algorithm ed25519 -out "$B/keys/customer.pem" 2>/dev/null
openssl pkey -in "$B/keys/customer.pem" -pubout -out "$B/keys/customer.pub" 2>/dev/null
cargo run -q -p graftyard -- --config "$B/install.toml" init --account bed --zone vaultbed.example \
  --customer-key "$B/keys/customer.pub" >/dev/null || exit 1
cargo run -q -p graftyard -- --config "$B/install.toml" vault token --key "$B/keys/customer.pem" --scope install \
  --holder vault --days 2 --out "$B/keys/export.token" >/dev/null || exit 1
cargo run -q -p graftyard-vault --example vaultbed -- "$B/fx" $(( $(date +%s) / 60 - 5 )) || exit 1
python3 - "$B" "$root" "$P" <<'PY'
import json, re, sys
b, root, port = sys.argv[1], sys.argv[2], sys.argv[3]
toml = open(f"{b}/install.toml").read()
anchor = {k: re.search(rf'^{k}\s*=\s*"([^"]*)"', toml, re.M).group(1) for k in ("install", "customer_key")}
sites = json.load(open(f"{root}/tests/m3/finish/sites4.json"))[:3]
for s in sites:
    s["script"], s["bucket"] = f"vaultbed-{s['id']}", f"vaultbed-{s['id']}"
classes = [("MEMBER", "Member"), ("REGISTRY", "Registry"), ("SHARD", "GitShard"), ("HOOKSEQ", "HookSequencer"),
           ("SEARCH", "SearchShard"), ("INBOX", "Inbox"), ("LOGRELAY", "LogRelay"), ("BROKER", "RunnerBroker")]
buckets = [{"binding": f"BUCKET_{s['id']}", "bucket_name": s["bucket"]} for s in sites]
export = {"binding": "EXPORT", "bucket_name": "vaultbed-export"}
genesis = json.load(open(f"{root}/tests/m1/wp7/genesis.json"))["placements"]
# The site scripts, as tests/exportbed/run.sh builds them, with the test install's genesis (`deploy.mjs --genesis`)
# so the edge's `jti` reads reach a Tokens shard.
for s in sites:
    me = s["id"]
    json.dump({
        "name": s["script"], "main": f"{b}/driver.mjs", "compatibility_date": "2026-10-01",
        "vars": {"SITE_ID": str(me), "GRAFTYARD_SITES": json.dumps(sites), "GRAFTYARD_EXPORT": "1",
                 "GRAFTYARD_GENESIS": json.dumps(genesis), "GRAFTYARD_PURGE": "1"},
        "durable_objects": {"bindings": [
            {"name": f"{n}_{t['id']}", "class_name": c, **({} if t["id"] == me else {"script_name": t["script"]})}
            for n, c in classes for t in sites]},
        "r2_buckets": buckets + ([export] if me == 0 else []),
        "queues": {"producers": [{"binding": "PRSYNC", "queue": f"vaultbed-q{me}"}],
                   "consumers": [{"queue": f"vaultbed-q{me}", "max_batch_size": 10, "max_batch_timeout": 0}]},
        "migrations": [{"tag": "v1", "new_sqlite_classes": [c for _, c in classes]}],
    }, open(f"{b}/site{me}.json", "w"))
# The edge, as tests/m1/integ/deploy-edge.mjs binds it: every site's classes by script, every site's bucket, the
# export bucket, the test install's genesis, this install's anchor, and Tokens 0x11.2 (17.2) so `DELETE export/token`
# can commit its `JtiRevoked`, and Authz 0x12.18 and 0x12.36 (18.18, 18.36) for the site admin's early account delete.
json.dump({"name": "vaultbed-edge", "main": f"{b}/edge/index.js", "compatibility_date": "2026-10-01",
           "vars": {"PLAN": "pro", "SSH_OPTION": "off", "EDGE_CAP_BYTES": "80000000", "FORMATS_ENABLED": "32.1,17.2,18.18,18.36",
                    "PART_BYTES": "5242880", "HOST": "vaultbed.example", "GRAFTYARD_SITES": json.dumps(sites),
                    "GRAFTYARD_GENESIS": json.dumps(genesis), "LOGINS": "{}",
                    "GRAFTYARD_INSTALL": anchor["install"], "GRAFTYARD_CUSTOMER_KEY": anchor["customer_key"]},
           "durable_objects": {"bindings": [{"name": f"{n}_{t['id']}", "class_name": c, "script_name": t["script"]}
                                            for n, c in classes[:3] for t in sites]},
           "r2_buckets": buckets + [export]},
          open(f"{b}/edge/wrangler.json", "w"))
json.dump({"name": "vaultbed-vault", "main": f"{b}/vault/index.js", "compatibility_date": "2026-10-01",
           # F406: a purge erases after 120 s of 404 and more than 2 purges trip the brake (test-faults only).
           "vars": {"GRAFTYARD_URL": f"http://127.0.0.1:{port}", "PURGE_WINDOW_MS": "120000", "PURGE_BRAKE": "2"},
           "triggers": {"crons": ["* * * * *", "*/1 * * * *"]},
           "r2_buckets": [{"binding": "VAULT", "bucket_name": "vaultbed-vault"}]},
          open(f"{b}/vault/wrangler.json", "w"))
json.dump({"name": "vaultbed-front", "main": f"{b}/front.mjs", "compatibility_date": "2026-10-01",
           "services": [{"binding": "EDGE", "service": "vaultbed-edge"}, {"binding": "VAULT", "service": "vaultbed-vault"},
                        {"binding": "SITE", "service": "vaultbed-0"}],
           "r2_buckets": [{"binding": "SITE0", "bucket_name": "vaultbed-0"}, export,
                          {"binding": "VAULTB", "bucket_name": "vaultbed-vault"}]},
          open(f"{b}/front.json", "w"))
PY
# The token reaches the vault as its secret, as `graftyard vault init` writes it, and nowhere else.
printf 'EXPORT_TOKEN=%s\nSTATUS_TOKEN=vaultbed-status\n' "$(cat "$B/keys/export.token")" >"$B/vault/.dev.vars"
printf 'BED_TOKEN=vaultbed-bed\n' >"$B/edge/.dev.vars"
setsid "$W" dev --port $P -c "$B/front.json" -c "$B/edge/wrangler.json" -c "$B/vault/wrangler.json" -c "$B/site0.json" \
  -c "$B/site1.json" -c "$B/site2.json" --persist-to "$B/state" >"$B/dev.log" 2>&1 & DEV=$!
trap 's=$?; [ -n "${KEEP_LOG:-}" ] && cp "$B/dev.log" "$KEEP_LOG"; kill -- -$DEV 2>/dev/null; wait $DEV 2>/dev/null; rm -rf "$B"; exit $s' EXIT
for _ in $(seq 120); do grep -q "Ready on" "$B/dev.log" && break; sleep 1; done
F="http://127.0.0.1:$P"
u() { curl -s -m 120 "$@"; }
plant() { u -X POST --data-binary "@$1" "$F/_put?b=$2&key=$3${4:+&meta=$4}" -o /dev/null; }
read -r OBJ GOODK GOODM GOODMETA BADK BADM BADMETA CHAIN PUSHK PUSHM PUSHMETA < <(python3 - "$B/fx/plant.json" <<'PY'
import json, sys, urllib.parse
p = json.load(open(sys.argv[1]))
m = lambda x: urllib.parse.quote(json.dumps(x["meta"]))
print(p["object"], p["good"]["pack"], p["good"]["marker"], m(p["good"]), p["bad"]["pack"], p["bad"]["marker"], m(p["bad"]),
      p["chain"], p["pushed"]["pack"], p["pushed"]["marker"], m(p["pushed"]))
PY
)
: >"$B/empty"
plant "$B/fx/object.bin" EXPORT "$OBJ"
plant "$B/fx/good.pack" SITE0 "$GOODK"; plant "$B/empty" SITE0 "$GOODM" "$GOODMETA"
plant "$B/fx/bad.pack" SITE0 "$BADK"; plant "$B/empty" SITE0 "$BADM" "$BADMETA"
plant "$B/fx/pushed.pack" SITE0 "$PUSHK"; plant "$B/empty" SITE0 "$PUSHM" "$PUSHMETA"
ok=1
# The feed: a leader-led chain commits and reports; the cron's round writes its object.
d=$(u "$F/_site/drive?chain=repo:900001"); echo "drive: $d"
grep -q '"put":200' <<<"$d" || { echo "FAIL: the put failed"; ok=0; }
sleep 5; u "$F/_sitecron?cron=*/15+*+*+*+*" >/dev/null; sleep 5
# F342: the feed held from here, so the `Tokens` shard of the token's `jti`, whose group the edge creates at the vault's
# first request, is a chain the feed has not carried when the vault starts. (A driven `repo:` chain has no `RepoOwner`
# row, so the entries endpoint answers 404 for it.)
u "$F/_site/hold?hold=1" >/dev/null
check() { # $1: label; compares the vault's feed/ with the install's export/ and checks the planted chain's packs.
  python3 - "$B" "$1" "$(u "$F/_export")" "$(u "$F/_vault")" <<'PY'
import json, sys
b, label, exp, v = sys.argv[1], sys.argv[2], json.loads(sys.argv[3]), json.loads(sys.argv[4])
p = json.load(open(f"{b}/fx/plant.json"))
keys = {o["key"]: o for o in v["objects"]}
ok = True
def check(cond, what):
    global ok
    print(f"{label}: " + ("ok   " if cond else "FAIL ") + what)
    ok &= bool(cond)
feed = {"export/" + k[len("feed/"):]: o["sha256"] for k, o in keys.items() if k.startswith("feed/")}
check(len(exp) >= 2 and feed == {o["key"]: o["sha256"] for o in exp},
      f"every export/ object ({len(exp)}) is under feed/, byte for byte ({len(feed)})")
check(keys.get(p["good"]["pack"], {}).get("sha256") == p["good"]["meta"]["checksum"],
      "the good pack is stored with the entry's SHA-256, through two upload parts")
check(p["bad"]["pack"] not in keys, "the bad pack is never stored")
st = v.get("state") or {}
check(st.get("missed") == 1, f"one copy counted missed (got {st.get('missed')})")
cur = st.get("feed", {}).get("cursors", {})
check(cur.get(p["chain"]) == p["index"] and cur.get("repo:900001", 0) >= 2, f"cursors {cur}")
if label == "pass1":
    # F232: the month-old GC run's replaced packs are candidates past their keep, each probed in this pass. The one it
    # consumed answers 404, so its gone clock starts; the pushed one it covered is still served, so its clock waits.
    gc = st.get("gc", {})
    gone, pushed = gc.get(p["gone"], {}), gc.get(p["pushed"]["pack"], {})
    check(gone.get("probed") and gone.get("gone") == gone.get("probed") and pushed.get("probed") and
          pushed.get("gone") is None and keys.get(p["pushed"]["pack"], {}).get("sha256") == p["pushed"]["sha256"],
          f"F232: the GC run's consumed pack probed gone ({gone}), its covered push probed served ({pushed})")
check(all(k.startswith(("feed/", "entries/", "snapshot/", "pack/", "state/")) for k in keys),
      "every key is under a locked prefix or state/")
open(f"{b}/vault-{label}.json", "w").write(json.dumps(v))
sys.exit(0 if ok else 1)
PY
}
r=$(u "$F/_cron"); echo "vault cron 1: $r"
# The walk of the chain list and its fills: more invocations if the first one's budget ran out.
for _ in 1 2 3 4 5; do
  u "$F/_vault" | python3 -c 'import json,sys; s=json.load(sys.stdin)["state"] or {}; sys.exit(0 if "walk" in s or s.get("backfill") else 1)' \
    || break
  u "$F/_cron" >/dev/null
done
check pass1 || ok=0
# F342: the chain list, every page under the token: the chains, or the status of the first page refused.
chains() {
  python3 - "$F" "$B/keys/export.token" <<'PY'
import json, sys, urllib.error, urllib.request
front, token = sys.argv[1], open(sys.argv[2]).read().strip()
out, slot = [], 0
while True:
    req = urllib.request.Request(f"{front}/api/graftyard/v1/export/chains?slot={slot}",
                                 headers={"authorization": f"Bearer {token}", "user-agent": "graftyard-vaultbed"})
    try:
        r = urllib.request.urlopen(req, timeout=60)
    except urllib.error.HTTPError as e:
        print(json.dumps({"status": e.code})); sys.exit(0)
    b, i = r.read(), 0
    while i < len(b):
        n = int.from_bytes(b[i:i + 4], "big"); out.append(b[i + 4:i + 4 + n].decode()); i += 4 + n + 32
    if not r.headers.get("link"):
        break
    slot += 1
print(json.dumps({"status": 200, "chains": out, "pages": slot + 1}))
PY
}
listed=$(chains); echo "chains: $listed"
python3 - "$listed" "$(u "$F/_vault")" "$B/filled.json" <<'PY' || ok=0
import json, sys
l, v = json.loads(sys.argv[1]), json.loads(sys.argv[2])
st, keys = v.get("state") or {}, [o["key"] for o in v["objects"]]
cur, open_, done = st.get("feed", {}).get("cursors", {}), st.get("backfill", {}), st.get("listed", {})
chains = l.get("chains", [])
unheld = [c for c in chains if c not in cur and c not in open_ and c not in done]
filled = [c for c, n in done.items() if n > 1 and any(k.startswith(f"entries/{c}/{1:020}-") for k in keys)]
good = l["status"] == 200 and l.get("pages") == 192 and "repo:900001" in chains and not unheld
good = good and any(c.startswith("tokens:") and c not in cur for c in filled)
open(sys.argv[3], "w").write(json.dumps(filled))
print("chains: " + ("ok   " if good else "FAIL ") + f"{len(chains)} listed over {l.get('pages')} pages, unheld {unheld}, "
      f"filled from 1 by the walk {filled} (to {[done[c] - 1 for c in filled]}), open {open_}")
sys.exit(0 if good else 1)
PY
u "$F/_site/hold?hold=0" >/dev/null
# The status graft-ops reads: only with the token, and the invocation's totals.
status() { # $1: label; $2: the Python test of the parsed status.
  python3 - "$1" "$2" "$(u "$F/_status?token=vaultbed-status")" "$(u "$F/_status?token=wrong")" "$(u "$F/_status")" <<'PY'
import json, sys, time
label, test, good, wrong, none = sys.argv[1], sys.argv[2], *(json.loads(a) for a in sys.argv[3:])
s = json.loads(good["body"]) if good["status"] == 200 else {}
ok = wrong["status"] == 404 and none["status"] == 404 and good["status"] == 200 and abs(time.time() * 1000 - s["at"]) < 120_000 \
    and eval(test, {"s": s})
print(f"status {label}: " + ("ok   " if ok else "FAIL ") + f"{good} wrong {wrong['status']} none {none['status']}")
sys.exit(0 if ok else 1)
PY
}
status pass1 's["missed"] == 1 and s["undecoded"] == 0 and "error" not in s and s["lag_ms"] is not None and "behind_ms" not in s and abs(s.get("copy_at", 0) - s["at"]) < 120_000 and "copy_error" not in s' || ok=0
# The copies ran in their own invocation: `state/copy` holds no lease and nothing left to resume, and the feed's state
# holds no lease and no copy owed. A cron that is neither the feed's nor the copies' is logged and moves nothing.
python3 - "$(u "$F/_vault")" <<'PY' || ok=0
import json, sys
v = json.loads(sys.argv[1])
c, st = v.get("copy") or {}, v.get("state") or {}
good = v.get("copy") is not None and "lease" not in c and not c.get("copying") and not st.get("copies") \
    and "lease" not in st
print("copy: " + ("ok   " if good else "FAIL ") + f"state/copy {c}, owed {len(st.get('copies', []))}")
sys.exit(0 if good else 1)
PY
states() { u "$F/_vault" | python3 -c 'import json,sys; v=json.load(sys.stdin); print(json.dumps([v["state"], v["copy"]]))'; }
before=$(states); r=$(u "$F/_cron?cron=0+0+1+1+*"); after=$(states); echo "vault cron other: $r"
grep -q "neither the feed's nor the copies'" "$B/dev.log" && [ "$before" = "$after" ] \
  || { echo "FAIL: a third cron moved the vault or went unlogged"; ok=0; }
# A later commit: the next round's object reaches the vault on its next pass. A round that carries the `Tokens` shard
# from 1 carries what the walk's fill already holds: the vault takes the object and fills nothing more of that chain.
d=$(u "$F/_site/drive?chain=repo:900002"); sleep 5; u "$F/_sitecron?cron=*/15+*+*+*+*" >/dev/null; sleep 5
r=$(u "$F/_cron"); echo "vault cron 2: $r"
check pass2 || ok=0
python3 - "$(u "$F/_vault")" "$B/filled.json" <<'PY' || ok=0
import json, sys
v, filled = json.loads(sys.argv[1]), json.load(open(sys.argv[2]))
st = v["state"]
fills = {c: [o["key"] for o in v["objects"] if o["key"].startswith(f"entries/{c}/")] for c in filled}
cur = {c: st["feed"]["cursors"].get(c) for c in filled}
good = bool(filled) and all(len(f) == 1 for f in fills.values()) and not st.get("backfill")
print("after: " + ("ok   " if good else "FAIL ") + f"one fill each, none again {fills}, feed cursors {cur}")
sys.exit(0 if good else 1)
PY
# A pass from an older state (none): it writes every object again, each create-only put is refused, and the pass
# takes the same objects as stored and moves on. Local R2 has no locks, so the refusal here is the precondition's; the
# hosted row repeats this under the lock, where it is a 409. Every stored object carries its SHA-256 as metadata. The
# bad pack is owed again once its record is gone, so it is fetched and counted missed again; it is still not stored.
u "$F/_dropstate" >/dev/null
r=$(u "$F/_cron"); echo "vault cron rerun: $r"
u "$F/_vault" >"$B/vault-rerun.json"
python3 - "$B/vault-pass2.json" "$B/vault-rerun.json" "$F" <<'PY' || ok=0
import json, sys, urllib.parse, urllib.request
a, b, front = json.load(open(sys.argv[1])), json.load(open(sys.argv[2])), sys.argv[3]
was = {o["key"]: o["sha256"] for o in a["objects"] if not o["key"].startswith("state/")}
now = {o["key"]: o["sha256"] for o in b["objects"] if not o["key"].startswith("state/")}
same = was == now and b["state"] is not None and b["state"]["feed"] == a["state"]["feed"]
meta = [json.load(urllib.request.urlopen(f"{front}/_meta?key={urllib.parse.quote(k)}")) for k in was]
tagged = all(m and m["sha256"] == was[k] for k, m in zip(was, meta))
print("rerun: " + ("ok   " if same and tagged else "FAIL ") + f"a pass from no state stored nothing new ({len(now)} objects) and every object carries its sha256 ({tagged})")
sys.exit(0 if same and tagged else 1)
PY
grep -q "holds another object\|vault pass failed" "$B/dev.log" && { echo "FAIL: the rerun pass failed"; ok=0; }
# F406: real account purges through the install's members, erased by the vault, then the brake and its release.
# A site admin's early delete (`DELETE /api/graftyard/v1/admin/accounts/{login}` with `{"early": true}`) of a seeded
# account: the account's `Authz` leader purges it (`GRAFTYARD_PURGE=1`), its `Identity` and `Authz` chains end with
# `Purged` and their members retire, so the export answers 404 for both. The vault erases each chain once that 404 has
# held `PURGE_WINDOW_MS` (120 s here, 35 days on a product vault). Two more accounts deleted together are four purges,
# past `PURGE_BRAKE` (2): the vault brakes, erases neither past the window, and pages it in `/status`, until
# `graftyard vault purge --release-brake`, through the front's stand-in for the Cloudflare API, writes the release.
GONES=3 node "$root/tests/lifeboatbed/seed.mjs" purge "$F" vaultbed-bed "$B/keys" || { echo "FAIL: the purge seed"; ok=0; }
ADMIN_PAT=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["pat"])' "$B/keys/purge.json")
GONE_IDS=($(python3 -c 'import json,sys; print(*(g["id"] for g in json.load(open(sys.argv[1]))["gones"]))' "$B/keys/purge.json"))
GONE_LOGINS=($(python3 -c 'import json,sys; print(*(g["login"] for g in json.load(open(sys.argv[1]))["gones"]))' "$B/keys/purge.json"))
vwait() { # $1: a Python test of `st` (state/vault) and `keys` (the vault's keys); $2: seconds
  local t0=$SECONDS
  while [ $((SECONDS - t0)) -lt "$2" ]; do
    u "$F/_sitecron?cron=*/15+*+*+*+*" >/dev/null; u "$F/_cron" >/dev/null
    u "$F/_vault" | python3 -c "import json,sys; v=json.load(sys.stdin); st=v['state'] or {}; keys=[o['key'] for o in v['objects']]; sys.exit(0 if ($1) else 1)" && return 0
    sleep 3
  done
  return 1
}
both() { echo "'identity:$1' in st.get('$2', {}) and 'authz:$1' in st.get('$2', {})"; }
held() { echo "not any(k.startswith(('entries/identity:$1/', 'entries/authz:$1/', 'snapshot/identity:$1/', 'snapshot/authz:$1/')) for k in keys)"; }
del() { u -o "$B/del.body" -w '%{http_code}' -X DELETE -H 'host: vaultbed.example' -H "authorization: token $ADMIN_PAT" \
  -H 'user-agent: graftyard-vaultbed' "$F/api/graftyard/v1/admin/accounts/$1" -d '{"reason": "vaultbed purge", "early": true}'; }
G1=${GONE_IDS[0]}
vwait "'identity:$G1' in st['feed']['cursors'] and 'authz:$G1' in st['feed']['cursors']" 240 \
  && echo "purge: ok   the vault holds identity:$G1 and authz:$G1" || { echo "purge: FAIL the account's chains never reached the vault"; ok=0; }
c=$(del "${GONE_LOGINS[0]}"); [ "$c" = 204 ] || { echo "purge: FAIL the early delete answered $c: $(head -c 300 "$B/del.body")"; ok=0; }
if vwait "($(both "$G1" purges)) and all(st['purges'][c]['gc'].get('gone') for c in ('identity:$G1', 'authz:$G1'))" 600; then
  echo "purge: ok   both chains' Purged markers trusted and the export's 404 clock running"
else echo "purge: FAIL no trusted purge with a 404: $(grep "purge authz:$G1" "$B/dev.log" | tail -2)"; ok=0; fi
if vwait "($(both "$G1" erased)) and not st.get('purges') and $(held "$G1")" 300; then
  echo "purge: ok   identity:$G1 and authz:$G1 erased after the window, no entries/ or snapshot/ object left"
else echo "purge: FAIL not erased: $(u "$F/_vault" | python3 -c 'import json,sys; s=json.load(sys.stdin)["state"]; print(s.get("purges"), s.get("erased"))')"; ok=0; fi
for k in 1 2; do
  c=$(del "${GONE_LOGINS[$k]}"); [ "$c" = 204 ] || { echo "purge: FAIL the early delete answered $c"; ok=0; }
done
if vwait "st.get('brake') and st['brake']['purges'] >= 3" 600; then echo "purge: ok   the purges past PURGE_BRAKE trip the brake"
else echo "purge: FAIL no brake: $(u "$F/_vault" | python3 -c 'import json,sys; s=json.load(sys.stdin)["state"]; print(s.get("brake"), list(s.get("purges", {})))')"; ok=0; fi
G2=${GONE_IDS[1]}; G3=${GONE_IDS[2]}
paused="($(both "$G2" purges)) and ($(both "$G3" purges)) and st.get('brake') and not st.get('brake_released')"
# Past the window and then some, nothing of the four is erased.
sleep 130; vwait "$paused and all(st['purges'][c]['gc'].get('gone') for c in st['purges'])" 30 \
  && echo "purge: ok   the brake holds all four past the window, their 404 clocks run out" \
  || { echo "purge: FAIL the brake let a purge through: $(u "$F/_vault" | python3 -c 'import json,sys; s=json.load(sys.stdin)["state"]; print(s.get("brake"), s.get("erased"))')"; ok=0; }
status braked 's["purges"]["brake"] >= 3 and s["purges"]["pending"] == 4' || ok=0
rel=$(CLOUDFLARE_VAULT_API_TOKEN=vaultbed-cf GRAFTYARD_CF_API="$F/_cf" cargo run -q -p graftyard -- --config "$B/install.toml" \
  vault purge --account bed --bucket vaultbed-vault --release-brake 2>&1); echo "release: $rel"
if vwait "not st.get('brake') and st.get('brake_released') and ($(both "$G2" erased)) and ($(both "$G3" erased)) and $(held "$G2") and $(held "$G3")" 400; then
  echo "purge: ok   released by the CLI, each paused purge erased a window after the release"
else echo "purge: FAIL after the release: $(u "$F/_vault" | python3 -c 'import json,sys; s=json.load(sys.stdin)["state"]; print(s.get("brake"), list(s.get("purges", {})), list(s.get("erased", {})))')"; ok=0; fi
status released '"brake" not in s["purges"] and s["purges"]["pending"] == 0 and s["purges"]["unverified"] == 0' || ok=0
u "$F/_vault" >"$B/vault-rerun.json"
# Revocation: the token revokes itself through the edge; after READ_CACHE the vault's pass is refused, names the 401,
# and stores nothing more, though a new object waits in the feed.
rv=$(u -o /dev/null -w '%{http_code}' -X DELETE -H "authorization: Bearer $(cat "$B/keys/export.token")" \
  -H 'user-agent: graftyard-vaultbed' "$F/api/graftyard/v1/export/token"); echo "revoke: $rv"
[ "$rv" = 204 ] || { echo "FAIL: DELETE export/token answered $rv"; ok=0; }
d=$(u "$F/_site/drive?chain=repo:900003"); sleep 5; u "$F/_sitecron?cron=*/15+*+*+*+*" >/dev/null; sleep 6
r=$(u "$F/_cron"); echo "vault cron 3: $r"
grep -q "vault pass failed: .*401" "$B/dev.log" || { echo "FAIL: no pass refused with the 401 named"; ok=0; }
l=$(chains); echo "chains revoked: $l"
[ "$l" = '{"status": 401}' ] || { echo "FAIL: export/chains answered a revoked token"; ok=0; }
status revoked '"401" in s.get("error", "")' || ok=0
python3 - "$B/vault-rerun.json" "$(u "$F/_vault")" "$(u "$F/_export")" <<'PY' || ok=0
import json, sys
a, b, exp = json.load(open(sys.argv[1])), json.loads(sys.argv[2]), json.loads(sys.argv[3])
same = [o["key"] for o in a["objects"]] == [o["key"] for o in b["objects"]] and a["state"] == b["state"]
waiting = len(exp) > sum(1 for o in a["objects"] if o["key"].startswith("feed/"))
print("revoked: " + ("ok   " if same and waiting else "FAIL ") + f"nothing stored and the state unmoved, with a new object waiting ({waiting})")
sys.exit(0 if same and waiting else 1)
PY
grep -E "vault pass|vault: " "$B/dev.log" | sed 's/^/log: /' | head -8
n=$(grep -c 'out of bounds\|RuntimeError' "$B/dev.log"); echo "wasm traps: $n"; [ "$n" = 0 ] || ok=0
[ $ok = 1 ] && echo PASS || { echo FAIL; exit 1; }
