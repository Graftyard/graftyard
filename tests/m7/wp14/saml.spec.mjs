// BF-86's SAML clause on a hosted install (tests/m7/results/m7-wp14-saml-row-plan.md, cases 1 to 8; the chain runs
// case 9, the restore): a real IdP's sign-in in Chromium through the edge's `/sso` and `/saml/consume`.
// Env:
//   SAML_EDGE              the edge as the browser names it (https://<host>)
//   SAML_API               optional: where node's fetch reaches the same edge (default SAML_EDGE; localrun.sh's TLS front)
//   SAML_DIR               dir with seed.json (`seed.mjs`: {alice: {login, id}}); the spec writes capture.json (0600)
//                          and f325.json here
//   SAML_IDP               JSON file {sso_url, issuer, certificate_pem, embed_link, users: {samlrow1, samlrow2, alice:
//                          {login, password, graftyard_login?}}} (0600); a user's Graftyard login is graftyard_login,
//                          else its IdP login before any `@`
//   SAML_ADMIN_TOKEN_FILE  the site admin's PAT (0600)
//   SAML_BED_TOKEN_FILE    optional: the edge's BED_TOKEN, to read case 8's `SessionUntil` from the `Identity` fold
//   REPLIES                optional dir: GHES replies as saml_<name>.rest.json for validate.py, the edge's own in own/
//   SAML_INSECURE=1        local mock only: self-signed IdP and front
// Prints one `ok`/`FAIL` line per check; any FAIL fails its test, so `npx playwright test` exits nonzero. No token,
// password, cookie or signature is printed.
import { test, expect } from "@playwright/test";
import { X509Certificate, createHash } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";

if (process.env.SAML_INSECURE === "1") process.env.NODE_TLS_REJECT_UNAUTHORIZED = "0";
const EDGE = process.env.SAML_EDGE.replace(/\/$/, "");
const API = (process.env.SAML_API ?? EDGE).replace(/\/$/, "");
const DIR = process.env.SAML_DIR;
const HOST = new URL(EDGE).host;
const ACS = `https://${HOST}/saml/consume`;
const IDP = JSON.parse(readFileSync(process.env.SAML_IDP, "utf8"));
const ADMIN = readFileSync(process.env.SAML_ADMIN_TOKEN_FILE, "utf8").trim();
const BED = process.env.SAML_BED_TOKEN_FILE ? readFileSync(process.env.SAML_BED_TOKEN_FILE, "utf8").trim() : null;
const SEED = JSON.parse(readFileSync(`${DIR}/seed.json`, "utf8"));
const REPLIES = process.env.REPLIES;
const CAPTURE = `${DIR}/capture.json`;
const SESSION = "__Host-gy_session";
const DAY_S = 86_400;
/// The Graftyard login a user's assertion maps to: `graftyard_login` when the IdP JSON names it, else the IdP login's
/// part before `@` (the row's Okta app sends "Okta username prefix" as the NameID and the `username` attribute).
const gyLogin = (u) => (u.graftyard_login ?? u.login.split("@")[0]).toLowerCase();

let bad = 0;
const check = (ok, line) => { console.log(`${ok ? "ok  " : "FAIL"} ${line}`); if (!ok) bad++; };
const note = (line) => console.log(`     ${line}`);
test.beforeEach(() => { bad = 0; });
test.afterEach(() => { expect(bad, "checks that failed in this case").toBe(0); });

/// A GHES route's reply (`/api/v3/...`) is kept as `<name>.rest.json` under its OpenAPI path for validate.py; the
/// edge's own routes (`/saml/*`, `/api/graftyard/v1/*`) have no GHES description and are kept in `<REPLIES>/own/`,
/// which validate.py does not read.
const keep = (name, method, path, r) => {
  if (!REPLIES) return;
  const ghes = path.startsWith("/api/v3/");
  if (!ghes) mkdirSync(`${REPLIES}/own`, { recursive: true });
  writeFileSync(`${REPLIES}/${ghes ? "" : "own/"}saml_${name}${ghes ? ".rest" : ""}.json`,
    JSON.stringify({ method, path: ghes ? path.slice("/api/v3".length) : path, status: r.status, body: r.json ?? r.text }));
};

