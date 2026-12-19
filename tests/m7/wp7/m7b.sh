#!/usr/bin/env bash
# BM-7's lifeboat-export restore into a new install (`tests/m7/results/m7-wp7-lifeboat-restore-plan.md`), one step per
# call, each logged with a UTC time on every line under $L, as `m7t.sh` ran the vault row. The source is graft-m7t's
# (precreated, feed on), the lifeboat runs in this orb as `tests/m6/hosted/bm6-lifeboat.sh` ran BM-6's (orb services,
# a local CA, an R2 read token on the source's export bucket), and the destination restores from the lifeboat's export
# on disk with `restore apply --dir`. No SSH front (F309), no vault account.
#   bash tests/m7/wp7/m7b.sh <step>
# Steps, in order: build, push, src, src-install, boat (token, init, bundle), up, caught, seed-a, cutoff, seed-b,
# caught-b, loss (block, stop, cursor, source teardown), export (E0 to E1), s3, dst (T0 to T3), apply (T4 to T7),
# check (T8), spend, down. Needs the install account's token, the release key pair in $K/release.{key,pub}, $IMG (the
# digest-pinned git shard image), $L/formats.txt (the edge's FORMATS_ENABLED, as `m7t.sh` took it), and $LB (the
# lifeboat builds: site/ edge/ lifeboat/ graft-blob, which `build` writes).
# P names the prefix (default graft-m7b). For tests/m7/wp7/f309b.sh (BM-7 clause 4's lifeboat SSH pair): SSH_DST=1
# builds the sshfront image and deploys the destination with the SSH front ($SIMG, $STORE and $K/hostkeys.json, as
# m7t.sh); NO_TOKENS=1 applies with --no-tokens; CAUGHT_CHAINS (4096) is how many chains `caught` waits for, 1 for a
# source with no precreate. Test seams for tests/m7/wp7/chaindrill.sh: EDGE_URL_BASE (every edge's URL), HOSTS_FILE
# (the hosts file `loss` writes), BOAT_ADMIN_PORT, CAUGHT_SLEEP, CAUGHT_MAX and SITES_RETRY_SLEEP.
set -uo pipefail
root=${M7P_ROOT:-$(cd "$(dirname "$0")/../../.." && pwd)}; cd "$root" || exit 1
P=${P:-graft-m7b}; tag=${P#graft-}; L=${L:-$HOME/.cache/$tag}; K=${K:-$HOME/.$P}
python3 tests/fanout/prodguard.py "$P" || exit 3  # production (graft-prod) shares the account: tests/fanout/prodguard.py
mkdir -p "$L" "$K/src" "$K/dst" "$K/boat" "$K/blob"; chmod 700 "$K" "$K/boat"
G=${G:-$root/target/release/graftyard}
ts() { awk '{ print strftime("%FT%TZ", systime(), 1), $0; fflush() }'; }
log() { tee -a "$L/$1.log" | ts >>"$L/all.log"; }
mark() { echo "$(date -u +%FT%TZ) MARK $*" | tee -a "$L/marks.log"; }
# shellcheck source=tests/m7/wp7/cfclock.sh
. "$root/tests/m7/wp7/cfclock.sh"
api() { local p=$1; shift; curl -s -H "Authorization: Bearer $CLOUDFLARE_API_TOKEN" "https://api.cloudflare.com/client/v4/accounts/$CLOUDFLARE_ACCOUNT_ID$p" "$@"; }
sub() { api /workers/subdomain | python3 -c 'import json,sys; print(json.load(sys.stdin)["result"]["subdomain"])'; }
edge() { echo "${EDGE_URL_BASE:-https://$P-$1-edge.$(sub).workers.dev}"; }
edge_host() { edge "$1" | sed 's#^https\?://##; s#[:/].*##'; }
sites_json() { # $1: src|dst
  api "/workers/scripts/$P-$1-site-a/settings" | python3 -c '
import json,sys; b=json.load(sys.stdin)["result"]["bindings"]
print(next(x["text"] for x in b if x["name"]=="GRAFTYARD_SITES"))' >"$K/$1/sites.json"
}
spend() { PREFIX=$P timeout 100 python3 tests/fanout/acctcost.py "$(cat "$L/start.iso")" 2>&1 | head -1; }
gate() { # $1: dollars; exits 3 past it
  local s; s=$(spend); echo "spend $s" | ts | tee -a "$L/spend.log"
  python3 -c 'import json,sys; sys.exit(3 if json.loads(sys.argv[1])["prefix_usd"] > float(sys.argv[2]) else 0)' "$s" "$1"
}
# measured <install.toml>: three sites, and a round-trip reading for each of their three pairs (either direction), as
# genesis's placement check needs. Prints the readings, or what is missing, and fails then.
measured() {
  python3 - "$1" <<'PY2'
import sys, tomllib
t = tomllib.load(open(sys.argv[1], "rb"))
ids = sorted(s["id"] for s in t.get("sites", []))
got = {frozenset((r["from"], r["peer"])): r["median_ms"] for r in t.get("rtt", [])}
pairs = [(a, b) for i, a in enumerate(ids) for b in ids[i + 1:]]
miss = [f"{a}-{b}" for a, b in pairs if frozenset((a, b)) not in got]
if len(ids) != 3 or miss:
    sys.exit(f"measured: {len(ids)} sites, unmeasured pairs {miss}")
print("measured: " + ", ".join(f"{a}-{b} {got[frozenset((a, b))]} ms" for a, b in pairs))
PY2
}
# A fresh install's site day (`workers/site/deploy.mjs`), once more after SITE_DAY_RETRY_SLEEP (20 s) when a deploy
# failed on Cloudflare's 10013 or wrangler's "only partially updated" triggers; any other failure stops. graft-m7l's
# fourth start (2026-12-08 21:13Z) stopped here: site b's queue consumer answered 10013 after its script and crons were
# up. Only for install_side's bring-up, before genesis: the same script and config again changes nothing that ran. Never
# on an install past genesis, where a site-script version ships only through a site day the operator runs.
site_day() {
  local try out=$L/siteday.out
  for try in 1 2; do
    node workers/site/deploy.mjs "$@" 2>&1 | tee "$out"; [ "${PIPESTATUS[0]}" = 0 ] && return 0
    { [ $try = 1 ] && grep -qE 'code: 10013|only partially updated' "$out"; } || return 1
    mark "site day: a deploy failed on 10013 or a partial trigger update; deploying again once"
    sleep "${SITE_DAY_RETRY_SLEEP:-20}"
  done
}
install_side() { # $1: src|dst
  local d=$K/$1
  [ -f "$d/customer.key" ] || { openssl genpkey -algorithm ed25519 -out "$d/customer.key" 2>/dev/null; openssl pkey -in "$d/customer.key" -pubout -out "$d/customer.pub" 2>/dev/null; }
  [ -f "$d/bed.token" ] || { python3 -c 'import secrets;print(secrets.token_hex(24))' >"$d/bed.token"; chmod 600 "$d/bed.token"; }
  (cd "$d" && "$G" --config install.toml init --account "$CLOUDFLARE_ACCOUNT_ID" --zone "git-$tag-$1.example" --customer-key customer.pub) || return 1
  # Each site's `sites add` until it exits 0, at most 3 tries: its latency check's joins answered 200 (a join that
  # answers otherwise fails the add). Before this guard the loop's status was its last `sleep`'s, so a site that failed
  # all three passed; F309's seventh start (2026-12-08 17:19Z) reached genesis with a join's 500 and a pair missing.
  local s try ok
  for s in a:enam b:weur c:apac; do
    ok=""
    for try in 1 2 3; do
      (cd "$d" && "$G" --config install.toml sites add --script "$P-$1-site-${s%%:*}" --region "${s#*:}" --bundle "$root/workers/site/build" --image "$IMG") && { ok=1; break; }
      [ $try = 3 ] || sleep "${SITES_RETRY_SLEEP:-65}"   # R2's same-name recreation wait (10073) after a rolled-back add
    done
    [ -n "$ok" ] || { mark "$1: sites add $P-$1-site-${s%%:*} failed 3 times; no genesis"; return 1; }
  done
  # All three pairs measured before genesis, which refuses an unmeasured pair: a `sites add` again measures every
  # pair still missing (`missing_pairs`), at most twice more.
  for try in 1 2 3; do
    measured "$d/install.toml" && break
    [ $try = 3 ] && { mark "$1: a site pair is still unmeasured after 2 more latency checks; no genesis"; return 1; }
    (cd "$d" && "$G" --config install.toml sites add --script "$P-$1-site-c" --region apac --bundle "$root/workers/site/build" --image "$IMG")
  done
  sites_json "$1"
  # $L/formats.txt if the row put one there, else the committed list (m7t.sh's, after graft-m7f's empty one).
  local fmts; fmts=$(cat "$L/formats.txt" 2>/dev/null || cat tests/m7/wp7/formats.txt)
  [ -n "$fmts" ] || { echo "no FORMATS_ENABLED list"; return 1; }
  for try in 1 2; do  # a first deploy can upload and then read the new worker back as 10007; the second converges
    node tests/m1/integ/deploy-edge.mjs "$d/sites.json" "$P-$1-edge" --test-faults --anchor "$d/install.toml" --var "FORMATS_ENABLED=$fmts" --ssh-off ${2:+--export-bucket "$2"} && break
    [ $try = 2 ] && return 1; sleep 20
  done
  if [ "$1" = dst ] && [ -n "${SSH_DST:-}" ]; then
    # The SSH front on the destination, as m7t.sh deploys it: the site day binds the edge, then the edge again with
    # the public host keys. $STORE holds SSH_HOST_KEY_A and B, read only (R60).
    site_day "$d/sites.json" --skip-build --test-faults --anchor "$d/install.toml" --image "$IMG" \
      --ssh "$STORE" --ssh-image "$SIMG" --edge "$P-$1-edge" || return 1
    node tests/m1/integ/deploy-edge.mjs "$d/sites.json" "$P-$1-edge" --test-faults --anchor "$d/install.toml" --var "FORMATS_ENABLED=$fmts" --ssh "$K/hostkeys.json" || return 1
  else
    site_day "$d/sites.json" --skip-build --test-faults --anchor "$d/install.toml" --image "$IMG" --ssh-off ${2:+--export-bucket "$2"} || return 1
  fi
  (cd tests/m0 && npx wrangler secret put BED_TOKEN --name "$P-$1-edge" <"$d/bed.token") || return 1
}

LB=${LB:-$L/lifeboat}; WD=$root/tests/m0/node_modules/.bin/workerd
BOAT=lifeboat.$tag.test; LP=8447; BP=8797; AP=${BOAT_ADMIN_PORT:-8798}
HOSTS=${HOSTS_FILE:-/etc/hosts}
admin() { curl -s --noproxy '*' -m 300 "http://127.0.0.1:$AP$1" "${@:2}"; }
# hosts <name> on|off: <name> to loopback for this orb only, as bm6-lifeboat.sh does.
hosts() {
  if [ "$2" = on ]; then grep -q " $1 # $tag\$" "$HOSTS" || printf '127.0.0.1 %s # %s\n::1 %s # %s\n' "$1" "$tag" "$1" "$tag" | sudo -n tee -a "$HOSTS" >/dev/null
  else sudo -n sed -i "/ $1 # $tag\$/d" "$HOSTS"; fi
  [ "$HOSTS" = /etc/hosts ] || return 0
  for _ in $(seq 30); do
    local lo; lo=$(getent ahosts "$1" | awk '$1 == "127.0.0.1" || $1 == "::1"' | wc -l)
    { [ "$2" = on ] && [ "$lo" -gt 0 ]; } || { [ "$2" = off ] && [ "$lo" = 0 ]; } && break; sleep 1
  done
}
# caught <python predicate on /status> <seconds>: waits, kicking passes, until it holds.
caught() {
  local t0=$SECONDS
  while [ $((SECONDS - t0)) -lt "$2" ]; do
    admin /pass -X POST -o /dev/null; sleep "${CAUGHT_SLEEP:-20}"
    admin /status | python3 -c "import json,sys; s=json.load(sys.stdin); sys.exit(0 if ($1) else 1)" 2>/dev/null && return 0
  done
  return 1
}
boat_status() { admin /status | python3 -c 'import json,sys; s=json.load(sys.stdin)
print(json.dumps({k: s.get(k) for k in ("current_at", "owed", "unserved", "packs", "halted", "gone")} | {"chains": len(s.get("held", {}))}))'; }

# The source's last spend read into $L/src-last (dollars; m7p.sh's `spend` adds it once the prefix read drops the
# source's scripts), then the source torn down.
src_down() {
  PREFIX=$P timeout 100 python3 tests/fanout/acctcost.py "$(cat "$L/start.iso")" 2>&1 | head -1 | tee -a "$L/spend.log" |
    python3 -c 'import json,sys; print(json.load(sys.stdin)["prefix_usd"])' >"$L/src-last.tmp" && mv "$L/src-last.tmp" "$L/src-last"
  echo "source's last read: \$$(cat "$L/src-last" 2>/dev/null || echo unknown)" | log spend
  bash tests/m7/wp7/teardown.sh "$P-src" "$K/src/bed.token" "$(edge src)" 2>&1 | log teardown && { rm -f "$L/src-left"; return 0; }
  touch "$L/src-left"; mark "the source's teardown left resources (teardown.log); down tears it down again"; return 1
}

case "${1:-}" in
build)
  cargo build -q --release -p graftyard -p graftyard-lifeboat --bin graftyard --bin graft-blob 2>&1 | log build || exit 1
  (cd workers/site && worker-build --release --features test-faults) 2>&1 | tail -3 | log build || exit 1
  # The lifeboat's builds, as BM-6's bundle took them: site and edge (product), the lifeboat Worker, graft-blob.
  mkdir -p "$LB"
  for w in site edge lifeboat; do (cd "workers/$w" && worker-build --release --out-dir "$LB/$w") 2>&1 | tail -1 | log build || exit 1; done
  (cd workers/site && worker-build --release --features test-faults) >/dev/null 2>&1   # the source's bundle, again on top
  cp "${CARGO_TARGET_DIR:-$root/target}/release/graft-blob" "$LB/" || exit 1
  [ -f "$K/release.key" ] || { openssl genpkey -algorithm ed25519 -out "$K/release.key" 2>/dev/null; openssl pkey -in "$K/release.key" -pubout -out "$K/release.pub" 2>/dev/null; }
  git rev-parse --short HEAD >"$L/image.tag"   # the tag `push` pushes, whatever HEAD is by then (m7t.sh's)
  sudo -n docker build -q -t "$P-gitshard:$(cat "$L/image.tag")" containers/git 2>&1 | log build || exit 1
  [ -z "${SSH_DST:-}" ] || sudo -n docker build -q -t "$P-sshfront:$(cat "$L/image.tag")" containers/ssh 2>&1 | log build || exit 1
  ;;
preflight)
  # What `build` writes and later steps read, for a chain that starts after it: refuses, naming each missing input.
  # graft-m7l's third start (2026-12-08 20:32Z) reached src-genesis without the release key pair, because its state
  # dir was new and only `build` writes the pair. install.toml and customer.key are not here: `src` and `dst` write them.
  miss=()
  { [ -s "$K/release.key" ] && openssl pkey -in "$K/release.key" -pubout 2>/dev/null | cmp -s - "$K/release.pub"; } ||
    miss+=("the release key pair $K/release.{key,pub} (missing or not a pair)")
  [ -x "$G" ] || miss+=("the graftyard binary $G")
  [ -x "$WD" ] || miss+=("workerd $WD")
  [ -s "$L/image.tag" ] || miss+=("$L/image.tag (the tag push pushes)")
  [ -s workers/site/build/index.js ] || miss+=("the source's site bundle workers/site/build")
  for w in site edge lifeboat; do [ -s "$LB/$w/index.js" ] || miss+=("the lifeboat's $w build $LB/$w"); done
  [ -x "$LB/graft-blob" ] || miss+=("$LB/graft-blob")
  [ ${#miss[@]} = 0 ] || { printf 'preflight: missing %s\n' "${miss[@]}"; exit 1; }
  echo "preflight: every input build writes is present"
  ;;
push)
  date -u +%FT%TZ >"$L/start.iso"
  for c in gitshard ${SSH_DST:+sshfront}; do
    (cd tests/m0 && sudo -n -E env "PATH=$PATH" "HOME=$HOME" npx wrangler containers push "$P-$c:$(cat "$L/image.tag")") 2>&1 | log build
  done
  echo "set IMG (and SIMG for sshfront) to the digest-pinned registry names the push printed"
  ;;
src)
  [ -f "$L/start.iso" ] || date -u +%FT%TZ >"$L/start.iso"
  install_side src "$P-src-export" 2>&1 | log src
  ;;
