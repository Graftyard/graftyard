// BF-86's LDAP row (tests/m7/results/m7-wp14-ldap-row-plan.md, L1 to L10; the chain runs L0 before it and L11, the
// restore, after it): the deployed edge's password form against Okta's LDAP Interface, through Cloudflare's
// `connect()`. No browser: each sign-in is `POST /_t/ui/login/session` with `{login, password}`.
//   node tests/m7/wp14/ldap-drive.mjs <edge url> <ldap-row.json> <admin token file> <replies dir>
// ONLY=L10b runs L1, one ldaprow1 sign-in and L10's suspension half alone (the lead's rerun of 2026-12-08).
// ldap-row.json is `okta_ldap.py up`'s (0600): {host, base, bind_dn, users: {name: {login, password}}}. Prints one
// `ok`/`FAIL` line per check and exits 1 on any FAIL. No password, token or cookie is printed. Each user makes at most
// one wrong attempt (Okta locks a user after 10 and this org never unlocks one on its own).
import { lookup } from "node:dns/promises";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const [EDGE, ROW, TOKEN, REPLIES] = process.argv.slice(2);
const R = JSON.parse(readFileSync(ROW, "utf8"));
const U = R.users;
const ADMIN = readFileSync(TOKEN, "utf8").trim();
mkdirSync(REPLIES, { recursive: true });
const AUTH = "/api/graftyard/v1/admin/instance-auth";
const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms));
let bad = 0;
const check = (ok, line) => { console.log(`${ok ? "ok  " : "FAIL"} ${line}`); if (!ok) bad++; };

async function http(method, path, { body, pat, cookie } = {}) {
  const headers = { accept: "application/json", "user-agent": "graftyard-ldap-row" };
  if (pat) headers.authorization = `token ${pat}`;
  if (cookie) { headers.cookie = cookie; headers["x-graftyard-web"] = "1"; }
  if (body !== undefined) headers["content-type"] = "application/json";
  const t0 = Date.now();
  const r = await fetch(`${EDGE}${path}`, { method, headers, redirect: "manual", body: body === undefined ? undefined : JSON.stringify(body) });
  const text = await r.text();
  let json = null; try { json = JSON.parse(text); } catch {}
  return { status: r.status, json, text, ms: Date.now() - t0, cookies: r.headers.getSetCookie() };
}
const say = (r) => `${r.status}${r.json?.message ? ` "${r.json.message}"` : ""} (${r.ms} ms)`;
const keep = (name, method, path, r) => writeFileSync(join(REPLIES, `ldap_${name}.rest.json`),
  JSON.stringify({ method, path: path.slice("/api/v3".length).replace(/^\/users\/[^/]+$/, "/users/{username}"), status: r.status, body: r.json ?? r.text }));
const session = (r) => r.cookies.map((c) => c.split(";")[0]).find((c) => c.startsWith("__Host-gy_session=") && !c.endsWith("="));
const signIn = (who, password = U[who].password) => http("POST", "/_t/ui/login/session", { body: { login: U[who].login, password } });

const config = (o = {}) => ({ type: "ldap", host: R.host, port: 636, encryption: "ldaps", bind_dn: R.bind_dn,
  bind_password: U.ldapsearch.password, bases: [R.base], uid_attr: "uid", ...o });
/// PUT the config, then wait until GET shows it (an edge may hold the install's Authz up to its read cache's age).
async function put(cfg, label) {
  const p = await http("PUT", AUTH, { pat: ADMIN, body: cfg });
  let g;
  for (let i = 0; i < 20; i++) {
    g = await http("GET", AUTH, { pat: ADMIN });
    if (g.json?.host === cfg.host && g.json?.port === cfg.port && g.json?.encryption === cfg.encryption) break;
    await sleep(1000);
  }
  check(p.status === 204, `PUT instance-auth (${label}): ${say(p)}`);
  return g;
}

// ---- L1 config ----
const g1 = await put(config(), "ldaps 636");
check(g1.json?.type === "ldap" && g1.json?.bind_password_set === true && !("bind_password" in (g1.json ?? {}))
  && g1.json?.bases?.[0] === R.base && g1.json?.bind_dn === R.bind_dn,
`L1 GET instance-auth: ${g1.status} ${g1.json?.type} ${g1.json?.host}:${g1.json?.port} ${g1.json?.encryption}, bind_password_set ${g1.json?.bind_password_set}, password field ${"bind_password" in (g1.json ?? {})}`);
await sleep(3000);

