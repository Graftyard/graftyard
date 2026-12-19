// F90's hosted proof on graft-m4a (`decisions/DECISIONS.md`, "`actions-access`"; the lead's GO of 2026-12-19): an
// unmodified actions/runner 2.338.2 in the orb runs two dispatched workflows through product routes only.
//   source tests/am1/lf13/env-m4a.sh
//   node tests/m8/hosted/f90.mjs <runner dir> <out dir> <tag>          (steps: setup, private, public, check, clean)
// As m3org's admin, under `m3org/f90-<tag>-*`:
//   - `act`, private: a composite action at tag v1 whose step prints "hello f90 from <repo>"; its access level read
//     (`none`), set to `organization` and read back;
//   - `scope`, public: a node action at v1 that runs its `script` input with the step's environment
//     (`f90-scope.py`, which needs the job token only an action's step gets);
//   - `other`, private: a repository the download token must not read;
//   - `priv`, private, and `pub`, public: each with one workflow that uses `act@v1`.
// `private` dispatches `priv`'s workflow and wants Success, the action's line in the job log, and `f90-scope PASS`
// (the launch reply's token reads `act` and its archive, not `other`, cannot write `act`, and expires in an hour).
// `public` dispatches `pub`'s and wants Failure with "repository not found" for `act@v1` in its log. The first failure
// exits 1. `clean` deletes every repository the tag made. No token reaches a log line (lib.mjs `scan`).
import { execFileSync, spawn } from "node:child_process";
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { Git, api, log, row, sleep, tokens } from "../../am1/hosted/lib.mjs";

const [runnerDir, out, tag] = process.argv.slice(2);
const steps = (process.env.STEPS ?? "setup private public check").split(" ");
const admin = tokens.admin;
const ORG = "m3org";
const P = `f90-${tag}`;
const names = { act: `${P}-act`, scope: `${P}-scope`, other: `${P}-other`, priv: `${P}-priv`, pub: `${P}-pub` };
const root = new URL("../../..", import.meta.url).pathname;
const jit = join(root, "target/release/examples/jitconfig");
mkdirSync(out, { recursive: true });
const fail = (what, detail) => { log(`FAIL ${what}: ${String(detail).slice(0, 400)}`); process.exit(1); };
const ok = (what) => log(`ok ${what}`);
// A new repository's chain may answer 503 ("tierOff") for its first minutes (B0-02): retried for up to 10 min.
async function call(method, path, body) {
  const t0 = Date.now();
  for (;;) {
    const r = await api(method, path, admin, body);
    if (r.status !== 503 || Date.now() - t0 > 600_000) return r;
    row(join(out, "retries.jsonl"), { path, t: Date.now() - t0, status: r.status });
    await sleep(3000);
  }
}

async function create(name, priv) {
  const r = await call("POST", `/api/v3/orgs/${ORG}/repos`, { name, private: priv, auto_init: true });
  if (r.status !== 201) fail(`create ${ORG}/${name}`, `${r.status} ${JSON.stringify(r.body)}`);
  ok(`create ${priv ? "private" : "public"} ${ORG}/${name}`);
}
/** Commits `files` on main of `name` and pushes; with `tagV1`, also tag v1. */
async function push(name, files, tagV1) {
  const g = new Git(`${ORG}/${name}`).as(admin);
  for (let i = 0; !g.clone().ok; i++) {
    if (i > 20) fail(`clone ${name}`, "no clone in 60 s");
    await sleep(3000);
  }
  for (const [p, body] of Object.entries(files)) {
    mkdirSync(join(g.wt, p, ".."), { recursive: true });
    writeFileSync(join(g.wt, p), body);
  }
  g.run(["add", "-A"]);
  g.run(["commit", "-q", "-m", `f90 ${name}`]);
  if (tagV1) g.run(["tag", "v1"]);
  const r = g.run(["push", "-q", "origin", "HEAD:refs/heads/main", ...(tagV1 ? ["refs/tags/v1"] : [])]);
  if (!r.ok) fail(`push ${name}`, r.out);
  ok(`push ${name}${tagV1 ? " with v1" : ""}`);
}
const workflow = (scope) => `name: f90
on: workflow_dispatch
jobs:
  use:
    runs-on: [self-hosted, linux]
    steps:
      - uses: ${ORG}/${names.act}@v1
        with:
          who: f90
${scope ? `      - uses: ${ORG}/${names.scope}@v1
        env:
          ACTION: ${ORG}/${names.act}
          OTHER: ${ORG}/${names.other}
        with:
          script: ${join(root, "tests/m8/hosted/f90-scope.py")}
