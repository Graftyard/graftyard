// The BF-62 load's users (`cal.mjs`): N accounts, each with a PAT, made through a test-faults edge's `/_bed/identity` as
// the operator in the same steps as tests/m7/wp4/seed.mjs makes `m7w`, then each invited to the repository as a `push`
// collaborator by its owner and accepting (tests/m7/hosted/bf80.mjs's steps), so each user writes as its own actor. A
// sample of about 20 is then checked for `write`, one at a time
// and no actor passes DEMOTE_PER_MIN. Resumable: a user already in <out>/users.json is skipped, and an invitation
// already accepted answers 204 on the next `PUT`. Writes <out>/users.json (0600): [{login, id, token}]; never prints a
// token.
//   node tests/m7/wp4/load/users.mjs <edge> <bed token file> <out dir> <owner/repo> <owner PAT file> <N> [first id]
import { createHash, randomBytes } from "node:crypto";
import { existsSync, readFileSync, writeFileSync } from "node:fs";

const [EDGE, BEDFILE, OUT, REPO, PATFILE, N, FIRST] = process.argv.slice(2);
const BED = readFileSync(BEDFILE, "utf8").trim(), OWNER_PAT = readFileSync(PATFILE, "utf8").trim();
const OP = { account: null, key: null };
const TRI = { name: "Tri", sites: [0, 1, 2], home: 0, generation: 1, moving_from: null, at: 1 };
const FIRST_ID = Number(FIRST ?? 7410001), PAR = Number(process.env.PAR ?? 8);
const FILE = `${OUT}/users.json`;

const be64 = (n) => { const b = Buffer.alloc(8); b.writeBigInt64BE(BigInt(n)); return b; };
const shard = (tag, body) => createHash("sha256").update(tag).update(body).digest().readUInt32BE(0) % 1024;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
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
async function commit(chain, op, ...allowed) {
  for (let i = 0; ; i++) {
    let v = null, why;
    try {
      const r = await fetch(`${EDGE}/_bed/identity`, { method: "POST", headers: { "x-bed-token": BED },
        body: JSON.stringify({ chain, create: /^(names|tokens):/.test(chain), cmd: { cred: OP, op } }), signal: AbortSignal.timeout(120_000) });
      const t = await r.text();
      try { v = JSON.parse(t); } catch { v = null; }
      why = v?.outcome?.refused?.err ?? `${r.status} ${t.slice(0, 200)}`;
    } catch (e) { why = String(e).slice(0, 200); }
    // A new `names` or `tokens` group can answer 500 "0 of 3 joined" (`claim unanswered`) while its bootstrap claim is
    // slow; a later request builds it (F158). The F334 P2 calibration row's second start stopped on tokens:800 after
    // five tries over about 45 s, so a missing outcome is tried for about 3 minutes.
    if (!v?.outcome && i < 10) { await sleep(Math.min(2000 * (i + 1), 20_000)); continue; }
    if (!v?.outcome?.ok && !allowed.some((a) => String(why).startsWith(a))) throw new Error(`${chain} ${Object.keys(op)[0]}: ${why}`);
    return v.outcome;
  }
}
async function api(method, path, tok, body) {
  for (let i = 0; ; i++) {
    try {
      const r = await fetch(`${EDGE}/api/v3${path}`, { method, headers: { authorization: `token ${tok}`, accept: "application/vnd.github+json",
        "content-type": "application/json", "user-agent": "graftyard-bf62cal" }, body: body && JSON.stringify(body), signal: AbortSignal.timeout(120_000) });
      const t = await r.text();
      // A shed read answers 503 with `Retry-After` (`api::read_failed`): waited out for up to about 4 minutes, since
      // graft-m7cal's first seed stopped on one at 24 joins at once (`tests/m7/results/m7-wp4-bf62.md`, "Calibration row").
      if ((r.status >= 500 || r.status === 429) && i < 16) { await sleep(1000 * Math.max(Number(r.headers.get("retry-after")) || 0, Math.min(2 * (i + 1), 20))); continue; }
      let b; try { b = t ? JSON.parse(t) : null; } catch { b = t.slice(0, 200); }
      return { status: r.status, body: b };
    } catch (e) { if (i >= 16) throw e; await sleep(1000 * Math.min(2 * (i + 1), 20)); }
  }
}