src-install)
  # The whole precreate, under the $2.5 gate read every 2 minutes (the lead's stop).
  d=$K/src
  (cd "$d" && "$G" --config install.toml genesis --out genesis.unsigned --release-key "$K/release.pub" --offline-keys \
    && "$G" --config install.toml sign genesis.unsigned --out genesis.signed --key customer.key) 2>&1 | log src-install || exit 1
  mark precreate-start
  (cd "$d" && timeout 3600 "$G" --config install.toml install --genesis genesis.signed --edge "$(edge src)") 2>&1 | log src-install &
  ip=$!
  while kill -0 $ip 2>/dev/null; do
    sleep 120
    gate 2.5 || { mark "GATE: $P past \$2.5 before the precreate finished"; kill $ip; wait $ip; exit 3; }
  done
  wait $ip; rc=$?
  mark "precreate-end exit $rc"
  grep -q "created all 3072 Tokens" "$L/src-install.log" && grep -q "created all 1024 Names" "$L/src-install.log" || exit 1
  ;;
boat)
  # The R2 read token on the source's export bucket (the bundle's feed.json), `lifeboat init` (LifeboatAdd, customer
  # key), a local CA and the lifeboat's certificate, and the bundle. The release the decoder reports is this row's
  # stand-in: the row reads no decoder line (BF-53's), and a refused decoder is one error string in a pass line.
  A=$CLOUDFLARE_ACCOUNT_ID
  ( umask 077; python3 -c 'import json,sys; print(json.dumps({"name": sys.argv[2] + "-boat-read", "policies": [{"effect": "allow",
      "resources": {f"com.cloudflare.edge.r2.bucket.{sys.argv[1]}_default_{sys.argv[2]}-src-export": "*"},
      "permission_groups": [{"id": "6a018a9f2fc74eb6b293b0c548f38b39"}]}]}))' "$A" "$P" \
    | api "/tokens" -X POST -H 'content-type: application/json' --data-binary @- >"$K/btok.json" )
  python3 - "$K" "$A" "$P" <<'PY' || exit 1
