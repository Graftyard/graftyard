// LR-7's step 0 at $0 (`tests/m8/results/m8-wp7-plan.md`): the soak client (`soak.mjs`) in local workerd against a
// fake edge (`fake.mjs`) for MINUTES minutes of MINUTE_MS (default 30 of 60 s), with planted faults, and workerd killed
// and started again on the same storage at the halfway minute. It passes only if:
//   - every minute after the start ran each journey at its rate (60 a minute or more, scaled with MINUTE_MS), except
//     the minute of the restart;
//   - the verdict names exactly the planted bad minutes: reads in FAIL_READS, webhook first attempts in FAIL_HOOKS,
//     and job starts in LATE_JOBS, the last two in the web budget, and no write minute;
//   - the sink received every first attempt the fake edge sent, each signed;
//   - the run resumed from storage after the restart, with no minute counted twice.
//   node tests/m8/wp7/bed.mjs                  # 30 minutes
//   MINUTES=6 MINUTE_MS=10000 node tests/m8/wp7/bed.mjs   # a 1-minute check of the wiring
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { config } from "./minutes.mjs";

const here = dirname(new URL(import.meta.url).pathname);
const WRANGLER = process.env.WRANGLER_CLI ?? resolve(here, "../../m0/node_modules/wrangler/wrangler-dist/cli.js");
const { unstable_dev } = await import(WRANGLER);
const env = process.env;
const MINUTES = Number(env.MINUTES ?? 30), MINUTE_MS = Number(env.MINUTE_MS ?? 60_000);
const scale = MINUTE_MS / 60_000, half = Math.floor(MINUTES / 2);
// CI pushes every 2 minutes, in odd minutes; PRs every 3.
const every = { pr: 3, ci: 2, ciAt: 1 };
const list = (v, d) => (v ?? d).split(",").filter(Boolean).map(Number);
const FAIL_READS = list(env.FAIL_READS, `${Math.min(3, MINUTES - 2)}`), FAIL_HOOKS = list(env.FAIL_HOOKS, `${Math.min(4, MINUTES - 2)}`);
const LATE_JOBS = list(env.LATE_JOBS, `${MINUTES > 8 ? half + 2 + ((half + 2) % 2 ? 0 : 1) : 1}`);
const JOB_START_S = Math.max(10, Math.round(30 * scale * 4));

const dir = mkdtempSync(join(tmpdir(), "soakbed-")), state = join(dir, "state");
const cfg = { ...config({ name: "soakbed", main: resolve(here, "fake.mjs") }), compatibility_flags: ["nodejs_compat"] };
cfg.durable_objects.bindings.push({ name: "EDGE", class_name: "FakeEdge" });
cfg.migrations[0].new_sqlite_classes.push("FakeEdge");
cfg.vars = { TOKEN: "soak-bed-token", SINK_KEY: "sinkkey" };
writeFileSync(join(dir, "wrangler.json"), JSON.stringify(cfg));
const PORT = Number(env.PORT ?? 8871);
const up = () => unstable_dev(cfg.main, { config: join(dir, "wrangler.json"), port: PORT, experimental: { disableExperimentalWarning: true }, logLevel: "error", persistTo: state });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const say = (...a) => console.log(new Date().toISOString().slice(11, 19), ...a);

let w = await up();
const origin = `http://${w.address}:${w.port}`;
const H = { authorization: "Bearer soak-bed-token" };
const post = async (path, body) => (await w.fetch(path, { method: "POST", headers: H, body: JSON.stringify(body) })).json();
const get = async (path) => (await w.fetch(path, { headers: H })).json();

const t0 = Math.ceil((Date.now() + 5_000) / 1000) * 1000;
const users = Array.from({ length: 20 }, (_, k) => ({ login: `soak${k}`, token: `ghp_soakbed${String(k).padStart(4, "0")}` }));
const spec = { t0, minutes: MINUTES, minuteMs: MINUTE_MS, edge: `${origin}/edge`, web: `${origin}/edge`, repo: "graftyard-soak/s1", main: "a".repeat(40),
  users, admin: "ghp_soakadmin", issues: 20, firstIssue: 1, pull: 77, hook: 1, hookSecret: "bed-secret", every, jobStartS: JOB_START_S };
