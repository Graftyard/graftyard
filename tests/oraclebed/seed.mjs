// oraclebed's seed (`run.sh`), evalbed's (`tests/evalbed/seed.mjs`) widened to what every oracle needs: an evaluation
// install's user owner `ob` with a PAT and its repositories (`r` for clients.sh, gh, Octokit, Terraform and the byte
// diff, and `main` and `bf16`, the slots git's t/ mirrors into, which run.sh makes public); a writer `ob-w` with Write
// on each, a read-only user `ob-ro` with Read, and a fourth user `ob-rev` with Write whose PAT is revoked. Through the
// edge's own `/_bed/identity` as the operator; repositories, issues and pushes then go through the product routes.
// Writes <out>/seed.json and <out>/tokens.txt (0600, `<name> <token>` lines: owner, writer, ro, revoked), never
// printing a token.
//   node tests/oraclebed/seed.mjs <edge url> <bed token> <out dir>
import { createHash, randomBytes } from "node:crypto";
import { writeFileSync } from "node:fs";

const [EDGE, BED, OUT] = process.argv.slice(2);
const OP = { account: null, key: null };
// An evaluation install's owners are Solo on site 0; a hosted one's (`run.sh`'s HOSTED, OB_PLACEMENT=tri) Tri.
const SOLO = process.env.OB_PLACEMENT === "tri"
  ? { name: "Tri", sites: [0, 1, 2], home: 0, generation: 1, moving_from: null, at: 1 }
  : { name: "Solo", sites: [0], home: 0, generation: 1, moving_from: null, at: 1 };
const USERS = [
  { id: 7260001, login: "ob", name: "owner" },
  { id: 7260002, login: "ob-w", name: "writer", perm: "Write" },
  { id: 7260003, login: "ob-ro", name: "ro", perm: "Read" },
  { id: 7260004, login: "ob-rev", name: "revoked", perm: "Write", revoke: true },
];
const REPOS = ["r", "main", "bf16"];

const be64 = (n) => { const b = Buffer.alloc(8); b.writeBigInt64BE(BigInt(n)); return b; };
const shard = (tag, body) => createHash("sha256").update(tag).update(body).digest().readUInt32BE(0) % 1024;
const accountShard = (id) => shard("graftyard/names/account/", be64(id));
const loginShard = (l) => shard("graftyard/names/login/", Buffer.from(l.toLowerCase()));
const repoShard = (r) => shard("graftyard/names/repo/", be64(r));

function token() {
  const A = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
  const secret = Array.from(randomBytes(30), (b) => A[b % 62]).join("");
  let crc = 0xffffffff;
  for (const c of Buffer.from(secret)) { crc ^= c; for (let k = 0; k < 8; k++) crc = (crc >>> 1) ^ (0xedb88320 & -(crc & 1)); }
  let v = (crc ^ 0xffffffff) >>> 0;
  const tail = Array(6).fill("0");
  for (let i = 5; i >= 0; i--) { tail[i] = A[v % 62]; v = Math.floor(v / 62); }
  const h = createHash("sha256").update("graftyard/token/").update(secret).digest();
  return { text: `ghp_${secret}${tail.join("")}`, hash: [...h], shard: h.readUInt32BE(0) % 3072 };
}

// An answer that is not JSON (a hosted group's first use answering 503 while it starts) is tried 3 more times, as
// tests/m7/wp11/seed.mjs does.
async function commit(chain, op, ...allowed) {
  for (let i = 0; ; i++) {
    const r = await fetch(`${EDGE}/_bed/identity`, {
      method: "POST", headers: { "x-bed-token": BED },
      body: JSON.stringify({ chain, create: chain.startsWith("names:") || chain.startsWith("tokens:"), cmd: { cred: OP, op } }),
      signal: AbortSignal.timeout(120_000),
    });
    const t = await r.text();
    let v; try { v = JSON.parse(t); } catch { v = null; }
    if (!v && i < 3) { await new Promise((ok) => setTimeout(ok, 3000 * (i + 1))); continue; }
    if (!v) throw new Error(`${chain} ${Object.keys(op)[0]}: ${r.status} ${t.slice(0, 400)}`);
    if (!v.outcome?.ok && !allowed.some((a) => JSON.stringify(v.outcome ?? {}).includes(a))) {
      throw new Error(`${chain} ${Object.keys(op)[0]}: ${JSON.stringify(v).slice(0, 400)}`);
    }
    return v.outcome;
  }
}

const lines = [];
for (const u of USERS) {
  await commit(`names:${accountShard(u.id)}`, { PutAccount: { id: u.id, suspended: false, sessions_not_before: 0 } });
  await commit(`names:${accountShard(u.id)}`, { InitPlacement: { owner: u.id, record: SOLO } }, "RecordExists");
  await commit(`names:${loginShard(u.login)}`, { ClaimLogin: { login: u.login, kind: "User", account: u.id } }, "Taken");
  await commit(`names:${accountShard(u.id)}`, { SetAccountLogin: { account: u.id, login: u.login } });
  await commit(`authz:${u.id}`, { Open: { kind: "User", enterprise: null } }, "AlreadyOpened");
  await commit(`identity:${u.id}`, { Create: { login: u.login, kind: "User", created: Date.now() } }, "AlreadyCreated");
  u.tok = token();
  // A classic PAT stored as `repo`, the scope set an unnamed row means.
  await commit(`tokens:${u.tok.shard}`, { Store: { hash: u.tok.hash, kind: "Pat", account: u.id, scopes: 1, expires: null } });
  await commit(`identity:${u.id}`, { AddCredential: { credential: { Token: { hash: u.tok.hash, kind: "Pat" } }, title: "oraclebed" } });
  lines.push(`${u.name} ${u.tok.text}`);
}
const owner = USERS[0];
const ids = {};
for (const name of REPOS) {
  const made = await commit(`authz:${owner.id}`, { CreateRepo: { name } });
  const repo = made?.ok?.out?.Repo?.repo;
  if (!repo) throw new Error(`CreateRepo ${name}: ${JSON.stringify(made)}`);
  await commit(`names:${repoShard(repo)}`, { RepoOwner: { repo, owner: owner.id } });
  for (const u of USERS.filter((u) => u.perm)) {
    await commit(`authz:${owner.id}`, { SetGrant: { repo, user: u.id, permission: u.perm } });
  }
  ids[name] = repo;
}
for (const u of USERS.filter((u) => u.revoke)) await commit(`tokens:${u.tok.shard}`, { Revoke: { hash: u.tok.hash } });
writeFileSync(`${OUT}/tokens.txt`, lines.join("\n") + "\n", { mode: 0o600 });
writeFileSync(`${OUT}/seed.json`, JSON.stringify({ login: owner.login, repos: ids, users: USERS.map((u) => u.login) }), { mode: 0o600 });
console.log(`seeded ${owner.login} with ${REPOS.join(", ")} and users ${USERS.slice(1).map((u) => u.login).join(", ")}, ${SOLO.name} on sites ${SOLO.sites}`);
