// scimbed's requests (`run.sh`): M7-WP14's SCIM through the edge's own wasm, as Okta's provisioning sends them.
// Seeds, as the operator through `/_bed/identity` (coldwrite's install org is account 1, login `ghe`): site admin
// `sadmin` with a PAT named `scim:enterprise` and a PAT named `repo`; member `bob` with a `scim:enterprise` PAT; user
// `alice` (an existing account with a listed PAT and a password), and org `acme`. Then checks, in order:
//   1. before the setting, `GET .../Users` is 403, and `PUT /api/graftyard/v1/admin/scim` on is 422 (no SAML);
//   2. SAML configured (samlbed's IdP), the setting on, then its `GET` says enabled;
//   3. who: no token 401, bob (not a site admin) 403, sadmin's `repo` PAT 403 naming the scope, another enterprise 404;
//   4. Okta's provisioning: `GET ?filter=userName eq "..."` empty, `POST` creates `mona` (201, scim+json, the row
//      back), the same `POST` again 409 `uniqueness`, a `POST` of alice links the existing account (same id), an org's
//      login 409, a filter with single quotes, an unsupported filter 400 `invalidFilter`, `GET /Users/{id}`, a list
//      paged by `count`;
//   5. SAML with SCIM on: mona (provisioned, active) signs in; a login with no row is 403 and no account is made;
//      alice signs in (linked);
//   6. soft deprovision: Okta's `PATCH` `{"op":"replace","value":{"active":false}}`, then alice's PAT 401, her SAML
//      sign-in 403, `GET /Users/{id}` says active false; a site admin's `PUT /users/alice/suspended` 403 (SCIM owns
//      her); reactivation with `PUT` `active: true` and her PAT works again;
//   7. `PATCH` changing `name.familyName` and the work email; a `PATCH` with a bad path 400;
//   8. hard deprovision: `DELETE` 204; then her PAT 401 even after a `PUT .../suspended` is refused, `GET` 404, a
//      `POST` of her again 409, a second `DELETE` 404; `/Groups` 404;
//   9. the setting off: every `Users` route 403 again, and the SAML JIT signup works as before.
// Every SCIM reply is kept in <bed dir>/replies as validate.py's `*.rest.json`. No token or cookie is printed.
//   node tests/scimbed/drive.mjs <front url> <bed dir>
import { execFileSync } from "node:child_process";
import { createHash, pbkdf2Sync, randomBytes } from "node:crypto";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const [F, BED] = process.argv.slice(2);
const here = dirname(fileURLToPath(import.meta.url));
const SAMLDIR = join(here, "../../crates/identity/tests/saml");
const PY = process.env.SAML_PY ?? "/tmp/samlvenv/bin/python";
const HOST = "cw.example";
const SSO_URL = "https://idp.example/app/sso?tenant=bed", ISSUER = "https://idp.example/saml";
const OP = { account: null, key: null };
const TRI = { name: "Tri", sites: [0, 1, 2], home: 0, generation: 1, moving_from: null, at: 1 };
const PASSWORD = "alice's long passphrase";
const INSTALL = 1, ADMIN = 7700001, BOB = 7700002, ALICE = 7700003, ACME = 7700004;
const LOGINS = { [INSTALL]: "ghe", [ADMIN]: "sadmin", [BOB]: "bob", [ALICE]: "alice", [ACME]: "acme" };
const NAMED = 2 ** 40, SCIM = 2 ** 39, REPO = 1;
const REPLIES = join(BED, "replies");
mkdirSync(REPLIES, { recursive: true });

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
/// A PAT for `a` stored with `scopes` (Tokens 0x11.6's `StoreWith`) and listed on its `Identity` chain.
async function pat(a, scopes) {
  const t = token();
  await mk(`tokens:${t.shard}`).catch(() => {});
  await commit(`tokens:${t.shard}`, { StoreWith: { hash: t.hash, kind: "Pat", account: a, scopes, expires: null,
    fields: { sso_orgs: [], app: null, client: null, permissions: null, resource_owner: null, repos: null, paired: null,
      grant: null, write: null } } });
  await commit(`identity:${a}`, { AddCredential: { credential: { Token: { hash: t.hash, kind: "Pat" } }, title: "bed" } });
  return t.text;
}

