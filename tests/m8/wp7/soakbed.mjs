// soakbed's driver (`soakbed.sh`): LR-7's step 1 tools against a local install, as step 1 runs them on production
// once Ben approves WP9 and the soak, with only the bed's own pieces swapped in:
//   - a site admin through a test-faults edge's `/_bed/identity` (production has one from `graftyard admin account
//     --site-admin`, opsbed's check);
//   - the soak Worker (`soak.mjs`) served by wrangler's local workerd on SOAK_PORT, without
//     `global_fetch_strictly_public` so it reaches the loopback install, in place of `soakctl.mjs deploy`'s workers.dev
//     one; `soakctl.mjs` runs with LOCAL pointing at it, so every other command is the one step 1 runs.
// Then, in order: `soakctl.mjs sink`; `seed.mjs` twice (the second run must change nothing); `soakctl.mjs deploy` and
// `start` for MINUTES (10) minutes of 60 s at RATES (lighter than the plan's 2/1/1 a second: this checks the tools, not
// the bed's capacity), with CI every 2 minutes; a runner loop that registers one ephemeral runner a job with
// `graftyard runners register --labels self-hosted,soak` and runs actions/runner through an HTTPS front for the
// install's name (envbed's); `soakctl.mjs watch` until the soak ends. Checks, each printed PASS or FAIL:
//   - every minute has read, write and web requests and no journey has a bad minute;
//   - every CI push was judged, each job ran on the soak runner and started inside JOB_START_S;
//   - the hook's first attempts were read from its deliveries list, none bad, and the sink got at least as many
//     deliveries, every one signed;
//   - `watch` stops the soak at the spend limit (STUB_SPEND over STOP_USD) and exits 2; `down` stops it;
//   - `soakctl.mjs` refuses PREFIX=graft-prod before any call.
//   node tests/m8/wp7/soakbed.mjs <front> <bed dir>
import { createHash, randomBytes } from "node:crypto";
import { execFileSync, spawn } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { config } from "./minutes.mjs";

const [F, B] = process.argv.slice(2);
const here = dirname(new URL(import.meta.url).pathname), root = resolve(here, "../../..");
const OUT = join(B, "soak"), BED = readFileSync(join(B, "bed.token"), "utf8").trim();
const env = process.env, MINUTES = Number(env.MINUTES ?? 10), JOB_START_S = Number(env.JOB_START_S ?? 180);
const RATES = env.RATES ?? JSON.stringify({ read: 0.5, write: 0.25, web: 0.25 }), EVERY = JSON.stringify({ pr: 3, ci: 2, ciAt: 1 });
const PORT = Number(env.SOAK_PORT ?? 8872);
let LOCAL = `http://127.0.0.1:${PORT}`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const say = (...a) => console.log(new Date().toISOString().slice(11, 19), ...a);
mkdirSync(OUT, { recursive: true, mode: 0o700 });
const fails = [];
const check = (ok, what) => { console.log(`${ok ? "PASS" : "FAIL"} ${what}`); if (!ok) fails.push(what); };

