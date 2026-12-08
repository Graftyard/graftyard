// BF-86's hosted registry row (`tests/m7/results/m7-wp14-registry-plan.md`, "The hosted row"), through a test-faults
// edge's `/_bed/identity` as the operator and real Docker against the edge's own host:
// - `up`: user `regrow1` (account 7880001, a range no other driver uses) with a login, `Placement` (Tri), an opened
//   `Authz` chain and an `Identity` chain, and two fresh classic PATs stored with named scopes (Tokens 0x11.6):
//   `write:packages` and `read:org`, each listed on its `Identity` chain and written to <out> (0600), never printed.
// - `drive`: R1 `GET /v2/` with no credential 401 `Basic`; R2 `docker login` with the write token; R3 a 500 MB image of
//   seven random layers of 72 MB (fixed seed, so its digests are known; LAYERS, SIZE_MB) pushed as `regrow1/big:v1`; R4 `docker rmi` and `docker
//   pull`, the pulled manifest digest, image id (config digest) and `docker save` layers equal the pushed ones byte for
//   byte; R5 a second push moves nothing; R6 the `read:org` token 403 naming `read:packages`. Docker's credentials live
//   in a config under <out>, never ~/.docker. Writes <out>/digests.txt, the manifest, config and layer digests the row
//   put (for teardown). Prints `R<n> PASS|FAIL <line>`; exits 1 on any FAIL.
// - `down`: both PATs revoked and dropped from the list, then `GET /user` 401 with each; the files removed.
//   node tests/m7/wp14/registry-row.mjs up|drive|down <edge url> <bed token file> <out dir>
import { execFileSync, spawnSync } from "node:child_process";
import { createHash, randomBytes } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const [OP_, EDGE, BEDFILE, OUT] = process.argv.slice(2);
if (!OUT) { console.error("usage: registry-row.mjs up|drive|down <edge url> <bed token file> <out dir>"); process.exit(2); }
const BED = readFileSync(BEDFILE, "utf8").trim();
const OP = { account: null, key: null };
const TRI = { name: "Tri", sites: [0, 1, 2], home: 0, generation: 1, moving_from: null, at: 1 };
const USER = 7880001, LOGIN = "regrow1";
const REG = new URL(EDGE).host;
const SIZE_MB = Number(process.env.SIZE_MB ?? 500);
const NAMES = ["repo", "repo:status", "repo_deployment", "public_repo", "repo:invite", "security_events",
  "admin:repo_hook", "write:repo_hook", "read:repo_hook", "admin:org", "write:org", "read:org", "admin:public_key",
  "write:public_key", "read:public_key", "admin:org_hook", "gist", "notifications", "user", "read:user", "user:email",
  "user:follow", "delete_repo", "write:packages", "read:packages", "delete:packages"];
const named = (...s) => 2 ** 40 + s.reduce((n, x) => n + 2 ** NAMES.indexOf(x), 0);
const FIELDS = { sso_orgs: [], app: null, client: null, permissions: null, resource_owner: null, repos: null,
  paired: null, grant: null, write: null };
const PATS = { write: named("write:packages"), readorg: named("read:org") };

const be64 = (n) => { const b = Buffer.alloc(8); b.writeBigInt64BE(BigInt(n)); return b; };
const shard = (tag, body) => createHash("sha256").update(tag).update(body).digest().readUInt32BE(0) % 1024;
const accountShard = (id) => shard("graftyard/names/account/", be64(id));
const loginShard = (l) => shard("graftyard/names/login/", Buffer.from(l.toLowerCase()));
const sha = (b) => "sha256:" + createHash("sha256").update(b).digest("hex");