/// One REST call through node's fetch: `pat` the admin PAT, or `cookie` with the web header.
async function http(method, path, { body, pat, cookie, form } = {}) {
  const headers = { accept: "application/json", "user-agent": "graftyard-wp14" };
  if (pat) headers.authorization = `token ${pat}`;
  if (cookie) { headers.cookie = cookie; headers["x-graftyard-web"] = "1"; }
  if (body !== undefined) headers["content-type"] = form ? "application/x-www-form-urlencoded" : "application/json";
  const r = await fetch(`${API}${path}`, { method, headers, redirect: "manual",
    body: body === undefined ? undefined : form ? new URLSearchParams(body).toString() : JSON.stringify(body) });
  const text = await r.text();
  let json = null; try { json = JSON.parse(text); } catch {}
  return { status: r.status, json, text, location: r.headers.get("location"), cookies: r.headers.getSetCookie() };
}
const say = (r) => `${r.status}${r.json?.message ? ` "${r.json.message}"` : ""}`;
const sessionSet = (lines) => lines.find((c) => c.startsWith(`${SESSION}=`) && !/^[^=]+=;/.test(c));

/// The IdP's sign-in: Okta Identity Engine's widget (identifier, then password, on one page or two) or the mock's
/// copy of it. Returns once the last submit is clicked; the IdP then auto-posts SAMLResponse and RelayState to the ACS.
async function idpSignIn(page, user) {
  const ident = page.locator('input[name="identifier"]').or(page.locator('input[name="username"]')).first();
  const pass = page.locator('input[name="credentials.passcode"]').or(page.locator('input[type="password"]')).first();
  const submit = () => page.locator('input[type="submit"], button[type="submit"]').first();
  await ident.waitFor({ state: "visible", timeout: 60_000 });
  await ident.fill(user.login);
  if (!(await pass.isVisible())) {
    await submit().click();
    await pass.waitFor({ state: "visible", timeout: 60_000 });
  }
  await pass.fill(user.password);
  await submit().click();
}

const isAcsPost = (r) => r.url().split("?")[0] === ACS && r.method() === "POST";
/// The cookies a context holds for the edge's host, as a `cookie` header.
async function cookieHeader(context) {
  return (await context.cookies(EDGE)).map((c) => `${c.name}=${c.value}`).join("; ");
}

/// `/sso` in a fresh context, signed in at the IdP as `who`: the consume's POST (form and cookie header) and answer.
async function signIn(browser, who) {
  const context = await browser.newContext();
  const page = await context.newPage();
  let posted = null;
  page.on("request", async (r) => {
    if (isAcsPost(r) && !posted) posted = { form: new URLSearchParams(r.postData() ?? ""), headers: r.allHeaders() };
  });
  await page.goto("/sso");
  const answer = page.waitForResponse((r) => isAcsPost(r.request()), { timeout: 90_000 });
  await idpSignIn(page, IDP.users[who]);
  const resp = await answer;
  const status = resp.status();
  const text = await resp.text().catch(() => "");
  let json = null; try { json = JSON.parse(text); } catch {}
  const setCookie = (await resp.headersArray()).filter((h) => h.name.toLowerCase() === "set-cookie").map((h) => h.value);
  const date = (await resp.allHeaders())["date"];
  const hdrs = posted ? await posted.headers : {};
  if (status === 200) await page.waitForURL((u) => u.host === HOST && u.pathname === "/", { timeout: 30_000 }).catch(() => {});
  return { context, page, status, json, text, setCookie, date, at: Date.now(),
    response: posted?.form.get("SAMLResponse"), relay: posted?.form.get("RelayState"), cookie: hdrs.cookie ?? null };
}

function pemDerSha256(pem) {
  return createHash("sha256").update(new X509Certificate(pem).raw).digest("hex");
}

