// envbed's driver (M7-WP14's deployments, BF-86's deployment clause, at $0 in local workerd; `run.sh`): through a
// test-faults edge's `/_bed/identity` as the operator, users `m7da` (the org's admin), `m7dr` (a member, in team
// "Release Managers") and `m7dw` (a member), each with a PAT, and org `m7d`. Then through the API:
//   1. `m7d/app`, with `m7dr` granted read through its team and `m7dw` write through team "Developers".
//   2. `PUT /environments/production` with the team as its reviewer and admin bypass off; a writer's `PUT` is 404,
//      and a branch policy is 422.
//   3. A push of `.github/workflows/deploy.yml` (one job, `deploy`, with `environment: production`) queues one `push`
//      run; the run and its job read `waiting`, and `pending_deployments` lists `production` with
//      `current_user_can_approve` true for `m7dr` and false for `m7dw`. No runner is registered, so an approved job
//      stays queued.
//   4. `m7dw`'s `POST pending_deployments` is 422 and the job still waits; the admin's bypass is 422 (bypass off);
//      `m7dr`'s approval is 200, the job reads `queued`, and `approvals` lists it.
//   5. A second push queues a second run; `m7dr` rejects it, its job fails and the run concludes `failure`.
//   6. A third push, then `DELETE /environments/production`: its waiting job fails.
//   7. Piece 2's deployments (`decisions/DECISIONS.md`, "`deployments`"): each run's job has one `production`
//      deployment whose statuses read waiting, queued, in_progress, success for the approved one (with RUNNER; else
//      waiting, queued) and waiting, failure for the rejected and the deleted one, and the delete is not undone. A
//      push whose job names `staging`, which does not exist, creates it with no rules and a queued deployment. Through
//      REST: a failing required context is 409, `[]` is 201, its status 201, a delete of the active deployment among
//      others 422, and of an inactive one 204. A hook gets `deployment` and `deployment_status` deliveries. `GH=1`:
//      `gh api` lists the same deployments and statuses through a local HTTPS name.
// Checks are written to <out>/envbed.jsonl. Exits 1 on any failure.
//   node tests/envbed/drive.mjs <edge> <bed token file> <out dir> [--mk]
// On a live install (`m4a.sh`): ENVBED_TAG suffixes every login (org `m7d<tag>`, users `m7da<tag>`...) and ENVBED_ID
// is the id base (users base+1..3, org base+10), so a rerun takes new names. RUNNER=<unpacked actions/runner 2.338.2>
// registers one ephemeral runner for the repository right after the first push (`jitconfig`, JIT=<its binary>): it
// must not be offered the waiting job in the next 60 s, and after the approval it must run it to `success`. In the
// local bed, LOCAL_HOST=<HOST> (`run.sh` sets it) serves that name over HTTPS for the runner and for `GH=1`.
import { createHash, randomBytes } from "node:crypto";
import { execFileSync, spawn } from "node:child_process";
import { appendFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const [EDGE, BEDFILE, OUT, ...flags] = process.argv.slice(2);
const MK = flags.includes("--mk");
const BED = readFileSync(BEDFILE, "utf8").trim();
const OP = { account: null, key: null };
const TRI = { name: "Tri", sites: [0, 1, 2], home: 0, generation: 1, moving_from: null, at: 1 };
const INSTALL = 1;
const T = process.env.ENVBED_TAG ?? "";
const ID = Number(process.env.ENVBED_ID ?? 7700000);
const ORG = { id: ID + 10, login: `m7d${T}` };
const USERS = [{ id: ID + 1, login: `m7da${T}` }, { id: ID + 2, login: `m7dr${T}` }, { id: ID + 3, login: `m7dw${T}` }];
const [A, R, W] = USERS.map((u) => u.login);
const REPO = `${ORG.login}/app`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
mkdirSync(OUT, { recursive: true });
const J = join(OUT, "envbed.jsonl");
const fails = [];
function check(name, ok, facts = {}) {
  appendFileSync(J, JSON.stringify({ check: name, ok: !!ok, at: new Date().toISOString(), ...facts }) + "\n");
  console.log(`${ok ? "PASS" : "FAIL"} ${name} ${JSON.stringify(facts).slice(0, 400)}`);
  if (!ok) fails.push(name);
}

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

const made = new Set();
async function mk(chain) {
  if (!MK || made.has(chain)) return;
  const r = await fetch(`${EDGE}/mk?chain=${chain}&record=${encodeURIComponent(JSON.stringify(TRI))}`);
  const v = await r.json();
  if (v.role !== "leader") throw new Error(`mk ${chain}: ${JSON.stringify(v)}`);
  made.add(chain);
}
async function commit(chain, op, ...allowed) {
  if (/^(names|tokens):/.test(chain)) await mk(chain);
  for (let i = 0; ; i++) {
    const r = await fetch(`${EDGE}/_bed/identity`, { method: "POST", headers: { "x-bed-token": BED },
      body: JSON.stringify({ chain, create: !MK && /^(names|tokens):/.test(chain), cmd: { cred: OP, op } }),
      signal: AbortSignal.timeout(120_000) });
    const t = await r.text();
    let v; try { v = JSON.parse(t); } catch { v = null; }
    if (!v?.outcome && i < 3) { await sleep(3000 * (i + 1)); continue; }
    const why = v?.outcome?.refused?.err ?? `${r.status} ${t.slice(0, 300)}`;
    if (!v?.outcome?.ok && !allowed.some((a) => JSON.stringify(why).includes(a))) throw new Error(`${chain} ${Object.keys(op)[0]}: ${JSON.stringify(why)}`);
    return v.outcome;
  }
}
async function account(o, kind) {
  await commit(accountShard(o.id), { PutAccount: { id: o.id, suspended: false, sessions_not_before: 0 } });
  await commit(accountShard(o.id), { InitPlacement: { owner: o.id, record: TRI } }, "RecordExists");
  await commit(loginShard(o.login), { ClaimLogin: { login: o.login, kind, account: o.id } }, "Taken");
  await commit(accountShard(o.id), { SetAccountLogin: { account: o.id, login: o.login } });
  await commit(`authz:${o.id}`, { Open: { kind, enterprise: null } }, "AlreadyOpened");
}

const tokens = {};
async function api(method, path, who, body) {
  for (let i = 0; ; i++) {
    const h = { accept: "application/vnd.github+json", "user-agent": "graftyard-envbed" };
    if (who) h.authorization = `token ${tokens[who]}`;
    if (body !== undefined) h["content-type"] = "application/json";
    const url = `${EDGE}${path.startsWith("/api/") ? "" : "/api/v3"}${path}`;
    const r = await fetch(url, { method, headers: h, body: body === undefined ? undefined : JSON.stringify(body),
      signal: AbortSignal.timeout(120_000) });
    const t = await r.text();
    if (r.status >= 500 && i < 4) { await sleep(3000 * (i + 1)); continue; }
    let b; try { b = t ? JSON.parse(t) : null; } catch { b = t.slice(0, 300); }
    // Only statuses the GHES 3.22 description documents for the route are kept: it lists no 404, no 422 for a review,
    // and a 409 for a deployment create with no body.
    const deploy = /\/deployments(\/|$|\?)/.test(path);
    const documented = r.status < 300 || (r.status === 422 && (method === "PUT" || deploy));
    if (process.env.REPLIES && documented && /environments|pending_deployments|approvals|\/deployments/.test(path)) {
      const tpl = path.replace(/\?.*$/, "").replace(/^\/repos\/[^/]+\/[^/]+/, "/repos/{owner}/{repo}")
        .replace(/\/runs\/\d+/, "/runs/{run_id}").replace(/\/environments\/[^/?]+/, "/environments/{environment_name}")
        .replace(/\/deployments\/\d+/, "/deployments/{deployment_id}").replace(/\/statuses\/\d+/, "/statuses/{status_id}");
      const n = `${method}-${tpl.replace(/[^a-z_]+/gi, "-")}-${r.status}`.replace(/-+/g, "-");
      writeFileSync(join(process.env.REPLIES, `envbed-${n}.rest.json`), JSON.stringify({ method, path: tpl, status: r.status, body: b }));
    }
    return { status: r.status, body: b };
  }
}

// ---- seed
if (MK) await mk("ids");
await commit(accountShard(INSTALL), { InitPlacement: { owner: INSTALL, record: TRI } }, "RecordExists");
await commit(`authz:${INSTALL}`, { Open: { kind: "Org", enterprise: null } }, "AlreadyOpened");
for (const u of USERS) {
  await account(u, "User");
  await commit(`identity:${u.id}`, { Create: { login: u.login, kind: "User", created: Date.now() } }, "AlreadyCreated");
  const text = token();
  const h = createHash("sha256").update("graftyard/token/").update(text.slice(4, 34)).digest();
  await commit(`tokens:${h.readUInt32BE(0) % 3072}`, { Store: { hash: [...h], kind: "Pat", account: u.id, scopes: 1, expires: null } });
  tokens[u.login] = text;
}
await account(ORG, "Org");
await commit(`authz:${ORG.id}`, { SetMember: { user: USERS[0].id, role: "Admin" } });
await commit(`authz:${ORG.id}`, { SetMember: { user: USERS[1].id, role: "Member" } });
await commit(`authz:${ORG.id}`, { SetMember: { user: USERS[2].id, role: "Member" } });
console.log("seeded m7d with m7da (admin), m7dr and m7dw");

// ---- 1. The repository, the team and its grant
const made1 = await api("POST", `/orgs/${ORG.login}/repos`, A, { name: "app", private: true });
check("m7da creates m7d/app", made1.status === 201, { status: made1.status });
const team = await api("POST", `/orgs/${ORG.login}/teams`, A, { name: "Release Managers" });
check("m7da creates team Release Managers", team.status === 201, { status: team.status, slug: team.body?.slug });
const teamId = team.body?.id;
const mem = await api("PUT", `/orgs/${ORG.login}/teams/release-managers/memberships/${R}`, A, {});
const grant = await api("PUT", `/orgs/${ORG.login}/teams/release-managers/repos/${REPO}`, A, { permission: "pull" });
check("m7dr joins the team, which gets read on m7d/app", mem.status === 200 && grant.status === 204,
  { membership: mem.status, grant: grant.status });
// An org member's permission comes from the org, not a collaborator row (422), so `m7dw` writes through a team.
const devs = await api("POST", `/orgs/${ORG.login}/teams`, A, { name: "Developers" });
const devm = await api("PUT", `/orgs/${ORG.login}/teams/developers/memberships/${W}`, A, {});
const devg = await api("PUT", `/orgs/${ORG.login}/teams/developers/repos/${REPO}`, A, { permission: "push" });
check("m7dw writes on m7d/app through team Developers", devs.status === 201 && devm.status === 200 && devg.status === 204,
  { team: devs.status, membership: devm.status, grant: devg.status });

// ---- 2. The environment
const rules = { wait_timer: 0, prevent_self_review: false, reviewers: [{ type: "Team", id: teamId }],
  deployment_branch_policy: null, can_admins_bypass: false };
const byWriter = await api("PUT", `/repos/${REPO}/environments/production`, W, rules);
check("a writer's PUT /environments is 404 (admin only)", byWriter.status === 404, { status: byWriter.status });
const policy = await api("PUT", `/repos/${REPO}/environments/production`, A,
  { ...rules, deployment_branch_policy: { protected_branches: true, custom_branch_policies: false } });
check("a branch policy is 422 (F257's row)", policy.status === 422, { status: policy.status, message: policy.body?.message });
const put = await api("PUT", `/repos/${REPO}/environments/production`, A, rules);
const envId = put.body?.id;
check("PUT /environments/production: 200 with a required_reviewers rule naming the team", put.status === 200
  && put.body?.protection_rules?.[0]?.type === "required_reviewers"
  && put.body?.protection_rules?.[0]?.reviewers?.[0]?.reviewer?.id === teamId,
  { status: put.status, rules: put.body?.protection_rules });
const list = await api("GET", `/repos/${REPO}/environments`, R);
check("a reader lists one environment", list.status === 200 && list.body?.total_count === 1
  && list.body.environments[0].id === envId, { status: list.status, total: list.body?.total_count });

// ---- 3. Pushes and runs
const dir = mkdtempSync(join(tmpdir(), "envbed-git-"));
writeFileSync(join(dir, ".tok"), tokens[A], { mode: 0o600 });
writeFileSync(join(dir, ".cred.sh"), `#!/bin/sh\n[ "$1" = get ] || exit 0\necho username=x\necho "password=$(cat "${dir}/.tok")"\n`, { mode: 0o700 });
const wt = join(dir, "wt");
const git = (args, cwd = wt) => execFileSync("git", ["-c", "credential.helper=", "-c", `credential.helper=${dir}/.cred.sh`,
  "-c", "user.name=m7da", "-c", "user.email=m7da@m7d.example", ...args], { cwd, stdio: ["ignore", "pipe", "pipe"],
  env: { ...process.env, GIT_TERMINAL_PROMPT: "0" } }).toString().trim();
git(["init", "-q", "-b", "main", wt], dir);
mkdirSync(join(wt, ".github/workflows"), { recursive: true });
writeFileSync(join(wt, ".github/workflows/deploy.yml"), `name: deploy
on: push
jobs:
  deploy:
    runs-on: self-hosted
    environment: production
    steps:
      - run: echo deploying
`);
let n = 0;
async function push() {
  writeFileSync(join(wt, "N"), `${++n}\n`);
  git(["add", "-A"]);
  git(["commit", "-q", "-m", `push ${n}`]);
  git(["push", "-q", `${EDGE}/${REPO}.git`, "HEAD:refs/heads/main"]);
  const sha = git(["rev-parse", "HEAD"]);
  for (let i = 0; i < 100; i++) {
    const r = await api("GET", `/api/graftyard/v1/repos/${REPO}/actions/runs`, A);
    const run = (r.body?.runs ?? []).find((x) => x.head_sha === sha);
    if (run) return { sha, id: run.id };
    await sleep(3000);
  }
  return { sha, id: null };
}
// LOCAL_HOST=<the bed's HOST>: an HTTPS front for that name on 443, in front of the edge, with a local CA
// (lifeboatbed's loopback name), so an unmodified runner reaches the broker URLs the run service writes and `gh` talks
// HTTPS to a named host. Needs `sudo -n` for `/etc/hosts` and the unprivileged port floor. Not used on a live install.
let front = null;
async function tlsFront() {
  if (front) return front;
  const host = process.env.LOCAL_HOST, k = join(OUT, "tls");
  mkdirSync(k, { recursive: true });
  const ssl = (args) => execFileSync("openssl", args, { stdio: ["ignore", "pipe", "pipe"] });
  ssl(["req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-nodes", "-days", "1", "-subj", "/CN=envbed-ca",
    "-keyout", join(k, "ca.key"), "-out", join(k, "ca.pem")]);
  ssl(["req", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-nodes", "-subj", `/CN=${host}`,
    "-keyout", join(k, "tls.key"), "-out", join(k, "tls.csr")]);
  writeFileSync(join(k, "san.ext"), `subjectAltName=DNS:${host}\n`);
  ssl(["x509", "-req", "-in", join(k, "tls.csr"), "-CA", join(k, "ca.pem"), "-CAkey", join(k, "ca.key"), "-CAcreateserial",
    "-days", "1", "-extfile", join(k, "san.ext"), "-out", join(k, "tls.pem")]);
  if (!readFileSync("/etc/hosts", "utf8").includes(` ${host} `)) {
    execFileSync("sudo", ["-n", "tee", "-a", "/etc/hosts"], { input: `127.0.0.1 ${host} # envbed\n`, stdio: ["pipe", "ignore", "inherit"] });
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
        const r = await fetch(`${EDGE}${req.url}`, { method: req.method, headers, redirect: "manual",
          body: chunks.length ? Buffer.concat(chunks) : undefined });
        const out = Buffer.from(await r.arrayBuffer());
        const h = {};
        r.headers.forEach((v, n) => { if (!["content-encoding", "content-length", "transfer-encoding", "connection"].includes(n)) h[n] = v; });
        res.writeHead(r.status, h);
        res.end(out);
      } catch (e) { res.writeHead(502); res.end(String(e)); }
    });
  });
  await new Promise((ok) => srv.listen(443, "127.0.0.1", ok));
  const noProxy = (v) => `${v ?? ""},${host}`;
  front = { host, ca: join(k, "ca.pem"), srv,
    env: { SSL_CERT_FILE: join(k, "ca.pem"), NO_PROXY: noProxy(process.env.NO_PROXY), no_proxy: noProxy(process.env.no_proxy) } };
  process.on("exit", () => srv.close());
  return front;
}

