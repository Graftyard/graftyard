// registrybed's requests (`run.sh`): M7-WP14's container registry through the edge's own wasm, as real Docker sends
// them. Seeds, as the operator through `/_bed/identity`: user `rmona` and user `rhubot`, and org `racme` with `rmona`
// its admin and `rhubot` not a member; `rmona` gets a `write:packages` token, a `read:packages` one and a `read:org` one
// (Tokens 0x11.6), `rhubot` a `write:packages` one. Then, in order:
//   1. `GET /v2/` with no credential is 401 with `WWW-Authenticate: Basic`, and with `rmona`'s token 200;
//   2. `docker login` as `rmona` with the `write:packages` token;
//   3. an image of six random layers (SIZE_MB, default 500, from a fixed seed) pushed as `rmona/big:v1`;
//   4. `docker rmi`, then `docker pull`: the pulled image's id (its config digest) and its `docker save` layers equal
//      the pushed ones byte for byte, and the manifest digest is the one the push printed;
//   5. the same image pushed again moves nothing: every layer "Layer already exists";
//   6. a tag move conditional on the digest read: a second image pushed to the same tag points the tag at it;
//   7. refusals: a `read:org` token 403 naming `read:packages`; the `read:packages` token pulls but cannot push (403);
//      `rhubot` pushing into `racme/x` 403 and reading `rmona/big` 404; a monolithic `PUT ?digest=` with the wrong
//      digest 400 `DIGEST_INVALID`; a manifest naming an unpushed layer 400 `MANIFEST_BLOB_UNKNOWN`; a chunk over the
//      edge's cap (Pro's 90 MB) 413 `SIZE_INVALID` naming the limit; `GET /v2/<owner>/<name>/tags/list`; and a
//      login `v2` refused `Reserved` (Names 0x10.6).
// No token is printed.
//   node tests/registrybed/drive.mjs <front url> <bed dir>
//   SEED_ONLY=<file> node ...   # seed, write rmona's write:packages token to <file>, and stop (conformance.sh)
import { execFileSync, spawnSync } from "node:child_process";
import { createHash, randomBytes } from "node:crypto";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const [F] = process.argv.slice(2);
const REG = new URL(F).host;
const SIZE_MB = Number(process.env.SIZE_MB ?? 500);
const OP = { account: null, key: null };
const TRI = { name: "Tri", sites: [0, 1, 2], home: 0, generation: 1, moving_from: null, at: 1 };
const INSTALL = 1, MONA = 7700001, HUBOT = 7700002, ACME = 7700003;
const LOGINS = { [INSTALL]: "rinstall", [MONA]: "rmona", [HUBOT]: "rhubot", [ACME]: "racme" };
// ScopeSet's bits (`crates/identity/src/tokens.rs`, `NAMES`): bit i is NAMES[i]; bit 40 marks a named set.
const NAMES = ["repo", "repo:status", "repo_deployment", "public_repo", "repo:invite", "security_events",
  "admin:repo_hook", "write:repo_hook", "read:repo_hook", "admin:org", "write:org", "read:org", "admin:public_key",
  "write:public_key", "read:public_key", "admin:org_hook", "gist", "notifications", "user", "read:user", "user:email",
  "user:follow", "delete_repo", "write:packages", "read:packages", "delete:packages"];
const named = (...s) => 2 ** 40 + s.reduce((n, x) => n + 2 ** NAMES.indexOf(x), 0);

const be64 = (n) => { const b = Buffer.alloc(8); b.writeBigInt64BE(BigInt(n)); return b; };
const shard = (tag, body) => createHash("sha256").update(tag).update(body).digest().readUInt32BE(0) % 1024;
const accountShard = (id) => shard("graftyard/names/account/", be64(id));
const loginShard = (l) => shard("graftyard/names/login/", Buffer.from(l.toLowerCase()));
const sha = (b) => "sha256:" + createHash("sha256").update(b).digest("hex");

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
const FIELDS = { sso_orgs: [], app: null, client: null, permissions: null, resource_owner: null, repos: null,
  paired: null, grant: null, write: null };
async function pat(account, scopes) {
  const t = token();
  await mk(`tokens:${t.shard}`).catch(() => {});
  await commit(`tokens:${t.shard}`, { StoreWith: { hash: t.hash, kind: "Pat", account, scopes, expires: null, fields: FIELDS } });
  return t.text;
}

