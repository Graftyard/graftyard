#!/usr/bin/env bash
# ghesdocs: `docs/ghes-migration.md` followed step by step against a local evaluation install, at $0 (M8-WP8). The
# install is evalbed's (`tests/evalbed/run.sh`: `init --evaluation`, site 0 alone, `genesis`, `sign`, `evaluation
# bundle`, `start.sh`, `install`) with the product site and edge and importbed's formats (32.56 and 32.59 among them).
# Nothing is seeded behind the product: the first site admin comes from `docs/admin-guide.md`, "The first site admin"
# (`admin name-install`, `admin account` twice, each sent with `import send`), under the login `m7yc`, whom the archive
# also names, so step 1's `accounts.json` maps one login. Then the guide's steps 1 to 5 run as written on
# `tests/importbed/archive.py`'s synthetic archive, and "Checking the import" reads the result as the admin, through
# the REST routes gh's `issue list` and `pr list` call and a real `git clone`.
# What a synthetic archive cannot settle stays open: F253 needs a real `ghe-migrator` export.
# Needs what evalbed needs. PREBUILT=<dir> takes site/ and edge/ (both product builds) from <dir>; KEEP=1 leaves it up.
#   bash tests/m8/ghesdocs/run.sh
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../../.." && pwd)
P=${P:-8907}; PP=${PP:-8881}; BP=${BP:-8910}; SP=${SP:-8941}
WD=$root/tests/m0/node_modules/.bin/workerd
[ -x "$WD" ] || { echo "no workerd under tests/m0 (npm ci in tests/m0)"; exit 1; }
HOST=ghesdocs.test
B=${B:-$(mktemp -d)}; mkdir -p "$B/k" "$B/run" "$B/builds/evaluation"; chmod 700 "$B/k" "$B/run"
build() { (cd "$root/workers/$1" && worker-build --release --out-dir "$B/builds/$1") >"$B/build-$1.log" 2>&1 \
  || { tail -20 "$B/build-$1.log"; exit 1; }; }
