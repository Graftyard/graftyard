// f324bed's requests (`run.sh`): on coldwrite's seed (owner `cw`, repository `r`, the owner's PAT). The token is never
// printed.
//   node tests/f324bed/drive.mjs <front url> <bed dir>
// 1. `PATCH /repos/cw/r` makes the parent public with default branch `trunk`, and `POST /user/keys` adds an SSH key.
// 2. `POST /repos/cw/r/forks` with `x-graft-kill: after_fork`: the commit point (Authz 18.25's `CreateForkPending`)
//    commits and the edge stops before the finish, so the fork stays pending with no `created` row.
// 3. While pending: `GET /repos/cw/r-f` answers 200 with `fork: true`, `parent` and `source` `cw/r` as GHES's
//    `repository` (F327), and the parent's `default_branch` and `visibility`; every write kind answers 404 (GraphQL: NOT_FOUND), and nothing commits.
// 4. The site's `Audit` consumer finishes the fork (within `FINISH_AFTER` plus a batch); then the same writes succeed.
// Exits 1 on any other answer. With `$GRAFTYARD_REPLIES` set, the pending GET and the 404s are kept for validate.py.
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { createHash } from "node:crypto";
import { tmpdir } from "node:os";
import { join } from "node:path";

const [F, B] = process.argv.slice(2);
const seed = JSON.parse(readFileSync(`${B}/seed.json`, "utf8"));
const R = `${seed.login}/${seed.repo}`, FORK = `${seed.repo}-f`, FR = `${seed.login}/${FORK}`;
const REPLIES = process.env.GRAFTYARD_REPLIES;
let bad = 0;
const check = (ok, line) => { console.log(`${ok ? "ok  " : "FAIL"} ${line}`); if (!ok) bad++; };
const keep = (name, method, path, r) => REPLIES && writeFileSync(`${REPLIES}/f324bed_${name}.rest.json`,
  JSON.stringify({ method, path, status: r.status, body: r.body }));

async function api(method, path, body, hdr = {}) {
  const r = await fetch(`${F}/api/v3${path}`, {
    method, body: body ? JSON.stringify(body) : undefined,
    headers: { authorization: `token ${seed.token}`, "content-type": "application/json", "user-agent": "curl/8.5.0", ...hdr },
  });
  const t = await r.text();
  let v = null;
  try { v = JSON.parse(t); } catch {}
  return { status: r.status, body: v };
}

async function graphql(query, variables) {
  const r = await fetch(`${F}/api/graphql`, {
    method: "POST", body: JSON.stringify({ query, variables }),
    headers: { authorization: `bearer ${seed.token}`, "content-type": "application/json", "user-agent": "GitHub CLI v2.102.1" },
  });
  return { status: r.status, body: await r.json().catch(() => null) };
}

// The operator's commits through the edge's `/_bed/identity` and `/mk`, as coldwrite's seed makes them.
const TRI = { name: "Tri", sites: [0, 1, 2], home: 0, generation: 1, moving_from: null, at: 1 };
const OWNER = 7000001;
const be64 = (n) => { const b = Buffer.alloc(8); b.writeBigInt64BE(BigInt(n)); return b; };
const repoShard = (r) => createHash("sha256").update("graftyard/names/repo/").update(be64(r)).digest().readUInt32BE(0) % 1024;
async function mk(chain) {
  const r = await fetch(`${F}/mk?chain=${chain}&record=${encodeURIComponent(JSON.stringify(TRI))}`);
  const v = await r.json();
  if (v.role !== "leader") throw new Error(`mk ${chain}: ${JSON.stringify(v)}`);
}
async function commit(chain, op, ...allowed) {
  const r = await fetch(`${F}/_bed/identity`, { method: "POST", headers: { "x-bed-token": "cw-bed" },
    body: JSON.stringify({ chain, cmd: { cred: { account: null, key: null }, op } }) });
  const v = await r.json();
  if (!v.outcome?.ok && !allowed.some((a) => JSON.stringify(v.outcome ?? {}).includes(a))) {
    throw new Error(`${chain} ${Object.keys(op)[0]}: ${JSON.stringify(v).slice(0, 300)}`);
  }
}

async function graftyard(method, path, body) {
  const r = await fetch(`${F}/api/graftyard/v1${path}`, {
    method, body: body ? JSON.stringify(body) : undefined,
    headers: { authorization: `token ${seed.token}`, "content-type": "application/json" },
  });
  return { status: r.status };
}

