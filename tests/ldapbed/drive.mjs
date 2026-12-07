// ldapbed's requests (`run.sh`): M7-WP14's instance LDAP through the edge's own wasm, against GLAuth on loopback
// (`directory.py`). Seeds, as the operator through `/_bed/identity`: the install org (account 1) with site admin
// `sadmin` (a PAT, a password), user `alice` (a password, which is not her directory one), and org `acme`. Then checks,
// in order:
//   1. before any config, alice signs in with her built-in password (200);
//   2. a user who is no site admin cannot set LDAP (403); a bad config is 422; the site admin's PUT of an LDAPS
//      config is 204, and the GET names it with `bind_password_set` and never the password;
//   3. LDAPS: `ldapnew`, a login no account holds, signs in with its directory password (200, a session) and
//      `GET /user` with that session names `ldapnew`; signing in again reaches the same account;
//   4. alice signs in with her directory password (200, her account), and her built-in password is now 401;
//   5. a wrong password, an unknown user, an empty password, a uid two entries share (`dup`), and the filter-injection
//      logins `*` and `ldapne*` each answer the same 401; `alice)(uid=*` answers 503 with no session, since GLAuth
//      fails its own search (see the check); no account `dup` or `ldapne-` exists;
//   6. `alice@corp`, a second entry whose uid normalizes to `alice`, is 403 "Another user already owns the account.";
//   7. the same sign-ins over StartTLS and plain LDAP (a config PUT each);
//   8. the directory down (a closed port): a sign-in answers 503 at once; a directory that accepts and never answers:
//      503 "did not answer in time" after 10 s (under 12); the earlier session still works, and a `graftyard admin
//      bootstrap` sign-in link still signs the site admin in (201);
//   9. back to builtin: alice's built-in password signs in again.
// No token, password or cookie is printed.
//   node tests/ldapbed/drive.mjs <front url> <bed dir>
import { createHash, pbkdf2Sync, randomBytes } from "node:crypto";
import { createServer } from "node:net";

const [F] = process.argv.slice(2);
const LP = Number(process.env.LDAP_PORT ?? 3893), LSP = Number(process.env.LDAPS_PORT ?? 3894);
const OP = { account: null, key: null };
const TRI = { name: "Tri", sites: [0, 1, 2], home: 0, generation: 1, moving_from: null, at: 1 };
const BUILTIN = "alice's built-in passphrase";
const ADMIN = 7700001, ALICE = 7700002, ACME = 7700003;
const LOGINS = { [ADMIN]: "sadmin", [ALICE]: "alice", [ACME]: "acme" };
const BASE = "dc=example,dc=com";
const SEARCH_DN = "cn=search,ou=svc,ou=users,dc=example,dc=com";

const be64 = (n) => { const b = Buffer.alloc(8); b.writeBigInt64BE(BigInt(n)); return b; };
const shard = (tag, body) => createHash("sha256").update(tag).update(body).digest().readUInt32BE(0) % 1024;
const accountShard = (id) => shard("graftyard/names/account/", be64(id));
const loginShard = (l) => shard("graftyard/names/login/", Buffer.from(l.toLowerCase()));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

let bad = 0;
const check = (ok, line) => { console.log(`${ok ? "ok  " : "FAIL"} ${line}`); if (!ok) bad++; };

