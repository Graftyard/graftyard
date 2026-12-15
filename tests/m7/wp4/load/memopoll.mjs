// BF-62's leader decay on the bed (`tests/m7/results/bf62-memo.md`): every EVERY ms (60 s), each voter's
// `/stats?summary=1&reset=1` through the bed's front (`MEMBER_FRONT`, lib.mjs), one JSON line per voter to OUT: its
// role, the commits and commands since the last read, and `foldReads`' cumulative SQL, memo and refused-for-room
// reads with each tier's memo rows and bytes. A driver takes the leader's differences per minute. Stops at STOP (a
// file) or after MAX_S seconds.
//   M7W4=<k> MEMBER_FRONT=http://127.0.0.1:8851 node tests/m7/wp4/load/memopoll.mjs OUT
import { appendFileSync, existsSync } from "node:fs";
import { seed, sleep, voter } from "../lib.mjs";

const out = process.argv[2];
const chain = `repo:${seed.repo}`, EVERY = Number(process.env.EVERY ?? 60_000), end = Date.now() + Number(process.env.MAX_S ?? 3600) * 1000;
while (Date.now() < end && !(process.env.STOP && existsSync(process.env.STOP))) {
  const t = Date.now();
  for (const s of [0, 1, 2]) {
    const v = await voter(chain, s, "/stats?summary=1&reset=1", undefined, 20_000).then((r) => r.v, (e) => ({ error: String(e).slice(0, 200) }));
    appendFileSync(out, JSON.stringify({ t, site: s, role: v.role, commitN: v.commitMs?.n, commands: v.commands, entries: v.entries,
      applyP50: v.applyMs?.p50, foldReads: v.foldReads, wasmMemMb: v.wasmMemMb, error: v.error }) + "\n");
  }
  await sleep(Math.max(0, t + EVERY - Date.now()));
}
