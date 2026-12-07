// localrun.sh's IdP: an HTTPS stand-in for the Okta org BF-86's SAML row signs in at, so `saml.spec.mjs` runs at $0
// against local workerd. It mirrors what the spec sees of Okta Identity Engine: `GET /sso` (the redirect binding:
// `SAMLRequest`, inflated for its ID and ACS, and `RelayState`) shows a two-step sign-in, `input[name="identifier"]`
// then `input[name="credentials.passcode"]`, each with an `input[type="submit"]`; the right password sets an IdP session
// cookie and answers a page that auto-posts `SAMLResponse` and `RelayState` to the ACS. A later `GET /sso` with that
// session posts at once, as Okta does. `GET /embed` is the app's embed link (IdP-initiated): it posts an unsolicited
// response, with no `InResponseTo` and no `RelayState`, to `https://<sp>/saml/consume`.
// Responses are `tests/samlbed/sign.py`'s: the SAML corpus's Okta-shaped response, the assertion signed with the
// TEST-ONLY key `crates/identity/tests/saml/idp-key.pem` (never trust it), NameID the user's login (format
// unspecified, as the row's Okta app sends it), attribute `username` (samlrow2's is `samlrow1`), SessionNotOnOrAfter
// 2 h ahead. Users' passwords are drawn at start. Writes the spec's SAML_IDP JSON (0600) to <out>, then serves.
//   node tests/m7/wp14/mockidp.mjs <out json> [--port 8798] [--sp cw.example]
import { execFileSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:https";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { inflateRawSync } from "node:zlib";

const args = process.argv.slice(2);
const OUT = args[0];
const opt = (k, d) => { const i = args.indexOf(k); return i > 0 ? args[i + 1] : d; };
const PORT = Number(opt("--port", "8798"));
const SP = opt("--sp", "cw.example");
const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, "../../..");
const PY = process.env.SAML_PY ?? "/tmp/samlvenv/bin/python";
const BASE = `https://localhost:${PORT}`;
const ISSUER = `${BASE}/idp`;
const UNSPEC = "urn:oasis:names:tc:SAML:1.1:nameid-format:unspecified";

const pw = () => randomBytes(12).toString("base64url");
const USERS = {
  samlrow1: { login: "samlrow1", password: pw(), username: "samlrow1" },
  samlrow2: { login: "samlrow2", password: pw(), username: "samlrow1" },
  alice: { login: "alice", password: pw(), username: "alice" },
};
const byLogin = (l) => Object.values(USERS).find((u) => u.login === l.trim().toLowerCase());

const tls = mkdtempSync(join(tmpdir(), "mockidp-"));
execFileSync("openssl", ["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1", "-subj", "/CN=localhost",
  "-addext", "subjectAltName=DNS:localhost", "-keyout", `${tls}/key.pem`, "-out", `${tls}/cert.pem`], { stdio: "ignore" });
const key = readFileSync(`${tls}/key.pem`), cert = readFileSync(`${tls}/cert.pem`);
rmSync(tls, { recursive: true });

