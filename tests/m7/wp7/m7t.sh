#!/usr/bin/env bash
# BM-7's restore time from a fully precreated pair (`tests/m7/results/m7-wp7-restore-time-plan.md`): the vault restore
# pair of `m7-wp7-restore.md` rerun as graft-m7t, the source's precreate run to the end and the destination's `restore
# apply` without `--no-tokens`. One step per call, each logged with a UTC time on every line under $L, so the marks
# T0 to T8 are read from the logs:
#   bash tests/m7/wp7/m7t.sh <step>
# Steps, in order: build, push, src, src-install, vault, seed-a, cutoff, seed-b, s3, plan-wait, src-down, dst (T0 to T3),
# apply (T4 to T7), check (T8), spend, down. Needs the install and vault accounts' tokens in the environment, the
# release key pair in $K/release.{key,pub}, and $IMG (the digest-pinned git shard image). No SSH front: F309.
# Test seam for tests/m7/wp7/chaindrill.sh: SITES_RETRY_SLEEP (the wait between a site's failed adds).
# P names the prefix (default graft-m7t). SSH_DST=1 also builds and pushes the sshfront image and deploys the
# destination with the SSH front, which needs $SIMG, $STORE and $K/hostkeys.json (tests/m7/wp7/m7p.sh sets them).
set -uo pipefail
root=$(cd "$(dirname "$0")/../../.." && pwd); cd "$root" || exit 1
P=${P:-graft-m7t}; tag=${P#graft-}; L=${L:-$HOME/.cache/$tag}; K=${K:-$HOME/.$P}
python3 tests/fanout/prodguard.py "$P" || exit 3  # production (graft-prod) shares the account: tests/fanout/prodguard.py
mkdir -p "$L" "$K/src" "$K/dst"; chmod 700 "$K"
G=${G:-$root/target/release/graftyard}
ts() { awk '{ print strftime("%FT%TZ", systime(), 1), $0; fflush() }'; }
log() { tee -a "$L/$1.log" | ts >>"$L/all.log"; }
mark() { echo "$(date -u +%FT%TZ) MARK $*" | tee -a "$L/marks.log"; }
# shellcheck source=tests/m7/wp7/cfclock.sh
. "$root/tests/m7/wp7/cfclock.sh"
api() { local p=$1; shift; curl -s -H "Authorization: Bearer $CLOUDFLARE_API_TOKEN" "https://api.cloudflare.com/client/v4/accounts/$CLOUDFLARE_ACCOUNT_ID$p" "$@"; }
sub() { api /workers/subdomain | python3 -c 'import json,sys; print(json.load(sys.stdin)["result"]["subdomain"])'; }
edge() { echo "https://$P-$1-edge.$(sub).workers.dev"; }
sites_json() { # $1: src|dst
  api "/workers/scripts/$P-$1-site-a/settings" | python3 -c '
import json,sys; b=json.load(sys.stdin)["result"]["bindings"]
print(next(x["text"] for x in b if x["name"]=="GRAFTYARD_SITES"))' >"$K/$1/sites.json"
}
spend() { PREFIX=$P timeout 100 python3 tests/fanout/acctcost.py "$(cat "$L/start.iso")" 2>&1 | head -1; }
# The row cap: the dollars in $L/cap when it holds a number, else $1, read at each check (as m7p.sh's `row_cap`), so
# an operator's raise applies to the next check. The precreate's $2.5 is a step stop, not the row cap.
row_cap() { local c; c=$(tr -d '[:space:]$' 2>/dev/null <"$L/cap"); [[ $c =~ ^[0-9]+([.][0-9]+)?$ ]] && echo "$c" || echo "$1"; }
gate() { # $1: dollars; exits 3 past it. A read that is not JSON is retried; 5 failed reads pass the gate this once
  # (the next read decides), since only a real read over the line stops the row.
  local s t
  for t in 1 2 3 4 5; do
    s=$(spend); echo "spend $s" | ts | tee -a "$L/spend.log"
    echo "$s" | jq -e .prefix_usd >/dev/null 2>&1 && break; s=""; sleep 10
  done
  [ -n "$s" ] || return 0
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
  # The edge's FORMATS_ENABLED: $L/formats.txt if the row put one there, else the list every M7-WP7 row ran with
  # (tests/m7/wp7/formats.txt). Never empty: graft-m7f's first source deployed with FORMATS_ENABLED="" because
  # $L/formats.txt was missing, and seed-a's repository create answered 503 (32.13 not enabled).
  local fmts; fmts=$(cat "$L/formats.txt" 2>/dev/null || cat tests/m7/wp7/formats.txt)
  [ -n "$fmts" ] || { echo "no FORMATS_ENABLED list"; return 1; }
  for try in 1 2; do  # a first deploy can upload and then read the new worker back as 10007; the second converges
    node tests/m1/integ/deploy-edge.mjs "$d/sites.json" "$P-$1-edge" --test-faults --anchor "$d/install.toml" --var "FORMATS_ENABLED=$fmts" --ssh-off ${2:+--export-bucket "$2"} && break
    [ $try = 2 ] && return 1; sleep 20
  done
  if [ "$1" = dst ] && [ -n "${SSH_DST:-}" ]; then
    # The SSH front on the destination (tests/m7/wp7/m7p.sh): the site day binds the edge (deployed above, SSH off),
    # then the edge again with the public host keys. $STORE holds SSH_HOST_KEY_A and B, read only (R60).
    node workers/site/deploy.mjs "$d/sites.json" --skip-build --test-faults --anchor "$d/install.toml" --image "$IMG" \
      --ssh "$STORE" --ssh-image "$SIMG" --edge "$P-$1-edge" || return 1
    node tests/m1/integ/deploy-edge.mjs "$d/sites.json" "$P-$1-edge" --test-faults --anchor "$d/install.toml" --var "FORMATS_ENABLED=$fmts" --ssh "$K/hostkeys.json" || return 1
  else
    node workers/site/deploy.mjs "$d/sites.json" --skip-build --test-faults --anchor "$d/install.toml" --image "$IMG" --ssh-off ${2:+--export-bucket "$2"} || return 1
  fi
  (cd tests/m0 && npx wrangler secret put BED_TOKEN --name "$P-$1-edge" <"$d/bed.token") || return 1
}

case "${1:-}" in
build)
  cargo build -q --release -p graftyard 2>&1 | log build || exit 1
  (cd workers/site && worker-build --release --features test-faults) 2>&1 | tail -3 | log build || exit 1
  (cd workers/vault && worker-build --release --out-dir "$L/vaultbuild") 2>&1 | tail -3 | log build || exit 1
  # The vault's release folder, signed by the row's release key, as tests/m6/hosted/bm6.sh writes one.
  [ -f "$K/release.key" ] || { openssl genpkey -algorithm ed25519 -out "$K/release.key" 2>/dev/null; openssl pkey -in "$K/release.key" -pubout -out "$K/release.pub" 2>/dev/null; }
  R=$L/vaultrel; rm -rf "$R"; mkdir -p "$R/vault"
  cp "$L/vaultbuild/index.js" "$R/vault/entry.js"; cp "$L/vaultbuild/index_bg.wasm" "$R/vault/"
  python3 - "$R" "$tag-vault $(git rev-parse --short HEAD)" <<'PY'
