// `front-bound`'s bed read (`decisions/DECISIONS.md`, "`front-bound`"): a front's wasm memory with OPEN `/front/commit`
// calls held at once, as graft-m7full12's front held them while its leader's commit p50 was past COMMIT_HOLD. On a
// frontbed (`run.sh up`, fronts in their own process on FP): the leader's apply is slowed (`/stats?disk=`, KNOBS),
// then OPEN comment POSTs go out over RAMP_S, each as its own user, and the front's `/front/stats` (its client bound's
// open, high and limit, and its isolate's `wasmMemMb`) is read every second until every POST has answered.
// Prints one line a sample and a last `held` line: the memory before, at the highest open, and per open call.
//   MEMBER_FRONT=http://127.0.0.1:8851 M7W4=$B/k OPEN=660 RAMP_S=20 KNOBS='disk=a8000-9000' \
//     node tests/frontbed/held.mjs
import { readFileSync } from "node:fs";
import { statuses, voter } from "../m7/wp4/lib.mjs";

const env = process.env;
const EDGE = env.MEMBER_FRONT ?? "http://127.0.0.1:8851", FP = env.FP ?? "8853", CHAIN = env.CHAIN ?? "repo:65536";
const OPEN = Number(env.OPEN ?? 660), KNOBS = env.KNOBS ?? "disk=a8000-9000", ISSUE = env.ISSUE ?? "1";
const users = JSON.parse(readFileSync(`${env.M7W4}/row/users.json`, "utf8"));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
// The busiest site's front: the one on the leader's site, where the edge sends the group's commands.
const front = async () => {
  const all = await Promise.all([0, 1, 2].map((s) =>
    fetch(`http://127.0.0.1:${FP}/front/stats?chain=${CHAIN}&site=${s}`).then((r) => r.json(), () => null)));
  return all.map((v, site) => ({ site, ...v })).filter((v) => v.open !== undefined)
    .sort((a, b) => b.high - a.high || b.open - a.open)[0] ?? null;
};
const line = (v) => console.log(JSON.stringify({ at: new Date().toISOString(), ...v }));

// Only the leader's apply is slowed: the followers keep answering the edge's reads before each command, while the
// leader's replies, and the front calls waiting on them, are held.
const leader = (await statuses(CHAIN)).filter((s) => s.role === "leader").sort((a, b) => b.term - a.term)[0]?.site ?? 0;
line({ knob: leader, ...(await voter(CHAIN, leader, `/stats?${KNOBS}`, undefined, 15_000)).v?.disk });
const before = await front();
line({ before });
let done = 0;
const codes = {};
// Sent over RAMP_S seconds, so the edge's read before each commit is not shed by the members as a burst would be.
const RAMP_MS = Number(env.RAMP_S ?? 20) * 1000;
const posts = Array.from({ length: OPEN }, async (_, i) => {
  const u = users[i % users.length];
  await sleep((RAMP_MS * i) / OPEN);
  return fetch(`${EDGE}/api/v3/repos/cw/r/issues/${ISSUE}/comments`, {
    method: "POST", body: JSON.stringify({ body: `held ${i}` }),
    headers: { authorization: `token ${u.token}`, "user-agent": "frontbed-held", "content-type": "application/json" },
  }).then((r) => r.status, () => 0).then((s) => { codes[s] = (codes[s] ?? 0) + 1; done++; });
});
let top = { open: -1 };
while (done < OPEN) {
  await sleep(1000);
  const f = await front();
  if (f && f.open > top.open) top = f;
  line({ done, front: f });
}
await Promise.all(posts);
const after = await front();
for (const s of [0, 1, 2]) await voter(CHAIN, s, "/stats?disk=off", undefined, 15_000);
const perCall = top.open > 0 && before?.wasmMemMb !== undefined ? ((top.wasmMemMb - before.wasmMemMb) * 1e6) / top.open : null;
line({ held: { open: OPEN, codes, before: before?.wasmMemMb, atHigh: top.wasmMemMb, highOpen: top.open, high: after?.high,
  limit: top.limit, after: after?.wasmMemMb, bytesPerOpen: perCall && Math.round(perCall) } });
