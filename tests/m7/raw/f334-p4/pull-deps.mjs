// F334 phase 4: after an arm, every voter's test-faults `/deps_log` rows for `entrytrace.py`, one JSON line a page.
//   MEMBER_FRONT=http://127.0.0.1:8851 M7W4=$B/k OUT=file node tests/m7/raw/f334-p4/pull-deps.mjs
import { appendFileSync } from "node:fs";
import { voter } from "../../wp4/lib.mjs";

const C = "repo:65536";
for (const s of [0, 1, 2]) {
  let after = 0;
  for (let p = 0; p < 400; p++) {
    const r = await voter(C, s, `/deps_log?after=${after}&limit=50`, undefined, 30_000).then((r) => r.v, () => null);
    if (!Array.isArray(r) || !r.length) break;
    after = r[r.length - 1].seq;
    appendFileSync(process.env.OUT, JSON.stringify({ site: s, deps: r }) + "\n");
    if (r.length < 50) break;
  }
}