import hashlib, json, os, sys
d, label = sys.argv[1], sys.argv[2]
files = [{"name": os.path.relpath(os.path.join(r, n), d), "sha256": hashlib.sha256(open(os.path.join(r, n), "rb").read()).hexdigest()}
         for r, _, ns in os.walk(d) for n in ns if n not in ("release.json", "release.sig")]
open(f"{d}/release.json", "wb").write(json.dumps({"files": sorted(files, key=lambda f: f["name"]), "label": label}, sort_keys=True).encode())
PY
  openssl pkeyutl -sign -rawin -inkey "$K/release.key" -in "$R/release.json" -out "$R/release.sig" || exit 1
  # The git shard image, built here and pushed at `src` (spend starts with the push).
  git rev-parse --short HEAD >"$L/image.tag"   # the tag the push step pushes, whatever HEAD is by then
  sudo -n docker build -q -t "$P-gitshard:$(cat "$L/image.tag")" containers/git 2>&1 | log build || exit 1
  [ -z "${SSH_DST:-}" ] || sudo -n docker build -q -t "$P-sshfront:$(cat "$L/image.tag")" containers/ssh 2>&1 | log build || exit 1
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
  # The whole precreate: "created all 3072 Tokens shard groups" and "created all 1024 Names shard groups". The $2.5 gate
  # is read every 2 minutes while it runs; past it the install is stopped and the row ends at F306's figure.
  d=$K/src
  # A rerun (install's "run install again" after ranges that did not start) keeps the signed genesis: `install` then
  # answers "already installed" and retries every precreate range.
  [ -f "$d/genesis.signed" ] || (cd "$d" && "$G" --config install.toml genesis --out genesis.unsigned --release-key "$K/release.pub" --offline-keys \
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
vault)
  d=$K/src
  (cd "$d" && "$G" --config install.toml vault init --account "$CLOUDFLARE_VAULT_ACCOUNT_ID" --key customer.key \
    --release "$L/vaultrel" --release-key "$K/release.pub" --bucket "$P-vault" --script "$P-vault" --edge "$(edge src)" --days 2) 2>&1 | log vault
  ;;
