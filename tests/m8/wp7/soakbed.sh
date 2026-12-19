#!/usr/bin/env bash
# soakbed: LR-7's step 1 tools (`tests/m8/results/m8-wp7-plan.md`) dry-run against a local install, at $0. migbed's bed
# (`tests/migbed/run.sh`: three site scripts of the site's own build and one edge of the edge's own build, test-faults,
# in local workerd) with importbed's formats less the job `GITHUB_TOKEN`'s (graft-ops `/mint`, which the bed has not
# got), push triggers and the run service's key as envbed sets them, and a stand-in graft-ops (`OPS` on the edge and
# every site, ldapbed's: `/wrap` and `/unwrap` under a fixed TEST-ONLY key) so a hook with a secret is stored and
# delivered signed. `soakbed.mjs` drives it (see its header).
#   bash tests/m8/wp7/soakbed.sh                 # build site and edge, serve, drive, stop
#   B=<dir> bash tests/m8/wp7/soakbed.sh         # reuse builds in <dir>/{site,edge}
# Needs what envbed needs with RUNNER (an unpacked actions/runner 2.338.2, default /home/user/bedtmp/runner),
# `cargo build -p graftyard` (target/debug/graftyard) and `sudo -n` for the runner's HTTPS name.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../../.." && pwd)
export B=${B:-$(mktemp -d)}; mkdir -p "$B"
export FORMATS="$(tr ',' '\n' <"$root/tests/importbed/formats.txt" | grep -vxE '21\.5|18\.14' | paste -sd,)"
export SITE_VARS='{"GRAFTYARD_ACTIVITY": "1", "GRAFTYARD_PUSH_TRIGGER": "1", "GRAFTYARD_HOST": "mb.example"}'
export RUN_KEY=1 LOCAL_HOST=mb.example RUNNER=${RUNNER:-/home/user/bedtmp/runner}
export RUN_KEY_HEX=$(python3 -c 'import os; print(os.urandom(32).hex())')
pub=$(python3 -c 'import sys; from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey as K
from cryptography.hazmat.primitives import serialization as s
k = K.from_private_bytes(bytes.fromhex(sys.argv[1])).public_key()
print(k.public_bytes(s.Encoding.Raw, s.PublicFormat.Raw).hex())' "$RUN_KEY_HEX") || exit 1
export EDGE_VARS="{\"RUN_SERVICE_PUBLIC\": \"$pub\"}"
cat >"$B/ops.mjs" <<'EOF'
// The bed's graft-ops (ldapbed's): `/wrap` seals a secret as `Wrapped` (slot 0, a fresh nonce, AES-256-GCM under a
// fixed TEST-ONLY key) and `/unwrap` opens it, answering hex, as the real one does under `SecretsWrapKey`.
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
echo "{\"name\": \"mb-ops\", \"main\": \"$B/ops.mjs\", \"compatibility_date\": \"2026-10-01\"}" >"$B/w-ops.json"
export EXTRA_CFG="$B/w-ops.json" SERVICES='[{"binding": "OPS", "service": "mb-ops"}]'
export DRIVER=${DRIVER:-"d() { node $here/soakbed.mjs \"\$1\" \"\$2\"; }; d"}
exec bash "$root/tests/migbed/run.sh"