// ---- seed ----
await mk("ids");
for (const a of [INSTALL, ADMIN, BOB, ALICE, ACME]) {
  const login = LOGINS[a], kind = a === INSTALL || a === ACME ? "Org" : "User";
  for (const c of new Set([`names:${accountShard(a)}`, `names:${loginShard(login)}`])) await mk(c);
  await commit(`names:${accountShard(a)}`, { InitPlacement: { owner: a, record: TRI } }, "RecordExists");
  if (a !== INSTALL) await commit(`names:${accountShard(a)}`, { PutAccount: { id: a, suspended: false, sessions_not_before: 0 } });
  await commit(`names:${loginShard(login)}`, { ClaimLogin: { login, kind, account: a } }, "Taken");
  await commit(`names:${accountShard(a)}`, { SetAccountLogin: { account: a, login } }, "Exists", "Same");
  await commit(`authz:${a}`, { Open: { kind, enterprise: null } }, "AlreadyOpened");
  if (kind === "User") {
    await commit(`identity:${a}`, { Create: { login, kind, created: Date.now() } }, "AlreadyCreated");
    await commit(`identity:${a}`, { SetPassword: { hash: passwordHash(PASSWORD) } });
  }
}
await commit("authz:1", { SetMember: { user: ADMIN, role: "Admin" } });
await commit("authz:1", { SetMember: { user: BOB, role: "Member" } });
const P = { admin: await pat(ADMIN, NAMED + SCIM), adminRepo: await pat(ADMIN, NAMED + REPO), bob: await pat(BOB, NAMED + SCIM),
  alice: await pat(ALICE, NAMED + REPO) };

// ---- HTTP ----
async function http(method, path, { body, pat, cookie, form, scim } = {}) {
  const headers = { "user-agent": "scimbed", accept: scim ? "application/scim+json" : "application/json", "x-cw-host": "1" };
  if (pat) headers.authorization = `token ${pat}`;
  if (cookie) headers.cookie = cookie;
  if (body !== undefined) headers["content-type"] = form ? "application/x-www-form-urlencoded" : scim ? "application/scim+json" : "application/json";
  const r = await fetch(`${F}${path}`, { method, headers, redirect: "manual",
    body: body === undefined ? undefined : form ? new URLSearchParams(body).toString() : JSON.stringify(body) });
  const text = await r.text();
  let json = null;
  try { json = JSON.parse(text); } catch {}
  return { status: r.status, json, text, type: r.headers.get("content-type") ?? "", accepted: r.headers.get("x-accepted-oauth-scopes"),
    cookies: r.headers.getSetCookie?.() ?? [] };
}
const E = "/api/v3/scim/v2/enterprises/ghe";
let kept = 0;
/// A SCIM call by the site admin, kept for validate.py under its description's path.
async function scim(method, tail, body, opts = {}) {
  const r = await http(method, `${E}${tail}`, { body, pat: opts.pat ?? P.admin, scim: true });
  const path = `/scim/v2/enterprises/{enterprise}/Users${/^\/Users\/[^?]+/.test(tail) ? "/{scim_user_id}" : ""}`;
  // 401, 403 and 409 are described with no content, while GHES sends a `scim-error` body with them; those are checked
  // here instead (`scimType`, `status`).
  if (opts.keep !== false && /^\/Users/.test(tail) && ![401, 403, 409].includes(r.status)) {
    writeFileSync(join(REPLIES, `scim-${String(++kept).padStart(2, "0")}.rest.json`),
      JSON.stringify({ method, path, status: r.status, body: r.text ? r.json : null }));
  }
  return r;
}
const say = (r) => `${r.status} ${r.json?.detail ?? r.json?.message ?? ""}`.trim();
const user = (login, ext, active = true, extra = {}) => ({
  schemas: ["urn:ietf:params:scim:schemas:core:2.0:User"], externalId: ext, userName: `${login}@example.com`, active,
  displayName: `${login} Example`, name: { givenName: login, familyName: "Example" },
  emails: [{ value: `${login}@example.com`, type: "work", primary: true }], ...extra });
