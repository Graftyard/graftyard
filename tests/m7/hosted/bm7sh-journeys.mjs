// BM-7's self-hosted row on graft-m7h (`tests/m7/results/m7-bm7-self-hosted-plan.md`): the seed and the short
// journeys, against the install's host through graft-front, with real git and gh. Writes go through public routes;
// only the seed's accounts and PATs go through the test-faults edge's `/_bed/identity` (R14), as `tests/m7/wp7/seed.mjs`
// does. Every check prints one `PASS`/`FAIL` line; the process exits 1 if any failed.
//   node tests/m7/hosted/bm7sh-journeys.mjs seed  <host url> <edge url> <bed token file> <out dir>
//   node tests/m7/hosted/bm7sh-journeys.mjs keys  <host url> <out dir> <before|after>   the F247 line (`POST /user/keys`)
//   node tests/m7/hosted/bm7sh-journeys.mjs git   <host url> <out dir>                  clone, push, clone again
//   node tests/m7/hosted/bm7sh-journeys.mjs issue <host url> <out dir>                  an issue and its comment (F348)
//   node tests/m7/hosted/bm7sh-journeys.mjs j2    <host url> <out dir>                  journey 2 with gh
//   node tests/m7/hosted/bm7sh-journeys.mjs j4    <host url> <out dir>                  journey 4 over HTTPS
// Seed: users `m7ho` (owner, org admin) and `m7hw` (writer, org member), each with a `keep` PAT and m7hw with a `late`
// one; org `m7horg`; repository `m7horg/app` with `main` protected (`ci` required, one approving review). Tokens and keys
// stay in 0600 files under <out dir>; they reach git and gh only through a credential helper and the environment.
import { createHash, randomBytes } from "node:crypto";
import { execFileSync, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const [STEP, HOST_URL, ...rest] = process.argv.slice(2);
const OUT = STEP === "seed" ? rest[2] : rest[0];
mkdirSync(OUT, { recursive: true, mode: 0o700 });
const statePath = `${OUT}/seed.json`;
const state = existsSync(statePath) ? JSON.parse(readFileSync(statePath)) : { users: {}, repo: null };
const save = () => writeFileSync(statePath, JSON.stringify(state, null, 2), { mode: 0o600 });
const log = (m) => console.log(`${new Date().toISOString()} ${m}`);
let fails = 0;
const judge = (ok, what) => { console.log(`${ok ? "PASS" : "FAIL"} ${what}`); if (!ok) fails += 1; };
const HOST = HOST_URL.replace(/^https:\/\//, "");
const USERS = [[7370001, "m7ho"], [7370002, "m7hw"]];
const ORG = [7370010, "m7horg"];
const REPO = "m7horg/app";
const TRI = { name: "Tri", sites: [0, 1, 2], home: 0, generation: 1, moving_from: null, at: 1 };
const OP = { account: null, key: null };

const be64 = (n) => { const b = Buffer.alloc(8); b.writeBigInt64BE(BigInt(n)); return b; };
const shard = (tag, body) => createHash("sha256").update(tag).update(body).digest().readUInt32BE(0) % 1024;
const accountShard = (id) => shard("graftyard/names/account/", be64(id));
const loginShard = (l) => shard("graftyard/names/login/", Buffer.from(l.toLowerCase()));
const tokenHash = (text) => createHash("sha256").update("graftyard/token/").update(text.slice(4, 34)).digest();
function token() {
  const A = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
  let secret = "";
  while (secret.length < 30) for (const b of randomBytes(32)) if (b < 248 && secret.length < 30) secret += A[b % 62];
  let crc = 0xffffffff;
  for (const c of Buffer.from(secret)) { crc ^= c; for (let k = 0; k < 8; k++) crc = (crc >>> 1) ^ (0xedb88320 & -(crc & 1)); }
  let v = (crc ^ 0xffffffff) >>> 0;
  const tail = Array(6).fill("0");
  for (let i = 5; i >= 0; i--) { tail[i] = A[v % 62]; v = Math.floor(v / 62); }
  return `ghp_${secret}${tail.join("")}`;
}
const pat = (login, name = "keep") => readFileSync(`${OUT}/${login}-${name}.pat`, "utf8").trim();

async function api(method, path, tok, body) {
  const headers = { accept: "application/vnd.github+json", "user-agent": "graftyard-bm7sh" };
  if (tok) headers.authorization = `token ${tok}`;
  if (body !== undefined) headers["content-type"] = "application/json";
  const r = await fetch(`${HOST_URL}${path}`, { method, headers, body: body === undefined ? undefined : JSON.stringify(body), signal: AbortSignal.timeout(120_000) });
  const t = await r.text();
  let b = null; try { b = t ? JSON.parse(t) : null; } catch { b = t.slice(0, 300); }
  return { status: r.status, body: b };
}

/** git as `login`'s PAT through a credential helper; never on argv or in a URL. */
function gitAs(login, name = "keep") {
  const d = mkdtempSync(join(tmpdir(), "bm7sh-git-"));
  writeFileSync(join(d, "tok"), pat(login, name), { mode: 0o600 });
  writeFileSync(join(d, "cred.sh"), `#!/bin/sh\n[ "$1" = get ] || exit 0\necho username=x\necho "password=$(cat "${d}/tok")"\n`, { mode: 0o700 });
  const run = (args, cwd = join(d, "wt")) => spawnSync("git", ["-c", "credential.helper=", "-c", `credential.helper=${d}/cred.sh`,
    "-c", `user.name=${login}`, "-c", `user.email=${login}@graftyard.test`, ...args],
  { cwd, env: { ...process.env, GIT_TERMINAL_PROMPT: "0" }, encoding: "utf8", timeout: 300_000 });
  return { d, wt: join(d, "wt"), run, clone: () => run(["clone", "-q", `${HOST_URL}/${REPO}.git`, join(d, "wt")], d) };
}

/** gh as `login`, against the install's host as a GHES. */
function gh(login, ...args) {
  const home = mkdtempSync(join(tmpdir(), "bm7sh-gh-"));
  const r = spawnSync("gh", args, { encoding: "utf8", timeout: 180_000, env: { ...process.env, HOME: home, GH_CONFIG_DIR: `${home}/gh`,
    GH_HOST: HOST, GH_ENTERPRISE_TOKEN: pat(login), GH_PROMPT_DISABLED: "1", GH_NO_UPDATE_NOTIFIER: "1" } });
  return { rc: r.status, out: r.stdout ?? "", err: (r.stderr ?? "").trim().split("\n").slice(-1)[0] ?? "" };
}

if (STEP === "seed") {
  const [EDGE, BEDFILE] = rest;
  const BED = readFileSync(BEDFILE, "utf8").trim();
  const commit = async (chain, op, ...allowed) => {
    for (let i = 0; ; i++) {
      const r = await fetch(`${EDGE}/_bed/identity`, { method: "POST", headers: { "x-bed-token": BED },
        body: JSON.stringify({ chain, create: chain.startsWith("names:") || chain.startsWith("tokens:"), cmd: { cred: OP, op } }),
        signal: AbortSignal.timeout(120_000) });
      const t = await r.text();
      let v; try { v = JSON.parse(t); } catch { v = null; }
      if (!v && i < 3) { await new Promise((ok) => setTimeout(ok, 3000 * (i + 1))); continue; }
      if (!v) throw new Error(`${chain} ${Object.keys(op)[0]}: ${r.status} ${t.slice(0, 300)}`);
      if (!v.outcome?.ok && !allowed.some((a) => JSON.stringify(v.outcome ?? {}).includes(a))) {
        throw new Error(`${chain} ${Object.keys(op)[0]}: ${JSON.stringify(v).slice(0, 300)}`);
      }
      return v.outcome;
    }
  };
  const now = Date.now();
  for (const [id, login, kind] of [...USERS.map((u) => [...u, "User"]), [...ORG, "Org"]]) {
    await commit(`names:${accountShard(id)}`, { PutAccount: { id, suspended: false, sessions_not_before: 0 } });
    await commit(`names:${accountShard(id)}`, { InitPlacement: { owner: id, record: TRI } }, "RecordExists");
    await commit(`names:${loginShard(login)}`, { ClaimLogin: { login, kind, account: id } }, "Taken");
    await commit(`names:${accountShard(id)}`, { SetAccountLogin: { account: id, login } });
    await commit(`authz:${id}`, { Open: { kind, enterprise: null } }, "AlreadyOpened");
    if (kind === "Org") continue;
    await commit(`identity:${id}`, { Create: { login, kind, created: now } }, "AlreadyCreated");
    for (const name of login === "m7hw" ? ["keep", "late"] : ["keep"]) {
      const path = `${OUT}/${login}-${name}.pat`;
      if (existsSync(path)) continue;
      const text = token();
      const h = tokenHash(text);
      await commit(`tokens:${h.readUInt32BE(0) % 3072}`, { Store: { hash: [...h], kind: "Pat", account: id, scopes: 1, expires: null } });
      await commit(`identity:${id}`, { AddCredential: { credential: { Token: { hash: [...h], kind: "Pat" } }, title: `bm7sh ${name}` } });
      writeFileSync(path, text, { mode: 0o600 });
    }
    state.users[login] = id;
    save();
    log(`${login} = ${id}`);
  }
  await commit(`authz:${ORG[0]}`, { SetMember: { user: USERS[0][0], role: "Admin" } });
  await commit(`authz:${ORG[0]}`, { SetMember: { user: USERS[1][0], role: "Member" } });
  if (!state.repo) {
    const r = await api("POST", `/api/v3/orgs/${ORG[1]}/repos`, pat("m7ho"), { name: "app", private: true, auto_init: true });
    judge(r.status === 201, `create ${REPO}: ${r.status}`);
    if (r.status !== 201) process.exit(1);
    state.repo = r.body.id;
    save();
  }
  // m7hw's write comes through membership, a team's grant, so journey 4's removal from the org takes it away
  // (`OrgRows::write` drops a removed member from every team).
  const t = await api("POST", `/api/v3/orgs/${ORG[1]}/teams`, pat("m7ho"), { name: "writers" });
  judge(t.status === 201 || t.status === 422, `team writers: ${t.status}`);
  const tm = await api("PUT", `/api/v3/orgs/${ORG[1]}/teams/writers/memberships/m7hw`, pat("m7ho"), {});
  judge(tm.status === 200, `m7hw joins writers: ${tm.status}`);
  const tg = await api("PUT", `/api/v3/orgs/${ORG[1]}/teams/writers/repos/${REPO}`, pat("m7ho"), { permission: "push" });
  judge(tg.status === 204, `writers get push on ${REPO}: ${tg.status}`);
  const p = await api("PUT", `/api/v3/repos/${REPO}/branches/main/protection`, pat("m7ho"), {
    required_status_checks: { strict: false, contexts: ["ci"] }, enforce_admins: false,
    required_pull_request_reviews: { required_approving_review_count: 1 }, restrictions: null });
  judge(p.status === 200, `main protected (ci, one review): ${p.status}`);
  for (const [, login] of USERS) judge((await api("GET", "/api/v3/user", pat(login))).status === 200, `GET /user as ${login}`);
} else if (STEP === "keys") {
  // F247: `POST /user/keys` needs Identity 0x14.2, which only the Release view's FormatsEnable enables on this install.
  const when = rest[1];
  const key = `${OUT}/f247-${when}.key`;
  if (!existsSync(key)) execFileSync("ssh-keygen", ["-q", "-t", "ed25519", "-N", "", "-C", `bm7sh-${when}`, "-f", key]);
  const r = await api("POST", "/api/v3/user/keys", pat("m7ho"), { title: `bm7sh ${when}`, key: readFileSync(`${key}.pub`, "utf8").trim() });
  const msg = typeof r.body === "object" ? r.body?.message : r.body;
  if (when === "before") {
    judge(r.status === 503 && /20\.2/.test(String(msg)), `before FormatsEnable 20.2: POST /user/keys ${r.status} ${String(msg).slice(0, 100)}`);
  } else {
    judge(r.status === 201, `after FormatsEnable 20.2: POST /user/keys ${r.status} ${String(msg ?? "").slice(0, 100)}`);
    const l = await api("GET", "/api/v3/user/keys", pat("m7ho"));
    judge(l.status === 200 && Array.isArray(l.body) && l.body.some((k) => k.title === `bm7sh ${when}`), `GET /user/keys lists it: ${l.status}`);
  }
} else if (STEP === "git") {
  const g = gitAs("m7ho");
  const c = g.clone();
  judge(c.status === 0, `git clone ${REPO}: ${c.status} ${(c.stderr ?? "").trim().slice(-120)}`);
  writeFileSync(join(g.wt, "a.txt"), `bm7sh ${new Date().toISOString()} ${randomBytes(8).toString("hex")}\n`);
  g.run(["add", "a.txt"]); g.run(["commit", "-q", "-m", "bm7sh a"]);
  // `main` is protected: the owner's push goes to a branch; the merge is journey 2's.
  const p = g.run(["push", "-q", "origin", "HEAD:refs/heads/bm7sh-git"]);
  judge(p.status === 0, `git push refs/heads/bm7sh-git: ${p.status} ${(p.stderr ?? "").trim().slice(-120)}`);
  const head = g.run(["rev-parse", "HEAD"]).stdout.trim();
  const g2 = gitAs("m7hw");
  const c2 = g2.clone();
  const ls = c2.status === 0 ? g2.run(["ls-remote", "origin", "refs/heads/bm7sh-git"]).stdout : "";
  judge(c2.status === 0 && ls.startsWith(head), `a second clone sees the pushed head ${head.slice(0, 12)}`);
} else if (STEP === "issue") {
  // F348: an issue and a comment through the host, as the owner.
  const i = await api("POST", `/api/v3/repos/${REPO}/issues`, pat("m7ho"), { title: "F348 front roll", body: "Through graft-front after graft-ops' FrontRoll." });
  judge(i.status === 201 && i.body?.number > 0, `POST /repos/${REPO}/issues: ${i.status} #${i.body?.number ?? "-"}`);
  const n = i.body?.number;
  const c = await api("POST", `/api/v3/repos/${REPO}/issues/${n}/comments`, pat("m7ho"), { body: "A comment through the rolled front." });
  judge(c.status === 201, `POST /repos/${REPO}/issues/${n}/comments: ${c.status}`);
  const l = await api("GET", `/api/v3/repos/${REPO}/issues/${n}/comments`, pat("m7ho"));
  judge(l.status === 200 && Array.isArray(l.body) && l.body.some((x) => x.id === c.body?.id), `GET the issue's comments lists it: ${l.status}`);
} else if (STEP === "j2") {
  const g = gitAs("m7hw");
  judge(g.clone().status === 0, "writer clones");
  const b = `j2-${Date.now().toString(36)}`;
  g.run(["checkout", "-q", "-b", b]);
  writeFileSync(join(g.wt, `${b}.txt`), `${b}\n`);
  g.run(["add", "-A"]); g.run(["commit", "-q", "-m", b]);
  judge(g.run(["push", "-q", "origin", `HEAD:refs/heads/${b}`]).status === 0, `writer pushes ${b}`);
  const head = g.run(["rev-parse", "HEAD"]).stdout.trim();
  const cr = gh("m7hw", "pr", "create", "-R", REPO, "-B", "main", "-H", b, "-t", b, "-b", "BM-7 self-hosted journey 2");
  const n = cr.rc === 0 ? Number(cr.out.trim().split("/").pop()) : null;
  judge(n > 0, `gh pr create: #${n} ${cr.err}`);
  const blocked = gh("m7hw", "pr", "merge", String(n), "-R", REPO, "--merge");
  judge(blocked.rc !== 0, `gh pr merge refused before the review and the check: ${blocked.err}`);
  const rv = gh("m7ho", "pr", "review", String(n), "-R", REPO, "--approve", "-b", "lgtm");
  judge(rv.rc === 0, `gh pr review --approve by the owner: ${rv.err}`);
  const st = await api("POST", `/api/v3/repos/${REPO}/statuses/${head}`, pat("m7ho"), { state: "success", context: "ci" });
  judge(st.status === 201, `POST /statuses ci success: ${st.status}`);
  let merged = null;
  for (let i = 0; i < 20 && !merged; i++) {
    const m = gh("m7hw", "pr", "merge", String(n), "-R", REPO, "--merge");
    if (m.rc === 0) merged = i + 1; else await new Promise((ok) => setTimeout(ok, 1000));
  }
  judge(merged !== null, `gh pr merge --merge succeeds (try ${merged})`);
  const v = gh("m7hw", "pr", "view", String(n), "-R", REPO, "--json", "state,number");
  judge(v.rc === 0 && JSON.parse(v.out).state === "MERGED", `gh pr view: ${v.rc === 0 ? JSON.parse(v.out).state : v.err}`);
  const l = gh("m7hw", "pr", "list", "-R", REPO, "--state", "merged", "--json", "number,state");
  judge(l.rc === 0 && JSON.parse(l.out).some((p) => p.number === n), `gh pr list --state merged shows #${n}`);
  g.run(["fetch", "-q", "origin", "main"]);
  const parents = g.run(["show", "-s", "--format=%P", "FETCH_HEAD"]).stdout.trim().split(" ");
  judge(parents.length === 2 && parents[1] === head, `main is the merge commit (base, head): ${parents.map((p) => p.slice(0, 8))}`);
} else if (STEP === "j4") {
  // Journey 4 over HTTPS, as BM-3's `tests/m3/hosted/journey4.sh`: m7hw's late PAT pushes, is revoked through
  // `DELETE /applications/{gh's client}/token` (204), and its next push is refused; then m7hw leaves the org and its
  // kept PAT's push to the org's private repository is refused too. SSH is F309's line, not this row's. A refusal
  // counts only if git exits non-zero and the branch did not move.
  const GH_CLIENT = "178c6fc778ccc68e1d6a";
  const tip = (g, ref) => (g.run(["ls-remote", "origin", ref]).stdout ?? "").split("\t")[0];
  const pushOne = (g, ref) => {
    writeFileSync(join(g.wt, "j4.txt"), `j4 ${Date.now()} ${randomBytes(4).toString("hex")}\n`);
    g.run(["add", "j4.txt"]); g.run(["commit", "-q", "-m", `j4 ${ref}`]);
    const head = g.run(["rev-parse", "HEAD"]).stdout.trim();
    const p = g.run(["push", "-q", "origin", `HEAD:refs/heads/${ref}`]);
    return { rc: p.status, moved: tip(g, `refs/heads/${ref}`) === head, err: (p.stderr ?? "").trim().split("\n").slice(-1)[0] };
  };
  const late = gitAs("m7hw", "late");
  judge(late.clone().status === 0, "m7hw's late PAT clones");
  const a = pushOne(late, "j4-late");
  judge(a.rc === 0 && a.moved, `the late PAT pushes before its revocation: ${a.rc} ${a.err}`);
  const rv = await fetch(`${HOST_URL}/api/v3/applications/${GH_CLIENT}/token`, { method: "DELETE",
    headers: { authorization: `Basic ${Buffer.from(`${GH_CLIENT}:x`).toString("base64")}`, "content-type": "application/json" },
    body: JSON.stringify({ access_token: pat("m7hw", "late") }) });
  judge(rv.status === 204, `DELETE /applications/{gh}/token on the late PAT: ${rv.status}`);
  const b = pushOne(late, "j4-late");
  judge(b.rc !== 0 && !b.moved, `the revoked PAT's push is refused: ${b.rc} ${b.err}`);
  judge((await api("GET", "/api/v3/user", pat("m7hw", "late"))).status === 401, "the revoked PAT answers 401 on GET /user");
  const kept = gitAs("m7hw", "keep");
  judge(kept.clone().status === 0, "m7hw's kept PAT clones");
  const rm = await api("DELETE", `/api/v3/orgs/${ORG[1]}/memberships/m7hw`, pat("m7ho"));
  judge(rm.status === 204, `DELETE /orgs/${ORG[1]}/memberships/m7hw: ${rm.status}`);
  const c = pushOne(kept, "j4-removed");
  judge(c.rc !== 0 && !c.moved, `a removed member's push with a live PAT is refused: ${c.rc} ${c.err}`);
  judge((await api("GET", "/api/v3/user", pat("m7hw"))).status === 200, "the kept PAT still authenticates (GET /user 200)");
} else {
  console.error("step: seed keys git issue j2 j4");
  process.exit(2);
}
process.exit(fails ? 1 : 0);