// GH=1: `gh api` as `m7dr`, through the front, or straight to the edge's own HTTPS host on a live install.
async function ghApi(paths) {
  const f = process.env.LOCAL_HOST ? await tlsFront() : { host: new URL(EDGE).host, env: {} };
  const env = { ...process.env, ...f.env, GH_HOST: f.host, GH_ENTERPRISE_TOKEN: tokens[R], GH_CONFIG_DIR: join(OUT, "ghcfg"),
    GH_PROMPT_DISABLED: "1", GH_NO_UPDATE_NOTIFIER: "1", NO_COLOR: "1" };
  delete env.GH_TOKEN; delete env.GITHUB_TOKEN;
  const out = [];
  const once = (p) => new Promise((done) => {
    const c = spawn("gh", ["api", p], { env });
    let o = "", e = "";
    c.stdout.on("data", (d) => (o += d)); c.stderr.on("data", (d) => (e += d));
    c.on("close", (code) => done({ code, o, e }));
  });
  for (const p of paths) {
    // A 5xx (a member shedding a read) is retried, as `api` does; gh itself does not.
    let r = await once(p);
    for (let i = 0; i < 4 && r.code !== 0 && /HTTP 5\d\d/.test(r.e); i++) { await sleep(3000 * (i + 1)); r = await once(p); }
    let body = null; try { body = JSON.parse(r.o); } catch {}
    out.push({ ok: r.code === 0 && Array.isArray(body), body, err: r.e.trim().slice(0, 200) });
  }
  return out;
}
const runOf = async (id) => (await api("GET", `/repos/${REPO}/actions/runs/${id}`, A)).body;
const jobsOf = async (id) => (await api("GET", `/repos/${REPO}/actions/runs/${id}/jobs`, A)).body?.jobs ?? [];

