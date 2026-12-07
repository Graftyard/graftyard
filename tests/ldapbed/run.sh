#!/usr/bin/env bash
# ldapbed: M7-WP14's instance LDAP (`workers/edge/src/ldap.rs`, `graftyard_identity::ldap`) through the edge's own
# wasm in local workerd, at $0, against a real directory. It is samlbed's bed (`tests/samlbed/run.sh`: coldwrite's
# three site scripts and one edge script on the head builds) with Authz 0x12.26 (`LdapWith`) and Identity 0x14.11
# (`LdapSignIn`) also enabled, and a stand-in `graft-ops` (`OPS`) whose `/wrap` and `/unwrap` seal the search user's
# password with a bed key, as the real one does under `SecretsWrapKey`. The directory is GLAuth (one static Go binary,
# `GLAUTH`, default /tmp/ldapbed-bin/glauth-linux-amd64; `gh release download GLAuth-v2.5.5 -R glauth/glauth -p
# glauth-linux-amd64`) on loopback with a plain listener (with StartTLS) and an LDAPS one, under a throwaway test CA
# that workerd trusts through NODE_EXTRA_CA_CERTS. Local workerd's `connect()` reaches loopback; Cloudflare's does not
# (`design/SHARED.md`, "Instance LDAP"). `drive.mjs` checks every answer (see its header). Exits 1 on any other, or
# on a wasm trap.
#   bash tests/ldapbed/run.sh              # build site and edge into B (default /tmp/ldapb), serve, drive, stop
#   B=<dir> bash tests/ldapbed/run.sh      # reuse builds already in <dir>/{site,edge}
# Needs what samlbed needs (worker-build, tests/m0's wrangler, /tmp/samlvenv), openssl, and GLAuth.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../.." && pwd)
export B=${B:-/tmp/ldapb}; mkdir -p "$B"
G=${GLAUTH:-/tmp/ldapbed-bin/glauth-linux-amd64}
[ -x "$G" ] || { echo "no GLAuth at $G (see this file's header)"; exit 1; }
L=$B/ldap; rm -rf "$L"; mkdir -p "$L"
# A test CA and a server certificate for 127.0.0.1 and localhost, made fresh per run and never kept.
openssl req -x509 -newkey rsa:2048 -nodes -days 2 -subj "/CN=ldapbed test CA" -keyout "$L/ca.key" -out "$L/ca.pem" \
  -addext basicConstraints=critical,CA:TRUE -addext keyUsage=critical,keyCertSign >/dev/null 2>&1 || exit 1
openssl req -newkey rsa:2048 -nodes -subj "/CN=localhost" -keyout "$L/srv.key" -out "$L/srv.csr" >/dev/null 2>&1
printf 'subjectAltName=DNS:localhost,IP:127.0.0.1\nextendedKeyUsage=serverAuth\n' >"$L/ext"
openssl x509 -req -in "$L/srv.csr" -CA "$L/ca.pem" -CAkey "$L/ca.key" -CAcreateserial -days 2 -extfile "$L/ext" \
  -out "$L/srv.pem" >/dev/null 2>&1 || exit 1
LP=${LDAP_PORT:-3893}; LSP=${LDAPS_PORT:-3894}
python3 "$here/directory.py" "$L" "$LP" "$LSP" || exit 1
"$G" -c "$L/glauth.cfg" >"$L/glauth.log" 2>&1 &
GP=$!
trap 'kill $GP 2>/dev/null' EXIT
for _ in $(seq 20); do grep -q 'LDAPS server listening' "$L/glauth.log" && break; sleep 0.5; done
grep -q 'LDAPS server listening' "$L/glauth.log" || { tail "$L/glauth.log"; exit 1; }
export NODE_EXTRA_CA_CERTS=$L/ca.pem
cat >"$B/ops.mjs" <<'EOF'
// The bed's `graft-ops`: `/wrap` seals a secret as `Wrapped` (slot 0, a fresh nonce, AES-256-GCM under the bed's
// fixed TEST-ONLY key), and `/unwrap` opens it, answering hex, as the real one does under `SecretsWrapKey`. The key is
// imported inside the request: workerd refuses I/O objects made in one request and used in another.
const RAW = new Uint8Array(32).fill(7);
const hex = (b) => [...new Uint8Array(b)].map((x) => x.toString(16).padStart(2, "0")).join("");
export default {
  async fetch(req) {
    const path = new URL(req.url).pathname;
    const k = await crypto.subtle.importKey("raw", RAW, "AES-GCM", false, ["encrypt", "decrypt"]);
    if (path === "/wrap") {
      const { secret } = await req.json();
      const nonce = crypto.getRandomValues(new Uint8Array(12));
      const ct = await crypto.subtle.encrypt({ name: "AES-GCM", iv: nonce }, k, new TextEncoder().encode(secret));
      return Response.json({ slot: 0, nonce: [...nonce], ciphertext: [...new Uint8Array(ct)] });
    }
    if (path === "/unwrap") {
      const w = await req.json();
      try {
        const pt = await crypto.subtle.decrypt({ name: "AES-GCM", iv: new Uint8Array(w.nonce) }, k, new Uint8Array(w.ciphertext));
        return Response.json({ secret: hex(pt) });
      } catch { return new Response("not ours", { status: 422 }); }
    }
    return new Response("{}", { status: 404 });
  },
};
EOF
cat >"$B/extra.py" <<'EOF'
json_ops = '{"name": "lb-ops", "main": "%s/ops.mjs", "compatibility_date": "2026-10-01"}' % b
open(f"{b}/w-ops.json", "w").write(json_ops)
r = edit(r, '        "r2_buckets": buckets,\n    }, open(f"{b}/w-edge{n}.json", "w"))',
         '        "r2_buckets": buckets, "services": [{"binding": "OPS", "service": "lb-ops"}],\n'
         '    }, open(f"{b}/w-edge{n}.json", "w"))')
r = edit(r, 'for n in $(seq 0 $((EDGES - 1))); do cfgs+=(-c "$B/w-edge$n.json"); done',
         'for n in $(seq 0 $((EDGES - 1))); do cfgs+=(-c "$B/w-edge$n.json"); done\ncfgs+=(-c "$B/w-ops.json")')
EOF
LDAP_PORT=$LP LDAPS_PORT=$LSP EXTRA_PY=$B/extra.py EXTRA_FORMATS=18.26,20.11 DRIVE="node $here/drive.mjs" \
  bash "$root/tests/samlbed/run.sh"; r=$?
n=$(grep -c 'out of bounds\|RuntimeError' "$B/dev.log")
echo "wasm traps: $n"; [ "$n" = 0 ] || r=1
echo "ldapbed: $([ $r = 0 ] && echo PASS || echo FAIL)"
[ $r = 0 ]
