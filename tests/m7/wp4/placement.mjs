// BF-62's pre-load placement gate (the lead's ruling, 2026-12-14, after graft-m7full5): graft-m7full5's site 0 seeded
// at 9.3 s a `/bench_seed` batch against 3.3 and 2.6 s on the other sites, then led the load at about 600 commands a
// minute against graft-m7full4's 1,000, and the edge shed a quarter of the calls. Run between `seedrows` and `before`:
//   - each site's batch p50 from seedrows' own files (`<row>/seedrows.<site>`, the third field, the batch's ms; 0 is a
//     top-up batch, not timed), and the group's home and leader from the voters' `/status`;
//   - `placementGate` (load/plan.mjs): a site is slow when its p50 is over 15% above the fastest site's, or its p90 is
//     over twice the lowest site's (graft-m7full19), and a site slow on its p90 is never the one moved to;
//   - a slow home or leader: the group is re-homed on the fastest site by the planned move (`/move` on the leader with
//     the same sites and the new home, as tests/am1/runs/transfer.mjs does): `Home` commits the config's new home,
//     then `Transfer` (or the core's own hand-off to the home) moves leadership, then `Done`. The home stays enabled.
//     A move not Done within MOVE_S (300) writes a SLOW-SITE mark and the load goes on, as when no move is needed;
//   - one `placement` line in <row>/bf62.jsonl: the three p50s, the slow sites, the home and leader before and after.
// Exits 0 whether or not it moved the group: the gate never stops the row.
//   node tests/m7/wp4/placement.mjs      (MARKS: the chain's marks.log)
import { appendFileSync, readFileSync } from "node:fs";
import { ROW, api, log, member, row, seed, sleep, voters } from "./lib.mjs";
import { pct, placementGate } from "./load/plan.mjs";

const chain = `repo:${seed.repo}`;
const MOVE_S = Number(process.env.MOVE_S ?? 300);
const mark = (m) => { log(m); if (process.env.MARKS) appendFileSync(process.env.MARKS, `${new Date().toISOString().replace(/\.\d+Z$/, "Z")} MARK ${m}\n`); };
const out = (v) => row(`${ROW}/bf62.jsonl`, { line: "placement", at: new Date().toISOString(), ...v });

const batches = Object.fromEntries([0, 1, 2].map((s) => [s,
  readFileSync(`${ROW}/seedrows.${s}`, "utf8").trim().split("\n").map((l) => Number(l.split(" ")[2])).filter((ms) => ms > 0)]));
const p50s = Object.fromEntries([0, 1, 2].map((s) => [s, pct(batches[s], 0.5)]));
const p90s = Object.fromEntries([0, 1, 2].map((s) => [s, pct(batches[s], 0.9)]));
const homeOf = (st) => st?.config?.config?.normal?.home ?? st?.config?.config?.joint?.new?.home ?? null;
async function roles() {
  const names = await voters(chain, true);
  const sts = await Promise.all([0, 1, 2].map((s) => member(chain, s, "/status", undefined, 15_000, names[s]).then((r) => ({ site: s, ...r.v }), () => ({ site: s }))));
  const leader = sts.filter((s) => s.role === "leader").sort((a, b) => b.term - a.term)[0];
  const cfg = sts.filter((s) => s.config).sort((a, b) => (b.config.index ?? 0) - (a.config.index ?? 0))[0];
  return { leader: leader?.site ?? null, term: leader?.term ?? null, home: homeOf(cfg), names };
}

const before = await roles();
const gate = placementGate(p50s, before.home, before.leader, 0.15, p90s);
log(`placement: p50s ${JSON.stringify(p50s)}, p90s ${JSON.stringify(p90s)}, ${JSON.stringify(gate)}, home ${before.home}, leader ${before.leader}@${before.term}`);
if (gate.move === null) {
  out({ p50s, p90s, ...gate, before, after: before, moved: false });
  if (gate.slow.length) mark(`SLOW-SITE: site ${gate.slow.join(",")} (p50 ${gate.slow.map((s) => p50s[s]).join(",")} ms), neither home nor leader; no move`);
  process.exit(0);
}

// `next_step` reads only the target's sites and home; the rest is the record's shape (tests/am1/runs/transfer.mjs).
const target = { name: "Tri", sites: [0, 1, 2], home: gate.move, generation: 1, moving_from: null, at: 0 };
const steps = [];
let done = false;
for (const until = Date.now() + MOVE_S * 1000; Date.now() < until && !done;) {
  const { leader, names } = await roles();
  // An idle group may have no leader (campaigns are request-driven): one repository read wakes it.
  if (leader === null) { await api("GET", `/api/v3/repos/${seed.name}`); await sleep(3_000); continue; }
  const r = await member(chain, leader, "/move", { to: target }, 60_000, names[leader]).catch((e) => ({ v: { error: String(e).slice(0, 160) } }));
  const v = r.v ?? {};
  steps.push({ on: leader, step: v.step ?? null, ok: v.ok === undefined ? null : JSON.stringify(v.ok).slice(0, 120), error: v.error ? JSON.stringify(v.error).slice(0, 160) : null });
  log(`move on ${leader}: ${JSON.stringify(v).slice(0, 240)}`);
  done = v.step === "Done";
  // The same refusal five times running (a placement check the new home fails) will not clear by asking again.
  const last = steps.slice(-5);
  if (last.length === 5 && last[0].error && last.every((s) => s.error === last[0].error)) break;
  if (!done) await sleep(3_000);
}
const after = await roles();
const moved = done && after.home === gate.move && after.leader === gate.move;
out({ p50s, p90s, ...gate, before, after: { leader: after.leader, term: after.term, home: after.home }, moved, steps });
mark(moved
  ? `placement: site ${gate.slow.join(",")} slow (p50 ${gate.slow.map((s) => p50s[s]).join(",")} ms); home and leader moved to site ${gate.move}`
  : `SLOW-SITE: site ${gate.slow.join(",")} slow (p50 ${gate.slow.map((s) => p50s[s]).join(",")} ms); the move to site ${gate.move} did not finish in ${MOVE_S} s (home ${after.home}, leader ${after.leader}); the load goes on`);