// One commit and its pack, made with git, pushed as a new branch.
const g = mkdtempSync(join(tmpdir(), "f324-git-"));
const env = { ...process.env, GIT_AUTHOR_NAME: "cw", GIT_AUTHOR_EMAIL: "cw@x", GIT_COMMITTER_NAME: "cw", GIT_COMMITTER_EMAIL: "cw@x" };
const git = (...a) => execFileSync("git", ["-C", g, ...a], { env });
git("init", "-q");
execFileSync("sh", ["-c", `echo f324 > ${g}/f`]);
git("add", "f");
git("commit", "-qm", "f324");
const tip = git("rev-parse", "HEAD").toString().trim();
const pack = execFileSync("sh", ["-c", `git -C ${g} rev-list --objects HEAD | git -C ${g} pack-objects --stdout -q`]);
const pkt = (s) => { const b = Buffer.from(s); return Buffer.concat([Buffer.from((b.length + 4).toString(16).padStart(4, "0")), b]); };
const rpBody = (ref) => Buffer.concat([pkt(`${"0".repeat(40)} ${tip} ${ref}\0 report-status agent=git/2.43\n`), Buffer.from("0000"), pack]);

// The same smart-HTTP requests over HTTPS (the token) and over the SSH front's binding (the key's fingerprint).
execFileSync("ssh-keygen", ["-q", "-t", "ed25519", "-N", "", "-C", "f324", "-f", join(g, "k")]);
const pub = readFileSync(join(g, "k.pub"), "utf8").trim();
const fp = createHash("sha256").update(Buffer.from(pub.split(" ")[1], "base64")).digest("hex");
async function smart(ssh, method, path, body, ct) {
  const hdr = ssh ? { "x-cw-ssh": "1", "x-graftyard-ssh-key": fp } : { authorization: "Basic " + Buffer.from(`x:${seed.token}`).toString("base64") };
  const r = await fetch(`${F}/${FR}.git${path}`, { method, body, headers: { ...hdr, ...(ct ? { "content-type": ct } : {}) } });
  return { status: r.status, text: await r.text() };
}
const advert = (ssh) => smart(ssh, "GET", "/info/refs?service=git-receive-pack");
const post = (ssh, ref) => smart(ssh, "POST", "/git-receive-pack", rpBody(ref), "application/x-git-receive-pack-request");

// 1. The parent: public, default branch `trunk`, which the pending fork must render.
const p = await api("PATCH", `/repos/${R}`, { private: false, default_branch: "trunk" });
check(p.status === 200 && p.body?.visibility === "public", `PATCH ${R} public, trunk: ${p.status} ${p.body?.visibility} ${p.body?.default_branch}`);
// coldwrite's seed opens no `Identity` chain for `cw`, where a key lives, and writes no `AccountLogin` row, which
// names `parent` and `source`.
const accountShard = createHash("sha256").update("graftyard/names/account/").update(be64(OWNER)).digest().readUInt32BE(0) % 1024;
await commit(`names:${accountShard}`, { SetAccountLogin: { account: OWNER, login: seed.login } }, "Exists");
await commit(`identity:${OWNER}`, { Create: { login: seed.login, kind: "User", created: Date.now() } }, "AlreadyCreated");
const k = await api("POST", "/user/keys", { title: "f324", key: pub });
check(k.status === 201, `POST /user/keys: ${k.status}`);

// 2. The fork, its edge stopped after the commit point.
const f = await api("POST", `/repos/${R}/forks`, { name: FORK }, { "x-graft-kill": "after_fork" });
check(f.status === 202 && f.body?.fork === true, `POST ${R}/forks (killed after the commit point): ${f.status}`);
keep("fork_202", "POST", "/repos/{owner}/{repo}/forks", f);
// F327: `parent` and `source` are GHES's `repository`, as a client like gh reads `parent.clone_url`.
const full = (v) => v?.clone_url === `https://cw.example/${R}.git` && v?.default_branch === "trunk"
  && v?.visibility === "public" && typeof v?.created_at === "string" && v?.permissions === undefined;
check(f.body?.clone_url === `https://cw.example/${FR}.git` && full(f.body?.parent) && f.body?.default_branch === "trunk",
  `202 as full-repository with parent as repository: clone_url ${f.body?.clone_url} parent ${f.body?.parent?.clone_url}`);
const id = f.body?.id;
// The finisher's steps before its first touch, as the operator: the fork's `RepoOwner` row with its network on its
// `Names` shard. The fork's group then forms on first use while its chain holds no `Genesis`: the window in which the
// lead's probe committed a `PATCH` before the fork existed.
await mk(`names:${repoShard(id)}`);
await commit(`names:${repoShard(id)}`, { RepoOwnerIn: { repo: id, owner: OWNER, network: seed.id } });

