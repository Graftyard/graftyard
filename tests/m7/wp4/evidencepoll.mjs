// F363's term-5 row (`tests/m7/results/f334-front-plan.md`, "Term 5's cause"; the lead's ruling, 2026-12-13): from
// `cal`'s start to the row's end, every EVERY ms (2,000) each voter's `/status` fields that say why a group changes
// leader: role, term, leader, commit, applied, `promiseUntil`, and its own evidence about its leader (`evidence`: last
// accepted append, last append that made progress, `withholdUntil`, colos that reported it), all on the member clock
// (`now`). Every tenth pull also reads each voter's new `/elections` rows (pre-vote and vote sends and answers with
// their `Deny` code, role changes, campaigns' ends; `host::Elect`). One JSON line per voter per pull to OUT:
// {t, site, st: {...}} or {t, site, elections: [...]}.
//   M7W4=~/.graft-m7cal P=graft-m7cal GRAFT_TOOLS_EDGE=... node tests/m7/wp4/evidencepoll.mjs OUT
import { existsSync, readFileSync } from "node:fs";

const out = process.argv[2];
const EVERY = Number(process.env.EVERY ?? 2000);
const marks = `${process.env.HOME}/.cache/${(process.env.P ?? "graft-m7cal").replace(/^graft-/, "")}/marks.log`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const done = () => existsSync(marks) && /chain: (down|done|exit)/.test(readFileSync(marks, "utf8"));
// START: the chain mark that starts the poll (`cal`; BF-62's full row, which runs no `cal`, polls from `before|load`).
const START = new RegExp(`chain: (${process.env.START ?? "cal"})\\b`);
const started = () => existsSync(marks) && START.test(readFileSync(marks, "utf8"));

while (!started() || done()) {
  if (done()) process.exit(0);
  await sleep(10_000);
}
const lib = await import(process.cwd() + "/tests/m7/wp4/lib.mjs");
const chain = `repo:${lib.seed.repo}`;
const since = [0, 0, 0];
const keep = ["role", "term", "leader", "commit", "applied", "last", "promiseUntil", "evidence", "now"];
for (let n = 0; ; n++) {
  const t = Date.now(), last = done();
  const sts = await lib.statuses(chain).catch(() => []);
  for (const s of sts) {
    lib.row(out, { t, site: s.site, st: s.error ? { error: s.error } : Object.fromEntries(keep.map((k) => [k, s[k] ?? null])) });
  }
  if (n % 10 === 0 || last) {
    await Promise.all([0, 1, 2].map(async (site) => {
      const r = await lib.voter(chain, site, `/elections?since=${since[site]}`, undefined, 15_000).catch((e) => ({ v: String(e).slice(0, 120) }));
      const rows = r.v?.rows;
      if (!Array.isArray(rows)) return lib.row(out, { t, site, electionsError: r.v });
      if (rows.length) since[site] = rows[rows.length - 1][0];
      lib.row(out, { t, site, elections: rows });
    }));
  }
  if (last) break;
  await sleep(Math.max(0, EVERY - (Date.now() - t)));
}
