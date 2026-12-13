// F334 phase 3's arm (a) on the front bed (`tests/m7/results/f334-front-plan.md`, "Phases", phase 3): while the load
// runs, transfer the group's leader to the next site every EVERY_S seconds (`/transfer {"to": site}` on the leader,
// as `/transfer` takes it), and log each transfer and when the new leader first reports it leads. One JSON line per
// transfer to stdout; `transfers.py` judges them against the edge's `frontCommit` lines.
//   MEMBER_FRONT=http://127.0.0.1:8851 M7W4=$B/k EVERY_S=60 FOR_S=300 [TO=2] node tests/frontbed/transfer.mjs [CHAIN]
// Hosted, against the tools edge's `/member` (no MEMBER_FRONT): M7W4=~/.graft-m7cal P=graft-m7cal GRAFT_TOOLS_EDGE=...
//   AFTER_START=120 EVERY_S=60 FOR_S=61 node tests/frontbed/transfer.mjs repo:<id> > transfers.jsonl
import { voter, statuses, sleep } from "../m7/wp4/lib.mjs";

const chain = process.argv[2] ?? "repo:65536";
const EVERY = Number(process.env.EVERY_S ?? 60) * 1000;
const FOR = Number(process.env.FOR_S ?? 300) * 1000;
const FIRST = Number(process.env.FIRST_S ?? 30) * 1000;
const leading = async () => (await statuses(chain)).filter((s) => s.role === "leader").sort((a, b) => b.term - a.term)[0];
// The members' clock less this process's, from a voter's `/status` `now` against the middle of the call. Hosted, the
// orb's clock ran 45.6 s ahead of Cloudflare's on P3's row, and the load's clients and every member read Cloudflare's,
// so the wait below and each transfer's `at` are taken on the members' clock (`clockMs`), and `led` is the new
// leader's own `now`, the clock `transfers.py` reads the answers on. On the bed both are one host's clock.
const memberClock = async () => {
  const a = Date.now(), s = await voter(chain, 0, "/status", undefined, 5_000).then((r) => r.v, () => null), b = Date.now();
  return typeof s?.now === "number" ? Math.round(s.now - (a + b) / 2) : 0;
};
let clockMs = await memberClock();
// A hosted row (AFTER_START set): wait for the load's first `watch` line at minute 0 or later in the row's `cal.jsonl`
// (`run7.sh cal`; the load's t0, `drive.mjs`, which the load's clients read on Cloudflare's clock), then AFTER_START
// seconds on that clock, so the transfers land in the load's second step (the lead's GO, 2026-12-12).
if (process.env.AFTER_START) {
  const { existsSync, readFileSync } = await import("node:fs");
  const cal = `${process.env.M7W4}/row/cal.jsonl`;
  const begun = () => existsSync(cal) && readFileSync(cal, "utf8").split("\n").map((l) => { try { return JSON.parse(l); } catch { return {}; } })
    .find((l) => l.watch && l.watch.min >= 0 && Date.parse(l.at) > Date.now() - 3_600_000);
  let b;
  while (!(b = begun())) await sleep(2_000);
  const t0 = Date.parse(b.at) - b.watch.min * 60_000;
  console.log(JSON.stringify({ t0, waitUntil: t0 + Number(process.env.AFTER_START) * 1000, clockMs }));
  await sleep(Math.max(0, t0 + Number(process.env.AFTER_START) * 1000 - (Date.now() + clockMs)));
} else {
  await sleep(FIRST);
}
const end = Date.now() + FOR;
while (Date.now() < end) {
  const from = await leading();
  if (!from) { console.log(JSON.stringify({ at: Date.now(), skipped: "no leader" })); await sleep(5_000); continue; }
  // The next site, or the one after when the leader refuses it as a target (`TransferError::Target`: drained, unable
  // to follow, or quarantined after a recent reset).
  clockMs = await memberClock();
  // TO: always this site (a first leadership on a chosen site, F362's (c) repro), else the next one.
  let to = process.env.TO !== undefined ? Number(process.env.TO) : (from.site + 1) % 3;
  let at = Date.now();
  const ask = (to) => voter(chain, from.site, "/transfer", { to }, 15_000).then((r) => r.v, (e) => ({ error: String(e).slice(0, 200) }));
  let r = await ask(to);
  if (r?.transfer?.Err?.startsWith?.("Target")) {
    to = (from.site + 2) % 3;
    at = Date.now();
    r = { refused: r.transfer.Err, ...(await ask(to)) };
  }
  // When `to` first reports itself leader in a term above the old one, polled every 100 ms for up to 10 s.
  let led = null;
  for (let i = 0; i < 100 && !led; i++) {
    const s = await voter(chain, to, "/status", undefined, 5_000).then((r) => r.v, () => null);
    if (s?.role === "leader" && s.term > from.term) led = { at: typeof s.now === "number" ? s.now : Date.now() + clockMs, term: s.term };
    else await sleep(100);
  }
  console.log(JSON.stringify({ at: at + clockMs, clockMs, from: from.site, fromTerm: from.term, to, answer: r, led }));
  await sleep(Math.max(0, at + EVERY - Date.now()));
}