seed-a) node tests/m7/wp7/seed.mjs a "$(edge src)" "$K/src/bed.token" "$K/src/seed" 2>&1 | log seed ;;
cutoff)
  # The next whole minute after set A, on Cloudflare's clock (tests/m7/wp7/cfclock.sh).
  cf_cutoff || exit 1
  ;;
seed-b) node tests/m7/wp7/seed.mjs b "$(edge src)" "$K/src/bed.token" "$K/src/seed" 2>&1 | log seed ;;
s3)
  # Two account-owned R2 tokens, as S3 keys: the vault bucket read (vault account) for plan and apply, and the
  # destination's three pack buckets read and write (install account) for apply's pack copy. Deleted at `down`.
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
  tok "$CLOUDFLARE_VAULT_ACCOUNT_ID" "$CLOUDFLARE_VAULT_API_TOKEN" "$P-vault-read" 6a018a9f2fc74eb6b293b0c548f38b39 "$P-vault" >"$K/vtok.json"
  tok "$CLOUDFLARE_ACCOUNT_ID" "$CLOUDFLARE_API_TOKEN" "$P-site-write" 2efd5506f9c8494dacb1fa10a3e7d5b6,6a018a9f2fc74eb6b293b0c548f38b39 \
    "$P-dst-site-a-packs" "$P-dst-site-b-packs" "$P-dst-site-c-packs" >"$K/stok.json"
  chmod 600 "$K/vtok.json" "$K/stok.json"
  python3 - "$K" <<'PY' >"$K/s3.env" || exit 1
import hashlib, json, os, sys
k = sys.argv[1]
for pre, f, a in (("VAULT", "vtok", "CLOUDFLARE_VAULT_ACCOUNT_ID"), ("SITE", "stok", "CLOUDFLARE_ACCOUNT_ID")):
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
plan-wait)
  # Until a plan read adds no row to the one before: the vault has pulled past the cutoff.
  # shellcheck disable=SC1091
  set -a; . "$K/s3.env"; set +a
  # Bounded by time, not reads: PLAN_WAIT_MAX (2400 s), two of the site's */15 export cycles and margin. graft-m7f's
  # fourth start (2026-12-07) ran out of 20 one-minute reads 18 minutes after its cutoff, one read after the vault's
  # first pull: the 18:30 cron carried nothing to the vault and the 18:45 one did.
  prev=""; t0=$(date +%s)
  while [ $(( $(date +%s) - t0 )) -lt "${PLAN_WAIT_MAX:-2400}" ]; do
    out=$(cd "$K/dst" && "$G" restore plan --cutoff "$(cat "$L/cutoff")" --bucket "$P-vault" --out "$L/plan.json" 2>&1 | tail -1)
    echo "$out" | log plan
    # The feed's state beside each read (tests/m7/wp7/feeddiag.py): the source's export/ objects, the vault's
    # state/status, and site A's crons and export rounds from Workers Logs, kept in $L before src-down deletes the
    # source, so a slow first pull says whether the source wrote nothing or the vault missed it.
    timeout 120 python3 tests/m7/wp7/feeddiag.py "$P" "$(cat "$L/start.iso")" >>"$L/feeddiag.jsonl" 2>&1
    # Only a plan that read: an error repeated ("the bucket has no state/vault" before the vault's first pull) is not
    # a stable plan. graft-m7f's second start took two such errors for one and tore its source down with an empty vault.
    case $out in read\ *) ;; *) prev=""; sleep "${PLAN_SLEEP:-60}"; continue ;; esac
    [ -n "$prev" ] && [ "$out" = "$prev" ] && exit 0
    prev=$out; sleep "${PLAN_SLEEP:-60}"
  done
  mark "plan-wait: no stable plan in ${PLAN_WAIT_MAX:-2400} s; the feed: $(tail -1 "$L/feeddiag.jsonl" | cut -c1-400)"; exit 1
  ;;
