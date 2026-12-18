#!/usr/bin/env bash
# oraclebed: every GHES oracle against one install, at $0 on this host (`build/BUILD-PLAN.md`, M8-WP4; LR-4 runs the
# same oracles against a hosted install). The install is evalbed's (`tests/evalbed/run.sh`): `graftyard init
# --evaluation`, `genesis`, `sign`, `graftyard evaluation bundle` with every format this tree knows, the bundle's
# `start.sh` (graft-blob, shard-server and raw workerd) and `graftyard install`. `front/` is its HTTPS host on port
# 443 with a local CA's certificate, as a client sees GHES, and records every REST and GraphQL exchange. `seed.mjs`
# makes the owner `ob` with `r`, `main` and `bf16`, a writer, a read-only user and a revoked token. Then, in order:
#   1. clients.sh    SHARED's git-http and git-protocol-v2 rows (`tests/m1/wp6/clients.sh`) on ob/r
#   2. git t/        git's own HTTP transport tests, unmodified (`tests/m1/wp6/conformance/run.sh`), slots ob/main
#                    and ob/bf16; TESTS names the scripts (default: conformance's own list), GITV the versions
#   3. gh            `gh.sh`: gh's pr, issue, release and repo commands, F152 to F154 and F166's among them
#   4. Octokit       `octokit.mjs`: @octokit/rest against /api/v3, pagination included
#   5. Terraform     `tf/`: integrations/github's issue label, issue and repository file on ob/r: apply, a second
#                    plan with no changes, destroy
#   5b. ssh          `ssh.sh`, local installs only: G32's deploy keys through gh, then real git over a local graft-sshd
#   6. validate.py   every REST and GraphQL exchange the client oracles made, through `cases.py`, against the pinned GHES
#                    3.22 OpenAPI and SDL (`crates/api/gh/validate.py`)
#   7. L0-11         `tests/am1/hosted/bytediff.py` twice over ob/r, which must not differ except ids and times
# Each prints PASS or FAIL with its log under <bed>/out; the run exits 1 on any FAIL.
#   bash tests/oraclebed/run.sh                    # build, install, run every oracle, stop
#   PREBUILT=<dir> bash tests/oraclebed/run.sh     # site/ (product) and edge/ (test-faults) from <dir>
#   ONLY="clients gh" bash tests/oraclebed/run.sh  # some oracles; KEEP=1 leaves the install up
#   HOSTED=<host> BED_TOKEN_FILE=<f> bash tests/oraclebed/run.sh   # LR-4: an installed hosted edge, no build or install
# HOSTED names a hosted test-faults edge (`tests/oraclebed/lr4.sh` brings one up). The front then listens for that name
# on 127.0.0.1:443 (an /etc/hosts line) and forwards to the edge's own address (HOSTED_DIAL, default the name's first
# IPv4 at 443), so every oracle still goes through the recording front. The seed's placement is Tri (OB_PLACEMENT),
# HOSTED_CA adds a CA the front trusts upstream (the local test of this mode), and workerd's trap count is not read.
# Needs evalbed's tools (worker-build, go, git, python3 with cryptography, tests/m0's workerd), gh, node with
# tests/m0/wp15's node_modules (@octokit/rest), terraform (TERRAFORM, else fetched into the bed), git 2.56.0 built under
# ~/.graft-wp6/src (conformance/run.sh builds it), the GHES descriptions under GHES (default /tmp/ghes, with a .venv
# holding graphql-core and jsonschema), and `sudo -n` for one /etc/hosts line and the front on port 443. Run from the
# repository root.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../.." && pwd)
P=${P:-8817}; PP=${PP:-8782}; BP=${BP:-8818}; SP=${SP:-8843}; SSHE=${SSHE:-8819}; SSHP=${SSHP:-8822}
WD=$root/tests/m0/node_modules/.bin/workerd
GHES=${GHES:-/tmp/ghes}; PY=$GHES/.venv/bin/python
ONLY=${ONLY:-clients t gh octokit tf ssh validate bytediff}
[ -x "$WD" ] || { echo "no workerd under tests/m0 (npm ci in tests/m0)"; exit 1; }
[ -f "$GHES/ghes-3.22.json" ] && [ -x "$PY" ] || { echo "no GHES descriptions or venv under $GHES (crates/api/gh/README.md)"; exit 1; }
HOST=oraclebed.test
B=${B:-$(mktemp -d)}; mkdir -p "$B/k" "$B/run" "$B/out" "$B/builds/evaluation"; chmod 700 "$B/k" "$B/run"
K=$B/k; O=$B/out
if [ -n "${HOSTED:-}" ]; then
  HOST=$HOSTED
  DIAL=${HOSTED_DIAL:-$(getent ahostsv4 "$HOST" | awk 'NR == 1 { print $1 }'):443}
  [ "$DIAL" != ":443" ] || { echo "cannot resolve $HOST"; exit 1; }
  BED=$(cat "${BED_TOKEN_FILE:?HOSTED needs BED_TOKEN_FILE}") || exit 1
