#!/usr/bin/env bash
# opsbed's driver (`run.sh`): every M8-WP12 tool against the bed's install, through the CLI and the product's routes
# only. Each check prints `ok` or `FAIL`; exits 1 on any FAIL.
#   bash tests/opsbed/drive.sh <front url> <ops dir>
set -uo pipefail
F=$1; K=$2
root=$(cd "$(dirname "$0")/../.." && pwd)
G() { "$root/target/debug/graftyard" --config "$K/install.toml" "$@"; }
ok=1
pass() { echo "ok    $*"; }
fail() { echo "FAIL  $*"; ok=0; }
send() { G import send "$1" --key "$K/customer.key" --edge "$F" --out "$1.sent" >"$1.log" 2>&1; }
# The answer at position $2 of a sent file, as compact JSON.
answer() { python3 -c 'import json,sys; print(json.dumps(json.load(open(sys.argv[1]))["outcomes"][int(sys.argv[2])], sort_keys=True))' "$1.sent" "$2"; }
refusals() { python3 -c 'import json,sys; print(sum(1 for o in json.load(open(sys.argv[1]))["outcomes"] if o is None or "refused" in o))' "$1.sent"; }
api() { curl -s -m 60 -H 'user-agent: opsbed' "$@"; }

echo "== genesis and install"
if [ ! -s "$K/genesis.signed" ]; then
  G genesis --out "$K/genesis.unsigned" --release-key "$K/release.pub" --offline-keys >/dev/null || exit 1
  G sign "$K/genesis.unsigned" --out "$K/genesis.signed" --key "$K/customer.key" >/dev/null || exit 1
fi
t0=$SECONDS
out=$(G install --genesis "$K/genesis.signed" --edge "$F" 2>&1); s=$?
echo "$out" | tail -3
[ $s = 0 ] && pass "graftyard install: the genesis committed and every shard group started ($((SECONDS - t0)) s)" \
  || { fail "graftyard install: $out"; exit 1; }

echo "== placement set default, then name-install"
out=$(G placement set default tri --sites A,B,C 2>&1)
grep -q '^\[default_placement\]' "$K/install.toml" && pass "placement set default records default_placement: ${out##*$'\n'}" \
  || fail "placement set default: $out"
[ -e "placement-default.request.json" ] && fail "placement set default wrote a request file" || true
G admin name-install --login ghe --out "$K/name-install.json" >/dev/null || exit 1
send "$K/name-install.json" && [ "$(refusals "$K/name-install.json")" = 0 ] && pass "admin name-install sent" \
  || fail "name-install: $(tail -2 "$K/name-install.json.log")"

echo "== admin account: the claim, then the account, a site admin with a PAT"
G admin account --login opsadmin --out "$K/claim.json" >/dev/null || exit 1
send "$K/claim.json" || fail "claim: $(tail -2 "$K/claim.json.log")"
ID=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["outcomes"][0]["ok"]["out"]["Account"])' "$K/claim.json.sent" 2>/dev/null)
[ -n "$ID" ] && pass "the claim assigned account $ID" || fail "the claim: $(cat "$K/claim.json.sent")"
rm -f "$K/admin.pat"
G admin account --login opsadmin --id "$ID" --site-admin --token-out "$K/admin.pat" --out "$K/account.json" >/dev/null || exit 1
send "$K/account.json" && [ "$(refusals "$K/account.json")" = 0 ] && pass "admin account's 8 requests commit" \
  || fail "account: $(tail -2 "$K/account.json.log") $(cat "$K/account.json.sent" 2>/dev/null | head -c 600)"
TOK=$(cat "$K/admin.pat")
me=$(api -H "host: mb.example" -H "authorization: token $TOK" "$F/api/v3/user")
python3 -c 'import json,sys; v=json.loads(sys.argv[1]); sys.exit(0 if v.get("login")=="opsadmin" and v.get("site_admin") is True else 1)' "$me" \
  && pass "GET /user with the PAT: opsadmin, site_admin true" || fail "GET /user: ${me:0:300}"
st=$(api -o /dev/null -w '%{http_code}' -H "host: mb.example" -H "authorization: token $TOK" -H 'content-type: application/json' \
  -X POST "$F/api/v3/admin/users" -d '{"login": "opsuser", "email": "opsuser@mb.example"}')
[ "$st" = 201 ] && pass "the site admin creates a user through POST /admin/users (201)" || fail "POST /admin/users: $st"

echo "== admin bootstrap: the link's page, its form post, a cookie"
rm -f "$K/link.secret"
G admin bootstrap --account "$ID" --link-out "$K/link.secret" --out "$K/bootstrap.json" >/dev/null || exit 1
send "$K/bootstrap.json" && [ "$(refusals "$K/bootstrap.json")" = 0 ] && pass "admin bootstrap's PutCode commits" \
  || fail "bootstrap: $(tail -2 "$K/bootstrap.json.log")"
page=$(api -H "host: mb.example" "$F/login/oauth/link")
echo "$page" | grep -q '<form method="post" action="/login/oauth/link">' && pass "GET /login/oauth/link serves the form" \
  || fail "the link page: ${page:0:200}"
hdr=$(api -D - -o "$K/signed-in.html" -H "host: mb.example" -H "origin: https://mb.example" \
  --data-urlencode "link=$(cat "$K/link.secret")" "$F/login/oauth/link")
cookie=$(echo "$hdr" | grep -i '^set-cookie: __Host-gy_session=' | sed 's/^[^:]*: //; s/;.*//' | tr -d '\r')
[ -n "$cookie" ] && grep -q 'url=/' "$K/signed-in.html" && pass "the form post sets the session cookie and moves to /" \
  || fail "the form post: $(echo "$hdr" | head -1) $(head -c 200 "$K/signed-in.html")"