// RUNNER: one ephemeral runner for the repository, registered before the first push's run exists, so it long-polls the
// whole time the job waits.
let runner = null;
const ran = () => (runner ? readFileSync(runner.out, "utf8") : "");
async function startRunner() {
  const d = join(OUT, "runner"); rmSync(d, { recursive: true, force: true }); mkdirSync(d, { recursive: true });
  const key = execFileSync(process.env.JIT, ["keygen", d]).toString().trim();
  // A new repository's Actions chain may answer 503 for its first minutes (hosted-run.mjs's `retry503`).
  let reg;
  for (const t0 = Date.now(); ; await sleep(5000)) {
    reg = await api("POST", `/api/graftyard/v1/repos/${REPO}/actions/runners`, A,
      { labels: ["self-hosted", "linux", "x64"], key, name: `${ORG.login}-gate` });
    if (reg.status !== 503 || Date.now() - t0 > 300_000) break;
  }
  check("a repository runner registers", reg.status === 201, { status: reg.status, runner: reg.body?.runner });
  writeFileSync(join(d, "answer.json"), JSON.stringify(reg.body));
  const config = execFileSync(process.env.JIT, ["config", d, join(d, "answer.json"), `${ORG.login}-gate`]).toString();
  for (const f of [".runner", ".credentials", ".credentials_rsaparams"]) rmSync(join(process.env.RUNNER, f), { force: true });
  const out = join(OUT, "runner.out");
  writeFileSync(out, "");
  const local = process.env.LOCAL_HOST ? (await tlsFront()).env : {};
  const child = spawn("bash", ["-c", `exec ./run.sh --jitconfig "$(cat)" >> ${JSON.stringify(out)} 2>&1`],
    { cwd: process.env.RUNNER, stdio: ["pipe", "ignore", "ignore"], detached: true, env: { ...process.env, ...local } });
  child.stdin.end(config);
  runner = { child, out };
  process.on("exit", () => { try { process.kill(-child.pid, "SIGKILL"); } catch {} });
}
if (process.env.RUNNER) await startRunner();
const r1 = await push();
if (runner) {
  for (let i = 0; i < 180 && !/Listening for Jobs/.test(ran()); i++) await sleep(1000);
  const t0 = Date.now();
  await sleep(60_000);
  const j = await jobsOf(r1.id);
  check("the listening runner is not offered the waiting job in 60 s", /Listening for Jobs/.test(ran())
    && !/Running job/.test(ran()) && j[0]?.status === "waiting", { status: j[0]?.status, waited_s: Math.round((Date.now() - t0) / 1000) });
}
check("a push queues one push run", r1.id != null, r1);
const run1 = await runOf(r1.id);
const jobs1 = await jobsOf(r1.id);
check("the run and its deploy job read waiting", run1?.status === "waiting" && jobs1.length === 1
  && jobs1[0].status === "waiting", { run: run1?.status, jobs: jobs1.map((j) => [j.name, j.status]) });
