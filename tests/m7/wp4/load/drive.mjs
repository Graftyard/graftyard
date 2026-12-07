// The orb's side of BF-62's load client (`cal.mjs`): deploys it as `<prefix>-load`, starts N clients on a spec, reads
// their progress and the members' roles every 10 s while they run, stops them at STOP_LOAD dollars of the prefix's
// spend, and collects their samples from R2 into a per-step table. One line per event on stdout and in
// <out>/cal.jsonl; the samples go to <out>/cal-samples.json.gz.
//   node tests/m7/wp4/load/drive.mjs deploy <prefix> <out dir>    # wrangler deploy; the bearer token to <out>/load.token (0600)
//   node tests/m7/wp4/load/drive.mjs run <out dir>                 # start, watch, collect
// `run`'s environment: LOAD (the client's URL), EDGE, REPO (owner/name), MAIN (main's sha), USERS (users.json), N
// (clients, default 200), STEPS ("50:45,100:45,200:45,300:60", rate:seconds), MAX_IN_FLIGHT (12 commands a client),
// ISSUES and FIRST_ISSUE (the seeded issues the comments go to), ISSUE_CAP (issues each client opens, default 1), MIX
// (`bf62`, or `nogit` for a bed with no git cache: branch steps sent as comments), and
// for the watch CHAIN (`repo:<id>`) with M7W4 set as lib.mjs reads it, and P with start.iso for the spend.
import { execFileSync } from "node:child_process";
import { appendFileSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { gzipSync, gunzipSync } from "node:zlib";
import { WRITES_PER_COMMAND, config, perUserPerMin, refusedTable, stepAt, stepsMs, summarize } from "./plan.mjs";

const here = dirname(new URL(import.meta.url).pathname);
const root = join(here, "../../../..");
const [cmd, ...args] = process.argv.slice(2);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

if (cmd === "deploy") {
  const [prefix, out] = args;
  const name = `${prefix}-load`, W = join(root, "tests/m0/node_modules/.bin/wrangler");
  mkdirSync(join(here, ".gen"), { recursive: true });
  const cfgPath = join(here, ".gen", `${name}.json`);
  writeFileSync(cfgPath, JSON.stringify({ ...config({ name }), main: join(here, "cal.mjs") }, null, 1));
  const w = (...a) => execFileSync(W, a, { cwd: here, encoding: "utf8", stdio: ["pipe", "pipe", "pipe"], input: a.includes("secret") ? readFileSync(join(out, "load.token")) : undefined });
  if (!w("r2", "bucket", "list").split("\n").some((l) => /^name:\s*/.test(l) && l.trim().endsWith(` ${name}`))) w("r2", "bucket", "create", name);
  w("deploy", "-c", cfgPath);
  try { readFileSync(join(out, "load.token")); } catch {
    writeFileSync(join(out, "load.token"), execFileSync("openssl", ["rand", "-hex", "32"], { encoding: "utf8" }).trim(), { mode: 0o600 });
  }
  w("secret", "put", "TOKEN", "-c", cfgPath);
  console.log(`${name} deployed`);
  process.exit(0);
}
if (cmd !== "run") throw new Error("drive.mjs deploy <prefix> <out> | run <out>");

const [out] = args;
const env = process.env;
const LOAD = env.LOAD, TOKEN = readFileSync(join(out, "load.token"), "utf8").trim();
const users = JSON.parse(readFileSync(env.USERS, "utf8")).filter((u) => u.joined !== false).map(({ login, token }) => ({ login, token }));
const steps = (env.STEPS ?? "50:45,100:45,200:45,300:60").split(",").map((s) => s.split(":").map(Number));
const n = Number(env.N ?? 200), STOP_LOAD = Number(env.STOP_LOAD ?? 7);
const OUT = join(out, "cal.jsonl");
const secrets = [TOKEN, ...users.map((u) => u.token)];
const ev = (v) => {
  const line = JSON.stringify({ at: new Date().toISOString(), ...v });
  if (secrets.some((s) => line.includes(s))) throw new Error("a secret reached a log line");
  appendFileSync(OUT, line + "\n"); console.log(line.slice(0, 600));
};
// DEMOTE_PER_MIN: every user stays Human only under 60 writes a minute at the top step's rate, in the client with the
// fewest users (each client sends rate / n over its own users).
const top = Math.max(...steps.map(([r]) => r)), fewest = Math.floor(users.length / n);
const perUser = perUserPerMin(top / n, fewest, WRITES_PER_COMMAND);
if (!(perUser < 50)) throw new Error(`${fewest} users a client at ${top}/s write ${perUser.toFixed(1)} a minute each, too near DEMOTE_PER_MIN`);

async function call(path, body, timeout = 120_000) {
  for (let i = 0; ; i++) {
    try {
      const r = await fetch(`${LOAD}${path}`, { method: body === undefined ? "GET" : "POST", body: body === undefined ? undefined : JSON.stringify(body),
        headers: { authorization: `Bearer ${TOKEN}`, "user-agent": "graftyard-bf62cal" }, signal: AbortSignal.timeout(timeout) });
      if (!r.ok) throw new Error(`${path} ${r.status} ${(await r.text()).slice(0, 200)}`);
      return path.startsWith("/get") ? Buffer.from(await r.arrayBuffer()) : await r.json();
    } catch (e) { if (i >= 3) throw e; await sleep(2000 * (i + 1)); }
  }
}
const spend = () => {
  if (!env.P) return null;
  try {
    const o = execFileSync("python3", [join(root, "tests/fanout/acctcost.py"), readFileSync(join(env.M7W4, "start.iso"), "utf8").trim()],
      { env: { ...env, PREFIX: `${env.P}-` }, encoding: "utf8", timeout: 110_000 });
    return JSON.parse(o.split("\n")[0]).prefix_usd;
  } catch { return null; }
};
// Each voter's role, term and per-gate shed counts (`shedBy`, by `host::SHED_GATES`), so a step's sheds name their
// gate and member.
const voters = async () => {
  if (!env.CHAIN || !env.GRAFT_TOOLS_EDGE) return null;
  const { statuses, voter } = await import("../lib.mjs");
  // `/status` has role and term; the shed counts are `/stats?summary=1`'s, which no read resets.
  return Promise.all((await statuses(env.CHAIN)).map(async (s) => {
    const st = (await voter(env.CHAIN, s.site, "/stats?summary=1", undefined, 15_000).catch(() => ({ v: {} }))).v ?? {};
    return { site: s.site, role: s.role ?? s.error?.slice(0, 30) ?? null, term: s.term ?? null, shedBy: st.shedBy ?? null, shedReads: st.shedReads ?? null };
  }));
};
// One voter's `shedBy` since an earlier read of it.
const shedSince = (now, was) => now?.shedBy && was?.shedBy
  ? Object.fromEntries(Object.entries(now.shedBy).map(([g, n]) => [g, n - (was.shedBy[g] ?? 0)]).filter(([, n]) => n))
  : null;

const run = `cal${Date.now().toString(36)}`, t0 = Date.now() + 30_000;
const spec = { run, n, t0, steps, edge: env.EDGE, repo: env.REPO, main: env.MAIN, users, issues: Number(env.ISSUES ?? 196),
  firstIssue: Number(env.FIRST_ISSUE ?? 4), issueCap: Number(env.ISSUE_CAP ?? 1), mix: env.MIX ?? "bf62", maxInFlight: Number(env.MAX_IN_FLIGHT ?? 12) };
// The prefix's spend before the load and after it prices a command at this mix (`summary.usdPerCommand`).
const spend0 = spend();
ev({ start: { run, n, steps, users: users.length, perUserPerMinAtTop: +perUser.toFixed(1), maxInFlight: spec.maxInFlight, spend: spend0 } });
await call("/start", { spec }, 300_000);
const end = t0 + stepsMs(steps);
let stopped = null, lastSpend = 0, terms = new Set();
// The voters at the load's start and at each step's end: `gates[k]` is each voter's sheds in step k, by gate.
let atStep = await voters().catch(() => null), lastStep = -1;
const gates = steps.map(() => null);
for (;;) {
  await sleep(10_000);
  const ps = await call("/progress", { run, n }).catch((e) => [{ state: `progress ${String(e).slice(0, 80)}` }]);
  const states = {};
  for (const p of ps) states[p.state] = (states[p.state] ?? 0) + 1;
  const v = await voters().catch(() => null);
  for (const x of v ?? []) if (x.term !== null) terms.add(x.term);
  // A step that ended since the last read: its sheds are this read's counts less the last step end's.
  const k = stepAt(Date.now(), t0, steps)?.k ?? (Date.now() >= t0 ? steps.length : -1);
  if (v && k - 1 > lastStep) {
    for (let j = lastStep + 1; j < k && j < steps.length; j++) gates[j] = v.map((x) => ({ site: x.site, role: x.role, shed: shedSince(x, atStep?.find((y) => y.site === x.site)) }));
    lastStep = k - 1; atStep = v;
  }
  const line = { min: +((Date.now() - t0) / 60_000).toFixed(1), states, inflight: ps.reduce((s, p) => s + (p.inflight ?? 0), 0),
    roles: v?.map((x) => [x.role, x.term]) };
  if (Date.now() - lastSpend > 60_000) {
    lastSpend = Date.now(); line.spend = spend();
    if (line.spend !== null && line.spend >= STOP_LOAD && !stopped) { stopped = { at: new Date().toISOString(), usd: line.spend }; await call("/stop", { run, n }); line.stopLoad = stopped; }
  }
  ev({ watch: line });
  if (ps.every((p) => p.state === "done" || p.state === "idle" || String(p.state).startsWith("failed"))) break;
  if (Date.now() > end + 600_000) { ev({ timeout: "clients not done 10 min after the last step" }); await call("/stop", { run, n }); break; }
}

// Collect every client's chunks, then forget the run (the spec held the tokens).
const chunks = [];
for (let i = 0; i < n; i++) {
  const { keys } = await call(`/list?prefix=${encodeURIComponent(`runs/${run}/${i}/`)}`);
  for (const k of keys.sort()) chunks.push(JSON.parse(gunzipSync(await call(`/get?key=${encodeURIComponent(k)}`)).toString()));
}
await call("/forget", { run, n });
const samples = chunks.flatMap((c) => c.samples), sums = chunks.filter((c) => c.done).map((c) => c.summary);
writeFileSync(join(out, "cal-samples.json.gz"), gzipSync(JSON.stringify(samples)));
const errors = {};
for (const s of sums) for (const [k, v] of Object.entries(s.errors ?? {})) errors[k] = (errors[k] ?? 0) + v;
const table = summarize(samples, steps);
for (const row of table) ev({ step: row });
// BF-62's 503s per step: every call's first answer, by call and reason, with each voter's sheds by gate in the step.
// A step's gates are read at the first progress read after it ended (every 10 s), so a few seconds of the next step
// can fall in it.
for (const row of refusedTable(sums, steps)) ev({ refused: { ...row, gates: gates[row.step] } });
// The meter lags by minutes: the last read waits LAG_S (300) after the load's end.
await sleep(Number(env.LAG_S ?? 300) * 1000);
const spend1 = spend(), cmds = samples.filter((s) => s[1].startsWith("cmd:")).length;
ev({ summary: { run, clients: sums.length, of: n, stopped, terms: [...terms], spend0, spend1, commands: cmds,
  usdPerCommand: spend0 !== null && spend1 !== null && cmds ? +((spend1 - spend0) / cmds).toExponential(3) : null, cutAtTail: sums.reduce((s, x) => s + (x.cutAtTail ?? 0), 0),
  maxLagMs: Math.max(0, ...sums.map((s) => s.lagMs?.max ?? 0)), maxSlotWaitMs: Math.max(0, ...sums.map((s) => s.slotWaits?.max ?? 0)),
  errors: Object.fromEntries(Object.entries(errors).sort((a, b) => b[1] - a[1]).slice(0, 25)) } });
