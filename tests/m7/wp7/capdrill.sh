#!/usr/bin/env bash
# $0 drill for m7p.sh's live row cap ($L/cap): runs the real `chain` against stubs (cost reads from a file, m7t.sh
# steps that sleep, curl and graftyard that answer nothing), so no Cloudflare call is made. Three rows, each the
# steps `check apply` with the spend checked every 20 s:
#   raise:   spend rises from $5 to $10 mid-step and the operator writes 20 to $L/cap; the next check reads $20, the
#            chain finishes (exit 0), and `apply`'s rowgate reads $20 too;
#   control: the same spend, no raise; the next check kills at $9.5 (exit 3) and the trap runs `down`;
#   lower:   spend stays $5 and the operator writes 4 to $L/cap; the next check kills at $4 (exit 3).
# Prints PASS or FAIL.
#   bash tests/m7/wp7/capdrill.sh
set -uo pipefail
src=$(cd "$(dirname "$0")/../../.." && pwd)
D=$(mktemp -d); trap 'rm -rf "$D"' EXIT
mkdir -p "$D/root/tests/m7/wp7" "$D/root/tests/fanout" "$D/bin"
cp "$src/tests/m7/wp7/m7p.sh" "$D/root/tests/m7/wp7/m7p.sh"
cp "$src/tests/fanout/prodguard.py" "$D/root/tests/fanout/"
cat >"$D/root/tests/fanout/acctcost.py" <<'EOF'
import json, os
v = 0.0 if os.environ["CLOUDFLARE_ACCOUNT_ID"] == "vault" else float(open(os.environ["DRILL_SPEND"]).read())
print(json.dumps({"usd": v, "prefix": os.environ["PREFIX"], "prefix_usd": v}))
EOF
printf '#!/usr/bin/env bash\ncase $1 in check) sleep 45 ;; apply) sleep 1 ;; esac\n' >"$D/root/tests/m7/wp7/m7t.sh"
printf '#!/usr/bin/env bash\necho "{\\"result\\": []}"\n' >"$D/bin/curl"; chmod +x "$D/bin/curl"
export PATH=$D/bin:$PATH CLOUDFLARE_ACCOUNT_ID=install CLOUDFLARE_VAULT_ACCOUNT_ID=vault CLOUDFLARE_API_TOKEN=x \
  CLOUDFLARE_VAULT_API_TOKEN=x CF_ZONE_ID=z G=/bin/true CHECK_EVERY=20 DRILL_SPEND=$D/spend
fail=0
row() { # $1: name, $2: cap file after 10 s ("" for none), $3: spend after 10 s, $4: expected chain exit
  local L=$D/$1; mkdir -p "$L"; date -u +%FT%TZ >"$L/start.iso"; echo 0 >"$L/src-last"; echo 5 >"$D/spend"
  L=$L K=$D/k-$1 P=graft-drill bash "$D/root/tests/m7/wp7/m7p.sh" chain check apply >"$L/chain.out" 2>&1 &
  local pid=$!; sleep 10
  echo "$3" >"$D/spend"; [ -n "$2" ] && echo "$2" >"$L/cap"
  wait $pid; local rc=$?
  echo "== $1: chain exit $rc (want $4)"; grep -h "MARK" "$L/marks.log" | sed 's/^[^ ]* MARK /  /'
  grep -h 'row.*(cap' "$L/spend.log" | sed 's/^[^ ]* /  spend: /'
  [ "$rc" = "$4" ] || fail=1
}
row raise 20 10 0;   grep -q 'row cap now \$20 (was \$9.5)' "$D/raise/marks.log" && grep -q 'row spend \$10.0 (cap \$20)' "$D/raise/spend.log" || fail=1
row control "" 10 3; grep -q 'GATE: \$9.5 during check, killed' "$D/control/marks.log" && grep -q 'tearing down' "$D/control/marks.log" || fail=1
row lower 4 5 3;     grep -q 'GATE: \$4 during check, killed' "$D/lower/marks.log" || fail=1
[ $fail = 0 ] && echo PASS || echo FAIL
exit $fail
