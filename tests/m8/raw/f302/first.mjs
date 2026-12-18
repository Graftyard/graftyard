// F302 prototype bed driver (not in the repository): on coldwrite's bed (with f276bed's `/m`), one REST write on edge
// 0 makes the repository's group, then each fresh edge script 1..N-1 sends its first write, optionally after every
// member of the write's groups was reset (an idle eviction's stand-in). Prints each write's stages, x-graft-spread and
// its member calls (cwcall) in arrival order with each call's serial depth: 1 + the deepest call that ended before it
// arrived.
//   node first.mjs <front> <bed dir> <edges> <reset 0|1>
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { request } from "node:http";

const [F, B, N, RESET] = process.argv.slice(2);
const seed = JSON.parse(readFileSync(`${B}/seed.json`, "utf8"));
const T = seed.token;
const be64 = (n) => { const b = Buffer.alloc(8); b.writeBigInt64BE(BigInt(n)); return b; };
const shard = (tag, body) => createHash("sha256").update(tag).update(body).digest().readUInt32BE(0) % 1024;
const tokShard = createHash("sha256").update("graftyard/token/").update(T.slice(4, -6)).digest().readUInt32BE(0) % 3072;
const groups = [`tokens:${tokShard}`, `names:${shard("graftyard/names/account/", be64(7000001))}`,
  `names:${shard("graftyard/names/account/", be64(1))}`, `names:${shard("graftyard/names/login/", Buffer.from(seed.login))}`,
  "authz:7000001", "authz:1", `repo:${seed.id}`];
const log = () => readFileSync(`${B}/dev.log`, "utf8").split("\n").filter((l) => l.includes("cwcall"));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function write(edge, title) {
  const before = log().length;
  const t0 = Date.now();
  const u = new URL(F);
  const r = await new Promise((ok) => {
    const q = request({ host: u.hostname, port: u.port, method: "POST", path: `/api/v3/repos/${seed.login}/${seed.repo}/issues`,
      timeout: 120_000, headers: { host: "cw.example", authorization: `token ${T}`, "x-cw-edge": String(edge),
        "user-agent": "f302", accept: "application/vnd.github+json", "content-type": "application/json" } },
    (res) => { let b = ""; res.on("data", (d) => (b += d)); res.on("end", () => ok({ status: res.statusCode, body: b,
      headers: { get: (k) => res.headers[k] ?? null } })); });
    q.on("error", (e) => ok({ status: 0, body: String(e), headers: { get: () => null } }));
    q.end(JSON.stringify({ title }));
  });
  const body = r.body;
  const ms = Date.now() - t0;
  await sleep(400);
  const calls = log().slice(before).map((l) => {
    const [, at, dur, site, name, path, by, st] = l.slice(l.indexOf("cwcall")).split(" ");
    return { at: Number(at) - t0, end: Number(at) - t0 + Number(dur), site, name, path, by, st };
  }).filter((c) => c.at < ms).sort((a, b) => a.at - b.at);
  for (const c of calls) c.depth = 1 + Math.max(0, ...calls.filter((p) => p.end <= c.at).map((p) => p.depth ?? 0));
  return { status: r.status, ms, body: body.slice(0, 120), st: r.headers.get("server-timing"),
    spread: r.headers.get("x-graft-spread"), calls };
}

function show(label, w) {
  console.log(`${label}: ${w.status} in ${w.ms} ms; depth before the commit ${Math.max(0, ...w.calls.filter((c) => c.path !== "/commit").map((c) => c.depth))}`);
  console.log(`  server-timing: ${w.st}`);
  console.log(`  spread: ${w.spread}`);
  for (const c of w.calls) console.log(`    d${c.depth} +${String(c.at).padStart(4)}..${String(c.end).padStart(4)}  s${c.site} ${c.path.padEnd(12)} ${c.name} ${c.st}`);
}

{
  const auth = "Basic " + Buffer.from(`x:${T}`).toString("base64");
  const r = await fetch(`${F}/${seed.login}/${seed.repo}.git/info/refs?service=git-upload-pack`, { headers: { authorization: auth, "x-cw-edge": "0" } });
  console.log(`edge 0 advertisement ${r.status}`);
  await r.arrayBuffer();
}
show("edge 0 setup write", await write(0, "setup"));
show("edge 0 warm write", await write(0, "warm"));
for (let e = 1; e < Number(N); e++) {
  if (RESET === "1") {
    for (const g of groups) for (const s of [0, 1, 2]) {
      await fetch(`${F}/m?site=${s}&chain=${g}&path=/reset`, { method: "POST", body: "{}" }).then((r) => r.text(), () => "");
    }
    await sleep(3000);
  }
  show(`edge ${e} first write${RESET === "1" ? " after reset" : ""}`, await write(e, `first ${e}`));
}
