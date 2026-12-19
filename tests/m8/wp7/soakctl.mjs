// LR-7's soak Worker from the orb (`tests/m8/results/m8-wp7-plan.md`, steps 1 to 5). Every name is under PREFIX
// (`graft-m8soak`), and `tests/fanout/prodguard.py` refuses a prefix that covers production's before anything else:
// the soak Worker is never deployed under `graft-prod`, though it sends load to it.
//   node tests/m8/wp7/soakctl.mjs deploy <out dir>          # wrangler deploy of <PREFIX>-soak; TOKEN and SINK_KEY drawn
//                                                            # once into <out> (0600) and put as secrets
//   node tests/m8/wp7/soakctl.mjs sink <out dir>            # prints the sink URL seed.mjs gives the hook
//   node tests/m8/wp7/soakctl.mjs start <out dir>           # sends <out>/spec.json with T0, MINUTES and EDGE/WEB
//   node tests/m8/wp7/soakctl.mjs status <out dir>          # the judged window, no tokens
//   node tests/m8/wp7/soakctl.mjs watch <out dir>           # status every WATCH_S (600); stops the soak at STOP_USD a day
//                                                            # on PREFIX, or a page (PAGES_FILE grows), and exits
//   node tests/m8/wp7/soakctl.mjs stop <out dir>
//   node tests/m8/wp7/soakctl.mjs down <out dir>            # stops it, deletes the Worker, reads back that it is gone
// LOCAL=<origin> skips wrangler: the Worker is already served there (bed.sh), and `deploy`/`down` only check it.
// Env for `start`: EDGE (the install's API origin), WEB (graft-front's origin, default EDGE), T0 (ISO, a minute; default
// the next whole minute), MINUTES (4320, 3 days), MINUTE_MS (60000), JOB_START_S (300), and for a bed's lighter load
// RATES ({read, write, web} a second) and EVERY ({pr, ci, ciAt} in minutes) as JSON.
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { randomBytes } from "node:crypto";
import { dirname, join } from "node:path";
import { config } from "./minutes.mjs";

