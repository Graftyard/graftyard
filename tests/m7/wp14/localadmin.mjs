// localrun.sh's install-org seed, which graft-m4a already has: on the local bed, through `/_bed/identity` as the
// operator, site admin `wp14admin` (account 7870010) with a login, `Placement`, `Authz` and `Identity` chains, a PAT,
// and Admin of the install's own org (`authz:1`, which the bed's coldwrite seed opened). Writes <out>/admin.pat (0600).
//   node tests/m7/wp14/localadmin.mjs <bed front url> <bed token file> <out dir>
import { createHash, randomBytes } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";

const [EDGE, BEDFILE, OUT] = process.argv.slice(2);
const BED = readFileSync(BEDFILE, "utf8").trim();
const OP = { account: null, key: null };
const TRI = { name: "Tri", sites: [0, 1, 2], home: 0, generation: 1, moving_from: null, at: 1 };
const ADMIN = 7870010, LOGIN = "wp14admin";

const be64 = (n) => { const b = Buffer.alloc(8); b.writeBigInt64BE(BigInt(n)); return b; };
const shard = (tag, body) => createHash("sha256").update(tag).update(body).digest().readUInt32BE(0) % 1024;
const accountShard = (id) => shard("graftyard/names/account/", be64(id));
const loginShard = (l) => shard("graftyard/names/login/", Buffer.from(l.toLowerCase()));

async function commit(chain, op, ...allowed) {
  const r = await fetch(`${EDGE}/_bed/identity`, { method: "POST", headers: { "x-bed-token": BED },
    body: JSON.stringify({ chain, create: chain.startsWith("names:") || chain.startsWith("tokens:"), cmd: { cred: OP, op } }) });
  const v = await r.json();
  if (!v.outcome?.ok && !allowed.some((a) => JSON.stringify(v.outcome ?? {}).includes(a))) {
    throw new Error(`${chain} ${Object.keys(op)[0]}: ${JSON.stringify(v).slice(0, 400)}`);
  }
  return v.outcome;
}

const A = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
let secret = "";
while (secret.length < 30) for (const b of randomBytes(32)) if (b < 248 && secret.length < 30) secret += A[b % 62];
let crc = 0xffffffff;
for (const c of Buffer.from(secret)) { crc ^= c; for (let k = 0; k < 8; k++) crc = (crc >>> 1) ^ (0xedb88320 & -(crc & 1)); }
let v = (crc ^ 0xffffffff) >>> 0;
const tail = Array(6).fill("0");
for (let i = 5; i >= 0; i--) { tail[i] = A[v % 62]; v = Math.floor(v / 62); }
const h = createHash("sha256").update("graftyard/token/").update(secret).digest();

await commit(`names:${accountShard(ADMIN)}`, { PutAccount: { id: ADMIN, suspended: false, sessions_not_before: 0 } });
await commit(`names:${accountShard(ADMIN)}`, { InitPlacement: { owner: ADMIN, record: TRI } }, "RecordExists");
await commit(`names:${loginShard(LOGIN)}`, { ClaimLogin: { login: LOGIN, kind: "User", account: ADMIN } }, "Taken");
await commit(`names:${accountShard(ADMIN)}`, { SetAccountLogin: { account: ADMIN, login: LOGIN } });
await commit(`authz:${ADMIN}`, { Open: { kind: "User", enterprise: null } }, "AlreadyOpened");
await commit(`identity:${ADMIN}`, { Create: { login: LOGIN, kind: "User", created: Date.now() } }, "AlreadyCreated");
await commit(`tokens:${h.readUInt32BE(0) % 3072}`, { Store: { hash: [...h], kind: "Pat", account: ADMIN, scopes: 1, expires: null } });
await commit(`identity:${ADMIN}`, { AddCredential: { credential: { Token: { hash: [...h], kind: "Pat" } }, title: "wp14 PAT" } });
await commit("authz:1", { SetMember: { user: ADMIN, role: "Admin" } });
writeFileSync(`${OUT}/admin.pat`, `ghp_${secret}${tail.join("")}`, { mode: 0o600 });
console.log(`seeded site admin ${LOGIN} = ${ADMIN}`);
