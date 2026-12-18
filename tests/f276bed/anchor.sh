#!/usr/bin/env bash
# The F276 bed under a real trust anchor, for BF-63's local run (`BF63.md`): no `GRAFTYARD_GENESIS` stand-in, so every
# system record comes from a `Release` group this run's customer key made, as on a hosted install. In local workerd
# (wrangler dev) on the site's, the edge's and graft-ops' own builds (test-faults):
#   - three site scripts (`site.mjs`, PING_MS 40 so a join's round trips pass MIN_PAIR_RTT, as tests/sourcebed), each
#     serving its `GitShard`s from a local `shard-server` through the test-faults `SHARD_URL` seam (tests/capbed), since
#     a reset's walk is the network shard's `/reach`;
#   - the edge, with this install's anchor; `FORMATS_ENABLED` is tests/m7/wp4/formats.txt plus 32.64, 32.65 and 32.66;
#   - `graft-ops` (workers/ops), its `EXECUTOR_KEY` and `DEPLOY_TOKEN` in wrangler's local Secrets Store, run once per
#     `GET /ops` on the front, which calls its scheduled handler as a Cron Trigger would;
#   - `front.mjs`, the one address of the install.
# Then, through the CLI and the edge's `POST /api/graftyard/v1/release/entries`: the genesis (`graftyard genesis`,
# `sign`, `release post`), a `Keys` naming an executor and a drain key the bed holds, a `ReleaseUploaded` whose release
# reads 32.64 to 32.66, that release's `SiteRelease` for each site, and `FormatsEnable 32.66` (customer and release
# keys). Then `seed.mjs` (owner `cw`, repository `cw/r`, a PAT), a git advertisement that makes the repository's group,
# and `seedrows.mjs` to TARGET bytes (default 5 MB). The bed stays up; `bf63.mjs` drives BF-63's steps against it.
#   B=<dir on disk> bash tests/f276bed/anchor.sh
#   bash tests/f276bed/anchor.sh stop      # stops the bed in $B
# Needs worker-build, cargo, go, openssl, python3 and tests/m0's wrangler. Run from the repository root.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../.." && pwd)
P=${P:-8811}; SP=${SP:-8850}; W=${WRANGLER:-$root/tests/m0/node_modules/.bin/wrangler}; B=${B:?set B to a directory on disk}
# `restart`: wrangler dev killed and launched again on the same persisted state, as a hosted isolate recycle (BF-89's
# `room`, ROOM_RESTART): every isolate's memory is gone, every object's storage kept. dev.log is appended to.
if [ "${1:-}" = restart ]; then
  [ -f "$B/dev.pid" ] && kill -- -"$(cat "$B/dev.pid")" 2>/dev/null; sleep 3
  n=$(grep -c "Ready on" "$B/dev.log")
  cd "$B" && { setsid "$W" dev --port $P -c w-front.json -c w-edge.json -c w-site0.json -c w-site1.json -c w-site2.json \
    -c w-ops.json --persist-to "$B/state" >>"$B/dev.log" 2>&1 & echo $! >"$B/dev.pid"; }
  for _ in $(seq 120); do [ "$(grep -c "Ready on" "$B/dev.log")" -gt "$n" ] && echo "restarted" && exit 0; sleep 1; done
  echo "no Ready after the restart"; exit 1
fi
if [ "${1:-}" = stop ]; then
  [ -f "$B/dev.pid" ] && kill -- -"$(cat "$B/dev.pid")" 2>/dev/null
  [ -f "$B/shard.pids" ] && kill $(cat "$B/shard.pids") 2>/dev/null
  rm -f "$B/dev.pid" "$B/shard.pids"; echo "stopped"; exit 0
