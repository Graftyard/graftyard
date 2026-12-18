// M8-WP2 step 3's row on graft-m3f (tests/m8/results/m8-wp2-hosted-plan.md, "Step 3"; the lead's GO of 2026-12-18, stop
// $2), after the site day (tests/m8/wp2/step3.sh site). Drives the test-faults edge as m3-member with the rebuilt
// state's PAT (tests/am1/results/install-m3f.md) and the members through the tools edge. One JSON line per sample to
// <dir>/<phase>.jsonl; tokens stay in files and headers.
//
//   node tests/m8/wp2/step3.mjs setup <dir>          a public repository `m3-member/s3-<stamp>` with one commit
//   node tests/m8/wp2/step3.mjs pushes <dir> [min]   F172 and F341: a small push to one branch every 20 s for `min`
//                                                    minutes (60); every 5 minutes the leader's `/stats` (`entries`) and
//                                                    `/status` (`commit`, `lastArchive`)
//   node tests/m8/wp2/step3.mjs reset <dir>          F173: anonymous REST reads of the repository from 4 workers for
//                                                    90 s; 30 s in, the leader is reset (`/abort`); every answer's status
//                                                    and each member's `/stats` `shedBy` before and after
import { execFileSync } from "node:child_process";
import { appendFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { EDGE, Git, api, leaderOf, log, sleep, statuses, tokens, voter } from "../../am1/hosted/lib.mjs";

const [phase, dir, arg] = process.argv.slice(2);
if (!phase || !dir) throw new Error("usage: step3.mjs setup|pushes|reset <dir>");
mkdirSync(dir, { recursive: true, mode: 0o700 });
const P = (f) => `${dir}/${f}`;
const row = (f, v) => appendFileSync(P(f), JSON.stringify({ at: new Date().toISOString(), ...v }) + "\n");
const S = existsSync(P("setup.json")) ? JSON.parse(readFileSync(P("setup.json"), "utf8")) : null;
const chainOf = (s) => `repo:${s.id}`;

async function stats(chain) {
  const out = {};
  for (const site of [0, 1, 2]) {
    const r = await voter(chain, site, "/stats?summary=1", undefined, 15_000).catch((e) => ({ v: { error: String(e).slice(0, 80) } }));
    const v = r.v ?? {};
    out[site] = { role: v.role ?? null, entries: v.entries ?? null, shedReads: v.shedReads ?? null, shedBy: v.shedBy ?? null,
      waitedReads: v.waitedReads ?? null, error: v.error };
  }
  return out;
}

if (phase === "setup") {
  if (S) { log(`setup: already ${S.repo}`); process.exit(0); }
  const name = `s3-${new Date().toISOString().slice(5, 16).replace(/[-:T]/g, "")}`;
  const r = await api("POST", "/api/v3/user/repos", tokens.member, { name, private: false, auto_init: true });
  if (r.status !== 201) throw new Error(`create ${name}: ${r.status} ${JSON.stringify(r.body).slice(0, 200)}`);
  const s = { repo: r.body.full_name, id: r.body.id, created: new Date().toISOString() };
  writeFileSync(P("setup.json"), JSON.stringify(s, null, 1));
  row("setup.jsonl", { ...s, leader: await leaderOf(chainOf(s)) });
  log(`setup: ${s.repo} = ${chainOf(s)}`);
} else if (phase === "pushes") {
  const chain = chainOf(S);
  const until = Date.now() + Number(arg ?? 60) * 60_000;
  const g = new Git(S.repo).as(tokens.member);
  g.run(["clone", "-q", g.url, g.wt], g.dir);
  let n = 0, fail = 0, next = 0;
  while (Date.now() < until) {
    if (Date.now() >= next) {
      const lead = await leaderOf(chain).catch(() => null);
      const st = lead === null ? null : (await voter(chain, lead, "/status", undefined, 15_000).catch(() => null))?.v;
      const sv = lead === null ? null : (await voter(chain, lead, "/stats?summary=1", undefined, 15_000).catch(() => null))?.v;
      row("pushes-leader.jsonl", { n, fail, leader: lead, commit: st?.commit ?? null, lastArchive: st?.lastArchive ?? st?.archive ?? null,
        term: st?.term ?? null, entries: sv?.entries ?? null });
      next = Date.now() + 300_000;
    }
    const t = Date.now();
    writeFileSync(`${g.wt}/f-${n % 50}`, `${n} ${t}\n`);
    let ok = true, err = null;
    try {
      g.run(["add", "-A"]); g.run(["commit", "-qm", `s3 ${n}`]); g.run(["push", "-q", "origin", "HEAD:main"]);
    } catch (e) { ok = false; fail++; err = String(e.message ?? e).split("\n").find((l) => /fatal|error|rejected/.test(l))?.slice(0, 160) ?? "failed"; }
    row("pushes.jsonl", { n, ok, ms: Date.now() - t, err });
    if (!ok) { try { g.run(["pull", "-q", "--rebase", "origin", "main"]); } catch {} }
    n++;
    await sleep(Math.max(0, 20_000 - (Date.now() - t)));
  }
  log(`pushes: ${n} sent, ${fail} failed`);
} else if (phase === "reset") {
  const chain = chainOf(S);
  // An idle group names no leader on `/status` alone (a resume needs a read): one read through the edge first.
  const warm = await fetch(`${EDGE}/api/v3/repos/${S.repo}`, { headers: { "user-agent": "graftyard-m8s3/1" } }).then((r) => r.status, String);
  const before = await stats(chain);
  row("reset.jsonl", { step: "before", warm, stats: before });
  const was = await leaderOf(chain);
  const t0 = Date.now(), end = t0 + 90_000;
  let reset = null;
  const reads = [];
  const worker = async (w) => {
    let i = 0;
    while (Date.now() < end) {
      const t = Date.now();
      const p = i++ % 2 ? `/api/v3/repos/${S.repo}/branches` : `/api/v3/repos/${S.repo}`;
      const r = await fetch(`${EDGE}${p}`, { headers: { "user-agent": "graftyard-m8s3/1" }, signal: AbortSignal.timeout(30_000) })
        .then(async (r) => ({ status: r.status, retry: r.headers.get("retry-after"), body: r.status >= 500 ? (await r.text()).slice(0, 200) : undefined }),
          (e) => ({ status: null, err: String(e).slice(0, 80) }));
      reads.push({ w, ms0: t - t0, ms: Date.now() - t, ...r });
      await sleep(250);
    }
  };
  const resetter = (async () => {
    await sleep(30_000);
    const at = Date.now() - t0;
    const r = await voter(chain, was, "/abort", {}, 15_000).then((r) => r.status ?? r.v?.aborted ?? "sent", (e) => String(e).slice(0, 120));
    reset = { site: was, msAfterStart: at, answer: r };
  })();
  await Promise.all([0, 1, 2, 3].map(worker).concat([resetter]));
  await sleep(5_000);
  const after = await stats(chain);
  const now = await leaderOf(chain).catch(() => null);
  const by = {};
  for (const r of reads) by[r.status] = (by[r.status] ?? 0) + 1;
  const around = reads.filter((r) => reset && r.ms0 >= reset.msAfterStart - 1_000 && r.ms0 <= reset.msAfterStart + 15_000);
  const aroundBy = {};
  for (const r of around) aroundBy[r.status] = (aroundBy[r.status] ?? 0) + 1;
  writeFileSync(P("reset-reads.json"), JSON.stringify(reads));
  row("reset.jsonl", { step: "after", reset, leaderAfter: now, reads: reads.length, by, around15s: aroundBy,
    fivexx: reads.filter((r) => r.status >= 500 || r.status === null).slice(0, 10), stats: after });
  log(`reset: leader ${was} reset at ${reset?.msAfterStart} ms, ${reads.length} reads ${JSON.stringify(by)}, around ${JSON.stringify(aroundBy)}, leader after ${now}`);
} else {
  throw new Error(`unknown phase ${phase}`);
}