const whoami = (pat) => http("GET", "/api/v3/user", { pat });

// ---- SAML (samlbed's IdP) ----
const sessionOf = (r) => r.cookies.map((c) => c.split(";")[0]).find((c) => c.startsWith("__Host-gy_session="));
const requestId = (relay) => "_" + createHash("sha256").update(`graftyard/saml/request\0${relay}`).digest("hex");
async function signIn(login) {
  const s = await fetch(`${F}/sso`, { headers: { "x-cw-host": "1" }, redirect: "manual" });
  const to = new URL(s.headers.get("location") ?? "http://none/");
  const relay = to.searchParams.get("RelayState");
  const cookie = (s.headers.getSetCookie?.() ?? []).find((c) => c.startsWith("graftyard_saml="))?.split(";")[0];
  const o = { name_id: `${login}@example.com`, attrs: [["username", login]], irt: requestId(relay), host: HOST, issuer: ISSUER };
  const response = execFileSync(PY, [join(here, "../samlbed/sign.py"), JSON.stringify(o)], { encoding: "utf8" }).trim();
  const r = await http("POST", "/saml/consume", { body: { SAMLResponse: response, RelayState: relay }, form: true, cookie });
  return { r, cookie: sessionOf(r) };
}

// ---- 1. before the setting ----
const off0 = await scim("GET", "/Users", undefined, { keep: false });
check(off0.status === 403, `GET Users before the setting: ${say(off0)}`);
const noSaml = await http("PUT", "/api/graftyard/v1/admin/scim", { pat: P.admin, body: { enabled: true } });
check(noSaml.status === 422, `setting on without SAML: ${say(noSaml)}`);

// ---- 2. SAML, then the setting ----
const cert = readFileSync(join(SAMLDIR, "idp-cert.pem"), "utf8");
const config = { type: "saml", sso_url: SSO_URL, issuer: ISSUER, certificate: cert, username_attribute: "username" };
const saml = await http("PUT", "/api/graftyard/v1/admin/instance-auth", { pat: P.admin, body: config });
check(saml.status === 204, `SAML configured: ${say(saml)}`);
const byBob = await http("PUT", "/api/graftyard/v1/admin/scim", { pat: P.bob, body: { enabled: true } });
check(byBob.status === 403, `setting on by a member: ${say(byBob)}`);
const on = await http("PUT", "/api/graftyard/v1/admin/scim", { pat: P.admin, body: { enabled: true } });
check(on.status === 200 && on.json?.enabled === true, `setting on: ${say(on)}`);
let got;
for (let i = 0; i < 15; i++) { got = await scim("GET", "/Users", undefined, { keep: false }); if (got.status === 200) break; await sleep(1000); }
const setting = await http("GET", "/api/graftyard/v1/admin/scim", { pat: P.admin });
check(setting.json?.enabled === true && got.status === 200, `setting reads enabled, and the list answers ${got.status}`);

// ---- 3. who ----
const anon = await http("GET", `${E}/Users`, { scim: true });
check(anon.status === 401, `no token: ${say(anon)}`);
const bob = await scim("GET", "/Users", undefined, { pat: P.bob, keep: false });
check(bob.status === 403, `a member's scim:enterprise token: ${say(bob)}`);
const repoPat = await scim("GET", "/Users", undefined, { pat: P.adminRepo, keep: false });
check(repoPat.status === 403 && /scim:enterprise/.test(repoPat.accepted ?? ""),
  `the site admin's repo-only token: ${say(repoPat)}, accepted ${repoPat.accepted}`);