fi
build() { (cd "$root/workers/$1" && worker-build --release --out-dir "$B/builds/$1" "${@:2}") >"$B/build-$1.log" 2>&1 \
  || { tail -20 "$B/build-$1.log"; exit 1; }; }
(cd "$here/front" && go build -o "$B/front" .) || exit 1
if [ -z "${HOSTED:-}" ]; then
  if [ -n "${PREBUILT:-}" ]; then cp -r "$PREBUILT/site" "$PREBUILT/edge" "$B/builds/"
  else build site; build edge --features test-faults; fi
  cp "$root"/workers/evaluation/*.mjs "$B/builds/evaluation/"
  (cd "$root/containers/git/server" && go build -o "$B/shard-server" .) || exit 1
  (cd "$root" && cargo build -q -p graftyard -p graftyard-lifeboat --bin graftyard --bin graft-blob) || exit 1
fi
cd "$root" || exit 1
CLI=$root/target/debug/graftyard
C=(--config "$K/install.toml")
F=http://127.0.0.1:$P; E=https://$HOST

NO_PROXY="${NO_PROXY:-${no_proxy:-}}"; NO_PROXY="${NO_PROXY:+$NO_PROXY,}localhost,127.0.0.1,$HOST"
export NO_PROXY no_proxy="$NO_PROXY"
[ "$(getent ahostsv4 $HOST | awk 'NR == 1 { print $1 }')" = 127.0.0.1 ] \
  || echo "127.0.0.1 $HOST # oraclebed" | sudo -n tee -a /etc/hosts >/dev/null \
  || { echo "cannot add $HOST to /etc/hosts (sudo -n)"; exit 1; }
SPID="" FPID=""
cleanup() {
  s=$?
  [ -n "${KEEP:-}" ] && { echo "KEEP: start.sh $SPID, front $FPID, in $B"; return; }
  [ -n "$FPID" ] && sudo -n kill $(pgrep -P "$FPID") 2>/dev/null
  [ -n "$SPID" ] && kill -- -"$SPID" 2>/dev/null; wait 2>/dev/null
  sudo -n sed -i '/# oraclebed$/d' /etc/hosts
  exit $s
}
trap cleanup EXIT

# ---- the install: evalbed's, with every format this tree knows enabled (hosted: already up) ----
install() {
for k in customer release; do
  openssl genpkey -algorithm ed25519 -out "$K/$k.key" 2>/dev/null; openssl pkey -in "$K/$k.key" -pubout -out "$K/$k.pub" 2>/dev/null
done
"$CLI" "${C[@]}" init --account bed --zone $HOST --customer-key "$K/customer.pub" --evaluation >/dev/null || exit 1
grep -v '^sites = \[\]$' "$K/install.toml" | grep -v '^rtt = \[\]$' >"$K/t" && mv "$K/t" "$K/install.toml"
printf '\n[[sites]]\nid = 0\nscript = "oraclebed-0"\naccount = "bed"\nregion = "enam"\nbucket = "oraclebed-0"\nspare = false\n[sites.link.binding]\nmember_class = "Member"\n' >>"$K/install.toml"
"$CLI" "${C[@]}" genesis --out "$K/genesis.unsigned" --release-key "$K/release.pub" --offline-keys >/dev/null || exit 1
"$CLI" sign "$K/genesis.unsigned" --out "$K/genesis.signed" --key "$K/customer.key" >/dev/null || exit 1
FORMATS=$(rg -o --no-filename 'Format \{ family: 0x[0-9a-fA-F]+, version: \d+ \}' crates workers --type rust | python3 -c '
import re, sys
s = {(int(m.group(1), 16), int(m.group(2))) for m in (re.search(r"0x([0-9a-fA-F]+), version: (\d+)", l) for l in sys.stdin)}
print(",".join(f"{a}.{b}" for a, b in sorted(s)))')
"$CLI" "${C[@]}" evaluation bundle --genesis "$K/genesis.signed" --builds "$B/builds" --listen 127.0.0.1:$P \
  --pump 127.0.0.1:$PP --blob 127.0.0.1:$BP --blob-root "$B/run/blob" --shard "$B/shard-server" \
  --shard-listen 127.0.0.1:$SP --shard-data "$B/run/git" --workerd "$WD" --state "$B/run/state" \
  --formats "$FORMATS" --out "$B/run/config.capnp" || exit 1
python3 - "$B/run/config.capnp" $SSHE <<'PY'
import sys
p = sys.argv[1]; t = open(p).read()
i = t.index("const edge :Workerd.Worker")
j = t.index("  bindings = [\n", i) + len("  bindings = [\n")
t = t[:j] + '    (name = "BED_TOKEN", text = "oraclebed-bed"),\n' + t[j:]
# A site's SSH front reaches the edge over an `EDGE` binding whose props are {"ssh": true} (`workers/site/ssh.mjs`);
# this socket stands in for it, so a local graft-sshd's calls are a front's.
k = t.index("  sockets = [\n") + len("  sockets = [\n")
t = t[:k] + '    (name = "sshfront", address = "127.0.0.1:%s", http = (), service = (name = "edge", props = (json = "{\\"ssh\\": true}"))),\n' % sys.argv[2] + t[k:]
open(p, "w").write(t)
PY
{ WORKERD=$WD setsid "$B/run/start.sh" >"$B/workerd.log" 2>&1 & SPID=$!; }
for _ in $(seq 120); do curl -s -m 2 -o /dev/null "$F/api/v3/meta" -H "host: $HOST" && break; sleep 0.5; done
"$CLI" "${C[@]}" install --genesis "$K/genesis.signed" --edge "$F" >"$B/install.log" 2>&1 || { tail -30 "$B/install.log" "$B/workerd.log"; exit 1; }
}
if [ -n "${HOSTED:-}" ]; then F=$E; else install; BED=oraclebed-bed; fi

# ---- the HTTPS host: a local CA, its certificate for $HOST, the front on 443 ----
# Python 3.14's ssl refuses a chain whose certificates carry no Authority Key Identifier, so both name their keys.
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 2 -subj /CN=oraclebed-ca \
  -addext basicConstraints=critical,CA:TRUE -addext keyUsage=critical,keyCertSign \
  -addext subjectKeyIdentifier=hash -keyout "$K/ca.key" -out "$K/ca.pem" 2>/dev/null
openssl req -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -subj /CN=$HOST -keyout "$K/tls.key" -out "$K/tls.csr" 2>/dev/null
printf 'subjectAltName=DNS:%s\nauthorityKeyIdentifier=keyid\nsubjectKeyIdentifier=hash\nextendedKeyUsage=serverAuth\n' $HOST >"$K/san.ext"
openssl x509 -req -in "$K/tls.csr" -CA "$K/ca.pem" -CAkey "$K/ca.key" -CAcreateserial -days 2 -extfile "$K/san.ext" \
  -out "$K/tls.pem" 2>/dev/null || exit 1
cat /etc/ssl/certs/ca-certificates.crt "$K/ca.pem" ${HOSTED_CA:-} >"$K/bundle.pem" 2>/dev/null || cp "$K/ca.pem" "$K/bundle.pem"
# Port 443 needs root here (a bed directory on a nosuid tmpfs ignores file capabilities), so only the front runs under
# `sudo -n`, and writes its log as this user through the shell's redirection.
: >"$O/exchanges.jsonl"
if [ -n "${HOSTED:-}" ]; then up=(-to "https://$HOST" -dial "$DIAL"); else up=(-to "$F"); fi
sudo -n env SSL_CERT_FILE="$K/bundle.pem" "$B/front" -listen 127.0.0.1:443 -cert "$K/tls.pem" -key "$K/tls.key" "${up[@]}" \
  -log /dev/stdout >>"$O/exchanges.jsonl" 2>"$B/front.log" & FPID=$!
export SSL_CERT_FILE=$K/bundle.pem GIT_SSL_CAINFO=$K/bundle.pem CURL_CA_BUNDLE=$K/bundle.pem NODE_EXTRA_CA_CERTS=$K/ca.pem
for _ in $(seq 40); do curl -s -m 2 -o /dev/null "$E/api/v3/meta" && break; sleep 0.25; done

# A bed whose $K/tokens.txt is already there (a rerun against the same hosted install) keeps its seed.
[ -n "${HOSTED:-}" ] && export OB_PLACEMENT=${OB_PLACEMENT:-tri}
if [ ! -s "$K/tokens.txt" ]; then
  node "$here/seed.mjs" "$F" "$BED" "$K" >"$B/seed.log" 2>&1 || { cat "$B/seed.log"; tail -30 "$B/workerd.log" 2>/dev/null; exit 1; }
else echo "seed kept from $K/tokens.txt" >"$B/seed.log"; fi
tok() { awk -v n="$1" '$1 == n { print $2 }' "$K/tokens.txt"; }
# git's t/ clones its slots anonymously, as Apache serves its test repositories, so the owner makes them public.
for s in main bf16; do
  curl -sf -o /dev/null -X PATCH -H "authorization: token $(tok owner)" -d '{"visibility":"public"}' \
    "$E/api/v3/repos/ob/$s" || { echo "PATCH ob/$s public failed"; exit 1; }
done
echo "install up: $E, seeded: $(cat "$B/seed.log")"

fails=0
result() { if [ "$2" = 0 ]; then echo "PASS  $1 ($3)"; else echo "FAIL  $1 ($3; $O/$1.log)"; fails=$((fails + 1)); fi; }
want() { [[ " $ONLY " == *" $1 "* ]]; }

if want clients; then
  bash "$root/tests/m1/wp6/clients.sh" $HOST ob/r "$(tok writer)" "$(tok ro)" "$(tok revoked)" >"$O/clients.log" 2>&1
  rc=$?; result clients $rc "$(grep -c '^PASS' "$O/clients.log") pass, $(grep -c '^FAIL' "$O/clients.log") fail"
fi
if want t; then
  printf 'owner x\n%s x\n%s x\n' "$(tok writer)" "$(tok ro)" >"$K/conformance.tokens"; chmod 600 "$K/conformance.tokens"
  CONFORMANCE_ADMIN_TOKEN=$(tok owner) bash "$root/tests/m1/wp6/conformance/run.sh" "$E" --git "${GITV:-2.56.0}" --slots ob/main,ob/bf16 \
    --tokens "$K/conformance.tokens" --out "$O/t" ${TESTS:+--tests "$TESTS"} >"$O/t.log" 2>&1
  # conformance/run.sh exits 0 whatever git's tests did; its report's total row is the oracle's answer. A fail is a
  # test that used only what a hosted service offers (report.py), so any is a FAIL here.
  tot=$(grep '^| total ' "$O/t/report.md" 2>/dev/null)
  tfails=$(awk -F'|' '{gsub(/ /, "", $6); print $6}' <<<"$tot")
  rc=1; [ -n "$tot" ] && [ "$tfails" = 0 ] && rc=0
  result t $rc "run, pass, fail, n/a, skip: $(awk -F'|' '{print $4","$5","$6","$7","$8}' <<<"$tot" | tr -d ' ')"
fi
if want gh; then
  GH_TOKEN_OWNER=$(tok owner) bash "$here/gh.sh" $HOST ob/r "$K/gh" >"$O/gh.log" 2>&1
  rc=$?; result gh $rc "$(grep -c '^ok' "$O/gh.log") ok, $(grep -c '^FAIL' "$O/gh.log") fail"
fi
if want octokit; then
  OB_TOKEN=$(tok owner) NODE_PATH=$root/tests/m0/wp15/node_modules node "$here/octokit.mjs" "$E" ob r >"$O/octokit.log" 2>&1
  rc=$?; result octokit $rc "$(grep -c '^ok' "$O/octokit.log") ok, $(grep -c '^FAIL' "$O/octokit.log") fail"
fi
if want tf; then
  TFB=${TERRAFORM:-$(command -v terraform || true)}
  if [ -z "$TFB" ]; then
    curl -sfLo "$B/tf.zip" https://releases.hashicorp.com/terraform/1.17.1/terraform_1.17.1_linux_amd64.zip \
      && python3 -c 'import sys, zipfile; zipfile.ZipFile(sys.argv[1]).extractall(sys.argv[2])' "$B/tf.zip" "$B" \
      && chmod +x "$B/terraform" && TFB=$B/terraform
  fi
  TERRAFORM=$TFB GITHUB_TOKEN=$(tok owner) bash "$here/tf/run.sh" $HOST ob r "$B/tfwork" >"$O/tf.log" 2>&1
  rc=$?; result tf $rc "$(grep -E '^(ok|FAIL)' "$O/tf.log" | tr '\n' ';' | cut -c1-200)"
fi
if want ssh && [ -z "${HOSTED:-}" ]; then
  GH_TOKEN_OWNER=$(tok owner) bash "$here/ssh.sh" $HOST ob/r ob/main $SSHE $SSHP "$B/ssh" >"$O/ssh.log" 2>&1
  rc=$?; result ssh $rc "$(grep -c '^ok' "$O/ssh.log") ok, $(grep -c '^FAIL' "$O/ssh.log") fail"
fi
# After the client oracles and before the byte diff, so it sees every exchange a client made and none of bytediff.py's,
# which replays captured gh documents with placeholder variables (`repo:o/r`, `PR_1`).
if want validate; then
  python3 "$here/cases.py" "$GHES/ghes-3.22.json" "$O/exchanges.jsonl" "$O/cases" >"$O/validate.log" 2>&1 \
    && "$PY" "$root/crates/api/gh/validate.py" "$GHES/ghes-3.22.json" "$GHES/schema.docs-enterprise.graphql" "$O/cases" \
      >>"$O/validate.log" 2>&1
  rc=$?; result validate $rc "$(head -1 "$O/validate.log"); $(tail -1 "$O/validate.log")"
fi
if want bytediff; then
  printf 'owner %s\nwriter %s\n' "$(tok owner)" "$(tok writer)" >"$K/bytediff.tokens"; chmod 600 "$K/bytediff.tokens"
  for run in a b; do
    GRAFT_EDGE=$E BYTEDIFF_OWNER=ob BYTEDIFF_REPOS=r BYTEDIFF_TOKENS=$K/bytediff.tokens BYTEDIFF_TOKEN_NAMES="owner writer" \
      python3 "$root/tests/am1/hosted/bytediff.py" run "$O/bytediff-$run" 2 >>"$O/bytediff.log" 2>&1
  done
  GRAFT_EDGE=$E python3 "$root/tests/am1/hosted/bytediff.py" diff "$O/bytediff-a" "$O/bytediff-b" >>"$O/bytediff.log" 2>&1
  rc=$?; result bytediff $rc "$(tail -1 "$O/bytediff.log")"
fi

if [ -z "${HOSTED:-}" ]; then
  n=$(grep -c 'out of bounds\|RuntimeError\|panicked' "$B/workerd.log"); echo "wasm traps: $n"; [ "$n" = 0 ] || fails=$((fails + 1))
fi
[ $fails = 0 ] && echo PASS || { echo "FAIL: $fails"; exit 1; }