import hashlib, json, os, sys
k, a, p = sys.argv[1:4]
r = json.load(open(f"{k}/btok.json"))
if not r.get("success"):
    sys.exit(f"boat token: {r.get('errors')}")
t = r["result"]
feed = {"FEED_URL": f"https://{a}.r2.cloudflarestorage.com", "FEED_BUCKET": f"{p}-src-export", "FEED_KEY_ID": t["id"],
        "FEED_SECRET": hashlib.sha256(t["value"].encode()).hexdigest(), "FEED_REGION": "auto"}
fd = os.open(f"{k}/boat/feed.json", os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
os.write(fd, json.dumps(feed).encode()); os.close(fd)
print("feed.json written (0600)")
PY
  d=$K/src
  (cd "$d" && "$G" --config install.toml lifeboat init --host $BOAT --key customer.key --dir "$K/boat" --edge "$(edge src)" \
    --genesis genesis.signed) 2>&1 | log boat || exit 1
  if [ ! -s "$K/ca.pem" ]; then
    openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 4 -subj /CN=$tag-ca -keyout "$K/ca.key" -out "$K/ca.pem" 2>/dev/null
    openssl req -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -subj /CN=$BOAT -keyout "$K/tls.key" -out "$K/tls.csr" 2>/dev/null
    printf 'subjectAltName=DNS:%s\n' $BOAT >"$K/san.ext"
    openssl x509 -req -in "$K/tls.csr" -CA "$K/ca.pem" -CAkey "$K/ca.key" -CAcreateserial -days 4 -extfile "$K/san.ext" -out "$K/tls.pem" 2>/dev/null
  fi
  # The bundle reads export-state with the boat token minted above; R2 answers a new token 401 for a while (graft-m7l
  # start 2: 401 about 15 s after the mint), so a 401 waits and retries, and any other failure stops.
  for try in 1 2 3 4 5 6 7 8; do
    "$G" lifeboat bundle --dir "$K/boat" --builds "$LB" --release "$(printf '%064d' 0 | tr 0 7)" --listen 127.0.0.1:$LP \
      --tls-key "$K/tls.key" --tls-chain "$K/tls.pem" --blob http://127.0.0.1:$BP --admin 127.0.0.1:$AP \
      --state "$K/boat/state" --workerd "$WD" --out "$K/boat/config.capnp" >"$K/bundle.out" 2>&1 && st=0 || st=$?
    log boat <"$K/bundle.out"
    [ $st = 0 ] && break
    { grep -q 'status code 401' "$K/bundle.out" && [ $try -lt 8 ]; } || exit 1
    sleep "${BUNDLE_RETRY_SLEEP:-15}"
  done
  ;;
up)
  # graft-blob and the bundle's start.sh (which raises the open-file limit) as orb services. The lead's stop: not
  # caught up (nothing owed) 30 minutes after this, stop and report the puller's status.
  echo $(( $(date +%s) * 1000 )) >"$L/up.ms"
  amp orb service start "$tag-blob" --command "exec $LB/graft-blob --root $K/blob --listen 127.0.0.1:$BP" 2>&1 | head -1 | log boat
  amp orb service start "$tag-boat" --command "cd $K/boat && WORKERD=$WD exec bash $K/boat/start.sh >>$L/workerd.log 2>&1" 2>&1 | head -1 | log boat
  for _ in $(seq 60); do admin /status -o /dev/null && break; sleep 1; done
  mark "boat up"
  boat_status | log boat
  ;;
