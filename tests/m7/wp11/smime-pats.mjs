// The S/MIME row's PAT teardown (`smime-m4a.sh pat`): each `<login>.pat` that `seed.mjs` minted in <seed dir> is revoked
// on its `Tokens` chain and dropped from its account's `Identity` list through the edge's `/_bed/identity`, then read
// back 401 on `GET /user` and removed. Exits 1 when any token still authenticates.
//   node tests/m7/wp11/smime-pats.mjs <edge url> <bed token file> <seed dir>
import { createHash } from "node:crypto";
import { existsSync, readFileSync, rmSync } from "node:fs";

const [EDGE, BEDFILE, DIR] = process.argv.slice(2);
const BED = readFileSync(BEDFILE, "utf8").trim();
const seed = JSON.parse(readFileSync(`${DIR}/seed.json`, "utf8"));
const OP = { account: null, key: null };

async function commit(chain, op, ...allowed) {
  for (let i = 0; ; i++) {
    const r = await fetch(`${EDGE}/_bed/identity`, { method: "POST", headers: { "x-bed-token": BED },
      body: JSON.stringify({ chain, create: false, cmd: { cred: OP, op } }), signal: AbortSignal.timeout(120_000) });
    const t = await r.text();
    let v; try { v = JSON.parse(t); } catch { v = null; }
    if (!v && i < 3) { await new Promise((ok) => setTimeout(ok, 3000 * (i + 1))); continue; }
    if (!v) throw new Error(`${chain} ${Object.keys(op)[0]}: ${r.status} ${t.slice(0, 300)}`);
    if (!v.outcome?.ok && !allowed.some((a) => JSON.stringify(v.outcome ?? {}).includes(a))) {
      throw new Error(`${chain} ${Object.keys(op)[0]}: ${JSON.stringify(v).slice(0, 300)}`);
    }
    return v.outcome;
  }
}

let bad = 0;
for (const [login, { id }] of Object.entries(seed.users)) {
  const path = `${DIR}/${login}.pat`;
  if (!existsSync(path)) { console.log(`${login}: no PAT`); continue; }
  const text = readFileSync(path, "utf8").trim();
  const h = [...createHash("sha256").update("graftyard/token/").update(text.slice(4, 34)).digest()];
  await commit(`tokens:${Buffer.from(h).readUInt32BE(0) % 3072}`, { Revoke: { hash: h } }, "NoToken", "AlreadyRevoked");
  await commit(`identity:${id}`, { RemoveCredential: { credential: { Token: { hash: h, kind: "Pat" } } } }, "NotListed", "Missing");
  const me = await fetch(`${EDGE}/api/v3/user`, { headers: { authorization: `token ${text}`, accept: "application/json",
    "user-agent": "graftyard-smime-row" } });
  console.log(`${login}: revoked; GET /user with it: ${me.status}`);
  if (me.status === 401) rmSync(path); else bad++;
}
process.exit(bad ? 1 : 0);
