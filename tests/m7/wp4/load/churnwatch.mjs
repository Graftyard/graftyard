// F354's bed watch (`tests/m7/results/m7-wp4-bf62.md`, "F354 in the bed"): sets each voter's `/stats` knobs on a
// fullbed (`fullbed.sh`, KEEP=1) and every 10 s reads each voter's role, term, client bound and stats, and the load
// client's progress, one JSON line each to stdout, until DURATION_S. At the end prints one summary line: the terms
// seen, the leader changes, sheds, the leader's `depsMs`, `confirmMs`, `applyMs`, `cycleMs` and `commitMs`, and the
// client's answers by status.
//   MEMBER_FRONT=http://127.0.0.1:8851 M7W4=$B/k CHAIN=repo:65536 KNOBS='disk=c40+1000,d1700-19000' \
//     DURATION_S=600 node tests/m7/wp4/load/churnwatch.mjs
// KNOBS is a `/stats` query each voter takes once at the start (`disk=off` to clear; `hold=..&floor=..` for the
// inbound bound), and again whenever a voter's object reset since (its `boot` changed).
import { statuses, voter } from "../lib.mjs";

const env = process.env;
const CHAIN = env.CHAIN ?? "repo:65536", KNOBS = env.KNOBS ?? "", DURATION = Number(env.DURATION_S ?? 600) * 1000;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const line = (v) => console.log(JSON.stringify({ at: new Date().toISOString(), ...v }));
const boots = {};
async function knob(site, boot) {
  if (boots[site] === boot) return;
  // The first visit also resets the voter's samples, so the summary covers this run only.
  const reset = site in boots ? "" : "&reset=1";
  const r = await voter(CHAIN, site, `/stats?summary=1${reset}&${KNOBS}`, undefined, 15_000).catch((e) => ({ v: { error: String(e) } }));
  boots[site] = boot;
  line({ knob: { site, boot, disk: r.v?.disk ?? null, clientBound: r.v?.clientBound ?? null, error: r.v?.error } });
}
const pick = (st) => st && Object.fromEntries(["depsMs", "confirmMs", "applyMs", "cycleMs", "commitMs", "roundMs", "appendMs", "clientBound",
  "depFails", "commands", "entries", "shedBy"].map((k) => [k, k === "depsMs" ? { all: st.depsMs?.all, tokens: st.depsMs?.tokens, names: st.depsMs?.names } : st[k]]));
const t0 = Date.now(), terms = new Set(), leaders = [], since = {};
let last = null;
for (;;) {
  const sts = await statuses(CHAIN);
  for (const s of sts) if (s.boot !== undefined) await knob(s.site, s.boot);
  const stats = await Promise.all(sts.map((s) => voter(CHAIN, s.site, "/stats?summary=1", undefined, 15_000).then((r) => r.v, () => null)));
  // The mechanism: each voter's election rows since the last poll (`host::Elect`: suspect reports with their verdict,
  // votes, role changes) and its `/raft` inputs' transit and their sender's gate and open inbound handlers.
  const elect = await Promise.all(sts.map((s) => voter(CHAIN, s.site, `/elections?since=${since[s.site] ?? 0}`, undefined, 15_000)
    .then((r) => { const rows = r.v?.rows ?? []; if (rows.length) since[s.site] = rows.at(-1)[0]; return rows; }, () => null)));
  line({ mech: { s: Math.round((Date.now() - t0) / 1000), elect, raftWait: stats.map((x) => x?.inputWait?.raft ?? null) } });
  const lead = sts.filter((s) => s.role === "leader").sort((a, b) => b.term - a.term)[0];
  for (const s of sts) if (Number.isFinite(s.term)) terms.add(s.term);
  const key = lead ? `${lead.site}@${lead.term}` : "none";
  if (key !== leaders.at(-1)?.key) leaders.push({ key, at: new Date().toISOString() });
  last = { sts, stats };
  line({ watch: { s: Math.round((Date.now() - t0) / 1000), roles: sts.map((s) => [s.site, s.role ?? s.error?.slice(0, 30), s.term]),
    bound: stats.map((x) => x?.clientBound && [x.clientBound.open, x.clientBound.limit, x.clientBound.shed, x.clientBound.drain]) } });
  if (Date.now() - t0 >= DURATION) break;
  await sleep(10_000);
}
const leadIx = last.sts.findIndex((s) => s.role === "leader");
line({ summary: { knobs: KNOBS, seconds: Math.round((Date.now() - t0) / 1000), terms: [...terms].sort((a, b) => a - b),
  changes: leaders.length - 1, leaders, sheds: last.stats.map((x) => x?.clientBound?.shed ?? null),
  leader: leadIx >= 0 ? pick(last.stats[leadIx]) : null, voters: last.stats.map(pick) } });