const other = await http("GET", "/api/v3/scim/v2/enterprises/other/Users", { pat: P.admin, scim: true });
check(other.status === 404, `another enterprise: ${say(other)}`);

// ---- 4. Okta's provisioning ----
const none = await scim("GET", `/Users?filter=${encodeURIComponent('userName eq "mona@example.com"')}&startIndex=1&count=100`);
check(none.status === 200 && none.json?.totalResults === 0 && /scim\+json/.test(none.type), `filter before create: ${say(none)} total ${none.json?.totalResults} (${none.type})`);
const created = await scim("POST", "/Users", user("mona", "00u-mona"));
const monaId = created.json?.id;
check(created.status === 201 && created.json?.userName === "mona@example.com" && created.json?.active === true && monaId,
  `POST mona: ${say(created)}, id ${monaId}`);
const again = await scim("POST", "/Users", user("mona", "00u-mona"));
check(again.status === 409 && again.json?.scimType === "uniqueness", `POST mona again: ${say(again)} ${again.json?.scimType}`);
const linked = await scim("POST", "/Users", user("alice", "00u-alice"));
check(linked.status === 201 && linked.json?.id === String(ALICE), `POST alice links the existing account: ${say(linked)}, id ${linked.json?.id}`);
const orgLogin = await scim("POST", "/Users", user("acme", "00u-acme"));
check(orgLogin.status === 409, `POST a login an org holds: ${say(orgLogin)}`);
const dupExt = await scim("POST", "/Users", user("carol", "00u-mona"));
const carolAfter = await http("GET", "/api/v3/users/carol", { pat: P.admin });
check(dupExt.status === 409 && carolAfter.status === 404, `POST another login with mona's externalId: ${say(dupExt)}, carol ${carolAfter.status}`);
const single = await scim("GET", `/Users?filter=${encodeURIComponent("externalId eq '00u-alice'")}`);
check(single.json?.totalResults === 1 && single.json?.Resources?.[0]?.id === String(ALICE), `externalId filter in single quotes: total ${single.json?.totalResults}`);
const badFilter = await scim("GET", `/Users?filter=${encodeURIComponent('emails co "example"')}`);
check(badFilter.status === 400 && badFilter.json?.scimType === "invalidFilter", `unsupported filter: ${say(badFilter)}`);
const one = await scim("GET", `/Users/${monaId}`);
check(one.status === 200 && one.json?.meta?.resourceType === "User" && one.json?.externalId === "00u-mona", `GET mona: ${say(one)}`);
const paged = await scim("GET", "/Users?startIndex=2&count=1");
check(paged.json?.totalResults === 2 && paged.json?.itemsPerPage === 1 && paged.json?.startIndex === 2, `paged list: total ${paged.json?.totalResults}, ${paged.json?.itemsPerPage} at ${paged.json?.startIndex}`);

// ---- 5. SAML with SCIM on ----
const monaIn = await signIn("mona");
check(monaIn.r.status === 200 && monaIn.cookie, `mona (provisioned) signs in by SAML: ${say(monaIn.r)}`);
const jit = await signIn("dave");
const daveAfter = await http("GET", "/api/v3/users/dave", { pat: P.admin });
check(jit.r.status === 403 && !jit.cookie && daveAfter.status === 404, `dave (no row) by SAML: ${say(jit.r)}, no account (${daveAfter.status})`);
const aliceIn = await signIn("alice");
check(aliceIn.r.status === 200 && aliceIn.cookie, `alice (linked) signs in by SAML: ${say(aliceIn.r)}`);

// ---- 6. soft deprovision ----
const before = await whoami(P.alice);
const deact = await scim("PATCH", `/Users/${ALICE}`, { schemas: ["urn:ietf:params:scim:api:messages:2.0:PatchOp"],
  Operations: [{ op: "replace", value: { active: false } }] });