const pend = await api("GET", `/repos/${REPO}/actions/runs/${r1.id}/pending_deployments`, R);
check("pending_deployments lists production for the reviewer, who may approve", pend.status === 200
  && pend.body?.length === 1 && pend.body[0].environment.id === envId && pend.body[0].current_user_can_approve === true,
  { status: pend.status, body: JSON.stringify(pend.body).slice(0, 300) });
const pendW = await api("GET", `/repos/${REPO}/actions/runs/${r1.id}/pending_deployments`, W);
check("the writer, not a reviewer, may not approve", pendW.body?.[0]?.current_user_can_approve === false,
  { can: pendW.body?.[0]?.current_user_can_approve });

// ---- 4. Reviews
const review = (who, run, state) => api("POST", `/repos/${REPO}/actions/runs/${run}/pending_deployments`, who,
  { environment_ids: [envId], state, comment: `${who} ${state}` });
const byW = await review(W, r1.id, "approved");
check("the writer's approval is 422", byW.status === 422, { status: byW.status, message: byW.body?.message });
const byA = await review(A, r1.id, "approved");
check("the admin's bypass is 422 (can_admins_bypass false)", byA.status === 422, { status: byA.status });
const still = await jobsOf(r1.id);
check("the job still waits after both refusals", still[0]?.status === "waiting", { status: still[0]?.status });
const byR = await review(R, r1.id, "approved");
check("the team reviewer's approval is 200", byR.status === 200, { status: byR.status, body: byR.body });
const after = await jobsOf(r1.id);
if (runner) {
  const t1 = Date.now();
  let j = after;
  for (; Date.now() - t1 < 300_000 && j[0]?.status !== "completed"; j = await jobsOf(r1.id)) await sleep(3000);
  check("after the approval the runner runs the job to success", j[0]?.conclusion === "success"
    && /Running job: deploy/.test(ran()), { job: [j[0]?.status, j[0]?.conclusion], after_s: Math.round((Date.now() - t1) / 1000) });
} else {
  check("the approved job is queued for a runner", after[0]?.status === "queued", { status: after[0]?.status });
}
const appr = await api("GET", `/repos/${REPO}/actions/runs/${r1.id}/approvals`, W);
check("approvals lists m7dr's approval of production", appr.status === 200 && appr.body?.length === 1
  && appr.body[0].state === "approved" && appr.body[0].user?.login === R && appr.body[0].environments?.[0]?.id === envId,
  { body: JSON.stringify(appr.body).slice(0, 300) });
