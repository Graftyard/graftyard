// samlbed's requests (`run.sh`): M7-WP14's instance SAML through the edge's own wasm, as a browser and an IdP send
// them. Seeds, as the operator through `/_bed/identity`: the install org (account 1) with site admin `sadmin` (Admin,
// a PAT), user `alice` (a password), and org `acme`. The IdP is `sign.py`: gen.py's responses signed with the corpus's
// TEST-ONLY key. Then checks, in order:
//   1. before any config, `GET /sso` is 404;
//   2. the site admin's PUT of the SAML config (certificate = idp-cert.pem) is 2xx, and the GET names type saml and
//      the certificate's SHA-256;
//   3. `GET /saml/metadata` is 200 with the entity ID and the ACS;
//   4. `GET /sso` is 302 to the sso_url with SAMLRequest and RelayState, the cookie names the RelayState, and the
//      inflated AuthnRequest's ID is `_`+sha256hex("graftyard/saml/request\0"+relay) with this ACS;
//   5. JIT: a response for `samluser`, a login no account holds, signs up and signs in (200, a session cookie) and
//      `GET /user` with that cookie names `samluser`;
//   6. the same response with the same cookie again is refused (401, already used), no session;
//   7. another NameID whose login is also `samluser` is 403 "Another user already owns the account.";
//   8. `alice`, an existing user, signs in by SAML (200, a session for alice);
//   9. a login an org holds (`acme`) is 403;
//  10. a response whose NameID was edited after signing is refused (401), no session;
//  11. an unsolicited response (no cookie) gets a new AuthnRequest (302 to the IdP), no session;
//  12. a session whose SessionNotOnOrAfter is a few seconds ahead works until then and its cookie is refused after;
//  13. a login that would be `saml` or `sso` is refused (403) and no account holds it after.
// No token or cookie is printed.
//   node tests/samlbed/drive.mjs <front url> <bed dir>
import { execFileSync } from "node:child_process";
import { createHash, pbkdf2Sync, randomBytes } from "node:crypto";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { inflateRawSync } from "node:zlib";

const [F] = process.argv.slice(2);
const here = dirname(fileURLToPath(import.meta.url));
const SAMLDIR = join(here, "../../crates/identity/tests/saml");
const PY = process.env.SAML_PY ?? "/tmp/samlvenv/bin/python";
const HOST = "cw.example", ENTITY = `https://${HOST}`, ACS = `https://${HOST}/saml/consume`;
const SSO_URL = "https://idp.example/app/sso?tenant=bed", ISSUER = "https://idp.example/saml";
const OP = { account: null, key: null };
const TRI = { name: "Tri", sites: [0, 1, 2], home: 0, generation: 1, moving_from: null, at: 1 };
const PASSWORD = "alice's long passphrase";
const ADMIN = 7600001, ALICE = 7600002, ACME = 7600003;
const LOGINS = { [ADMIN]: "sadmin", [ALICE]: "alice", [ACME]: "acme" };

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
    await commit(`identity:${a}`, { SetPassword: { hash: passwordHash(PASSWORD) } });
    const t = token();
    await mk(`tokens:${t.shard}`).catch(() => {});
    await commit(`tokens:${t.shard}`, { Store: { hash: t.hash, kind: "Pat", account: a, scopes: 1, expires: null } });
    pats[a] = t.text;
  }
}
// A site admin: an admin of the install's own org.
await commit("authz:1", { SetMember: { user: ADMIN, role: "Admin" } });

// ---- HTTP helpers ----
async function http(method, path, { body, pat, cookie, web, form } = {}) {
  // On the install's host name, as a browser names it (signinbed's front does the same).
  const headers = { "user-agent": "samlbed", accept: "application/json", "x-cw-host": "1" };
  if (pat) headers.authorization = `token ${pat}`;
  if (cookie) headers.cookie = cookie;
  if (web) headers["x-graftyard-web"] = "1";
  if (body !== undefined) headers["content-type"] = form ? "application/x-www-form-urlencoded" : "application/json";
  const r = await fetch(`${F}${path}`, { method, headers, redirect: "manual",
    body: body === undefined ? undefined : form ? new URLSearchParams(body).toString() : JSON.stringify(body) });
  const text = await r.text();
  let json = null;
  try { json = JSON.parse(text); } catch {}
  return { status: r.status, json, text, location: r.headers.get("location"), cookies: r.headers.getSetCookie?.() ?? [] };
}
const sessionOf = (r) => r.cookies.map((c) => c.split(";")[0]).find((c) => c.startsWith("__Host-gy_session="));
const requestId = (relay) => "_" + createHash("sha256").update(`graftyard/saml/request\0${relay}`).digest("hex");
const whoami = (cookie) => http("GET", "/api/v3/user", { cookie, web: true });

