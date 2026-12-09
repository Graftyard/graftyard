#!/usr/bin/env bash
# F337 (a)'s local proof (`decisions/DECISIONS.md`, "`flags-follow-enabled`"): on tests/f276bed's anchored install (real
# genesis, the site's, edge's and graft-ops' own builds in local workerd), whose sites set no `GRAFTYARD_ACTIVITY`, a
# star commits on the caller's `Identity` chain but the `Counts` consumer stays off, so the repository's
# `stargazers_count` stays 0; then a release that reads 32.19 and 0x14.3, every site's `SiteRelease` for it, and
# `FormatsEnable` 32.19 and 20.3 (customer and release keys) commit, and the next star reaches `stargazers_count` with
# no variable or deploy. Fails unless both hold.
#   B=<dir on disk> bash tests/f337bed/run.sh           # KEEP=1 leaves the bed up; stop it with tests/f276bed/anchor.sh stop
# Needs what tests/f276bed/anchor.sh needs. Run from the repository root.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../.." && pwd)
B=${B:?set B to a directory on disk}; P=${P:-8811}; F=http://127.0.0.1:$P; K=$B/k
# TARGET=0: no seeded rows, so the repository stays small enough for the edge's tier read.
TARGET=0 B=$B P=$P bash "$root/tests/f276bed/anchor.sh" || exit 1
stop() { [ -n "${KEEP:-}" ] || B=$B bash "$root/tests/f276bed/anchor.sh" stop >/dev/null; }
trap stop EXIT
G() { (cd "$root" && cargo run -q -p graftyard -- --config "$K/install.toml" "$@"); }
ok=1; pass() { echo "ok    $*"; }; fail() { echo "FAIL  $*"; ok=0; }
T=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["token"])' "$B/seed.json")
api() { curl -s -K <(printf 'user = "x:%s"\n' "$T") -H 'user-agent: f337bed' "$@"; }
stars() { api "$F/api/v3/repos/cw/r" | python3 -c 'import json,sys; print(json.load(sys.stdin).get("stargazers_count"))'; }
# A 503 is retried, as clients retry it (a cold isolate's first lookup of the new `Identity` chain).
star() {
  local c
  for _ in 1 2 3 4 5; do
    c=$(api -o /dev/null -w '%{http_code}' -X "$1" "$F/api/v3/user/starred/cw/r"); [ "$c" = 503 ] || break; sleep 3
  done
  echo "$c"
}
# The group's last digest: the SHA-256 of its last entry's stored bytes (`Accepted::digest_of`), from site 0's member.
prev() { curl -s -X POST "$F/m?site=0&chain=release&path=/view" -d '{"from": 0}' | python3 -c '
import hashlib, json, sys
v = json.load(sys.stdin); print(hashlib.sha256(bytes.fromhex(v["entries"][-1][0])).hexdigest())'; }
entry() { # $1 spec, $2 name, $3 signing key
  echo "$1" >"$K/$2.json"
  G release entry "$K/$2.json" --out "$K/$2.unsigned" --prev "$(prev)" >/dev/null \
    && G sign "$K/$2.unsigned" --out "$K/$2.signed" --key "$3" >/dev/null || { fail "$2 not built"; return 1; }
  a=$(G release post "$K/$2.signed" --edge "$F"); echo "  $2: $a"; echo "$a" | grep -q '"status": *201' || fail "$2 did not commit"
}

echo "== before: no variable, nothing enabled"
# The owner's `Identity` chain, which a star commits on (seed.mjs opens only its `Authz`).
c=$(curl -s -X POST -H 'x-bed-token: f276-bed' "$F/_bed/identity" \
  -d "{\"chain\": \"identity:7000001\", \"cmd\": {\"cred\": {\"account\": null, \"key\": null}, \"op\": {\"Create\": {\"login\": \"cw\", \"kind\": \"User\", \"created\": $(date +%s000)}}}}")
echo "$c" | grep -q '"ok"' && pass "identity:7000001 created" || fail "identity create: ${c:0:200}"
c=$(star PUT); [ "$c" = 204 ] && pass "PUT /user/starred/cw/r 204 (0x14.3 is in the edge's FORMATS_ENABLED)" || fail "star $c"
sleep 20
n=$(stars); [ "$n" = 0 ] && pass "stargazers_count 0 after 20 s: Counts is off" || fail "stargazers_count $n before FormatsEnable"

echo "== FormatsEnable 32.19 and 20.3"
READS='["20.3", "32.19", "32.64", "32.65", "32.66"]'
python3 - "$K" "$READS" <<'PY'
import hashlib, json, sys
k, reads = sys.argv[1], json.loads(sys.argv[2])
text = "".join(f"{f}\n" for f in reads)
rec = {"label": "f337bed", "files": [{"name": "formats.txt", "sha256": hashlib.sha256(text.encode()).hexdigest()}]}
open(f"{k}/rec2.json", "wb").write(json.dumps(rec, sort_keys=True).encode())
PY
openssl pkeyutl -sign -rawin -inkey "$K/release.key" -in "$K/rec2.json" -out "$K/rec2.sig" || exit 1
R2=$(sha256sum "$K/rec2.json" | cut -c1-64)
entry "{\"ReleaseUploaded\": {\"record\": \"$K/rec2.json\", \"record_sig\": \"$(od -An -tx1 -v "$K/rec2.sig" | tr -d ' \n')\",
  \"versions\": [[\"Edge\", \"00000000-0000-4000-8000-0000000003f7\"]], \"reads\": $READS}}" r2 "$K/executor.seed"
for s in 0 1 2; do entry "{\"SiteRelease\": {\"site\": $s, \"release\": \"$R2\"}}" "r2site$s" "$K/executor.seed"; done
for f in 32.19 20.3; do
  entry "{\"FormatsEnable\": {\"format\": \"$f\", \"release_key\": \"$K/release.key\"}}" "enable$f" "$K/customer.key"
done

echo "== after: the view turns Counts on"
# A new star commits on the `Identity` chain and wakes its leader, whose Counts consumer now reads the switch on.
star DELETE >/dev/null; c=$(star PUT); [ "$c" = 204 ] || fail "star again $c"
t0=$SECONDS; n=0
while [ $((SECONDS - t0)) -lt 120 ]; do n=$(stars); [ "$n" = 1 ] && break; sleep 3; done
[ "$n" = 1 ] && pass "stargazers_count 1 within $((SECONDS - t0)) s of the star, with no variable set" \
  || fail "stargazers_count $n 120 s after FormatsEnable"
grep -c "Uncaught\|wasm trap\|RuntimeError" "$B/dev.log" | { read -r x; [ "$x" = 0 ] && pass "no trap in dev.log" || fail "$x trap lines"; }
[ $ok = 1 ] && echo PASS || { echo FAIL; exit 1; }