const again = await review(R, r1.id, "approved");
check("a second approval finds nothing waiting (422)", again.status === 422, { status: again.status });

// ---- 5. A rejection
const r2 = await push();
const rej = await review(R, r2.id, "rejected");
const run2 = await runOf(r2.id);
const jobs2 = await jobsOf(r2.id);
check("a rejection fails the job and the run", rej.status === 200 && jobs2[0]?.conclusion === "failure"
  && run2?.status === "completed" && run2?.conclusion === "failure",
  { review: rej.status, job: [jobs2[0]?.status, jobs2[0]?.conclusion], run: [run2?.status, run2?.conclusion] });

// ---- 6. A delete
const r3 = await push();
const before3 = await jobsOf(r3.id);
const del = await api("DELETE", `/repos/${REPO}/environments/production`, A);
let jobs3 = [];
for (let i = 0; i < 10; i++) {
  jobs3 = await jobsOf(r3.id);
  if (jobs3[0]?.status === "completed") break;
  await sleep(1000);
}
check("deleting the environment fails the job waiting on it", before3[0]?.status === "waiting" && del.status === 204
  && jobs3[0]?.conclusion === "failure", { before: before3[0]?.status, delete: del.status, after: [jobs3[0]?.status, jobs3[0]?.conclusion] });
