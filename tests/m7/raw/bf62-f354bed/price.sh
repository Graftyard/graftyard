#!/usr/bin/env bash
# The search cut's price: one F1-knob arm with each voter's cumulative `rowsBy` read before and after, so the delta
# divided by the leader's commands is statements a command. ARM names the run (P-old, P-new).
cd "$(git rev-parse --show-toplevel)"
B=${B:?bed dir}; R=tests/m7/raw/bf62-f354bed; arm=${ARM:?}
mkdir -p $B/runs/$arm
snap() {
  MEMBER_FRONT=http://127.0.0.1:8851 M7W4=$B/k node --input-type=module -e "
const { voter, statuses } = await import('./tests/m7/wp4/lib.mjs');
const out = [];
for (const s of await statuses('repo:65536')) {
  const r = await voter('repo:65536', s.site, '/stats?summary=1', undefined, 20000).catch(() => null);
  out.push({ site: s.site, role: s.role, rowsBy: r?.v?.rowsBy ?? null });
}
console.log(JSON.stringify({ at: Date.now(), out }));
" > $B/runs/$arm/rowsby-$1.json
}
snap before
bash $R/cpumain.sh $B/runs/$arm/cpumain.txt & cp=$!
ARM=$arm KNOBS='disk=c30%2B1000,a80-700,d300-900&hold=2000&floor=20' N=240 RATE=4 LOAD_S=300 B=$B bash $R/arm.sh
kill $cp
snap after
echo DONE > $B/runs/$arm/priced
