// BF-86's SCIM row's seed (`tests/m7/results/m7-wp14-scim-row-plan.md`), through a test-faults edge's
// `/_bed/identity` as the operator:
// - `up`: the install account (1) names itself `ghe`, as `tests/scimbed/drive.mjs` seeds it (`ClaimLogin` as an Org,
//   then `SetAccountLogin`). SCIM's `{enterprise}` is that login, and no install names its own account yet (the
//   lead's ruling of 2026-12-08: the claim stays after the row). Then a fresh classic PAT for the site admin m3-admin
//   (7100003), `Store` at format 1 (no named scopes, so no route's scope limits it) and listed on its `Identity`
//   chain, written to <out>/admin.token (0600) and never printed. A PAT already in <out> is kept.
// - `down`: that PAT revoked (`Revoke`) and dropped from the list (`RemoveCredential`); <out>/admin.token removed.
//   node tests/m7/wp14/scim-seed.mjs up|down <edge url> <bed token file> <out dir>
import { createHash, randomBytes } from "node:crypto";
import { existsSync, readFileSync, rmSync, writeFileSync } from "node:fs";

const [OP_, EDGE, BEDFILE, OUT] = process.argv.slice(2);
if (!OUT) { console.error("usage: scim-seed.mjs up|down <edge url> <bed token file> <out dir>"); process.exit(2); }
const BED = readFileSync(BEDFILE, "utf8").trim();
const OP = { account: null, key: null };
const INSTALL = 1, ADMIN = 7100003, LOGIN = "ghe";
const TOKEN = `${OUT}/admin.token`;

const be64 = (n) => { const b = Buffer.alloc(8); b.writeBigInt64BE(BigInt(n)); return b; };
const shard = (tag, body) => createHash("sha256").update(tag).update(body).digest().readUInt32BE(0) % 1024;
const accountShard = (id) => shard("graftyard/names/account/", be64(id));
const loginShard = (l) => shard("graftyard/names/login/", Buffer.from(l.toLowerCase()));

async function bed(chain, body) {
  for (let i = 0; ; i++) {
    const r = await fetch(`${EDGE}/_bed/identity`, { method: "POST", headers: { "x-bed-token": BED },
      body: JSON.stringify({ chain, ...body }), signal: AbortSignal.timeout(120_000) });
    const t = await r.text();
    let v; try { v = JSON.parse(t); } catch { v = null; }
    if (v) return v;
    if (i >= 3) throw new Error(`${chain}: ${r.status} ${t.slice(0, 300)}`);
    await new Promise((ok) => setTimeout(ok, 3000 * (i + 1)));
  }
}
async function commit(chain, op, ...allowed) {
  const v = await bed(chain, { create: chain.startsWith("names:") || chain.startsWith("tokens:"), cmd: { cred: OP, op } });
  if (!v.outcome?.ok && !allowed.some((a) => JSON.stringify(v.outcome ?? {}).includes(a))) {
    throw new Error(`${chain} ${Object.keys(op)[0]}: ${JSON.stringify(v).slice(0, 400)}`);
  }
  return v.outcome;
}
function token() {
  const A = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
  const secret = Array.from(randomBytes(30), (b) => A[b % 62]).join("");
  let crc = 0xffffffff;
  for (const c of Buffer.from(secret)) { crc ^= c; for (let k = 0; k < 8; k++) crc = (crc >>> 1) ^ (0xedb88320 & -(crc & 1)); }
  let v = (crc ^ 0xffffffff) >>> 0;
  const tail = Array(6).fill("0");
  for (let i = 5; i >= 0; i--) { tail[i] = A[v % 62]; v = Math.floor(v / 62); }
  return `ghp_${secret}${tail.join("")}`;
}
const hashOf = (text) => [...createHash("sha256").update("graftyard/token/").update(text.slice(4, 34)).digest()];
const tokensChain = (h) => `tokens:${Buffer.from(h).readUInt32BE(0) % 3072}`;

