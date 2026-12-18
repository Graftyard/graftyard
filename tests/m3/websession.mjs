// The browser side of the OAuth pages for hosted drivers on a test install (M7-WP10): a web session for an account,
// started by the operator through the edge's bed route (`SignIn { method: Link }`, which every `InstanceAuth` admits),
// then the device page's approval and the consent page's Authorize, posted to the web app's private API as the pages
// post them. They replaced the PAT stand-ins `POST /login/oauth/device/approve` and `GET /login/oauth/authorize`,
// which minted a broader token from any PAT. No cookie or code is logged here.
import { createHash, randomBytes } from "node:crypto";

/** A ULID's text, as `graftyard_types::Ulid` spells it: 48 bits of milliseconds, then 80 random bits. */
function ulid() {
  const A = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";
  let v = BigInt(Date.now()) & 0xffff_ffff_ffffn;
  for (const b of randomBytes(10)) v = (v << 8n) | BigInt(b);
  let out = "";
  for (let i = 25; i >= 0; i--) out += A[Number((v >> BigInt(5 * i)) & 31n)];
  return out;
}

/** The headers of a signed-in browser for `account` (its numeric id): the session cookie and the app's own header. */
export async function webSession(edge, bedToken, account, install = 1) {
  const id = ulid();
  const signIn = { SignIn: { id, method: "Link", install } };
  // F374 (Identity 0x14.13): the session's row keeps the SHA-256 of a secret only the cookie carries. An install that
  // has not enabled 0x14.13 refuses the wrapped op, and then the session is the id alone, as before.
  const secret = randomBytes(32);
  const hash = [...createHash("sha256").update("graftyard/session/").update(secret).digest()];
  const post = (op) => fetch(`${edge}/_bed/identity`, { method: "POST", headers: { "x-bed-token": bedToken }, signal: AbortSignal.timeout(180_000),
    body: JSON.stringify({ chain: `identity:${account}`, cmd: { cred: { account: null, key: null }, op } }) });
  let r = await post({ SessionHashed: { hash, op: signIn } });
  let v = await r.json().catch(() => ({}));
  let cookie = `__Host-gy_session=${account}.${id}.${secret.toString("base64url")}`;
  if (!v.outcome?.ok) {
    r = await post(signIn);
    v = await r.json().catch(() => ({}));
    cookie = `__Host-gy_session=${account}.${id}`;
  }
  if (!v.outcome?.ok) throw new Error(`web session for ${account}: ${r.status} ${JSON.stringify(v.outcome ?? v).slice(0, 160)}`);
  return { cookie, "x-graftyard-web": "1", "content-type": "application/json" };
}

/** The device page's Authorize for `user_code`. Answers the HTTP status (200 once approved). */
export async function approveDevice(edge, session, user_code) {
  const r = await fetch(`${edge}/_t/ui/login/device/authorize`, { method: "POST", headers: session, signal: AbortSignal.timeout(180_000),
    body: JSON.stringify({ user_code, decision: "authorize" }) });
  await r.arrayBuffer();
  return r.status;
}

/**
 * The consent page's Authorize for `params` (`client_id`, `redirect_uri`, `state`, `scope`): the URL the page sends
 * the browser to, with `code` and `state`, or `null` with the status.
 */
export async function authorizeApp(edge, session, params) {
  const r = await fetch(`${edge}/_t/ui/oauth/authorize`, { method: "POST", headers: session, signal: AbortSignal.timeout(180_000),
    body: JSON.stringify({ ...params, decision: "authorize" }) });
  const v = await r.json().catch(() => ({}));
  return { status: r.status, location: v.redirect_to ?? null };
}
