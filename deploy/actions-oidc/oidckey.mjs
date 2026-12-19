// An `ActionsOidcKey` slot (design/DESIGN.md, "Install operations", Rotation runbook; decisions/DECISIONS.md,
// "`actions-oidc`"). Draws one RSA-2048 key with openssl, writes it as PEM PKCS#8 to the Secrets Store secret
// `<prefix>ACTIONS_OIDC_KEY_<slot>` (the site deploy's `--oidc <store id>/<prefix>` binds both slots under the names
// the site reads), and prints the slot's `kid`, the RFC 7638 thumbprint the JWKS lists it under. The private key never
// touches disk outside a 0700 temporary folder that is removed before exit, and goes to curl on stdin, never argv.
// Usage:
//   node deploy/actions-oidc/oidckey.mjs <store id> <slot A|B> --sites <sites.json> --prefix <prefix> [--active <A|B>]
// `--sites` names the install's site scripts. `--prefix` is the install's script prefix, such as `graft-m8lr9-`, so
// each install in one account's one store owns its own pair (decisions/OPEN-QUESTIONS.md, C25); without it the names
// carry no prefix, as installs before it bound them. Either way the script refuses when any script outside `--sites`
// binds the secret it would write, as hostkeys.mjs does (workers/site/sshguard.mjs, `refuseForeignHostKey`;
// decisions/OPEN-QUESTIONS.md, R60). It also refuses to write the slot the `--active <A|B>` flag names, so a rotation
// never replaces the key tokens are being signed under.
// Rotation, with no new script version: write the idle slot with this script, then commit the customer's
// `Rotate { ActionsOidcKey, slot }`; graft-ops probes every site's `/oidc_slots` for the new kid, waits
// `OIDC_PUBLISHED_FOR`, then switches. Needs CLOUDFLARE_API_TOKEN (Secrets Store edit) and CLOUDFLARE_ACCOUNT_ID.
import { createHash, createPrivateKey } from "node:crypto";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { cfApi, oidcBindings, refuseForeignHostKey } from "../../workers/site/sshguard.mjs";

const args = process.argv.slice(2);
const take = (flag) => {
  const i = args.indexOf(flag);
  return i >= 0 ? args.splice(i, 2)[1] : null;
};
const sitesPath = take("--sites");
const active = take("--active");
const prefix = take("--prefix") ?? "";
const [store, slot] = args;
if (!store || !["A", "B"].includes(slot) || !sitesPath) {
  throw new Error("usage: oidckey.mjs <store id> <A|B> --sites <sites.json> --prefix <prefix> [--active <A|B>]");
}
if (active === slot) throw new Error(`slot ${slot} is the active slot; write the idle one`);
// The same name `deploy.mjs --oidc <store id>/<prefix>` binds as `ACTIONS_OIDC_KEY_<slot>`.
const name = oidcBindings(`${store}/${prefix}`)[slot === "A" ? 0 : 1].secret_name;
const siteScripts = JSON.parse(readFileSync(sitesPath, "utf8")).map((s) => s.script);
await refuseForeignHostKey(cfApi, process.env.CLOUDFLARE_ACCOUNT_ID, { store, secret: name, siteScripts });

const dir = mkdtempSync(join(tmpdir(), "oidckey-"));
let priv;
try {
  const f = join(dir, "key.pem");
  execFileSync("openssl", ["genpkey", "-algorithm", "RSA", "-pkeyopt", "rsa_keygen_bits:2048", "-out", f], { stdio: "ignore" });
  priv = readFileSync(f, "utf8");
} finally {
  rmSync(dir, { recursive: true, force: true });
}
if (!priv.startsWith("-----BEGIN PRIVATE KEY-----")) throw new Error("openssl wrote no PKCS#8 key");
const { e, n } = createPrivateKey(priv).export({ format: "jwk" });
const kid = createHash("sha256").update(`{"e":"${e}","kty":"RSA","n":"${n}"}`).digest("base64url");

const api = (method, path, body) => {
  const a = ["-sS", "-X", method, "-H", "@-", `https://api.cloudflare.com/client/v4/accounts/${process.env.CLOUDFLARE_ACCOUNT_ID}/secrets_store/stores/${store}/secrets${path}`];
  const headers = `Authorization: Bearer ${process.env.CLOUDFLARE_API_TOKEN}\ncontent-type: application/json\n`;
  if (body === undefined) return JSON.parse(execFileSync("curl", a, { input: headers }));
  const d = mkdtempSync(join(tmpdir(), "oidckey-body-"));
  const f = join(d, "b.json");
  writeFileSync(f, JSON.stringify(body), { mode: 0o600 });
  try {
    return JSON.parse(execFileSync("curl", [...a, "--data-binary", `@${f}`], { input: headers }));
  } finally {
    rmSync(d, { recursive: true, force: true });
  }
};
const found = api("GET", `?search=${name}`).result?.find((s) => s.name === name);
const comment = `Actions OIDC signing key, slot ${slot}, kid ${kid}`;
const r = found
  ? api("PATCH", `/${found.id}`, { value: priv, comment })
  : api("POST", "", [{ name, value: priv, comment, scopes: ["workers"] }]);
if (!r.success) throw new Error(`${name}: ${JSON.stringify(r.errors)}`);
console.log(`${name} written; kid ${kid}`);