const ONLY = process.env.ONLY;
if (ONLY === "L10b") { await sleep(3000); const s = await signIn("ldaprow1"); check(s.status === 200, `ldaprow1 signs in before the suspension: ${say(s)}`); }
// ---- L2 first use, L3 again ----
if (!ONLY) {
const before = await http("GET", "/api/v3/users/ldaprow1", { pat: ADMIN });
const l2 = await signIn("ldaprow1");
const me = await http("GET", "/api/v3/user", { cookie: session(l2) });
keep("first_user", "GET", "/api/v3/user", me);
const after = await http("GET", "/api/v3/users/ldaprow1", { pat: ADMIN });
keep("first_users_login", "GET", "/api/v3/users/ldaprow1", after);
check(l2.status === 200 && Boolean(session(l2)) && me.json?.login === "ldaprow1" && before.status === 404 && after.json?.id === me.json?.id,
  `L2 ldaprow1's first sign-in: ${say(l2)}, session ${Boolean(session(l2))}; GET /user ${me.status} ${me.json?.login} id ${me.json?.id}; /users/ldaprow1 before ${before.status}, after ${after.status}`);
const l3 = await signIn("ldaprow1");
const me3 = await http("GET", "/api/v3/user", { cookie: session(l3) });
check(l3.status === 200 && me3.json?.id === me.json?.id, `L3 ldaprow1 again: ${say(l3)}, same account ${me3.json?.id === me.json?.id}`);

// ---- L4 to L7 refusals ----
const l4 = await signIn("ldaprow1", `${U.ldaprow1.password}x`);
check(l4.status === 401 && !session(l4), `L4 ldaprow1, wrong password (its one): ${say(l4)}`);
const l5 = await signIn("ldaprow2");
const l5u = await http("GET", "/api/v3/users/ldaprow2", { pat: ADMIN });
check(l5.status === 401 && l5u.status === 404, `L5 ldaprow2, suspended in Okta: ${say(l5)}; /users/ldaprow2 ${l5u.status}`);
const l6 = await signIn("ldaprow1net");
check(l6.status === 403 && l6.json?.message === "Another user already owns the account.", `L6 ldaprow1@example.net (another DN, login ldaprow1): ${say(l6)}`);
const l7 = await http("POST", "/_t/ui/login/session", { body: { login: "nobody@example.com", password: "not-a-password-1" } });
check(l7.status === 401, `L7 nobody@example.com: ${say(l7)}`);

// ---- L8 StartTLS on 389 ----
await put(config({ port: 389, encryption: "starttls" }), "starttls 389");
await sleep(3000);
const l8 = await signIn("ldaprow1");
check(l8.status === 200 && Boolean(session(l8)), `L8 ldaprow1 over StartTLS on 389: ${say(l8)}`);

// ---- L9 the certificate's name: the endpoint by address ----
const ip = (await lookup(R.host, { family: 4 })).address;
await put(config({ host: ip }), `ldaps 636 to ${ip}`);
await sleep(3000);
const l9 = await signIn("ldaprow1");
check(l9.status === 503, `L9 LDAPS to ${ip}, a name the certificate does not carry: ${say(l9)}${l9.status === 200 ? " (FINDING: hosted connect() did not check the name)" : ""}`);

// ---- L10 a directory failure, then a Graftyard suspension ----
await put(config({ bind_password: `${U.ldapsearch.password}x` }), "wrong search password (the search user's one)");
await sleep(3000);
const l10a = await signIn("ldaprow1");
check(l10a.status === 503, `L10 a refused search bind: ${say(l10a)}`);
await put(config(), "ldaps 636 again");
await sleep(3000);
}
const sus = await http("PUT", "/api/v3/users/ldaprow1/suspended", { pat: ADMIN, body: { reason: "BF-86 LDAP row" } });
let l10b;
for (let i = 0; i < 10; i++) { l10b = await signIn("ldaprow1"); if (l10b.status === 401) break; await sleep(2000); }
const uns = await http("DELETE", "/api/v3/users/ldaprow1/suspended", { pat: ADMIN });
let l10c;
for (let i = 0; i < 10; i++) { l10c = await signIn("ldaprow1"); if (l10c.status === 200) break; await sleep(2000); }
check(sus.status === 204 && l10b.status === 401 && uns.status === 204 && l10c.status === 200,
  `L10 suspended by the site admin: PUT ${sus.status}, sign-in ${l10b.status}; unsuspended: DELETE ${uns.status}, sign-in ${l10c.status}`);

console.log(bad ? `${bad} FAILED` : "all passed");
process.exit(bad ? 1 : 0);
