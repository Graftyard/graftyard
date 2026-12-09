// BM-7's self-hosted row: one Actions job on an unmodified actions/runner in the orb, registered through the
// repository's admin route (`POST /api/graftyard/v1/repos/{o}/{r}/actions/runners`) as BF-54's runners were, with its
// JIT config from `crates/actions/examples/jitconfig.rs`. It is `tests/m4/wp3/hosted-run.mjs`'s dispatch path against
// this row's install, its owner `m7ho` and repository `m7horg/app` (`bm7sh-journeys.mjs seed`). The workflow lands on
// a branch, since `main` is protected, and the dispatch names that branch.
//   node tests/m7/hosted/bm7sh-actions.mjs <host url> <out dir> <runner dir> <workflow.yml>
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";

const [HOST_URL, OUT, runnerDir, wf] = process.argv.slice(2);
const REPO = "m7horg/app";
const ROOT = new URL("../../..", import.meta.url).pathname;
const jit = join(ROOT, "target/release/examples/jitconfig");
const tok = readFileSync(`${OUT}/m7ho-keep.pat`, "utf8").trim();
const log = (m) => console.log(`${new Date().toISOString()} ${m}`);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function api(method, path, body) {
  const headers = { accept: "application/vnd.github+json", "user-agent": "graftyard-bm7sh", authorization: `token ${tok}` };
  if (body !== undefined) headers["content-type"] = "application/json";
  const r = await fetch(`${HOST_URL}${path}`, { method, headers, body: body === undefined ? undefined : JSON.stringify(body), signal: AbortSignal.timeout(120_000) });
  const t = await r.text();
  let b = null; try { b = t ? JSON.parse(t) : null; } catch { b = t.slice(0, 300); }
  return { status: r.status, body: b };
}

// The workflow on a branch, pushed over HTTPS with a credential helper.
const d = mkdtempSync(join(tmpdir(), "bm7sh-act-"));
writeFileSync(join(d, "tok"), tok, { mode: 0o600 });
writeFileSync(join(d, "cred.sh"), `#!/bin/sh\n[ "$1" = get ] || exit 0\necho username=x\necho "password=$(cat "${d}/tok")"\n`, { mode: 0o700 });
const git = (args, cwd = join(d, "wt")) => spawnSync("git", ["-c", "credential.helper=", "-c", `credential.helper=${d}/cred.sh`,
  "-c", "user.name=m7ho", "-c", "user.email=m7ho@graftyard.test", ...args], { cwd, encoding: "utf8", env: { ...process.env, GIT_TERMINAL_PROMPT: "0" } });
if (git(["clone", "-q", `${HOST_URL}/${REPO}.git`, join(d, "wt")], d).status !== 0) throw new Error("clone");
const branch = `actions-${Date.now().toString(36)}`;
const path = `.github/workflows/${basename(wf)}`;
git(["checkout", "-q", "-b", branch]);
mkdirSync(join(d, "wt", ".github/workflows"), { recursive: true });
writeFileSync(join(d, "wt", path), readFileSync(wf));
git(["add", "-A"]); git(["commit", "-q", "-m", `Add ${path}`]);
if (git(["push", "-q", "origin", `HEAD:refs/heads/${branch}`]).status !== 0) throw new Error("push");
log(`${REPO} has ${path} on ${branch}`);

const A = `/api/graftyard/v1/repos/${REPO}/actions`;
const rdir = join(OUT, "runner-1");
mkdirSync(rdir, { recursive: true });
const key = execFileSync(jit, ["keygen", rdir]).toString().trim();
const reg = await api("POST", `${A}/runners`, { labels: ["self-hosted", "linux", "x64"], key, name: "bm7sh-1" });
log(`register: ${reg.status}`);
if (reg.status !== 201) { console.log(`FAIL register ${JSON.stringify(reg.body).slice(0, 200)}`); process.exit(1); }
writeFileSync(join(rdir, "answer.json"), JSON.stringify(reg.body), { mode: 0o600 });
const config = execFileSync(jit, ["config", rdir, join(rdir, "answer.json"), "bm7sh-1"]).toString();
for (const f of [".runner", ".credentials", ".credentials_rsaparams"]) rmSync(join(runnerDir, f), { force: true });
const o = join(OUT, "runner-1.out");
writeFileSync(o, "");
const child = spawn("bash", ["-c", `exec ./run.sh --jitconfig "$(cat)" >> ${JSON.stringify(o)} 2>&1`], { cwd: runnerDir, stdio: ["pipe", "ignore", "ignore"], detached: true });
child.stdin.end(config);
log(`runner ${reg.body.runner} started`);

// BM7SH_PUSH=1 (R47's row 4): no dispatch. The branch's push started the run (21.12, `PUSH_TRIGGER` on by the view),
// found in the admin route's run list by its ref.
let run;
if (process.env.BM7SH_PUSH) {
  for (let i = 0; i < 36 && run === undefined; i++) {
    const r = await api("GET", `${A}/runs`);
    run = (r.body?.runs ?? []).find((x) => String(x.head_ref).replace(/^refs\/heads\//, "") === branch)?.id;
    if (run === undefined) await sleep(5000);
  }
  log(`push run: ${run ?? "none"}`);
  if (run === undefined) { process.kill(-child.pid, "SIGKILL"); console.log("FAIL no run from the push"); process.exit(1); }
} else {
  const disp = await api("POST", `${A}/dispatch`, { workflow: path, ref: branch });
  log(`dispatch: ${disp.status} ${JSON.stringify(disp.body).slice(0, 160)}`);
  if (![200, 201].includes(disp.status)) { process.kill(-child.pid, "SIGKILL"); console.log("FAIL dispatch"); process.exit(1); }
  run = disp.body.run;
}
const t0 = Date.now();
let last = null;
while (Date.now() - t0 < 600_000) {
  const r = await api("GET", `${A}/runs/${run}`);
  if (r.status === 200) {
    const v = r.body.value;
    const jobs = v.jobs.map((j) => ({ name: j.spec.name, state: Object.keys(j.state)[0], c: j.state.Completed?.conclusion }));
    const s = JSON.stringify({ status: v.run.status, jobs });
    if (s !== last) { log(s); last = s; }
    if (jobs.every((j) => j.state === "Completed")) {
      const ok = jobs.every((j) => /success/i.test(String(j.c)));
      console.log(`${ok ? "PASS" : "FAIL"} one Actions job on an unmodified runner: ${jobs.map((j) => `${j.name}=${j.c}`).join(", ")} in ${Math.round((Date.now() - t0) / 1000)} s`);
      try { process.kill(-child.pid, "SIGKILL"); } catch { /* the ephemeral runner already exited */ }
      process.exit(ok ? 0 : 1);
    }
  } else {
    log(`GET run: ${r.status}`);
  }
  await sleep(5000);
}
try { process.kill(-child.pid, "SIGKILL"); } catch { /* gone */ }
console.log("FAIL the job did not complete in 10 min");
process.exit(1);