const gone = await api("GET", `/repos/${REPO}/environments/production`, A);
check("the deleted environment is 404", gone.status === 404, { status: gone.status });

// ---- 7. Deployments (piece 2)
const hookUrl = `${EDGE}/envbed-hook`;
const hk = await api("POST", `/repos/${REPO}/hooks`, A,
  { name: "web", active: true, events: ["deployment", "deployment_status"], config: { url: hookUrl, content_type: "json" } });
check("a hook on deployment and deployment_status", hk.status === 201, { status: hk.status });
const listDeps = async (q = "") => (await api("GET", `/repos/${REPO}/deployments${q}`, R)).body ?? [];
const statesOf = async (id) => {
  const s = (await api("GET", `/repos/${REPO}/deployments/${id}/statuses`, R)).body;
  return Array.isArray(s) ? s.map((x) => x.state).reverse() : [];
};
const want1 = runner ? ["waiting", "queued", "in_progress", "success"] : ["waiting", "queued"];
const wants = [[r1, want1], [r2, ["waiting", "failure"]], [r3, ["waiting", "failure"]]];
let seen = [];
for (let i = 0; i < 40; i++) {
  seen = [];
  for (const [r] of wants) {
    const d = await listDeps(`?sha=${r.sha}`);
    seen.push({ n: d.length, env: d[0]?.environment, creator: d[0]?.creator?.login, states: d[0] ? await statesOf(d[0].id) : [] });
  }
  if (seen.every((s, k) => s.n === 1 && JSON.stringify(s.states) === JSON.stringify(wants[k][1]))) break;
  await sleep(3000);
}
for (const [k, [, want]] of wants.entries()) {
  check(`run ${k + 1}'s job has one production deployment reading ${want.join(", ")}`, seen[k].n === 1
    && seen[k].env === "production" && JSON.stringify(seen[k].states) === JSON.stringify(want), seen[k]);
}
check("the jobs' deployments are github-actions[bot]'s", seen.every((s) => s.creator === "github-actions[bot]"),
  { creators: seen.map((s) => s.creator) });