// ---- seed ----
await mk("ids");
for (const a of [INSTALL, MONA, HUBOT, ACME]) {
  const login = LOGINS[a], kind = a === INSTALL || a === ACME ? "Org" : "User";
  for (const c of new Set([`names:${accountShard(a)}`, `names:${loginShard(login)}`])) await mk(c);
  await commit(`names:${accountShard(a)}`, { PutAccount: { id: a, suspended: false, sessions_not_before: 0 } }, "Exists");
  await commit(`names:${accountShard(a)}`, { InitPlacement: { owner: a, record: TRI } }, "RecordExists");
  await commit(`names:${loginShard(login)}`, { ClaimLogin: { login, kind, account: a } }, "Taken");
  await commit(`names:${accountShard(a)}`, { SetAccountLogin: { account: a, login } }, "Exists");
  await commit(`authz:${a}`, { Open: { kind, enterprise: null } }, "AlreadyOpened");
  if (kind === "User") await commit(`identity:${a}`, { Create: { login, kind, created: Date.now() } }, "AlreadyCreated");
}
await commit(`authz:${ACME}`, { SetMember: { user: MONA, role: "Admin" } });
const T = {
  write: await pat(MONA, named("write:packages")),
  read: await pat(MONA, named("read:packages")),
  readorg: await pat(MONA, named("read:org")),
  hubot: await pat(HUBOT, named("write:packages")),
};
if (process.env.SEED_ONLY) {
  writeFileSync(process.env.SEED_ONLY, T.write, { mode: 0o600 });
  process.exit(0);
}

// ---- HTTP ----
const basic = (login, tok) => "Basic " + Buffer.from(`${login}:${tok}`).toString("base64");
async function http(method, path, { auth, body, headers = {} } = {}) {
  const h = { "user-agent": "registrybed", ...headers };
  if (auth) h.authorization = auth;
  // A keep-alive socket the bed closed while Docker ran fails its first write: send once more on a new one.
  const go = () => fetch(`${F}${path}`, { method, headers: h, body, redirect: "manual", duplex: "half" });
  const r = await go().catch(go);
  const text = await r.text();
  let json = null;
  try { json = JSON.parse(text); } catch {}
  return { status: r.status, json, text, h: (k) => r.headers.get(k) };
}
const code = (r) => r.json?.errors?.[0]?.code;

// ---- docker ----
// Docker's credentials go to a config of the bed's own, never the user's ~/.docker.
const work = mkdtempSync(join(tmpdir(), "registrybed-"));
const ENV = { ...process.env, DOCKER_CONFIG: join(work, "docker") };
const D = (args, input) => {
  const r = spawnSync("docker", args, { input, encoding: "utf8", maxBuffer: 1 << 26, env: ENV });
  return { status: r.status, out: (r.stdout ?? "") + (r.stderr ?? "") };
};
const scrub = (s) => Object.values(T).reduce((x, t) => x.split(t).join("<token>"), s);
const login = (user, tok) => D(["login", REG, "-u", user, "--password-stdin"], tok);

/// An image `FROM scratch` of `n` layers of `mb` MB each, from `seed`: deterministic bytes, so its digests are fixed.
function build(tag, seed, n, mb) {
  const dir = join(work, `ctx-${seed}`);
  rmSync(dir, { recursive: true, force: true });
  execFileSync("mkdir", ["-p", dir]);
  let df = "FROM scratch\n";
  for (let i = 0; i < n; i++) {
    // AES-CTR from the seed: incompressible, fixed.
    const f = `l${i}.bin`;
    execFileSync("sh", ["-c", `openssl enc -aes-128-ctr -nosalt -pass pass:${seed}-${i} -in /dev/zero 2>/dev/null | head -c ${mb * 1000 * 1000} > ${join(dir, f)}`]);
    df += `COPY ${f} /${f}\n`;
  }
  writeFileSync(join(dir, "Dockerfile"), df);
  const r = D(["build", "-q", "-t", tag, dir]);
  if (r.status !== 0) throw new Error(`build ${tag}: ${r.out}`);
  rmSync(dir, { recursive: true, force: true });
}
/// Each layer's tar in `docker save`'s output, by its sha256, and the image's config id.
function saved(tag) {
  const dir = join(work, `save-${Math.random().toString(36).slice(2)}`);
  execFileSync("mkdir", ["-p", dir]);
  execFileSync("sh", ["-c", `docker save ${tag} | tar -x -C ${dir}`], { env: ENV });
  const index = JSON.parse(readFileSync(join(dir, "manifest.json"), "utf8"))[0];
  const layers = index.Layers.map((l) => sha(readFileSync(join(dir, l))));
  rmSync(dir, { recursive: true, force: true });
  return layers;
}
const imageId = (tag) => { const r = D(["image", "inspect", "-f", "{{.Id}}", tag]); return r.status ? "" : r.out.trim(); };