check(before.status === 200 && deact.status === 200 && deact.json?.active === false, `PATCH alice active false: ${say(deact)}`);
const patOff = await whoami(P.alice);
const samlOff = await signIn("alice");
const readBack = await scim("GET", `/Users/${ALICE}`);
check(patOff.status === 401 && samlOff.r.status === 403 && readBack.json?.active === false,
  `deactivated alice: PAT ${patOff.status}, SAML ${samlOff.r.status}, GET active ${readBack.json?.active}`);
const adminUnsuspend = await http("DELETE", "/api/v3/users/alice/suspended", { pat: P.admin });
const stillOff = await whoami(P.alice);
check(adminUnsuspend.status === 403 && stillOff.status === 401, `a site admin's unsuspend of a SCIM user: ${say(adminUnsuspend)}, PAT still ${stillOff.status}`);
const react = await scim("PUT", `/Users/${ALICE}`, user("alice", "00u-alice", true));
const patOn = await whoami(P.alice);
check(react.status === 200 && react.json?.active === true && patOn.status === 200, `PUT alice active true: ${say(react)}, PAT ${patOn.status}`);

// ---- 7. profile PATCH ----
const renamed = await scim("PATCH", `/Users/${monaId}`, { schemas: ["urn:ietf:params:scim:api:messages:2.0:PatchOp"],
  Operations: [{ op: "replace", path: "name.familyName", value: "Lisa" },
    { op: "replace", path: 'emails[type eq "work"].value', value: "mona@example.org" }] });
check(renamed.status === 200 && renamed.json?.name?.familyName === "Lisa" && renamed.json?.emails?.[0]?.value === "mona@example.org",
  `PATCH mona's name and email: ${say(renamed)}`);
const badPath = await scim("PATCH", `/Users/${monaId}`, { schemas: ["urn:ietf:params:scim:api:messages:2.0:PatchOp"],
  Operations: [{ op: "replace", path: "title", value: "x" }] });
check(badPath.status === 400, `PATCH an unsupported path: ${say(badPath)}`);

// ---- 8. hard deprovision ----
const del = await scim("DELETE", `/Users/${ALICE}`);
const patGone = await whoami(P.alice);
const gone = await scim("GET", `/Users/${ALICE}`);
const back = await scim("POST", "/Users", user("alice", "00u-alice"));
const del2 = await scim("DELETE", `/Users/${ALICE}`);
const adminDelete = await http("DELETE", "/api/v3/admin/users/alice", { pat: P.admin });
check(del.status === 204 && patGone.status === 401 && gone.status === 404,
  `DELETE alice: ${del.status}, her PAT ${patGone.status}, GET ${gone.status}`);
check(back.status === 409 && del2.status === 404 && adminDelete.status === 403,
  `after the hard delete: POST again ${say(back)}, DELETE again ${del2.status}, a site admin's delete ${adminDelete.status}`);
const groups = await http("GET", `${E}/Groups`, { pat: P.admin, scim: true });
check(groups.status === 404, `Groups: ${groups.status}`);

// ---- 9. the setting off ----
const offAgain = await http("PUT", "/api/graftyard/v1/admin/scim", { pat: P.admin, body: { enabled: false } });
let offList;
for (let i = 0; i < 15; i++) { offList = await scim("GET", "/Users", undefined, { keep: false }); if (offList.status === 403) break; await sleep(1000); }
let erin;
for (let i = 0; i < 15; i++) { erin = await signIn("erin"); if (erin.r.status === 200) break; await sleep(1000); }
check(offAgain.status === 200 && offList.status === 403 && erin.r.status === 200 && erin.cookie,
  `setting off: ${say(offAgain)}, list ${offList.status}, JIT signup of erin ${say(erin.r)}`);

console.log(`${kept} replies kept in ${REPLIES}`);
console.log(`${bad} unexpected answers`);
process.exit(bad ? 1 : 0);
