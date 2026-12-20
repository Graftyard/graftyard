// BF-65 on a live install (M7-WP6; `tests/m7/results/m7-wp6-bf65.md`): `graftyard import ghes` of `archive.py`'s
// synthetic archive, every stage's request file signed with the customer key and sent in order with `graftyard import
// send` through the edge's import route (R14's operator route; DECISIONS "`import-route`"), then BF-65's checks read
// through the API. Only the accounts that exist before the import are seeded through test-faults `/_bed/identity`.
// Needs IMPORT_INSTALL, IMPORT_PUB and IMPORT_KEY, the edge's anchor and the customer key (`run.sh` sets them).
// Used by `run.sh` (local workerd).
//
// 1. Seed: mapped users `m7yc` and `m7yw` with PATs (ids 7600003 and 7600004), as accounts that existed before.
// 2. Claims (`claims.json`), each answer recorded in `claimed.json`; then `accounts.json` up to the repository's
//    create. The repository is created through REST as `m7yc` (an org admin by then), which writes `RepoOwner` and the
//    chain's first settings in band, so no `Audit` finisher is needed; the stage's `CreateRepoWith` then answers
//    `Taken`, as the CLI documents for a repository that already exists.
// 3. `owner.json` (team, collaborator `m7yw` with read, `legacy_id` rows); `m7yw` watches the repository; then
//    `requests.json`, the repository's `RepoCmd::Import` steps on `repo:<id>`, each step's files placed first. Both
//    files sent again join every committed request at its first entry, and a file another customer key or another
//    install signed answers 422 with nothing committed.
// 4. Checks: the imported hook has no deliveries, no Actions run, `m7yw` no notification; numbers 1, 3, 4 and 7 with
//    the archive's created_at, authors (`ghost` for `m7yz`), states, merged #3 and its merge commit; refs; comments;
//    the release. Controls after it: a comment on #7 by `m7yc` mentioning `@m7yw` delivers one `issue_comment` and
//    one notification, the next issue is #8, and a push to main queues exactly one `push` run and one `push` delivery
//    (the sites need `GRAFTYARD_ACTIVITY=1` and `GRAFTYARD_PUSH_TRIGGER=1`). With `GRAFTYARD_MIGRATIONS=1` on the edge, a REST export of the
//    imported repository re-imports to the same records (`a_downloaded_rest_export_imports_to_the_same_records`).
//
// Idempotent across re-runs: state in <out>/state.json (0600; tokens never printed), each request file written once,
// and a request file sent again joins what it committed.
//   node tests/importbed/drive.mjs <edge> <bed token file> <out dir> [--mk]
import { createHash, randomBytes } from "node:crypto";
import { execFileSync, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync, appendFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const [EDGE, BEDFILE, OUT, ...flags] = process.argv.slice(2);
const MK = flags.includes("--mk");
const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const CLI = process.env.GRAFTYARD_CLI ?? join(ROOT, "target/debug/graftyard");
const BED = readFileSync(BEDFILE, "utf8").trim();
// The edge's trust anchor and the customer key that signs each request file (`run.sh` draws them).
const [INSTALL_ID, PUB, KEY] = ["IMPORT_INSTALL", "IMPORT_PUB", "IMPORT_KEY"].map((k) => {
  if (!process.env[k]) throw new Error(`${k} is unset: the import route needs the edge's anchor and the customer key`);
  return process.env[k];
});
const OP = { account: null, key: null };
const TRI = { name: "Tri", sites: [0, 1, 2], home: 0, generation: 1, moving_from: null, at: 1 };
const INSTALL = 1;
const MAPPED = [{ id: 7600003, login: "m7yc" }, { id: 7600004, login: "m7yw" }];
const SRC = "m7yo/tool";
const HOOK = `${EDGE}/m7y-hook`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
// The CLI and git run synchronously (`spawnSync`, `execFileSync`) and block the event loop, so a keep-alive socket
// workerd closed meanwhile is still pooled when the next fetch goes out, and that fetch fails before any answer
// ("other side closed", EPIPE). Such a fetch is sent again on a new socket, twice at most. A read the edge shed (503,
// "retry") is sent again as `api`'s GETs are: a GET, or LFS's batch, which reads.
const fetch0 = globalThis.fetch;
globalThis.fetch = async (url, init) => {
  const read = (init?.method ?? "GET") === "GET" || String(url).endsWith("/info/lfs/objects/batch");
  for (let i = 0, lost = 0; ; i++) {
    let r;
    try {
      r = await fetch0(url, init);
    } catch (e) {
      if (lost++ >= 2 || !["UND_ERR_SOCKET", "EPIPE", "ECONNRESET"].includes(e?.cause?.code)) throw e;
      await sleep(500);
      continue;
    }
    if (r.status !== 503 || !read || i >= 4) return r;
    await r.arrayBuffer();
    await sleep(3000 * (i + 1));
  }
};
mkdirSync(OUT, { recursive: true });
const J = join(OUT, "bf65.jsonl");
const statePath = join(OUT, "state.json");
const st = existsSync(statePath) ? JSON.parse(readFileSync(statePath, "utf8")) : { users: {} };
const save = () => writeFileSync(statePath, JSON.stringify(st), { mode: 0o600 });
const fails = [];
function check(name, ok, facts = {}) {
  appendFileSync(J, JSON.stringify({ check: name, ok: !!ok, at: new Date().toISOString(), ...facts }) + "\n");
  console.log(`${ok ? "PASS" : "FAIL"} ${name} ${JSON.stringify(facts).slice(0, 300)}`);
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

// One command through `/_bed/identity`; the outcome, or a thrown error unless its refusal is `allowed`.
async function commit(chain, cmd, ...allowed) {
  const system = /^(names|tokens):/.test(chain);
  if (system) await mk(chain);
  for (let i = 0; ; i++) {
    const r = await fetch(`${EDGE}/_bed/identity`, { method: "POST", headers: { "x-bed-token": BED },
      body: JSON.stringify({ chain, create: !MK && system, cmd }), signal: AbortSignal.timeout(120_000) });
    const t = await r.text();
    let v; try { v = JSON.parse(t); } catch { v = null; }
    if (!v?.outcome && i < 3) { await sleep(3000 * (i + 1)); continue; }
    const why = v?.outcome?.refused?.err ?? `${r.status} ${t.slice(0, 300)}`;
    if (!v?.outcome?.ok && !allowed.some((a) => JSON.stringify(why).includes(a))) {
      throw new Error(`${chain} ${JSON.stringify(cmd.op ?? cmd).slice(0, 80)}: ${JSON.stringify(why).slice(0, 300)}`);
    }
    return v.outcome;
  }
}
const opCmd = (op) => ({ cred: OP, op });

async function api(method, path, who, body, raw = false) {
  for (let i = 0; ; i++) {
    const h = { accept: "application/vnd.github+json", "user-agent": "graftyard-importbed" };
    if (who) h.authorization = `token ${st.users[who].token}`;
    if (body !== undefined) h["content-type"] = "application/json";
    const url = path.startsWith("http") ? path : `${EDGE}${path.startsWith("/api/") ? "" : "/api/v3"}${path}`;
    const r = await fetch(url, { method, headers: h, body: body === undefined ? undefined : JSON.stringify(body),
      redirect: "manual", signal: AbortSignal.timeout(300_000) });
    if (r.status >= 500 && i < 4 && (method === "GET" || method === "PUT")) { await sleep(3000 * (i + 1)); continue; }
    if (raw) return { status: r.status, headers: r.headers, bytes: Buffer.from(await r.arrayBuffer()) };
    const t = await r.text();
    let b; try { b = t ? JSON.parse(t) : null; } catch { b = t.slice(0, 300); }
    return { status: r.status, body: b, headers: r.headers };
  }
}

function cli(...args) {
  const r = spawnSync(CLI, ["--config", join(OUT, "install.toml"), "import", "ghes", join(OUT, "archive.tar.gz"),
    "--source", SRC, "--out", join(OUT, "import"), ...args], { encoding: "utf8" });
  const said = (r.stdout + r.stderr).trim();
  appendFileSync(join(OUT, "cli.log"), `$ graftyard import ghes ${args.join(" ")}\n${said}\n`);
  if (r.status !== 0) throw new Error(`graftyard import ghes ${args.join(" ")}: ${said}`);
  return said;
}

// One request file through the edge's import route (`graftyard import send`, R14's operator route): the customer key
// signs it, the CLI places each file its steps name, then sends its requests in order. `to` sends only the requests
// before it; a rerun joins every committed request. The system chains a file names are made first (`mk`), as before.
// Each outcome is the request's `done` (`{ok}` or `{refused}`), in file order.
async function sendFile(file, { to, config = join(OUT, "install.toml"), out } = {}) {
  const reqs = JSON.parse(readFileSync(join(OUT, "import", file), "utf8"));
  for (const q of reqs.slice(0, to ?? reqs.length)) if (/^(names|tokens):/.test(String(q.chain))) await mk(String(q.chain));
  const sent = out ?? join(OUT, "import", `${file}.sent.json`);
  const r = spawnSync(CLI, ["--config", config, "import", "send", join(OUT, "import", file), "--key", KEY, "--edge", EDGE,
    "--out", sent, ...(to === undefined ? [] : ["--to", String(to)])], { encoding: "utf8" });
  const said = (r.stdout + r.stderr).trim();
  appendFileSync(join(OUT, "cli.log"), `$ graftyard import send ${file}${to === undefined ? "" : ` --to ${to}`}\n${said}\n`);
  return { status: r.status, said, reqs, done: existsSync(sent) ? JSON.parse(readFileSync(sent, "utf8")).outcomes : [] };
}

// Sends a request file; `to` as above, `allowed(q)` names refusals a request may answer. The outcomes as BF-65 reads
// them: the command's output (`ok.out`), or `{refused}`; `index` is each committed request's entry, for the replay check.
async function send(file, { to, allowed = () => [] } = {}) {
  const { status, said, reqs, done } = await sendFile(file, { to });
  if (status !== 0) throw new Error(`graftyard import send ${file}: ${said}`);
  const outs = [];
  const index = [];
  for (const [i, q] of reqs.entries()) {
    if (to !== undefined && i >= to) { outs.push(null); index.push(null); continue; }
    const o = done[i];
    const why = o?.refused?.err;
    if (!o?.ok && !allowed(q).some((a) => JSON.stringify(why).includes(a))) {
      throw new Error(`${file} ${i + 1} ${q.op} on ${q.chain}: ${JSON.stringify(o).slice(0, 300)}`);
    }
    outs.push(o.ok ? o.ok.out ?? "ok" : { refused: why });
    index.push(o.ok?.index ?? null);
  }
  console.log(`${file}: ${outs.filter((o) => o !== null).length} sent through the import route; ${said.split("\n").pop()}`);
  return { reqs, outs, index };
}

if (st.checked) {
  console.log(`${OUT} was driven at ${st.checked}: its control writes are in the install now, so drive a new out dir`);
  process.exit(2);
}

// ---- 0. The archive and install.toml (the install account's default placement, which a new account copies)
if (!existsSync(join(OUT, "archive.tar.gz"))) {
  execFileSync("python3", [join(ROOT, "tests/importbed/archive.py"), OUT, HOOK], { stdio: "inherit" });
}
const expect = JSON.parse(readFileSync(join(OUT, "expect.json"), "utf8"));
if (!existsSync(join(OUT, "install.toml"))) {
  writeFileSync(join(OUT, "install.toml"), `install = "${INSTALL_ID}"\n`
    + `account = "importbed"\nzone = "importbed"\ncustomer_key = "${PUB}"\n\n[default_placement]\nname = "Tri"\n`
    + `sites = [0, 1, 2]\nhome = 0\ngeneration = 1\nat = 1\n`);
}

// ---- 1. The accounts that exist before the import
if (MK) await mk("ids");
await commit(accountShard(INSTALL), opCmd({ InitPlacement: { owner: INSTALL, record: TRI } }), "RecordExists");
await commit(`authz:${INSTALL}`, opCmd({ Open: { kind: "Org", enterprise: null } }), "AlreadyOpened");
for (const u of MAPPED) {
  await commit(accountShard(u.id), opCmd({ PutAccount: { id: u.id, suspended: false, sessions_not_before: 0 } }));
  await commit(accountShard(u.id), opCmd({ InitPlacement: { owner: u.id, record: TRI } }), "RecordExists");
  await commit(loginShard(u.login), opCmd({ ClaimLogin: { login: u.login, kind: "User", account: u.id } }), "Taken");
  await commit(accountShard(u.id), opCmd({ SetAccountLogin: { account: u.id, login: u.login } }));
  await commit(`authz:${u.id}`, opCmd({ Open: { kind: "User", enterprise: null } }), "AlreadyOpened");
  await commit(`identity:${u.id}`, opCmd({ Create: { login: u.login, kind: "User", created: Date.now() } }), "AlreadyCreated");
  if (!st.users[u.login]) {
    const text = token();
    const h = createHash("sha256").update("graftyard/token/").update(text.slice(4, 34)).digest();
    await commit(`tokens:${h.readUInt32BE(0) % 3072}`, opCmd({ Store: { hash: [...h], kind: "Pat", account: u.id, scopes: 1, expires: null } }));
    await commit(`identity:${u.id}`, opCmd({ AddCredential: { credential: { Token: { hash: [...h], kind: "Pat" } }, title: "bf65 PAT" } }));
    st.users[u.login] = { id: u.id, token: text };
    save();
  }
}
writeFileSync(join(OUT, "accounts.json"), JSON.stringify(Object.fromEntries(MAPPED.map((u) => [u.login, u.id]))));
console.log("mapped accounts m7yc and m7yw seeded");

// F335 (6): `graftyard admin name-install` names the install account `ghe` through the same route, and a second send
// joins. Asked as `GHE`, the user's login is the account's recorded login, so `ghe` shows that SetAccountLogin committed.
if (!existsSync(join(OUT, "import", "name-install.json"))) {
  mkdirSync(join(OUT, "import"), { recursive: true });
  const r = spawnSync(CLI, ["admin", "name-install", "--login", "ghe", "--out", join(OUT, "import", "name-install.json")],
    { encoding: "utf8" });
  if (r.status !== 0) throw new Error(`graftyard admin name-install: ${r.stdout}${r.stderr}`);
}
const named = await send("name-install.json");
const namedAgain = await send("name-install.json");
const ghe = await api("GET", "/users/GHE", "m7yc");
check("admin name-install names the install account ghe, and a second send joins it",
  JSON.stringify(named.outs) === JSON.stringify([{ Account: INSTALL }, "Done"])
  && JSON.stringify(namedAgain.index) === JSON.stringify(named.index)
  && ghe.status === 200 && ghe.body?.id === INSTALL && ghe.body?.login === "ghe" && ghe.body?.type === "Organization",
  { outs: named.outs, index: named.index, again: namedAgain.index, status: ghe.status, login: ghe.body?.login });

// ---- 2. Claims, then the accounts stage
const A = ["--accounts", join(OUT, "accounts.json")];
if (!existsSync(join(OUT, "claimed.json"))) {
  if (!existsSync(join(OUT, "import", "claims.json"))) console.log(cli(...A));
  const { reqs, outs } = await send("claims.json");
  const claimed = {};
  reqs.forEach((q, i) => { claimed[q.cmd.op.ClaimLogin.login.toLowerCase()] = outs[i].Account; });
  writeFileSync(join(OUT, "claimed.json"), JSON.stringify(claimed));
}
const claimed = JSON.parse(readFileSync(join(OUT, "claimed.json"), "utf8"));
check("claims: one new account each for m7ya, m7yb and m7yo, none for mapped m7yc and m7yw",
  JSON.stringify(Object.keys(claimed).sort()) === JSON.stringify(["m7ya", "m7yb", "m7yo"])
  && Object.values(claimed).every((v) => Number.isInteger(v)), { claimed });
const C = [...A, "--claimed", join(OUT, "claimed.json")];
if (!existsSync(join(OUT, "import", "accounts.json"))) console.log(cli(...C));
const isCreate = (q) => q.op.startsWith("CreateRepoWith");
// The create is the stage's last request: everything before it first, then the whole file once the repository exists.
const accountsFile = JSON.parse(readFileSync(join(OUT, "import", "accounts.json"), "utf8"));
await send("accounts.json", { to: accountsFile.findIndex(isCreate) });
if (!st.repo) {
  let g = await api("GET", `/repos/${SRC}`, "m7yc");
  if (g.status !== 200) {
    const made = await api("POST", "/orgs/m7yo/repos", "m7yc", { name: "tool", private: true });
    if (made.status !== 201) throw new Error(`create ${SRC}: ${made.status} ${JSON.stringify(made.body).slice(0, 300)}`);
    g = made;
  }
  st.repo = g.body.id;
  save();
}
const created = await send("accounts.json", { allowed: (q) => (isCreate(q) ? ["Taken"] : []) });
check("the stage's CreateRepoWith answers Taken for the repository created first",
  JSON.stringify(created.outs.at(-1)).includes("Taken"), { said: created.outs.at(-1), repo: st.repo });
console.log(`${SRC} = repo:${st.repo}`);

// ---- 3. The owner's stage, the watcher, then the repository's import steps
// The install's web host, which imported attachment links name: the edge's own, or the bed's `HOST` behind its front.
const HOST = process.env.IMPORT_HOST ?? new URL(EDGE).host;
if (!existsSync(join(OUT, "import", "requests.json"))) console.log(cli(...C, "--repo", String(st.repo), "--host", HOST));
const owned = await send("owner.json");
const watch = await api("PUT", `/repos/${SRC}/subscription`, "m7yw", { subscribed: true });
check("m7yw (collaborator, read) watches the repository before the import", watch.status === 200, { status: watch.status });
const t0 = Date.now();
const steps = await send("requests.json");
check("every import step commits", steps.outs.every((o) => o && !o.refused),
  { steps: steps.outs.length, seconds: Math.round((Date.now() - t0) / 1000) });
// F256: the repository's pack is over `INLINE_MAX`, so its git step names a pack file, which `import send` uploaded in
// pieces through the import route and the step committed as a stored pack; the release asset is over the edge's body
// cap and went the same way.
const sentFile = JSON.parse(readFileSync(join(OUT, "import", "requests.json.sent.json"), "utf8"));
const packStep = steps.reqs.findIndex((q) => q.pack_file);
const stored = Object.values(sentFile.placed ?? {}).filter((v) => v?.stored);
const packBytes = packStep < 0 ? 0 : statSync(join(OUT, "import", steps.reqs[packStep].pack_file)).size;
check("the git step names a pack file over INLINE_MAX, placed as a stored pack, and commits",
  packStep >= 0 && packBytes > (1 << 20) && stored.length === 1 && stored[0].stored.bytes === packBytes
  && !!steps.outs[packStep] && !steps.outs[packStep].refused,
  { step: packStep, pack_bytes: packBytes, stored: stored.map((v) => ({ bytes: v.stored.bytes, sites: v.stored.sites })) });

// R14's route: the same files signed again and sent again commit nothing new. Each committed request joins its row
// (the same entry index as the first send); a step committed again would be refused "imported twice" or take a new
// index. Then a file the edge's anchor did not sign answers 422 and commits nothing: one signed by another customer
// key, and one signed by this key for another install, each a claim of a login no account has.
for (const [file, first] of [["owner.json", owned], ["requests.json", steps]]) {
  const again = await send(file);
  check(`a replay of ${file} joins every committed request at its first index`,
    JSON.stringify(again.index) === JSON.stringify(first.index) && again.index.every((i) => Number.isInteger(i)),
    { requests: again.index.length, first: first.index.slice(0, 4), again: again.index.slice(0, 4) });
}
const stray = "m7yq";
const probe = JSON.parse(readFileSync(join(OUT, "import", "claims.json"), "utf8"))[0];
probe.cmd.op.ClaimLogin.login = stray;
probe.chain = loginShard(stray);
probe.op = `ClaimLogin (${stray})`;
writeFileSync(join(OUT, "import", "stray.json"), JSON.stringify([probe]));
const otherKey = randomBytes(32).toString("hex");
const otherPub = execFileSync("python3", ["-c", `from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey as K
from cryptography.hazmat.primitives import serialization as s
print(K.from_private_bytes(bytes.fromhex("${otherKey}")).public_key().public_bytes(s.Encoding.Raw, s.PublicFormat.Raw).hex())`]).toString().trim();
const wrong = [];
for (const [name, install, pub, key] of [["another customer key", INSTALL_ID, otherPub, otherKey],
  ["another install", "01JM7Y00000000000000002MP0", PUB, readFileSync(KEY, "utf8").trim()]]) {
  const dir = mkdtempSync(join(tmpdir(), "importbed-wrong-"));
  writeFileSync(join(dir, "install.toml"), `install = "${install}"\naccount = "x"\nzone = "x"\ncustomer_key = "${pub}"\n`);
  writeFileSync(join(dir, "k"), key, { mode: 0o600 });
  const r = spawnSync(CLI, ["--config", join(dir, "install.toml"), "import", "send", join(OUT, "import", "stray.json"),
    "--key", join(dir, "k"), "--edge", EDGE, "--out", join(dir, "sent.json")], { encoding: "utf8" });
  wrong.push({ name, exit: r.status, said: (r.stdout + r.stderr).trim().split("\n").pop().slice(0, 160) });
  rmSync(dir, { recursive: true, force: true });
}
const strayUser = await api("GET", `/users/${stray}`, "m7yc");
check("a file another anchor signed answers 422 and commits nothing (another key, another install)",
  wrong.every((w) => w.exit !== 0 && w.said.includes("422")) && strayUser.status === 404,
  { wrong, user: strayUser.status });
await sleep(Number(process.env.SETTLE_MS ?? 20_000));

// ---- 4. BF-65's checks
const hooks = await api("GET", `/repos/${SRC}/hooks`, "m7yc");
const hook = Array.isArray(hooks.body) ? hooks.body.find((h) => h.config?.url === HOOK) : null;
check("the imported hook is listed, with no secret", hook && !hook.config?.secret, { status: hooks.status, id: hook?.id, events: hook?.events });
const deliveries = async () => hook ? (await api("GET", `/repos/${SRC}/hooks/${hook.id}/deliveries`, "m7yc")) : { status: 0, body: null };
const d0 = await deliveries();
check("no webhook delivery from the import", d0.status === 200 && Array.isArray(d0.body) && d0.body.length === 0,
  { status: d0.status, deliveries: Array.isArray(d0.body) ? d0.body.map((d) => d.event) : d0.body });
const runs = await api("GET", `/api/graftyard/v1/repos/${SRC}/actions/runs`, "m7yc");
const runList = Array.isArray(runs.body) ? runs.body : runs.body?.runs ?? runs.body?.value;
// `ActionsTrigger` runs here with GRAFTYARD_PUSH_TRIGGER=1 on the sites: the push control below must queue exactly
// one run, so none now means the import's refs started none.
check("no Actions run from the import (`.github/workflows/ci.yml`, `on: [push, pull_request]`, is on main)",
  runs.status === 200 && (runList == null || (Array.isArray(runList) && runList.length === 0)),
  { status: runs.status, body: JSON.stringify(runs.body).slice(0, 200) });
const n0 = await api("GET", "/notifications?all=true", "m7yw");
check("no notification to the watcher, mentioned in imported #1, #4 and a comment",
  n0.status === 200 && Array.isArray(n0.body) && n0.body.length === 0,
  { status: n0.status, threads: Array.isArray(n0.body) ? n0.body.map((t) => t.subject?.url) : n0.body });

const is = await api("GET", `/repos/${SRC}/issues?state=all&per_page=100`, "m7yc");
// An imported author with no account here is `GHOST`, which REST renders as GHES's `ghost` user (F255); a `null` user
// fails the check.
const login = (u) => u?.login ?? null;
const got = (Array.isArray(is.body) ? is.body : []).map((i) => ({ number: i.number, title: i.title, created_at: i.created_at,
  user: login(i.user), closed: i.state === "closed", pull: !!i.pull_request })).sort((a, b) => a.number - b.number);
const want = expect.issues.map(({ number, title, created_at, user, closed, pull }) => ({ number, title, created_at, user, closed, pull }));
check("issues and pull requests keep their numbers, titles, created_at, authors (ghost for m7yz) and states",
  JSON.stringify(got) === JSON.stringify(want), { got, want: JSON.stringify(got) === JSON.stringify(want) ? "same" : want });
const p3 = await api("GET", `/repos/${SRC}/pulls/3`, "m7yc");
const w3 = expect.issues.find((i) => i.number === 3);
check("#3 is merged with the archive's merge commit and time", p3.body?.merged === true
  && p3.body?.merge_commit_sha === w3.merge_commit_sha && p3.body?.merged_at === w3.merged_at,
  { status: p3.status, merged: p3.body?.merged, sha: p3.body?.merge_commit_sha, at: p3.body?.merged_at });
const cs = [];
for (const n of [1, 3]) {
  const c = await api("GET", `/repos/${SRC}/issues/${n}/comments`, "m7yc");
  for (const x of Array.isArray(c.body) ? c.body : []) cs.push({ created_at: x.created_at, body: x.body, user: login(x.user) });
}
cs.sort((a, b) => a.created_at.localeCompare(b.created_at));
const shot = expect.attachments.find((a) => a.name === "shot.png");
const filesUrl = (a) => `https://${HOST}/${SRC}/files/${a.sha256}/${a.name}`;
const wantCs = expect.comments.map((c) => ({ ...c, body: c.body.replace("{shot}", filesUrl(shot)) }));
check("comments keep created_at, bodies (an attachment link rewritten to this install) and authors",
  JSON.stringify(cs) === JSON.stringify(wantCs), { got: cs });
const rel = await api("GET", `/repos/${SRC}/releases/tags/${expect.release.tag_name}`, "m7yc");
const r0 = rel.status === 200 ? rel.body : null;
check("the release keeps its tag, created_at and author", r0?.tag_name === expect.release.tag_name
  && r0?.created_at === expect.release.created_at && r0?.author?.login === expect.release.author,
  { status: rel.status, tag: r0?.tag_name, created_at: r0?.created_at, author: r0?.author?.login });

// F254: every file comes back byte for byte, each through its own surface.
const sha = (b) => createHash("sha256").update(b).digest("hex");
const assets = expect.release.assets.map((w) =>
  ({ name: w.name, id: (r0?.assets ?? []).find((x) => x.name === w.name)?.id, ok: false, want: w.sha256 }));
for (const x of assets) {
  if (x.id == null) continue;
  const r = await fetch(`${EDGE}/api/v3/repos/${SRC}/releases/assets/${x.id}`, { headers: {
    accept: "application/octet-stream", authorization: `token ${st.users.m7yc.token}`, "user-agent": "graftyard-importbed" } });
  const b = Buffer.from(await r.arrayBuffer());
  Object.assign(x, { status: r.status, bytes: b.length, ok: r.status === 200 && sha(b) === x.want });
}
// F256: `tool.tgz` is over the bed's body cap (`EDGE_CAP_BYTES`), so it reached the buckets only in upload pieces.
check("the release's asset downloads byte for byte", assets.length > 0 && assets.every((a) => a.ok)
  && expect.release.assets.every((w) => w.bytes > Number(process.env.IMPORT_CAP ?? 0)), { cap: process.env.IMPORT_CAP, assets });
const atts = [];
for (const a of expect.attachments) {
  const path = `/${SRC}/files/${a.sha256}/${a.name}`;
  const r = await fetch(`${EDGE}${path}`, { headers: { authorization: `token ${st.users.m7yc.token}`, "user-agent": "graftyard-importbed" } });
  const b = Buffer.from(await r.arrayBuffer());
  const anon = await fetch(`${EDGE}${path}`, { headers: { "user-agent": "graftyard-importbed" } });
  atts.push({ name: a.name, status: r.status, type: r.headers.get("content-type"), csp: !!r.headers.get("content-security-policy"),
    same: sha(b) === a.sha256, anon: anon.status });
}
check("each attachment serves at /files/<sha256>/<name> byte for byte, its type sandboxed, 404 to an anonymous reader",
  atts.every((x) => x.status === 200 && x.same && x.type === expect.attachments.find((a) => a.name === x.name).content_type
    && x.csp && x.anon === 404), { atts });
const lfsOut = [];
for (const o of expect.lfs) {
  const h = { accept: "application/vnd.git-lfs+json", "content-type": "application/vnd.git-lfs+json",
    authorization: `token ${st.users.m7yc.token}`, "user-agent": "git-lfs/3.4.0" };
  const b = await fetch(`${EDGE}/${SRC}.git/info/lfs/objects/batch`, { method: "POST", headers: h,
    body: JSON.stringify({ operation: "download", transfers: ["basic"], objects: [o] }) });
  const v = await b.json().catch(() => null);
  const dl = v?.objects?.[0]?.actions?.download;
  let got = null;
  if (dl) {
    const u = new URL(dl.href);
    const r = await fetch(`${EDGE}${u.pathname}`, { headers: { ...dl.header, "user-agent": "git-lfs/3.4.0" } });
    got = { status: r.status, same: sha(Buffer.from(await r.arrayBuffer())) === o.oid };
  }
  lfsOut.push({ oid: o.oid.slice(0, 12), batch: b.status, got });
}
check("the LFS object downloads through the batch API byte for byte", lfsOut.every((x) => x.got?.status === 200 && x.got.same),
  { lfs: lfsOut });
const refs = {};
for (const [name, want] of Object.entries(expect.refs)) {
  const kind = name.startsWith("refs/tags/") ? "tags" : "heads";
  const r = await api("GET", `/repos/${SRC}/git/ref/${kind}/${name.split("/").slice(2).join("/")}`, "m7yc");
  refs[name] = r.body?.object?.sha === want ? "same" : { status: r.status, sha: r.body?.object?.sha, want };
}
check("the bundle's branches and tag are the archive's", Object.values(refs).every((v) => v === "same"), { refs });

// F256: a clone of the imported repository reads the stored pack's objects back from the git cache: every branch and
// tag at the archive's commit, and `data.bin` (the bytes that put the pack over `INLINE_MAX`) in `main`'s tree.
{
  const dir = mkdtempSync(join(tmpdir(), "importbed-clone-"));
  writeFileSync(join(dir, ".tok"), st.users.m7yc.token, { mode: 0o600 });
  writeFileSync(join(dir, ".cred.sh"), `#!/bin/sh\n[ "$1" = get ] || exit 0\necho username=x\necho "password=$(cat "${dir}/.tok")"\n`, { mode: 0o700 });
  const git = (args, cwd = join(dir, "c.git")) => execFileSync("git", ["-c", "credential.helper=", "-c",
    `credential.helper=${dir}/.cred.sh`, ...args], { cwd, stdio: ["ignore", "pipe", "pipe"],
    env: { ...process.env, GIT_TERMINAL_PROMPT: "0" } }).toString().trim();
  let got = {};
  // As `api`'s GETs: a member that just applied the import may shed a read (503), so a failed clone is tried again.
  for (let i = 0; i < 5; i++) {
    got = {};
    rmSync(join(dir, "c.git"), { recursive: true, force: true });
    try {
      git(["clone", "-q", "--mirror", `${EDGE}/${SRC}.git`, join(dir, "c.git")], dir);
      for (const name of Object.keys(expect.refs)) got[name] = git(["rev-parse", `${name}^{commit}`]);
      got.data_bin = git(["rev-parse", "refs/heads/main:data.bin"]);
      got.fsck = git(["fsck", "--no-dangling"]) === "" ? "clean" : "dirty";
      break;
    } catch (e) {
      got.error = String(e.stderr ?? e).slice(0, 300);
      got.tries = i + 1;
      await sleep(3000 * (i + 1));
    }
  }
  rmSync(dir, { recursive: true, force: true });
  check("a clone gets the imported commits and the big pack's blob",
    Object.entries(expect.refs).every(([n, w]) => got[n] === w) && got.data_bin === expect.data_bin && got.fsck === "clean",
    { got: Object.fromEntries(Object.entries(got).map(([k, v]) => [k, String(v).slice(0, 12)])), want: expect.data_bin.slice(0, 12) });
}

// `legacy_id` resolves every id (BF-65's Pass column): the repository's metadata rows and the owner's `Authz` rows,
// read through `/_bed/identity` (test-faults), are exactly the archive's ids (`expect.legacy`, from the archive's own
// records), and each new id is the one a client reads for that record, or its row where no reply carries an id.
const KINDS = ["Issue", "Comment", "ReviewComment", "Review", "Release", "Label", "Milestone", "Hook", "Rule", "Asset", "Attachment"];
const bedRead = async (chain, q) => {
  const r = await fetch(`${EDGE}/_bed/identity`, { method: "POST", headers: { "x-bed-token": BED },
    body: JSON.stringify({ chain, read: q }), signal: AbortSignal.timeout(120_000) });
  return (await r.json().catch(() => null))?.value;
};
const repoRows = (await bedRead(`repo:${st.repo}`, { legacy: true })) ?? [];
const ownerRows = (await bedRead(`authz:${claimed.m7yo}`, { legacy: true })) ?? [];
const ids = new Map(repoRows.map(([k, l, id]) => [`${KINDS[k]} ${l}`, id]));
const same = (a, b) => JSON.stringify([...a].sort()) === JSON.stringify([...b].sort());
const unresolved = [];
const resolves = (key, id, ok) => ok || unresolved.push({ key, id });
for (const [kind, legacy, n] of expect.legacy.repo) {
  const id = ids.get(`${kind} ${legacy}`);
  const key = `${kind} ${legacy}`;
  if (id == null) { unresolved.push({ key, id: null }); continue; }
  const get = async (path) => (await api("GET", `/repos/${SRC}${path}`, "m7yc")).body;
  const find = async (path) => { const b = await get(path); return Array.isArray(b) ? b.find((x) => x.id === id) : null; };
  if (kind === "Issue") resolves(key, id, (await get(`/issues/${legacy}`))?.id === id);
  if (kind === "Comment") resolves(key, id, String((await get(`/issues/comments/${id}`))?.issue_url).endsWith(`/issues/${n}`));
  if (kind === "ReviewComment") resolves(key, id, (await find(`/pulls/${n}/comments`)) != null);
  if (kind === "Review") resolves(key, id, (await find(`/pulls/${n}/reviews`)) != null);
  if (kind === "Release") resolves(key, id, (await get(`/releases/${id}`))?.tag_name === expect.release.tag_name);
  if (kind === "Asset") resolves(key, id, (await get(`/releases/assets/${id}`))?.name === expect.release.assets[0].name);
  if (kind === "Label") resolves(key, id, (await get("/labels/bug"))?.id === id);
  if (kind === "Milestone") resolves(key, id, (await get(`/milestones/${legacy}`))?.id === id);
  if (kind === "Hook") resolves(key, id, (await find("/hooks"))?.config?.url === HOOK);
  // No REST reply carries a rule's id: the protection it holds is there.
  if (kind === "Rule") resolves(key, id, (await api("GET", `/repos/${SRC}/branches/main/protection`, "m7yc")).status === 200);
  // An attachment's id is in its metadata row's key only, with its file's SHA-256 (`attachment`, by `oid, id`).
  if (kind === "Attachment") {
    const oid = [...Buffer.from(expect.attachments[legacy - 1].sha256, "hex")];
    const v = await bedRead(`repo:${st.repo}`, { rows: { keys: [["attachment", [{ Blob: oid }, { Int: id }]]] } });
    resolves(key, id, Array.isArray(v) && v[0]?.[2] != null);
  }
}
const owner = new Map(ownerRows.map((r) => [`${r.kind} ${r.url}`, r.id]));
for (const [kind, url] of expect.legacy.authz) {
  const id = owner.get(`${kind} ${url}`);
  const key = `${kind} ${url}`;
  const path = new URL(url).pathname;
  if (kind === "Account") {
    const l = path.slice(1);
    resolves(key, id, (await api("GET", l === "m7yo" ? "/orgs/m7yo" : `/users/${l}`, "m7yc")).body?.id === id);
  }
  if (kind === "Team") resolves(key, id, (await api("GET", `/orgs/m7yo/teams/${path.split("/").pop()}`, "m7yc")).body?.id === id);
  if (kind === "Repo") resolves(key, id, id === st.repo);
}
check("legacy_id: the rows are exactly the archive's ids, and each resolves to the record a client reads",
  same(repoRows.map(([k, l]) => `${KINDS[k]} ${l}`), expect.legacy.repo.map(([k, l]) => `${k} ${l}`))
  && same(ownerRows.map((r) => `${r.kind} ${r.url}`), expect.legacy.authz.map(([k, u]) => `${k} ${u}`))
  && unresolved.length === 0,
  { repo_rows: repoRows.length, owner_rows: ownerRows.length, unresolved });

// Controls: the same consumers fire on a user's write after the import.
const ctl = await api("POST", `/repos/${SRC}/issues/7/comments`, "m7yc", { body: "control after the import, @m7yw" });
check("control: m7yc comments on #7 mentioning @m7yw", ctl.status === 201, { status: ctl.status });
let d1, n1;
for (let i = 0; i < 30; i++) {
  d1 = await deliveries();
  n1 = await api("GET", "/notifications?all=true", "m7yw");
  if (d1.body?.length && n1.body?.length) break;
  await sleep(4000);
}
check("control: exactly one delivery, the control's issue_comment", Array.isArray(d1.body) && d1.body.length === 1
  && d1.body[0].event === "issue_comment", { deliveries: Array.isArray(d1.body) ? d1.body.map((d) => [d.event, d.action, d.status_code]) : d1.body });
check("control: exactly one notification, on #7", Array.isArray(n1.body) && n1.body.length === 1
  && String(n1.body[0].subject?.url).endsWith("/pulls/7"),
  { threads: Array.isArray(n1.body) ? n1.body.map((t) => [t.reason, t.subject?.url]) : n1.body });
// F62: the web inbox's Done box, on the control's thread. Done hides it from `/notifications` and lists it under
// `/_t/ui/notifications/done`; moving it back lists it in the inbox again, and mark-unread makes it unread there.
const tid = Array.isArray(n1.body) ? n1.body[0]?.id : undefined;
const box = async () => {
  const [inb, done] = await Promise.all([api("GET", "/notifications?all=true", "m7yw"), api("GET", `${EDGE}/_t/ui/notifications/done`, "m7yw")]);
  const ids = (r) => (Array.isArray(r.body) ? r.body.map((t) => `${t.id}:${t.unread}`) : [`status ${r.status}`]);
  return { inbox: ids(inb), done: ids(done) };
};
const markDone = await api("DELETE", `/notifications/threads/${tid}`, "m7yw");
const b1 = await box();
const back = await api("DELETE", `${EDGE}/_t/ui/notifications/done/${tid}`, "m7yw");
const backAgain = await api("DELETE", `${EDGE}/_t/ui/notifications/done/${tid}`, "m7yw");
const b2 = await box();
const unread = await api("PUT", `${EDGE}/_t/ui/notifications/threads/${tid}/unread`, "m7yw");
const b3 = await box();
check("F62: done, then back to the inbox, then unread, through the web inbox's routes",
  markDone.status === 204 && JSON.stringify(b1) === JSON.stringify({ inbox: [], done: [`${tid}:false`] })
  && back.status === 204 && backAgain.status === 404 && JSON.stringify(b2) === JSON.stringify({ inbox: [`${tid}:false`], done: [] })
  && unread.status === 204 && JSON.stringify(b3) === JSON.stringify({ inbox: [`${tid}:true`], done: [] }),
  { tid, markDone: markDone.status, b1, back: back.status, backAgain: backAgain.status, b2, unread: unread.status, b3 });
if (!st.next) {
  const next = await api("POST", `/repos/${SRC}/issues`, "m7yc", { title: "after the import" });
  st.next = next.body?.number ?? `status ${next.status}`;
  save();
}
check("the next issue a client opens is #8", st.next === 8, { number: st.next });

// The run control: one push to main by m7yc after the import queues exactly one `push` run at the pushed commit (no
// runner takes it, so it stays queued) and one `push` delivery.
if (!st.pushed) {
  const dir = mkdtempSync(join(tmpdir(), "importbed-git-"));
  writeFileSync(join(dir, ".tok"), st.users.m7yc.token, { mode: 0o600 });
  writeFileSync(join(dir, ".cred.sh"), `#!/bin/sh\n[ "$1" = get ] || exit 0\necho username=x\necho "password=$(cat "${dir}/.tok")"\n`, { mode: 0o700 });
  const git = (args, cwd = join(dir, "wt")) => execFileSync("git", ["-c", "credential.helper=", "-c", `credential.helper=${dir}/.cred.sh`,
    "-c", "user.name=m7yc", "-c", "user.email=m7yc@m7y.example", ...args], { cwd, stdio: ["ignore", "pipe", "pipe"],
    env: { ...process.env, GIT_TERMINAL_PROMPT: "0" } }).toString().trim();
  // A member that just applied the import may shed the clone's or the push's lookup (503, "retry"): try again, as
  // `api`'s GETs do. A push the edge refused for any other reason fails the check.
  for (let i = 0; i < 5; i++) {
    rmSync(join(dir, "wt"), { recursive: true, force: true });
    try {
      git(["clone", "-q", `${EDGE}/${SRC}.git`, join(dir, "wt")], dir);
      writeFileSync(join(dir, "wt", "CONTROL.md"), "pushed after the import\n");
      git(["add", "CONTROL.md"]);
      git(["commit", "-q", "-m", "control push after the import"]);
      git(["push", "-q", "origin", "HEAD:refs/heads/main"]);
      st.pushed = git(["rev-parse", "HEAD"]);
      break;
    } catch (e) {
      st.pushed = `failed: ${String(e.stderr ?? e).slice(0, 300)}`;
      if (!/error: 503|retry/.test(st.pushed)) break;
      await sleep(3000 * (i + 1));
    }
  }
  save();
  rmSync(dir, { recursive: true, force: true });
}
check("control: m7yc pushes a commit to main", /^[0-9a-f]{40}$/.test(st.pushed), { pushed: st.pushed });
let r1, d2;
for (let i = 0; i < 30; i++) {
  r1 = await api("GET", `/api/graftyard/v1/repos/${SRC}/actions/runs`, "m7yc");
  d2 = await deliveries();
  if (r1.body?.runs?.length && d2.body?.some?.((d) => d.event === "push")) break;
  await sleep(4000);
}
const ran = r1.body?.runs ?? [];
check("control: exactly one run, a push run at the pushed commit", ran.length === 1 && ran[0].event === "push"
  && ran[0].head_sha === st.pushed, { runs: ran.map((r) => [r.event, r.workflow, r.head_ref, r.head_sha?.slice(0, 12), r.status]) });
const evs = Array.isArray(d2.body) ? d2.body.map((d) => d.event).sort() : d2.body;
check("control: the push adds exactly one push delivery (with the comment's and #8's, three in all)",
  JSON.stringify(evs) === JSON.stringify(["issue_comment", "issues", "push"]),
  { deliveries: evs });

// F62: the branches page's rows on the edge's own wasm. After the control push main is one past the merge c3; `idea`
// (#7, open) is c3 and one commit, `fix` (#3, merged) is the merge's second parent. Each row's ahead and behind are the
// git cache's compare against main, its author the tip commit's.
const bs = await api("GET", `${EDGE}/_t/ui/repos/${SRC}/branch-summaries`, "m7yc");
const row = (n) => (Array.isArray(bs.body) ? bs.body.find((b) => b.name === n) : undefined);
const brief = (b) => b && [b.ahead, b.behind, b.default, b.protected, b.pull?.number ?? null, b.pull?.state ?? null,
  b.sha === (b.name === "main" ? st.pushed : b.sha), b.author?.name !== "" && /^\d{4}-/.test(b.updated_at)];
const rows = Object.fromEntries(["main", "fix", "idea"].map((n) => [n, brief(row(n))]));
check("F62: branch-summaries counts each branch against main, with its tip's author and its pull request",
  bs.status === 200 && bs.body.length === 3 && JSON.stringify(rows) === JSON.stringify({
    main: [0, 0, true, true, null, null, true, true],
    fix: [0, 2, false, false, 3, "merged", true, true],
    idea: [1, 1, false, false, 7, "open", true, true],
  }), { status: bs.status, rows });

// F62: repository admin's lists, the run graph and a workflow's source on the edge's own wasm. The archive's `main`
// rule is the one protected pattern; `m7yw`, a reader, gets the 404 GHES's settings pages answer. The control push's
// run is `ci.yml`'s one `build` job, and its source keeps both triggers with no dispatch form.
const ui = (path, who) => api("GET", `${EDGE}/_t/ui/repos/${SRC}/${path}`, who);
const [pr, prW, ins, insW, graph, src, pend] = await Promise.all([ui("protection-rules", "m7yc"),
  ui("protection-rules", "m7yw"), ui("installations", "m7yc"), ui("installations", "m7yw"),
  ui(`actions/runs/${ran[0]?.id}/graph`, "m7yc"), ui("actions/workflows/ci.yml/source", "m7yc"),
  ui("deployments/pending", "m7yc")]);
const rules = Array.isArray(pr.body) ? pr.body.map((x) => [x.pattern, x.matching_branches, !!x.protection?.url]) : pr.body;
check("F62: protection-rules lists main's rule and the branch it matches, for an admin only",
  pr.status === 200 && JSON.stringify(rules) === JSON.stringify([["main", ["main"], true]]) && prW.status === 404,
  { status: pr.status, rules, reader: prW.status });
check("F62: installations answers an admin a list and a reader 404",
  ins.status === 200 && Array.isArray(ins.body) && insW.status === 404, { status: ins.status, reader: insW.status });
check("F62: the run graph names ci.yml's build job and the source its triggers",
  graph.status === 200 && JSON.stringify(graph.body?.jobs?.map((j) => [j.name, j.needs])) === JSON.stringify([["build", []]])
  && src.status === 200 && JSON.stringify(src.body?.events) === JSON.stringify(["pull_request", "push"])
  && src.body?.dispatch === null && src.body?.path === ".github/workflows/ci.yml",
  { graph: [graph.status, graph.body?.jobs], source: [src.status, src.body?.events, src.body?.dispatch] });
check("F62: deployments/pending is empty with no waiting deployment", pend.status === 200
  && JSON.stringify(pend.body) === "[]", { status: pend.status, body: pend.body });

// F415: the GHES Actions lists on the edge's own wasm. ci.yml is main's one workflow; the control push's run names it
// by the same id, with its number. This site sets no GRAFTYARD_OIDC_CLAIMS, so the trigger records no actor (BF-73)
// and the run has none, as GHES's `workflow-run` allows. `?event=pull_request` keeps none, and a reader may not dispatch;
// ci.yml has no `workflow_dispatch`, so a writer's dispatch is GHES's 422.
const [wfs, wf1, runsAll, runsWf, runsPr, disp, dispW, perms] = await Promise.all([
  api("GET", `/repos/${SRC}/actions/workflows`, "m7yc"), api("GET", `/repos/${SRC}/actions/workflows/ci.yml`, "m7yw"),
  api("GET", `/repos/${SRC}/actions/runs?per_page=1`, "m7yw"),
  api("GET", `/repos/${SRC}/actions/workflows/ci.yml/runs?branch=main`, "m7yc"),
  api("GET", `/repos/${SRC}/actions/runs?event=pull_request`, "m7yc"),
  api("POST", `/repos/${SRC}/actions/workflows/ci.yml/dispatches`, "m7yc", { ref: "main" }),
  api("POST", `/repos/${SRC}/actions/workflows/ci.yml/dispatches`, "m7yw", { ref: "main" }),
  api("GET", `/repos/${SRC}/actions/permissions/workflow`, "m7yc")]);
const wid = wfs.body?.workflows?.[0]?.id;
const run0 = runsAll.body?.workflow_runs?.[0];
check("F415: actions/workflows lists ci.yml by its id, and workflows/ci.yml answers the same id",
  wfs.status === 200 && wfs.body.total_count === 1 && wfs.body.workflows[0].path === ".github/workflows/ci.yml"
  && wfs.body.workflows[0].state === "active" && wf1.status === 200 && wf1.body.id === wid,
  { status: [wfs.status, wf1.status], workflows: wfs.body?.workflows?.map((w) => [w.id, w.name, w.path, w.state]) });
check("F415: actions/runs lists the push run with its workflow's id and run number, and no actor without BF-73",
  runsAll.status === 200 && runsAll.body.total_count === 1 && run0?.id === ran[0]?.id && run0?.workflow_id === wid
  && run0?.run_number === 1 && run0?.event === "push" && run0 && !("actor" in run0),
  { status: runsAll.status, run: run0 && [run0.id, run0.workflow_id, run0.run_number, run0.event, run0.actor?.login] });
check("F415: workflows/ci.yml/runs keeps it, ?event=pull_request keeps none",
  runsWf.status === 200 && runsWf.body.workflow_runs?.[0]?.id === ran[0]?.id && runsPr.status === 200
  && runsPr.body.total_count === 0, { status: [runsWf.status, runsPr.status], counts: [runsWf.body?.total_count, runsPr.body?.total_count] });
check("F415: a dispatch of a file without workflow_dispatch is 422 for a writer, 404 for a reader; settings read",
  disp.status === 422 && dispW.status === 404 && perms.status === 200
  && perms.body.default_workflow_permissions === "read", { status: [disp.status, dispW.status, perms.status] });

// The `rest:migrations` round trip, where the edge serves it.
const list = await api("GET", "/orgs/m7yo/migrations", "m7yc");
if (list.status === 404) {
  console.log("rest:migrations is off on this edge (404): no round trip");
} else {
  // One retry on a 5xx: a leader that just applied the import may shed the export's first read.
  let start = await api("POST", "/orgs/m7yo/migrations", "m7yc", { repositories: [SRC] });
  if (start.status >= 500) {
    console.log(`export start answered ${start.status}; retrying once`);
    await sleep(5000);
    start = await api("POST", "/orgs/m7yo/migrations", "m7yc", { repositories: [SRC] });
  }
  let v = null;
  for (let i = 0; i < 150 && start.status === 201; i++) {
    v = (await api("GET", `/orgs/m7yo/migrations/${start.body.id}`, "m7yc")).body;
    if (v?.state === "exported" || v?.state === "failed") break;
    await sleep(2000);
  }
  check("round trip: the imported repository exports", v?.state === "exported", { start: start.status, state: v?.state });
  if (v?.state === "exported") {
    const a = await api("GET", `/orgs/m7yo/migrations/${start.body.id}/archive`, "m7yc", undefined, true);
    const loc = a.headers.get("location") ?? "";
    const dl = await api("GET", `${EDGE}/${loc.split("://")[1]?.split("/").slice(1).join("/")}`, null, undefined, true);
    const work = mkdtempSync(join(tmpdir(), "importbed-rt-"));
    writeFileSync(join(work, "a.tar.gz"), dl.bytes);
    mkdirSync(join(work, "x"));
    execFileSync("tar", ["-xzf", join(work, "a.tar.gz"), "-C", join(work, "x")]);
    const r = spawnSync("cargo", ["test", "-q", "-p", "graftyard-git", "--test", "import",
      "a_downloaded_rest_export_imports_to_the_same_records", "--", "--ignored", "--nocapture"],
    { cwd: ROOT, encoding: "utf8", env: { ...process.env, MIGRATION_ARCHIVE_DIR: join(work, "x"), MIGRATION_SOURCE: SRC, CARGO_INCREMENTAL: "0" } });
    const said = r.stdout.split("\n").find((l) => l.startsWith(SRC)) ?? r.stderr.slice(-300);
    check("round trip: the export re-imports to the same records", r.status === 0, { archive: a.status, download: dl.status, bytes: dl.bytes.length, said });
    rmSync(work, { recursive: true, force: true });
  }
  await octokitRun(start.status === 201 ? start.body.id : null);
}

// `rest:migrations`' Octokit contract run (`design/SHARED.md`, "Surfaces, tiers, and oracles"): unmodified
// `@octokit/rest` (`tests/m0/wp15`) calls every org route and `/user`'s list under both API versions, with
// `octokit.paginate` over the org's list one per page, and each reply is checked against the pinned `ghes-3.22.json`
// by `crates/api/gh/validate.py` where `/tmp/ghes` holds it (`crates/api/gh/README.md`). Not Schemathesis: the cases
// are this export's own calls, each operation's documented statuses.
async function octokitRun(first) {
  const { Octokit } = await import(join(ROOT, "tests/m0/wp15/node_modules/@octokit/rest/dist-src/index.js"));
  const replies = join(OUT, "replies");
  mkdirSync(replies, { recursive: true });
  let kept = 0;
  // Each reply by its operation's path: a template as Octokit's methods send it, or a page `paginate` followed, by URL.
  const opPath = (url) => url.includes("{") ? url : new URL(url, "http://x").pathname.replace(/^\/api\/v3/, "")
    .replace(/^\/orgs\/[^/]+\//, "/orgs/{org}/").replace(/\/migrations\/\d+/, "/migrations/{migration_id}")
    .replace(/\/repos\/[^/]+\/lock$/, "/repos/{repo_name}/lock");
  const keep = (opts, status, data, headers) => {
    const path = opPath(opts.url);
    writeFileSync(join(replies, `octokit-${String(++kept).padStart(2, "0")}.rest.json`), JSON.stringify({
      method: opts.method, path, status, body: data === "" || data === undefined ? null : data, location: headers?.location }));
  };
  const mk = (version) => {
    const o = new Octokit({ baseUrl: `${EDGE}/api/v3`, auth: st.users.m7yc.token, userAgent: "graftyard-importbed octokit",
      headers: { "x-github-api-version": version },
      // A `link` header names the install's host, which on a bed is only reachable through its front (as the 302 is).
      request: { redirect: "manual", fetch: (u, o) => fetch(String(u).replace(`https://${HOST}`, EDGE), o) },
      log: { debug() {}, info() {}, warn() {}, error() {} } });
    o.hook.after("request", (r, opts) => keep(opts, r.status, r.data, r.headers));
    o.hook.error("request", (e, opts) => { keep(opts, e.status, e.response?.data, e.response?.headers); throw e; });
    return o;
  };
  const tryCall = async (p) => { try { const r = await p; return { status: r.status, data: r.data, headers: r.headers }; }
    catch (e) { return { status: e.status ?? 0, data: e.response?.data, headers: e.response?.headers ?? {} }; } };
  for (const version of ["2022-11-28", "2026-03-10"]) {
    const o = mk(version), m = o.rest.migrations, org = "m7yo";
    const s = await tryCall(m.startForOrg({ org, repositories: [SRC], exclude_attachments: true }));
    let v = null;
    for (let i = 0; i < 150 && s.status === 201; i++) {
      v = (await tryCall(m.getStatusForOrg({ org, migration_id: s.data.id }))).data;
      if (v?.state === "exported" || v?.state === "failed") break;
      await sleep(2000);
    }
    const id = s.data?.id;
    const all = await o.paginate(m.listForOrg, { org, per_page: 1 }).catch((e) => `error ${e.status}`);
    const listed = Array.isArray(all) ? all.map((x) => x.id) : all;
    const repos = await tryCall(m.listReposForOrg({ org, migration_id: id }));
    const arch = await tryCall(m.downloadArchiveForOrg({ org, migration_id: id }));
    const loc = arch.headers?.location ?? "";
    // The archive itself: no token, through the bed's front; `exclude_attachments` leaves its attachments out.
    const dl = await api("GET", `${EDGE}/${loc.split("://")[1]?.split("/").slice(1).join("/")}`, null, undefined, true);
    const work = mkdtempSync(join(tmpdir(), "importbed-ok-"));
    writeFileSync(join(work, "a.tar.gz"), dl.bytes);
    const names = spawnSync("tar", ["-tzf", join(work, "a.tar.gz")], { encoding: "utf8" }).stdout.split("\n");
    rmSync(work, { recursive: true, force: true });
    const unlock = await tryCall(m.unlockRepoForOrg({ org, migration_id: id, repo_name: "tool" }));
    const lock = await tryCall(m.startForOrg({ org, repositories: [SRC], lock_repositories: true }));
    const del = await tryCall(m.deleteArchiveForOrg({ org, migration_id: id }));
    const gone = await tryCall(m.downloadArchiveForOrg({ org, migration_id: id }));
    const mine = await tryCall(m.listForAuthenticatedUser({ per_page: 100 }));
    const facts = { start: s.status, state: v?.state, listed, first, repos: repos.status, archive: arch.status,
      download: dl.status, git: names.some((n) => n.startsWith(`repositories/${SRC}.git/`)),
      attachments: names.filter((n) => n.startsWith("attachments/")).length, unlock: unlock.status, lock: lock.status,
      lock_field: lock.data?.errors?.[0]?.field, delete: del.status, gone: gone.status, user_list: mine.status };
    check(`octokit ${version}: start, status, paginate, repositories, archive, unlock, lock 422, delete, /user list`,
      s.status === 201 && s.data.state === "pending" && v?.state === "exported"
      && Array.isArray(all) && listed.includes(id) && (first == null || listed.includes(first))
      && listed.length === new Set(listed).size
      && repos.status === 200 && repos.data.map((r) => r.full_name).join() === SRC
      && arch.status === 302 && loc.includes("/_services/migration/") && dl.status === 200 && facts.git
      && facts.attachments === 0 && unlock.status === 204 && lock.status === 422 && facts.lock_field === "lock_repositories"
      && del.status === 204 && gone.status === 404 && mine.status === 200 && Array.isArray(mine.data), facts);
  }
  const py = "/tmp/ghes/.venv/bin/python", spec = "/tmp/ghes/ghes-3.22.json", sdl = "/tmp/ghes/schema.docs-enterprise.graphql";
  if (![py, spec, sdl].every(existsSync)) {
    console.log(`octokit: ${kept} replies kept in ${replies}; /tmp/ghes lacks the pinned descriptions, so not validated`);
    return;
  }
  const val = spawnSync(py, [join(ROOT, "crates/api/gh/validate.py"), spec, sdl, replies], { encoding: "utf8" });
  const said = (val.stdout + val.stderr).trim().split("\n");
  check("octokit: every reply is valid against ghes-3.22.json", val.status === 0 && kept > 0,
    { kept, said: said.slice(-6) });
}

st.checked = new Date().toISOString();
save();
console.log(fails.length ? `FAIL: ${fails.length} checks: ${fails.join("; ")}` : "PASS: every BF-65 check");
process.exit(fails.length ? 1 : 0);
