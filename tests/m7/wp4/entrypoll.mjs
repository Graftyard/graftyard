// F334's single-entry trace row (`tests/m7/results/m7-wp4-bf62.md`, "One leader's speed on BF-62's mix", step 1; the
// lead's GO, 2026-12-08): from `cal`'s start to the row's end, every EVERY ms (5,000) each voter's new test-faults
// `/deps_log` rows (each entry's dependency reads with their `DepsWanted` id, post, answer and the callee's clock) and
// its `Cut` (29), `AppendQueued` (12), `Applied` (4), `Reported` (28), `Transfer` (32), `EntryConfirm` (35) and
// `StepDown` (36) trace rows (`entryconfirm.py` reads the last two), one JSON line per pull to OUT:
// {t, site, role, term, deps: [...]} or {t, site, role, term, trace: [...]}. Read by `entrytrace.py`.
//   M7W4=~/.graft-m7cal P=graft-m7cal GRAFT_TOOLS_EDGE=... node tests/m7/wp4/entrypoll.mjs OUT
import { existsSync, readFileSync } from "node:fs";

const out = process.argv[2];
const EVERY = Number(process.env.EVERY ?? 5000);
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
// The install's files exist only once `prep` and `seed` ran, so the shared helpers load now.
const lib = await import(process.cwd() + "/tests/m7/wp4/lib.mjs");
const chain = `repo:${lib.seed.repo}`;
// Per site: the last `deps_log` row (`seq`) read, and the trace cursor (`lib.traceRows`). A voter whose isolate reset
// keeps its `deps_log` (SQL) but starts a new ring.
const after = [0, 0, 0], traced = [];
for (;;) {
  const t = Date.now(), last = done();
  const sts = await lib.statuses(chain).catch(() => []);
  for (const s of sts) {
    const head = { t, site: s.site, role: s.role ?? s.error?.slice(0, 40) ?? null, term: s.term ?? null };
    for (let page = 0; page < 20; page++) {
      const r = await lib.voter(chain, s.site, `/deps_log?after=${after[s.site]}&limit=50`, undefined, 30_000).catch((e) => ({ v: String(e).slice(0, 120) }));
      if (!Array.isArray(r.v)) { lib.row(out, { ...head, depsError: r.v }); break; }
      if (!r.v.length) break;
      after[s.site] = r.v[r.v.length - 1].seq;
      lib.row(out, { ...head, deps: r.v });
      if (r.v.length < 50) break;
    }
    const r = await lib.traceRows(chain, s.site, traced, "4,12,29,28,32,35,36").then((v) => ({ v }), (e) => ({ e: String(e).slice(0, 120) }));
    if (r.v) lib.row(out, { ...head, trace: r.v });
    else lib.row(out, { ...head, traceError: r.e });
  }
  if (last) break;
  await sleep(Math.max(0, EVERY - (Date.now() - t)));
}
