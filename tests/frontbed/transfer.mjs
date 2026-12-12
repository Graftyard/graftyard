// F334 phase 3's arm (a) on the front bed (`tests/m7/results/f334-front-plan.md`, "Phases", phase 3): while the load
// runs, transfer the group's leader to the next site every EVERY_S seconds (`/transfer {"to": site}` on the leader,
// as `/transfer` takes it), and log each transfer and when the new leader first reports it leads. One JSON line per
// transfer to stdout; `transfers.py` judges them against the edge's `frontCommit` lines.
//   MEMBER_FRONT=http://127.0.0.1:8851 M7W4=$B/k EVERY_S=60 FOR_S=300 node tests/frontbed/transfer.mjs [CHAIN]
import { voter, statuses, sleep } from "../m7/wp4/lib.mjs";

const chain = process.argv[2] ?? "repo:65536";
const EVERY = Number(process.env.EVERY_S ?? 60) * 1000;
const FOR = Number(process.env.FOR_S ?? 300) * 1000;
const FIRST = Number(process.env.FIRST_S ?? 30) * 1000;
const end = Date.now() + FOR;
const leading = async () => (await statuses(chain)).filter((s) => s.role === "leader").sort((a, b) => b.term - a.term)[0];
await sleep(FIRST);
while (Date.now() < end) {
  const from = await leading();
  if (!from) { console.log(JSON.stringify({ at: Date.now(), skipped: "no leader" })); await sleep(5_000); continue; }
  // The next site, or the one after when the leader refuses it as a target (`TransferError::Target`: drained, unable
  // to follow, or quarantined after a recent reset).
  let to = (from.site + 1) % 3;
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
    if (s?.role === "leader" && s.term > from.term) led = { at: Date.now(), term: s.term };
    else await sleep(100);
  }
  console.log(JSON.stringify({ at, from: from.site, fromTerm: from.term, to, answer: r, led }));
  await sleep(Math.max(0, at + EVERY - Date.now()));
}