/// `GET /sso`: the redirect, its RelayState, the cookie that names it, and the inflated AuthnRequest.
async function sso() {
  const r = await http("GET", "/sso");
  const to = new URL(r.location ?? "http://none/");
  const relay = to.searchParams.get("RelayState");
  const set = r.cookies.find((c) => c.startsWith("graftyard_saml="));
  const cookie = set?.split(";")[0];
  let xml = "";
  try { xml = inflateRawSync(Buffer.from(to.searchParams.get("SAMLRequest") ?? "", "base64")).toString(); } catch {}
  return { r, to, relay, cookie, set, xml, id: xml.match(/ ID="([^"]+)"/)?.[1] };
}
/// A response the IdP signs for `name_id` (and `username` in the configured attribute) answering `irt`.
function signed(name_id, username, irt, extra = {}) {
  const o = { name_id, attrs: username ? [["username", username]] : [], irt, host: HOST, issuer: ISSUER, ...extra };
  return execFileSync(PY, [join(here, "sign.py"), JSON.stringify(o)], { encoding: "utf8" }).trim();
}
const consume = (response, relay, cookie) =>
  http("POST", "/saml/consume", { body: { SAMLResponse: response, RelayState: relay }, form: true, cookie });
/// A fresh `/sso`, then the IdP's response for it posted back with its cookie.
async function signInAs(name_id, username, extra) {
  const s = await sso();
  const response = signed(name_id, username, requestId(s.relay), extra);
  const r = await consume(response, s.relay, s.cookie);
  return { s, response, r, cookie: sessionOf(r) };
}
const say = (r) => `${r.status} ${r.json?.message ?? ""}`.trim();

// ---- 1. before any config ----
const pre = await http("GET", "/sso");
check(pre.status === 404, `GET /sso before config: ${say(pre)}`);

// ---- 2. the site admin's config ----
const cert = readFileSync(join(SAMLDIR, "idp-cert.pem"), "utf8");
const fp = readFileSync(join(SAMLDIR, "idp-cert.sha256"), "utf8").trim();
const config = { type: "saml", sso_url: SSO_URL, issuer: ISSUER, certificate: cert, username_attribute: "username" };
const byUser = await http("PUT", "/api/graftyard/v1/admin/instance-auth", { pat: pats[ALICE], body: config });
check(byUser.status === 403, `PUT instance-auth as a user who is no site admin: ${say(byUser)}`);
const put = await http("PUT", "/api/graftyard/v1/admin/instance-auth", { pat: pats[ADMIN], body: config });
check(put.status >= 200 && put.status < 300, `PUT instance-auth (saml) as the site admin: ${say(put)}`);
const got = await http("GET", "/api/graftyard/v1/admin/instance-auth", { pat: pats[ADMIN] });
check(got.status === 200 && got.json?.type === "saml" && got.json?.certificate_sha256 === fp && got.json?.sso_url === SSO_URL
  && got.json?.issuer === ISSUER && !("certificate" in (got.json ?? {})),
  `GET instance-auth: ${got.status} type ${got.json?.type}, fingerprint matches idp-cert.sha256 ${got.json?.certificate_sha256 === fp}`);

// ---- 3. metadata ----
// An edge may read the install's Authz up to READ_CACHE old (F220), so the config may take that long to show.
let md;
for (let i = 0; i < 15; i++) { md = await http("GET", "/saml/metadata"); if (md.status !== 404) break; await sleep(1000); }
check(md.status === 200 && md.text.includes(`entityID="${ENTITY}"`) && md.text.includes(`Location="${ACS}"`),
  `GET /saml/metadata: ${md.status}, entity ${md.text.includes(`entityID="${ENTITY}"`)}, ACS ${md.text.includes(`Location="${ACS}"`)}`);

// ---- 4. the AuthnRequest ----
const s4 = await sso();
check(s4.r.status === 302 && `${s4.to.origin}${s4.to.pathname}` === "https://idp.example/app/sso"
  && s4.to.searchParams.get("tenant") === "bed" && s4.relay && s4.to.searchParams.get("SAMLRequest"),
  `GET /sso: ${s4.r.status} to ${s4.to.origin}${s4.to.pathname} with SAMLRequest and RelayState`);
check(s4.cookie === `graftyard_saml=${s4.relay}` && /Path=\/saml\/consume/.test(s4.set) && /HttpOnly/.test(s4.set)
  && /Secure/.test(s4.set) && /SameSite=None/.test(s4.set), `the RelayState cookie: ${s4.set?.replace(/=[0-9a-f]+;/, "=…;")}`);
