#!/usr/bin/env bash
# R47 (1)'s hosted read-back (`decisions/DECISIONS.md`, "`install-release`"; the lead's condition 1, 2026-12-09): one
# Wrangler deploy per deploy tool's module layout, with the same `unbundled` keys the tools set
# (`workers/site/modules.mjs`), to a throwaway script in the install account, then `include=modules` read back and
# compared byte for byte with the build's files, then the script deleted. No bindings: the layout is what is measured.
# Needs CLOUDFLARE_API_TOKEN and CLOUDFLARE_ACCOUNT_ID, and the five builds in place. Usage: bash tests/m7/r47/nbprobe.sh
set -uo pipefail
root=$(cd "$(dirname "$0")/../../.." && pwd); W=$root/tests/m0/node_modules/.bin/wrangler
API="https://api.cloudflare.com/client/v4/accounts/${CLOUDFLARE_ACCOUNT_ID:?}"
B=$(mktemp -d); trap 'rm -rf "$B"' EXIT
fail=0
# name, main, base dir, ESModule globs (JSON)
while read -r tool main base esm; do
  name="graft-nbprobe-$tool"
  ROOT=$root node -e '
    const [n, main, base, esm, out] = process.argv.slice(1);
    import(process.env.ROOT + "/workers/site/modules.mjs").then(({ unbundled }) => {
      require("fs").writeFileSync(out, JSON.stringify({ name: n, main, compatibility_date: "2026-10-01",
        workers_dev: false, preview_urls: false, ...unbundled(base, JSON.parse(esm)) }));
    });' "$name" "$root/$main" "$root/$base" "$esm" "$B/$tool.json"
  if ! (cd "$B" && "$W" deploy -c "$tool.json" >"$B/$tool.log" 2>&1); then
    echo "$tool: DEPLOY FAILED: $(grep -iE 'error' "$B/$tool.log" | head -2)"; fail=1; continue
  fi
  vid=$(curl -s -H "Authorization: Bearer $CLOUDFLARE_API_TOKEN" "$API/workers/scripts/$name/deployments" |
    jq -r '.result.deployments[0].versions[0].version_id')
  curl -s -H "Authorization: Bearer $CLOUDFLARE_API_TOKEN" \
    "$API/workers/workers/$name/versions/$vid?include=modules" >"$B/$tool.ver.json"
  python3 - "$B/$tool.ver.json" "$root/$base" "$root/$main" "$tool" <<'PY' || fail=1
import base64, hashlib, json, os, sys
v, base, main, tool = sys.argv[1:]
mods = json.load(open(v))["result"].get("modules") or []
got = {m["name"]: hashlib.sha256(base64.b64decode(m["content_base64"])).hexdigest() for m in mods}
want = {}
for name in got:
    p = os.path.join(base, name)
    want[name] = hashlib.sha256(open(p, "rb").read()).hexdigest() if os.path.isfile(p) else None
main_rel = os.path.relpath(main, base)
same = all(want[n] == got[n] for n in got) and main_rel in got
print(f"{tool}: {'BYTE-IDENTICAL' if same else 'DIFFERS'} {len(got)} modules: " +
      ", ".join(f"{n} {got[n][:12]}{'' if want[n] == got[n] else ' != ' + str(want[n])[:12]}" for n in sorted(got)))
sys.exit(0 if same else 1)
PY
  curl -s -X DELETE -H "Authorization: Bearer $CLOUDFLARE_API_TOKEN" "$API/workers/scripts/$name?force=true" |
    jq -r --arg n "$name" '"deleted \($n): \(.success)"'
done <<'EOF'
site workers/site/build/index.js workers/site/build []
sitessh workers/site/entry.mjs workers/site ["ssh.mjs","build/*.js"]
edge workers/edge/build/index.js workers/edge/build []
ops workers/ops/build/index.js workers/ops/build []
front workers/front/build/index.js workers/front/build []
workflows workers/workflows/entry.mjs workers/workflows ["move.mjs"]
EOF
[ $fail = 0 ] && echo "PASS: every module read back byte for byte" || echo "FAIL"
exit $fail