who=$(api -H "host: mb.example" -H "cookie: $cookie" -H "x-graftyard-web: 1" "$F/api/v3/user")
echo "$who" | grep -q '"login":"opsadmin"' && pass "the cookie is opsadmin's session" || fail "GET /user with the cookie: ${who:0:200}"
again=$(api -o /dev/null -w '%{http_code}' -H "host: mb.example" -H "origin: https://mb.example" \
  --data-urlencode "link=$(cat "$K/link.secret")" "$F/login/oauth/link")
[ "$again" = 401 ] && pass "the link works once: a second post is 401" || fail "a second post: $again"
foreign=$(api -o /dev/null -w '%{http_code}' -H "host: mb.example" -H "origin: https://evil.example" --data-urlencode "link=x" "$F/login/oauth/link")
[ "$foreign" = 403 ] && pass "a form posted from another origin is 403" || fail "another origin: $foreign"

echo "== mint-key rotate: the PutVerifyingKey commits"
rm -f "$K/kid1.json"
G mint-key rotate --kid 1 --secret-out "$K/kid1.json" --out "$K/kid1.request.json" >/dev/null || exit 1
send "$K/kid1.request.json" && [ "$(refusals "$K/kid1.request.json")" = 0 ] && pass "mint-key rotate's PutVerifyingKey commits on tokens:0" \
  || fail "mint-key: $(tail -2 "$K/kid1.request.json.log") $(cat "$K/kid1.request.json.sent" 2>/dev/null | head -c 300)"

echo "== placement set for an owner with no record, through import send"
OWNER=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["outcomes"][0]["ok"]["out"]["Account"])' "$K/claim.json.sent")
G placement set "$((OWNER + 1000))" tri --sites A,B,C --out "$K/place.json" >/dev/null || exit 1
send "$K/place.json" && [ "$(refusals "$K/place.json")" = 0 ] && pass "placement set <id> writes an InitPlacement import send commits" \
  || fail "placement: $(tail -2 "$K/place.json.log")"
send "$K/place.json"; [ "$(answer "$K/place.json" 0 | grep -c RecordExists)" = 0 ] && pass "a resend joins the committed row" \
  || fail "placement resend: $(answer "$K/place.json" 0)"

echo "== release entries under an install export token"
rm -f "$K/export.token"
G vault token --key "$K/customer.key" --holder operator --days 1 --out "$K/export.token" >/dev/null || exit 1
out=$(G release entries --token-file "$K/export.token" --edge "$F" --out "$K/entries.json" 2>&1)
python3 -c 'import json,sys; v=json.load(open(sys.argv[1])); sys.exit(0 if v["count"] >= 1 else 1)' "$K/entries.json" 2>/dev/null \
  && pass "release entries: $out" || fail "release entries: $out"
no=$(api -o /dev/null -w '%{http_code}' -H "host: mb.example" "$F/api/graftyard/v1/release/entries")
[ "$no" = 401 ] && pass "the route still answers 401 to no credential" || fail "entries with no credential: $no"
echo '{"FormatsEnable": {"format": "20.2", "release_key": "'"$K"'/release.key"}}' >"$K/fe.json"
prev=$(echo "$out" | sed -n 's/.*the last digest is \([0-9a-f]*\).*/\1/p')
out=$(G release entry "$K/fe.json" --out "$K/fe.unsigned" --prev "$prev" --entries "$K/entries.json" 2>&1) \
  && pass "release entry builds a FormatsEnable from the file" || fail "release entry: $out"

echo "== release build"
for w in site edge; do mkdir -p "$K/b-$w"; cp "$B/$w/index.js" "$B/$w/index_bg.wasm" "$K/b-$w/" 2>/dev/null; done
rm -rf "$K/r1"
out=$(G release build --build "site=$K/b-site" --build "edge=$K/b-edge" --formats "$root/workers/site/formats.txt" \
  --label opsbed-r1 --key "$K/release.key" --out "$K/r1" 2>&1)
openssl pkeyutl -verify -rawin -pubin -inkey "$K/release.pub" -in "$K/r1/release.json" -sigfile "$K/r1/release.sig" >/dev/null 2>&1 \
  && pass "release build: ${out:0:160}; openssl verifies release.sig" || fail "release build: $out"

echo "== runners register"
api -H "host: mb.example" -H "authorization: token $TOK" -H 'content-type: application/json' -X POST "$F/api/v3/user/repos" \
  -d '{"name": "tool", "auto_init": true}' >/dev/null
for _ in $(seq 20); do
  st=$(api -o /dev/null -w '%{http_code}' -H "host: mb.example" -H "authorization: token $TOK" "$F/api/v3/repos/opsadmin/tool")
  [ "$st" = 200 ] && break; sleep 3
done
rm -f "$K/runner.jitconfig"
out=$(G runners register --edge "$F" --token-file "$K/admin.pat" --repo opsadmin/tool --name ops-1 --out "$K/runner.jitconfig" 2>&1)
python3 - "$K/runner.jitconfig" <<'PY' && pass "runners register: ${out:0:120}" || fail "runners register: $out"
import base64, json, sys
f = json.loads(base64.b64decode(open(sys.argv[1]).read()))
r = json.loads(base64.b64decode(f[".runner"]))
sys.exit(0 if r["agentName"] == "ops-1" and r["gitHubUrl"].endswith("/opsadmin/tool") and ".credentials_rsaparams" in f else 1)
PY

[ $ok = 1 ] && echo PASS || { echo FAIL; exit 1; }