const stillGone = await api("GET", `/repos/${REPO}/environments/production`, A);
check("the deleted environment stays deleted after its job's failure status", stillGone.status === 404, { status: stillGone.status });
// A job naming an environment that does not exist creates it, as GHES does.
writeFileSync(join(wt, ".github/workflows/deploy.yml"), readFileSync(join(wt, ".github/workflows/deploy.yml"), "utf8")
  .replace("environment: production", "environment: staging"));
const r4 = await push();
let st4 = { status: 0 }, d4 = [];
for (let i = 0; i < 40; i++) {
  st4 = await api("GET", `/repos/${REPO}/environments/staging`, R);
  d4 = await listDeps(`?environment=staging`);
  if (st4.status === 200 && d4.length === 1) break;
  await sleep(3000);
}
const s4 = d4[0] ? await statesOf(d4[0].id) : [];
check("a job naming staging creates it with no rules, and a queued deployment at its commit", st4.status === 200
  && st4.body?.protection_rules?.length === 0 && d4.length === 1 && d4[0].sha === r4.sha && s4[0] === "queued",
  { env: st4.status, rules: st4.body?.protection_rules, deployments: d4.length, sha: d4[0]?.sha === r4.sha, states: s4 });
// REST.
const create = (who, body) => api("POST", `/repos/${REPO}/deployments`, who, body);
const c409 = await create(W, { ref: "main", environment: "qa", required_contexts: ["ci/none"] });
check("a failing required context is 409", c409.status === 409, { status: c409.status, message: c409.body?.message });
const c201 = await create(W, { ref: "main", environment: "qa", required_contexts: [], payload: { v: 1 }, description: "envbed" });
check("required_contexts [] is 201", c201.status === 201 && c201.body?.environment === "qa" && c201.body?.creator?.login === W
  && c201.body?.payload?.v === 1, { status: c201.status, env: c201.body?.environment, creator: c201.body?.creator?.login });
const qa = c201.body?.id;
const got = await api("GET", `/repos/${REPO}/deployments/${qa}`, R);
check("GET one deployment", got.status === 200 && got.body?.id === qa && got.body?.sha === c201.body?.sha,
  { status: got.status });