caught)
  # Every chain the source has is held and nothing owed, within 30 minutes of `up`: at least CAUGHT_CHAINS chains
  # (4096, the precreate's; 1 for a source with no precreate, whose chain count is not known ahead) and a pass that
  # settled after `up` (`current_at`, the copy's current moment, on this orb's clock).
  caught "s['owed'] == 0 and len(s['held']) >= ${CAUGHT_CHAINS:-4096} and s['current_at'] >= $(cat "$L/up.ms")" "${CAUGHT_MAX:-1800}" && { mark "boat caught up"; boat_status | log boat; } \
    || { mark "STOP: the lifeboat did not catch up in 30 minutes"; boat_status | log boat; exit 3; }
  ;;
seed-a) node tests/m7/wp7/seed.mjs a "$(edge src)" "$K/src/bed.token" "$K/src/seed" 2>&1 | log seed ;;
cutoff)
  # On Cloudflare's clock (tests/m7/wp7/cfclock.sh): the lifeboat's rows carry Cloudflare's times.
  cf_cutoff || exit 1
  ;;
seed-b) node tests/m7/wp7/seed.mjs b "$(edge src)" "$K/src/bed.token" "$K/src/seed" 2>&1 | log seed ;;
caught-b)
  # Set B on the lifeboat before the loss (the plan's step 6): every chain seed.json names (users' `Authz`,
  # `Identity`, the org, the repositories, each PAT's and SSH key's `Tokens` shard) held by the lifeboat at least at the
  # index the source's export endpoint serves now, under an export token the source's customer key signs.
  (cd "$K/src" && "$G" --config install.toml vault token --key customer.key --scope install --holder $tag-caught --days 1 \
    --out export.token) >/dev/null || exit 1
  python3 - "$K/src/seed/seed.json" "$(edge src)" "$K/src/export.token" >"$L/setb-chains.json" <<'PY' || exit 1