test("1 config: the site admin PUTs type saml", async () => {
  const config = { type: "saml", sso_url: IDP.sso_url, issuer: IDP.issuer, certificate: IDP.certificate_pem,
    username_attribute: "username" };
  const put = await http("PUT", "/api/graftyard/v1/admin/instance-auth", { pat: ADMIN, body: config });
  keep("config_put", "PUT", "/api/graftyard/v1/admin/instance-auth", put);
  check(put.status === 204, `PUT instance-auth (saml) as the site admin: ${say(put)}`);
  const got = await http("GET", "/api/graftyard/v1/admin/instance-auth", { pat: ADMIN });
  keep("config_get", "GET", "/api/graftyard/v1/admin/instance-auth", got);
  const fp = pemDerSha256(IDP.certificate_pem);
  check(got.status === 200 && got.json?.type === "saml" && got.json?.certificate_sha256 === fp
    && got.json?.sso_url === IDP.sso_url && got.json?.issuer === IDP.issuer && got.json?.username_attribute === "username"
    && !("certificate" in (got.json ?? {})),
  `GET instance-auth: ${got.status} type ${got.json?.type}, certificate_sha256 ${got.json?.certificate_sha256} `
    + `${got.json?.certificate_sha256 === fp ? "=" : "!="} the PEM's DER SHA-256 ${fp}`);
});

test("2 metadata", async () => {
  // An edge may hold the install's Authz up to its read cache's age (F220), so the config may take that long to show.
  let md;
  for (const t0 = Date.now(); ;) {
    md = await http("GET", "/saml/metadata");
    if (md.status !== 404 || Date.now() - t0 > 15_000) break;
    await new Promise((ok) => setTimeout(ok, 1000));
  }
  keep("metadata", "GET", "/saml/metadata", md);
  const entity = md.text.includes(`entityID="https://${HOST}"`), acs = md.text.includes(`Location="${ACS}"`);
  check(md.status === 200 && entity && acs, `GET /saml/metadata: ${md.status}, entity https://${HOST} ${entity}, ACS ${ACS} ${acs}`);
});

test("3 JIT: samlrow1 signs up by SAML", async ({ browser }) => {
  const login = gyLogin(IDP.users.samlrow1);
  const before = await http("GET", `/api/v3/users/${login}`, { pat: ADMIN });
  check(before.status === 404, `GET /users/${login} before the sign-in: ${before.status}`);
  const s = await signIn(browser, "samlrow1");
  writeFileSync(CAPTURE, JSON.stringify({ response: s.response ?? null, relay: s.relay ?? null, cookie: s.cookie,
    set_cookie: s.setCookie.find((c) => c.startsWith(`${SESSION}=`)) ?? null, date: s.date ?? null, at: s.at }), { mode: 0o600 });
  check(s.status === 200 && Boolean(sessionSet(s.setCookie)), `the consume for ${login}: ${s.status}, session cookie ${Boolean(sessionSet(s.setCookie))}`);
  check(new URL(s.page.url()).host === HOST, `the browser lands on ${new URL(s.page.url()).host}${new URL(s.page.url()).pathname}`);
  check(Boolean(s.response && s.relay && /graftyard_saml=/.test(s.cookie ?? "")),
    `captured the POST: SAMLResponse ${Boolean(s.response)}, RelayState ${Boolean(s.relay)}, relay cookie ${/graftyard_saml=/.test(s.cookie ?? "")}`);
  const me = await http("GET", "/api/v3/user", { cookie: await cookieHeader(s.context) });
  keep("jit_user", "GET", "/api/v3/user", me);
  check(me.status === 200 && me.json?.login === login, `GET /user with the context's cookies: ${me.status} ${me.json?.login}`);
  const after = await http("GET", `/api/v3/users/${login}`, { pat: ADMIN });
  check(after.status === 200 && after.json?.id === me.json?.id, `GET /users/${login} after: ${after.status} id ${after.json?.id}`);
  await s.context.close();
});