await w.fetch(`${origin}/edge/_fake/plan`, { method: "POST", body: JSON.stringify({ t0, minuteMs: MINUTE_MS, failReads: FAIL_READS, failHooks: FAIL_HOOKS, lateJobs: LATE_JOBS, jobStartS: JOB_START_S, hookSecret: "bed-secret", sinkKey: "sinkkey" }) });
say("start", { MINUTES, MINUTE_MS, FAIL_READS, FAIL_HOOKS, LATE_JOBS, JOB_START_S });
await post("/start", { spec });

// The restart: workerd stops at the halfway minute's middle and starts again on the same storage.
const restartAt = t0 + half * MINUTE_MS + MINUTE_MS / 2;
await sleep(restartAt - Date.now());
say("restart at minute", half);
await w.stop();
await sleep(2_000);
w = await up();
const end = t0 + MINUTES * MINUTE_MS + (JOB_START_S * 1000 + 2 * MINUTE_MS);
for (let m = half + 1; Date.now() < end; m++) {
  await sleep(Math.min(MINUTE_MS * 5, end - Date.now()));
  const s = await get("/status");
  say("minute", s.minute, s.state, JSON.stringify(s.budget), "jobs", JSON.stringify(s.jobs), "sink", JSON.stringify(s.sink));
}
await sleep(MINUTE_MS);
const s = await get("/status"), rows = await get("/rows");
const sent = await (await w.fetch(`${origin}/edge/_fake/sent`)).json();
await post("/stop", {});
await w.stop();
rmSync(dir, { recursive: true, force: true });

const fails = [];
const check = (ok, what) => { console.log(`${ok ? "ok  " : "FAIL"} ${what}`); if (!ok) fails.push(what); };
const minReq = Math.round(60 * scale);
const n = (m, j) => rows.find((r) => r.minute === m && r.journey === j)?.n ?? 0;
for (const j of ["read", "write", "web"]) {
  const short = [...Array(MINUTES).keys()].filter((m) => m !== half && n(m, j) < minReq * (j === "read" ? 2 : 1));
  check(!short.length, `${j}: every minute but the restart's sent its rate (${minReq * (j === "read" ? 2 : 1)}+); short: ${short.join(",") || "none"}`);
}
const eq = (a, b) => JSON.stringify([...a].sort((x, y) => x - y)) === JSON.stringify([...b].sort((x, y) => x - y));
check(eq(s.journeys.read?.badMinutes ?? [], FAIL_READS), `read bad minutes ${JSON.stringify(s.journeys.read?.badMinutes)} are the planted ${FAIL_READS}`);
check(eq(s.journeys.write?.badMinutes ?? [], []), `no write minute is bad (${JSON.stringify(s.journeys.write?.badMinutes)})`);
check(eq(s.journeys.hook?.badMinutes ?? [], FAIL_HOOKS), `webhook first-attempt bad minutes ${JSON.stringify(s.journeys.hook?.badMinutes)} are the planted ${FAIL_HOOKS}`);
check(eq(s.journeys["job-start"]?.badMinutes ?? [], LATE_JOBS), `job-start bad minutes ${JSON.stringify(s.journeys["job-start"]?.badMinutes)} are the planted ${LATE_JOBS}`);
check(eq(s.budget.web, [...new Set([...FAIL_HOOKS, ...LATE_JOBS])]), `the web budget counts both: ${JSON.stringify(s.budget.web)}`);
const ciMinutes = [...Array(MINUTES).keys()].filter((m) => m % every.ci === every.ciAt);
check(s.jobs.n >= ciMinutes.length - 1 && s.jobs.done === s.jobs.n, `every CI push was judged: ${JSON.stringify(s.jobs)} of ${ciMinutes.length} CI minutes`);
check(s.journeys["job-start"]?.n === s.jobs.n, `one job-start row a CI push (${s.journeys["job-start"]?.n})`);
check(s.sink.n === sent.ok && s.sink.unsigned === 0, `the sink got every signed first attempt the edge sent (${s.sink.n} of ${sent.ok}; ${sent.attempts} attempts)`);
check((s.journeys.hook?.n ?? 0) === sent.attempts, `the reader counted every first attempt once (${s.journeys.hook?.n} of ${sent.attempts})`);
check(rows.some((r) => r.minute > half && r.journey === "read") && rows.every((r) => r.n < minReq * 4), "the run resumed after the restart, no minute counted twice");
console.log(JSON.stringify({ pass: s.pass, budget: s.budget }));
process.exit(fails.length ? 1 : 0);