// 1. the base route
const anon = await http("GET", "/v2/");
check(anon.status === 401 && /^Basic /.test(anon.h("www-authenticate") ?? ""), `GET /v2/ with no credential: ${anon.status} ${anon.h("www-authenticate")}`);
const base = await http("GET", "/v2/", { auth: basic("rmona", T.write) });
check(base.status === 200, `GET /v2/ as rmona: ${base.status}`);

// 2. login
const li = login("rmona", T.write);
check(li.status === 0 && /Login Succeeded/.test(li.out), `docker login: ${li.status} ${scrub(li.out).trim().split("\n").pop()}`);

// 3. and 4. push, rmi, pull, compare
const N = 6, MB = Math.floor(SIZE_MB / N);
const big = `${REG}/rmona/big:v1`;
const t0 = Date.now();
build(big, "registrybed-1", N, MB);
const pushedId = imageId(big);
const pushedLayers = saved(big);
const p1 = D(["push", big]);
const pushDigest = p1.out.match(/digest: (sha256:[0-9a-f]{64})/)?.[1];
check(p1.status === 0 && !!pushDigest, `push ${N} layers of ${MB} MB (${N * MB} MB): ${p1.status} in ${((Date.now() - t0) / 1000).toFixed(0)} s ${p1.status ? scrub(p1.out).slice(-400) : pushDigest}`);
D(["rmi", "-f", big]);
check(imageId(big) === "", "the image is gone after docker rmi");
const p2 = D(["pull", big]);
const pullDigest = p2.out.match(/Digest: (sha256:[0-9a-f]{64})/)?.[1];
check(p2.status === 0 && pullDigest === pushDigest, `pull: ${p2.status}, digest ${pullDigest === pushDigest ? "the pushed one" : `${pullDigest} vs ${pushDigest}`}`);
check(imageId(big) === pushedId, `the pulled image id is the pushed config digest (${pushedId.slice(0, 19)})`);
const pulledLayers = saved(big);
check(JSON.stringify(pulledLayers) === JSON.stringify(pushedLayers) && pulledLayers.length === N,
  `the pulled image's ${pulledLayers.length} layers equal the pushed ones byte for byte`);

// 5. a second push moves nothing
const p3 = D(["push", big]);
const exists = (p3.out.match(/Layer already exists/g) ?? []).length;
check(p3.status === 0 && exists === N, `a second push: ${p3.status}, ${exists} of ${N} layers already exist`);

// 6. the tag moves to a second image
build(big, "registrybed-2", 1, 1);
const p4 = D(["push", big]);
const d4 = p4.out.match(/digest: (sha256:[0-9a-f]{64})/)?.[1];
const h4 = await http("HEAD", "/v2/rmona/big/manifests/v1", { auth: basic("rmona", T.write),
  headers: { accept: "application/vnd.docker.distribution.manifest.v2+json, application/vnd.oci.image.manifest.v1+json" } });
check(p4.status === 0 && d4 && d4 !== pushDigest && h4.h("docker-content-digest") === d4,
  `the tag moved to the second image: ${h4.status} ${h4.h("docker-content-digest") === d4}`);
const old = await http("HEAD", `/v2/rmona/big/manifests/${pushDigest}`, { auth: basic("rmona", T.write) });
check(old.status === 200, `the first manifest stays by digest: ${old.status}`);
const tags = await http("GET", "/v2/rmona/big/tags/list", { auth: basic("rmona", T.read) });
check(tags.status === 200 && JSON.stringify(tags.json?.tags) === '["v1"]' && tags.json?.name === "rmona/big",
  `tags/list: ${tags.status} ${JSON.stringify(tags.json)}`);

// 7. refusals
const ro = await http("GET", "/v2/rmona/big/tags/list", { auth: basic("rmona", T.readorg) });
check(ro.status === 403 && /read:packages/.test(ro.text), `a read:org token: ${ro.status} ${code(ro)} names read:packages: ${/read:packages/.test(ro.text)}`);
const rp = await http("POST", "/v2/rmona/big/blobs/uploads/", { auth: basic("rmona", T.read) });
check(rp.status === 403 && /write:packages/.test(rp.text), `a read:packages token cannot push: ${rp.status} ${code(rp)}`);
const rpull = await http("GET", `/v2/rmona/big/manifests/${pushDigest}`, { auth: basic("rmona", T.read),
  headers: { accept: "application/vnd.oci.image.manifest.v1+json, application/vnd.docker.distribution.manifest.v2+json" } });
