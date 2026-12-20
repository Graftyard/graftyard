// signinbed's requests (`run.sh`): M7-WP10 through the edge's own wasm, as the web pages, gh, and git clients send them.
// Seeds, as the operator through `/_bed/identity`: org `sorg`, its owner `sowner` (Admin), member `smember`, outside
// collaborator `scollab`, each user with a password and a PAT. Then checks, in order:
//   1. the owner cannot require two factors without one (GHES), and a password signs in an account with no factor;
//   2. a TOTP factor is added under the session and the first one answers 16 recovery codes;
//   3. a password then owes a second step: no session, a wrong code counts, a recovery code and a TOTP code each sign
//      in once and a replay of either is refused; the sessions list marks the current one, revokes another (its
//      cookie then signs nothing in) but not the one in use; the session id without its cookie's secret signs nothing
//      in (F374); `GET /orgs/sorg` shows the policy to members only;
//   4. members and collaborators read the private repository; the owner turns the requirement on; the collaborator
//      without a factor is removed (GHES), the member stays a member but is refused the repository (404), the owner
//      still reads it;
//   5. the sole owner cannot remove their last factor while the requirement is on;
//   6. the member adds a factor and reads again; promoted to admin (F221's hold), then made the only admin, the
//      member cannot remove their last factor either;
//   6b. F220 to F222 (M8-WP3): a member who drops their last factor is refused their next write at once, not a
//      READ_CACHE later, and their write is refused even where they could read; a collaborator without a factor
//      cannot accept an invitation to a requiring org's repository; one with a factor can, and dropping it later
//      removes them;
//   6c. LR-3's review: a token is refused the password route (403), a session must send the current password, and a
//      github_pat_ cannot mint another token or add an SSH key (403);
//   6d. F62: the token settings page, under a session only: a classic and a fine-grained token made, listed with their
//      last eight, refused as GitHub refuses a duplicate, blank, past, unknown-scope or foreign-owner token,
//      regenerated (the old value stops) and deleted (another account finds none);
//   6e. F62: the security log lists soutsider's sign-ins, factor, password and token events newest first under a
//      session only, and filters by action prefix;
//   6f. F62: the authorized GitHub Apps page lists 6c's App for smember under a session only, and revoking it stops
//      its ghu_ (another account's session finds nothing to revoke);
//   6g. F62: the OAuth Apps page, under a session only: smember registers an app (refused as GitHub refuses a blank or
//      taken name or a bad homepage), edits it, adds a secret that exchanges a web flow code for a gho_, keeps at most
//      two, deletes one (its value stops), and deletes the app (its client is unknown after); another account finds
//      none of it;
//   6h. F62: the account page's rename and delete, under a session only and after the current password (and a
//      code once the account has a factor): a rename keeps the old name's repositories answering until another account
//      claims the name (the API redirects them to `/repositories/{id}`, 301 or 307, as a repository rename's old name;
//      git serves them in place), the old profile is gone at once, and the new name signs in; a delete takes the username and
//      the phrase, and the account's session and PAT stop;
//   6i. F62: the GitHub Apps page, under a session only: smember registers an App with the manifest create (its
//      description and setup URL kept), generates a key whose PKCS#1 PEM signs JWTs GET /app takes and whose
//      fingerprint is openssl's, cannot delete the last key, rotates to a second (the first stops), edits the App (a bad
//      homepage and events without a hook refused) and deletes it (its JWT stops and the name is free again);
//   6j. F387: one step-up WebAuthn assertion from a key with no counter proves one factor change, not a second;
//      F388: `DELETE /_t/ui/login/session` signs out the session in use, and a token is refused;
//   6k. F62: installations, under a session for the page's routes: soutsider installs smember's public App on its own
//      account on one repository (a PAT, smember's private App, a second install and an empty selection are refused),
//      lists it through GET /user/installations and its repositories, cannot drop the last repository, switches to
//      all, mints an installation token with the App's key for that installation (the bed's `graft-ops` stand-in signs
//      a fake token, so the check is the grant the edge sends), and uninstalls (a mint then answers 404); GET /apps/{slug} hides a private App from anyone but its owner; smember finds none of it;
//   6l. F62 group 8: GET /orgs/sorg/repos lists the private `priv` to an admin with a factor and to no member the
//      org's two-factor rule holds out, outsider or anonymous caller; a user's list is public only; GraphQL's
//      `repositoryOwner` answers the same, and null for an unknown login;
//   6m. F62 group 9: GET /user/orgs lists sorg to smember (401 anonymously); GET /user/repos lists sorg's private repo
//      by affiliation (none for `owner` alone, 422 for `type` with `visibility`); soutsider, added through PUT
//      /orgs/sorg/memberships as a plain member, lists sorg within 10 s and only its own repository (sorg sets no base
//      permission), and after DELETE no org;
//   6n. F62: stafftools, once smember is an admin of the install's org: the users list (smember a site admin, sowner
//      not, in id order, and not scollab, whom no walk reaches), sorg with its owners, members and repository, sorg/priv, the Apps, one user by
//      login (an org's login 404), 404 to a non-admin and 401 anonymously; a suspension shows its time and reason;
//      F417: site admin promote and demote through `/users/{u}/site_admin`, never of oneself;
//   7. the device page approves gh's code under a session only (a PAT is refused), gh gets a token, a denied code
//      stays pending; the consent page refuses a foreign redirect, sends Authorize and Cancel to the app's redirect,
//      and the code it gives exchanges for a token once; a browser GET of `/login/oauth/authorize` is the web app's.
// No token, cookie or code is printed.
//   node tests/signinbed/drive.mjs <front url> <bed dir>
import { createHash, createHmac, createPublicKey, createSign, generateKeyPairSync, pbkdf2Sync, randomBytes } from "node:crypto";