test("4 imported: alice signs in to the seeded account", async ({ browser }) => {
  const s = await signIn(browser, "alice");
  check(s.status === 200 && Boolean(sessionSet(s.setCookie)), `the consume for ${IDP.users.alice.login}: ${s.status}`);
  const me = await http("GET", "/api/v3/user", { cookie: await cookieHeader(s.context) });
  keep("imported_user", "GET", "/api/v3/user", me);
  check(me.status === 200 && me.json?.login === SEED.alice.login && me.json?.id === SEED.alice.id,
    `GET /user: ${me.status} ${me.json?.login} id ${me.json?.id} (seeded ${SEED.alice.login} id ${SEED.alice.id})`);
  await s.context.close();
});

test("5 replay: case 3's response and cookie again", async () => {
  const cap = existsSync(CAPTURE) ? JSON.parse(readFileSync(CAPTURE, "utf8")) : {};
  check(Boolean(cap.response && cap.relay && cap.cookie), "case 3's POST was captured");
  if (!cap.response) return;
  const r = await http("POST", "/saml/consume", { body: { SAMLResponse: cap.response, RelayState: cap.relay }, form: true,
    cookie: cap.cookie });
  keep("replay", "POST", "/saml/consume", r);
  check(r.status === 401 && /already used/.test(r.json?.message ?? "") && !sessionSet(r.cookies),
    `the replay: ${say(r)}, session cookie ${Boolean(sessionSet(r.cookies))}`);
});

test("6 second subject: samlrow2 whose username is samlrow1", async ({ browser }) => {
  const s = await signIn(browser, "samlrow2");
  keep("second_subject", "POST", "/saml/consume", s);
  check(s.status === 403 && s.json?.message === "Another user already owns the account." && !sessionSet(s.setCookie),
    `the consume for ${IDP.users.samlrow2.login}: ${s.status} "${s.json?.message ?? s.text.slice(0, 80)}", session cookie ${Boolean(sessionSet(s.setCookie))}`);
  const me = await http("GET", "/api/v3/user", { cookie: await cookieHeader(s.context) });
  check(me.status === 401, `GET /user in that context: ${me.status}`);
  await s.context.close();
});

test("7 unsolicited: the IdP's embed link", async ({ browser }) => {
  const context = await browser.newContext();
  const page = await context.newPage();
  const posts = [];
  page.on("request", (r) => { if (isAcsPost(r)) posts.push(r); });
  await page.goto(IDP.embed_link);
  // A fresh context has no IdP session: the IdP asks for one, then posts its unsolicited response.
  const first = page.waitForResponse((r) => isAcsPost(r.request()), { timeout: 90_000 });
  await idpSignIn(page, IDP.users.alice);
  const resp = await first;
  const req = resp.request();
  const form = new URLSearchParams(req.postData() ?? "");
  const xml = Buffer.from(form.get("SAMLResponse") ?? "", "base64").toString();
  const sent = (await req.allHeaders()).cookie ?? "";
  const loc = (await resp.allHeaders())["location"] ?? "";
  const set = (await resp.headersArray()).filter((h) => h.name.toLowerCase() === "set-cookie").map((h) => h.value);
  keep("unsolicited", "POST", "/saml/consume", { status: resp.status(), json: { location: loc ? new URL(loc).origin + new URL(loc).pathname : null } });
  note(`the first POST: RelayState ${form.has("RelayState") ? "present" : "absent"}, InResponseTo ${/InResponseTo=/.test(xml) ? "present" : "absent"}, relay cookie ${/graftyard_saml=/.test(sent)}`);
  check(resp.status() === 302 && loc.startsWith(IDP.sso_url) && /[?&]SAMLRequest=/.test(loc) && !sessionSet(set),
    `the unsolicited response: ${resp.status()} to ${loc ? new URL(loc).origin + new URL(loc).pathname : "-"} with a new AuthnRequest ${/[?&]SAMLRequest=/.test(loc)}, session cookie ${Boolean(sessionSet(set))}`);
  // What follows: the IdP may answer the new AuthnRequest from its session (an SP-initiated sign-in). Reported only.
  await page.waitForURL((u) => u.host === HOST && u.pathname === "/", { timeout: 30_000 }).catch(() => {});
  const later = [];
  for (const p of posts.slice(1)) later.push((await p.response())?.status() ?? "none");
  const me = await http("GET", "/api/v3/user", { cookie: await cookieHeader(context) });
  note(`then: ${posts.length - 1} more POST(s) to the ACS (${later.join(", ") || "none"}), the page at ${new URL(page.url()).host}${new URL(page.url()).pathname}, GET /user ${me.status} ${me.json?.login ?? ""}`);
  await context.close();
});

