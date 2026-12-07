// BF-86's SAML row, before its install day: each Okta user signs in once through Okta's real widget (clearing any
// first-sign-in prompt the row's spec would meet), and Okta's signed response is captured before it reaches the edge,
// so nothing is sent to graft-m4a. The browser starts at Okta's SSO URL with an `AuthnRequest` built as the edge's
// `authn_request` builds it (ACS and entity of <host>); the POST to the ACS is aborted and its `SAMLResponse` written
// to <out>/<user>.xml (0600) with <out>/<user>.request (the request ID) for `cargo run --example saml_check`.
//   node tests/m7/wp14/preflight.mjs <okta-row.json> <edge host> <out dir>
// Prints each user's steps (page titles and buttons pressed, never a password) and `PREFLIGHT <user> ok|FAIL`.
import { chromium } from "@playwright/test";
import { randomBytes } from "node:crypto";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { deflateRawSync } from "node:zlib";

const [IDPFILE, HOST, OUT] = process.argv.slice(2);
const IDP = JSON.parse(readFileSync(IDPFILE, "utf8"));
mkdirSync(OUT, { recursive: true, mode: 0o700 });
const ACS = `https://${HOST}/saml/consume`;

function authnRequest(id) {
  const xml = `<samlp:AuthnRequest xmlns:samlp="urn:oasis:names:tc:SAML:2.0:protocol" xmlns:saml="urn:oasis:names:tc:SAML:2.0:assertion" ID="${id}" Version="2.0" IssueInstant="${new Date().toISOString().replace(/\.\d+Z$/, "Z")}" Destination="${IDP.sso_url}" AssertionConsumerServiceURL="${ACS}" ProtocolBinding="urn:oasis:names:tc:SAML:2.0:bindings:HTTP-POST"><saml:Issuer>https://${HOST}</saml:Issuer></samlp:AuthnRequest>`;
  return deflateRawSync(Buffer.from(xml)).toString("base64");
}

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM ?? "/usr/sbin/chromium" });
let bad = 0;
for (const [who, user] of Object.entries(IDP.users)) {
  const context = await browser.newContext();
  const page = await context.newPage();
  let form = null;
  await page.route(ACS, async (route) => { form = new URLSearchParams(route.request().postData() ?? ""); await route.abort(); });
  const id = `_${randomBytes(32).toString("hex")}`;
  await page.goto(`${IDP.sso_url}?SAMLRequest=${encodeURIComponent(authnRequest(id))}&RelayState=preflight`);
  const steps = [];
  const ident = page.locator('input[name="identifier"]');
  const pass = page.locator('input[name="credentials.passcode"]');
  try {
    await ident.waitFor({ state: "visible", timeout: 60_000 });
    await ident.fill(user.login);
    if (!(await pass.isVisible())) { await page.locator('input[type="submit"]').first().click(); steps.push("identifier"); }
    await pass.waitFor({ state: "visible", timeout: 60_000 });
    await pass.fill(user.password);
    await page.locator('input[type="submit"]').first().click(); steps.push("password");
    // Any prompt after the password (enrollment offers, a password change): record it, skip what can be skipped.
    for (let i = 0; i < 6 && !form; i++) {
      await page.waitForTimeout(3000);
      if (form) break;
      const title = (await page.locator("h2, h1").first().textContent().catch(() => ""))?.trim();
      const skip = page.locator('a:has-text("Skip"), button:has-text("Skip"), input[value="Skip"], a:has-text("Remind me later")').first();
      if (await skip.isVisible().catch(() => false)) { steps.push(`skip "${title}"`); await skip.click(); continue; }
      if (title) steps.push(`page "${title}"`);
    }
  } catch (e) {
    steps.push(`error ${String(e.message).split("\n")[0].slice(0, 100)}`);
  }
  const ok = Boolean(form?.get("SAMLResponse"));
  if (ok) {
    writeFileSync(`${OUT}/${who}.xml`, Buffer.from(form.get("SAMLResponse"), "base64"), { mode: 0o600 });
    writeFileSync(`${OUT}/${who}.request`, id, { mode: 0o600 });
  } else {
    bad++;
    await page.screenshot({ path: `${OUT}/${who}-stuck.png` }).catch(() => {});
  }
  console.log(`${who}: ${steps.join(", ")}; RelayState ${form?.get("RelayState") ?? "-"}`);
  console.log(`PREFLIGHT ${who} ${ok ? "ok" : "FAIL"}`);
  await context.close();
}
await browser.close();
process.exit(bad ? 1 : 0);