const byReader = await create(R, { ref: "main", environment: "qa", required_contexts: [] });
check("a reader's create is refused", byReader.status === 403 || byReader.status === 404, { status: byReader.status });
const noRef = await create(W, { ref: "no-such-branch", environment: "qa", required_contexts: [] });
check("an unknown ref is 422", noRef.status === 422, { status: noRef.status, message: noRef.body?.message });
const ok = await api("POST", `/repos/${REPO}/deployments/${qa}/statuses`, W,
  { state: "success", log_url: "https://ci.example/qa/1", environment_url: "https://qa.example" });
check("a status is 201", ok.status === 201 && ok.body?.state === "success" && ok.body?.target_url === "https://ci.example/qa/1",
  { status: ok.status, state: ok.body?.state });
const one = await api("GET", `/repos/${REPO}/deployments/${qa}/statuses/${ok.body?.id}`, R);
check("GET one status", one.status === 200 && one.body?.id === ok.body?.id, { status: one.status });
const delActive = await api("DELETE", `/repos/${REPO}/deployments/${qa}`, W);
check("deleting the active deployment among others is 422", delActive.status === 422, { status: delActive.status });
await api("POST", `/repos/${REPO}/deployments/${qa}/statuses`, W, { state: "inactive" });
const delInactive = await api("DELETE", `/repos/${REPO}/deployments/${qa}`, W);
const after4 = await api("GET", `/repos/${REPO}/deployments/${qa}`, R);
check("an inactive one deletes (204) and then reads 404", delInactive.status === 204 && after4.status === 404,
  { delete: delInactive.status, get: after4.status });
// The hook's deliveries.
let evs = [];
for (let i = 0; i < 30; i++) {
  const d = await api("GET", `/repos/${REPO}/hooks/${hk.body?.id}/deliveries`, A);
  evs = Array.isArray(d.body) ? d.body.map((x) => `${x.event}.${x.action}`) : [];
  if (evs.includes("deployment.created") && evs.filter((e) => e === "deployment_status.created").length >= 3) break;
  await sleep(4000);
}
check("the hook gets deployment.created and deployment_status.created", evs.includes("deployment.created")
  && evs.includes("deployment_status.created"), { deliveries: evs });
// REPLIES: each deployment delivery's payload, as `validate.py` reads a `<case>.webhook.json`.
if (process.env.REPLIES) {
  const keys = { "deployment.created": "deployment-created", "deployment_status.created": "deployment-status-created" };
  const list = (await api("GET", `/repos/${REPO}/hooks/${hk.body?.id}/deliveries`, A)).body;
  const kept = {};
  for (const x of Array.isArray(list) ? list : []) {
    const key = keys[`${x.event}.${x.action}`];
    if (!key) continue;
    const one = await api("GET", `/repos/${REPO}/hooks/${hk.body.id}/deliveries/${x.id}`, A);
    const body = one.body?.request?.payload;
    if (one.status !== 200 || !body || typeof body !== "object") continue;
    kept[key] = (kept[key] ?? 0) + 1;
    writeFileSync(join(process.env.REPLIES, `envbed-hook-${key}-${kept[key]}.webhook.json`), JSON.stringify({ key, body }));
  }
  check("each deployment delivery's payload is kept for validate.py", kept["deployment-created"] >= 1
    && kept["deployment-status-created"] >= 1, kept);
}
if (process.env.GH) {
  const g = await ghApi([`repos/${REPO}/deployments`, `repos/${REPO}/deployments/${d4[0]?.id}/statuses`]);
  const all = await listDeps();
  check("gh api lists the same deployments and statuses", g[0]?.ok && g[1]?.ok
    && JSON.stringify(g[0].body.map((d) => d.id)) === JSON.stringify(all.map((d) => d.id)) && g[1].body[0]?.state === "queued",
    { gh: g.map((x) => [x.ok, x.err]), ids: g[0]?.body?.map?.((d) => d.id), rest: all.map((d) => d.id) });
}
rmSync(dir, { recursive: true, force: true });

console.log(`${fails.length ? "FAILED" : "PASSED"}: ${fails.length} of ${readFileSync(J, "utf8").trim().split("\n").length} checks failed`);
process.exit(fails.length ? 1 : 0);
