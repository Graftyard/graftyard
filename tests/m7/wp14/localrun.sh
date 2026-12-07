#!/usr/bin/env bash
# BF-86's SAML row's driver (`saml.spec.mjs`) proven at $0: the edge's and sites' own wasm in local workerd
# (`tests/samlbed/run.sh`'s bed, its builds in B, default /tmp/samlb, port P 8796) with a mock IdP (`mockidp.mjs`)
# in place of Okta. In order: samlbed's bed comes up and seeds (coldwrite's install org, `authz:1`), then, as its
# DRIVE, this script again with --drive: `localadmin.mjs` seeds the site admin and its PAT (graft-m4a has its own),
# `seed.mjs` seeds alice with a web password, the mock IdP and the TLS front start, and the spec runs in Chromium
# with SAML_INSECURE=1. Every process this starts is stopped at the end (the bed's wrangler by samlbed's own trap).
#
# How the browser reaches the bed: the edge serves only its host `cw.example`, over https (the SP is
# `https://cw.example`, the session cookie is `__Host-`). `front.mjs` serves https on 127.0.0.1:$FP with a
# self-signed certificate for cw.example and passes each request to the bed's front (127.0.0.1:$P) with `x-cw-host`,
# which samlbed's driver edit turns into the host name `cw.example`. Chromium is launched with
# `--host-resolver-rules=MAP cw.example:443 127.0.0.1:$FP`, so the page's origin is `https://cw.example` and every
# cookie and redirect is the edge's own. Node's fetch (SAML_API) calls `https://127.0.0.1:$FP` directly. The mock IdP
# serves https on `https://localhost:$IP` (the edge requires an https `sso_url`).
#   bash tests/m7/wp14/localrun.sh            # bed up, seed, IdP and front, spec, stop
#   B=<dir> bash tests/m7/wp14/localrun.sh    # builds in <dir>/{site,edge} (built there when missing, ~15-25 min)
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../../.." && pwd)
export B=${B:-/tmp/samlb} P=${P:-8796} FP=${FP:-8443} IP=${IP:-8798}

if [ "${1:-}" != "--drive" ]; then
  [ -x "$here/node_modules/.bin/playwright" ] || { echo "run: (cd $here && PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD=1 npm ci)"; exit 1; }
  DRIVE="bash $here/localrun.sh --drive" bash "$root/tests/samlbed/run.sh"
  exit $?
fi

# ---- --drive: on the bed samlbed just brought up; $2 is its bed dir ----
F=$2; D=$B/wp14; rm -rf "$D"; mkdir -p "$D/replies"; chmod 700 "$D"
pids=()
stop() { for p in "${pids[@]}"; do kill "$p" 2>/dev/null; wait "$p" 2>/dev/null; done; }
trap stop EXIT
(umask 077; sed -n 's/^BED_TOKEN=//p' "$B/.dev.vars" >"$D/bed.token")
node "$here/localadmin.mjs" "$F" "$D/bed.token" "$D" || exit 1
node "$here/front.mjs" "$FP" "$P" >"$D/front.log" 2>&1 & pids+=($!)
node "$here/mockidp.mjs" "$D/idp.json" --port "$IP" --sp cw.example >"$D/idp.log" 2>&1 & pids+=($!)
for _ in $(seq 30); do [ -s "$D/idp.json" ] && grep -q "front on" "$D/front.log" && break; sleep 1; done
[ -s "$D/idp.json" ] || { echo "the mock IdP did not start"; cat "$D/idp.log"; exit 1; }
grep -q "front on" "$D/front.log" || { echo "the front did not start"; cat "$D/front.log"; exit 1; }
NODE_TLS_REJECT_UNAUTHORIZED=0 SAML_ADMIN_TOKEN_FILE=$D/admin.pat \
  node "$here/seed.mjs" "https://127.0.0.1:$FP" "$D/bed.token" "$D" 2> >(grep -v NODE_TLS_REJECT_UNAUTHORIZED >&2) || exit 1
cd "$here" && SAML_EDGE=https://cw.example SAML_API=https://127.0.0.1:$FP SAML_HOST_RULES="MAP cw.example:443 127.0.0.1:$FP" \
  SAML_INSECURE=1 SAML_DIR=$D SAML_IDP=$D/idp.json SAML_ADMIN_TOKEN_FILE=$D/admin.pat SAML_BED_TOKEN_FILE=$D/bed.token \
  REPLIES=$D/replies NODE_NO_WARNINGS=1 ./node_modules/.bin/playwright test
