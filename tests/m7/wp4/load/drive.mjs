// The orb's side of BF-62's load client (`cal.mjs`): deploys it as `<prefix>-load`, starts N clients on a spec, reads
// their progress and the members' roles every 10 s while they run, stops them at STOP_LOAD dollars of the prefix's
// spend, and collects their samples from R2 into a per-step table. One line per event on stdout and in
// <out>/cal.jsonl; the samples go to <out>/cal-samples.json.gz.
//   node tests/m7/wp4/load/drive.mjs deploy <prefix> <out dir>    # wrangler deploy; the bearer token to <out>/load.token (0600)
//   node tests/m7/wp4/load/drive.mjs run <out dir>                 # start, watch, collect
// `run`'s environment: LOAD (the client's URL), EDGE, REPO (owner/name), MAIN (main's sha), USERS (users.json), N
// (clients, default 200), STEPS ("50:45,100:45,200:45,300:60", rate:seconds), MAX_IN_FLIGHT (12 commands a client),
// ISSUES and FIRST_ISSUE (the seeded issues the comments go to), ISSUE_CAP (issues each client opens, default 1), MIX
// (`bf62`, `nogit` for a bed with no git cache: branch steps sent as comments, or `scale`, M8-WP6's LR-6 mix of
// `plan.mjs` `scaleKind`, whose STEPS rates are requests a second; WEB is then `graft-front`'s origin for its pages), DELETE_MERGED ("0" keeps a merged
// branch step's head branch; by default it is deleted, as GitHub's "automatically delete head branches" does), and
// for the watch CHAIN (`repo:<id>`) with M7W4 set as lib.mjs reads it, and P with start.iso for the spend.
// BF-62's full row (`tests/m7/results/m7-wp4-bf62.md`, "The full row's rate and cost"): UNTIL=dropped watches the
// parent's split state on its leader each read and stops the load AFTER_MIN (5) after `MetaDropped` (`plan.mjs`
// `untilDropped`); STEPS is then one long step, a bound only. The load before the seed is stage `load`, from it stage
// `restore`; STAGE_PAGE ("load=50,restore=89") pages the lead once a stage's spend passes its figure, as a `PAGE` line
// in MARKS (run7.sh's marks.log) that the row's check-ins forward. FLUSH_S: how often a client saves its samples.
import { execFileSync } from "node:child_process";
import { appendFileSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { gzipSync, gunzipSync } from "node:zlib";
import { scaleWritesPerCommand, STEP_DOWN_WHY, config, earlyAbort, rollingGuard, fitSteps, perUserPerMin, refusedTable, stepAt, stepsMs, summarize, untilDropped, writesPerCommand } from "./plan.mjs";

const here = dirname(new URL(import.meta.url).pathname);
const root = join(here, "../../../..");
const [cmd, ...args] = process.argv.slice(2);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

if (cmd === "deploy") {
  const [prefix, out] = args;
  const name = `${prefix}-load`, W = process.env.WRANGLER_BIN ?? join(root, "tests/m0/node_modules/.bin/wrangler");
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
const planned = (env.STEPS ?? "50:45,100:45,200:45,300:60").split(",").map((s) => s.split(":").map(Number));
const n = Number(env.N ?? 200), STOP_LOAD = Number(env.STOP_LOAD ?? 7);
// Each merged branch step deletes its head branch (the default from the fourth calibration row on; DELETE_MERGED=0
// keeps them, as the first three rows did).
const DELETE_MERGED = env.DELETE_MERGED !== "0";
const OUT = join(out, "cal.jsonl");
const secrets = [TOKEN, ...users.map((u) => u.token)];
const ev = (v) => {
  const line = JSON.stringify({ at: new Date().toISOString(), ...v });
  if (secrets.some((s) => line.includes(s))) throw new Error("a secret reached a log line");
  appendFileSync(OUT, line + "\n"); console.log(line.slice(0, 600));
};
// The prefix's spend since the row's start, or null when the read failed; with `to`, over [from, to) only.
const spend = (from = undefined, to = undefined) => {
  if (!env.P) return null;
  try {
    from ??= readFileSync(join(env.M7W4, "start.iso"), "utf8").trim();
    const o = execFileSync("python3", [join(root, "tests/fanout/acctcost.py"), from, ...(to ? [to] : [])],
      { env: { ...env, PREFIX: `${env.P}-` }, encoding: "utf8", timeout: 110_000 });
    return JSON.parse(o.split("\n")[0]).prefix_usd;
  } catch { return null; }
};
// The load stop is on the prefix meter's total since the row's start, users and install included: a step runs only if
// the spend now plus the kept steps' commands at USD_PER_M (run 7's $189 a million) comes in under STOP_LOAD; steps
// are dropped from the top (the lead's condition for the third calibration row, 2026-12-07). A meter that cannot be
// read starts no load. A run with no prefix (P unset: a local bed, or the $0 call-path check) has no meter and skips it.
const spend0 = spend();
const fit = !env.P ? { kept: planned, dropped: [], projected: null }
  : spend0 === null ? null : fitSteps(planned, spend0, STOP_LOAD, Number(env.USD_PER_M ?? 189));
if (!fit) throw new Error("the prefix meter could not be read; no load");
const steps = fit.kept;
ev({ fit: { spend0, stopLoad: STOP_LOAD, planned, kept: steps, dropped: fit.dropped, projected: fit.projected } });
if (!steps.length) throw new Error(`no step fits under $${STOP_LOAD} from $${spend0}`);
// CAL_ALL_STEPS: a row whose later steps are the measurement (F334's A/B row lost its hold step so) fails here, before
// any load, rather than running without them.
if (env.CAL_ALL_STEPS && fit.dropped.length) {
  throw new Error(`CAL_ALL_STEPS: ${JSON.stringify(fit.dropped)} would not fit under $${STOP_LOAD} (projected $${fit.projected})`);
}
// DEMOTE_PER_MIN: every user stays Human only under 60 writes a minute at the top step's rate, in the client with the
// fewest users (each client sends rate / n over its own users).
const top = Math.max(...steps.map(([r]) => r)), fewest = Math.floor(users.length / n);
// LR-6 (`tests/m8/results/m8-wp6-plan.md`, Part 2): MERGES=1 makes one comment slot of the scale mix a merged pull
// request, and NETS names a JSON file of the networks the reads, pages, clones and fetches spread over
// (`[{repo, main, issues}]`, the write repository first; `plan.mjs` `netOf`).
const MERGES = env.MERGES === "1";
const NETS = env.NETS ? JSON.parse(readFileSync(env.NETS, "utf8")) : undefined;
const perUser = perUserPerMin(top / n, fewest, env.MIX === "scale" ? scaleWritesPerCommand(MERGES) : writesPerCommand(DELETE_MERGED));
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
// Each voter's role, term and per-gate shed counts (`shedBy`, by `host::SHED_GATES`), so a step's sheds name their
// gate and member.
const voters = async () => {
  if (!env.CHAIN || !env.GRAFT_TOOLS_EDGE) return null;
  const { statuses, voter } = await import("../lib.mjs");
  // `/status` has role and term; the shed counts are `/stats?summary=1`'s, which no read resets.
  return Promise.all((await statuses(env.CHAIN)).map(async (s) => {
    const st = (await voter(env.CHAIN, s.site, "/stats?summary=1", undefined, 15_000).catch(() => ({ v: {} }))).v ?? {};
    return { site: s.site, role: s.role ?? s.error?.slice(0, 30) ?? null, term: s.term ?? null, now: s.now ?? null, shedBy: st.shedBy ?? null, shedReads: st.shedReads ?? null };
  }));
};
// One voter's `shedBy` since an earlier read of it.
const shedSince = (now, was) => now?.shedBy && was?.shedBy
  ? Object.fromEntries(Object.entries(now.shedBy).map(([g, n]) => [g, n - (was.shedBy[g] ?? 0)]).filter(([, n]) => n))
  : null;

// UNTIL=dropped: the parent's split state on its leader (`/bench_seed {"b030": {"size": true}}`), or null.
const UNTIL = env.UNTIL === "dropped", AFTER_MS = Number(env.AFTER_MIN ?? 5) * 60_000;
const splitState = async () => {
  const { leaderOf, voter } = await import("../lib.mjs");
  const l = await leaderOf(env.CHAIN);
  const v = (await voter(env.CHAIN, l, "/bench_seed", { b030: { size: true } }, 60_000)).v;
  return v?.split?.state ? { lead: l, dbBytes: v.dbBytes, state: v.split.state } : null;
};
if (UNTIL && !env.CHAIN) throw new Error("UNTIL=dropped needs CHAIN");
// BF-62's rerun (`tests/m7/results/f334-front-plan.md`, "The BF-62 full-size rerun"): ABORT_AFTER_MIN (unset: off)
// into the load, `earlyAbort` judges the load so far, and on any reason the clients stop and `run` exits 10, so
// run7.sh's chain tears down. Each watch also pulls every voter's `EntryConfirm` (35) and `StepDown` (36) trace rows
// to <out>/entry-confirms.jsonl, one line a row: the leader's storage confirm per entry, with its size.
const ABORT_MS = env.ABORT_AFTER_MIN ? Number(env.ABORT_AFTER_MIN) * 60_000 : null;
const traced = [], confirms = [], trips = [];
const pullConfirms = async () => {
  if (!env.CHAIN || !env.GRAFT_TOOLS_EDGE) return;
  const { traceRows } = await import("../lib.mjs");
  for (const s of [0, 1, 2]) {
    const r = await traceRows(env.CHAIN, s, traced, "35,36", 15_000).catch(() => null);
    if (!r) continue;
    for (const [at, kind, peer, batch, index, ms] of r) {
      const row = kind === 35
        ? { site: s, at, entry: index, inTx: peer, commands: batch % 65536, bytes: Math.floor(batch / 65536), confirmMs: ms }
        : { site: s, at, stepDown: STEP_DOWN_WHY[batch] ?? batch, to: peer === 255 ? null : peer, p99: index, slow: ms };
      if (kind === 35 && at >= t0 + clockMs) confirms.push([at, ms]);
      if (kind === 36 && at >= t0 + clockMs) trips.push([at, row.stepDown]);
      appendFileSync(join(out, "entry-confirms.jsonl"), JSON.stringify(row) + "\n");
    }
  }
};
const pageAt = Object.fromEntries((env.STAGE_PAGE ?? "").split(",").filter(Boolean).map((s) => s.split("=")).map(([k, v]) => [k, Number(v)]));
const page = (msg) => {
  ev({ page: msg });
  if (env.MARKS) appendFileSync(env.MARKS, `${new Date().toISOString().replace(/\.\d+Z$/, "Z")} MARK PAGE: ${msg}\n`);
};

const run = `cal${Date.now().toString(36)}`, t0 = Date.now() + 30_000;
const spec = { run, n, t0, steps, edge: env.EDGE, repo: env.REPO, main: env.MAIN, users, issues: Number(env.ISSUES ?? 196),
  firstIssue: Number(env.FIRST_ISSUE ?? 4), issueCap: Number(env.ISSUE_CAP ?? 1), mix: env.MIX ?? "bf62", web: env.WEB, maxInFlight: Number(env.MAX_IN_FLIGHT ?? 12),
  deleteMerged: DELETE_MERGED, flushMs: Number(env.FLUSH_S ?? 30) * 1000, merges: MERGES, nets: NETS };
ev({ start: { run, n, steps, users: users.length, perUserPerMinAtTop: +perUser.toFixed(1), maxInFlight: spec.maxInFlight, deleteMerged: DELETE_MERGED, spend: spend0,
  merges: MERGES, nets: NETS?.length, until: UNTIL ? { afterMin: AFTER_MS / 60_000, stagePage: pageAt } : undefined } });
// The clients that started (`cal.mjs` `/start`): every route after reaches these objects. A short start is logged.
const st = await call("/start", { spec }, 300_000), clients = st.clients;
if (st.failed?.length) ev({ startShort: { started: st.started, of: st.of, failed: st.failed } });
const end = t0 + stepsMs(steps);
let stopped = null, lastSpend = 0, terms = new Set();
// UNTIL=dropped: the split's marks as first seen, each stage's spend at its start, and the stages already paged.
let marks = { split: null, seed: null, dropped: null }, stage = "load", stageAt = { load: spend0 }, paged = new Set(), untilStop = null;
// The early abort's leaders seen (`[site@term, member ms]`), in order, and its verdict once judged. From the 10-minute
// check on, each watch also judges `rollingGuard` over the last 10 minutes on the member clock, which runs `clockMs`
// behind the orb's (the rerun's orb ran 89.5 s ahead), from each `/status` `now`; `answered` samples the clients'
// counts made monotone across a client's restart, and the load client's PATCH times are already Cloudflare's clock.
const leadersSeen = [], answered = [], counted = new Map(), mono = { calls: 0, failed: 0 };
let aborted = null, guarded = null, clockMs = 0;
// The voters at the load's start and at each step's end: `gates[k]` is each voter's sheds in step k, by gate.
let atStep = await voters().catch(() => null), lastStep = -1;
const gates = steps.map(() => null);
for (;;) {
  await sleep(10_000);
  const ps = await call("/progress", { run, n, clients }).catch((e) => [{ state: `progress ${String(e).slice(0, 80)}` }]);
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
  const lead = v?.filter((x) => x.role === "leader").sort((a, b) => b.term - a.term)[0];
  const seenNow = v?.find((x) => typeof x.now === "number")?.now;
  if (seenNow) clockMs = seenNow - Date.now();
  const memberNow = Date.now() + clockMs;
  if (lead && Date.now() >= t0 && leadersSeen.at(-1)?.[0] !== `${lead.site}@${lead.term}`) leadersSeen.push([`${lead.site}@${lead.term}`, memberNow]);
  for (const p of ps) {
    if (typeof p.calls !== "number") continue;
    const was = counted.get(p.i) ?? { calls: 0, failed: 0 }, inc = (k) => ((p[k] ?? 0) >= was[k] ? (p[k] ?? 0) - was[k] : (p[k] ?? 0));
    mono.calls += inc("calls"); mono.failed += inc("failed");
    counted.set(p.i, { calls: p.calls, failed: p.failed ?? 0 });
  }
  answered.push([memberNow, mono.calls, mono.failed]);
  await pullConfirms().catch(() => undefined);
  if (ABORT_MS !== null && !aborted && !stopped && Date.now() - t0 >= ABORT_MS) {
    const calls = ps.reduce((s, p) => s + (p.calls ?? 0), 0), failed = ps.reduce((s, p) => s + (p.failed ?? 0), 0);
    const why = earlyAbort({ leaders: leadersSeen.map(([k]) => k), calls, failed, confirms: confirms.map(([, ms]) => ms), trips: trips.map(([, t]) => t) });
    aborted = { at: new Date().toISOString(), why, leaders: leadersSeen.map(([k]) => k), calls, failed, entries: confirms.length, trips: trips.map(([, t]) => t) };
    ev({ earlyAbort: aborted });
    if (why.length) {
      if (env.MARKS) appendFileSync(env.MARKS, `${new Date().toISOString().replace(/\.\d+Z$/, "Z")} MARK ABORT: ${why.join("; ")}\n`);
      stopped = { at: aborted.at, abort: why }; await call("/stop", { run, n, clients });
    } else aborted.why = null;
  }
  if (ABORT_MS !== null && aborted && !stopped && !guarded) {
    const g = rollingGuard({ now: memberNow, leaders: leadersSeen, answered, confirms, trips, patches: ps.flatMap((p) => p.patches ?? []) });
    line.guard = { ...g, why: g.why.length ? g.why : undefined };
    if (g.why.length) {
      guarded = { at: new Date().toISOString(), ...g };
      ev({ guard: guarded });
      if (env.MARKS) appendFileSync(env.MARKS, `${new Date().toISOString().replace(/\.\d+Z$/, "Z")} MARK GUARD: ${g.why.join("; ")} | member-clock window to ` +
        `${new Date(memberNow).toISOString()}: ${g.changes.length} leader changes [${g.changes.join(" ")}], answered ${g.answered}% of ${g.calls} (${g.failed} failed), ` +
        `confirm p50 ${g.confirmP50} ms, PATCH p50 ${g.patchP50} ms over ${g.patches}\n`);
      stopped = { at: guarded.at, guard: g.why }; await call("/stop", { run, n, clients });
    }
  }
  if (UNTIL && !untilStop) {
    const sp = await splitState().catch(() => null);
    const u = untilDropped(marks, sp?.state, Date.now(), AFTER_MS);
    for (const k of ["split", "seed", "dropped"]) if (u.marks[k] !== null && marks[k] === null) ev({ split: { [k]: new Date(u.marks[k]).toISOString(), lead: sp?.lead, dbBytes: sp?.dbBytes, min: +((u.marks[k] - t0) / 60_000).toFixed(1) } });
    marks = u.marks; line.split = sp && { dbBytes: sp.dbBytes, lead: sp.lead, stage: u.stage };
    if (u.stage !== stage) { stage = u.stage; stageAt[stage] = null; lastSpend = 0; }
    if (u.stop) { untilStop = { at: new Date().toISOString(), afterDroppedMin: +((Date.now() - marks.dropped) / 60_000).toFixed(1) }; await call("/stop", { run, n, clients }); ev({ untilStop }); }
  }
  if (Date.now() - lastSpend > 60_000) {
    lastSpend = Date.now(); line.spend = spend();
    if (line.spend !== null && line.spend >= STOP_LOAD && !stopped) { stopped = { at: new Date().toISOString(), usd: line.spend }; await call("/stop", { run, n, clients }); line.stopLoad = stopped; }
    if (UNTIL && line.spend !== null) {
      stageAt[stage] ??= line.spend;
      const used = +(line.spend - stageAt[stage]).toFixed(2);
      line.stageUsd = { [stage]: used };
      if (pageAt[stage] !== undefined && used > pageAt[stage] && !paged.has(stage)) { paged.add(stage); page(`stage ${stage} at $${used}, past $${pageAt[stage]} (150% of its plan); prefix $${line.spend}`); }
    }
  }
  ev({ watch: line });
  if (ps.every((p) => p.state === "done" || p.state === "idle" || String(p.state).startsWith("failed"))) break;
  // After UNTIL's stop every client ends within its tail (130 s); one that does not is not waited for past 5 minutes.
  if (untilStop && Date.now() - Date.parse(untilStop.at) > 300_000) { ev({ timeout: "clients not done 5 min after the stop", states }); break; }
  if (Date.now() > end + 600_000) { ev({ timeout: "clients not done 10 min after the last step" }); await call("/stop", { run, n, clients }); break; }
}

// Collect every client's chunks, then forget the run (the spec held the tokens).
// The full row's 2.4 h leaves thousands of chunks, so 16 clients' at once.
const chunks = [];
let nextClient = 0;
await Promise.all(Array.from({ length: Math.min(16, n) }, async () => {
  for (let i = nextClient++; i < n; i = nextClient++) {
    const { keys } = await call(`/list?prefix=${encodeURIComponent(`runs/${run}/${i}/`)}`);
    for (const k of keys.sort()) chunks.push(JSON.parse(gunzipSync(await call(`/get?key=${encodeURIComponent(k)}`)).toString()));
  }
}));
await call("/forget", { run, n, clients });
const samples = chunks.flatMap((c) => c.samples), sums = chunks.filter((c) => c.done).map((c) => c.summary);
writeFileSync(join(out, "cal-samples.json.gz"), gzipSync(JSON.stringify(samples)));
// Each opened issue and its first comment, for row.mjs `after`'s delivery order.
writeFileSync(join(out, "pairs.json"), JSON.stringify(sums.flatMap((s) => s.pairs ?? [])));
const errors = {};
for (const s of sums) for (const [k, v] of Object.entries(s.errors ?? {})) errors[k] = (errors[k] ?? 0) + v;
// UNTIL's one step ran from t0 to its stop, not its planned seconds: the table's rates are over the time it ran.
if (untilStop) steps[0] = [steps[0][0], Math.max(1, Math.round((Date.parse(untilStop.at) - t0) / 1000))];
const table = summarize(samples, steps);
for (const row of table) ev({ step: row });
// BF-62's 503s per step: every call's first answer, by call and reason, with each voter's sheds by gate in the step.
// A step's gates are read at the first progress read after it ended (every 10 s), so a few seconds of the next step
// can fall in it.
for (const row of refusedTable(sums, steps)) ev({ refused: { ...row, gates: gates[row.step] } });
// The meter lags by minutes: the last read waits LAG_S (300) after the load's end.
await sleep(Number(env.LAG_S ?? 300) * 1000);
// Each step's own window on the meter, read after the lag: its dollars a thousand commands. The meter's rows are
// timed by when the work ran, at a granularity of about a minute [unverified], so a 45 s step's window can take some
// of its neighbours'; the whole load's window, from t0 to the load's end plus one minute, is the firmer figure.
const iso = (ms) => new Date(Math.floor(ms / 1000) * 1000).toISOString().replace(/\.000Z$/, "Z");
let at = t0;
for (const [k, [rate, seconds]] of steps.entries()) {
  const usd = spend(iso(at), iso(at + seconds * 1000)), c = samples.filter((s) => s[1].startsWith("cmd:") && s[4] === k).length;
  ev({ stepUsd: { step: k, rate, seconds, commands: c, usd, usdPer1000: usd !== null && c ? +((usd * 1000) / c).toFixed(4) : null } });
  at += seconds * 1000;
}
const loadUsd = spend(iso(t0), iso(at + 60_000));
const spend1 = spend(), cmds = samples.filter((s) => s[1].startsWith("cmd:")).length;
ev({ summary: { run, clients: sums.length, of: n, stopped, terms: [...terms], spend0, spend1, loadUsd, commands: cmds,
  usdPer1000: loadUsd !== null && cmds ? +((loadUsd * 1000) / cmds).toFixed(4) : null,
  usdPerCommand: spend0 !== null && spend1 !== null && cmds ? +((spend1 - spend0) / cmds).toExponential(3) : null, cutAtTail: sums.reduce((s, x) => s + (x.cutAtTail ?? 0), 0),
  gitGB: +(sums.reduce((s, x) => s + (x.gitBytes ?? 0), 0) / 1e9).toFixed(3), maxLagMs: Math.max(0, ...sums.map((s) => s.lagMs?.max ?? 0)), maxSlotWaitMs: Math.max(0, ...sums.map((s) => s.slotWaits?.max ?? 0)),
  errors: Object.fromEntries(Object.entries(errors).sort((a, b) => b[1] - a[1]).slice(0, 25)) } });
// UNTIL=dropped ends without `MetaDropped` only when its steps or STOP_LOAD ran out first: the row did not split.
if (UNTIL && !untilStop) { ev({ untilFailed: { marks, stopped } }); process.exitCode = 9; }
// The early abort stopped the load: exit 10, so the chain tears down.
if (aborted?.why || guarded) process.exitCode = 10;
