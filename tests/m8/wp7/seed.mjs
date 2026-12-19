// LR-7's step 1 seed (`tests/m8/results/m8-wp7-plan.md`), through the product's own routes only, as a site admin, so
// the same script runs on a local bed and on the production install once Ben approves WP9 and the soak:
//   - org `graftyard-soak`, USERS users `soak-<n>` (`POST /admin/users`, `POST /admin/organizations`), each with an
//     impersonation token (`POST /admin/users/{u}/authorizations`, scopes repo and workflow, and admin:org for the first);
//   - every user an org member and in team `soak`, which has push on the repositories; the first user is the org's admin;
//   - REPOS repositories `graftyard-soak/s<k>` (auto_init), each with ISSUES issues and one open PR the web pages show,
//     and on the first one the soak workflow (`soak.yml`, `on: push` to `soak-ci/**`, `runs-on: [self-hosted, soak]`)
//     and a webhook to the soak Worker's sink with a fresh secret (push, issues, issue_comment, pull_request);
//   - `<out>/spec.json` (0600): the soak Worker's spec, tokens included, which `soakctl.mjs start` sends.
// Resumable: a user, org, team, repository or hook that exists is kept; tokens are drawn once and kept in spec.json.
//   node tests/m8/wp7/seed.mjs <edge> <site admin token file> <sink url> <out dir>
// SINK (the sink's URL, `<worker>/hook/<SINK_KEY>`) never holds the hook secret; the secret goes to the hook and the
// spec only. Prints no token.
import { randomBytes } from "node:crypto";
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";

const [EDGE, ADMIN_FILE, SINK, OUT] = process.argv.slice(2);
if (!OUT) throw new Error("seed.mjs <edge> <site admin token file> <sink url> <out dir>");
const here = dirname(new URL(import.meta.url).pathname);
const ADMIN = readFileSync(ADMIN_FILE, "utf8").trim();
const ORG = process.env.SOAK_ORG ?? "graftyard-soak", N = Number(process.env.USERS ?? 20);
const REPOS = Number(process.env.REPOS ?? 3), ISSUES = Number(process.env.ISSUES ?? 20);
const RUNNER_LABEL = process.env.RUNNER_LABEL ?? "soak";
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
mkdirSync(OUT, { recursive: true, mode: 0o700 });
const SPEC = join(OUT, "spec.json");
const prior = existsSync(SPEC) ? JSON.parse(readFileSync(SPEC, "utf8")) : {};
const say = (...a) => console.log(new Date().toISOString().slice(11, 19), ...a);

async function api(method, path, tok, body) {
  for (let i = 0; ; i++) {
    const h = { authorization: `token ${tok}`, accept: "application/vnd.github+json", "user-agent": "graftyard-soak-seed",
      ...(body === undefined ? {} : { "content-type": "application/json" }) };
    const r = await fetch(`${EDGE}${path.startsWith("/api/") ? "" : "/api/v3"}${path}`, { method, headers: h,
      body: body === undefined ? undefined : JSON.stringify(body), signal: AbortSignal.timeout(120_000) }).catch((e) => ({ status: 0, text: async () => String(e) }));
    const t = await r.text();
    if ((r.status >= 500 || r.status === 0) && i < 6) { await sleep(3000 * (i + 1)); continue; }
    let b; try { b = t ? JSON.parse(t) : null; } catch { b = t.slice(0, 200); }
    return { status: r.status, body: b };
  }
}
const must = (what, r, ...ok) => {
  if (!ok.includes(r.status)) throw new Error(`${what}: ${r.status} ${JSON.stringify(r.body).slice(0, 300)}`);
  return r.body;
};

// ---- users, each with a token the soak sends as
const users = prior.users ?? [];
for (let k = users.length; k < N; k++) {
  const login = `soak-${k}`;
  const made = await api("POST", "/admin/users", ADMIN, { login, email: `${login}@soak.invalid` });
  must(`user ${login}`, made, 201, 422);
  // The org's admin (the first user) also creates the team and adds its members, which take `admin:org`.
  const scopes = k === 0 ? ["repo", "workflow", "admin:org"] : ["repo", "workflow"];
  const tok = must(`token ${login}`, await api("POST", `/admin/users/${login}/authorizations`, ADMIN, { scopes }), 201);
  users.push({ login, token: tok.token });
  writeFileSync(SPEC, JSON.stringify({ ...prior, users }), { mode: 0o600 });
}
say(`${users.length} users`);
const owner = users[0];