` : ""}`;

async function setup() {
  await create(names.act, true);
  await create(names.scope, false);
  await create(names.other, true);
  await create(names.priv, true);
  await create(names.pub, false);
  await push(names.act, {
    "action.yml": `name: f90-shared
inputs:
  who: {required: true}
runs:
  using: composite
  steps:
    - run: echo "hello \${{ inputs.who }} from ${ORG}/${names.act}"
      shell: bash
`,
  }, true);
  await push(names.scope, {
    "action.yml": "name: f90-scope\ninputs:\n  script: {required: true}\nruns:\n  using: node20\n  main: index.js\n",
    "index.js": 'require("child_process").execFileSync("python3", [process.env.INPUT_SCRIPT], { stdio: "inherit" });\n',
  }, true);
  await push(names.priv, { ".github/workflows/f90.yml": workflow(true) });
  await push(names.pub, { ".github/workflows/f90.yml": workflow(false) });
  const A = `/api/v3/repos/${ORG}/${names.act}/actions/permissions/access`;
  let r = await call("GET", A);
  if (r.status !== 200 || r.body?.access_level !== "none") fail("access level before", `${r.status} ${JSON.stringify(r.body)}`);
  ok("access level before: none");
  r = await call("PUT", A, { access_level: "organization" });
  if (r.status !== 204) fail("set access level organization", `${r.status} ${JSON.stringify(r.body)}`);
  ok("set access level organization: 204");
  r = await call("GET", A);
  if (r.body?.access_level !== "organization") fail("access level read back", `${r.status} ${JSON.stringify(r.body)}`);
  ok("access level read back: organization");
  // GHES answers 422 for a public repository's access level; the edge does too.
  r = await call("GET", `/api/v3/repos/${ORG}/${names.pub}/actions/permissions/access`);
  row(join(out, "public-access.jsonl"), { status: r.status, body: r.body });
  log(`public repository's access level: ${r.status}`);
}

/** Registers an ephemeral runner on `repo`, starts it, dispatches its workflow, and waits for the job. */
async function runOne(which, repo) {
  const A = `/api/graftyard/v1/repos/${ORG}/${repo}/actions`;
  const dir = join(out, `runner-${which}`);
  mkdirSync(dir, { recursive: true });
  const key = execFileSync(jit, ["keygen", dir]).toString().trim();
  const reg = await call("POST", `${A}/runners`, { labels: ["self-hosted", "linux", "x64"], key, name: `${P}-${which}` });
  if (reg.status !== 201) fail(`register a runner on ${repo}`, `${reg.status} ${JSON.stringify(reg.body)}`);
  writeFileSync(join(dir, "answer.json"), JSON.stringify(reg.body), { mode: 0o600 });
  const config = execFileSync(jit, ["config", dir, join(dir, "answer.json"), `${P}-${which}`]).toString();
  for (const f of [".runner", ".credentials", ".credentials_rsaparams"]) rmSync(join(runnerDir, f), { force: true });
  rmSync(join(runnerDir, "_diag"), { recursive: true, force: true });
  const o = join(out, `runner-${which}.out`);
  writeFileSync(o, "");
  const child = spawn("bash", ["-c", `exec ./run.sh --jitconfig "$(cat)" >> ${JSON.stringify(o)} 2>&1`],
    { cwd: runnerDir, stdio: ["pipe", "ignore", "ignore"], detached: true });
  child.stdin.end(config);
  log(`${which}: runner ${reg.body.runner} started`);
  const d = await call("POST", `${A}/dispatch`, { workflow: ".github/workflows/f90.yml", ref: "main" });
  if (![200, 201].includes(d.status)) { process.kill(-child.pid, "SIGKILL"); fail(`${which}: dispatch`, `${d.status} ${JSON.stringify(d.body)}`); }
  log(`${which}: run ${d.body.run} on ${d.body.shard}`);
  const t0 = Date.now();
  for (;;) {
    const r = await call("GET", `${A}/runs/${d.body.run}`);
    const v = r.body?.value;
    const job = v?.jobs?.[0];
    const state = job ? Object.keys(job.state)[0] : `GET ${r.status}`;
    row(join(out, `run-${which}.jsonl`), { t: Date.now() - t0, state, s: job?.state });
    if (state === "Completed") {
      try { process.kill(-child.pid, "SIGKILL"); } catch { /* the ephemeral runner already exited */ }
      return { job: job.spec.id, conclusion: String(job.state.Completed.conclusion), secs: Math.round((Date.now() - t0) / 1000) };
    }
    if (Date.now() - t0 > 600_000) { try { process.kill(-child.pid, "SIGKILL"); } catch { /* gone */ } fail(`${which}: job`, `not completed in 10 min (${state})`); }
    await sleep(5000);
  }
}