// ---- the site admin, through `/_bed/identity` (envbed's helpers)
const OP = { account: null, key: null };
const TRI = { name: "Tri", sites: [0, 1, 2], home: 0, generation: 1, moving_from: null, at: 1 };
const be64 = (n) => { const b = Buffer.alloc(8); b.writeBigInt64BE(BigInt(n)); return b; };
const shard = (tag, body) => createHash("sha256").update(tag).update(body).digest().readUInt32BE(0) % 1024;
const accountShard = (id) => `names:${shard("graftyard/names/account/", be64(id))}`;
const loginShard = (l) => `names:${shard("graftyard/names/login/", Buffer.from(l.toLowerCase()))}`;
function token() {
  const A = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
  let s = "";
  while (s.length < 30) for (const b of randomBytes(32)) if (b < 248 && s.length < 30) s += A[b % 62];
  let crc = 0xffffffff;
  for (const c of Buffer.from(s)) { crc ^= c; for (let k = 0; k < 8; k++) crc = (crc >>> 1) ^ (0xedb88320 & -(crc & 1)); }
  let v = (crc ^ 0xffffffff) >>> 0;
  const tail = Array(6).fill("0");
  for (let i = 5; i >= 0; i--) { tail[i] = A[v % 62]; v = Math.floor(v / 62); }
  return `ghp_${s}${tail.join("")}`;
}
async function commit(chain, op, ...allowed) {
  for (let i = 0; ; i++) {
    const r = await fetch(`${F}/_bed/identity`, { method: "POST", headers: { "x-bed-token": BED },
      body: JSON.stringify({ chain, create: /^(names|tokens):/.test(chain), cmd: { cred: OP, op } }), signal: AbortSignal.timeout(120_000) });
    const t = await r.text();
    let v; try { v = JSON.parse(t); } catch { v = null; }
    if (!v?.outcome && i < 3) { await sleep(3000 * (i + 1)); continue; }
    const why = v?.outcome?.refused?.err ?? `${r.status} ${t.slice(0, 300)}`;
    if (!v?.outcome?.ok && !allowed.some((a) => JSON.stringify(why).includes(a))) throw new Error(`${chain} ${Object.keys(op)[0]}: ${JSON.stringify(why)}`);
    return v.outcome;
  }
}
const ADMIN_FILE = join(OUT, "site-admin.token");
if (!existsSync(ADMIN_FILE)) {
  // The `ids` group a login claim's new account id is leased from (`graftyard install` creates it on production).
  const ids = await (await fetch(`${F}/mk?chain=ids&record=${encodeURIComponent(JSON.stringify(TRI))}`)).json();
  if (ids.role !== "leader") throw new Error(`mk ids: ${JSON.stringify(ids)}`);
  const u = { id: 7800001, login: "soakop" };
  await commit(accountShard(1), { InitPlacement: { owner: 1, record: TRI } }, "RecordExists");
  await commit("authz:1", { Open: { kind: "Org", enterprise: null } }, "AlreadyOpened");
  await commit(accountShard(u.id), { PutAccount: { id: u.id, suspended: false, sessions_not_before: 0 } });
  await commit(accountShard(u.id), { InitPlacement: { owner: u.id, record: TRI } }, "RecordExists");
  await commit(loginShard(u.login), { ClaimLogin: { login: u.login, kind: "User", account: u.id } }, "Taken");
  await commit(accountShard(u.id), { SetAccountLogin: { account: u.id, login: u.login } });
  await commit(`authz:${u.id}`, { Open: { kind: "User", enterprise: null } }, "AlreadyOpened");
  await commit(`identity:${u.id}`, { Create: { login: u.login, kind: "User", created: Date.now() } }, "AlreadyCreated");
  const text = token();
  const h = createHash("sha256").update("graftyard/token/").update(text.slice(4, 34)).digest();
  await commit(`tokens:${h.readUInt32BE(0) % 3072}`, { Store: { hash: [...h], kind: "Pat", account: u.id, scopes: 1, expires: null } });
  await commit("authz:1", { SetMember: { user: u.id, role: "Admin" } });
  writeFileSync(ADMIN_FILE, text, { mode: 0o600 });
}
say("site admin soakop seeded");
const USERS = 4;

// ---- soakctl, with LOCAL at the bed's soak Worker
// Asynchronous: this process also serves the local Worker (unstable_dev), so a blocking child would stall it.
const run = (cmd, args, opts) => new Promise((ok) => {
  const c = spawn(cmd, args, { ...opts, stdio: ["ignore", "pipe", "pipe"] });
  let stdout = "", stderr = "";
  c.stdout.on("data", (d) => { stdout += d; if (opts.echo) process.stdout.write(d); });
  c.stderr.on("data", (d) => (stderr += d));
  c.on("exit", (status) => ok({ status, stdout, stderr }));
});
const ctl = async (cmd, extra = {}, echo = false) => {
  const r = await run("node", [join(here, "soakctl.mjs"), cmd, OUT], { env: { ...env, LOCAL, ...extra }, echo });
  if (r.status !== 0 && cmd !== "watch") console.log(`soakctl ${cmd}: ${r.stderr.trim().slice(-400)}`);
  return r;
};
await ctl("sink");  // draws soak.token and sink.key, which the local Worker takes as vars
const WRANGLER = env.WRANGLER_CLI ?? join(root, "tests/m0/node_modules/wrangler/wrangler-dist/cli.js");
const { unstable_dev } = await import(WRANGLER);
const cfg = { ...config({ name: "soakbed-soak", main: join(here, "soak.mjs") }), compatibility_flags: ["nodejs_compat"],
  vars: { TOKEN: readFileSync(join(OUT, "soak.token"), "utf8").trim(), SINK_KEY: readFileSync(join(OUT, "sink.key"), "utf8").trim() } };