const here = dirname(new URL(import.meta.url).pathname), root = join(here, "../../..");
const [cmd, out] = process.argv.slice(2);
if (!out) throw new Error("soakctl.mjs deploy|sink|start|status|watch|stop|down <out dir>");
const env = process.env, PREFIX = env.PREFIX ?? "graft-m8soak", NAME = `${PREFIX}-soak`;
execFileSync("python3", [join(root, "tests/fanout/prodguard.py"), PREFIX, NAME], { stdio: "inherit" });
const W = env.WRANGLER_BIN ?? join(root, "tests/m0/node_modules/.bin/wrangler");
const secret = (f) => {
  const p = join(out, f);
  if (!existsSync(p)) writeFileSync(p, randomBytes(24).toString("hex"), { mode: 0o600 });
  return readFileSync(p, "utf8").trim();
};
const TOKEN = secret("soak.token"), SINK_KEY = secret("sink.key");
const origin = () => env.LOCAL ?? `https://${NAME}.${env.CF_WORKERS_SUBDOMAIN}.workers.dev`;
const call = async (path, body) => {
  const r = await fetch(`${origin()}${path}`, { method: body ? "POST" : "GET", headers: { authorization: `Bearer ${TOKEN}` },
    body: body && JSON.stringify(body), signal: AbortSignal.timeout(60_000) });
  return { status: r.status, body: await r.json().catch(() => null) };
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const say = (...a) => console.log(new Date().toISOString().slice(0, 19), ...a);
const w = (...a) => execFileSync(W, a, { cwd: here, encoding: "utf8", stdio: ["pipe", "pipe", "pipe"], input: a.includes("secret") ? a.at(-1) === "TOKEN" ? TOKEN : SINK_KEY : undefined });

if (cmd === "deploy") {
  if (env.LOCAL) {
    const r = await call("/status");
    say(`local soak Worker at ${env.LOCAL}: ${r.status}`);
    process.exit(r.status === 200 ? 0 : 1);
  }
  const cfg = join(out, `${NAME}.json`);
  writeFileSync(cfg, JSON.stringify({ ...config({ name: NAME }), main: join(here, "soak.mjs") }, null, 1));
  w("deploy", "-c", cfg);
  for (const k of ["TOKEN", "SINK_KEY"]) w("secret", "put", k, "-c", cfg, k);
  const r = await call("/status");
  say(`${NAME} deployed: /status ${r.status}`);
  process.exit(r.status === 200 ? 0 : 1);
}
if (cmd === "sink") { console.log(`${origin()}/hook/${SINK_KEY}`); process.exit(0); }
if (cmd === "start") {
  const spec = JSON.parse(readFileSync(join(out, "spec.json"), "utf8"));
  const minuteMs = Number(env.MINUTE_MS ?? 60_000);
  const t0 = env.T0 ? Date.parse(env.T0) : Math.ceil((Date.now() + 5_000) / minuteMs) * minuteMs;
  const r = await call("/start", { spec: { ...spec, t0, minutes: Number(env.MINUTES ?? 4320), minuteMs, edge: env.EDGE, web: env.WEB ?? env.EDGE,
    jobStartS: Number(env.JOB_START_S ?? 300), ...(env.RATES ? { rates: JSON.parse(env.RATES) } : {}),
    ...(env.EVERY ? { every: JSON.parse(env.EVERY) } : {}) } });
  say(`start ${r.status} at ${new Date(t0).toISOString()}`);
  process.exit(r.status === 200 ? 0 : 1);
}
const brief = (s) => ({ state: s.state, minute: s.minute, budget: s.budget, pass: s.pass, jobs: s.jobs, sink: s.sink,
  n: Object.fromEntries(Object.entries(s.journeys ?? {}).map(([k, v]) => [k, [v.n, v.bad, v.thin]])) });
if (cmd === "status") { const r = await call("/status"); console.log(JSON.stringify(r.status === 200 ? brief(r.body) : r)); process.exit(r.status === 200 ? 0 : 1); }
if (cmd === "stop") { const r = await call("/stop", {}); say("stop", r.status); process.exit(r.status === 200 ? 0 : 1); }

// The spend on PREFIX since the day's 00:00Z, or null when the read failed (no account in a local bed).
const spend = () => {
  if (env.LOCAL) return Number(env.STUB_SPEND ?? 0);
  try {
    const day = new Date().toISOString().slice(0, 10);
    const o = execFileSync("python3", [join(root, "tests/fanout/acctcost.py"), `${day}T00:00:00Z`], { env: { ...env, PREFIX: `${PREFIX}-` }, encoding: "utf8", timeout: 110_000 });
    return JSON.parse(o.split("\n")[0]).prefix_usd;
  } catch { return null; }
};
if (cmd === "watch") {
  const STOP = Number(env.STOP_USD ?? 20), EVERY = Number(env.WATCH_S ?? 600) * 1000, pages = env.PAGES_FILE;
  const pageSize = () => (pages && existsSync(pages) ? statSync(pages).size : 0);
  const pages0 = pageSize();
  let failed = 0;
  for (;;) {
    const r = await call("/status").catch((e) => ({ status: 0, body: String(e) }));
    const usd = spend();
    failed = usd === null ? failed + 1 : 0;
    say(JSON.stringify({ usd, ...(r.status === 200 ? brief(r.body) : { status: r.status }) }));
    const why = usd !== null && usd >= STOP ? `spend $${usd} on ${PREFIX} today, at the $${STOP} stop`
      : failed >= 5 ? "five spend reads failed" : pageSize() > pages0 ? "graft-ops paged" : null;
    if (why) { say(`STOP: ${why}`); await call("/stop", {}); process.exit(2); }
    if (r.status === 200 && ["stopped", "idle", "done"].includes(r.body.state)) { say("the soak ended"); process.exit(0); }
    await sleep(EVERY);
  }
}
if (cmd === "down") {
  await call("/stop", {}).catch(() => undefined);
  if (env.LOCAL) { say("local: stopped"); process.exit(0); }
  const cfg = join(out, `${NAME}.json`);
  w("delete", "-c", cfg, "--force");
  const gone = await fetch(`${origin()}/status`, { signal: AbortSignal.timeout(30_000) }).then((r) => r.status).catch(() => 0);
  say(`${NAME} deleted; /status now ${gone}`);
  process.exit(gone === 200 ? 1 : 0);
}
throw new Error(`unknown command ${cmd}`);