// 3. Pending.
const got = await api("GET", `/repos/${FR}`);
check(got.status === 200 && got.body?.fork === true && got.body?.parent?.full_name === R && got.body?.source?.full_name === R
  && got.body?.default_branch === "trunk" && got.body?.visibility === "public" && got.body?.private === false,
  `pending GET ${FR}: ${got.status} fork ${got.body?.fork} parent ${got.body?.parent?.full_name} source ${got.body?.source?.full_name} `
  + `default_branch ${got.body?.default_branch} visibility ${got.body?.visibility}`);
keep("pending_get", "GET", "/repos/{owner}/{repo}", got);
check(full(got.body?.parent) && full(got.body?.source), `pending GET parent and source as repository: clone_url ${got.body?.parent?.clone_url}`);
const writes = async () => ({
  patch: await api("PATCH", `/repos/${FR}`, { description: "early" }),
  issue: await api("POST", `/repos/${FR}/issues`, { title: "early" }),
  label: await api("POST", `/repos/${FR}/labels`, { name: "early", color: "ff0000" }),
  graphql: await graphql("mutation($input: CreateIssueInput!) { createIssue(input: $input) { issue { id } } }",
    { input: { repositoryId: got.body?.node_id, title: "early" } }),
  policy: await graftyard("PUT", `/repos/${FR}/agents/policy`, { ci: "approve" }),
  advert: await advert(false),
  push: await post(false, "refs/heads/early"),
  sshAdvert: await advert(true),
  sshPush: await post(true, "refs/heads/early-ssh"),
});
const gqlMissing = (r) => r.status === 200 && r.body?.errors?.[0]?.type === "NOT_FOUND" && !r.body?.data?.createIssue;
const w = await writes();
check(w.patch.status === 404, `pending PATCH: ${w.patch.status}`);
keep("pending_patch", "PATCH", "/repos/{owner}/{repo}", w.patch);
check(w.issue.status === 404, `pending POST issues: ${w.issue.status}`);
keep("pending_issue", "POST", "/repos/{owner}/{repo}/issues", w.issue);
check(w.label.status === 404, `pending POST labels: ${w.label.status}`);
check(gqlMissing(w.graphql), `pending GraphQL createIssue: ${w.graphql.status} ${JSON.stringify(w.graphql.body?.errors?.[0]?.type)}`);
check(w.policy.status === 404, `pending task API policy PUT: ${w.policy.status}`);
check(w.advert.status === 404, `pending HTTPS receive-pack advertisement: ${w.advert.status}`);
check(w.push.status === 404, `pending HTTPS receive-pack POST: ${w.push.status}`);
check(w.sshAdvert.status === 404, `pending SSH receive-pack advertisement: ${w.sshAdvert.status}`);
check(w.sshPush.status === 404, `pending SSH receive-pack POST: ${w.sshPush.status}`);
const read = await smart(false, "GET", "/info/refs?service=git-upload-pack");
check(read.status === 200, `pending clone advertisement still reads: ${read.status}`);

// 4. The finisher's first touch, then writes. The bed runs no git container, so the parent has no refs to copy; the
//    touch shows as `created_at`, which the empty chain renders as 1970 until `Created` commits.
let done = false;
for (let i = 0; i < 240 && !done; i++) {
  const b = await api("GET", `/repos/${FR}`);
  done = b.status === 200 && typeof b.body?.created_at === "string" && !b.body.created_at.startsWith("1970");
  if (!done) await new Promise((r) => setTimeout(r, 1000));
}
check(done, `${FR} finished by the Audit consumer (created_at set)`);
const after = await api("GET", `/repos/${FR}`);
check(after.status === 200 && after.body?.fork === true && after.body?.parent?.full_name === R && after.body?.id === id,
  `finished GET ${FR}: fork ${after.body?.fork} parent ${after.body?.parent?.full_name}`);
keep("finished_get", "GET", "/repos/{owner}/{repo}", after);
check(full(after.body?.parent) && full(after.body?.source), `finished GET parent and source as repository: clone_url ${after.body?.parent?.clone_url}`);
const a = await api("POST", `/repos/${FR}/issues`, { title: "after" });
check(a.status === 201, `finished POST issues: ${a.status}`);
const ap = await api("PATCH", `/repos/${FR}`, { description: "after" });
check(ap.status === 200 && ap.body?.description === "after", `finished PATCH: ${ap.status}`);
const aa = await advert(false);
check(aa.status === 200, `finished HTTPS receive-pack advertisement: ${aa.status}`);
const sa = await advert(true);
check(sa.status === 200, `finished SSH receive-pack advertisement: ${sa.status}`);
console.log(`${bad} unexpected answers`);
process.exit(bad ? 1 : 0);