const esc = (s) => String(s).replace(/&/g, "&amp;").replace(/"/g, "&quot;").replace(/</g, "&lt;");
const page = (title, body) => `<!doctype html><html><head><meta charset="utf-8"><title>${esc(title)}</title></head>` +
  `<body><main id="okta-sign-in" class="auth-container">${body}</main></body></html>`;
const txns = new Map(); // txn -> { acs, irt, relay }
const sessions = new Map(); // idp_sid -> user

function signed(user, t) {
  const o = { name_id: user.login, format: UNSPEC, attrs: [["username", user.username]], irt: t.irt ?? "",
    host: new URL(t.acs).host, issuer: ISSUER, session_s: 7200 };
  return execFileSync(PY, [join(root, "tests/samlbed/sign.py"), JSON.stringify(o)], { encoding: "utf8" }).trim();
}
function post(res, user, t) {
  const relay = t.relay == null ? "" : `<input type="hidden" name="RelayState" value="${esc(t.relay)}"/>`;
  res.writeHead(200, { "content-type": "text/html; charset=utf-8", "cache-control": "no-store" });
  res.end(`<!doctype html><html><body onload="document.forms[0].submit()"><form method="POST" action="${esc(t.acs)}">` +
    `<input type="hidden" name="SAMLResponse" value="${esc(signed(user, t))}"/>${relay}` +
    `<noscript><p>Continue</p></noscript></form></body></html>`);
}
function identify(res, txn, error = "") {
  res.writeHead(error ? 401 : 200, { "content-type": "text/html; charset=utf-8" });
  res.end(page("Sign In", `<form method="POST" action="/idp/idx/identify"><h2>Sign In</h2>${error}` +
    `<input type="hidden" name="txn" value="${esc(txn)}"/><label>Username <input type="text" name="identifier" ` +
    `autocomplete="username"/></label><input type="submit" class="button button-primary" value="Next"/></form>`));
}
function passcode(res, txn, login, error = "") {
  res.writeHead(error ? 401 : 200, { "content-type": "text/html; charset=utf-8" });
  res.end(page("Verify with your password", `<form method="POST" action="/idp/idx/challenge/answer">` +
    `<h2>Verify with your password</h2>${error}<input type="hidden" name="txn" value="${esc(txn)}"/>` +
    `<input type="hidden" name="identifier" value="${esc(login)}"/><label>Password <input type="password" ` +
    `name="credentials.passcode" autocomplete="current-password"/></label>` +
    `<input type="submit" class="button button-primary" value="Verify"/></form>`));
}
const cookieOf = (req) => (req.headers.cookie ?? "").split(";").map((s) => s.trim())
  .find((s) => s.startsWith("idp_sid="))?.slice(8);
const form = (req) => new Promise((ok) => { let b = ""; req.on("data", (d) => { b += d; }); req.on("end", () => ok(new URLSearchParams(b))); });

/// A new transaction: posts at once with an IdP session, else the identifier step.
function begin(req, res, t) {
  const user = sessions.get(cookieOf(req));
  if (user) return post(res, user, t);
  const txn = randomBytes(12).toString("hex");
  txns.set(txn, t);
  identify(res, txn);
}

createServer({ key, cert }, async (req, res) => {
  const url = new URL(req.url, BASE);
  try {
    if (req.method === "GET" && url.pathname === "/sso") {
      const raw = url.searchParams.get("SAMLRequest");
      if (!raw) { res.writeHead(400); return res.end("SAMLRequest missing\n"); }
      const xml = inflateRawSync(Buffer.from(raw, "base64")).toString();
      const irt = xml.match(/\sID="([^"]+)"/)?.[1], acs = xml.match(/AssertionConsumerServiceURL="([^"]+)"/)?.[1];
      if (!irt || !acs) { res.writeHead(400); return res.end("AuthnRequest without ID or ACS\n"); }
      return begin(req, res, { acs: acs.replace(/&amp;/g, "&"), irt, relay: url.searchParams.get("RelayState") });
    }
    if (req.method === "GET" && url.pathname === "/embed") {
      return begin(req, res, { acs: `https://${SP}/saml/consume`, irt: null, relay: null });
    }
    if (req.method === "POST" && url.pathname === "/idp/idx/identify") {
      const f = await form(req);
      if (!txns.has(f.get("txn"))) { res.writeHead(400); return res.end("unknown transaction\n"); }
      const user = byLogin(f.get("identifier") ?? "");
      return user ? passcode(res, f.get("txn"), user.login) : identify(res, f.get("txn"), "<p class=\"o-form-error\">Unable to sign in</p>");
    }
    if (req.method === "POST" && url.pathname === "/idp/idx/challenge/answer") {
      const f = await form(req);
      const t = txns.get(f.get("txn"));
      const user = byLogin(f.get("identifier") ?? "");
      if (!t || !user) { res.writeHead(400); return res.end("unknown transaction\n"); }
      if (f.get("credentials.passcode") !== user.password) {
        return passcode(res, f.get("txn"), user.login, "<p class=\"o-form-error\">Password is incorrect</p>");
      }
      txns.delete(f.get("txn"));
      const sid = randomBytes(16).toString("hex");
      sessions.set(sid, user);
      res.setHeader("set-cookie", `idp_sid=${sid}; Path=/; Secure; HttpOnly; SameSite=Lax`);
      return post(res, user, t);
    }
    res.writeHead(404); res.end("Not Found\n");
  } catch (e) {
    res.writeHead(500); res.end(`mock IdP: ${e.message}\n`);
  }
}).listen(PORT, "127.0.0.1", () => {
  const users = Object.fromEntries(Object.entries(USERS).map(([k, u]) => [k, { login: u.login, password: u.password }]));
  writeFileSync(OUT, JSON.stringify({ sso_url: `${BASE}/sso`, issuer: ISSUER,
    certificate_pem: readFileSync(join(root, "crates/identity/tests/saml/idp-cert.pem"), "utf8"),
    embed_link: `${BASE}/embed`, users }, null, 2), { mode: 0o600 });
  console.log(`mock IdP on ${BASE} (SP ${SP})`);
});