const [F] = process.argv.slice(2);
const OP = { account: null, key: null };
const TRI = { name: "Tri", sites: [0, 1, 2], home: 0, generation: 1, moving_from: null, at: 1 };
const GH = "178c6fc778ccc68e1d6a";
const PASSWORD = "correct horse battery";
const ORG = 7300001, OWNER = 7300002, MEMBER = 7300003, COLLAB = 7300004;
const LOGINS = { [ORG]: "sorg", [OWNER]: "sowner", [MEMBER]: "smember", [COLLAB]: "scollab" };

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
const repoShard = (id) => shard("graftyard/names/repo/", be64(id));
await mk("ids");
await mk(`names:${accountShard(1)}`);
await commit(`names:${accountShard(1)}`, { InitPlacement: { owner: 1, record: TRI } }, "RecordExists");
await commit("authz:1", { Open: { kind: "Org", enterprise: null } }, "AlreadyOpened");
for (const a of [ORG, OWNER, MEMBER, COLLAB]) {
  const login = LOGINS[a], kind = a === ORG ? "Org" : "User";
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
await commit(`authz:${ORG}`, { SetMember: { user: OWNER, role: "Admin" } });
await commit(`authz:${ORG}`, { SetMember: { user: MEMBER, role: "Member" } });
// The private repository, as coldwrite's seed makes one: no settings row is private.
const repoId = (await commit(`authz:${ORG}`, { CreateRepo: { name: "priv" } }))?.ok?.out?.Repo?.repo;
await mk(`names:${repoShard(repoId)}`);
await commit(`names:${repoShard(repoId)}`, { RepoOwner: { repo: repoId, owner: ORG } });
// The org has no base permission, so the member reads `priv` through a grant, as a team's would give.
await commit(`authz:${ORG}`, { SetGrant: { repo: repoId, user: MEMBER, permission: "Read" } });

// ---- HTTP helpers ----
async function http(method, path, { body, pat, cookie, accept, form } = {}) {
  const headers = { "user-agent": "signinbed", accept: accept ?? "application/json" };
  if (pat) headers.authorization = `token ${pat}`;
  if (cookie) Object.assign(headers, { cookie, "x-graftyard-web": "1" });
  if (body !== undefined) headers["content-type"] = form ? "application/x-www-form-urlencoded" : "application/json";
  // On the install's host name, as a client names it (bf77bed's front does the same).
  headers["x-cw-host"] = "1";
  const r = await fetch(`${F}${path}`, { method, headers, redirect: "manual",
    body: body === undefined ? undefined : form ? new URLSearchParams(body).toString() : JSON.stringify(body) });
  const text = await r.text();
  let json = null;
  try { json = JSON.parse(text); } catch {}
  return { status: r.status, json, text, cookies: r.headers.getSetCookie?.() ?? [] };
}
const ui = (m, p, o) => http(m, `/_t/ui/${p}`, o);
const sessionOf = (r) => r.cookies.map((c) => c.split(";")[0]).find((c) => c.startsWith("__Host-gy_session="));
async function signIn(a) {
  const r = await ui("POST", "login/session", { body: { login: LOGINS[a], password: PASSWORD } });
  return { r, cookie: sessionOf(r) };
}
const unbase32 = (s) => {
  const A = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
  let bits = "";
  for (const c of s.replace(/=+$/, "")) bits += A.indexOf(c).toString(2).padStart(5, "0");
  return Buffer.from(bits.match(/.{8}/g).map((b) => parseInt(b, 2)));
};
function totp(secret, offset = 0) {
  const step = Math.floor(Date.now() / 30000) + offset;
  const mac = createHmac("sha1", unbase32(secret)).update(be64(step)).digest();
  const o = mac[19] & 15;
  return String((mac.readUInt32BE(o) & 0x7fffffff) % 1000000).padStart(6, "0");
}
async function addTotp(cookie, proof) {
  const s = await ui("POST", "settings/security/two-factor/setup", { cookie });
  const r = await ui("POST", "settings/security/two-factor", { cookie, body: { secret: s.json?.secret, code: totp(s.json?.secret), ...(proof && { proof }) } });
  return { secret: s.json?.secret, r };
}
const repo = (pat) => http("GET", "/api/v3/repos/sorg/priv", { pat });

// ---- 1. no factor yet ----
const owner = await signIn(OWNER);
check(owner.r.status === 200 && owner.r.json?.two_factor === false && owner.cookie, `password sign-in with no factor: ${owner.r.status}, session ${Boolean(owner.cookie)}`);
const early = await ui("PUT", "orgs/sorg/two-factor", { cookie: owner.cookie, body: { required: true } });
check(early.status === 422, `requiring 2FA without one of your own: ${early.status} ${early.json?.message ?? ""}`);
const patSettings = await ui("GET", "settings/security", { pat: pats[OWNER] });
check(patSettings.status === 403, `security settings with a PAT, no session: ${patSettings.status}`);

// The collaborator's accepted invitation.
const inv = await http("PUT", "/api/v3/repos/sorg/priv/collaborators/scollab", { pat: pats[OWNER], body: { permission: "push" } });
const invs = await http("GET", "/api/v3/user/repository_invitations?repo=sorg/priv", { pat: pats[COLLAB] });
const invId = invs.json?.[0]?.id;
const acc = await http("PATCH", `/api/v3/user/repository_invitations/${invId}?repo=sorg/priv`, { pat: pats[COLLAB] });
check([201, 204].includes(inv.status) && acc.status === 204, `scollab invited (${inv.status}) and accepted (${acc.status})`);

// ---- 2. a TOTP factor ----
const ownerTotp = await addTotp(owner.cookie);
const codes = ownerTotp.r.json?.recovery_codes ?? [];
check(ownerTotp.r.status === 200 && codes.length === 16 && ownerTotp.r.json?.security?.two_factor?.enabled,
  `first factor (TOTP) added: ${ownerTotp.r.status}, ${codes.length} recovery codes`);
const noProof = await addTotp(owner.cookie);
check(noProof.r.status === 422, `a second factor change without proof: ${noProof.r.status}`);

// ---- 3. the second step ----
const s1 = await signIn(OWNER);
check(s1.r.status === 200 && s1.r.json?.two_factor === true && s1.r.json?.attempt && !s1.cookie && s1.r.json?.methods?.totp,
  `password now owes a factor: two_factor ${s1.r.json?.two_factor}, session ${Boolean(s1.cookie)}`);
const step = (attempt, body) => ui("POST", "login/two-factor", { body: { login: "sowner", attempt, ...body } });
const wrong = await step(s1.r.json?.attempt, { code: "000000" });
check(wrong.status === 422 && !sessionOf(wrong), `wrong code: ${wrong.status}`);
const byRecovery = await step(s1.r.json?.attempt, { code: codes[0] });
check(byRecovery.status === 200 && sessionOf(byRecovery), `recovery code signs in: ${byRecovery.status}`);
const reused = await step(s1.r.json?.attempt, { code: codes[1] });
check(reused.status === 422, `the same attempt again: ${reused.status}`);
const s2 = await signIn(OWNER);
const replay = await step(s2.r.json?.attempt, { code: codes[0] });
check(replay.status === 422, `a spent recovery code: ${replay.status}`);
const byTotp = await step(s2.r.json?.attempt, { code: totp(ownerTotp.secret) });
const ownerCookie = sessionOf(byTotp);
check(byTotp.status === 200 && ownerCookie, `TOTP code signs in: ${byTotp.status}`);
const s3 = await signIn(OWNER);
const totpReplay = await step(s3.r.json?.attempt, { code: totp(ownerTotp.secret) });
check(totpReplay.status === 422, `the same TOTP step again: ${totpReplay.status}`);
const forged = await step("0".repeat(40), { code: codes[2] });
check(forged.status === 422, `an attempt the password never started: ${forged.status}`);

// ---- 3b. the sessions list and revoke ----
const sid = (cookie) => cookie?.split("=")[1]?.split(".")[1];
const list = await ui("GET", "settings/sessions", { cookie: ownerCookie });
const rows = Array.isArray(list.json) ? list.json : [];
const ids = rows.map((s) => s.id);
const current = rows.filter((s) => s.current).map((s) => s.id);
check(list.status === 200 && [owner.cookie, sessionOf(byRecovery), ownerCookie].every((c) => ids.includes(sid(c))) && current.join() === sid(ownerCookie),
  `sessions: ${list.status}, ${ids.length} listed, the current one marked ${current.length === 1}`);
const self = await ui("DELETE", `settings/sessions/${sid(ownerCookie)}`, { cookie: ownerCookie });
check(self.status === 422, `revoking the session in use: ${self.status}`);
const revoked = await ui("DELETE", `settings/sessions/${sid(sessionOf(byRecovery))}`, { cookie: ownerCookie });
const gone = await ui("GET", "settings/security", { cookie: sessionOf(byRecovery) });
const relist = await ui("GET", "settings/sessions", { cookie: ownerCookie });
check(revoked.status === 204 && gone.status === 401 && !(Array.isArray(relist.json) ? relist.json : [{ id: sid(sessionOf(byRecovery)) }]).some((s) => s.id === sid(sessionOf(byRecovery))),
  `another session revoked: ${revoked.status}, its cookie then ${gone.status}`);
const twice = await ui("DELETE", `settings/sessions/${sid(sessionOf(byRecovery))}`, { cookie: ownerCookie });
check(twice.status === 422, `the same session again: ${twice.status}`);
// F374 (Identity 0x14.13): the cookie carries a secret after the session id, and the id alone, which a copy of the
// Identity log holds, signs nothing in; nor does the id with another secret.
const [acct, idPart, secret] = ownerCookie.split("=")[1].split(".");
const idOnly = await ui("GET", "settings/security", { cookie: `__Host-gy_session=${acct}.${idPart}` });
const forgedSecret = await ui("GET", "settings/security", { cookie: `__Host-gy_session=${acct}.${idPart}.${"A".repeat(43)}` });
const withSecret = await ui("GET", "settings/security", { cookie: ownerCookie });
check(secret?.length === 43 && idOnly.status === 401 && forgedSecret.status === 401 && withSecret.status === 200,
  `F374: the session id alone ${idOnly.status}, with another secret ${forgedSecret.status}, with its own ${withSecret.status}`);

// ---- 3c. GET /orgs/{org} ----
const orgAs = (pat) => http("GET", "/api/v3/orgs/sorg", { pat });
const [asOwner, asCollab, aUser] = [await orgAs(pats[OWNER]), await orgAs(pats[COLLAB]), await http("GET", "/api/v3/orgs/sowner", { pat: pats[OWNER] })];
check(asOwner.status === 200 && asOwner.json?.login === "sorg" && asOwner.json?.id === ORG && asOwner.json?.two_factor_requirement_enabled === false,
  `GET /orgs/sorg as its owner: ${asOwner.status}, 2FA required ${asOwner.json?.two_factor_requirement_enabled}`);
check(asCollab.status === 200 && !("two_factor_requirement_enabled" in (asCollab.json ?? {})), `as an outsider: ${asCollab.status}, no policy fields`);
check(aUser.status === 404, `GET /orgs/{user}: ${aUser.status}`);

// ---- 4. the org requirement ----
const before = [await repo(pats[MEMBER]), await repo(pats[COLLAB])];
check(before.every((r) => r.status === 200), `before: member ${before[0].status}, collaborator ${before[1].status}`);
const mine = await ui("PUT", "orgs/sorg/two-factor", { cookie: (await signIn(MEMBER)).cookie, body: { required: true } });
check(mine.status === 403, `a member turning it on: ${mine.status}`);
const on = await ui("PUT", "orgs/sorg/two-factor", { cookie: ownerCookie, body: { required: true } });
const removed = (on.json?.removed_collaborators ?? []).map((x) => `${x.login}:${x.status}`);
check(on.status === 200 && on.json?.required === true && removed.join() === "scollab:204",
  `owner requires 2FA: ${on.status}, removed [${removed.join(", ")}]`);
const view = await ui("GET", "orgs/sorg/two-factor", { cookie: ownerCookie });
check(view.json?.required === true && view.json?.members_without?.includes("smember") && !view.json?.members_without?.includes("sowner"),
  `owner's view: required ${view.json?.required}, without [${view.json?.members_without}]`);
await sleep(11_000); // a REST read may decide on the owner's Authz up to READ_CACHE old (F220)
const orgOn = await orgAs(pats[OWNER]);
check(orgOn.json?.two_factor_requirement_enabled === true, `GET /orgs/sorg after: 2FA required ${orgOn.json?.two_factor_requirement_enabled}`);
const after = { member: await repo(pats[MEMBER]), collab: await repo(pats[COLLAB]), owner: await repo(pats[OWNER]) };
const stillMember = await http("GET", "/api/v3/orgs/sorg/memberships/smember", { pat: pats[OWNER] });
const collabs = await http("GET", "/api/v3/repos/sorg/priv/collaborators", { pat: pats[OWNER] });
check(after.member.status === 404 && stillMember.status === 200 && stillMember.json?.role === "member",
  `member without a factor: repo ${after.member.status}, still a member (${stillMember.status} ${stillMember.json?.role})`);
check(after.collab.status === 404 && collabs.status === 200 && !collabs.json?.some?.((u) => u.login === "scollab"),
  `collaborator removed: repo ${after.collab.status}, listed ${collabs.json?.some?.((u) => u.login === "scollab")}`);
check(after.owner.status === 200, `owner with a factor reads it: ${after.owner.status}`);

// ---- 5. the sole owner's last factor ----
const last = await ui("DELETE", "settings/security/two-factor", { cookie: ownerCookie, body: { proof: { code: codes[3] } } });
check(last.status === 422 && /only owner/.test(last.json?.message ?? ""), `sole owner removes the last factor: ${last.status}`);

// ---- 6. the member adds a factor; F221's hold ----
const m = await signIn(MEMBER);
const memberTotp = await addTotp(m.cookie);
const mcodes = memberTotp.r.json?.recovery_codes ?? [];
check(memberTotp.r.status === 200, `member adds a factor: ${memberTotp.r.status}`);
await sleep(11_000); // past READ_CACHE, so the edge's isolate reads the member's factor again
check((await repo(pats[MEMBER])).status === 200, "member with a factor reads the repository again");
const promote = await http("PUT", "/api/v3/orgs/sorg/memberships/smember", { pat: pats[OWNER], body: { role: "admin" } });
const demote = await http("PUT", "/api/v3/orgs/sorg/memberships/sowner", { pat: pats[OWNER], body: { role: "member" } });
check(promote.status === 200 && demote.status === 200, `smember promoted (${promote.status}), sowner made a member (${demote.status})`);
const lastM = await ui("DELETE", "settings/security/two-factor", { cookie: m.cookie, body: { proof: { code: mcodes[0] } } });
check(lastM.status === 422 && /only owner/.test(lastM.json?.message ?? ""), `admin promoted later removes the last factor: ${lastM.status}`);
const ownerFree = await ui("DELETE", "settings/security/two-factor", { cookie: ownerCookie, body: { proof: { code: codes[4] } } });
check(ownerFree.status === 200, `a former owner may remove theirs: ${ownerFree.status}`);

// ---- 6b. F220 to F222 ----
// A second member, scoder, with a factor and a Write grant: writes, drops the factor, and the next write is refused.
const CODER = 7300005, OUTSIDER = 7300006;
for (const [a, login] of [[CODER, "scoder"], [OUTSIDER, "soutsider"]]) {
  LOGINS[a] = login;
  for (const ch of new Set([`names:${accountShard(a)}`, `names:${loginShard(login)}`])) await mk(ch);
  await commit(`names:${accountShard(a)}`, { PutAccount: { id: a, suspended: false, sessions_not_before: 0 } });
  await commit(`names:${accountShard(a)}`, { InitPlacement: { owner: a, record: TRI } }, "RecordExists");
  await commit(`names:${loginShard(login)}`, { ClaimLogin: { login, kind: "User", account: a } });
  await commit(`names:${accountShard(a)}`, { SetAccountLogin: { account: a, login } });
  await commit(`authz:${a}`, { Open: { kind: "User", enterprise: null } });
  await commit(`identity:${a}`, { Create: { login, kind: "User", created: Date.now() } }, "AlreadyCreated");
  await commit(`identity:${a}`, { SetPassword: { hash: passwordHash(PASSWORD) } });
  const t = token();
  await mk(`tokens:${t.shard}`).catch(() => {});
  await commit(`tokens:${t.shard}`, { Store: { hash: t.hash, kind: "Pat", account: a, scopes: 1, expires: null } });
  pats[a] = t.text;
}
await commit(`authz:${ORG}`, { SetMember: { user: CODER, role: "Member" } });
await commit(`authz:${ORG}`, { SetGrant: { repo: repoId, user: CODER, permission: "Write" } });
const coder = await signIn(CODER);
const coderTotp = await addTotp(coder.cookie);
const ccodes = coderTotp.r.json?.recovery_codes ?? [];
const issue = (pat, title) => http("POST", "/api/v3/repos/sorg/priv/issues", { pat, body: { title } });
const w1 = await issue(pats[CODER], "with a factor");
check(coderTotp.r.status === 200 && w1.status === 201, `member with a factor writes: factor ${coderTotp.r.status}, issue ${w1.status}`);
const dropped = await ui("DELETE", "settings/security/two-factor", { cookie: coder.cookie, body: { proof: { code: ccodes[0] } } });
const w2 = await issue(pats[CODER], "no factor");
check(dropped.status === 200 && w2.status === 404, `F220: the next write after dropping the factor, inside READ_CACHE: ${dropped.status}, issue ${w2.status}`);
// F222: an outside collaborator without a factor cannot accept; with one they can, and dropping it removes them.
const inv2 = await http("PUT", "/api/v3/repos/sorg/priv/collaborators/soutsider", { pat: pats[MEMBER], body: { permission: "push" } });
const invs2 = await http("GET", "/api/v3/user/repository_invitations?repo=sorg/priv", { pat: pats[OUTSIDER] });
const inv2Id = invs2.json?.[0]?.id;
const early2 = await http("PATCH", `/api/v3/user/repository_invitations/${inv2Id}?repo=sorg/priv`, { pat: pats[OUTSIDER] });
check([201, 204].includes(inv2.status) && early2.status === 403, `F222: accepting without a factor: invite ${inv2.status}, accept ${early2.status}`);
const outsider = await signIn(OUTSIDER);
const outTotp = await addTotp(outsider.cookie);
const ocodes = outTotp.r.json?.recovery_codes ?? [];
const acc2 = await http("PATCH", `/api/v3/user/repository_invitations/${inv2Id}?repo=sorg/priv`, { pat: pats[OUTSIDER] });
const listed = async () => (await http("GET", "/api/v3/repos/sorg/priv/collaborators", { pat: pats[MEMBER] })).json?.some?.((u) => u.login === "soutsider");
check(outTotp.r.status === 200 && acc2.status === 204 && await listed(), `F222: with a factor the collaborator accepts: ${acc2.status}`);
const outDrop = await ui("DELETE", "settings/security/two-factor", { cookie: outsider.cookie, body: { proof: { code: ocodes[0] } } });
check(outDrop.status === 200 && !(await listed()), `F222: dropping the last factor removes the collaborator: ${outDrop.status}, still listed ${await listed()}`);

// ---- 6c. LR-3's review: who may change the password or make a credential ----
// A token never sets the account's password; a session must send the current one. A fine-grained token (a narrow
// github_pat_ minted by the PAT) cannot mint another or add a key, while the classic PAT can.
const NEWPW = "LR-3 review new password";
const exchange0 = (body) => http("POST", "/login/oauth/access_token", { body, form: true });
const byToken = await ui("PUT", "settings/password", { pat: pats[OUTSIDER], body: { password: NEWPW } });
const o2 = await signIn(OUTSIDER);
const noCurrent = await ui("PUT", "settings/password", { cookie: o2.cookie, body: { password: NEWPW } });
const wrongCurrent = await ui("PUT", "settings/password", { cookie: o2.cookie, body: { password: NEWPW, current_password: "not it at all" } });
const oldStill = await ui("POST", "login/session", { body: { login: "soutsider", password: PASSWORD } });
check(byToken.status === 403 && noCurrent.status === 422 && wrongCurrent.status === 422 && oldStill.status === 200,
  `password: by PAT ${byToken.status}, session without current ${noCurrent.status}, wrong current ${wrongCurrent.status}, old still signs in ${oldStill.status}`);
const withCurrent = await ui("PUT", "settings/password", { cookie: o2.cookie, body: { password: NEWPW, current_password: PASSWORD } });
const newIn = await ui("POST", "login/session", { body: { login: "soutsider", password: NEWPW } });
check(withCurrent.status === 204 && newIn.status === 200, `password with the current one: ${withCurrent.status}, new signs in ${newIn.status}`);
const mint = (pat, permissions) => http("POST", "/api/graftyard/v1/user/tokens", { pat,
  body: { owner: "sorg", repositories: ["priv"], permissions, name: "lr3" } });
// smember: an admin with a factor by now; scoder dropped theirs and is barred from the repository (F220).
const narrow = await mint(pats[MEMBER], { metadata: "read" });
const wider = await mint(narrow.json?.token, { administration: "admin", contents: "admin" });
const keyByNarrow = await http("POST", "/api/v3/user/keys", { pat: narrow.json?.token,
  body: { title: "lr3", key: "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGxyM3Jldmlld2tleWJ5dGVzMDEyMzQ1Njc4OWFiY2Rl lr3" } });
check(narrow.status === 201 && wider.status === 403 && keyByNarrow.status === 403,
  `a github_pat_ makes no credential: the PAT mints one (${narrow.status}), it mints a wider one ${wider.status}, adds a key ${keyByNarrow.status}`);

// A ghu_ is held to its App's permissions: an App with `issues: write` only, authorized by the org owner through the
// device flow by smember (an org admin with a factor), creates an issue in the private repository but is refused the
// collaborator invite smember could make.
const appSlug = `lr3-${Date.now().toString(36)}`;
const appShard = (tag, body) => `names:${shard(tag, body)}`;
await mk(appShard("graftyard/names/app-slug/", Buffer.from(appSlug))).catch(() => {});
const claimed = await commit(appShard("graftyard/names/app-slug/", Buffer.from(appSlug)), { ClaimSlug: { slug: appSlug, owner: ORG } });
const appId = claimed?.ok?.out?.App;
const appClient = `Iv1.${appId.toString(16).padStart(16, "0")}`;
await commit(`authz:${ORG}`, { PutApp: { record: { id: appId, slug: appSlug, name: appSlug, client: appClient, keys: [],
  permissions: { issues: "Write", metadata: "Read" }, events: [], webhook: null, webhook_secret: null,
  client_secrets: [], callbacks: [], public: true } } });
await mk(appShard("graftyard/names/app/", be64(appId))).catch(() => {});
await commit(appShard("graftyard/names/app/", be64(appId)), { RegisterApp: { app: appId, owner: ORG } });
await mk(appShard("graftyard/names/client/", Buffer.from(appClient))).catch(() => {});
await commit(appShard("graftyard/names/client/", Buffer.from(appClient)), { RegisterClient: { client: appClient, owner: ORG, app: appId } });
const appDev = await http("POST", "/login/device/code", { body: { client_id: appClient }, form: true });
const appOk = await ui("POST", "login/device/authorize", { cookie: m.cookie, body: { user_code: appDev.json?.user_code, decision: "authorize" } });
const appTok = await exchange0({ client_id: appClient, device_code: appDev.json?.device_code, grant_type: "urn:ietf:params:oauth:grant-type:device_code" });
const ghu = appTok.json?.access_token;
const ghuIssue = await http("POST", "/api/v3/repos/sorg/priv/issues", { pat: ghu, body: { title: "by the App" } });
const ghuAdmin = await http("PUT", "/api/v3/repos/sorg/priv/collaborators/soutsider", { pat: ghu, body: { permission: "admin" } });
const ghuMint = await mint(ghu, { metadata: "read" });
const ghuPw = await ui("PUT", "settings/password", { pat: ghu, body: { password: NEWPW } });
check(appOk.json?.status === "authorized" && /^ghu_/.test(ghu ?? "") && ghuIssue.status === 201 && ghuAdmin.status === 403
  && ghuMint.status === 403 && ghuPw.status === 403,
  `a ghu_ within its App's issues: write: token ${/^ghu_/.test(ghu ?? "")}, issue ${ghuIssue.status}, invite ${ghuAdmin.status}, mint ${ghuMint.status}, password ${ghuPw.status}`);

// ---- 6d. F62: the token settings page ----
// Under a session only. A classic token and a fine-grained one are made, listed with their last eight, regenerated
// and deleted; each value authenticates until its token is regenerated or deleted. Another account's session finds
// neither.
const MINE = (await commit(`authz:${OUTSIDER}`, { CreateRepo: { name: "mine" } }))?.ok?.out?.Repo?.repo;
await mk(`names:${repoShard(MINE)}`).catch(() => {});
await commit(`names:${repoShard(MINE)}`, { RepoOwner: { repo: MINE, owner: OUTSIDER } }, "Exists");
const tc = sessionOf(newIn);
const day = (n) => new Date(Date.now() + n * 86_400_000).toISOString().replace(/\.\d+Z$/, "Z");
const me = (pat) => http("GET", "/api/v3/user", { pat });
const tpByPat = await ui("GET", "settings/tokens", { pat: pats[OUTSIDER] });
const empty = await ui("GET", "settings/tokens", { cookie: tc });
check(tpByPat.status === 403 && empty.status === 200 && Array.isArray(empty.json) && empty.json.length === 0,
  `tokens page: by PAT ${tpByPat.status}, by session ${empty.status} ${JSON.stringify(empty.json)?.slice(0, 80)}`);
const classic = await ui("POST", "settings/tokens", { cookie: tc,
  body: { kind: "classic", note: "ci", expires_at: day(30), scopes: ["repo", "read:org"] } });
const ct = classic.json?.token, cv = classic.json?.value ?? "";
check(classic.status === 201 && /^ghp_/.test(cv) && ct?.token_last_eight === cv.slice(-8) && ct?.note === "ci"
  && JSON.stringify(ct?.scopes) === '["read:org","repo"]' && ct?.expires_at?.startsWith(day(30).slice(0, 10))
  && Math.abs(Date.parse(ct?.created_at) - Date.now()) < 120_000,
  `classic token: ${classic.status} ${JSON.stringify(ct)}`);
const cUser = await me(cv);
check(cUser.status === 200 && cUser.json?.login === "soutsider", `the classic value authenticates: ${cUser.status}`);
const refusals = await Promise.all([
  ui("POST", "settings/tokens", { cookie: tc, body: { kind: "classic", note: "CI", expires_at: null, scopes: [] } }),
  ui("POST", "settings/tokens", { cookie: tc, body: { kind: "classic", note: " ", expires_at: null, scopes: [] } }),
  ui("POST", "settings/tokens", { cookie: tc, body: { kind: "classic", note: "past", expires_at: day(-1), scopes: [] } }),
  ui("POST", "settings/tokens", { cookie: tc, body: { kind: "classic", note: "odd", expires_at: null, scopes: ["nope"] } }),
  ui("POST", "settings/tokens", { cookie: tc, body: { kind: "fine_grained", name: "x", description: "", resource_owner: "sorg",
    expires_at: null, repository_selection: "all", repositories: [], permissions: {} } }),
]);
const fields = refusals.map((r) => `${r.status} ${r.json?.errors?.[0]?.field}/${r.json?.errors?.[0]?.code}`);
check(JSON.stringify(fields) === JSON.stringify(["422 note/already_exists", "422 note/missing_field",
  "422 expires_at/invalid", "422 scopes/invalid", "422 resource_owner/invalid"]), `refusals: ${fields.join(", ")}`);
const fine = await ui("POST", "settings/tokens", { cookie: tc, body: { kind: "fine_grained", name: "deploy",
  description: "for CI", resource_owner: "soutsider", expires_at: null, repository_selection: "selected",
  repositories: ["soutsider/mine"], permissions: { contents: "read", metadata: "read" } } });
const ft = fine.json?.token, fv = fine.json?.value ?? "";
check(fine.status === 201 && /^github_pat_/.test(fv) && ft?.token_last_eight === fv.slice(-8) && ft?.name === "deploy"
  && ft?.description === "for CI" && ft?.resource_owner === "soutsider" && ft?.repository_selection === "selected"
  && JSON.stringify(ft?.repositories) === '["soutsider/mine"]' && ft?.permissions?.contents === "read"
  && ft?.expires_at === null, `fine-grained token: ${fine.status} ${JSON.stringify(ft)}`);
const fUser = await me(fv);
const list1 = await ui("GET", "settings/tokens", { cookie: tc });
check(fUser.status === 200 && list1.json?.length === 2
  && list1.json.map((t) => t.token_last_eight).sort().join() === [ct?.token_last_eight, ft?.token_last_eight].sort().join(),
  `the list: ${fUser.status}, ${JSON.stringify(list1.json?.map((t) => [t.kind, t.token_last_eight]))}`);
const regen = await ui("POST", `settings/tokens/${ct?.id}/regenerate`, { cookie: tc, body: { expires_at: day(7) } });
const rv = regen.json?.value ?? "";
const [oldVal, newVal] = [await me(cv), await me(rv)];
const list2 = await ui("GET", "settings/tokens", { cookie: tc });
const tpAgain = list2.json?.find?.((t) => t.kind === "classic");
check(regen.status === 200 && /^ghp_/.test(rv) && rv !== cv && oldVal.status === 401 && newVal.status === 200
  && list2.json?.length === 2 && tpAgain?.note === "ci" && tpAgain?.token_last_eight === rv.slice(-8)
  && JSON.stringify(tpAgain?.scopes) === '["read:org","repo"]' && tpAgain?.expires_at?.startsWith(day(7).slice(0, 10)),
  `regenerate: ${regen.status}, old value ${oldVal.status}, new value ${newVal.status}, ${JSON.stringify(tpAgain)}`);
const tpCoder = await signIn(CODER);
const tpForeign = await ui("DELETE", `settings/tokens/${ft?.id}`, { cookie: tpCoder.cookie });
const tpGone = await ui("DELETE", `settings/tokens/${ft?.id}`, { cookie: tc });
const tpTwice = await ui("DELETE", `settings/tokens/${ft?.id}`, { cookie: tc });
const [fAfter, list3] = [await me(fv), await ui("GET", "settings/tokens", { cookie: tc })];
check(tpForeign.status === 404 && tpGone.status === 204 && tpTwice.status === 404 && fAfter.status === 401
  && list3.json?.length === 1 && list3.json[0].kind === "classic",
  `delete: another account ${tpForeign.status}, owner ${tpGone.status}, again ${tpTwice.status}, value after ${fAfter.status}, left ${list3.json?.length}`);

// ---- 6e. F62: the security log ----
// soutsider's own history from its Identity chain, newest first, under a session only. Read from a follower, so the
// newest entry may take a moment to reach it.
const slByPat = await ui("GET", "settings/security-log", { pat: pats[OUTSIDER] });
let sl;
for (let i = 0; i < 20; i++) {
  sl = await ui("GET", "settings/security-log", { cookie: tc });
  if (sl.json?.some?.((e) => e.action === "personal_access_token.destroy")) break;
  await sleep(500);
}
const slActions = new Set((sl.json ?? []).map((e) => e.action));
const slWant = ["user.login", "two_factor_authentication.add_factor", "two_factor_authentication.enabled",
  "two_factor_authentication.remove_factor", "two_factor_authentication.disabled", "user.change_password",
  "oauth_access.create", "oauth_access.destroy", "personal_access_token.create", "personal_access_token.destroy"];
const slTimes = (sl.json ?? []).map((e) => Date.parse(e.created_at));
check(slByPat.status === 403 && sl.status === 200 && slWant.every((a) => slActions.has(a))
  && slTimes.every((t, i) => i === 0 || t <= slTimes[i - 1]) && sl.json.every((e) => e.actor === "soutsider"),
  `security log: by PAT ${slByPat.status}, by session ${sl.status}, missing ${slWant.filter((a) => !slActions.has(a))}`);
const slPat = await ui("GET", `settings/security-log?q=${encodeURIComponent("action:personal_access_token")}`, { cookie: tc });
const slOther = await ui("GET", "settings/security-log", { cookie: tpCoder.cookie });
check(JSON.stringify(slPat.json?.map((e) => e.action)) === '["personal_access_token.destroy","personal_access_token.create"]'
  && slPat.json[1].detail === "deploy" && !slOther.json?.some?.((e) => e.action.startsWith("personal_access_token")),
  `security log filter: ${JSON.stringify(slPat.json?.map((e) => [e.action, e.detail]))}, scoder's shows none of them`);

// ---- 6f. F62: the authorized GitHub Apps ----
// smember authorized 6c's App through the device flow; the page lists it under a session only, another account's
// session finds nothing to revoke, and revoking it stops its ghu_ and drops it from the list.
const apByPat = await ui("GET", "settings/applications/apps", { pat: pats[MEMBER] });
const apList = await ui("GET", "settings/applications/apps", { cookie: m.cookie });
const apRow = apList.json?.find?.((a) => a.slug === appSlug);
check(apByPat.status === 403 && apList.status === 200 && apRow?.name === appSlug && apRow?.owner?.login === "sorg"
  && apRow?.permissions?.issues === "write" && Math.abs(Date.parse(apRow?.authorized_at) - Date.now()) < 600_000,
  `authorized Apps: by PAT ${apByPat.status}, by session ${apList.status} ${JSON.stringify(apRow)}`);
const apForeign = await ui("DELETE", `settings/applications/apps/${appSlug}`, { cookie: tpCoder.cookie });
const apGhuBefore = await repo(ghu);
const apRevoke = await ui("DELETE", `settings/applications/apps/${appSlug}`, { cookie: m.cookie });
await sleep(11_000); // past READ_CACHE, which a read may answer from with the row it held before the revoke
const [apGhuAfter, apAgain, apList2] = [await repo(ghu),
  await ui("DELETE", `settings/applications/apps/${appSlug}`, { cookie: m.cookie }),
  await ui("GET", "settings/applications/apps", { cookie: m.cookie })];
check(apForeign.status === 404 && apGhuBefore.status === 200 && apRevoke.status === 204 && apGhuAfter.status === 401
  && apAgain.status === 404 && !apList2.json?.some?.((a) => a.slug === appSlug),
  `revoke: another account ${apForeign.status}, ghu_ before ${apGhuBefore.status}, revoke ${apRevoke.status}, ghu_ after ${apGhuAfter.status}, again ${apAgain.status}, listed ${apList2.json?.length}`);

// ---- 6g. F62: the OAuth Apps page ----
// smember registers an OAuth app under a session, edits it, and adds secrets; a secret exchanges the web flow's code
// for a gho_ until it is deleted, and the app's delete leaves its client unknown. soutsider's session finds none of it.
const oaByPat = await ui("GET", "settings/oauth-apps", { pat: pats[MEMBER] });
const oaInput = { name: "Sign-in Bed CI", description: "Builds", homepage_url: "https://ci.example",
  callback_url: "http://127.0.0.1:43118/cb", device_flow: false };
const oaBlank = await ui("POST", "settings/oauth-apps", { cookie: m.cookie, body: { ...oaInput, name: "  " } });
const oaHome = await ui("POST", "settings/oauth-apps", { cookie: m.cookie, body: { ...oaInput, homepage_url: "ci.example" } });
const oaMade = await ui("POST", "settings/oauth-apps", { cookie: m.cookie, body: oaInput });
const oa = oaMade.json ?? {};
const oaDup = await ui("POST", "settings/oauth-apps", { cookie: m.cookie, body: { ...oaInput, name: "sign-in bed ci" } });
const oaErr = (r) => `${r.status} ${r.json?.errors?.[0]?.field}:${r.json?.errors?.[0]?.code}`;
check(oaByPat.status === 403 && oaErr(oaBlank) === "422 name:missing_field" && oaErr(oaHome) === "422 homepage_url:invalid"
  && oaMade.status === 201 && /^Ov23li[0-9a-f]{14}$/.test(oa.client_id ?? "") && oa.owner?.login === "smember"
  && oa.users === 0 && oa.secrets?.length === 0 && oa.description === "Builds" && oaErr(oaDup) === "422 name:already_exists",
  `create: by PAT ${oaByPat.status}, blank ${oaErr(oaBlank)}, homepage ${oaErr(oaHome)}, made ${oaMade.status} ${oa.client_id}, same name ${oaErr(oaDup)}`);
const [oaList, oaForeign] = [await ui("GET", "settings/oauth-apps", { cookie: m.cookie }),
  await ui("GET", `settings/oauth-apps/${oa.client_id}`, { cookie: tc })];
const oaEdit = await ui("PATCH", `settings/oauth-apps/${oa.client_id}`, { cookie: m.cookie,
  body: { ...oaInput, description: "Builds and deploys", callback_url: "http://127.0.0.1:43119/cb" } });
check(oaList.json?.some?.((a) => a.client_id === oa.client_id) && oaForeign.status === 404 && oaEdit.status === 200
  && oaEdit.json?.description === "Builds and deploys" && oaEdit.json?.callback_url === "http://127.0.0.1:43119/cb"
  && oaEdit.json?.created_at === oa.created_at && Date.parse(oaEdit.json?.updated_at) >= Date.parse(oa.updated_at),
  `list and edit: listed ${oaList.json?.length}, another account ${oaForeign.status}, edit ${oaEdit.status} ${oaEdit.json?.callback_url}`);
const oaS1 = await ui("POST", `settings/oauth-apps/${oa.client_id}/secrets`, { cookie: m.cookie });
const oaS2 = await ui("POST", `settings/oauth-apps/${oa.client_id}/secrets`, { cookie: m.cookie });
const oaS3 = await ui("POST", `settings/oauth-apps/${oa.client_id}/secrets`, { cookie: m.cookie });
const oaV1 = oaS1.json?.value ?? "";
check(oaS1.status === 201 && /^[0-9a-f]{40}$/.test(oaV1) && oaS1.json?.secret?.last_eight === oaV1.slice(-8) && oaS2.status === 201
  && oaS3.status === 422, `secrets: ${oaS1.status} last eight ${oaS1.json?.secret?.last_eight === oaV1.slice(-8)}, second ${oaS2.status}, third ${oaS3.status}`);
// The web flow against the new client: consent, then the code with each secret.
const oaFlow = async () => {
  const q = { client_id: oa.client_id, redirect_uri: "http://127.0.0.1:43119/cb", scope: "repo", state: "g" };
  const y = await ui("POST", "oauth/authorize", { cookie: m.cookie, body: { ...q, decision: "authorize" } });
  return new URL(y.json?.redirect_to ?? "http://x/").searchParams.get("code");
};
const oaWrong = await exchange0({ client_id: oa.client_id, client_secret: "0".repeat(40), code: await oaFlow() });
const oaGood = await exchange0({ client_id: oa.client_id, client_secret: oaV1, code: await oaFlow() });
const oaGoodUser = await http("GET", "/api/v3/user", { pat: oaGood.json?.access_token });
check(!oaWrong.json?.access_token && /^gho_/.test(oaGood.json?.access_token ?? "") && oaGoodUser.json?.login === "smember",
  `the secret exchanges a code: wrong ${oaWrong.json?.error}, right ${oaGoodUser.json?.login}`);
const oaDelSecret = await ui("DELETE", `settings/oauth-apps/${oa.client_id}/secrets/${oaS1.json?.secret?.id}`, { cookie: m.cookie });
const oaAfter = (await ui("GET", `settings/oauth-apps/${oa.client_id}`, { cookie: m.cookie })).json;
const oaStale = await exchange0({ client_id: oa.client_id, client_secret: oaV1, code: await oaFlow() });
const oaOther = await exchange0({ client_id: oa.client_id, client_secret: oaS2.json?.value, code: await oaFlow() });
check(oaDelSecret.status === 204 && oaAfter?.secrets?.length === 1 && !oaStale.json?.access_token && /^gho_/.test(oaOther.json?.access_token ?? ""),
  `secret delete: ${oaDelSecret.status}, left ${oaAfter?.secrets?.length}, old value ${oaStale.json?.error}, other ${Boolean(oaOther.json?.access_token)}`);
const oaDelForeign = await ui("DELETE", `settings/oauth-apps/${oa.client_id}`, { cookie: tc });
const oaDel = await ui("DELETE", `settings/oauth-apps/${oa.client_id}`, { cookie: m.cookie });
const [oaGone, oaConsent] = [await ui("GET", `settings/oauth-apps/${oa.client_id}`, { cookie: m.cookie }),
  await ui("GET", `oauth/authorize?${new URLSearchParams({ client_id: oa.client_id, redirect_uri: "http://127.0.0.1:43119/cb" })}`, { cookie: m.cookie })];
check(oaDelForeign.status === 404 && oaDel.status === 204 && oaGone.status === 404 && oaConsent.status === 404,
  `app delete: another account ${oaDelForeign.status}, owner ${oaDel.status}, read after ${oaGone.status}, consent after ${oaConsent.status}`);

// ---- 6h. F62: rename and delete ----
// Two fresh users so earlier sections are untouched: srename (a factor and a repository) renames to srenamed, and
// sclaimer takes the freed name, then deletes its own account.
const RENAMER = 7300007, CLAIMER = 7300008;
for (const [a, login] of [[RENAMER, "srename"], [CLAIMER, "sclaimer"]]) {
  LOGINS[a] = login;
  for (const ch of new Set([`names:${accountShard(a)}`, `names:${loginShard(login)}`])) await mk(ch);
  await commit(`names:${accountShard(a)}`, { PutAccount: { id: a, suspended: false, sessions_not_before: 0 } });
  await commit(`names:${accountShard(a)}`, { InitPlacement: { owner: a, record: TRI } }, "RecordExists");
  await commit(`names:${loginShard(login)}`, { ClaimLogin: { login, kind: "User", account: a } });
  await commit(`names:${accountShard(a)}`, { SetAccountLogin: { account: a, login } });
  await commit(`authz:${a}`, { Open: { kind: "User", enterprise: null } });
  await commit(`identity:${a}`, { Create: { login, kind: "User", created: Date.now() } }, "AlreadyCreated");
  await commit(`identity:${a}`, { SetPassword: { hash: passwordHash(PASSWORD) } });
  const t = token();
  await mk(`tokens:${t.shard}`).catch(() => {});
  await commit(`tokens:${t.shard}`, { Store: { hash: t.hash, kind: "Pat", account: a, scopes: 1, expires: null } });
  pats[a] = t.text;
}
for (const ch of [`names:${loginShard("srenamed")}`]) await mk(ch).catch(() => {});
const RMINE = (await commit(`authz:${RENAMER}`, { CreateRepo: { name: "rmine" } }))?.ok?.out?.Repo?.repo;
await mk(`names:${repoShard(RMINE)}`).catch(() => {});
await commit(`names:${repoShard(RMINE)}`, { RepoOwner: { repo: RMINE, owner: RENAMER } }, "Exists");
const rn = await signIn(RENAMER);
const rnTotp = await addTotp(rn.cookie);
const rnCodes = rnTotp.r.json?.recovery_codes ?? [];
const rnSign = await ui("POST", "login/session", { body: { login: "srename", password: PASSWORD } });
const rnIn = await ui("POST", "login/two-factor", { body: { login: "srename", attempt: rnSign.json?.attempt, code: rnCodes[0] } });
const rc = sessionOf(rnIn);
const errOf = (r) => `${r.status} ${r.json?.errors?.[0]?.field ?? ""}:${r.json?.errors?.[0]?.code ?? ""}`;
const rename = (body, o = { cookie: rc }) => ui("PATCH", "settings/account/login", { ...o, body });
const rnByPat = await rename({ login: "srenamed", current_password: PASSWORD, code: rnCodes[1] }, { pat: pats[RENAMER] });
const rnNoPw = await rename({ login: "srenamed", code: rnCodes[1] });
const rnNoCode = await rename({ login: "srenamed", current_password: PASSWORD });
const rnTaken = await rename({ login: "smember", current_password: PASSWORD, code: rnCodes[1] });
const rnSame = await rename({ login: "SRename", current_password: PASSWORD, code: rnCodes[2] });
check(rnTotp.r.status === 200 && rc && rnByPat.status === 403 && errOf(rnNoPw) === "422 current_password:invalid"
  && rnNoCode.status === 422 && errOf(rnTaken) === "422 login:already_exists" && errOf(rnSame) === "422 login:unchanged",
  `rename refusals: by PAT ${rnByPat.status}, no password ${errOf(rnNoPw)}, no code ${rnNoCode.status}, taken ${errOf(rnTaken)}, same ${errOf(rnSame)}`);
const renamed = await rename({ login: "srenamed", current_password: PASSWORD, code: rnCodes[3] });
await sleep(11_000); // past READ_CACHE, so no isolate answers from the old login's cached holder
// F408: the API answers the old path with GHES's redirect to `/repositories/{id}` (301 for a read, 307 for a write,
// tail and query kept), which reads the same repository under its new name; an anonymous caller gets the private
// repository's 404, not the redirect.
const [oldRepo, oldIssues, oldWrite, oldAnon, byId, newRepo, oldProfile, newProfile] = [
  await http("GET", "/api/v3/repos/srename/rmine", { pat: pats[RENAMER] }),
  await http("GET", "/api/v3/repos/srename/rmine/issues?state=all", { pat: pats[RENAMER] }),
  await http("POST", "/api/v3/repos/srename/rmine/issues", { pat: pats[RENAMER], body: { title: "t" } }),
  await http("GET", "/api/v3/repos/srename/rmine"),
  await http("GET", `/api/v3/repositories/${RMINE}`, { pat: pats[RENAMER] }),
  await http("GET", "/api/v3/repos/srenamed/rmine", { pat: pats[RENAMER] }),
  await http("GET", "/api/v3/users/srename"), await http("GET", "/api/v3/users/srenamed")];
const loc = (r) => r.json?.url ?? "";
const movedOk = oldRepo.status === 301 && oldRepo.json?.message === "Moved Permanently" && loc(oldRepo).endsWith(`/api/v3/repositories/${RMINE}`)
  && oldIssues.status === 301 && loc(oldIssues).endsWith(`/repositories/${RMINE}/issues?state=all`)
  && oldWrite.status === 307 && loc(oldWrite).endsWith(`/repositories/${RMINE}/issues`) && oldAnon.status === 404
  && byId.status === 200 && byId.json?.full_name === "srenamed/rmine" && newRepo.status === 200;
// git's advertisement under the old name reaches the repository as under the new one (this bed runs no git cache,
// so both bodies are the shard's error; the status is the route's).
const adv = (owner) => fetch(`${F}/${owner}/rmine.git/info/refs?service=git-upload-pack`, { headers: { "x-cw-host": "1",
  "user-agent": "git/2.43", authorization: "Basic " + Buffer.from(`x:${pats[RENAMER]}`).toString("base64") } })
  .then((r) => r.status);
const [advOld, advNew] = [await adv("srename"), await adv("srenamed")];
const newSign = await ui("POST", "login/session", { body: { login: "srenamed", password: PASSWORD } });
const oldSign = await ui("POST", "login/session", { body: { login: "srename", password: PASSWORD } });
check(renamed.status === 200 && renamed.json?.login === "srenamed" && movedOk
  && oldProfile.status === 404 && newProfile.status === 200 && newSign.status === 200 && newSign.json?.attempt && oldSign.status === 401
  && advOld === 200 && advNew === 200,
  `rename: ${renamed.status} ${renamed.json?.login}, git advertisement old ${advOld} new ${advNew}, old repo path ${oldRepo.status} ${loc(oldRepo)}, issues ${oldIssues.status} ${loc(oldIssues)}, write ${oldWrite.status}, anonymous ${oldAnon.status}, by id ${byId.status} ${byId.json?.full_name}, new ${newRepo.status}, old profile ${oldProfile.status}, new profile ${newProfile.status}, new login ${newSign.status}, old login ${oldSign.status}`);
// A repository rename's `Alias` redirects the same way, and git serves it in place.
await commit(`authz:${RENAMER}`, { RenameRepo: { from: "rmine", to: "rmine2" } });
await sleep(11_000);
const [aliasApi, aliasNew] = [await http("GET", "/api/v3/repos/srenamed/rmine", { pat: pats[RENAMER] }),
  await http("GET", "/api/v3/repos/srenamed/rmine2", { pat: pats[RENAMER] })];
const advRepo = (owner, name) => fetch(`${F}/${owner}/${name}.git/info/refs?service=git-upload-pack`, { headers: { "x-cw-host": "1",
  "user-agent": "git/2.43", authorization: "Basic " + Buffer.from(`x:${pats[RENAMER]}`).toString("base64") } }).then((r) => r.status);
const aliasGit = await advRepo("srenamed", "rmine");
check(aliasApi.status === 301 && loc(aliasApi).endsWith(`/repositories/${RMINE}`) && aliasNew.status === 200
  && aliasNew.json?.full_name === "srenamed/rmine2" && aliasGit === 200,
  `repository rename: old name ${aliasApi.status} ${loc(aliasApi)}, new name ${aliasNew.status} ${aliasNew.json?.full_name}, git old name ${aliasGit}`);
// sclaimer takes the freed name; the old repository path is then theirs, and 404.
const cl = await signIn(CLAIMER);
const reclaimed = await rename({ login: "srename", current_password: PASSWORD }, { cookie: cl.cookie });
await sleep(11_000);
const oldAfter = await http("GET", "/api/v3/repos/srename/rmine", { pat: pats[RENAMER] });
const advAfter = await adv("srename");
const newPath = await http("GET", "/api/v3/repos/srenamed/rmine2", { pat: pats[RENAMER] });
check(reclaimed.status === 200 && reclaimed.json?.login === "srename" && oldAfter.status === 404 && advAfter === 404
  && newPath.status === 200,
  `the freed name claimed: ${reclaimed.status}, old repo path then ${oldAfter.status}, old git path ${advAfter}, new path ${newPath.status}`);
// sclaimer (now srename, no factor) deletes its own account.
const del = (body, o = { cookie: cl.cookie }) => ui("DELETE", "settings/account", { ...o, body });
const good = { confirm_login: "srename", confirm_phrase: "delete my account", current_password: PASSWORD };
const dByPat = await del(good, { pat: pats[CLAIMER] });
const dWho = await del({ ...good, confirm_login: "sclaimer" });
const dPhrase = await del({ ...good, confirm_phrase: "delete account" });
const dPw = await del({ ...good, current_password: "not it at all" });
check(dByPat.status === 403 && errOf(dWho) === "422 confirm_login:invalid" && errOf(dPhrase) === "422 confirm_phrase:invalid"
  && errOf(dPw) === "422 current_password:invalid",
  `delete refusals: by PAT ${dByPat.status}, old username ${errOf(dWho)}, phrase ${errOf(dPhrase)}, password ${errOf(dPw)}`);
const deleted = await del(good);
await sleep(11_000);
const [dPat, dSession, dSign] = [await http("GET", "/api/v3/user", { pat: pats[CLAIMER] }),
  await ui("GET", "settings/tokens", { cookie: cl.cookie }), await ui("POST", "login/session", { body: { login: "srename", password: PASSWORD } })];
check(deleted.status === 202 && !Number.isNaN(Date.parse(deleted.json?.deleted_at)) && dPat.status === 401 && dSession.status === 401
  && dSign.status !== 200,
  `delete: ${deleted.status}, PAT after ${dPat.status}, session after ${dSession.status}, sign-in after ${dSign.status}`);

// ---- 6i. F62: the GitHub Apps page ----
// smember registers an App through the manifest create, generates a key whose PEM signs App JWTs GET /app accepts,
// rotates it, edits the App, and deletes it; the last key cannot go, and the slug is free again after the delete.
const gaJwt = (pem, app) => {
  const b64u = (v) => Buffer.from(typeof v === "string" ? v : JSON.stringify(v)).toString("base64url");
  const now = Math.floor(Date.now() / 1000);
  const data = `${b64u({ alg: "RS256", typ: "JWT" })}.${b64u({ iat: now - 60, exp: now + 540, iss: app })}`;
  return `${data}.${createSign("RSA-SHA256").update(data).sign(pem).toString("base64url")}`;
};
const gaFinger = (pem) => `SHA256:${createHash("sha256").update(createPublicKey(pem).export({ type: "spki", format: "der" })).digest("base64")}`;
const gaApp = (pem, app) => http("GET", "/api/v3/app", { pat: gaJwt(pem, app) });
const gaName = `Bed App ${Date.now().toString(36)}`;
const gaManifest = { name: gaName, description: "Signs things", homepage_url: "https://bed.example", callback_urls: [],
  request_oauth_on_install: false, setup_url: "https://bed.example/setup", setup_on_update: true,
  hook_attributes: { active: false, url: "", secret: "" }, permissions: { issues: "write" }, events: [], public: false };
const gaByPat = await ui("GET", "settings/apps", { pat: pats[MEMBER] });
const gaMade = await ui("POST", "settings/apps", { cookie: m.cookie, body: gaManifest });
const gaSlug = gaMade.json?.slug;
const gaOne = await ui("GET", `settings/apps/${gaSlug}`, { cookie: m.cookie });
const ga = gaOne.json ?? {};
const [gaList, gaForeign] = [await ui("GET", "settings/apps", { cookie: m.cookie }),
  await ui("GET", `settings/apps/${gaSlug}`, { cookie: tc })];
check(gaByPat.status === 403 && gaMade.status === 201 && gaOne.status === 200 && ga.description === "Signs things"
  && ga.homepage_url === "https://bed.example" && ga.setup_url === "https://bed.example/setup" && ga.setup_on_update === true
  && ga.keys?.length === 0 && ga.permissions?.issues === "write" && ga.owner?.login === "smember"
  && gaList.json?.some?.((a) => a.slug === gaSlug) && gaForeign.status === 404,
  `create: by PAT ${gaByPat.status}, made ${gaMade.status} ${gaSlug}, read ${gaOne.status} ${ga.description}/${ga.setup_url}, keys ${ga.keys?.length}, another account ${gaForeign.status}`);
const gaK1 = await ui("POST", `settings/apps/${gaSlug}/keys`, { cookie: m.cookie });
const pem1 = gaK1.json?.pem ?? "";
const gaK1App = await gaApp(pem1, ga.id);
const gaLast = await ui("DELETE", `settings/apps/${gaSlug}/keys/${gaK1.json?.key?.id}`, { cookie: m.cookie });
check(gaK1.status === 201 && pem1.startsWith("-----BEGIN RSA PRIVATE KEY-----") && gaK1.json?.key?.fingerprint === gaFinger(pem1)
  && gaK1App.status === 200 && gaK1App.json?.slug === gaSlug && gaLast.status === 422 && gaLast.json?.errors?.[0]?.resource === "IntegrationKey",
  `first key: ${gaK1.status}, PKCS#1 ${pem1.startsWith("-----BEGIN RSA PRIVATE KEY-----")}, fingerprint as openssl's ${gaK1.json?.key?.fingerprint === gaFinger(pem1)}, GET /app ${gaK1App.status}, last key's delete ${gaLast.status}`);
const gaK2 = await ui("POST", `settings/apps/${gaSlug}/keys`, { cookie: m.cookie });
const pem2 = gaK2.json?.pem ?? "";
const gaDel1 = await ui("DELETE", `settings/apps/${gaSlug}/keys/${gaK1.json?.key?.id}`, { cookie: m.cookie });
const [gaOld, gaNew] = [await gaApp(pem1, ga.id), await gaApp(pem2, ga.id)];
const gaKeys = (await ui("GET", `settings/apps/${gaSlug}`, { cookie: m.cookie })).json?.keys ?? [];
check(gaK2.status === 201 && gaDel1.status === 204 && gaOld.status === 401 && gaNew.status === 200 && gaKeys.length === 1
  && gaKeys[0].id === gaK2.json?.key?.id,
  `rotation: second key ${gaK2.status}, first deleted ${gaDel1.status}, old PEM ${gaOld.status}, new PEM ${gaNew.status}, keys ${gaKeys.length}`);
const gaErr = (r) => `${r.status} ${r.json?.errors?.[0]?.field}:${r.json?.errors?.[0]?.code}`;
const gaHome = await ui("PATCH", `settings/apps/${gaSlug}`, { cookie: m.cookie, body: { homepage_url: "bed.example" } });
const gaEvents = await ui("PATCH", `settings/apps/${gaSlug}`, { cookie: m.cookie, body: { events: ["issues"] } });
const gaEdit = await ui("PATCH", `settings/apps/${gaSlug}`, { cookie: m.cookie,
  body: { ...gaManifest, name: `${gaName} 2`, description: "Signs more", permissions: { issues: "read", contents: "read" } } });
check(gaErr(gaHome) === "422 homepage_url:invalid" && gaErr(gaEvents) === "422 events:invalid" && gaEdit.status === 200
  && gaEdit.json?.name === `${gaName} 2` && gaEdit.json?.slug === gaSlug && gaEdit.json?.description === "Signs more"
  && gaEdit.json?.permissions?.contents === "read" && gaEdit.json?.created_at === ga.created_at && gaEdit.json?.keys?.length === 1,
  `edit: bad homepage ${gaErr(gaHome)}, events without a hook ${gaErr(gaEvents)}, edit ${gaEdit.status} ${gaEdit.json?.name} keeps ${gaEdit.json?.slug}`);
const gaDelForeign = await ui("DELETE", `settings/apps/${gaSlug}`, { cookie: tc });
const gaDel = await ui("DELETE", `settings/apps/${gaSlug}`, { cookie: m.cookie });
const [gaGone, gaJwtGone] = [await ui("GET", `settings/apps/${gaSlug}`, { cookie: m.cookie }), await gaApp(pem2, ga.id)];
const gaAgain = await ui("POST", "settings/apps", { cookie: m.cookie, body: gaManifest });
check(gaDelForeign.status === 404 && gaDel.status === 204 && gaGone.status === 404 && gaJwtGone.status === 401
  && gaAgain.status === 201 && gaAgain.json?.slug === gaSlug,
  `delete: another account ${gaDelForeign.status}, owner ${gaDel.status}, read after ${gaGone.status}, JWT after ${gaJwtGone.status}, the name again ${gaAgain.status}`);

// ---- 6j. F387 and F388: a step-up assertion proves one change, and the session in use signs out ----
// A fresh user, sstepup, registers a security key that keeps no signature counter (WebAuthn allows 0 every time), as
// a browser's `navigator.credentials` would through a software P-256 key. One step-up assertion proves new recovery
// codes; the same assertion again, inside the same 5-minute bucket, proves nothing, since the change it proved moved
// the challenge (F387). Then `DELETE /_t/ui/login/session` ends the session in use: its cookie signs nothing in after,
// another session of the account still does, and a token is refused (F388).
const STEPUP = 7300009;
LOGINS[STEPUP] = "sstepup";
for (const ch of new Set([`names:${accountShard(STEPUP)}`, `names:${loginShard("sstepup")}`])) await mk(ch);
await commit(`names:${accountShard(STEPUP)}`, { PutAccount: { id: STEPUP, suspended: false, sessions_not_before: 0 } });
await commit(`names:${accountShard(STEPUP)}`, { InitPlacement: { owner: STEPUP, record: TRI } }, "RecordExists");
await commit(`names:${loginShard("sstepup")}`, { ClaimLogin: { login: "sstepup", kind: "User", account: STEPUP } });
await commit(`names:${accountShard(STEPUP)}`, { SetAccountLogin: { account: STEPUP, login: "sstepup" } });
await commit(`authz:${STEPUP}`, { Open: { kind: "User", enterprise: null } });
await commit(`identity:${STEPUP}`, { Create: { login: "sstepup", kind: "User", created: Date.now() } }, "AlreadyCreated");
await commit(`identity:${STEPUP}`, { SetPassword: { hash: passwordHash(PASSWORD) } });
{
  const t = token();
  await mk(`tokens:${t.shard}`).catch(() => {});
  await commit(`tokens:${t.shard}`, { Store: { hash: t.hash, kind: "Pat", account: STEPUP, scopes: 1, expires: null } });
  pats[STEPUP] = t.text;
}
const RP = "cw.example", ORIGIN = `https://${RP}`;
const ub64 = (s) => Buffer.from(s, "base64url");
const key = generateKeyPairSync("ec", { namedCurve: "P-256" });
const jwk = key.publicKey.export({ format: "jwk" });
const credId = randomBytes(16);
const cdj = (type, challenge) => Buffer.from(JSON.stringify({ type, challenge, origin: ORIGIN }));
const authData = (flags, attested = Buffer.alloc(0)) =>
  Buffer.concat([createHash("sha256").update(RP).digest(), Buffer.from([flags]), Buffer.alloc(4), attested]);
function attestationObject() {
  // COSE_Key {1: 2, 3: -7, -1: 1, -2: x, -3: y}; attestation "none"; signature counter 0.
  const cose = Buffer.concat([Buffer.from([0xa5, 0x01, 0x02, 0x03, 0x26, 0x20, 0x01, 0x21, 0x58, 0x20]), ub64(jwk.x),
    Buffer.from([0x22, 0x58, 0x20]), ub64(jwk.y)]);
  const len = Buffer.alloc(2); len.writeUInt16BE(credId.length);
  const a = authData(0x41, Buffer.concat([Buffer.alloc(16), len, credId, cose]));
  const alen = Buffer.alloc(2); alen.writeUInt16BE(a.length);
  return Buffer.concat([Buffer.from([0xa3, 0x63]), Buffer.from("fmt"), Buffer.from([0x64]), Buffer.from("none"),
    Buffer.from([0x67]), Buffer.from("attStmt"), Buffer.from([0xa0, 0x68]), Buffer.from("authData"),
    Buffer.from([0x59]), alen, a]);
}
function assertion(challenge) {
  const a = authData(0x01), c = cdj("webauthn.get", challenge);
  const sig = createSign("SHA256").update(Buffer.concat([a, createHash("sha256").update(c).digest()])).sign(key.privateKey);
  return { credential: credId.toString("base64url"), authenticator_data: a.toString("base64url"),
    client_data: c.toString("base64url"), signature: sig.toString("base64url") };
}
const su = await signIn(STEPUP);
const opts = await ui("POST", "settings/security/webauthn/options", { cookie: su.cookie });
const reg = await ui("POST", "settings/security/webauthn", { cookie: su.cookie, body: { name: "counterless",
  attestation_object: attestationObject().toString("base64url"), client_data: cdj("webauthn.create", opts.json?.challenge).toString("base64url") } });
check(reg.status === 200 && reg.json?.security?.two_factor?.enabled, `F387: a counterless key registers: ${reg.status} ${reg.json?.message ?? ""}`);
const sec1 = await ui("GET", "settings/security", { cookie: su.cookie });
const ch1 = sec1.json?.two_factor?.methods?.webauthn?.challenge;
const proof1 = { webauthn: assertion(ch1) };
const firstStep = await ui("POST", "settings/security/recovery-codes", { cookie: su.cookie, body: { proof: proof1 } });
const replayed = await ui("POST", "settings/security/recovery-codes", { cookie: su.cookie, body: { proof: proof1 } });
const sec2 = await ui("GET", "settings/security", { cookie: su.cookie });
const ch2 = sec2.json?.two_factor?.methods?.webauthn?.challenge;
const fresh = await ui("POST", "settings/security/recovery-codes", { cookie: su.cookie, body: { proof: { webauthn: assertion(ch2) } } });
check(firstStep.status === 200 && replayed.status === 422 && ch2 && ch2 !== ch1 && fresh.status === 200,
  `F387: one step-up assertion proves one change: first ${firstStep.status}, the same again ${replayed.status}, a new challenge ${ch2 !== ch1}, its assertion ${fresh.status}`);

const stepCode = fresh.json?.recovery_codes?.[0];
const su1 = await signIn(STEPUP), su2 = await signIn(STEPUP);
const ux = (r, code) => ui("POST", "login/two-factor", { body: { login: "sstepup", attempt: r.r.json?.attempt, code } });
const c1 = sessionOf(await ux(su1, stepCode)), c2 = sessionOf(await ux(su2, fresh.json?.recovery_codes?.[1]));
const outByPat = await ui("DELETE", "login/session", { pat: pats[STEPUP] });
const outNow = await http("DELETE", "/_t/ui/login/session", { cookie: c1 });
const cleared = outNow.cookies.some((k) => k.startsWith("__Host-gy_session=;") && /Max-Age=0/.test(k));
const afterOut = await ui("GET", "settings/security", { cookie: c1 });
const other = await ui("GET", "settings/security", { cookie: c2 });
const outAgain = await ui("DELETE", "login/session", { cookie: c1 });
check(c1 && c2 && outByPat.status === 403 && outNow.status === 204 && cleared && afterOut.status === 401 && other.status === 200 && outAgain.status === 401,
  `F388: sign out: by PAT ${outByPat.status}, the session ${outNow.status} (cookie cleared ${cleared}), it after ${afterOut.status}, another session ${other.status}, again ${outAgain.status}`);

// ---- 6k. F62: installations ----
// smember registers a public App with a key; soutsider installs it on its own account, configures and uninstalls it.
const inName = `Bed Public ${Date.now().toString(36)}`;
const inMade = await ui("POST", "settings/apps", { cookie: m.cookie, body: { ...gaManifest, name: inName, public: true,
  permissions: { contents: "read", metadata: "read" } } });
const inSlug = inMade.json?.slug;
const inApp = (await ui("GET", `settings/apps/${inSlug}`, { cookie: m.cookie })).json ?? {};
const inPem = (await ui("POST", `settings/apps/${inSlug}/keys`, { cookie: m.cookie })).json?.pem ?? "";
const inBody = (slug, selection, ids) => ({ app_slug: slug, account: "soutsider", repository_selection: selection, repository_ids: ids });
const inErr = (r) => `${r.status} ${r.json?.errors?.[0]?.field}:${r.json?.errors?.[0]?.code}`;
const [inByPat, inPrivate, inEmpty] = [
  await ui("POST", "settings/installations", { pat: pats[OUTSIDER], body: inBody(inSlug, "selected", [MINE]) }),
  await ui("POST", "settings/installations", { cookie: tc, body: inBody(gaSlug, "all", []) }),
  await ui("POST", "settings/installations", { cookie: tc, body: inBody(inSlug, "selected", []) })];
const inMadeI = await ui("POST", "settings/installations", { cookie: tc, body: inBody(inSlug, "selected", [MINE]) });
const inst = inMadeI.json ?? {};
const inTwice = await ui("POST", "settings/installations", { cookie: tc, body: inBody(inSlug, "all", []) });
check(inMade.status === 201 && inByPat.status === 403 && inErr(inPrivate) === "422 account:invalid"
  && inErr(inEmpty) === "422 repositories:missing_field" && inMadeI.status === 201 && inst.app_slug === inSlug
  && inst.account?.login === "soutsider" && inst.repository_selection === "selected" && inst.target_type === "User"
  && inst.permissions?.contents === "read" && inErr(inTwice) === "422 account:already_exists",
  `install: by PAT ${inByPat.status}, a private App ${inErr(inPrivate)}, no repositories ${inErr(inEmpty)}, made ${inMadeI.status} ${inst.repository_selection}, again ${inErr(inTwice)}`);
const [inList, inListPat, inListOther] = [await http("GET", "/api/v3/user/installations", { cookie: tc }),
  await http("GET", "/api/v3/user/installations", { pat: pats[OUTSIDER] }),
  await http("GET", "/api/v3/user/installations", { cookie: m.cookie })];
const inRepos = await http("GET", `/api/v3/user/installations/${inst.id}/repositories`, { cookie: tc });
const inReposOther = await http("GET", `/api/v3/user/installations/${inst.id}/repositories`, { cookie: m.cookie });
const has = (r) => r.json?.installations?.some?.((i) => i.id === inst.id);
check(inList.status === 200 && has(inList) && inList.json?.total_count >= 1 && has(inListPat) && !has(inListOther)
  && inRepos.status === 200 && inRepos.json?.total_count === 1 && inRepos.json?.repository_selection === "selected"
  && inRepos.json?.repositories?.[0]?.full_name === "soutsider/mine" && inReposOther.status === 404,
  `lists: session ${inList.status} ${has(inList)}, PAT ${has(inListPat)}, smember ${has(inListOther)}; repositories ${inRepos.status} ${inRepos.json?.repositories?.[0]?.full_name}, smember ${inReposOther.status}`);
const repoPath = `/api/v3/user/installations/${inst.id}/repositories/${MINE}`;
const inLast = await http("DELETE", repoPath, { cookie: tc });
const inAll = await ui("PATCH", `settings/installations/${inst.id}`, { cookie: tc, body: { repository_selection: "all" } });
const inFromAll = await http("DELETE", repoPath, { cookie: tc });
const inAdd = await http("PUT", repoPath, { cookie: tc });
check(inLast.status === 422 && inAll.status === 200 && inAll.json?.repository_selection === "all" && inFromAll.status === 422
  && inAdd.status === 204,
  `configure: last repository ${inLast.status}, to all ${inAll.status} ${inAll.json?.repository_selection}, drop from all ${inFromAll.status}, add ${inAdd.status}`);
const inMint = () => http("POST", `/api/v3/app/installations/${inst.id}/access_tokens`, { pat: gaJwt(inPem, inApp.id), body: {} });
const inTok = await inMint();
const [inSlugAnon, inPrivAnon, inPrivOwner] = [await http("GET", `/api/v3/apps/${inSlug}`),
  await http("GET", `/api/v3/apps/${gaSlug}`), await http("GET", `/api/v3/apps/${gaSlug}`, { pat: pats[MEMBER] })];
check(inTok.status === 201 && inTok.json?.token === `ghs_bed_${inst.id}_${inApp.id}` && inTok.json?.repository_selection === "all"
  && inTok.json?.permissions?.contents === "read" && inSlugAnon.status === 200
  && inSlugAnon.json?.slug === inSlug && inSlugAnon.json?.owner?.login === "smember" && inPrivAnon.status === 404
  && inPrivOwner.status === 200,
  `token: ${inTok.status} ${inTok.json?.repository_selection} contents:${inTok.json?.permissions?.contents}; GET /apps/{slug} ${inSlugAnon.status}, a private App anonymously ${inPrivAnon.status}, to its owner ${inPrivOwner.status}`);
const inDelOther = await ui("DELETE", `settings/installations/${inst.id}`, { cookie: m.cookie });
const inDel = await ui("DELETE", `settings/installations/${inst.id}`, { cookie: tc });
const [inAfter, inMintAfter] = [await http("GET", "/api/v3/user/installations", { cookie: tc }), await inMint()];
check(inDelOther.status === 404 && inDel.status === 204 && !has(inAfter) && inMintAfter.status === 404,
  `uninstall: by smember ${inDelOther.status}, by soutsider ${inDel.status}, listed after ${has(inAfter)}, a mint after ${inMintAfter.status}`);

// ---- 6l. F62 group 8: owner repository lists ----
// sorg's only repository is the private `priv`, and sorg requires a factor (section 4). smember, an admin with one,
// lists it; sowner, a member who dropped theirs (section 6), an outsider and an anonymous caller list none; a user's
// own private `mine` is not on its public list.
const names = (r) => (Array.isArray(r.json) ? r.json.map((x) => `${x.name}:${x.private}`).join(",") : `${r.status}`);
const [olAnon, olAdmin, olNoFactor, olOutsider, olUser, olNotOrg, olNone] = [
  await http("GET", "/api/v3/orgs/sorg/repos"),
  await http("GET", "/api/v3/orgs/sorg/repos?type=private", { pat: pats[MEMBER] }),
  await http("GET", "/api/v3/orgs/sorg/repos", { pat: pats[OWNER] }),
  await http("GET", "/api/v3/orgs/sorg/repos", { pat: pats[OUTSIDER] }),
  await http("GET", "/api/v3/users/soutsider/repos", { pat: pats[OUTSIDER] }),
  await http("GET", "/api/v3/orgs/smember/repos", { pat: pats[MEMBER] }),
  await http("GET", "/api/v3/users/nobody-here/repos")];
check(names(olAnon) === "" && names(olAdmin) === "priv:true" && names(olNoFactor) === "" && names(olOutsider) === ""
  && names(olUser) === "" && olNotOrg.status === 404 && olNone.status === 404,
  `orgs/sorg/repos: anonymous [${names(olAnon)}], admin [${names(olAdmin)}], member without a factor [${names(olNoFactor)}], outsider [${names(olOutsider)}]; users/soutsider/repos [${names(olUser)}]; orgs/smember ${olNotOrg.status}, an unknown user ${olNone.status}`);
const ownerQ = (login) => ({ query: `query RepositoryList($login: String!) { repositoryOwner(login: $login) {
  repositories(first: 30, ownerAffiliations: [OWNER]) { totalCount nodes { nameWithOwner isPrivate } } } }`,
  variables: { login } });
const [gqAdmin, gqOutsider, gqNone] = [
  await http("POST", "/api/graphql", { pat: pats[MEMBER], body: ownerQ("sorg") }),
  await http("POST", "/api/graphql", { pat: pats[OUTSIDER], body: ownerQ("sorg") }),
  await http("POST", "/api/graphql", { pat: pats[MEMBER], body: ownerQ("nobody-here") })];
const conn = (r) => r.json?.data?.repositoryOwner?.repositories;
check(conn(gqAdmin)?.totalCount === 1 && conn(gqAdmin)?.nodes?.[0]?.nameWithOwner === "sorg/priv"
  && conn(gqOutsider)?.totalCount === 0 && gqNone.status === 200 && gqNone.json?.data?.repositoryOwner === null,
  `repositoryOwner(sorg): admin ${conn(gqAdmin)?.totalCount}, outsider ${conn(gqOutsider)?.totalCount}; an unknown login ${JSON.stringify(gqNone.json?.data)}`);

// ---- 6m. F62 group 9: /user/orgs and /user/repos ----
// smember is an admin of sorg (section 6) with a factor, so it reads `priv`. sorg's admin adds soutsider, given a factor
// again because sorg requires one, through the REST membership route: the Members consumer copies each change to the
// member's own chain within seconds, and once it is removed the org's fold no longer names it. sorg sets no base
// permission, so a plain member reads none of its private repositories, as on GHES.
const orgsOf = async (pat) => {
  const r = await http("GET", "/api/v3/user/orgs", { pat });
  return Array.isArray(r.json) ? r.json.map((o) => o.login).join(",") : `${r.status}`;
};
const reposOf = async (pat, q = "") => {
  const r = await http("GET", `/api/v3/user/repos${q}`, { pat });
  return Array.isArray(r.json) ? r.json.map((x) => x.full_name).join(",") : `${r.status}`;
};
const until = async (f, want) => {
  let got;
  for (let i = 0; i < 20; i++) {
    got = await f();
    if (got === want) return got;
    await sleep(500);
  }
  return got;
};
const outTotp2 = await addTotp(sessionOf(await ui("POST", "login/session", { body: { login: "soutsider", password: NEWPW } })));
const uoAnon = await http("GET", "/api/v3/user/orgs");
const uoMember = await until(() => orgsOf(pats[MEMBER]), "sorg");
const urMember = await reposOf(pats[MEMBER], "?affiliation=owner%2Corganization_member");
const urOwnerOnly = await reposOf(pats[MEMBER], "?affiliation=owner");
const urBad = await http("GET", "/api/v3/user/repos?type=owner&visibility=public", { pat: pats[MEMBER] });
check(uoAnon.status === 401 && uoMember === "sorg" && urMember === "sorg/priv" && urOwnerOnly === ""
  && urBad.status === 422,
  `smember: /user/orgs anonymous ${uoAnon.status}, [${uoMember}]; /user/repos [${urMember}], owner only [${urOwnerOnly}], type with visibility ${urBad.status}`);
const t0 = Date.now();
const added = await http("PUT", "/api/v3/orgs/sorg/memberships/soutsider", { pat: pats[MEMBER], body: { role: "member" } });
const uoAdded = await until(() => orgsOf(pats[OUTSIDER]), "sorg");
const tAdded = Date.now() - t0;
const urOutsider = await reposOf(pats[OUTSIDER]);
check(outTotp2.r.status === 200 && added.status === 200 && uoAdded === "sorg" && tAdded < 10_000
  && urOutsider === "soutsider/mine",
  `soutsider added: ${added.status}, /user/orgs [${uoAdded}] after ${tAdded} ms, /user/repos [${urOutsider}]`);
const left = await http("DELETE", "/api/v3/orgs/sorg/memberships/soutsider", { pat: pats[MEMBER] });
const uoLeft = await orgsOf(pats[OUTSIDER]);
await sleep(11_000); // past READ_CACHE, so the org's fold the list reads again is the new one
const uoLeftLater = await orgsOf(pats[OUTSIDER]);
const urLeft = await reposOf(pats[OUTSIDER]);
check(left.status === 204 && uoLeftLater === "" && urLeft === "soutsider/mine",
  `soutsider removed: ${left.status}, /user/orgs at once [${uoLeft}], after READ_CACHE [${uoLeftLater}], /user/repos [${urLeft}]`);

// ---- 6n. F62: stafftools ----
// smember becomes a site admin: an admin of the install's own org (account 1). The lists start from the install's
// members and their orgs: smember, sorg, sorg's members, and their repositories. sowner (a sorg member, not a site
// admin) and an anonymous caller get 404 and 401; any user opens by login, an org's login is 404.
await commit("authz:1", { SetMember: { user: MEMBER, role: "Admin" } });
const st = (p, pat) => http("GET", `/_t/ui/stafftools/${p}`, { pat });
const [suUsers, suOrgs, suRepos, suApps, suOne, suOrgLogin, suNot, suAnon] = await Promise.all([
  st("users", pats[MEMBER]), st("orgs", pats[MEMBER]), st("repos", pats[MEMBER]), st("apps", pats[MEMBER]),
  st("users/soutsider", pats[MEMBER]), st("users/sorg", pats[MEMBER]), st("users", pats[OWNER]), st("users")]);
const userRow = (u) => u && [u.site_admin, u.two_factor, !!u.suspended_at, u.deleted, /^\d{4}-/.test(u.created_at ?? "")];
const byLogin = (l) => (Array.isArray(suUsers.json) ? suUsers.json.find((u) => u.login === l) : undefined);
// sorg's members by now: sowner (made a member in 6), smember (its admin) and scoder (6b); soutsider left in 6m and
// scollab was a collaborator. sowner dropped its last factor in 6 once it was no longer an owner.
const orgRow = Array.isArray(suOrgs.json) ? suOrgs.json.map((o) => [o.login, o.admins, o.members, o.repositories]) : suOrgs.status;
const suListed = Array.isArray(suUsers.json) ? suUsers.json.map((u) => u.login).join(",") : "";
const repoNames = Array.isArray(suRepos.json) ? suRepos.json.map((r) => [r.full_name, r.visibility, r.unlocked_until]) : suRepos.status;
check(suUsers.status === 200 && suListed === "sowner,smember,scoder"
  && JSON.stringify(userRow(byLogin("smember"))) === JSON.stringify([true, true, false, null, true])
  && JSON.stringify(userRow(byLogin("sowner"))) === JSON.stringify([false, false, false, null, true])
  && JSON.stringify(orgRow) === JSON.stringify([["sorg", ["smember"], 3, 1]])
  && JSON.stringify(repoNames) === JSON.stringify([["sorg/priv", "private", null]])
  && suApps.status === 200 && Array.isArray(suApps.json)
  && suOne.status === 200 && suOne.json?.login === "soutsider" && suOne.json?.site_admin === false
  && suOrgLogin.status === 404 && suNot.status === 404 && suAnon.status === 401,
  `stafftools: users ${suUsers.status} [${(suUsers.json ?? []).map?.((u) => u.login).join(",")}] smember ${JSON.stringify(userRow(byLogin("smember")))} sowner ${JSON.stringify(userRow(byLogin("sowner")))}; orgs ${JSON.stringify(orgRow)}; repos ${JSON.stringify(repoNames)}; apps ${suApps.status}; users/soutsider ${suOne.status}; users/sorg ${suOrgLogin.status}; not a site admin ${suNot.status}; anonymous ${suAnon.status}`);
const sus = await http("PUT", "/api/v3/users/soutsider/suspended", { pat: pats[MEMBER], body: { reason: "bed suspension" } });
const suSusp = await st("users/soutsider", pats[MEMBER]);
const unsus = await http("DELETE", "/api/v3/users/soutsider/suspended", { pat: pats[MEMBER] });
const suBack = await st("users/soutsider", pats[MEMBER]);
check(sus.status === 204 && /^\d{4}-/.test(suSusp.json?.suspended_at ?? "")
  && suSusp.json?.suspension_reason === "bed suspension" && unsus.status === 204 && suBack.json?.suspended_at === null,
  `stafftools: a suspension shows its time and reason, and an unsuspend clears it (suspend ${sus.status}: ${suSusp.json?.suspended_at} "${suSusp.json?.suspension_reason}", unsuspend ${unsus.status}: ${suBack.json?.suspended_at})`);

// F417: site admin promote and demote are the install org's `SetMember` (`Admin`, then `Member`): sowner becomes a
// site admin, which the users page shows and which lets it open stafftools, and then is not; no admin demotes itself.
const promo = await http("PUT", "/api/v3/users/sowner/site_admin", { pat: pats[MEMBER] });
const [suPromo, suAsOwner] = await Promise.all([st("users/sowner", pats[MEMBER]), st("users", pats[OWNER])]);
const demo = await http("DELETE", "/api/v3/users/sowner/site_admin", { pat: pats[MEMBER] });
const [suDemo, suOwnerAfter] = await Promise.all([st("users/sowner", pats[MEMBER]), st("users", pats[OWNER])]);
const selfDemo = await http("DELETE", "/api/v3/users/smember/site_admin", { pat: pats[MEMBER] });
const byNonAdmin = await http("PUT", "/api/v3/users/soutsider/site_admin", { pat: pats[OWNER] });
check(promo.status === 204 && suPromo.json?.site_admin === true && suAsOwner.status === 200
  && demo.status === 204 && suDemo.json?.site_admin === false && suOwnerAfter.status === 404
  && selfDemo.status === 403 && byNonAdmin.status === 404,
  `stafftools (F417): promote ${promo.status} (site_admin ${suPromo.json?.site_admin}, opens stafftools ${suAsOwner.status}), demote ${demo.status} (site_admin ${suDemo.json?.site_admin}, stafftools ${suOwnerAfter.status}), self-demote ${selfDemo.status}, by a non-admin ${byNonAdmin.status}`);

// ---- 7. the OAuth pages ----
const dev = await http("POST", "/login/device/code", { body: { client_id: GH, scope: "repo" }, form: true });
const uc = dev.json?.user_code, dc = dev.json?.device_code;
const exchange = (body) => http("POST", "/login/oauth/access_token", { body, form: true });
const look = await ui("POST", "login/device", { cookie: m.cookie, body: { user_code: uc.toLowerCase().replace("-", "") } });
check(look.status === 200 && look.json?.app?.name === "GitHub CLI", `device page finds the code: ${look.status} ${look.json?.app?.name}`);
const byPat = await ui("POST", "login/device/authorize", { pat: pats[MEMBER], body: { user_code: uc, decision: "authorize" } });
check(byPat.status === 403, `a PAT approving a device: ${byPat.status}`);
const pending = await exchange({ client_id: GH, device_code: dc, grant_type: "urn:ietf:params:oauth:grant-type:device_code" });
check(pending.json?.error === "authorization_pending", `before approval: ${pending.json?.error}`);
const ok = await ui("POST", "login/device/authorize", { cookie: m.cookie, body: { user_code: uc, decision: "authorize" } });
const tok = await exchange({ client_id: GH, device_code: dc, grant_type: "urn:ietf:params:oauth:grant-type:device_code" });
check(ok.json?.status === "authorized" && /^gho_/.test(tok.json?.access_token ?? ""), `approved: ${ok.json?.status}, token ${/^gho_/.test(tok.json?.access_token ?? "")}`);
const who = await http("GET", "/api/v3/user", { pat: tok.json?.access_token });
check(who.json?.login === "smember", `the device's token is smember's: ${who.json?.login}`);
const again = await ui("POST", "login/device/authorize", { cookie: m.cookie, body: { user_code: uc, decision: "authorize" } });
check(again.status === 422, `a used code again: ${again.status}`);
const dev2 = await http("POST", "/login/device/code", { body: { client_id: GH, scope: "repo" }, form: true });
const denied = await ui("POST", "login/device/authorize", { cookie: m.cookie, body: { user_code: dev2.json?.user_code, decision: "deny" } });
const after2 = await exchange({ client_id: GH, device_code: dev2.json?.device_code, grant_type: "urn:ietf:params:oauth:grant-type:device_code" });
check(denied.json?.status === "denied" && !after2.json?.access_token, `denied: ${denied.json?.status}, exchange ${after2.json?.error}`);

const q = new URLSearchParams({ client_id: GH, redirect_uri: "http://127.0.0.1:43117/callback", scope: "repo", state: "s1" });
const consent = await ui("GET", `oauth/authorize?${q}`, { cookie: m.cookie });
check(consent.status === 200 && consent.json?.app?.name === "GitHub CLI" && consent.json?.localhost === true,
  `consent: ${consent.status} ${consent.json?.app?.name}, localhost ${consent.json?.localhost}`);
const foreign = await ui("GET", `oauth/authorize?${new URLSearchParams({ client_id: GH, redirect_uri: "https://evil.example/cb" })}`, { cookie: m.cookie });
check(foreign.status === 422, `a foreign redirect_uri: ${foreign.status}`);
const unknown = await ui("GET", "oauth/authorize?client_id=nope", { cookie: m.cookie });
check(unknown.status === 404, `an unknown client: ${unknown.status}`);
const signedOut = await ui("GET", `oauth/authorize?${q}`);
check(signedOut.status === 401, `consent with no session: ${signedOut.status}`);
const body = Object.fromEntries(q);
const patAuth = await ui("POST", "oauth/authorize", { pat: pats[MEMBER], body: { ...body, decision: "authorize" } });
check(patAuth.status === 403, `a PAT authorizing an app: ${patAuth.status}`);
const cancel = await ui("POST", "oauth/authorize", { cookie: m.cookie, body: { ...body, decision: "deny" } });
const cu = new URL(cancel.json?.redirect_to ?? "http://x/");
check(cu.searchParams.get("error") === "access_denied" && cu.searchParams.get("state") === "s1" && !cu.searchParams.get("code"), `Cancel: ${cu.search}`);
const yes = await ui("POST", "oauth/authorize", { cookie: m.cookie, body: { ...body, decision: "authorize" } });
const yu = new URL(yes.json?.redirect_to ?? "http://x/");
const code = yu.searchParams.get("code");
check(yu.origin === "http://127.0.0.1:43117" && yu.pathname === "/callback" && code && yu.searchParams.get("state") === "s1",
  `Authorize redirects to the callback with a code and the state: ${yu.origin}${yu.pathname}`);
const web = await exchange({ client_id: GH, code });
const webAgain = await exchange({ client_id: GH, code });
check(/^gho_/.test(web.json?.access_token ?? "") && !webAgain.json?.access_token, `the code exchanges once: ${Boolean(web.json?.access_token)}, then ${webAgain.json?.error}`);
const page = await http("GET", `/login/oauth/authorize?${q}`, { pat: pats[MEMBER], accept: "text/html" });
check(page.status !== 302 && !page.json, `browser GET of /login/oauth/authorize is the web app's (no PAT redirect): ${page.status}`);
const old = await http("POST", "/login/oauth/device/approve", { pat: pats[MEMBER], body: { user_code: uc }, form: true });
check(old.status === 404, `the PAT stand-in /login/oauth/device/approve is gone: ${old.status}`);

console.log(`${bad} unexpected answers`);
process.exit(bad ? 1 : 0);