fi
[ -x "$W" ] || { echo "no wrangler at $W"; exit 1; }
mkdir -p "$B/k"; chmod 700 "$B/k"
cp "$here/site.mjs" "$here/front.mjs" "$here/seed.mjs" "$here/seedrows.mjs" "$B/"
for w in site edge ops; do
  if [ ! -f "$B/$w/index.js" ]; then
    (cd "$root/workers/$w" && worker-build --release --out-dir "$B/$w" --features test-faults) >"$B/$w.log" 2>&1 \
      || { tail -20 "$B/$w.log"; exit 1; }
  fi
done
ln -sfn "$B/site" "$B/out"
[ -x "$B/shard-server" ] || (cd "$root/containers/git/server" && go build -o "$B/shard-server" .) || exit 1
G() { (cd "$root" && cargo run -q -p graftyard -- --config "$B/k/install.toml" "$@"); }
K=$B/k
key() { openssl genpkey -algorithm ed25519 -out "$K/$1.key" 2>/dev/null && openssl pkey -in "$K/$1.key" -pubout -out "$K/$1.pub" 2>/dev/null; }
seed() { python3 -c 'import os; print(os.urandom(32).hex())' >"$K/$1.seed"; chmod 600 "$K/$1.seed"; }
pub() { python3 - "$K/$1.seed" <<'EOF'
import sys
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from cryptography.hazmat.primitives import serialization
k = Ed25519PrivateKey.from_private_bytes(bytes.fromhex(open(sys.argv[1]).read().strip()))
print(k.public_key().public_bytes(serialization.Encoding.Raw, serialization.PublicFormat.Raw).hex())
EOF
}
rm -rf "$B/state" "$B"/data? "$B"/seedrows.? "$B"/bf63.* "$K"/*; : >"$B/dev.log"
key customer; key release; seed executor; seed drain
G init --account bed --zone f276.example --customer-key "$K/customer.pub" >/dev/null || exit 1
# The three sites and their round trips, as `sites add` records them, then every script's config under the anchor.
python3 - "$B" "$root" "$SP" <<'PY'
import json, os, re, sys
b, root, sp = sys.argv[1], sys.argv[2], int(sys.argv[3])
bf89 = os.environ.get("BF89") == "1"
b028 = os.environ.get("B028") == "1"
toml = "".join(l + "\n" for l in open(f"{b}/k/install.toml").read().splitlines() if l not in ("sites = []", "rtt = []"))
sites = json.load(open(f"{root}/tests/m3/finish/sites4.json"))[:3]
for s in sites:
    s["script"], s["bucket"] = f"f276-site-{s['id']}", f"f276-packs-{s['id']}"
    toml += f'\n[[sites]]\nid = {s["id"]}\nscript = "{s["script"]}"\naccount = "bed"\nregion = "{s["region"]}"\n'
    toml += f'bucket = "{s["bucket"]}"\nspare = false\n\n[sites.link.binding]\nmember_class = "Member"\n'
for a, p, ms in [(0, 1, 90), (0, 2, 180), (1, 2, 170)]:
    toml += f"\n[[rtt]]\nfrom = {a}\npeer = {p}\nmedian_ms = {ms}\nat = 1\n"
open(f"{b}/k/install.toml", "w").write(toml)
anchor = {k: re.search(rf'^{k}\s*=\s*"([^"]*)"', toml, re.M).group(1) for k in ("install", "customer_key")}
trust = {"GRAFTYARD_INSTALL": anchor["install"], "GRAFTYARD_CUSTOMER_KEY": anchor["customer_key"]}
classes = [("MEMBER", "Member"), ("REGISTRY", "Registry"), ("SHARD", "GitShard"), ("HOOKSEQ", "HookSequencer"),
           ("SEARCH", "SearchShard"), ("INBOX", "Inbox"), ("LOGRELAY", "LogRelay"), ("BROKER", "RunnerBroker")]
buckets = [{"binding": f"BUCKET_{t['id']}", "bucket_name": t["bucket"]} for t in sites]
for s in sites:
    me = s["id"]
    json.dump({
        "name": s["script"], "main": f"{b}/site.mjs", "compatibility_date": "2026-10-01",
        # GRAFTYARD_GC and GRAFTYARD_ROLLUP: a reset's targets come from `ref_log`, which only a chain whose GC
        # recorded `Start` keeps (`graftyard_git::repair::targets_at`, `NoLog` otherwise); no expiry is switched on.
        "vars": {"SITE_ID": str(me), "GRAFTYARD_SITES": json.dumps(sites), "CALL_MS": "0", "PING_MS": "40",
                 "SHARD_URL": f"http://127.0.0.1:{sp + me}", "GRAFTYARD_GC": "1", "GRAFTYARD_ROLLUP": "1",
                 # BF89=1, BF-89's driver (tests/m7/wp17): search after a reset (`GRAFTYARD_ACTIVITY`), and the split's
                 # kept rows. Off otherwise: tests/f337bed needs ACTIVITY unset, so its switch turns on through the view.
                 **({"GRAFTYARD_ACTIVITY": "1", "GRAFTYARD_SPLIT_KEEP": "1"} if bf89 else {}),
                 # B028=1, B0-28's bed run (`b028.mjs`): GC expires, and a chain with GC on archives at its cruft keep
                 # with its inline packs under their own keys (`GRAFTYARD_INLINE_GC`, the design's GC-on retention).
                 **({"GRAFTYARD_GC_EXPIRE": "1", "GRAFTYARD_INLINE_GC": "1"} if b028 else {}), **trust},
        "durable_objects": {"bindings": [
            {"name": f"{n}_{t['id']}", "class_name": c, **({} if t["id"] == me else {"script_name": t["script"]})}
            for n, c in classes for t in sites]},
        "r2_buckets": buckets,
        # The script's own `SITE` binding, as `workers/site/deploy.mjs` gives a site past its first deploy: a promotion
        # runs in its own invocation through it (`crate::archive::in_band`), and without it no range promotes or archives.
        "services": [{"binding": "SITE", "service": s["script"]}],
        "migrations": [{"tag": "v1", "new_sqlite_classes": [c for _, c in classes]}],
    }, open(f"{b}/w-site{me}.json", "w"))
# As the hosted row's edge day: tests/m7/wp4/formats.txt plus 32.64 and the reset's 32.66 (and 32.65, the restore's).
# B028=1 adds 32.53, GC's push guard, so every push carries `walked` once GC expires (an expiring `Collect` refuses one
# without it).
formats = ",".join(open(f"{root}/tests/m7/wp4/formats.txt").read().split() + ["32.64", "32.65", "32.66"]
                   + (["32.53"] if b028 else []))
json.dump({
    "name": "f276-edge", "main": f"{b}/edge/index.js", "compatibility_date": "2026-10-01",
    "vars": {"PLAN": "pro", "SSH_OPTION": "off", "EDGE_CAP_BYTES": "80000000", "FORMATS_ENABLED": formats,
             "PART_BYTES": "5242880", "HOST": "f276.example", "GRAFTYARD_SITES": json.dumps(sites), "LOGINS": "{}", **trust},
    "durable_objects": {"bindings": [{"name": f"{n}_{t['id']}", "class_name": c, "script_name": t["script"]}
                                     for n, c in classes for t in sites]},
    "r2_buckets": buckets,
}, open(f"{b}/w-edge.json", "w"))
# graft-ops as workers/ops/deploy.mjs binds the install's: the members and registries, the anchor, its two secrets.
json.dump({
    "name": "f276-ops", "main": f"{b}/ops/index.js", "compatibility_date": "2026-10-01",
    "vars": {"GRAFTYARD_SITES": json.dumps(sites), "CF_ACCOUNT": "bed", "OPS_SCRIPTS": "{}", **trust},
    "durable_objects": {"bindings": [{"name": f"{n}_{t['id']}", "class_name": c, "script_name": t["script"]}
                                     for n, c in classes[:2] for t in sites]},
    "secrets_store_secrets": [{"binding": "EXECUTOR_KEY", "store_id": "f276ops", "secret_name": "executor"},
                              {"binding": "DEPLOY_TOKEN", "store_id": "f276ops", "secret_name": "deploy"}],
}, open(f"{b}/w-ops.json", "w"))
json.dump({"name": "f276-front", "main": f"{b}/front.mjs", "compatibility_date": "2026-10-01",
           "compatibility_flags": ["service_binding_extra_handlers"], "vars": {"HOST": "f276.example"},
           "services": [{"binding": "SITE0", "service": "f276-site-0"}, {"binding": "EDGE", "service": "f276-edge"},
                        {"binding": "OPS", "service": "f276-ops"}]},
          open(f"{b}/w-front.json", "w"))
open(f"{b}/.dev.vars", "w").write("BED_TOKEN=f276-bed\n")
PY
# graft-ops' secrets, piped so no value reaches argv: the executor seed the `Keys` entry names, and a deploy token the
# bed never uses (no release is uploaded through the Cloudflare API here).
(cd "$B" && "$W" secrets-store secret create f276ops --name executor --scopes workers --persist-to "$B/state" -c w-ops.json \
  <"$K/executor.seed" >"$B/secret.log" 2>&1 && printf 'unused\n' | "$W" secrets-store secret create f276ops --name deploy \
  --scopes workers --persist-to "$B/state" -c w-ops.json >>"$B/secret.log" 2>&1) || { tail -5 "$B/secret.log"; exit 1; }
: >"$B/shard.pids"
for s in 0 1 2; do
  mkdir -p "$B/data$s"
  GRAFT_DATA="$B/data$s" GRAFT_LISTEN="127.0.0.1:$((SP + s))" setsid "$B/shard-server" >"$B/shard$s.log" 2>&1 &
  echo $! >>"$B/shard.pids"
done
cd "$B" && { setsid "$W" dev --port $P -c w-front.json -c w-edge.json -c w-site0.json -c w-site1.json -c w-site2.json \
  -c w-ops.json --persist-to "$B/state" >"$B/dev.log" 2>&1 & echo $! >"$B/dev.pid"; cd "$root"; }
for _ in $(seq 120); do grep -q "Ready on" "$B/dev.log" && break; sleep 1; done
grep -q "Ready on" "$B/dev.log" || { tail -30 "$B/dev.log"; exit 1; }
F=http://127.0.0.1:$P
field() { python3 -c 'import json,sys; print(json.loads(sys.argv[1]).get(sys.argv[2]) or "")' "$1" "$2"; }
must201() { echo "$2: $1"; echo "$1" | grep -q '"status": *201' || { echo "FAIL: $2 did not commit"; exit 1; }; }

echo "== the Release group"
G genesis --out "$K/genesis.unsigned" --release-key "$K/release.pub" --offline-keys >/dev/null || exit 1
G sign "$K/genesis.unsigned" --out "$K/genesis.signed" --key "$K/customer.key" >/dev/null || exit 1
a=$(G release post "$K/genesis.signed" --edge "$F"); must201 "$a" genesis; PREV=$(field "$a" digest)
python3 - "$K/install.toml" "$(sha256sum "$K/genesis.signed" | cut -c1-64)" <<'PY'
import sys
p, d = sys.argv[1], sys.argv[2]
t = open(p).read()
i = t.index("\n[[sites]]")
open(p, "w").write(t[:i] + f'\ngenesis = "{d}"\n' + t[i:])
PY
entry() { # $1 spec, $2 name, $3 signing key, then `release entry`'s extra flags
  echo "$1" >"$K/$2.json"
  G release entry "$K/$2.json" --out "$K/$2.unsigned" --prev "$PREV" "${@:4}" >/dev/null \
    && G sign "$K/$2.unsigned" --out "$K/$2.signed" --key "$3" >/dev/null || exit 1
  a=$(G release post "$K/$2.signed" --edge "$F"); must201 "$a" "$2"; PREV=$(field "$a" digest)
}
# BF89_ANCHOR=run.sh: the hosted chain's own `anchor` step (tests/m7/wp17/run.sh) posts the entries below, at $0, so
# its helper is proved before a paid start. It starts from no recorded prev, as on a hosted install.
if [ "${BF89_ANCHOR:-}" = run.sh ]; then
  mkdir -p "$B/m7q/row" && cp "$K"/{customer.key,release.key,executor.seed,drain.seed,genesis.signed,install.toml} "$B/m7q/" &&
    K=$B/m7q L=$B/m7q-cache BED_EDGE=$F bash "$here/../m7/wp17/run.sh" anchor || exit 1
else
entry "{\"Keys\": {\"executor\": \"$(pub executor)\", \"drain\": \"$(pub drain)\"}}" keys1 "$K/customer.key" --keys "$K/genesis.signed"
# A release whose formats file reads 32.64 to 32.66, which every site reports (`SiteRelease`), so `FormatsEnable 32.66`
# passes SHARED rule 3. Its record is signed by the release key, as `check_upload` checks.
READS='["32.64", "32.65", "32.66"]'
python3 - "$K" "$READS" <<'PY'
import hashlib, json, sys
k, reads = sys.argv[1], json.loads(sys.argv[2])
text = "".join(f"{f}\n" for f in reads)
rec = {"label": "f276bed", "files": [{"name": "formats.txt", "sha256": hashlib.sha256(text.encode()).hexdigest()}]}
open(f"{k}/release.json", "wb").write(json.dumps(rec, sort_keys=True).encode())
PY
openssl pkeyutl -sign -rawin -inkey "$K/release.key" -in "$K/release.json" -out "$K/release.sig" || exit 1
REL=$(sha256sum "$K/release.json" | cut -c1-64)
entry "{\"ReleaseUploaded\": {\"record\": \"$K/release.json\", \"record_sig\": \"$(od -An -tx1 -v "$K/release.sig" | tr -d ' \n')\",
  \"versions\": [[\"Edge\", \"00000000-0000-4000-8000-0000000002f6\"]], \"reads\": $READS}}" upload "$K/executor.seed"
for s in 0 1 2; do entry "{\"SiteRelease\": {\"site\": $s, \"release\": \"$REL\"}}" "site$s" "$K/executor.seed"; done
# 32.65 too: `graft-ops` asks no repository to restore before it (`graftyard_release::ops::restores_due`, BF-89).
entry "{\"FormatsEnable\": {\"format\": \"32.65\", \"release_key\": \"$K/release.key\"}}" enable65 "$K/customer.key"
entry "{\"FormatsEnable\": {\"format\": \"32.66\", \"release_key\": \"$K/release.key\"}}" enable66 "$K/customer.key"
fi

echo "== seed"
node "$B/seed.mjs" "$F" f276-bed "$B" || { tail -30 "$B/dev.log"; exit 1; }
ID=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["id"])' "$B/seed.json")
curl -s -o /dev/null -w "advertisement %{http_code}\n" -K <(printf 'user = "x:%s"\n' "$(cat "$B/pat")") \
  "$F/cw/r.git/info/refs?service=git-upload-pack"
# BF89=1: BF-89's `hook` step before the seed rows (the repository made public, which commits its `Settings`, and the
# push hook): past ROWS_BYTES_MAX both routes read whole tiers and answer 503 (F310's class).
if [ "${BF89:-}" = 1 ]; then
  rm -f "$B"/bf89.* "$B"/.bf89.pat; BED="$B" node "$here/../m7/wp17/bf89.mjs" "$F" hook || exit 1
fi
# TARGET=0 seeds no rows (tests/f337bed).
[ "${TARGET:-5000000}" = 0 ] || (cd "$B" && node seedrows.mjs "$F" "repo:$ID" "${TARGET:-5000000}") || exit 1
echo "bed up on $P in $B: repo:$ID (cw/r); stop with B=$B bash tests/f276bed/anchor.sh stop"