check(s4.id === requestId(s4.relay) && s4.xml.includes(`AssertionConsumerServiceURL="${ACS}"`)
  && s4.xml.includes(`<saml:Issuer>${ENTITY}</saml:Issuer>`),
  `inflated AuthnRequest: ID = _sha256(relay) ${s4.id === requestId(s4.relay)}, ACS ${s4.xml.includes(`AssertionConsumerServiceURL="${ACS}"`)}`);

// ---- 5. JIT ----
const nobody = await http("GET", "/api/v3/users/samluser", { pat: pats[ADMIN] });
const j = await signInAs("samluser@idp.example", "samluser");
const jw = await whoami(j.cookie);
check(nobody.status === 404 && j.r.status === 200 && j.cookie, `JIT sign-in of samluser (no account before: ${nobody.status}): ${say(j.r)}, session ${Boolean(j.cookie)}`);
check(jw.status === 200 && jw.json?.login === "samluser", `GET /user with that session: ${jw.status} ${jw.json?.login}`);

// ---- 6. replay ----
const replay = await consume(j.response, j.s.relay, j.s.cookie);
check(replay.status === 401 && /already used/.test(replay.json?.message ?? "") && !sessionOf(replay),
  `the same response and cookie again: ${say(replay)}, session ${Boolean(sessionOf(replay))}`);

// ---- 7. a second subject for the same login ----
const other = await signInAs("samluser@other.example", "samluser");
check(other.r.status === 403 && other.r.json?.message === "Another user already owns the account." && !other.cookie,
  `another NameID mapping to samluser: ${say(other.r)}`);

// ---- 8. an existing user ----
const a = await signInAs("alice@idp.example", "alice");
const aw = await whoami(a.cookie);
check(a.r.status === 200 && a.cookie && aw.json?.login === "alice" && aw.json?.id === ALICE,
  `existing user alice by SAML: ${say(a.r)}, session names ${aw.json?.login}`);

// ---- 9. an org's login ----
const org = await signInAs("acme@idp.example", "acme");
check(org.r.status === 403 && !org.cookie, `a login org acme holds: ${say(org.r)}`);

// ---- 10. tampered ----
const s10 = await sso();
const good = Buffer.from(signed("alice@idp.example", null, requestId(s10.relay)), "base64").toString();
const evil = good.replace(">alice@idp.example<", ">sadmin@idp.example<");
const t10 = await consume(Buffer.from(evil).toString("base64"), s10.relay, s10.cookie);
check(evil !== good && t10.status >= 400 && t10.status < 500 && !sessionOf(t10), `NameID edited after signing: ${say(t10)}, session ${Boolean(sessionOf(t10))}`);

// ---- 11. unsolicited ----
const s11 = await sso();
const u = await consume(signed("alice@idp.example", "alice", requestId(s11.relay)), s11.relay, undefined);
const uTo = new URL(u.location ?? "http://none/");
check(u.status === 302 && `${uTo.origin}${uTo.pathname}` === "https://idp.example/app/sso" && uTo.searchParams.get("SAMLRequest")
  && uTo.searchParams.get("RelayState") !== s11.relay && !sessionOf(u),
  `a response with no cookie: ${u.status} to ${uTo.origin}${uTo.pathname} with a new request, session ${Boolean(sessionOf(u))}`);

// ---- 12. SessionNotOnOrAfter ----
const SESSION_S = 12;
const t0 = Date.now();
const short = await signInAs("alice@idp.example", "alice", { session_s: SESSION_S });
const signedInAt = Date.now();
const live = await whoami(short.cookie);
check(short.r.status === 200 && short.cookie && live.status === 200 && live.json?.login === "alice",
  `a session ending in ${SESSION_S} s: ${say(short.r)}, then GET /user ${live.status} ${live.json?.login} (${Math.round((Date.now() - t0) / 1000)} s after signing)`);
await sleep(Math.max(0, t0 + (SESSION_S + 2) * 1000 - Date.now()));
const dead = await whoami(short.cookie);
const still = await whoami(a.cookie);
check(dead.status === 401 && still.status === 200,
  `after SessionNotOnOrAfter: that cookie ${dead.status}, alice's 2-hour session ${still.status} (${Math.round((Date.now() - signedInAt) / 1000)} s after sign-in)`);

// ---- 13. reserved logins ----
for (const login of ["saml", "sso"]) {
  const r = await signInAs(`${login}@idp.example`, login);
  const after = await http("GET", `/api/v3/users/${login}`, { pat: pats[ADMIN] });
  check(r.r.status === 403 && /reserved/.test(r.r.json?.message ?? "") && !r.cookie && after.status === 404,
    `a SAML login of reserved ${login}: ${say(r.r)}, then GET /users/${login} ${after.status}`);
}

console.log(`${bad} unexpected answers`);
process.exit(bad ? 1 : 0);
