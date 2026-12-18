// M8-WP2 step 4's fork row on graft-m2b (tests/m8/wp2/step4.sh's edge day first: Authz 0x12.25 and repository 32.62
// enabled), for F324 and F332. Drives the test-faults edge as the m2b owner (`tokens.txt` line 1); token values stay in
// files and are never printed. One JSON line per check; exits 1 when any check fails.
//
//   GRAFT_EDGE=... STEP4_NAME=s4 node tests/m8/wp2/forkrow.mjs
//
// 1. A public root `m2b/<name>` with one commit on `main`.
// 2. Fork A, `<name>a`, created with `x-graft-kill: after_fork`: the edge stops after the commit point, so only the
//    site's `Audit` consumer finishes it, after FINISH_AFTER (60 s) and a batch. Within one second of its 202: a
//    `PATCH` (404 expected: F324's write in the pending window), the first `GET` (200, `fork: true`, `parent` the root:
//    F324), and `git ls-remote` of the fork (F332: its first read keys by the root's network). Then the `GET` is read
//    every 2 s until the fork has a branch and `created_at`, each read's `fork` and `parent` kept; then a `PATCH`
//    (200 expected).
// 3. Fork B, `<name>b`, created the ordinary way (the edge's in-band finish): `git ls-remote` within one second of its
//    202, and every `GET` every second until it has a branch, each read's `fork` and `parent` kept (F324's case: the
//    first read that finds it ready).
// 4. The install's running shard containers: only `git#S#net:<root>` may run (F332), none named for a fork's own id.
import { execFileSync } from "node:child_process";
import { setDefaultResultOrder } from "node:dns";
import { mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";

setDefaultResultOrder("ipv4first");
const EDGE = process.env.GRAFT_EDGE;
if (!EDGE) throw new Error("usage: GRAFT_EDGE=.. node forkrow.mjs");
const M = `${process.env.HOME}/.graft-m2b`;
const TOKEN = readFileSync(`${M}/tokens.txt`, "utf8").split("\n")[0].split(" ")[0];
const OWNER = "m2b", NAME = process.env.STEP4_NAME ?? "s4", FA = `${NAME}a`, FB = `${NAME}b`;
const R = `${OWNER}/${NAME}`;
const work = `${process.env.HOME}/.graft-step4/work-${NAME}`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const t0 = Date.now();
const out = (o) => console.log(JSON.stringify({ at: new Date().toISOString(), ...o }));
let bad = 0;
const check = (ok, line, o = {}) => { out({ check: ok ? "ok" : "FAIL", line, ...o }); if (!ok) bad++; };

async function api(method, path, body, hdr = {}) {
  const r = await fetch(`${EDGE}/api/v3${path}`, {
    method, signal: AbortSignal.timeout(120_000),
    headers: { accept: "application/vnd.github+json", authorization: `token ${TOKEN}`, "user-agent": "graftyard-step4/1",
      ...(body ? { "content-type": "application/json" } : {}), ...hdr },
    body: body ? JSON.stringify(body) : undefined,
  });
  const text = await r.text();
  let json = null;
  try { json = JSON.parse(text); } catch {}
  return { status: r.status, json, text: text.slice(0, 300), at: Date.now() };
}
const remote = (name) => {
  const u = new URL(`${EDGE}/${OWNER}/${name}.git`);
  u.username = "x"; u.password = TOKEN;
  return u.toString();
};
const git = (...a) => execFileSync("git", ["-C", work, ...a], { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"], timeout: 300_000 });
// `git ls-remote` of a repository: the advertisement's refs, or the first fatal line.
function lsRemote(name) {
  const at = Date.now();
  try {
    const refs = git("ls-remote", remote(name)).trim().split("\n").filter(Boolean).map((l) => l.split("\t")[1]);
    return { ok: true, refs, ms: Date.now() - at };
  } catch (e) {
    return { ok: false, err: String(e.stderr ?? e).split("\n").find((l) => /fatal|error/.test(l))?.slice(0, 200), ms: Date.now() - at };
  }
}
const forkFields = (r) => ({ status: r.status, fork: r.json?.fork, parent: r.json?.parent?.full_name ?? null,
  created_at: r.json?.created_at ?? null, msAfter202: null });

// 1. The root.
let root = await api("GET", `/repos/${R}`);
if (root.status === 404) root = await api("POST", "/user/repos", { name: NAME, private: false });
if (!root.json?.id) throw new Error(`root ${root.status} ${root.text}`);
const rootId = root.json.id;
rmSync(work, { recursive: true, force: true });
mkdirSync(work, { recursive: true });
execFileSync("git", ["init", "-q", "-b", "main", work]);
git("config", "user.email", "step4@m2b.example"); git("config", "user.name", "step4");
writeFileSync(`${work}/README`, "M8-WP2 step 4\n");
git("add", "README"); git("commit", "-qm", "main");
const tip = git("rev-parse", "HEAD").trim();
try { git("push", "-q", remote(NAME), "main"); } catch (e) { throw new Error(`root push: ${String(e.stderr ?? e).slice(0, 300)}`); }
out({ step: "root", repo: R, id: rootId, tip, ms: Date.now() - t0 });

// 2. Fork A, pending until the Audit consumer finishes it.
const a = await api("POST", `/repos/${R}/forks`, { name: FA }, { "x-graft-kill": "after_fork" });
check(a.status === 202 && a.json?.fork === true, `POST ${R}/forks name ${FA} (killed after the commit point)`, { status: a.status, id: a.json?.id });
const aPatch = await api("PATCH", `/repos/${OWNER}/${FA}`, { description: "early" });
const aGet = await api("GET", `/repos/${OWNER}/${FA}`);
const aLs = lsRemote(FA);
const aMs = { patch: aPatch.at - a.at, get: aGet.at - a.at, lsRemote: Date.now() - a.at };
check(aPatch.status === 404, "F324: a PATCH in the pending window is refused", { status: aPatch.status, msAfter202: aMs.patch });
check(aGet.status === 200 && aGet.json?.fork === true && aGet.json?.parent?.full_name === R,
  "F324: the pending fork's first GET reads fork: true with its parent", { ...forkFields(aGet), msAfter202: aMs.get });
out({ step: "fork A first read", lsRemote: aLs, msAfter202: aMs.lsRemote });
const aReads = [];
let aDone = null;
for (let i = 0; i < 150 && !aDone; i++) {
  await sleep(2000);
  const g = await api("GET", `/repos/${OWNER}/${FA}`);
  const b = await api("GET", `/repos/${OWNER}/${FA}/branches`);
  const row = { ...forkFields(g), msAfter202: g.at - a.at, branches: Array.isArray(b.json) ? b.json.length : b.status };
  aReads.push(row);
  if (g.status === 200 && row.created_at && !row.created_at.startsWith("1970") && row.branches > 0) aDone = row;
}
check(!!aDone, "fork A finished by the Audit consumer (created_at set, a branch)", { last: aReads.at(-1), reads: aReads.length });
check(aReads.every((r) => r.status === 200 && r.fork === true && r.parent === R),
  "F324: every GET of fork A from its 202 to its finish reads fork: true with its parent",
  { wrong: aReads.filter((r) => !(r.status === 200 && r.fork === true && r.parent === R)).slice(0, 5) });
const aAfter = await api("PATCH", `/repos/${OWNER}/${FA}`, { description: "after" });
check(aAfter.status === 200 && aAfter.json?.description === "after", "fork A takes a PATCH once finished", { status: aAfter.status });

// 3. Fork B, the edge's in-band finish.
const b = await api("POST", `/repos/${R}/forks`, { name: FB });
check(b.status === 202 && b.json?.fork === true, `POST ${R}/forks name ${FB}`, { status: b.status, id: b.json?.id });
const bLs = lsRemote(FB);
out({ step: "fork B first read", lsRemote: bLs, msAfter202: Date.now() - b.at });
const bReads = [];
let bReady = null;
for (let i = 0; i < 120 && !bReady; i++) {
  const g = await api("GET", `/repos/${OWNER}/${FB}`);
  const br = await api("GET", `/repos/${OWNER}/${FB}/branches`);
  const row = { ...forkFields(g), msAfter202: g.at - b.at, branches: Array.isArray(br.json) ? br.json.length : br.status };
  bReads.push(row);
  if (g.status === 200 && row.branches > 0) bReady = row;
  else await sleep(1000);
}
check(!!bReady && bReady.fork === true && bReady.parent === R,
  "F324: fork B's first GET that finds it ready (200 and a branch) reads fork: true with its parent", { ready: bReady, reads: bReads.length });
check(bReads.every((r) => r.status !== 200 || (r.fork === true && r.parent === R)),
  "F324: no 200 GET of fork B reads fork: false or no parent",
  { wrong: bReads.filter((r) => r.status === 200 && !(r.fork === true && r.parent === R)).slice(0, 5) });
const bLs2 = lsRemote(FB);
check(bLs2.ok && bLs2.refs.includes("refs/heads/main"), "fork B's main is readable once ready", { lsRemote: bLs2 });

// 4. The shard containers: only the root's network.
await sleep(5000);
const acct = process.env.CLOUDFLARE_ACCOUNT_ID;
const cf = async (p) => (await (await fetch(`https://api.cloudflare.com/client/v4/accounts/${acct}/containers/${p}`, {
  headers: { authorization: `Bearer ${process.env.CLOUDFLARE_API_TOKEN}` }, signal: AbortSignal.timeout(60_000) })).json()).result;
const running = [];
for (const app of await cf("applications")) {
  if (!/^graft-m2b-site-.-gitshard$/.test(app.name)) continue;
  const r = await cf(`applications/${app.id}/instances?per_page=1000`);
  for (const i of r.instances ?? r ?? []) if (i.status?.state === "running") running.push(i.name);
}
const ids = { root: rootId, forkA: a.json?.id, forkB: b.json?.id };
const strays = running.filter((n) => [ids.forkA, ids.forkB].some((f) => f && n.endsWith(`#net:${f}`)));
check(strays.length === 0 && running.some((n) => n.endsWith(`#net:${rootId}`)),
  "F332: the running shards are the root network's, none named for a fork's own id", { running, ids });
writeFileSync(`${process.env.HOME}/.graft-step4/forkrow-${NAME}.json`, JSON.stringify({ ids, aReads, bReads, running }, null, 1));
out({ step: "done", failed: bad, ms: Date.now() - t0 });
process.exit(bad ? 1 : 0);