if [ -n "${PREBUILT:-}" ]; then cp -r "$PREBUILT/site" "$PREBUILT/edge" "$B/builds/"
else build site; build edge; fi
cp "$root"/workers/evaluation/*.mjs "$B/builds/evaluation/"
(cd "$root/containers/git/server" && go build -o "$B/shard-server" .) || exit 1
cd "$root" || exit 1
cargo build -q -p graftyard -p graftyard-lifeboat --bin graftyard --bin graft-blob || exit 1
G=$root/target/debug/graftyard
NO_PROXY="${NO_PROXY:-${no_proxy:-}}"; NO_PROXY="${NO_PROXY:+$NO_PROXY,}localhost,127.0.0.1,$HOST"
export NO_PROXY no_proxy="$NO_PROXY"
getent hosts $HOST >/dev/null || echo "127.0.0.1 $HOST # ghesdocs" | sudo -n tee -a /etc/hosts >/dev/null \
  || { echo "cannot add $HOST to /etc/hosts (sudo -n)"; exit 1; }
SPID=""
cleanup() {
  s=$?
  [ -n "${KEEP:-}" ] && { echo "KEEP: start.sh $SPID in $B"; return; }
  [ -n "$SPID" ] && kill -- -"$SPID" 2>/dev/null; wait 2>/dev/null
  sudo -n sed -i '/# ghesdocs$/d' /etc/hosts
  rm -rf "$B"; exit $s
}
trap cleanup EXIT
ok=1
pass() { echo "ok    $*"; }
fail() { echo "FAIL  $*"; ok=0; }
E=http://$HOST:$P

# ---- the evaluation install, as evalbed makes it (no doc covers this part yet)
W=$B/op; mkdir -p "$W"; chmod 700 "$W"; cd "$W" || exit 1
openssl genpkey -algorithm ed25519 -out customer.key 2>/dev/null; openssl pkey -in customer.key -pubout -out customer.pub 2>/dev/null
openssl genpkey -algorithm ed25519 -out release.key 2>/dev/null; openssl pkey -in release.key -pubout -out release.pub 2>/dev/null
"$G" init --account local --zone $HOST --customer-key customer.pub --evaluation >/dev/null || exit 1
# `init` writes no site; an evaluation install's one site is site 0 on this host, written by hand as evalbed does.
grep -v '^sites = \[\]$' install.toml | grep -v '^rtt = \[\]$' >install.t && mv install.t install.toml
printf '\n[[sites]]\nid = 0\nscript = "ghesdocs-0"\naccount = "local"\nregion = "enam"\nbucket = "ghesdocs-0"\nspare = false\n[sites.link.binding]\nmember_class = "Member"\n' >>install.toml
"$G" genesis --out genesis.unsigned --release-key release.pub --offline-keys >/dev/null || exit 1
"$G" sign genesis.unsigned --out genesis.signed --key customer.key >/dev/null || exit 1
"$G" evaluation bundle --genesis genesis.signed --builds "$B/builds" --listen 127.0.0.1:$P --pump 127.0.0.1:$PP \
  --blob 127.0.0.1:$BP --blob-root "$B/run/blob" --shard "$B/shard-server" --shard-listen 127.0.0.1:$SP \
  --shard-data "$B/run/git" --workerd "$WD" --state "$B/run/state" --formats "$(cat "$root/tests/importbed/formats.txt")" \
  --out "$B/run/config.capnp" || exit 1
{ WORKERD=$WD setsid "$B/run/start.sh" >"$B/workerd.log" 2>&1 & SPID=$!; }
for _ in $(seq 120); do curl -s -m 2 -o /dev/null "$E/api/v3/meta" && break; sleep 0.5; done
"$G" install --genesis genesis.signed --edge "$E" || { tail -30 "$B/workerd.log"; exit 1; }

# ---- "Before you start": default_placement
"$G" placement set default solo --sites 0 && pass "placement set default solo --sites 0" || fail "placement set default"

# ---- the first site admin, from docs/admin-guide.md
send() { "$G" import send "$1" --key customer.key --edge "$E" >"$B/send.log" 2>&1 || { fail "import send $1: $(tail -3 "$B/send.log")"; return 1; }; }
outs() { python3 -c 'import json,sys; print(json.dumps([o.get("ok", {}).get("out") if o else None for o in json.load(open(sys.argv[1]))["outcomes"]]))' "$1"; }
"$G" admin name-install --login ghe && send name-install.json && pass "name-install: $(outs name-install.sent.json)"
"$G" admin account --login m7yc --out claim.json && send claim.json || exit 1
ADMIN=$(python3 -c 'import json; print(json.load(open("claim.sent.json"))["outcomes"][0]["ok"]["out"]["Account"])') \
  || { fail "claim.sent.json has no account: $(cat claim.sent.json)"; exit 1; }
"$G" admin account --login m7yc --id "$ADMIN" --site-admin --token-out admin.pat --out account.json && send account.json || exit 1
api() { curl -s -m 120 -H @<(printf 'authorization: token %s\n' "$(cat admin.pat)") -H 'user-agent: ghesdocs' "$@"; }
me=$(api "$E/api/v3/user")
[ "$(echo "$me" | python3 -c 'import json,sys; print(json.load(sys.stdin).get("login"))' 2>/dev/null)" = m7yc ] \
  && pass "admin m7yc ($ADMIN) reads /user with the --token-out token" || fail "GET /user: ${me:0:300}"

# ---- the archive
python3 "$root/tests/importbed/archive.py" "$B/arc" "$E/hook" >/dev/null || exit 1
cp "$B/arc/archive.tar.gz" .

# ---- step 1: map the accounts that already exist
printf '{"m7yc": %s}\n' "$ADMIN" >accounts.json
# ---- step 2: claims
"$G" import ghes archive.tar.gz --source m7yo/tool --accounts accounts.json >"$B/ghes1.log" 2>&1 || { fail "import ghes (claims): $(cat "$B/ghes1.log")"; exit 1; }
send import/claims.json || exit 1
# The guide: each answer's {"ok": {"out": {"Account": id}}} into claimed.json, keyed by the login in lower case.
python3 - <<'PY' || { fail "claimed.json from import/claims.sent.json"; exit 1; }
import json
reqs = json.load(open("import/claims.json")); done = json.load(open("import/claims.sent.json"))["outcomes"]
json.dump({q["cmd"]["op"]["ClaimLogin"]["login"].lower(): d["ok"]["out"]["Account"] for q, d in zip(reqs, done)},
          open("claimed.json", "w"))
PY
pass "step 2: claimed $(cat claimed.json)"
# ---- step 3: accounts and the repository
"$G" import ghes archive.tar.gz --source m7yo/tool --accounts accounts.json --claimed claimed.json >"$B/ghes2.log" 2>&1 \
  || { fail "import ghes (accounts): $(cat "$B/ghes2.log")"; exit 1; }
# An evaluation install cannot enable the audit formats (16.3, 17.3, 18.4: no site reports a release), so no finisher
# completes a CreateRepoWith sent through the import route, and step 4's uploads answer 503 "no RepoOwner row". The
# guide's other path: the accounts stage up to its create, the empty repository created through the API by an admin
# of the owner org (m7yc, made one by the stage), then the whole stage, whose create answers Taken.
n=$(python3 -c 'import json; print([i for i, q in enumerate(json.load(open("import/accounts.json"))) if q["op"].startswith("CreateRepoWith")][0])')
"$G" import send import/accounts.json --key customer.key --edge "$E" --to "$n" >"$B/send.log" 2>&1 || { fail "accounts.json --to $n: $(tail -3 "$B/send.log")"; exit 1; }
made=$(api -X POST "$E/api/v3/orgs/m7yo/repos" -d '{"name": "tool", "private": true}' -w ' %{http_code}')
REPO=$(echo "${made% *}" | python3 -c 'import json,sys; print(json.load(sys.stdin)["id"])' 2>/dev/null) \
  && pass "step 3: POST /orgs/m7yo/repos as m7yc created repository $REPO (${made##* })" || { fail "create: ${made:0:300}"; exit 1; }
send import/accounts.json || exit 1
last=$(python3 -c 'import json; print(json.dumps(json.load(open("import/accounts.sent.json"))["outcomes"][-1]))')
echo "$last" | grep -q Taken && pass "step 3: the stage's CreateRepoWith answered Taken" || fail "CreateRepoWith: $last"
# ---- step 4: the owner's teams and the repository's records
"$G" import ghes archive.tar.gz --source m7yo/tool --accounts accounts.json --claimed claimed.json --repo "$REPO" \
  --host $HOST:$P >"$B/ghes3.log" 2>&1 || { fail "import ghes (records): $(cat "$B/ghes3.log")"; exit 1; }
send import/owner.json && pass "step 4: owner.json sent"
t0=$SECONDS
send import/requests.json && pass "step 4: requests.json sent in $((SECONDS - t0)) s"
refused=$(python3 -c 'import json; print(sum(1 for d in json.load(open("import/requests.sent.json"))["outcomes"] if not d or "refused" in d))')
[ "$refused" = 0 ] && pass "every import step committed" || fail "$refused import steps refused or missing"
# ---- step 5: reissue.json
python3 -c 'import json; v=json.load(open("import/reissue.json")); assert len(v) >= 4, v' 2>/dev/null \
  && pass "step 5: import/reissue.json lists $(python3 -c 'import json; print(len(json.load(open("import/reissue.json"))))') users" \
  || fail "import/reissue.json: $(head -c 300 import/reissue.json 2>&1)"
sleep 10

# ---- "Checking the import"
R=$E/api/v3/repos/m7yo/tool
python3 - "$(api "$R/issues?state=all&per_page=100")" "$B/arc/expect.json" <<'PY' && pass "issues and pull requests keep numbers, titles, states and authors" || fail "issues differ"
import json, sys
got = sorted((i["number"], i["title"], i["state"] == "closed", (i.get("user") or {}).get("login")) for i in json.loads(sys.argv[1]))
want = sorted((i["number"], i["title"], i["closed"], i["user"]) for i in json.load(open(sys.argv[2]))["issues"])
print("  got ", got); print("  want", want); sys.exit(got != want)
PY
p3=$(api "$R/pulls/3" | python3 -c 'import json,sys; v=json.load(sys.stdin); print(v.get("merged"), v.get("merge_commit_sha"))' 2>/dev/null)
[ "$p3" = "True $(python3 -c 'import json,sys; print([i for i in json.load(open(sys.argv[1]))["issues"] if i["number"] == 3][0]["merge_commit_sha"])' "$B/arc/expect.json")" ] \
  && pass "#3 is merged with the GHES merge commit" || fail "#3: $p3"
creds=$W/git-creds; printf 'http://m7yc:%s@%s:%s\n' "$(cat admin.pat)" $HOST $P >"$creds"; chmod 600 "$creds"
if GIT_TERMINAL_PROMPT=0 git -c credential.helper="store --file=$creds" clone -q "$E/m7yo/tool.git" "$B/clone" 2>"$B/clone.log"; then
  python3 - "$B/clone" "$B/arc/expect.json" <<'PY' && pass "git clone shows the archive's branches and tags" || fail "refs differ"
import json, subprocess, sys
out = subprocess.run(["git", "-C", sys.argv[1], "for-each-ref", "--format=%(objectname) %(refname)", "refs/remotes/origin", "refs/tags"],
                     capture_output=True, text=True).stdout.split("\n")
got = {r.replace("refs/remotes/origin/", "refs/heads/"): o for o, r in (l.split() for l in out if l) if not r.endswith("/HEAD")}
want = json.load(open(sys.argv[2]))["refs"]
print("  got ", sorted(got.items())); sys.exit(got != want)
PY
else fail "git clone: $(tail -3 "$B/clone.log")"; fi
rel=$(api "$R/releases/tags/v1.0" | python3 -c 'import json,sys; v=json.load(sys.stdin); print(v.get("tag_name"), [a["name"] for a in v.get("assets", [])])' 2>/dev/null)
[ "$rel" = "v1.0 ['tool.tgz']" ] && pass "release v1.0 with tool.tgz" || fail "release: $rel"
lab=$(api "$R/labels" | python3 -c 'import json,sys; print([l["name"] for l in json.load(sys.stdin)])' 2>/dev/null)
ms=$(api "$R/milestones?state=all" | python3 -c 'import json,sys; print([m["title"] for m in json.load(sys.stdin)])' 2>/dev/null)
[ "$lab" = "['bug']" ] && [ "$ms" = "['v1']" ] && pass "labels $lab, milestones $ms" || fail "labels $lab, milestones $ms"
bp=$(api -o /dev/null -w '%{http_code}' "$R/branches/main/protection")
[ "$bp" = 200 ] && pass "main's branch protection reads 200" || fail "branch protection: $bp"
sha=$(python3 -c 'import json,sys; print([a for a in json.load(open(sys.argv[1]))["attachments"] if a["name"] == "shot.png"][0]["sha256"])' "$B/arc/expect.json")
code=$(api -o "$B/shot" -w '%{http_code}' "$E/m7yo/tool/files/$sha/shot.png")
[ "$code" = 200 ] && [ "$(sha256sum <"$B/shot" | cut -d' ' -f1)" = "$sha" ] && pass "the attachment opens from its rewritten link" \
  || fail "attachment: $code"
hooks=$(api "$R/hooks" | python3 -c 'import json,sys; v=json.load(sys.stdin); print(len(v), v[0]["id"] if v else "")' 2>/dev/null)
read -r nh hid <<<"$hooks"
nd=$(api "$R/hooks/$hid/deliveries" | python3 -c 'import json,sys; print(len(json.load(sys.stdin)))' 2>/dev/null)
[ "$nh" = 1 ] && [ "$nd" = 0 ] && pass "the webhook came over, with no delivery" || fail "hooks $hooks, deliveries $nd"
runs=$(api -o /dev/null -w '%{http_code}' "$E/api/graftyard/v1/repos/m7yo/tool/actions/runs")
echo "  /api/graftyard/v1 runs list: $runs"

n=$(grep -c 'out of bounds\|RuntimeError\|panicked' "$B/workerd.log"); echo "wasm traps: $n"; [ "$n" = 0 ] || ok=0
[ $ok = 1 ] && echo PASS || { echo FAIL; exit 1; }
