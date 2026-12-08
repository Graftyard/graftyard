#!/usr/bin/env bash
# The real commands f309b.sh's chain runs that tests/m7/wp7/chaindrill.sh stubs, run at $0 against a kept lifeboatbed
# (`KEEP=1 B=<dir> bash tests/lifeboatbed/run.sh`): each one as m7b.sh and f309b.sh run it (same arguments, same
# working directory, the same order where state carries), with the release CLI the row uses. graft-m7l's 2026-12-08
# start stopped on one such command (`lifeboat init` refused a genesis install.toml did not name), which the stub
# accepted.
#   LB=<kept lifeboatbed dir> bash tests/m7/wp7/f309baudit.sh       (G= the CLI; default target/release/graftyard)
# Checked, in the chain's order:
#   src-genesis  `release post` of a fresh genesis, then f309b.sh's digest record into install.toml (on a second,
#                untouched install of the bed's: a new install id, so the bed's own Release group is not touched);
#   boat         `lifeboat init` with --genesis after that record (refused before it), then `lifeboat bundle` with m7b's
#                arguments, without --git as the row runs it, against the row's own lifeboat builds ($LBUILDS);
#   up           the bundle's start.sh under workerd and graft-blob, the admin /status read m7b's `caught` parses;
#   caught       m7b.sh's `caught` predicate on that /status;
#   export       `lifeboat export` and both `restore plan --dir` calls (the cutoff in m7b's ISO form and the cursor in ms);
#   dst          `genesis --restore-from lifeboat:<host> --cutoff <ISO>`, `sign`, and `restore plan` as m7b's `dst` runs
#                them;
#   apply        `restore apply --dir ... --no-tokens`'s arguments, parsed (`--help` shape), since a destination install
#                is lifeboat-dry.sh's to run.
# Prints one line per command and PASS or FAIL.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../../.." && pwd)
LB=${LB:?a kept lifeboatbed directory (KEEP=1 B=<dir> bash tests/lifeboatbed/run.sh)}
G=${G:-$root/target/release/graftyard}; WD=$root/tests/m0/node_modules/.bin/workerd
LBUILDS=${LBUILDS:-$HOME/.cache/m7l/lifeboat}
F=${F:-http://127.0.0.1:8797}
D=$(mktemp -d); ok=1
# Its own lifeboat host per run: `lifeboat init` takes "already registered" as registered, and a new seed then signs
# under a key the edge does not hold (401 on every pull, the packs owed for good).
BOATH=lifeboat.audit-$(date +%s).test
pass() { echo "ok   $*"; }
fail() { echo "FAIL $*"; ok=0; }
cleanup() {
  [ -n "${AUDIT_KEEP:-}" ] && { echo "kept $D (workerd $WDP, graft-blob $BLOBP)"; return; }
  [ -n "${WDP:-}" ] && kill -- -"$WDP" 2>/dev/null; [ -n "${BLOBP:-}" ] && kill "$BLOBP" 2>/dev/null; rm -rf "$D"
}
trap cleanup EXIT
mkdir -p "$D/src" "$D/boat" "$D/blob" "$D/dst"; chmod 700 "$D/boat"
key() { openssl genpkey -algorithm ed25519 -out "$1.key" 2>/dev/null && openssl pkey -in "$1.key" -pubout -out "$1.pub" 2>/dev/null; }

# lifeboatbed's step 6 plants an undecodable row in its feed (`export/<m>/<seq + 1000>`), which halts that chain in
# any lifeboat that reads it, and a halted copy never settles (`current_at` stays 0) and fails `lifeboat export` by
# name, by design. A real feed has no such row, so the planted object is deleted here (through the front's
# `/_del`, when the bed has one, else from the bucket's local state) before the copy enrolls.
# lifeboatbed ends with its edge blocked and its feed stopped (step 9's loss): both back, as a live source is.
curl -s --noproxy '*' -o /dev/null "$F/_edge?block=0"; curl -s --noproxy '*' -o /dev/null "$F/_feed?stop=0"
planted=$(curl -s --noproxy '*' "$F/_export" | python3 -c 'import json,sys; print(*[k for k in json.load(sys.stdin) if int(k.split("/")[2]) >= 1000])')
for k in $planted; do
  for db in "$LB"/state/v3/r2/miniflare-R2BucketObject/*.sqlite; do sqlite3 "$db" "delete from _mf_objects where key='$k'" 2>/dev/null; done
done
left=$(curl -s --noproxy '*' "$F/_export" | python3 -c 'import json,sys; print(sum(int(k.split("/")[2]) >= 1000 for k in json.load(sys.stdin)))')
[ "$left" = 0 ] && pass "setup: lifeboatbed's planted feed row removed (${planted:-none})" || fail "setup: the planted row is still listed ($left)"

# src-genesis: the bed's own install (its edge is bound to that install id), copied, with the genesis digest line
# removed, so the record and `lifeboat init` run as on a fresh source. Its `release post` answers the replay of a held
# genesis; the first post's 201 is lifeboatbed's own step.
cp "$LB/k/release.pub" "$D/release.pub"
cp "$LB/k/install.toml" "$LB/k/genesis.signed" "$D/src/"; cp "$LB/k/customer.key" "$D/src/customer.key"
sed -i '/^genesis = /d' "$D/src/install.toml"
out=$(cd "$D/src" && "$G" --config install.toml release post genesis.signed --edge "$F" 2>&1)
echo "$out" | grep -q '"status":201\|"status":409' && pass "src-genesis: release post, f309.sh's 201-or-409 test ($out)" || fail "src-genesis: release post: $out"
# boat before the record: refused, as graft-m7l's first start was.
out=$(cd "$D/src" && "$G" --config install.toml lifeboat init --host $BOATH --key customer.key --dir "$D/boat" \
  --edge "$F" --genesis genesis.signed 2>&1); rc=$?
[ $rc != 0 ] && echo "$out" | grep -q "is not the genesis install.toml names" \
  && pass "boat before the record: lifeboat init refuses ($(echo "$out" | tail -1))" || fail "boat before the record: rc $rc $out"
# f309b.sh's record, the very lines it runs.
sed -n '/^src-genesis)/,/^  ;;/p' "$here/f309b.sh" | sed -n "/python3 - /,/^PY/p" | sed "s#\"\$K/src/install.toml\"#\"$D/src/install.toml\"#; s#\"\$K/src/genesis.signed\"#\"$D/src/genesis.signed\"#" >"$D/record.sh"
grep -q "python3 - \"$D/src/install.toml\"" "$D/record.sh" || fail "could not lift f309b.sh's record lines"
bash "$D/record.sh" | sed "s/^/     /"
python3 -c 'import tomllib,sys; tomllib.load(open(sys.argv[1],"rb"))' "$D/src/install.toml" || fail "install.toml no longer parses after the record"
out=$(cd "$D/src" && "$G" --config install.toml lifeboat init --host $BOATH --key customer.key --dir "$D/boat" \
  --edge "$F" --genesis genesis.signed 2>&1); rc=$?
[ $rc = 0 ] && pass "boat: lifeboat init after the record ($(echo "$out" | grep -o 'LifeboatAdd.*' | cut -c1-90))" || fail "boat: lifeboat init: rc $rc $out"
cp "$LB/boat/feed.json" "$D/boat/feed.json"
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 1 -subj /CN=audit-ca -keyout "$D/ca.key" -out "$D/ca.pem" 2>/dev/null
openssl req -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -subj /CN=$BOATH -keyout "$D/tls.key" -out "$D/tls.csr" 2>/dev/null
printf 'subjectAltName=DNS:%s\n' $BOATH >"$D/san.ext"
openssl x509 -req -in "$D/tls.csr" -CA "$D/ca.pem" -CAkey "$D/ca.key" -CAcreateserial -days 1 -extfile "$D/san.ext" -out "$D/tls.pem" 2>/dev/null \
  && pass "boat: the local CA and certificate (openssl, m7b's arguments)" || fail "boat: openssl"
for b in site edge lifeboat; do [ -f "$LBUILDS/$b/index.js" ] || fail "boat: no $LBUILDS/$b build"; done
LP=8457 BP=8807 AP=8808
out=$("$G" lifeboat bundle --dir "$D/boat" --builds "$LBUILDS" --release "$(printf '%064d' 0 | tr 0 7)" --listen 127.0.0.1:$LP \
  --tls-key "$D/tls.key" --tls-chain "$D/tls.pem" --blob http://127.0.0.1:$BP --admin 127.0.0.1:$AP \
  --state "$D/boat/state" --workerd "$WD" --out "$D/boat/config.capnp" 2>&1); rc=$?
[ $rc = 0 ] && [ -x "$D/boat/start.sh" ] && pass "boat: lifeboat bundle with m7b's arguments, no --git (start.sh written)" || fail "boat: lifeboat bundle: rc $rc $out"
# up: graft-blob and start.sh, as m7b's orb services run them, then /status.
"$LBUILDS/graft-blob" --root "$D/blob" --listen 127.0.0.1:$BP >"$D/blob.log" 2>&1 & BLOBP=$!
(cd "$D/boat" && WORKERD=$WD exec setsid bash "$D/boat/start.sh" >"$D/workerd.log" 2>&1) & WDP=$!
for _ in $(seq 60); do curl -s --noproxy '*' -m 2 -o /dev/null "http://127.0.0.1:$AP/status" && break; sleep 1; done
st=$(curl -s --noproxy '*' -m 30 "http://127.0.0.1:$AP/status")
echo "$st" | python3 -c 'import json,sys; s=json.load(sys.stdin); [s[k] for k in ("current_at","owed","held","unserved","packs","halted","gone")]' 2>/dev/null \
  && pass "up: start.sh under workerd and graft-blob; /status has every field m7b reads" || fail "up: /status: ${st:0:300} (workerd: $(tail -3 "$D/workerd.log"))"
# caught: m7b's predicate, its exact text, after a few passes.
t0=$(( $(date +%s) * 1000 - 1 )); hit=""
for _ in $(seq 30); do
  curl -s --noproxy '*' -m 300 -X POST -o /dev/null "http://127.0.0.1:$AP/pass"; sleep 2
  curl -s --noproxy '*' -m 30 "http://127.0.0.1:$AP/status" | python3 -c "import json,sys; s=json.load(sys.stdin); sys.exit(0 if (s['owed'] == 0 and len(s['held']) >= 1 and s['current_at'] >= $t0) else 1)" 2>/dev/null && { hit=1; break; }
done
[ -n "$hit" ] && pass "caught: m7b's predicate holds (owed 0, held >= 1, current_at after up)" || fail "caught: $(curl -s --noproxy '*' "http://127.0.0.1:$AP/status" | head -c 300)"
# export: lifeboat export and both plans, as m7b's `export` step (cutoff ISO, cursor ms).
out=$("$G" lifeboat export --admin 127.0.0.1:$AP --blob http://127.0.0.1:$BP --out "$D/export" 2>&1); rc=$?
[ $rc = 0 ] && [ -f "$D/export/state/vault" ] && pass "export: lifeboat export ($(echo "$out" | tail -1 | cut -c1-90))" || fail "export: rc $rc $out"
CUT=$(date -u +%FT%TZ)
(cd "$D/dst" && "$G" restore plan --cutoff "$CUT" --dir "$D/export" --out "$D/plan.json" >/dev/null 2>"$D/plan.err") \
  && pass "export: restore plan --cutoff $CUT --dir (ISO, from the dst directory)" || fail "export: restore plan ISO: $(cat "$D/plan.err")"
(cd "$D/dst" && "$G" restore plan --cutoff "$(($(date +%s) * 1000))" --dir "$D/export" --out "$D/cursor-plan.json" >/dev/null 2>&1) \
  && pass "export: restore plan --cutoff <ms> --dir" || fail "export: restore plan ms"
# dst: the restore genesis and plan as m7b's `dst` runs them.
key "$D/dst/customer"
(cd "$D/dst" && "$G" --config install.toml init --account bed --zone git-audit-dst.example --customer-key customer.pub >/dev/null) || fail "dst init"
cp "$D/src/install.toml" "$D/dst/full.toml"
python3 - "$D/src/install.toml" "$D/dst/install.toml" <<'PY'
import re, sys
src, dst = (open(p).read() for p in sys.argv[1:3])
head = "".join(l for l in dst.splitlines(True) if not re.match(r"(sites|rtt|genesis) = ", l))
src = re.sub(r'(?m)^genesis = ".*"\n', "", src)
open(sys.argv[2], "w").write(head.rstrip("\n") + "\n" + src[src.index("\n[[sites]]"):])
PY
out=$(cd "$D/dst" && "$G" --config install.toml genesis --out genesis.unsigned --release-key "$D/release.pub" --offline-keys \
  --restore-from "lifeboat:$BOATH" --cutoff "$CUT" 2>&1 \
  && "$G" --config install.toml sign genesis.unsigned --out genesis.signed --key customer.key 2>&1 \
  && "$G" --config install.toml restore plan --cutoff "$CUT" --dir "$D/export" --out plan.json 2>&1); rc=$?
[ $rc = 0 ] && pass "dst: genesis --restore-from lifeboat:<host> --cutoff <ISO>, sign, restore plan --dir" || fail "dst: rc $rc $out"
# apply: its arguments as m7b passes them, without an edge to post to (the destination install is lifeboat-dry.sh's).
out=$("$G" --config "$D/dst/install.toml" restore apply --help 2>&1)
for a in --genesis --key --dir --edge --out --mint-key --no-tokens; do echo "$out" | grep -q -- "$a" || fail "apply: no $a"; done
pass "apply: restore apply takes every argument m7b passes (--genesis --key --dir --edge --out --mint-key --no-tokens)"
[ $ok = 1 ] && echo PASS || { echo FAIL; exit 1; }