check(rpull.status === 200 && sha(Buffer.from(rpull.text)) === pushDigest, `a read:packages token pulls the manifest: ${rpull.status}`);
const hp = await http("POST", "/v2/racme/x/blobs/uploads/", { auth: basic("rhubot", T.hubot) });
check(hp.status === 403 && code(hp) === "DENIED", `rhubot pushing into racme: ${hp.status} ${code(hp)}`);
const hr = await http("GET", "/v2/rmona/big/tags/list", { auth: basic("rhubot", T.hubot) });
check(hr.status === 404 && code(hr) === "NAME_UNKNOWN", `rhubot reading rmona's package: ${hr.status} ${code(hr)}`);
const mp = await http("POST", "/v2/racme/x/blobs/uploads/", { auth: basic("rmona", T.write) });
check(mp.status === 202, `rmona pushes into racme, her org: ${mp.status}`);
const blob = randomBytes(1000);
const wrong = await http("POST", `/v2/rmona/w/blobs/uploads/?digest=${sha(Buffer.from("other"))}`,
  { auth: basic("rmona", T.write), body: blob, headers: { "content-type": "application/octet-stream" } });
check(wrong.status === 400 && code(wrong) === "DIGEST_INVALID", `a monolithic PUT with the wrong digest: ${wrong.status} ${code(wrong)}`);
const gone = await http("HEAD", `/v2/rmona/w/blobs/${sha(blob)}`, { auth: basic("rmona", T.write) });
check(gone.status === 404, `nothing of it is kept: ${gone.status}`);
const cfg = Buffer.from(JSON.stringify({ architecture: "amd64", os: "linux", rootfs: { type: "layers", diff_ids: [] } }));
const cp = await http("POST", `/v2/rmona/m/blobs/uploads/?digest=${sha(cfg)}`, { auth: basic("rmona", T.write), body: cfg });
check(cp.status === 201 && cp.h("docker-content-digest") === sha(cfg), `a monolithic upload: ${cp.status}`);
const manifest = Buffer.from(JSON.stringify({ schemaVersion: 2, mediaType: "application/vnd.oci.image.manifest.v1+json",
  config: { mediaType: "application/vnd.oci.image.config.v1+json", digest: sha(cfg), size: cfg.length },
  layers: [{ mediaType: "application/vnd.oci.image.layer.v1.tar", digest: sha(Buffer.from("never pushed")), size: 12 }] }));
const mb = await http("PUT", "/v2/rmona/m/manifests/v1", { auth: basic("rmona", T.write), body: manifest,
  headers: { "content-type": "application/vnd.oci.image.manifest.v1+json" } });
check(mb.status === 400 && code(mb) === "MANIFEST_BLOB_UNKNOWN", `a manifest naming an unpushed layer: ${mb.status} ${code(mb)}`);
const up = await http("POST", "/v2/rmona/huge/blobs/uploads/", { auth: basic("rmona", T.write) });
// curl, not fetch: the edge answers 413 before it reads the body, which fetch reports as a broken pipe.
const body95 = join(work, "over.bin");
execFileSync("sh", ["-c", `head -c 95000000 /dev/zero > ${body95}`]);
const raw = execFileSync("curl", ["-s", "-X", "PATCH", "-o", "-", "-w", "\n%{http_code}", "-H", "content-type: application/octet-stream",
  "-H", "expect:", "--data-binary", `@${body95}`, "-K", "-", `${F}${up.h("location")}`],
  { input: `header = "authorization: ${basic("rmona", T.write)}"\n`, encoding: "utf8" });
const overStatus = Number(raw.slice(raw.lastIndexOf("\n") + 1));
const over = { status: overStatus, text: raw.slice(0, raw.lastIndexOf("\n")) };
try { over.json = JSON.parse(over.text); } catch {}
check(over.status === 413 && code(over) === "SIZE_INVALID" && /90 MB/.test(over.text) && /Business or Enterprise/.test(over.text),
  `a chunk over the 90 MB cap: ${over.status} ${code(over)} ${over.json?.errors?.[0]?.message}`);
await mk(`names:${loginShard("v2")}`).catch(() => {});
const claim = await fetch(`${F}/_bed/identity`, { method: "POST", headers: { "x-bed-token": "cw-bed" },
  body: JSON.stringify({ chain: `names:${loginShard("v2")}`,
    cmd: { cred: OP, op: { ClaimLogin: { login: "v2", kind: "User", account: 7700009 } } } }) }).then((r) => r.json());
check(JSON.stringify(claim.outcome ?? {}).includes("Reserved"), `a new login v2: ${JSON.stringify(claim.outcome).slice(0, 120)}`);

D(["logout", REG]);
D(["rmi", "-f", big]);
rmSync(work, { recursive: true, force: true });
console.log(bad ? `${bad} FAILED` : "all passed");
process.exit(bad ? 1 : 0);