writeFileSync(join(OUT, "wrangler.json"), JSON.stringify(cfg), { mode: 0o600 });
const worker = await unstable_dev(cfg.main, { config: join(OUT, "wrangler.json"), port: PORT, persistTo: join(OUT, "state"),
  experimental: { disableExperimentalWarning: true }, logLevel: "error" });
process.on("exit", () => { void worker.stop(); });
LOCAL = `http://${worker.address}:${worker.port}`;
const sink = (await ctl("sink")).stdout.trim();
check(sink.startsWith(`${LOCAL}/hook/`) && /\/hook\/[0-9a-f]{48}$/.test(sink), `soakctl sink names the Worker's /hook/<key> (${LOCAL})`);

// ---- the seed, twice
const seed = () => run("node", [join(here, "seed.mjs"), F, ADMIN_FILE, sink, OUT], { env: { ...env, USERS: String(USERS), REPOS: "2", ISSUES: "6" } });
let t = Date.now(), s1 = await seed();
console.log(s1.stdout.trim(), s1.stderr.trim().slice(-800));
check(s1.status === 0, `seed.mjs seeded graftyard-soak in ${Math.round((Date.now() - t) / 1000)} s`);
if (s1.status !== 0) process.exit(1);
const spec1 = JSON.parse(readFileSync(join(OUT, "spec.json"), "utf8"));
const s2 = await seed(), spec2 = JSON.parse(readFileSync(join(OUT, "spec.json"), "utf8"));
const same = (k) => JSON.stringify(spec1[k]) === JSON.stringify(spec2[k]);
check(s2.status === 0 && ["users", "hook", "hookSecret", "pull", "main", "issues", "repos"].every(same),
  `a second seed.mjs run changes nothing (exit ${s2.status}; ${["users", "hook", "pull", "main", "issues"].filter((k) => !same(k)).join(",") || "same spec"})`);
check(spec2.users.length === 4 && spec2.repos.length === 2 && spec2.issues === 6 && /^[0-9a-f]{40}$/.test(spec2.main),
  `spec.json: ${spec2.users.length} users, repos ${spec2.repos.join(" ")}, ${spec2.issues} issues, PR #${spec2.pull}, hook ${spec2.hook}`);
writeFileSync(join(OUT, "owner.token"), spec2.admin, { mode: 0o600 });

