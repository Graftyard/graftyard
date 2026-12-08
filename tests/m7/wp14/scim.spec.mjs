// BF-86's SCIM row (tests/m7/results/m7-wp14-scim-row-plan.md, S1 and S3 to S9; the chain runs S10, the restore):
// Okta's own provisioning engine against the deployed edge's `/api/v3/scim/v2/enterprises/ghe/Users`, and Okta SAML sign-in
// with SCIM on, in Chromium. `-g S1` is the config (before Okta's provisioning is turned on in the console); `-g
// "S[3-9]"` the cases after it. Env:
//   SCIM_EDGE              https://<edge host>
//   SCIM_DIR               the row's dir (0700): state.json, written and read across cases (scimrow1's id, cookies)
//   SCIM_IDP               okta_scim.py's out (0600): {sso_url, issuer, certificate_pem, users}
//   SCIM_ADMIN_TOKEN_FILE  m3-admin's row PAT (scim-seed.mjs, 0600)
//   SCIM_BED_TOKEN_FILE    the edge's BED_TOKEN, to mint scimrow1's PAT (S4)
//   OKTA_SCIM              "<python> <okta_scim.py> <op> <host> <out>" prefix with `{op}` for the op
//   REPLIES                dir: SCIM replies as scim-NN.rest.json and GHES replies as scim_<name>.rest.json for
//                          validate.py
// Prints one `ok`/`FAIL` line per check; no token, password, cookie or signature is printed.
import { test, expect } from "@playwright/test";
import { execSync } from "node:child_process";
import { createHash, randomBytes } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const EDGE = process.env.SCIM_EDGE.replace(/\/$/, "");
const HOST = new URL(EDGE).host;
const ACS = `https://${HOST}/saml/consume`;
const DIR = process.env.SCIM_DIR;
const IDP = JSON.parse(readFileSync(process.env.SCIM_IDP, "utf8"));
const ADMIN = readFileSync(process.env.SCIM_ADMIN_TOKEN_FILE, "utf8").trim();
const BED = readFileSync(process.env.SCIM_BED_TOKEN_FILE, "utf8").trim();
const REPLIES = process.env.REPLIES;
mkdirSync(REPLIES, { recursive: true });
const E = "/api/v3/scim/v2/enterprises/ghe";
const SESSION = "__Host-gy_session";
const STATE = `${DIR}/state.json`;
const state = () => (existsSync(STATE) ? JSON.parse(readFileSync(STATE, "utf8")) : {});
const save = (o) => writeFileSync(STATE, JSON.stringify({ ...state(), ...o }), { mode: 0o600 });
const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms));
const okta = (op, ...args) => execSync(`${process.env.OKTA_SCIM.replace("{op}", op)} ${args.join(" ")}`, { encoding: "utf8" }).trim();

let bad = 0;
const check = (ok, line) => { console.log(`${ok ? "ok  " : "FAIL"} ${line}`); if (!ok) bad++; };
const note = (line) => console.log(`     ${line}`);
test.beforeEach(() => { bad = 0; });
test.afterEach(() => { expect(bad, "checks that failed in this case").toBe(0); });

async function http(method, path, { body, pat, cookie, form, scim } = {}) {
  const headers = { "user-agent": "graftyard-scim-row", accept: scim ? "application/scim+json" : "application/json" };
  if (pat) headers.authorization = `token ${pat}`;
  if (cookie) { headers.cookie = cookie; headers["x-graftyard-web"] = "1"; }
  if (body !== undefined) headers["content-type"] = form ? "application/x-www-form-urlencoded" : scim ? "application/scim+json" : "application/json";
  const r = await fetch(`${EDGE}${path}`, { method, headers, redirect: "manual",
    body: body === undefined ? undefined : form ? new URLSearchParams(body).toString() : JSON.stringify(body) });
  const text = await r.text();
  let json = null; try { json = JSON.parse(text); } catch {}
  return { status: r.status, json, text, cookies: r.headers.getSetCookie() };
}
const say = (r) => `${r.status}${r.json?.detail ?? r.json?.message ? ` "${r.json.detail ?? r.json.message}"` : ""}`;
let kept = 0;
/// A SCIM call as the site admin, kept for validate.py under its description's path (401, 403 and 409 are described
/// with no content, so they are checked here and not kept, as scimbed does).
async function scim(method, tail, body) {
  const r = await http(method, `${E}${tail}`, { body, pat: ADMIN, scim: true });
  if (![401, 403, 409].includes(r.status)) {
    const path = `/scim/v2/enterprises/{enterprise}/Users${/^\/Users\/[^?]+/.test(tail) ? "/{scim_user_id}" : ""}`;
    writeFileSync(join(REPLIES, `scim-${String(++kept + 100 * (process.env.ROUND ?? 0)).padStart(3, "0")}.rest.json`),
      JSON.stringify({ method, path, status: r.status, body: r.text ? r.json : null }));
  }
  return r;
}
const keep = (name, method, path, r) => writeFileSync(join(REPLIES, `scim_${name}.rest.json`),
  JSON.stringify({ method, path: path.slice("/api/v3".length).replace(/^\/users\/[^/]+$/, "/users/{username}"), status: r.status, body: r.json ?? r.text }));