// The job's log as the install serves it (`GET .../actions/jobs/{id}/logs`), joined a few seconds after the job
// completes, then the runner's own Worker log in `_diag`, which holds a launch refusal (the job never runs a step).
async function jobLog(repo, job, want) {
  let text = "";
  for (let i = 0; i < 12; i++) {
    const r = await fetch(`${process.env.GRAFT_EDGE}/api/v3/repos/${ORG}/${repo}/actions/jobs/${job}/logs`, { headers: { authorization: `token ${admin}` } });
    text = await r.text();
    if (r.status === 200 && want.test(text)) break;
    await sleep(5000);
  }
  let diag = "";
  try { diag = execFileSync("bash", ["-c", `cat "$(ls -t ${JSON.stringify(join(runnerDir, "_diag"))}/Worker_*.log | head -1)"`]).toString(); } catch { /* none */ }
  return `${text}\n${diag}`;
}

for (const s of steps) {
  if (s === "setup") await setup();
  if (s === "private") {
    const r = await runOne("private", names.priv);
    const p = await jobLog(names.priv, r.job, /f90-scope (PASS|FAIL)/);
    writeFileSync(join(out, "private.pages.log"), p.split("\n").filter((l) => /hello f90|f90-scope|##\[error\]|Download action/.test(l)).join("\n"));
    log(`private: ${r.conclusion} in ${r.secs} s`);
    const line = `hello f90 from ${ORG}/${names.act}`;
    if (!/success/i.test(r.conclusion)) fail("private caller", `conclusion ${r.conclusion}: ${p.split("\n").filter((l) => /error|f90-scope/i.test(l)).slice(0, 6).join(" | ")}`);
    if (!p.includes(line)) fail("private caller", `no "${line}" in the job log`);
    ok(`private caller ran ${ORG}/${names.act}@v1: "${line}"`);
    const scope = p.split("\n").find((l) => l.includes("f90-scope {"));
    log(`scope: ${scope?.replace(/^.*f90-scope /, "") ?? "none"}`);
    if (!p.includes("f90-scope PASS")) fail("token scope", scope ?? "no f90-scope line");
    ok("token scope: reads the action and its archive only, no write, an hour");
  }
  if (s === "public") {
    const r = await runOne("public", names.pub);
    const p = await jobLog(names.pub, r.job, /Unable to resolve/);
    const want = `Unable to resolve action '${ORG}/${names.act}@v1', repository not found`;
    writeFileSync(join(out, "public.pages.log"), p.split("\n").filter((l) => /Unable to resolve|##\[error\]|hello f90/.test(l)).join("\n"));
    log(`public: ${r.conclusion} in ${r.secs} s`);
    if (!/failure/i.test(r.conclusion)) fail("public caller", `conclusion ${r.conclusion}, want Failure`);
    if (p.includes("hello f90")) fail("public caller", "the private action ran");
    if (!p.includes(want)) fail("public caller", `no "${want}" in the job log`);
    ok(`public caller refused: "${want}"`);
  }
  if (s === "clean") {
    for (const n of Object.values(names)) {
      const r = await api("DELETE", `/api/v3/repos/${ORG}/${n}`, admin);
      log(`delete ${ORG}/${n}: ${r.status}`);
    }
  }
}
log("f90 done");
