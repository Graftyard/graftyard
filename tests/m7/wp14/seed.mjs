// BF-86's SAML row's seed (`saml.spec.mjs`, case 4; tests/m7/results/m7-wp14-saml-row-plan.md): through a test-faults
// edge's `/_bed/identity` as the operator, in `tests/m7/wp10/seed.mjs`'s shape, the imported user `alice` (account
// 7870001, a range no other driver uses) with a login, `Placement`, an opened `Authz` chain and an `Identity` chain
// with a web password and no SAML link. Nothing else: on graft-m4a the install org and its site admin exist, and
// `samlrow1` and `samlrow2` are left for the row's JIT sign-ups. Idempotent: rows that exist are kept, the password
// already in <out> is reused. Writes <out>/seed.json (`{alice: {login, id}}`) and <out>/alice.password (0600, alice's
// Graftyard web password, which the restore's password sign-in uses; not the IdP's), never printing a secret. With
// SAML_ADMIN_TOKEN_FILE set, the closing `GET /users/<login>` (which proves the login is this account's) uses it.
//   node tests/m7/wp14/seed.mjs <edge url> <bed token file> <out dir> [alice login]
import { createHash, pbkdf2Sync, randomBytes } from "node:crypto";
import { existsSync, readFileSync, writeFileSync } from "node:fs";

const [EDGE, BEDFILE, OUT, LOGIN = "alice"] = process.argv.slice(2);
if (!OUT) { console.error("usage: seed.mjs <edge url> <bed token file> <out dir> [alice login]"); process.exit(2); }
const BED = readFileSync(BEDFILE, "utf8").trim();
const OP = { account: null, key: null };
const TRI = { name: "Tri", sites: [0, 1, 2], home: 0, generation: 1, moving_from: null, at: 1 };
const ALICE = 7870001;
if (/^samlrow[12]$/i.test(LOGIN)) throw new Error(`${LOGIN} is the row's JIT sign-up; seed another login`);

const be64 = (n) => { const b = Buffer.alloc(8); b.writeBigInt64BE(BigInt(n)); return b; };
const shard = (tag, body) => createHash("sha256").update(tag).update(body).digest().readUInt32BE(0) % 1024;
const accountShard = (id) => shard("graftyard/names/account/", be64(id));
const loginShard = (l) => shard("graftyard/names/login/", Buffer.from(l.toLowerCase()));
const b64 = (b) => Buffer.from(b).toString("base64").replace(/=+$/, "");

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

const pwPath = `${OUT}/alice.password`;
if (!existsSync(pwPath)) writeFileSync(pwPath, randomBytes(18).toString("base64url"), { mode: 0o600 });
const PASSWORD = readFileSync(pwPath, "utf8").trim();
const salt = randomBytes(16);
const HASH = `$pbkdf2-sha256$100000$${b64(salt)}$${b64(pbkdf2Sync(PASSWORD, salt, 100000, 32, "sha256"))}`;

await commit(`names:${accountShard(ALICE)}`, { PutAccount: { id: ALICE, suspended: false, sessions_not_before: 0 } });
await commit(`names:${accountShard(ALICE)}`, { InitPlacement: { owner: ALICE, record: TRI } }, "RecordExists");
// `Taken` is accepted only for a rerun; the read below proves the login is this account's.
await commit(`names:${loginShard(LOGIN)}`, { ClaimLogin: { login: LOGIN, kind: "User", account: ALICE } }, "Taken");
await commit(`names:${accountShard(ALICE)}`, { SetAccountLogin: { account: ALICE, login: LOGIN } });
await commit(`authz:${ALICE}`, { Open: { kind: "User", enterprise: null } }, "AlreadyOpened");
await commit(`identity:${ALICE}`, { Create: { login: LOGIN, kind: "User", created: Date.now() } }, "AlreadyCreated");
await commit(`identity:${ALICE}`, { SetPassword: { hash: HASH } });

const auth = process.env.SAML_ADMIN_TOKEN_FILE
  ? { authorization: `token ${readFileSync(process.env.SAML_ADMIN_TOKEN_FILE, "utf8").trim()}` } : {};
const who = await fetch(`${EDGE}/api/v3/users/${LOGIN}`, { headers: { accept: "application/json", ...auth } });
const body = await who.json().catch(() => null);
if (who.status !== 200 || body?.id !== ALICE) {
  throw new Error(`GET /users/${LOGIN}: ${who.status} id ${body?.id}, not ${ALICE} (another account's login, or the URL is not the edge's host)`);
}
writeFileSync(`${OUT}/seed.json`, JSON.stringify({ alice: { login: LOGIN, id: ALICE } }, null, 2), { mode: 0o600 });
console.log(`seeded ${LOGIN} = ${ALICE} (a web password, no SAML link)`);
