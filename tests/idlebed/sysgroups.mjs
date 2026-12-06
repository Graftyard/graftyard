// The idle bed's system-group trial (F302, after BF-62 run 9): what a woken `Tokens` or `Names` group's first `/read`
// costs. Run 9's first write spent about 2 s in the edge's `auth` and `resolve` while those groups woke, before the
// repository read. Each trial resets every member of the write's `Tokens` and `Names` groups (as an idle eviction
// does), waits GAP s, then sends `POST issues/4/comments` through an edge, and prints its status, `server-timing`
// and `x-graft-spread`, which now names each leader read (`call_opt_traced`). Then it reads each reset member's
// `/trace` and prints its split: `/raft` and `/read` handler times (`CallLeft`), syncs and confirms.
//   node tests/idlebed/sysgroups.mjs <front> <bed dir> <label> [GAP=3] [EDGE=0] [RESET=1]
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { request } from "node:http";

const [F, B, label, gapS = "3", edge = "0", reset = "1"] = process.argv.slice(2);
const seed = JSON.parse(readFileSync(`${B}/seed.json`, "utf8"));
const T = seed.token;
const be64 = (n) => { const b = Buffer.alloc(8); b.writeBigInt64BE(BigInt(n)); return b; };
const shard = (tag, body) => createHash("sha256").update(tag).update(body).digest().readUInt32BE(0) % 1024;
// As tests/coldwrite/seed.mjs makes them: the owner's account shard (its row and `Placement`), its login's shard,
// and the token's shard.
const OWNER = 7000001;
const tokShard = createHash("sha256").update("graftyard/token/").update(T.slice(4, -6)).digest().readUInt32BE(0) % 3072;
const groups = [...new Set([`tokens:${tokShard}`, `names:${shard("graftyard/names/account/", be64(OWNER))}`,
  `names:${shard("graftyard/names/login/", Buffer.from(seed.login.toLowerCase()))}`])];

const call = (s, chain, path, body) =>
  fetch(`${F}/m?site=${s}&chain=${chain}&path=${path}`, { method: body ? "POST" : "GET", body });
const json = async (r) => { try { return await r.json(); } catch { return null; } };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const since = Date.now();
if (reset === "1") for (const g of groups) for (const s of [0, 1, 2]) await call(s, g, "/reset", "{}").then((r) => r.text(), () => "");
await sleep(Number(gapS) * 1000);

const u = new URL(F);
const write = () => new Promise((ok) => {
  const t = Date.now();
  const r = request({ host: u.hostname, port: u.port, method: "POST", path: `/api/v3/repos/${seed.login}/${seed.repo}/issues/4/comments`,
    timeout: 60_000, headers: { host: "cw.example", authorization: `token ${T}`, "x-cw-edge": edge, "user-agent": "idlebed",
      accept: "application/vnd.github+json", "content-type": "application/json" } },
  (res) => { res.resume(); res.on("end", () => ok({ status: res.statusCode, ms: Date.now() - t,
    st: res.headers["server-timing"] ?? null, spread: res.headers["x-graft-spread"] ?? null })); });
  r.on("error", (e) => ok({ status: 0, ms: Date.now() - t, err: String(e) }));
  r.end(JSON.stringify({ body: `sysgroups ${label}` }));
});
const w1 = await write();
const w2 = await write();

// Each reset member's trace rows since the reset, as `tests/m7/wp4/row.mjs`'s `split` reads them.
const KIND = { 13: "issued", 14: "ended", 31: "sync", 10: "confirm", 24: "callLeft", 4: "applied" };
const split = {};
for (const g of groups) {
  split[g] = [];
  for (const s of [0, 1, 2]) {
    const st = await json(await call(s, g, "/status"));
    const rows = (await json(await call(s, g, `/trace?since=${since}`))) ?? [];
    const out = { site: s, role: st?.role ?? null, leader: st?.leader ?? null, term: st?.term ?? null };
    for (const [at, k, peer, , , ms] of Array.isArray(rows) ? rows : []) {
      const name = KIND[k];
      if (!name || at < since) continue;
      (out[name] ??= []).push(name === "applied" ? undefined : ["issued", "ended", "callLeft"].includes(name) ? [peer, ms] : ms);
    }
    if (out.applied) out.applied = out.applied.length;
    split[g].push(out);
  }
}
console.log(JSON.stringify({ label, gapS: Number(gapS), edge, reset: reset === "1", groups, w1, w2, split }));