import json, sys, urllib.request
s, edge, tok = json.load(open(sys.argv[1])), sys.argv[2], open(sys.argv[3]).read().strip()
chains = set()
for u in s.get("users", {}).values():
    chains |= {f"authz:{u['id']}", f"identity:{u['id']}"}
    chains |= {f"tokens:{v}" for k, v in u.items() if k.endswith("Shard")}
chains |= {f"repo:{r['id']}" for r in s.get("repos", {}).values() if r.get("id")}
# Each SSH key's `Tokens` shard: SHA-256 of the key blob, then `fingerprint_shard` (crates/identity/src/tokens.rs).
import base64, hashlib, os
for name in s.get("keys", {}):
    pub = os.path.join(os.path.dirname(sys.argv[1]), f"{name}.key.pub")
    fp = hashlib.sha256(base64.b64decode(open(pub).read().split()[1])).digest()
    h = hashlib.sha256(b"graftyard/fingerprint/" + fp).digest()
    chains.add(f"tokens:{int.from_bytes(h[:4], 'big') % 3072}")
# Each chain's index less its trailing noops (a short entry ending with no requests, no extend and body tag 2,
# `crates/raft/src/encode.rs`): the feed never exports those
# (`graftyard_git::export::exportable`, "`report-guard`"), so a chain re-elected after its last write ends past what
# any lifeboat holds.
out = {}
for c in sorted(chains):
    n, frm, last = 0, 1, 0
    while True:
        r = urllib.request.Request(f"{edge}/api/graftyard/v1/export/chains/{c}/entries?from={frm}",
                                   headers={"authorization": f"Bearer {tok}", "user-agent": "graftyard-lifeboat-row"})
        b = urllib.request.urlopen(r, timeout=60).read()
        k = 0
        while b:
            m = int.from_bytes(b[:4], "big"); k += 1
            if not (m <= 64 and b[4 + m - 3:4 + m] == b"\x00\x00\x02"):  # no requests, no extend, tag 2
                last = n + k
            b = b[36 + m:]
        if k == 0:
            break
        n += k; frm += k
    out[c] = last