if (OP_ === "up") {
  await commit(`names:${loginShard(LOGIN)}`, { ClaimLogin: { login: LOGIN, kind: "Org", account: INSTALL } }, "Taken");
  await commit(`names:${accountShard(INSTALL)}`, { SetAccountLogin: { account: INSTALL, login: LOGIN } }, "Exists", "Same");
  const named = await bed(`names:${accountShard(INSTALL)}`, { read: { accountLogins: [INSTALL] } });
  const login = named.value?.accountLogins?.[INSTALL];
  if (login !== LOGIN) throw new Error(`account ${INSTALL}'s login reads ${login}, not ${LOGIN}`);
  console.log(`install account ${INSTALL} names itself ${login}`);
  if (!existsSync(TOKEN)) {
    const text = token(), h = hashOf(text);
    await commit(tokensChain(h), { Store: { hash: h, kind: "Pat", account: ADMIN, scopes: 1, expires: null } });
    await commit(`identity:${ADMIN}`, { AddCredential: { credential: { Token: { hash: h, kind: "Pat" } }, title: "BF-86 SCIM row" } });
    writeFileSync(TOKEN, text, { mode: 0o600 });
    console.log("minted m3-admin's PAT (0600, not printed)");
  } else {
    console.log("kept m3-admin's PAT from an earlier seed");
  }
  const me = await fetch(`${EDGE}/api/v3/user`, { headers: { authorization: `token ${readFileSync(TOKEN, "utf8").trim()}`,
    accept: "application/json", "user-agent": "graftyard-scim-row" } });
  const b = await me.json().catch(() => null);
  if (me.status !== 200 || b?.id !== ADMIN || b?.site_admin !== true) throw new Error(`GET /user with the PAT: ${me.status} ${b?.login} site_admin ${b?.site_admin}`);
  console.log(`GET /user with the PAT: ${me.status} ${b.login} site_admin ${b.site_admin}`);
} else if (OP_ === "scimseed" || OP_ === "scimseed-down") {
  // One throwaway SCIM user, `scimseed`, so Okta's "Test Connector Configuration" (`GET /Users?startIndex=1&count=2`)
  // lists a user; `scimseed-down` deletes it (204) and reads it back 404. The row's first connector test failed on the
  // base URL it was given (no `/api/v3`, so 404), not on an empty list.
  const pat = readFileSync(TOKEN, "utf8").trim();
  const E = `${EDGE}/api/v3/scim/v2/enterprises/ghe/Users`;
  const h = { authorization: `token ${pat}`, accept: "application/scim+json", "content-type": "application/scim+json",
    "user-agent": "graftyard-scim-row" };
  const find = async () => {
    const r = await fetch(`${E}?filter=${encodeURIComponent('userName eq "scimseed"')}`, { headers: h });
    if (r.status !== 200) throw new Error(`the scimseed lookup answered ${r.status}: SCIM must be on and the PAT live`);
    return (await r.json())?.Resources?.[0];
  };
  if (OP_ === "scimseed") {
    const r = await fetch(E, { method: "POST", headers: h, body: JSON.stringify({ schemas: ["urn:ietf:params:scim:schemas:core:2.0:User"],
      externalId: "graftyard-scimseed", userName: "scimseed", active: true, name: { givenName: "scim", familyName: "seed" },
      emails: [{ value: "scimseed@example.com", type: "work", primary: true }] }) });
    console.log(`POST scimseed: ${r.status}${r.status === 409 ? " (kept from an earlier seed)" : ""}`);
    const one = await (await fetch(`${E}?startIndex=1&count=1`, { headers: h })).json();
    console.log(`GET /Users?startIndex=1&count=1: totalResults ${one.totalResults}, Resources ${one.Resources?.length}, first ${one.Resources?.[0]?.userName}`);
    if (![201, 409].includes(r.status) || !(one.Resources?.length === 1) || !(await find())) process.exit(1);
  } else {
    const u = await find();
    if (!u) { console.log("no scimseed"); process.exit(0); }
    const d = await fetch(`${E}/${u.id}`, { method: "DELETE", headers: h });
    const g = await fetch(`${E}/${u.id}`, { headers: h });
    console.log(`DELETE scimseed (${u.id}): ${d.status}; GET then ${g.status}`);
    if (d.status !== 204 || g.status !== 404) process.exit(1);
  }
} else if (OP_ === "down") {
  if (!existsSync(TOKEN)) { console.log("no PAT to revoke"); process.exit(0); }
  const text = readFileSync(TOKEN, "utf8").trim(), h = hashOf(text);
  await commit(tokensChain(h), { Revoke: { hash: h } }, "NotFound", "Revoked");
  await commit(`identity:${ADMIN}`, { RemoveCredential: { credential: { Token: { hash: h, kind: "Pat" } } } }, "NotListed", "Missing");
  const me = await fetch(`${EDGE}/api/v3/user`, { headers: { authorization: `token ${text}`, accept: "application/json",
    "user-agent": "graftyard-scim-row" } });
  console.log(`revoked m3-admin's row PAT; GET /user with it: ${me.status}`);
  if (me.status !== 401) process.exit(1);
  rmSync(TOKEN);
} else {
  console.error(`unknown op ${OP_}`); process.exit(2);
}
