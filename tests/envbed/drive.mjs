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
// Checks are written to <out>/envbed.jsonl. Exits 1 on any failure.
//   node tests/envbed/drive.mjs <edge> <bed token file> <out dir> [--mk]
import { createHash, randomBytes } from "node:crypto";
import { execFileSync } from "node:child_process";
import { appendFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const [EDGE, BEDFILE, OUT, ...flags] = process.argv.slice(2);
const MK = flags.includes("--mk");
const BED = readFileSync(BEDFILE, "utf8").trim();
const OP = { account: null, key: null };
const TRI = { name: "Tri", sites: [0, 1, 2], home: 0, generation: 1, moving_from: null, at: 1 };
const INSTALL = 1;
const ORG = { id: 7700010, login: "m7d" };
const USERS = [{ id: 7700001, login: "m7da" }, { id: 7700002, login: "m7dr" }, { id: 7700003, login: "m7dw" }];
const REPO = "m7d/app";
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
    // Only statuses the GHES 3.22 description documents for the route are kept: it lists no 404, and no 422 for a review.
    const documented = r.status < 300 || (r.status === 422 && method === "PUT");
    if (process.env.REPLIES && documented && /environments|pending_deployments|approvals/.test(path)) {
      const tpl = path.replace(/^\/repos\/[^/]+\/[^/]+/, "/repos/{owner}/{repo}").replace(/\/runs\/\d+/, "/runs/{run_id}")
        .replace(/\/environments\/[^/?]+/, "/environments/{environment_name}");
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
const made1 = await api("POST", `/orgs/${ORG.login}/repos`, "m7da", { name: "app", private: true });
check("m7da creates m7d/app", made1.status === 201, { status: made1.status });
const team = await api("POST", `/orgs/${ORG.login}/teams`, "m7da", { name: "Release Managers" });
check("m7da creates team Release Managers", team.status === 201, { status: team.status, slug: team.body?.slug });
const teamId = team.body?.id;
const mem = await api("PUT", `/orgs/${ORG.login}/teams/release-managers/memberships/m7dr`, "m7da", {});
const grant = await api("PUT", `/orgs/${ORG.login}/teams/release-managers/repos/${REPO}`, "m7da", { permission: "pull" });
check("m7dr joins the team, which gets read on m7d/app", mem.status === 200 && grant.status === 204,
  { membership: mem.status, grant: grant.status });
// An org member's permission comes from the org, not a collaborator row (422), so `m7dw` writes through a team.
const devs = await api("POST", `/orgs/${ORG.login}/teams`, "m7da", { name: "Developers" });
const devm = await api("PUT", `/orgs/${ORG.login}/teams/developers/memberships/m7dw`, "m7da", {});
const devg = await api("PUT", `/orgs/${ORG.login}/teams/developers/repos/${REPO}`, "m7da", { permission: "push" });
check("m7dw writes on m7d/app through team Developers", devs.status === 201 && devm.status === 200 && devg.status === 204,
  { team: devs.status, membership: devm.status, grant: devg.status });

// ---- 2. The environment
const rules = { wait_timer: 0, prevent_self_review: false, reviewers: [{ type: "Team", id: teamId }],
  deployment_branch_policy: null, can_admins_bypass: false };
const byWriter = await api("PUT", `/repos/${REPO}/environments/production`, "m7dw", rules);
check("a writer's PUT /environments is 404 (admin only)", byWriter.status === 404, { status: byWriter.status });
const policy = await api("PUT", `/repos/${REPO}/environments/production`, "m7da",
  { ...rules, deployment_branch_policy: { protected_branches: true, custom_branch_policies: false } });
check("a branch policy is 422 (F257's row)", policy.status === 422, { status: policy.status, message: policy.body?.message });
const put = await api("PUT", `/repos/${REPO}/environments/production`, "m7da", rules);
const envId = put.body?.id;
check("PUT /environments/production: 200 with a required_reviewers rule naming the team", put.status === 200
  && put.body?.protection_rules?.[0]?.type === "required_reviewers"
  && put.body?.protection_rules?.[0]?.reviewers?.[0]?.reviewer?.id === teamId,
  { status: put.status, rules: put.body?.protection_rules });
const list = await api("GET", `/repos/${REPO}/environments`, "m7dr");
check("a reader lists one environment", list.status === 200 && list.body?.total_count === 1
  && list.body.environments[0].id === envId, { status: list.status, total: list.body?.total_count });

// ---- 3. Pushes and runs
const dir = mkdtempSync(join(tmpdir(), "envbed-git-"));
writeFileSync(join(dir, ".tok"), tokens.m7da, { mode: 0o600 });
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
  for (let i = 0; i < 40; i++) {
    const r = await api("GET", `/api/graftyard/v1/repos/${REPO}/actions/runs`, "m7da");
    const run = (r.body?.runs ?? []).find((x) => x.head_sha === sha);
    if (run) return { sha, id: run.id };
    await sleep(3000);
  }
  return { sha, id: null };
}
const runOf = async (id) => (await api("GET", `/repos/${REPO}/actions/runs/${id}`, "m7da")).body;
const jobsOf = async (id) => (await api("GET", `/repos/${REPO}/actions/runs/${id}/jobs`, "m7da")).body?.jobs ?? [];

const r1 = await push();
check("a push queues one push run", r1.id != null, r1);
const run1 = await runOf(r1.id);
const jobs1 = await jobsOf(r1.id);
check("the run and its deploy job read waiting", run1?.status === "waiting" && jobs1.length === 1
  && jobs1[0].status === "waiting", { run: run1?.status, jobs: jobs1.map((j) => [j.name, j.status]) });
const pend = await api("GET", `/repos/${REPO}/actions/runs/${r1.id}/pending_deployments`, "m7dr");
check("pending_deployments lists production for the reviewer, who may approve", pend.status === 200
  && pend.body?.length === 1 && pend.body[0].environment.id === envId && pend.body[0].current_user_can_approve === true,
  { status: pend.status, body: JSON.stringify(pend.body).slice(0, 300) });
const pendW = await api("GET", `/repos/${REPO}/actions/runs/${r1.id}/pending_deployments`, "m7dw");
check("the writer, not a reviewer, may not approve", pendW.body?.[0]?.current_user_can_approve === false,
  { can: pendW.body?.[0]?.current_user_can_approve });

// ---- 4. Reviews
const review = (who, run, state) => api("POST", `/repos/${REPO}/actions/runs/${run}/pending_deployments`, who,
  { environment_ids: [envId], state, comment: `${who} ${state}` });
const byW = await review("m7dw", r1.id, "approved");
check("the writer's approval is 422", byW.status === 422, { status: byW.status, message: byW.body?.message });
const byA = await review("m7da", r1.id, "approved");
check("the admin's bypass is 422 (can_admins_bypass false)", byA.status === 422, { status: byA.status });
const still = await jobsOf(r1.id);
check("the job still waits after both refusals", still[0]?.status === "waiting", { status: still[0]?.status });
const byR = await review("m7dr", r1.id, "approved");
check("the team reviewer's approval is 200", byR.status === 200, { status: byR.status, body: byR.body });
const after = await jobsOf(r1.id);
check("the approved job is queued for a runner", after[0]?.status === "queued", { status: after[0]?.status });
const appr = await api("GET", `/repos/${REPO}/actions/runs/${r1.id}/approvals`, "m7dw");
check("approvals lists m7dr's approval of production", appr.status === 200 && appr.body?.length === 1
  && appr.body[0].state === "approved" && appr.body[0].user?.login === "m7dr" && appr.body[0].environments?.[0]?.id === envId,
  { body: JSON.stringify(appr.body).slice(0, 300) });
const again = await review("m7dr", r1.id, "approved");
check("a second approval finds nothing waiting (422)", again.status === 422, { status: again.status });

// ---- 5. A rejection
const r2 = await push();
const rej = await review("m7dr", r2.id, "rejected");
const run2 = await runOf(r2.id);
const jobs2 = await jobsOf(r2.id);
check("a rejection fails the job and the run", rej.status === 200 && jobs2[0]?.conclusion === "failure"
  && run2?.status === "completed" && run2?.conclusion === "failure",
  { review: rej.status, job: [jobs2[0]?.status, jobs2[0]?.conclusion], run: [run2?.status, run2?.conclusion] });

// ---- 6. A delete
const r3 = await push();
const before3 = await jobsOf(r3.id);
const del = await api("DELETE", `/repos/${REPO}/environments/production`, "m7da");
let jobs3 = [];
for (let i = 0; i < 10; i++) {
  jobs3 = await jobsOf(r3.id);
  if (jobs3[0]?.status === "completed") break;
  await sleep(1000);
}
check("deleting the environment fails the job waiting on it", before3[0]?.status === "waiting" && del.status === 204
  && jobs3[0]?.conclusion === "failure", { before: before3[0]?.status, delete: del.status, after: [jobs3[0]?.status, jobs3[0]?.conclusion] });
const gone = await api("GET", `/repos/${REPO}/environments/production`, "m7da");
check("the deleted environment is 404", gone.status === 404, { status: gone.status });
rmSync(dir, { recursive: true, force: true });

console.log(`${fails.length ? "FAILED" : "PASSED"}: ${fails.length} of ${readFileSync(J, "utf8").trim().split("\n").length} checks failed`);
process.exit(fails.length ? 1 : 0);