const byName = (login) => scim("GET", `/Users?filter=${encodeURIComponent(`userName eq "${login}"`)}`);
/// Polls `f` every 10 s until `done` holds or `ms` passes; the last answer either way.
async function until(f, done, ms = 180_000) {
  const t0 = Date.now();
  for (;;) {
    const r = await f();
    if (done(r) || Date.now() - t0 > ms) return { r, s: Math.round((Date.now() - t0) / 1000) };
    await sleep(10_000);
  }
}

/// Okta Identity Engine's widget: identifier, then password; then whatever skippable prompt follows.
async function idpSignIn(page, user) {
  const ident = page.locator('input[name="identifier"]');
  const pass = page.locator('input[name="credentials.passcode"]');
  const submit = () => page.locator('input[type="submit"], button[type="submit"]').first();
  await ident.waitFor({ state: "visible", timeout: 60_000 });
  await ident.fill(user.login);
  if (!(await pass.isVisible())) await submit().click();
  await pass.waitFor({ state: "visible", timeout: 60_000 });
  await pass.fill(user.password);
  await submit().click();
}
const isAcsPost = (r) => r.url().split("?")[0] === ACS && r.method() === "POST";

/// `/sso` in a fresh context, signed in at Okta as `who`. With `hold`, the POST to the ACS is aborted and its form and
/// cookie returned unused; else the consume's answer and the context's session cookie.
async function signIn(browser, who, { hold = false } = {}) {
  const context = await browser.newContext();
  const page = await context.newPage();
  let posted = null;
  if (hold) {
    await page.route(ACS, async (route) => {
      posted = { form: new URLSearchParams(route.request().postData() ?? ""), cookie: (await route.request().allHeaders()).cookie };
      await route.abort();
    });
  }
  await page.goto("/sso");
  const answer = hold ? null : page.waitForResponse((r) => isAcsPost(r.request()), { timeout: 90_000 });
  await idpSignIn(page, IDP.users[who]);
  if (hold) {
    for (let i = 0; i < 30 && !posted; i++) await sleep(1000);
    await context.close();
    return { held: posted };
  }
  const resp = await answer;
  const text = await resp.text().catch(() => "");
  let json = null; try { json = JSON.parse(text); } catch {}
  if (resp.status() === 200) await page.waitForURL((u) => u.host === HOST && u.pathname === "/", { timeout: 30_000 }).catch(() => {});
  const cookie = (await context.cookies(EDGE)).map((c) => `${c.name}=${c.value}`).join("; ");
  await context.close();
  return { status: resp.status(), json, text, cookie, session: cookie.includes(`${SESSION}=`) };
}

/// A classic PAT for `account`, as the operator through `/_bed/identity` (`Store` at format 1, then listed).
async function mintPat(account) {
  const A = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
  const secret = Array.from(randomBytes(30), (b) => A[b % 62]).join("");
  let crc = 0xffffffff;
  for (const c of Buffer.from(secret)) { crc ^= c; for (let k = 0; k < 8; k++) crc = (crc >>> 1) ^ (0xedb88320 & -(crc & 1)); }
  let v = (crc ^ 0xffffffff) >>> 0;
  const tail = Array(6).fill("0");
  for (let i = 5; i >= 0; i--) { tail[i] = A[v % 62]; v = Math.floor(v / 62); }
  const h = [...createHash("sha256").update("graftyard/token/").update(secret).digest()];
  const commit = async (chain, op) => {
    const r = await fetch(`${EDGE}/_bed/identity`, { method: "POST", headers: { "x-bed-token": BED },
      body: JSON.stringify({ chain, create: chain.startsWith("tokens:"), cmd: { cred: { account: null, key: null }, op } }) });
    const o = await r.json();
    if (!o.outcome?.ok) throw new Error(`${chain} ${Object.keys(op)[0]}: ${JSON.stringify(o).slice(0, 300)}`);
  };
  await commit(`tokens:${Buffer.from(h).readUInt32BE(0) % 3072}`, { Store: { hash: h, kind: "Pat", account, scopes: 1, expires: null } });
  await commit(`identity:${account}`, { AddCredential: { credential: { Token: { hash: h, kind: "Pat" } }, title: "BF-86 SCIM row" } });
  return `ghp_${secret}${tail.join("")}`;
}