async function bed(chain, body) {
  for (let i = 0; ; i++) {
    const r = await fetch(`${EDGE}/_bed/identity`, { method: "POST", headers: { "x-bed-token": BED },
      body: JSON.stringify({ chain, ...body }), signal: AbortSignal.timeout(120_000) });
    const t = await r.text();
    let v; try { v = JSON.parse(t); } catch { v = null; }
    if (v) return v;
    if (i >= 3) throw new Error(`${chain}: ${r.status} ${t.slice(0, 300)}`);
    await new Promise((ok) => setTimeout(ok, 3000 * (i + 1)));
  }
}
async function commit(chain, op, ...allowed) {
  const v = await bed(chain, { create: chain.startsWith("names:") || chain.startsWith("tokens:"), cmd: { cred: OP, op } });
  if (!v.outcome?.ok && !allowed.some((a) => JSON.stringify(v.outcome ?? {}).includes(a))) {
    throw new Error(`${chain} ${Object.keys(op)[0]}: ${JSON.stringify(v).slice(0, 400)}`);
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
  return `ghp_${secret}${tail.join("")}`;
}
const hashOf = (text) => [...createHash("sha256").update("graftyard/token/").update(text.slice(4, 34)).digest()];
const tokensChain = (h) => `tokens:${Buffer.from(h).readUInt32BE(0) % 3072}`;
const patFile = (k) => join(OUT, `${k}.token`);
const basic = (tok) => "Basic " + Buffer.from(`${LOGIN}:${tok}`).toString("base64");

if (OP_ === "up") {
  await commit(`names:${accountShard(USER)}`, { PutAccount: { id: USER, suspended: false, sessions_not_before: 0 } });
  await commit(`names:${accountShard(USER)}`, { InitPlacement: { owner: USER, record: TRI } }, "RecordExists");
  await commit(`names:${loginShard(LOGIN)}`, { ClaimLogin: { login: LOGIN, kind: "User", account: USER } }, "Taken");
  await commit(`names:${accountShard(USER)}`, { SetAccountLogin: { account: USER, login: LOGIN } }, "Exists", "Same");
  await commit(`authz:${USER}`, { Open: { kind: "User", enterprise: null } }, "AlreadyOpened");
  await commit(`identity:${USER}`, { Create: { login: LOGIN, kind: "User", created: Date.now() } }, "AlreadyCreated");
  for (const [k, scopes] of Object.entries(PATS)) {
    if (existsSync(patFile(k))) { console.log(`kept the ${k} PAT from an earlier seed`); continue; }
    const text = token(), h = hashOf(text);
    await commit(tokensChain(h), { StoreWith: { hash: h, kind: "Pat", account: USER, scopes, expires: null, fields: FIELDS } });
    await commit(`identity:${USER}`, { AddCredential: { credential: { Token: { hash: h, kind: "Pat" } }, title: `BF-86 registry row ${k}` } });
    writeFileSync(patFile(k), text, { mode: 0o600 });
    console.log(`minted ${LOGIN}'s ${k} PAT (0600, not printed)`);
  }
  const me = await fetch(`${EDGE}/api/v3/user`, { headers: { authorization: `token ${readFileSync(patFile("readorg"), "utf8").trim()}`,
    accept: "application/json", "user-agent": "graftyard-registry-row" } });
  const b = await me.json().catch(() => null);
  console.log(`GET /user with the read:org PAT: ${me.status} ${b?.login} X-OAuth-Scopes ${me.headers.get("x-oauth-scopes")}`);
  if (me.status !== 200 || b?.id !== USER) process.exit(1);
} else if (OP_ === "drive") {
  const W = readFileSync(patFile("write"), "utf8").trim(), RO = readFileSync(patFile("readorg"), "utf8").trim();
  const work = join(OUT, "work"); rmSync(work, { recursive: true, force: true }); mkdirSync(work, { recursive: true });
  const ENV = { ...process.env, DOCKER_CONFIG: join(work, "docker") };
  const D = (args, input) => {
    const r = spawnSync("docker", args, { input, encoding: "utf8", maxBuffer: 1 << 26, env: ENV });
    return { status: r.status, out: ((r.stdout ?? "") + (r.stderr ?? "")).split(W).join("<token>") };
  };
  let bad = 0;
  const check = (n, ok, line) => { console.log(`R${n} ${ok ? "PASS" : "FAIL"} ${line}`); if (!ok) bad++; };
  const http = async (method, path, auth) => {
    const r = await fetch(`${EDGE}${path}`, { method, headers: { "user-agent": "graftyard-registry-row", ...(auth ? { authorization: auth } : {}) } });
    const text = await r.text();
    return { status: r.status, text, h: (k) => r.headers.get(k) };
  };
  const imageId = (tag) => { const r = D(["image", "inspect", "-f", "{{.Id}}", tag]); return r.status ? "" : r.out.trim(); };
  function saved(tag) {
    const dir = join(work, `save-${Math.random().toString(36).slice(2)}`);
    mkdirSync(dir);
    execFileSync("sh", ["-c", `docker save ${tag} | tar -x -C ${dir}`], { env: ENV });
    const index = JSON.parse(readFileSync(join(dir, "manifest.json"), "utf8"))[0];
    const layers = index.Layers.map((l) => sha(readFileSync(join(dir, l))));
    rmSync(dir, { recursive: true, force: true });
    return layers;
  }
  const anon = await http("GET", "/v2/");
  check(1, anon.status === 401 && /^Basic /.test(anon.h("www-authenticate") ?? ""), `GET /v2/ with no credential: ${anon.status} ${anon.h("www-authenticate")}`);
  const li = D(["login", REG, "-u", LOGIN, "--password-stdin"], W);
  check(2, li.status === 0 && /Login Succeeded/.test(li.out), `docker login: ${li.status} ${li.out.trim().split("\n").pop()}`);
  // LAYERS layers of SIZE_MB / LAYERS MB, rounded up: graft-m4a's edge caps a request at 80 MB (EDGE_CAP_BYTES), so
  // its 500 MB image is seven layers of 72 MB; six of 84 MB fit only Pro's default 90 MB cap.
  const N = Number(process.env.LAYERS ?? 7), MB = Math.ceil(SIZE_MB / N), big = `${REG}/${LOGIN}/big:v1`;
  const ctx = join(work, "ctx"); mkdirSync(ctx);
  let df = "FROM scratch\n";
  for (let i = 0; i < N; i++) {
    execFileSync("sh", ["-c", `openssl enc -aes-128-ctr -nosalt -pass pass:registryrow-${i} -in /dev/zero 2>/dev/null | head -c ${MB * 1000 * 1000} > ${join(ctx, `l${i}.bin`)}`]);
    df += `COPY l${i}.bin /l${i}.bin\n`;
  }
  writeFileSync(join(ctx, "Dockerfile"), df);
  const b = D(["build", "-q", "-t", big, ctx]); if (b.status) throw new Error(`build: ${b.out}`);
  rmSync(ctx, { recursive: true, force: true });
  const pushedId = imageId(big), pushedLayers = saved(big);
  const t0 = Date.now(); const p1 = D(["push", big]); const secs = ((Date.now() - t0) / 1000).toFixed(0);
  const pushDigest = p1.out.match(/digest: (sha256:[0-9a-f]{64})/)?.[1];
  check(3, p1.status === 0 && !!pushDigest, `push ${N} layers of ${MB} MB (${N * MB} MB): exit ${p1.status} in ${secs} s, ${p1.status ? p1.out.slice(-400) : pushDigest}`);
  D(["rmi", "-f", big]);
  const gone = imageId(big) === "";
  const t1 = Date.now(); const p2 = D(["pull", big]); const psecs = ((Date.now() - t1) / 1000).toFixed(0);
  const pullDigest = p2.out.match(/Digest: (sha256:[0-9a-f]{64})/)?.[1];
  const pulledId = imageId(big), pulledLayers = p2.status ? [] : saved(big);
  check(4, gone && p2.status === 0 && pullDigest === pushDigest && pulledId === pushedId
    && JSON.stringify(pulledLayers) === JSON.stringify(pushedLayers) && pulledLayers.length === N,
    `rmi then pull in ${psecs} s: removed ${gone}, manifest digest ${pullDigest === pushDigest ? "equal" : `${pullDigest} vs ${pushDigest}`}, ` +
    `image id ${pulledId === pushedId ? "equal" : "DIFFERS"}, ${pulledLayers.length} layers ${JSON.stringify(pulledLayers) === JSON.stringify(pushedLayers) ? "equal byte for byte" : "DIFFER"}`);
  const p3 = D(["push", big]);
  const exists = (p3.out.match(/Layer already exists/g) ?? []).length;
  check(5, p3.status === 0 && exists === N, `a second push: exit ${p3.status}, ${exists} of ${N} layers already exist`);
  const ro = await http("GET", `/v2/${LOGIN}/big/tags/list`, basic(RO));
  check(6, ro.status === 403 && /read:packages/.test(ro.text) && ro.h("x-accepted-oauth-scopes") === "read:packages",
    `a read:org token: ${ro.status} ${ro.text.slice(0, 120)} X-Accepted-OAuth-Scopes ${ro.h("x-accepted-oauth-scopes")}`);
  // The digests the row put, for `objects`: the manifest, its config and its layers.
  const man = await (await fetch(`${EDGE}/v2/${LOGIN}/big/manifests/${pushDigest}`, { headers: { authorization: basic(W),
    accept: "application/vnd.docker.distribution.manifest.v2+json, application/vnd.oci.image.manifest.v1+json" } })).json().catch(() => null);
  const digests = [pushDigest, man?.config?.digest, ...(man?.layers ?? []).map((l) => l.digest)].filter(Boolean);
  writeFileSync(join(OUT, "digests.txt"), digests.join("\n") + "\n");
  console.log(`digests the row put: ${digests.length}`);
  D(["logout", REG]); D(["rmi", "-f", big]);
  rmSync(work, { recursive: true, force: true });
  console.log(bad ? `${bad} FAILED` : "all passed");
  process.exit(bad ? 1 : 0);
} else if (OP_ === "down") {
  let bad = 0;
  for (const k of Object.keys(PATS)) {
    if (!existsSync(patFile(k))) { console.log(`no ${k} PAT to revoke`); continue; }
    const text = readFileSync(patFile(k), "utf8").trim(), h = hashOf(text);
    await commit(tokensChain(h), { Revoke: { hash: h } }, "NotFound", "Revoked");
    await commit(`identity:${USER}`, { RemoveCredential: { credential: { Token: { hash: h, kind: "Pat" } } } }, "NotListed", "Missing");
    const me = await fetch(`${EDGE}/api/v3/user`, { headers: { authorization: `token ${text}`, accept: "application/json",
      "user-agent": "graftyard-registry-row" } });
    // `/user` only: after `edge-back` the registry is off again, so `/v2/` answers its 404 to any caller.
    console.log(`revoked the ${k} PAT; GET /user with it: ${me.status}`);
    if (me.status !== 401) bad++;
    else rmSync(patFile(k));
  }
  process.exit(bad ? 1 : 0);
} else {
  console.error(`unknown op ${OP_}`); process.exit(2);
}