src-down)
  echo "source's last read: $(spend)" | log spend
  bash tests/m7/wp7/teardown.sh "$P-src" "$K/src/bed.token" "$(edge src)" 2>&1 | log teardown
  ;;
dst)
  mark T0
  install_side dst "" 2>&1 | log dst || exit 1
  mark "T1 (sites, edge, site day and BED_TOKEN done)"
  set -a; . "$K/s3.env"; set +a
  d=$K/dst
  (cd "$d" && "$G" --config install.toml genesis --out genesis.unsigned --release-key "$K/release.pub" --offline-keys \
    --restore-from "vault:$CLOUDFLARE_VAULT_ACCOUNT_ID" --cutoff "$(cat "$L/cutoff")" \
    && "$G" --config install.toml sign genesis.unsigned --out genesis.signed --key customer.key \
    && "$G" --config install.toml restore plan --cutoff "$(cat "$L/cutoff")" --bucket "$P-vault" --out plan.json) 2>&1 | log dst || exit 1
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
    (cd "$d" && "$G" --config install.toml restore apply --genesis genesis.signed --key customer.key --bucket "$P-vault" \
      --edge "$(edge dst)" --out restore-apply.json --mint-key mint.key ${NO_TOKENS:+--no-tokens}) 2>&1 | ts | tee -a "$L/apply-$run.log" >>"$L/all.log"
    rc=${PIPESTATUS[0]}
    # NO_TOKENS=1 (f309.sh): only the chains the source wrote, no precreate after them, so a run is done when it exits 0.
    if [ -n "${NO_TOKENS:-}" ]; then [ "$rc" = 0 ] && { mark "apply done on run $run (--no-tokens)"; break; }; continue; fi
    grep -q "created all 1024 Names" "$L/apply-$run.log" && { mark "apply done on run $run"; break; }
  done
  ;;
check)
  mark T8-start
  # The vault's `feed/` objects, read once through the vault account's token, for compare.py.
  mkdir -p "$L/feed"
  R2_ACCOUNT=$CLOUDFLARE_VAULT_ACCOUNT_ID R2_TOKEN_VAR=CLOUDFLARE_VAULT_API_TOKEN python3 tests/m5/vaulthosted/r2.py "$P-vault" snap "$L/vault-snap.json" | log check
  for k in $(python3 -c 'import json,sys; print(*[k for k in json.load(open(sys.argv[1])) if k.startswith("feed/")])' "$L/vault-snap.json"); do
    R2_ACCOUNT=$CLOUDFLARE_VAULT_ACCOUNT_ID R2_TOKEN_VAR=CLOUDFLARE_VAULT_API_TOKEN python3 tests/m5/vaulthosted/r2.py "$P-vault" get "$k" "$L/feed/${k//\//_}" >/dev/null
  done
  node tests/m7/wp7/check.mjs "$(edge dst)" "$K/src/seed" 2>&1 | log check
  # check.mjs's exit decides the step (after compare.py has run): graft-m7f's 2026-12-07 destination failed 3 of 14
  # and the chain went on to `ready` and `hold`, because the pipe into `log` hid it.
  crc=${PIPESTATUS[0]}
  (cd "$K/dst" && "$G" --config install.toml vault token --key customer.key --scope install --holder $tag-compare --days 1 --out export.token) 2>&1 | log check
  python3 tests/m7/wp7/compare.py "$K/dst/plan.json" "$L/feed" "$(edge dst)" "$K/dst/export.token" 2>&1 | log check
  mark T8
  [ "$crc" = 0 ] || { mark "check: check.mjs failed: $(grep -o "[0-9]* checks\? failed" "$L/check.log" | tail -1)"; exit 1; }
  ;;