test("S1 config: SAML on graftyard-scim, then SCIM on", async () => {
  const config = { type: "saml", sso_url: IDP.sso_url, issuer: IDP.issuer, certificate: IDP.certificate_pem, username_attribute: "username" };
  const put = await http("PUT", "/api/graftyard/v1/admin/instance-auth", { pat: ADMIN, body: config });
  check(put.status === 204, `PUT instance-auth (saml, graftyard-scim): ${say(put)}`);
  const got = await http("GET", "/api/graftyard/v1/admin/instance-auth", { pat: ADMIN });
  check(got.json?.type === "saml" && got.json?.issuer === IDP.issuer && got.json?.certificate_sha256 === IDP.certificate_sha256,
    `GET instance-auth: ${got.status} ${got.json?.type}, issuer ${got.json?.issuer === IDP.issuer ? "=" : "!="}, certificate_sha256 ${got.json?.certificate_sha256 === IDP.certificate_sha256 ? "=" : "!="}`);
  let on;
  for (let i = 0; i < 15; i++) { on = await http("PUT", "/api/graftyard/v1/admin/scim", { pat: ADMIN, body: { enabled: true } }); if (on.status === 200) break; await sleep(1000); }
  const setting = await http("GET", "/api/graftyard/v1/admin/scim", { pat: ADMIN });
  check(on.status === 200 && setting.json?.enabled === true, `PUT admin/scim on: ${say(on)}; GET ${setting.status} enabled ${setting.json?.enabled}`);
  let list;
  for (let i = 0; i < 15; i++) { list = await scim("GET", "/Users"); if (list.status === 200) break; await sleep(1000); }
  const n = list.json?.totalResults;
  check(list.status === 200 && Array.isArray(list.json?.Resources), `GET .../ghe/Users: ${say(list)}, totalResults ${n}`);
  const none = await byName("scimrow1");
  check(none.status === 200 && none.json?.totalResults === 0, `filter userName eq "scimrow1" before Okta: ${none.status} totalResults ${none.json?.totalResults}`);
  const who = await http("GET", `${E}/Users`, { scim: true });
  check(who.status === 401, `no token: ${who.status}`);
});

test("S3 Okta's push creates scimrow1", async () => {
  note(okta("assign"));
  const { r, s } = await until(() => byName("scimrow1"), (x) => x.json?.totalResults === 1);
  const row = r.json?.Resources?.[0];
  check(r.json?.totalResults === 1 && row?.active === true && row?.userName === "scimrow1",
    `after ${s} s: filter userName eq "scimrow1" totalResults ${r.json?.totalResults}, active ${row?.active}, externalId ${row?.externalId ? "set" : "none"}`);
  const user = await http("GET", "/api/v3/users/scimrow1", { pat: ADMIN });
  keep("provisioned_user", "GET", "/api/v3/users/scimrow1", user);
  check(user.status === 200 && String(user.json?.id) === String(row?.id), `GET /users/scimrow1: ${user.status} id ${user.json?.id} (SCIM id ${row?.id})`);
  save({ id: row?.id, family: row?.name?.familyName });
});

test("S4 scimrow1 signs in through Okta", async ({ browser }) => {
  const s = await signIn(browser, "scimrow1");
  check(s.status === 200 && s.session, `the consume for scimrow1: ${s.status}, session cookie ${s.session}`);
  const me = await http("GET", "/api/v3/user", { cookie: s.cookie });
  keep("signed_in_user", "GET", "/api/v3/user", me);
  check(me.status === 200 && me.json?.login === "scimrow1", `GET /user with the session: ${me.status} ${me.json?.login}`);
  const pat = await mintPat(Number(state().id));
  const byPat = await http("GET", "/api/v3/user", { pat });
  check(byPat.status === 200 && byPat.json?.login === "scimrow1", `scimrow1's PAT: ${byPat.status} ${byPat.json?.login}`);
  writeFileSync(`${DIR}/scimrow1.token`, pat, { mode: 0o600 });
  save({ cookie: s.cookie });
});