/// A SAML `dateTime` attribute of the first element named `el` (local name), as ms.
const timeOf = (xml, el, attr) => {
  const m = xml.match(new RegExp(`<(?:\\w+:)?${el}\\b[^>]*\\s${attr}="([^"]+)"`));
  return m ? Date.parse(m[1]) : null;
};

/// The `SessionUntil` row for session `ulid` in the account's `Identity` fold (postcard, `codec::to_bytes`): the map
/// keys are the ULID's 26-byte text, and `SessionRows.until` is the fold's last part, so it is the ULID's last
/// occurrence, followed by the varint milliseconds. `null` when the session has no row.
async function sessionUntil(account, ulid) {
  const r = await fetch(`${API}/_bed/identity`, { method: "POST", headers: { "x-bed-token": BED },
    body: JSON.stringify({ chain: `identity:${account}`, read: { dep: true } }) });
  const v = await r.json();
  const bytes = Buffer.from(v.value ?? "", "hex");
  const key = Buffer.concat([Buffer.from([26]), Buffer.from(ulid)]);
  const first = bytes.indexOf(key), last = bytes.lastIndexOf(key);
  if (first < 0) throw new Error(`session not in the fold (${bytes.length} bytes)`);
  if (first === last) return null;
  let n = 0n, shift = 0n, i = last + key.length;
  for (;;) { const b = bytes[i++]; n |= BigInt(b & 0x7f) << shift; shift += 7n; if (!(b & 0x80)) break; }
  // A later mention that is not a `SessionUntil` row (none is expected) would not read as a time near now.
  const t = Number(n);
  return Math.abs(t - Date.now()) < 400 * DAY_S * 1000 ? t : null;
}