// ---- the runner loop: one ephemeral runner a job, registered with the product's CLI (envbed's HTTPS front)
let front = null;
async function tlsFront() {
  if (front) return front;
  const host = "mb.example", k = join(OUT, "tls");
  mkdirSync(k, { recursive: true });
  const ssl = (args) => execFileSync("openssl", args, { stdio: ["ignore", "pipe", "pipe"] });
  ssl(["req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-nodes", "-days", "1", "-subj", "/CN=soakbed-ca",
    "-keyout", join(k, "ca.key"), "-out", join(k, "ca.pem")]);
  ssl(["req", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-nodes", "-subj", `/CN=${host}`, "-keyout", join(k, "tls.key"), "-out", join(k, "tls.csr")]);
  writeFileSync(join(k, "san.ext"), `subjectAltName=DNS:${host}\n`);
  ssl(["x509", "-req", "-in", join(k, "tls.csr"), "-CA", join(k, "ca.pem"), "-CAkey", join(k, "ca.key"), "-CAcreateserial",
    "-days", "1", "-extfile", join(k, "san.ext"), "-out", join(k, "tls.pem")]);
  if (!readFileSync("/etc/hosts", "utf8").includes(` ${host} `)) {
    execFileSync("sudo", ["-n", "tee", "-a", "/etc/hosts"], { input: `127.0.0.1 ${host} # soakbed\n`, stdio: ["pipe", "ignore", "inherit"] });
  }
  execFileSync("sudo", ["-n", "sysctl", "-q", "-w", "net.ipv4.ip_unprivileged_port_start=443"]);
  const { createServer } = await import("node:https");
  const srv = createServer({ key: readFileSync(join(k, "tls.key")), cert: readFileSync(join(k, "tls.pem")) }, (req, res) => {
    const chunks = [];
    req.on("data", (c) => chunks.push(c));
    req.on("end", async () => {
      try {
        const headers = { ...req.headers };
        delete headers.host; delete headers.connection; delete headers["accept-encoding"];
        const r = await fetch(`${F}${req.url}`, { method: req.method, headers, redirect: "manual", body: chunks.length ? Buffer.concat(chunks) : undefined });
        const out = Buffer.from(await r.arrayBuffer());
        const h = {};
        r.headers.forEach((v, n) => { if (!["content-encoding", "content-length", "transfer-encoding", "connection"].includes(n)) h[n] = v; });
        res.writeHead(r.status, h);
        res.end(out);
      } catch (e) { res.writeHead(502); res.end(String(e)); }
    });
  });
  await new Promise((ok) => srv.listen(443, "127.0.0.1", ok));
  front = { env: { SSL_CERT_FILE: join(k, "ca.pem"), NO_PROXY: `${env.NO_PROXY ?? ""},${host}`, no_proxy: `${env.no_proxy ?? ""},${host}` }, srv };
  return front;
}
const tls = await tlsFront();
let running = true, child = null;
const ran = { registered: 0, jobs: 0, failedRegs: 0 };
const runnerLog = join(OUT, "runner.out");
writeFileSync(runnerLog, "");
const runnerLoop = (async () => {
  for (let n = 0; running; n++) {
    const jit = join(OUT, `runner-${n}.jitconfig`);
    const reg = await run(join(root, "target/debug/graftyard"), ["runners", "register", "--edge", F, "--token-file", join(OUT, "owner.token"),
      "--repo", spec2.repo, "--labels", `self-hosted,${spec2.runnerLabel}`, "--name", `soak-${n}`, "--out", jit], { env });
    if (reg.status !== 0) { ran.failedRegs++; say("register:", reg.stderr.trim().slice(0, 200)); await sleep(5000); n--; continue; }
    ran.registered++;
    for (const f of [".runner", ".credentials", ".credentials_rsaparams"]) rmSync(join(env.RUNNER, f), { force: true });
    child = spawn("bash", ["-c", `exec ./run.sh --jitconfig "$(cat ${JSON.stringify(jit)})" >> ${JSON.stringify(runnerLog)} 2>&1`],
      { cwd: env.RUNNER, stdio: "ignore", detached: true, env: { ...env, ...tls.env } });
    const code = await new Promise((ok) => child.on("exit", ok));
    rmSync(jit, { force: true });
    child = null;
    if (running) { ran.jobs++; say(`runner soak-${n} exited ${code}`); }
  }
})();
const stopRunner = () => { running = false; if (child) try { process.kill(-child.pid, "SIGKILL"); } catch {} };
process.on("exit", stopRunner);

// ---- deploy (LOCAL: the Worker answers), start, watch
const dep = await ctl("deploy");
check(dep.status === 0, `soakctl deploy: ${dep.stdout.trim()}`);
const st = await ctl("start", { EDGE: F, MINUTES: String(MINUTES), MINUTE_MS: "60000", JOB_START_S: String(JOB_START_S), RATES, EVERY });
check(st.status === 0, `soakctl start: ${st.stdout.trim()}`);
const watch = await ctl("watch", { WATCH_S: "60", STUB_SPEND: "0" }, true);
check(watch.status === 0 && /the soak ended/.test(watch.stdout), `soakctl watch followed the soak to its end (exit ${watch.status})`);
stopRunner();
await runnerLoop.catch(() => undefined);

// ---- the verdict
const H = { authorization: `Bearer ${cfg.vars.TOKEN}` };
const s = await (await fetch(`${LOCAL}/status`, { headers: H })).json();
const rows = await (await fetch(`${LOCAL}/rows`, { headers: H })).json();
writeFileSync(join(OUT, "status.json"), JSON.stringify(s, null, 1));
const n = (m, j) => rows.find((r) => r.minute === m && r.journey === j)?.n ?? 0;
for (const j of ["read", "write", "web"]) {
  const empty = [...Array(MINUTES).keys()].filter((m) => !n(m, j));
  check(!empty.length && !(s.journeys[j]?.badMinutes ?? []).length,
    `${j}: ${s.journeys[j]?.n} requests over ${s.journeys[j]?.minutes} minutes, bad minutes ${JSON.stringify(s.journeys[j]?.badMinutes)}, none empty (${empty.join(",") || "ok"})`);
}
const codes = s.codes.filter((c) => c.status === 0 || c.status >= 400).map((c) => `${c.journey}/${c.kind} ${c.status}x${c.n}`);
console.log("non-2xx answers:", codes.join(", ") || "none");
// Web pages are graft-front's, which the bed has not got, so only the read and write kinds must all answer 2xx.
const off = s.codes.filter((c) => c.journey !== "web" && c.status >= 400).map((c) => `${c.journey}/${c.kind} ${c.status}x${c.n}`);
check(!off.length, `every read and write answered 2xx (${off.join(", ") || "none other"})`);
const ciMinutes = [...Array(MINUTES).keys()].filter((m) => m % 2 === 1).length;
check(s.jobs.n === ciMinutes && s.jobs.done === s.jobs.n && s.journeys["job-start"]?.n === s.jobs.n && !(s.journeys["job-start"]?.badMinutes ?? []).length,
  `job start: ${s.jobs.n} CI pushes of ${ciMinutes}, ${s.jobs.done} judged, bad minutes ${JSON.stringify(s.journeys["job-start"]?.badMinutes)}`);
const out = readFileSync(runnerLog, "utf8");
const succeeded = (out.match(/completed with result: Succeeded/g) ?? []).length;
check(succeeded >= ciMinutes, `the soak runner ran ${succeeded} jobs to success (${ran.registered} registrations, ${ran.failedRegs} retried)`);
const hook = s.journeys.hook;
check((hook?.n ?? 0) > 0 && !(hook.badMinutes ?? []).length && s.sink.n >= hook.n && s.sink.unsigned === 0,
  `webhook first attempts: ${hook?.n} read, bad minutes ${JSON.stringify(hook?.badMinutes)}; the sink got ${s.sink.n}, ${s.sink.unsigned} unsigned`);
console.log(JSON.stringify({ pass: s.pass, budget: s.budget, state: s.state }));

// ---- the stops
const over = await ctl("watch", { WATCH_S: "1", STUB_SPEND: "25" });
const after = await (await fetch(`${LOCAL}/status`, { headers: H })).json();
check(over.status === 2 && /STOP: spend \$25/.test(over.stdout) && after.state === "stopped", `watch stops the soak at the spend limit (exit ${over.status}, state ${after.state})`);
const down = await ctl("down");
check(down.status === 0, `soakctl down: ${down.stdout.trim()}`);
const prod = await ctl("status", { PREFIX: "graft-prod" });
check(prod.status !== 0 && /production prefix/.test(prod.stdout + prod.stderr), "soakctl refuses PREFIX=graft-prod before any call");

tls.srv.close();
await worker.stop();
console.log(`soakbed: ${fails.length ? `FAIL (${fails.length}: ${fails.join("; ")})` : "PASS"}`);
process.exit(fails.length ? 1 : 0);