test("S5 no JIT: an assertion naming a login SCIM never provisioned", async ({ browser }) => {
  // scimrow2's `username` attribute (nickName) is `scimjit`; Okta's push provisions `scimrow2`, so the assertion names
  // a login with no SCIM row, which GHES refuses with SCIM on, and makes no account.
  note(okta("assign", "scimrow2"));
  await until(() => byName("scimrow2"), (x) => x.json?.totalResults === 1);
  const s = await signIn(browser, "scimrow2");
  check(s.status === 403 && !s.session, `the consume for scimrow2 (username scimjit): ${s.status} "${s.json?.message ?? s.text.slice(0, 80)}", session ${s.session}`);
  const jit = await http("GET", "/api/v3/users/scimjit", { pat: ADMIN });
  check(jit.status === 404, `GET /users/scimjit: ${jit.status}`);
});

test("S6 a family name changed in Okta reaches the row", async () => {
  const to = `Renamed${Date.now() % 100000}`;
  note(okta("rename", to));
  const { r, s } = await until(() => scim("GET", `/Users/${state().id}`), (x) => x.json?.name?.familyName === to);
  check(r.json?.name?.familyName === to, `after ${s} s: GET /Users/${state().id} familyName ${r.json?.name?.familyName} (want ${to})`);
});

test("S7 unassigned in Okta: deprovisioned here", async ({ browser }) => {
  // An Okta response for scimrow1 taken now and held, to show the edge's own SAML refusal after the deprovision
  // (Okta itself refuses an unassigned user's sign-in, so only a held response reaches the edge).
  const held = (await signIn(browser, "scimrow1", { hold: true })).held;
  note(`held a response for scimrow1: ${Boolean(held?.form.get("SAMLResponse"))}`);
  note(okta("unassign"));
  const { r, s } = await until(() => scim("GET", `/Users/${state().id}`), (x) => x.json?.active === false);
  check(r.json?.active === false, `after ${s} s: GET /Users/${state().id} active ${r.json?.active}`);
  const pat = readFileSync(`${DIR}/scimrow1.token`, "utf8").trim();
  const byPat = await http("GET", "/api/v3/user", { pat });
  const bySession = await http("GET", "/api/v3/user", { cookie: state().cookie });
  check(byPat.status === 401 && bySession.status === 401, `scimrow1's PAT ${byPat.status}, session ${bySession.status}`);
  if (held?.form.get("SAMLResponse")) {
    const c = await http("POST", "/saml/consume", { form: true, cookie: held.cookie,
      body: { SAMLResponse: held.form.get("SAMLResponse"), RelayState: held.form.get("RelayState") } });
    const gate = c.status === 403 && /not provisioned/.test(c.json?.message ?? "");
    check(gate || /expired|NotOnOrAfter/i.test(c.json?.message ?? ""),
      `the held response after the deprovision: ${say(c)}${gate ? "" : " (expired before the push: the edge's gate is scimbed's)"}`);
  }
});

test("S8 reassigned: active again and signs in", async ({ browser }) => {
  note(okta("assign"));
  const { r, s } = await until(() => scim("GET", `/Users/${state().id}`), (x) => x.json?.active === true);
  check(r.json?.active === true, `after ${s} s: GET /Users/${state().id} active ${r.json?.active}`);
  const pat = readFileSync(`${DIR}/scimrow1.token`, "utf8").trim();
  const byPat = await http("GET", "/api/v3/user", { pat });
  const si = await signIn(browser, "scimrow1");
  const me = await http("GET", "/api/v3/user", { cookie: si.cookie });
  check(byPat.status === 200 && si.status === 200 && me.json?.login === "scimrow1",
    `scimrow1's PAT ${byPat.status}; the consume ${si.status}; GET /user ${me.status} ${me.json?.login}`);
});

test("S9 hard deprovision with the setup PAT", async () => {
  note(okta("unassign"));  // so Okta sends nothing more for scimrow1
  await until(() => scim("GET", `/Users/${state().id}`), (x) => x.json?.active === false, 120_000);
  const id = state().id;
  const del = await scim("DELETE", `/Users/${id}`);
  const gone = await scim("GET", `/Users/${id}`);
  const again = await scim("POST", "/Users", { schemas: ["urn:ietf:params:scim:schemas:core:2.0:User"], externalId: "row-again",
    userName: "scimrow1", active: true, name: { givenName: "scimrow1", familyName: "row" },
    emails: [{ value: "scimrow1@example.com", type: "work", primary: true }] });
  const pat = readFileSync(`${DIR}/scimrow1.token`, "utf8").trim();
  const byPat = await http("GET", "/api/v3/user", { pat });
  check(del.status === 204 && gone.status === 404, `DELETE /Users/${id}: ${del.status}; GET then ${gone.status}`);
  check(again.status === 409 && byPat.status === 401, `POST scimrow1 again: ${say(again)}; scimrow1's PAT ${byPat.status}`);
});