print(json.dumps(out))
PY
  mark "caught-b: $(python3 -c 'import json,sys; print(len(json.load(open(sys.argv[1]))))' "$L/setb-chains.json") chains read from the source"
  caught "all(s['held'].get(c, 0) >= n for c, n in json.load(open('$L/setb-chains.json')).items()) and s['owed'] == 0" "${CAUGHT_MAX:-1800}" \
    && { mark "caught-b"; boat_status | log boat; } || { mark "STOP: set B is not on the lifeboat"; boat_status | log boat; exit 3; }
  ;;
loss)
  # The Cloudflare-wide loss, for this orb: the source's edge and the R2 feed to loopback, the lifeboat's cursor read,
  # the source's last spend read, then the source torn down (its export bucket with it), so the lifeboat holds the only
  # copy. R2 is reachable again after: the destination's pack copy writes the new install's site buckets through it.
  hosts "$(edge_host src)" on; hosts "$CLOUDFLARE_ACCOUNT_ID.r2.cloudflarestorage.com" on
  mark "loss: edge and feed blocked"
  admin /status >"$L/cursor-status.json"; boat_status | log boat
  hosts "$(edge_host src)" off; hosts "$CLOUDFLARE_ACCOUNT_ID.r2.cloudflarestorage.com" off
  src_down && mark "loss: source torn down" || mark "loss: the source is down but its teardown left resources"
  ;;