/** One account and its PAT, as seed.mjs makes `m7w`. */
async function make(id, login) {
  const acct = `names:${shard("graftyard/names/account/", be64(id))}`;
  await commit(acct, { PutAccount: { id, suspended: false, sessions_not_before: 0 } });
  await commit(acct, { InitPlacement: { owner: id, record: TRI } }, "RecordExists");
  await commit(`names:${shard("graftyard/names/login/", Buffer.from(login))}`, { ClaimLogin: { login, kind: "User", account: id } }, "Taken");
  await commit(acct, { SetAccountLogin: { account: id, login } });
  await commit(`authz:${id}`, { Open: { kind: "User", enterprise: null } }, "AlreadyOpened");
  await commit(`identity:${id}`, { Create: { login, kind: "User", created: Date.now() } }, "AlreadyCreated");
  const text = token();
  const h = createHash("sha256").update("graftyard/token/").update(text.slice(4, 34)).digest();
  await commit(`tokens:${h.readUInt32BE(0) % 3072}`, { Store: { hash: [...h], kind: "Pat", account: id, scopes: 1, expires: null } });
  await commit(`identity:${id}`, { AddCredential: { credential: { Token: { hash: [...h], kind: "Pat" } }, title: "bf62 load PAT" } });
  return text;
}

/** `login` invited as a `push` collaborator by the owner, and its invitation accepted. */
async function join(login, tok) {
  const put = await api("PUT", `/repos/${REPO}/collaborators/${login}`, OWNER_PAT, { permission: "push" });
  if (put.status !== 204 && put.status !== 201) throw new Error(`invite ${login}: ${put.status} ${JSON.stringify(put.body).slice(0, 200)}`);
  const l = await api("GET", `/user/repository_invitations?repo=${REPO}`, tok);
  for (const inv of Array.isArray(l.body) ? l.body : []) {
    const a = await api("PATCH", `/user/repository_invitations/${inv.id}?repo=${REPO}`, tok);
    if (a.status !== 204) throw new Error(`${login} accepts ${inv.id}: ${a.status} ${JSON.stringify(a.body).slice(0, 200)}`);
  }
}

/** After the joins, one at a time: each of `sample` users reads `write` on the repository. */
async function check(sample) {
  for (const u of sample) {
    const p = await api("GET", `/repos/${REPO}/collaborators/${u.login}/permission`, OWNER_PAT);
    if (p.body?.permission !== "write") throw new Error(`${u.login}: permission ${p.status} ${JSON.stringify(p.body).slice(0, 120)}`);
  }
}

const users = existsSync(FILE) ? JSON.parse(readFileSync(FILE, "utf8")) : [];
const save = () => writeFileSync(FILE, JSON.stringify(users), { mode: 0o600 });
const todo = Array.from({ length: Number(N) }, (_, k) => ({ id: FIRST_ID + k, login: `cal-u${k}` })).filter((u) => !users.some((x) => x.id === u.id && x.joined));
const t0 = Date.now();
let next = 0, done = 0;
await Promise.all(Array.from({ length: PAR }, async () => {
  while (next < todo.length) {
    const u = todo[next++];
    let have = users.find((x) => x.id === u.id);
    if (!have) { have = { ...u, token: await make(u.id, u.login), joined: false }; users.push(have); save(); }
    await join(have.login, have.token);
    have.joined = true; save();
    if (++done % 25 === 0) console.log(`${done} of ${todo.length} users in ${((Date.now() - t0) / 1000).toFixed(0)} s`);
  }
}));
const joined = users.filter((u) => u.joined);
await check(joined.filter((_, k) => k % Math.max(1, Math.floor(joined.length / 20)) === 0));
console.log(`users: ${users.filter((u) => u.joined).length} joined ${REPO} (${((Date.now() - t0) / 1000).toFixed(0)} s)`);