spend)
  c=$(row_cap 8); gate "$c"; echo "exit $? (cap \$$c)"
  CLOUDFLARE_ACCOUNT_ID=$CLOUDFLARE_VAULT_ACCOUNT_ID CLOUDFLARE_API_TOKEN=$CLOUDFLARE_VAULT_API_TOKEN spend | sed 's/^/vault /' | log spend
  ;;
down)
  bash tests/m7/wp7/teardown.sh "$P-dst" "$K/dst/bed.token" "$(edge dst)" 2>&1 | log teardown
  bash tests/m7/wp7/teardown.sh vault "$P-vault" "$P-vault" 2>&1 | log teardown
  for f in vtok:CLOUDFLARE_VAULT stok:CLOUDFLARE; do
    a=${f#*:}_ACCOUNT_ID t=${f#*:}_API_TOKEN; id=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["result"]["id"])' "$K/${f%%:*}.json" 2>/dev/null) || continue
    curl -s -X DELETE -H "Authorization: Bearer ${!t}" "https://api.cloudflare.com/client/v4/accounts/${!a}/tokens/$id" | python3 -c "import json,sys; print('token ${f%%:*} deleted:', json.load(sys.stdin)['success'])" | log teardown
  done
  api /containers/applications | python3 -c 'import json,sys; print("containers left:", [a["name"] for a in json.load(sys.stdin)["result"] if a["name"].startswith(sys.argv[1])])' "$P" | log teardown
  api /workers/scripts | python3 -c 'import json,sys; print("scripts left:", [s["id"] for s in json.load(sys.stdin)["result"] if s["id"].startswith(sys.argv[1])])' "$P" | log teardown
  api "/r2/buckets?per_page=1000" | python3 -c 'import json,sys; print("buckets left:", [b["name"] for b in json.load(sys.stdin)["result"]["buckets"] if b["name"].startswith(sys.argv[1])])' "$P" | log teardown
  api "/queues?per_page=1000" | python3 -c 'import json,sys; print("queues left:", [q["queue_name"] for q in json.load(sys.stdin)["result"] if q["queue_name"].startswith(sys.argv[1])])' "$P" | log teardown
  CLOUDFLARE_ACCOUNT_ID=$CLOUDFLARE_VAULT_ACCOUNT_ID CLOUDFLARE_API_TOKEN=$CLOUDFLARE_VAULT_API_TOKEN api /workers/scripts | python3 -c 'import json,sys; print("vault scripts left:", [s["id"] for s in json.load(sys.stdin)["result"] if s["id"].startswith(sys.argv[1])])' "$P" | log teardown
  CLOUDFLARE_ACCOUNT_ID=$CLOUDFLARE_VAULT_ACCOUNT_ID CLOUDFLARE_API_TOKEN=$CLOUDFLARE_VAULT_API_TOKEN api "/r2/buckets?per_page=1000" | python3 -c 'import json,sys; print("vault buckets left:", [b["name"] for b in json.load(sys.stdin)["result"]["buckets"] if b["name"].startswith(sys.argv[1])])' "$P" | log teardown
  ;;
*) echo "usage: m7t.sh build|push|src|src-install|vault|seed-a|cutoff|seed-b|s3|plan-wait|src-down|dst|apply|check|spend|down"; exit 1 ;;
esac