test("8 session bound: SessionNotOnOrAfter and the cookie", async () => {
  const cap = existsSync(CAPTURE) ? JSON.parse(readFileSync(CAPTURE, "utf8")) : {};
  check(Boolean(cap.response && cap.set_cookie), "case 3's response and session cookie were captured");
  if (!cap.response || !cap.set_cookie) return;
  const raw = Buffer.from(cap.response, "base64");
  const xml = raw.toString();
  const issue = timeOf(xml, "Assertion", "IssueInstant"), respIssue = timeOf(xml, "Response", "IssueInstant");
  const notBefore = timeOf(xml, "Conditions", "NotBefore"), until = timeOf(xml, "Conditions", "NotOnOrAfter");
  const bearer = timeOf(xml, "SubjectConfirmationData", "NotOnOrAfter");
  const snoa = timeOf(xml, "AuthnStatement", "SessionNotOnOrAfter");
  const authn = timeOf(xml, "AuthnStatement", "AuthnInstant");
  const consumedAt = cap.date ? Date.parse(cap.date) : cap.at;
  const maxAge = Number(cap.set_cookie.match(/;\s*Max-Age=(\d+)/i)?.[1] ?? NaN);
  const expires = cap.set_cookie.match(/;\s*Expires=([^;]+)/i)?.[1];
  const cookieEnd = Number.isFinite(maxAge) ? consumedAt + maxAge * 1000 : expires ? Date.parse(expires) : Infinity;
  const [account, ulid] = cap.set_cookie.split(";")[0].slice(SESSION.length + 1).split(".");
  const bound = Math.min(consumedAt + 14 * DAY_S * 1000, snoa ?? Infinity);
  check(cookieEnd <= consumedAt + 14 * DAY_S * 1000 + 60_000,
    `the session cookie: Max-Age ${maxAge} s${expires ? `, Expires ${expires}` : ""} (${(maxAge / DAY_S).toFixed(2)} d), within 14 d`);
  let stored;
  if (BED) {
    stored = await sessionUntil(account, ulid).catch((e) => `error: ${e.message}`);
    check(snoa == null ? stored === null : stored === snoa,
      `SessionUntil in the Identity fold: ${typeof stored === "number" ? new Date(stored).toISOString() : stored} (SessionNotOnOrAfter ${snoa ? new Date(snoa).toISOString() : "absent"})`);
    const end = Math.min(cookieEnd, typeof stored === "number" ? stored : Infinity);
    check(end <= bound + 60_000,
      `the session's end, min(cookie, SessionUntil) ${new Date(end).toISOString()} <= min(14 d, SessionNotOnOrAfter) ${new Date(bound).toISOString()}`);
  } else {
    note("SAML_BED_TOKEN_FILE unset: SessionUntil not read; the cookie alone does not carry SessionNotOnOrAfter");
  }
  const s = (t) => (t == null || issue == null ? null : Math.round((t - issue) / 1000));
  const facts = {
    host: HOST, issuer: IDP.issuer, read_at: new Date().toISOString(),
    response_bytes: raw.length, response_base64_bytes: cap.response.length,
    response_issue_instant: respIssue ? new Date(respIssue).toISOString() : null,
    assertion_issue_instant: issue ? new Date(issue).toISOString() : null,
    authn_instant: authn ? new Date(authn).toISOString() : null,
    not_before: notBefore ? new Date(notBefore).toISOString() : null,
    conditions_not_on_or_after: until ? new Date(until).toISOString() : null,
    bearer_not_on_or_after: bearer ? new Date(bearer).toISOString() : null,
    session_not_on_or_after: snoa ? new Date(snoa).toISOString() : null,
    seconds_after_issue: { not_before: s(notBefore), conditions_until: s(until), bearer_until: s(bearer), session_until: s(snoa) },
    skew_s: issue == null ? null : Math.round((consumedAt - issue) / 1000),
    skew_basis: cap.date ? "the consume's Date header minus the assertion's IssueInstant" : "local receipt minus IssueInstant",
    name_id_format: xml.match(/<(?:\w+:)?NameID\b[^>]*\sFormat="([^"]+)"/)?.[1] ?? null,
    signed: { response: /<(?:\w+:)?Response\b[^>]*>(?:(?!<(?:\w+:)?Assertion\b)[\s\S])*<(?:\w+:)?Signature\b/.test(xml),
      assertion: /<(?:\w+:)?Assertion\b[\s\S]*<(?:\w+:)?Signature\b[\s\S]*<\/(?:\w+:)?Assertion>/.test(xml) },
    signature_method: xml.match(/SignatureMethod\s+Algorithm="([^"]+)"/)?.[1] ?? null,
    digest_method: xml.match(/DigestMethod\s+Algorithm="([^"]+)"/)?.[1] ?? null,
    ds_object: /<(?:\w+:)?Object\b/.test(xml),
    inclusive_namespaces: [...xml.matchAll(/PrefixList="([^"]*)"/g)].map((m) => m[1]),
    cookie: { max_age_s: Number.isFinite(maxAge) ? maxAge : null, expires: expires ?? null },
    session_until_stored: typeof stored === "number" ? new Date(stored).toISOString() : stored ?? "not read",
    session_end: new Date(Math.min(cookieEnd, typeof stored === "number" ? stored : Infinity)).toISOString(),
  };
  writeFileSync(`${DIR}/f325.json`, JSON.stringify(facts, null, 2) + "\n");
  note(`f325: ${raw.length} bytes, assertion until +${facts.seconds_after_issue.conditions_until} s, bearer +${facts.seconds_after_issue.bearer_until} s, `
    + `SessionNotOnOrAfter ${snoa ? `+${facts.seconds_after_issue.session_until} s` : "absent"}, skew ${facts.skew_s} s, written to ${DIR}/f325.json`);
});