// ---- the org, its team and the repositories
must("org", await api("POST", "/admin/organizations", ADMIN, { login: ORG, admin: owner.login }), 201, 422);
const team = await api("POST", `/orgs/${ORG}/teams`, owner.token, { name: "soak" });
must("team", team, 201, 422);
for (const u of users.slice(1)) {
  must(`org member ${u.login}`, await api("PUT", `/orgs/${ORG}/memberships/${u.login}`, owner.token, { role: "member" }), 200);
  must(`team member ${u.login}`, await api("PUT", `/orgs/${ORG}/teams/soak/memberships/${u.login}`, owner.token, {}), 200);
}
const repos = [];
for (let k = 1; k <= REPOS; k++) {
  const name = `s${k}`, full = `${ORG}/${name}`;
  let r = await api("GET", `/repos/${full}`, owner.token);
  if (r.status !== 200) {
    must(`create ${full}`, await api("POST", `/orgs/${ORG}/repos`, owner.token, { name, private: true, auto_init: true }), 201);
    for (let i = 0; i < 40 && (r = await api("GET", `/repos/${full}`, owner.token)).status !== 200; i++) await sleep(3000);
  }
  must(`grant ${full}`, await api("PUT", `/orgs/${ORG}/teams/soak/repos/${full}`, owner.token, { permission: "push" }), 204);
  repos.push({ full, id: r.body?.id });
}
const repo = repos[0].full;
say("repositories", repos.map((r) => r.full).join(" "));

// ---- the issues the comments and edits go to
const open = must("issues", await api("GET", `/repos/${repo}/issues?state=all&per_page=100`, owner.token), 200);
const have = Array.isArray(open) ? open.filter((i) => !i.pull_request).length : 0;
for (let i = have; i < ISSUES; i++) must(`issue ${i}`, await api("POST", `/repos/${repo}/issues`, owner.token, { title: `soak ${i}`, body: "LR-7 soak test data" }), 201);
const issues = (must("issues", await api("GET", `/repos/${repo}/issues?state=all&per_page=100`, owner.token), 200))
  .filter((i) => !i.pull_request).map((i) => i.number).sort((a, b) => a - b);

// ---- the workflow and the PR, by a git push of main
const dir = mkdtempSync(join(tmpdir(), "soak-seed-"));
writeFileSync(join(dir, ".tok"), owner.token, { mode: 0o600 });
writeFileSync(join(dir, ".cred.sh"), `#!/bin/sh\n[ "$1" = get ] || exit 0\necho username=x\necho "password=$(cat "${dir}/.tok")"\n`, { mode: 0o700 });
const git = (args, cwd = join(dir, "wt")) => execFileSync("git", ["-c", "credential.helper=", "-c", `credential.helper=${dir}/.cred.sh`,
  "-c", "user.name=soak", "-c", "user.email=soak@soak.invalid", ...args],
  { cwd, stdio: ["ignore", "pipe", "pipe"], env: { ...process.env, GIT_TERMINAL_PROMPT: "0" } }).toString().trim();
const url = `${EDGE}/${repo}.git`;
git(["clone", "-q", url, join(dir, "wt")], dir);
const wf = readFileSync(join(here, "soak.yml"), "utf8").replaceAll("RUNNER_LABEL", RUNNER_LABEL);
mkdirSync(join(dir, "wt/.github/workflows"), { recursive: true });
let cur = ""; try { cur = readFileSync(join(dir, "wt/.github/workflows/soak.yml"), "utf8"); } catch {}
if (cur !== wf) {
  writeFileSync(join(dir, "wt/.github/workflows/soak.yml"), wf);
  git(["add", "-A"]); git(["commit", "-q", "-m", "LR-7 soak workflow"]); git(["push", "-q", "origin", "HEAD:main"]);
}
const main = git(["rev-parse", "HEAD"]);
let pull = prior.pull;
if (!pull) {
  git(["checkout", "-q", "-b", "soak-view"]);
  writeFileSync(join(dir, "wt/view.txt"), "the PR the soak's web pages show\n");
  git(["add", "-A"]); git(["commit", "-q", "-m", "soak view"]); git(["push", "-q", "origin", "soak-view"]);
  pull = must("pr", await api("POST", `/repos/${repo}/pulls`, owner.token, { title: "soak view", head: "soak-view", base: "main" }), 201).number;
}

// ---- the hook, with a fresh secret the spec and the hook share
let hook = prior.hook, hookSecret = prior.hookSecret;
if (!hook) {
  hookSecret = randomBytes(24).toString("hex");
  hook = must("hook", await api("POST", `/repos/${repo}/hooks`, owner.token, { name: "web", active: true,
    events: ["push", "issues", "issue_comment", "pull_request"], config: { url: SINK, content_type: "json", secret: hookSecret } }), 201).id;
}

const spec = { ...prior, users, admin: owner.token, repo, repos: repos.map((r) => r.full), main, issues: issues.length, firstIssue: issues[0],
  pull, hook, hookSecret, runnerLabel: RUNNER_LABEL, workflow: wf };
writeFileSync(SPEC, JSON.stringify(spec), { mode: 0o600 });
say(`seeded ${repo}: main ${main.slice(0, 12)}, ${issues.length} issues, PR #${pull}, hook ${hook}; spec in ${SPEC}`);