export)
  mark E0
  rm -rf "$L/export"
  "$G" lifeboat export --admin 127.0.0.1:$AP --blob http://127.0.0.1:$BP --out "$L/export" 2>&1 | log export
  mark "E1 $(du -sb "$L/export" | cut -f1) bytes"
  (cd "$K/dst" && "$G" restore plan --cutoff "$(cat "$L/cutoff")" --dir "$L/export" --out "$L/plan.json") 2>&1 | log export
  (cd "$K/dst" && "$G" restore plan --cutoff "$(($(date +%s) * 1000))" --dir "$L/export" --out "$L/cursor-plan.json") 2>&1 | log export
  ;;
s3)
  # The destination's three pack buckets' token, read and write (install account), for apply's pack copy. Deleted at
  # `down`.
  tok() { # $1 account, $2 api token, $3 name, $4 permission groups (comma list), $5... buckets
    local a=$1 t=$2 n=$3 pg=$4; shift 4
    python3 - "$a" "$n" "$pg" "$@" <<'PY' | curl -s -X POST -H "Authorization: Bearer $t" -H 'content-type: application/json' \
      "https://api.cloudflare.com/client/v4/accounts/$a/tokens" --data @-
import json, sys
a, n, pg, bs = sys.argv[1], sys.argv[2], sys.argv[3].split(","), sys.argv[4:]
print(json.dumps({"name": n, "policies": [{"effect": "allow", "permission_groups": [{"id": p} for p in pg],
  "resources": {f"com.cloudflare.edge.r2.bucket.{a}_default_{b}": "*" for b in bs}}]}))
PY
  }
  tok "$CLOUDFLARE_ACCOUNT_ID" "$CLOUDFLARE_API_TOKEN" "$P-site-write" 2efd5506f9c8494dacb1fa10a3e7d5b6,6a018a9f2fc74eb6b293b0c548f38b39 \
    "$P-dst-site-a-packs" "$P-dst-site-b-packs" "$P-dst-site-c-packs" >"$K/stok.json"
  chmod 600 "$K/stok.json"
  python3 - "$K" <<'PY' >"$K/s3.env" || exit 1
import hashlib, json, os, sys
k = sys.argv[1]
for pre, f, a in (("SITE", "stok", "CLOUDFLARE_ACCOUNT_ID"),):
    r = json.load(open(f"{k}/{f}.json"))
    if not r.get("success"):
        sys.exit(f"{f}: {json.dumps(r.get('errors'))}")
    t = r["result"]
    print(f"export {pre}_S3_URL=https://{os.environ[a]}.r2.cloudflarestorage.com")
    print(f"export {pre}_S3_KEY_ID={t['id']}")
    print(f"export {pre}_S3_SECRET={hashlib.sha256(t['value'].encode()).hexdigest()}")
PY
  chmod 600 "$K/s3.env"; echo "wrote $K/s3.env" | log plan
  ;;
dst)
  mark T0
  install_side dst "" 2>&1 | log dst || exit 1
  mark "T1 (sites, edge, site day and BED_TOKEN done)"
  set -a; . "$K/s3.env"; set +a
  d=$K/dst
  (cd "$d" && "$G" --config install.toml genesis --out genesis.unsigned --release-key "$K/release.pub" --offline-keys \
    --restore-from "lifeboat:$BOAT" --cutoff "$(cat "$L/cutoff")" \
    && "$G" --config install.toml sign genesis.unsigned --out genesis.signed --key customer.key \
    && "$G" --config install.toml restore plan --cutoff "$(cat "$L/cutoff")" --dir "$L/export" --out plan.json) 2>&1 | log dst || exit 1
  mark T2
  (cd "$d" && "$G" --config install.toml install --genesis genesis.signed --edge "$(edge dst)") 2>&1 | log dst || exit 1
  mark T3
  ;;
