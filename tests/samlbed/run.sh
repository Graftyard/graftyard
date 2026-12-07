#!/usr/bin/env bash
# samlbed: M7-WP14's instance SAML sign-in through the edge's own wasm in local workerd, at $0. It reuses coldwrite's
# bed (`tests/coldwrite`: three site scripts on the site's head build, its member stand-in and front) with one edge
# script on the head build, as signinbed does, with FORMATS_ENABLED adding signinbed's Tokens 0x11.2, Authz 0x12.19
# and Identity 0x14.7, then SAML's Tokens 0x11.7 (the replay row), Authz 0x12.24 (`SamlWith`), Identity 0x14.10
# (`SamlSignIn`), and Names 0x10.5 (the reserved `saml` and `sso`). `drive.mjs` seeds the install org's site admin, a
# user and an org through the edge's `/_bed/identity`, configures SAML as the site admin, and drives `/sso`,
# `/saml/metadata` and `/saml/consume` with responses `sign.py` signs with the SAML corpus's TEST-ONLY IdP key
# (`crates/identity/tests/saml/idp-key.pem`), checking every answer (see its header). Exits 1 on any other.
#   bash tests/samlbed/run.sh              # build site and edge into B (default /tmp/samlb), serve, drive, stop
#   B=<dir> bash tests/samlbed/run.sh      # reuse builds already in <dir>/{site,edge}
#   DRIVE=<cmd> bash tests/samlbed/run.sh  # run <cmd> <front url> <bed dir> on the bed instead of drive.mjs
#   EXTRA_FORMATS=18.26 ...                 # more formats in FORMATS_ENABLED (tests/scimbed)
#   EXTRA_PY=<file> ...                     # a Python file run on coldwrite's run.sh text `r` and the bed dir `b`
#                                           # before it is written, to add scripts and bindings (tests/ldapbed)
# Needs worker-build, tests/m0's wrangler, and /tmp/samlvenv (signxml; see tests/samlcorpus/gen.py). Builds share
# CARGO_TARGET_DIR (default <repo>/target-eb, the main checkout's).
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../.." && pwd); cw=$root/tests/coldwrite
P=${P:-8796}; W=${WRANGLER:-$root/tests/m0/node_modules/.bin/wrangler}
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$(cd "$root" && cd "$(git rev-parse --git-common-dir)/.." && pwd)/target-eb}
[ -x "$W" ] || { echo "no wrangler at $W"; exit 1; }
[ -x "${SAML_PY:-/tmp/samlvenv/bin/python}" ] || { echo "no signxml venv; see tests/samlcorpus/gen.py"; exit 1; }
B=${B:-/tmp/samlb}; mkdir -p "$B"; cp "$cw/site.mjs" "$B/"
build() { (cd "$root/workers/$1" && worker-build --release --out-dir "$B/$1" --features test-faults) >"$B/build-$1.log" 2>&1 \
  || { tail -20 "$B/build-$1.log"; exit 1; }; }
[ -f "$B/site/index.js" ] || build site
[ -f "$B/edge/index.js" ] || build edge
ln -sfn "$B/site" "$B/out"
python3 - "$cw" "$B" "$root" "${EXTRA_FORMATS:-}" "${EXTRA_PY:-}" <<'PY' || exit 1
import sys
cw, b, root, extra, extra_py = sys.argv[1:]
def edit(text, old, new):
    assert text.count(old) == 1, f"not found once: {old!r}"
    return text.replace(old, new)
d = open(f"{cw}/driver.mjs").read()
d = edit(d, "    return env[`EDGE${n}`].fetch(req);\n",
         '    if (req.headers.get("x-cw-host")) { url.hostname = "cw.example"; '
         "return env[`EDGE${n}`].fetch(new Request(url, req)); }\n    return env[`EDGE${n}`].fetch(req);\n")
open(f"{b}/driver.mjs", "w").write(d)
r = open(f"{cw}/run.sh").read()
r = edit(r, '32.12,32.14,18.3"', '32.12,32.14,18.3,17.2,18.19,20.7,17.7,18.24,20.10,16.5' + (f',{extra}' if extra else '') + '"')
r = edit(r, 'here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../.." && pwd)', f"here={cw}; root={root}")
r = edit(r, 'B=${B:-$(mktemp -d)}; cp "$here"/site.mjs "$here"/driver.mjs "$B/"', 'B=${B:-$(mktemp -d)}')
if extra_py:
    exec(open(extra_py).read())
open(f"{b}/bed.sh", "w").write(r)
PY
rm -rf "$B/state" "$B/seed.json"
P=$P B=$B EDGES=1 KEEP=1 bash "$B/bed.sh" >"$B/bed.log" 2>&1; tail -3 "$B/bed.log"
pid=$(pgrep -f -n "wrangler dev --port $P ")
stop() { [ -n "$pid" ] && { kill -- -"$pid" 2>/dev/null || kill "$pid" 2>/dev/null; }; }
trap stop EXIT
[ -f "$B/seed.json" ] || { echo "the bed did not seed"; exit 1; }
# DRIVE: another driver on this bed, run as `$DRIVE <front url> <bed dir>` instead of drive.mjs (tests/m7/wp14/localrun.sh).
${DRIVE:-node "$here/drive.mjs"} "http://127.0.0.1:$P" "$B"; r=$?
echo "samlbed: $([ $r = 0 ] && echo PASS || echo FAIL)"
[ $r = 0 ]