async function mk(chain) {
  const r = await fetch(`${F}/mk?chain=${chain}&record=${encodeURIComponent(JSON.stringify(TRI))}`);
  const v = await r.json();
  if (v.role !== "leader") throw new Error(`mk ${chain}: ${JSON.stringify(v)}`);
}
async function commit(chain, op, ...allowed) {
  const r = await fetch(`${F}/_bed/identity`, { method: "POST", headers: { "x-bed-token": "cw-bed" },
    body: JSON.stringify({ chain, cmd: { cred: OP, op } }) });
  const v = await r.json();
  if (!v.outcome?.ok && !allowed.some((a) => JSON.stringify(v.outcome ?? {}).includes(a))) {
    throw new Error(`${chain} ${Object.keys(op)[0]}: ${JSON.stringify(v).slice(0, 300)}`);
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
  const h = createHash("sha256").update("graftyard/token/").update(secret).digest();
  return { text: `ghp_${secret}${tail.join("")}`, hash: [...h], shard: h.readUInt32BE(0) % 3072 };
}
const b64 = (b) => Buffer.from(b).toString("base64").replace(/=+$/, "");
function passwordHash(p) {
  const salt = randomBytes(16);
  return `$pbkdf2-sha256$100000$${b64(salt)}$${b64(pbkdf2Sync(p, salt, 100000, 32, "sha256"))}`;
}

// ---- seed ----
const pats = {};
await mk("ids");
await mk(`names:${accountShard(1)}`);
await commit(`names:${accountShard(1)}`, { InitPlacement: { owner: 1, record: TRI } }, "RecordExists");
await commit("authz:1", { Open: { kind: "Org", enterprise: null } }, "AlreadyOpened");
for (const a of [ADMIN, ALICE, ACME]) {
  const login = LOGINS[a], kind = a === ACME ? "Org" : "User";
  for (const c of new Set([`names:${accountShard(a)}`, `names:${loginShard(login)}`])) await mk(c);
  await commit(`names:${accountShard(a)}`, { PutAccount: { id: a, suspended: false, sessions_not_before: 0 } });
  await commit(`names:${accountShard(a)}`, { InitPlacement: { owner: a, record: TRI } }, "RecordExists");
  await commit(`names:${loginShard(login)}`, { ClaimLogin: { login, kind, account: a } });
  await commit(`names:${accountShard(a)}`, { SetAccountLogin: { account: a, login } });
  await commit(`authz:${a}`, { Open: { kind, enterprise: null } });
  if (kind === "User") {
    await commit(`identity:${a}`, { Create: { login, kind, created: Date.now() } }, "AlreadyCreated");
    await commit(`identity:${a}`, { SetPassword: { hash: passwordHash(BUILTIN) } });
    const t = token();
    await mk(`tokens:${t.shard}`).catch(() => {});
    await commit(`tokens:${t.shard}`, { Store: { hash: t.hash, kind: "Pat", account: a, scopes: 1, expires: null } });
    pats[a] = t.text;
  }
}
await commit("authz:1", { SetMember: { user: ADMIN, role: "Admin" } });

// ---- HTTP helpers ----
async function http(method, path, { body, pat, cookie, web } = {}) {
  const headers = { "user-agent": "ldapbed", accept: "application/json", "x-cw-host": "1" };
  if (pat) headers.authorization = `token ${pat}`;
  if (cookie) headers.cookie = cookie;
  if (web) headers["x-graftyard-web"] = "1";
  if (body !== undefined) headers["content-type"] = "application/json";
  const r = await fetch(`${F}${path}`, { method, headers, redirect: "manual",
    body: body === undefined ? undefined : JSON.stringify(body) });
  const text = await r.text();
  let json = null;
  try { json = JSON.parse(text); } catch {}
  return { status: r.status, json, text, cookies: r.headers.getSetCookie?.() ?? [] };
}
const sessionOf = (r) => r.cookies.map((c) => c.split(";")[0]).find((c) => c.startsWith("__Host-gy_session="));
const whoami = (cookie) => http("GET", "/api/v3/user", { cookie, web: true });
const signIn = (login, password) => http("POST", "/_t/ui/login/session", { body: { login, password }, web: true });
const say = (r) => `${r.status} ${r.json?.message ?? ""}`.trim();
const setAuth = (body) => http("PUT", "/api/graftyard/v1/admin/instance-auth", { pat: pats[ADMIN], body });
const ldap = (encryption, port, extra = {}) => ({ type: "ldap", host: encryption === "plain" ? "127.0.0.1" : "localhost",
  port, encryption, bind_dn: SEARCH_DN, bind_password: "search pass", bases: [BASE], uid_attr: "uid", ...extra });
/// An edge may read the install's Authz up to READ_CACHE (10 s) old (F220): wait until `ok` holds for a sign-in.
async function until(login, password, ok) {
  let r;
  for (let i = 0; i < 15; i++) { r = await signIn(login, password); if (ok(r)) break; await sleep(1000); }
  return r;
}

// ---- 1. before any config ----
const pre = await signIn("alice", BUILTIN);
check(pre.status === 200 && sessionOf(pre), `alice's built-in password before LDAP: ${say(pre)}`);

// ---- 2. the config ----
const byUser = await http("PUT", "/api/graftyard/v1/admin/instance-auth", { pat: pats[ALICE], body: ldap("ldaps", LSP) });
check(byUser.status === 403, `PUT instance-auth (ldap) as a user who is no site admin: ${say(byUser)}`);
for (const [what, b] of [["no bases", ldap("ldaps", LSP, { bases: [] })], ["encryption tls", ldap("tls", LSP)],
  ["host with a path", ldap("ldaps", LSP, { host: "a/b" })], ["port 0", ldap("ldaps", 0)]]) {
  const r = await setAuth(b);
  check(r.status === 422, `PUT instance-auth with ${what}: ${say(r)}`);
}
const put = await setAuth(ldap("ldaps", LSP));
check(put.status === 204, `PUT instance-auth (ldaps) as the site admin: ${say(put)}`);
const got = await http("GET", "/api/graftyard/v1/admin/instance-auth", { pat: pats[ADMIN] });
check(got.status === 200 && got.json?.type === "ldap" && got.json?.encryption === "ldaps" && got.json?.port === LSP
  && got.json?.bind_password_set === true && !got.text.includes("search pass") && got.json?.bases?.[0] === BASE,
  `GET instance-auth: ${got.status} type ${got.json?.type} ${got.json?.encryption}:${got.json?.port}, password set ${got.json?.bind_password_set}, never shown ${!got.text.includes("search pass")}`);

// ---- 3. a first sign-in creates the account ----
const nobody = await http("GET", "/api/v3/users/ldapnew", { pat: pats[ADMIN] });
const first = await until("ldapnew", "ldapnew's pass", (r) => r.status === 200);
const fw = await whoami(sessionOf(first));
check(nobody.status === 404 && first.status === 200 && sessionOf(first) && first.json?.login === "ldapnew",
  `LDAPS: ldapnew's first sign-in (no account before: ${nobody.status}): ${say(first)}, session ${Boolean(sessionOf(first))}`);
check(fw.status === 200 && fw.json?.login === "ldapnew", `GET /user with that session: ${fw.status} ${fw.json?.login}`);
const again = await signIn("ldapnew", "ldapnew's pass");
const aw = await whoami(sessionOf(again));
check(again.status === 200 && aw.json?.id === fw.json?.id, `ldapnew again: ${say(again)}, the same account ${aw.json?.id === fw.json?.id}`);

// ---- 4. an existing user ----
const al = await signIn("alice", "alice's directory pass");
const alw = await whoami(sessionOf(al));
check(al.status === 200 && alw.json?.id === ALICE, `alice by her directory password: ${say(al)}, session names ${alw.json?.login}`);
const oldpw = await signIn("alice", BUILTIN);
check(oldpw.status === 401 && !sessionOf(oldpw), `alice's built-in password under LDAP: ${say(oldpw)}`);

// ---- 5. the same 401 for every user-side failure ----
const same = "Incorrect username or password.";
for (const [what, login, pw] of [["a wrong password", "alice", "nope"], ["an unknown user", "nobody", "x"],
  ["an empty password", "alice", ""], ["a uid two entries share", "dup", "dup pass"], ["login *", "*", "x"],
  ["login ldapne*", "ldapne*", "ldapnew's pass"]]) {
  const r = await signIn(login, pw);
  check(r.status === 401 && r.json?.message === same && !sessionOf(r), `${what}: ${say(r)}`);
}
// GLAuth 2.5.5 turns the BER filter back into the string `(uid=alice)(uid=*)` unescaped and fails to parse it
// (operationsError, as for ldap3's escaped filter), so this login is the directory's error: 503, no session.
const inj = await signIn("alice)(uid=*", "alice's directory pass");
check(inj.status === 503 && !sessionOf(inj), `login alice)(uid=*: ${say(inj)}, session ${Boolean(sessionOf(inj))}`);
for (const login of ["dup", "ldapne-"]) {
  const r = await http("GET", `/api/v3/users/${login}`, { pat: pats[ADMIN] });
  check(r.status === 404, `no account ${login} after: ${r.status}`);
}

// ---- 6. a second DN for a held login ----
const corp = await signIn("alice@corp", "corp pass");
check(corp.status === 403 && corp.json?.message === "Another user already owns the account." && !sessionOf(corp),
  `alice@corp, another entry whose uid makes the login alice: ${say(corp)}`);

// ---- 7. StartTLS and plain ----
for (const [enc, port] of [["starttls", LP], ["plain", LP]]) {
  const p = await setAuth(ldap(enc, port));
  const r = await until("ldapnew", "ldapnew's pass", (x) => x.status === 200);
  const w = await whoami(sessionOf(r));
  const wrong = await signIn("ldapnew", "nope");
  check(p.status === 204 && r.status === 200 && w.json?.id === fw.json?.id && wrong.status === 401,
    `${enc}: PUT ${p.status}, ldapnew ${say(r)} (same account ${w.json?.id === fw.json?.id}), a wrong password ${wrong.status}`);
}

// ---- 8. the directory down ----
const down = await setAuth(ldap("ldaps", 1));
let r8, ms;
for (let i = 0; i < 15; i++) {
  const t = Date.now(); r8 = await signIn("ldapnew", "ldapnew's pass"); ms = Date.now() - t;
  if (r8.status !== 200) break;
  await sleep(1000);
}
check(down.status === 204 && r8.status === 503 && ms < 12000 && !sessionOf(r8), `the directory down: ${say(r8)} in ${ms} ms`);
// A directory that accepts the connection and never answers: the edge gives up at LDAP_WITHIN_S (10 s).
const held = [];
const mute = createServer((s) => held.push(s));
await new Promise((r) => mute.listen(0, "127.0.0.1", r));
const slow = await setAuth(ldap("plain", mute.address().port));
let r8b, ms8b;
for (let i = 0; i < 15; i++) {
  const t = Date.now(); r8b = await signIn("ldapnew", "ldapnew's pass"); ms8b = Date.now() - t;
  if (r8b.status !== 503 || ms8b > 5000) break;
  await sleep(1000);
}
held.forEach((s) => s.destroy()); mute.close();
check(slow.status === 204 && r8b.status === 503 && ms8b >= 9500 && ms8b < 12000 && /in time/.test(r8b.json?.message ?? ""),
  `a directory that never answers: ${say(r8b)} in ${ms8b} ms`);
const kept = await whoami(sessionOf(first));
check(kept.status === 200 && kept.json?.login === "ldapnew", `ldapnew's earlier session with the directory down: ${kept.status}`);
const link = randomBytes(24).toString("base64url");
const lh = createHash("sha256").update("graftyard/code/").update(link).digest();
const lshard = lh.readUInt32BE(0) % 3072;
await mk(`tokens:${lshard}`).catch(() => {});
await commit(`tokens:${lshard}`, { PutCode: { hash: [...lh], kind: "SignInLink", client: null, scopes: 0, account: ADMIN } });
const boot = await http("POST", "/login/oauth/link", { body: { link, install: "1" } });
check(boot.status === 201 && boot.json?.account === ADMIN, `the bootstrap link with the directory down: ${boot.status}`);

// ---- 9. back to builtin ----
const back = await setAuth({ type: "builtin" });
const bi = await until("alice", BUILTIN, (r) => r.status === 200);
check(back.status === 204 && bi.status === 200, `builtin again: PUT ${back.status}, alice's built-in password ${say(bi)}`);

console.log(`${bad} unexpected answers`);
process.exit(bad ? 1 : 0);