apply)
  # T4 is "copied N packs"; T5 the first pass's last chain line; T6 "restored N chains"; T7 "created all" twice. A pass
  # with transient 503s is rerun at once, inside the time. The 60-minute wall-clock stop on the first pass is read from
  # the log by the operator of the row, not enforced here.
  set -a; . "$K/s3.env"; set +a
  d=$K/dst
  for run in 1 2 3 4; do
    mark "apply run $run"
    (cd "$d" && "$G" --config install.toml restore apply --genesis genesis.signed --key customer.key --dir "$L/export" \
      --edge "$(edge dst)" --out restore-apply.json --mint-key mint.key ${NO_TOKENS:+--no-tokens}) 2>&1 | ts | tee -a "$L/apply-$run.log" >>"$L/all.log"
    rc=${PIPESTATUS[0]}
    # NO_TOKENS=1: only the chains the source wrote, no shard create after them, so a run is done when it exits 0.
    if [ -n "${NO_TOKENS:-}" ]; then [ "$rc" = 0 ] && { mark "apply done on run $run (--no-tokens)"; exit 0; }; continue; fi
    grep -q "created all 1024 Names" "$L/apply-$run.log" && { mark "apply done on run $run"; break; }
  done
  [ -z "${NO_TOKENS:-}" ] || { mark "apply: 4 runs, none exited 0"; exit 1; }
  ;;
check)
  mark T8-start
  node tests/m7/wp7/check.mjs "$(edge dst)" "$K/src/seed" 2>&1 | log check
  # check.mjs's exit decides the step, after compare.py has run (m7t.sh's fix: the pipe into `log` hid it).
  crc=${PIPESTATUS[0]}
  (cd "$K/dst" && "$G" --config install.toml vault token --key customer.key --scope install --holder $tag-compare --days 1 --out export.token) 2>&1 | log check
  python3 tests/m7/wp7/compare.py "$K/dst/plan.json" --entries "$L/export" "$(edge dst)" "$K/dst/export.token" 2>&1 | log check
  mark T8
  [ "$crc" = 0 ] || { mark "check: check.mjs failed: $(grep -o "[0-9]* checks\? failed" "$L/check.log" | tail -1)"; exit 1; }
  ;;
spend)
  gate 8; echo "exit $?"
  ;;
down)
  sudo -n sed -i "/# $tag\$/d" "$HOSTS"; echo "$tag hosts lines left: $(grep -c "# $tag\$" "$HOSTS")" | log teardown
  # A row that ends before `loss` still has its source: torn down here, its last spend read first.
  rc=0
  if [ ! -f "$L/src-last" ]; then src_down || rc=1
  elif [ -f "$L/src-left" ]; then
    bash tests/m7/wp7/teardown.sh "$P-src" "$K/src/bed.token" "$(edge src)" 2>&1 | log teardown && rm -f "$L/src-left" || rc=1
  fi
  bash tests/m7/wp7/teardown.sh "$P-dst" "$K/dst/bed.token" "$(edge dst)" 2>&1 | log teardown || rc=1
  for s in "$tag-boat" "$tag-blob"; do amp orb service stop "$s" 2>&1 | tail -1 | log teardown; done
  for f in btok stok; do
    id=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["result"]["id"])' "$K/$f.json" 2>/dev/null) || continue
    api "/tokens/$id" -X DELETE | python3 -c "import json,sys; print('token $f deleted:', json.load(sys.stdin)['success'])" | log teardown
  done
  api /containers/applications | python3 -c 'import json,sys; print("containers left:", [a["name"] for a in json.load(sys.stdin)["result"] if a["name"].startswith(sys.argv[1])])' "$P" | log teardown
  api /workers/scripts | python3 -c 'import json,sys; print("scripts left:", [s["id"] for s in json.load(sys.stdin)["result"] if s["id"].startswith(sys.argv[1])])' "$P" | log teardown
  api "/r2/buckets?per_page=1000" | python3 -c 'import json,sys; print("buckets left:", [b["name"] for b in json.load(sys.stdin)["result"]["buckets"] if b["name"].startswith(sys.argv[1])])' "$P" | log teardown
  api "/queues?per_page=1000" | python3 -c 'import json,sys; print("queues left:", [q["queue_name"] for q in json.load(sys.stdin)["result"] if q["queue_name"].startswith(sys.argv[1])])' "$P" | log teardown
  api "/tokens?per_page=100" | python3 -c 'import json,sys; print("tokens left:", [t["name"] for t in json.load(sys.stdin)["result"] if t["name"].startswith(sys.argv[1])])' "$P" | log teardown
  # Loud on a leak: anything of the prefix still listed (or a teardown that said so) fails `down`.
  grep -q "left: \[['\"]" <(tail -6 "$L/teardown.log") && rc=1
  [ $rc = 0 ] || mark "down: resources are left (teardown.log)"
  exit $rc
  ;;
*) echo "usage: m7b.sh build|push|src|src-install|boat|up|caught|seed-a|cutoff|seed-b|caught-b|loss|export|s3|dst|apply|check|spend|down"; exit 1 ;;
esac
