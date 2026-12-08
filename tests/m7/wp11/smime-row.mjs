// BF-83's S/MIME case hosted on graft-m4a (F227, `tests/m7/results/m7-wp11-smime-plan.md`; the lead's GO of
// 2026-12-08). Runs after `seed.mjs` (m7o, m7r1, m7r2 with verified `<login>@bf83.example`, and `m7o/bf83`) and with the
// install's site admin PAT from `tests/m7/wp14/scim-seed.mjs up`:
//
//   node tests/m7/wp11/smime-row.mjs <edge url> <seed dir> <admin token file>
//
// 1. openssl: root A (installed) -> an intermediate -> leaves for m7o@bf83.example and for m7r1@bf83.example, and root
//    B (never installed) -> a leaf for m7o; each leaf's key in a gpgsm home here that signs.
// 2. The roots route as the site admin: a leaf POSTed is 422, root A POSTed is 201, and GET lists it.
// 3. `required_signatures` on for `main`, then four pull requests by m7o, each one commit pushed over git with m7o as
//    committer, merged in turn: root A's m7o leaf 200; root B's 405; root A's m7r1 leaf (a SAN naming another address)
//    405; unsigned 405.
// 4. DELETE root A (204), GET no longer lists it, and one more pull request signed by root A's m7o leaf is 405.
// 5. `required_signatures` and the protection off.
// Prints one JSON line per case and `RESULT pass|fail`; exits 1 on any case that differs from the plan.
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const [EDGE, SEED, ADMINFILE] = process.argv.slice(2);
if (!ADMINFILE) { console.error("usage: smime-row.mjs <edge url> <seed dir> <admin token file>"); process.exit(2); }
const seed = JSON.parse(readFileSync(`${SEED}/seed.json`, "utf8"));
const OWNER = seed.owner, REPO = seed.name, EMAIL = seed.users[OWNER].email, OTHER = seed.users.m7r1.email;
const PAT = readFileSync(`${SEED}/${OWNER}.pat`, "utf8").trim();
const ADMIN = readFileSync(ADMINFILE, "utf8").trim();
const V3 = `${EDGE}/api/v3/repos/${OWNER}/${REPO}`;
const ROOTS = `${EDGE}/api/graftyard/v1/admin/smime-roots`;
const T = mkdtempSync(join(tmpdir(), "smime-row-"));
const GNUPG = join(T, "gnupg");
mkdirSync(GNUPG, { mode: 0o700 });
const results = [];
let ok = true;

const run = (cmd, args, opts = {}) => execFileSync(cmd, args, { cwd: T, encoding: "utf8", stdio: ["pipe", "pipe", "pipe"],
  env: { ...process.env, GNUPGHOME: GNUPG, GIT_TERMINAL_PROMPT: "0" }, ...opts });
const ossl = (...a) => run("openssl", a, { env: { ...process.env, SAN: EMAIL } });
async function http(method, url, token, body, type = "application/json") {
  const r = await fetch(url, { method, headers: { authorization: `token ${token}`, accept: "application/vnd.github+json",
    "user-agent": "graftyard-smime-row", ...(body !== undefined ? { "content-type": type } : {}) },
    body: body === undefined ? undefined : type === "application/json" ? JSON.stringify(body) : body,
    signal: AbortSignal.timeout(120_000) });
  const text = await r.text();
  let json; try { json = JSON.parse(text); } catch { json = null; }
  return { status: r.status, json, text };
}
function check(name, got, want, extra = {}) {
  const pass = got === want;
  ok &&= pass;
  const line = { case: name, got, want, pass, ...extra };
  results.push(line);
  console.log(JSON.stringify(line));
}

// 1. Certificates.
writeFileSync(join(T, "x.cnf"), `[ca]
basicConstraints=critical,CA:TRUE
keyUsage=critical,keyCertSign,cRLSign
[leaf]
basicConstraints=CA:FALSE
keyUsage=critical,digitalSignature
extendedKeyUsage=emailProtection
subjectAltName=email:\${ENV::SAN}
`);
writeFileSync(join(GNUPG, "gpgsm.conf"), "disable-crl-checks\n");
const ec = ["-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-nodes"];
for (const r of ["rootA", "rootB"]) {
  ossl("req", "-x509", ...ec, "-keyout", `${r}.key`, "-out", `${r}.pem`, "-days", "2", "-subj", `/CN=BF-83 SMIME ${r}`,
    "-extensions", "ca", "-config", "x.cnf");
}
const issue = (name, by, ext, san, subj) => {
  const env = { ...process.env, SAN: san };
  run("openssl", ["req", "-new", ...ec, "-keyout", `${name}.key`, "-out", `${name}.csr`, "-subj", subj, "-config", "x.cnf"], { env });
  run("openssl", ["x509", "-req", "-in", `${name}.csr`, "-CA", `${by}.pem`, "-CAkey", `${by}.key`, "-CAcreateserial", "-days", "2",
    "-extfile", "x.cnf", "-extensions", ext, "-out", `${name}.pem`], { env });
};
issue("int", "rootA", "ca", EMAIL, "/CN=BF-83 SMIME intermediate");
issue("leafA", "int", "leaf", EMAIL, "/CN=m7o A");
issue("leafSal", "int", "leaf", OTHER, `/CN=m7o wrong SAN/emailAddress=${EMAIL}`);
issue("leafB", "rootB", "leaf", EMAIL, "/CN=m7o B");
const pem = (n) => readFileSync(join(T, `${n}.pem`), "utf8");
const sha1 = (n) => ossl("x509", "-in", `${n}.pem`, "-noout", "-fingerprint", "-sha1").split("=")[1].trim().replaceAll(":", "");
// The signer's home trusts both roots, so gpgsm signs with any leaf; trust here decides nothing on the install.
for (const n of ["rootA", "rootB", "int"]) run("gpgsm", ["--batch", "--import"], { input: pem(n) });
writeFileSync(join(GNUPG, "trustlist.txt"), `${sha1("rootA")} S relax\n${sha1("rootB")} S relax\n`);
const fpr = {};
for (const n of ["leafA", "leafSal", "leafB"]) {
  ossl("pkcs12", "-export", "-inkey", `${n}.key`, "-in", `${n}.pem`, "-certfile", "int.pem", "-out", `${n}.p12`, "-passout", "pass:");
  run("gpgsm", ["--batch", "--pinentry-mode", "loopback", "--passphrase", "", "--import", `${n}.p12`]);
  fpr[n] = sha1(n);
}
ossl("x509", "-in", "rootA.pem", "-outform", "der", "-out", "rootA.der");
const rootSha = execFileSync("sha256sum", [join(T, "rootA.der")], { encoding: "utf8" }).split(" ")[0];
console.log(JSON.stringify({ certificates: "made", rootA_sha256: rootSha }));

// 2. The roots route.
check("POST a leaf certificate", (await http("POST", ROOTS, ADMIN, pem("leafA"), "application/x-pem-file")).status, 422);
check("POST a root as a non-admin", (await http("POST", ROOTS, PAT, pem("rootA"), "application/x-pem-file")).status, 403);
const added = await http("POST", ROOTS, ADMIN, pem("rootA"), "application/x-pem-file");
check("POST root A", added.status, 201, { sha256: added.json?.sha256 });
check("POST answers root A's sha256", added.json?.sha256, rootSha);
const listed = await http("GET", ROOTS, ADMIN);
check("GET after POST lists root A", listed.json?.some?.((r) => r.sha256 === rootSha) ?? false, true,
  { listed: listed.json?.map?.((r) => ({ sha256: r.sha256, name: r.name })) });

// 3. The repository: required_signatures on, then the cases.
const cred = join(T, "cred.sh");
writeFileSync(cred, `#!/bin/sh\n[ "$1" = get ] || exit 0\necho username=${OWNER}\necho "password=${PAT}"\n`, { mode: 0o700 });
const wt = join(T, "wt");
const git = (...a) => run("git", ["-c", "credential.helper=", "-c", `credential.helper=${cred}`, ...a], { cwd: wt });
run("git", ["-c", "credential.helper=", "-c", `credential.helper=${cred}`, "clone", "-q", `${EDGE}/${OWNER}/${REPO}.git`, wt]);
// A freshly seeded repository has no commits: an unsigned first commit on main, before main is protected.
if (!git("ls-remote", "origin", "refs/heads/main").trim()) {
  writeFileSync(join(wt, "README"), "BF-83 S/MIME row\n");
  git("add", "-A");
  git("-c", "user.name=m7o", "-c", `user.email=${EMAIL}`, "commit", "-q", "-m", "first");
  git("push", "-q", "origin", "HEAD:refs/heads/main");
  git("fetch", "-q", "origin");
  console.log(JSON.stringify({ main: "created" }));
}
// The owner is the repository's admin, and a rule that does not include administrators lets an admin's merge through
// (`graftyard_git::merge::check_protection`), so the rule includes them: no checks, no reviews, signatures only.
const prot = await http("PUT", `${V3}/branches/main/protection`, PAT, { required_status_checks: null, enforce_admins: true,
  required_pull_request_reviews: null, restrictions: null });
check("protection on main, administrators included", prot.status, 200);
const sig = await http("POST", `${V3}/branches/main/protection/required_signatures`, PAT);
check("required_signatures on", sig.status, 200, { enabled: sig.json?.enabled });
const stamp = Date.now().toString(36);
async function prCase(name, leaf, want) {
  const branch = `smime/${stamp}-${name.replace(/[^a-z0-9]+/gi, "-").toLowerCase()}`;
  git("checkout", "-q", "-B", branch, "origin/main");
  writeFileSync(join(wt, `smime-${stamp}-${branch.split("/")[1]}.txt`), `${name}\n`);
  git("add", "-A");
  const who = ["-c", "user.name=m7o", "-c", `user.email=${EMAIL}`];
  const signing = leaf ? ["-c", "gpg.format=x509", "-c", `user.signingkey=${fpr[leaf]}`] : [];
  git(...who, ...signing, "commit", "-q", ...(leaf ? ["-S"] : []), "-m", name);
  const head = git("rev-parse", "HEAD").trim();
  const signedLocally = leaf ? /BEGIN SIGNED MESSAGE/.test(git("cat-file", "commit", head)) : false;
  git("push", "-q", "origin", `${branch}:${branch}`);
  const pr = await http("POST", `${V3}/pulls`, PAT, { title: name, head: branch, base: "main" });
  if (pr.status !== 201) { check(`${name}: open`, pr.status, 201, { body: pr.text.slice(0, 200) }); return; }
  let m;
  for (let i = 0; i < 6; i++) {
    m = await http("PUT", `${V3}/pulls/${pr.json.number}/merge`, PAT, { merge_method: "merge" });
    // A merge the shard has not caught up for answers 409 or 503 first; retry those only.
    if (m.status !== 409 && m.status !== 503) break;
    await new Promise((r) => setTimeout(r, 5000));
  }
  check(name, m.status, want, { pr: pr.json.number, head: head.slice(0, 12), signedLocally, message: m.json?.message });
  if (m.status === 200) git("fetch", "-q", "origin", "main");
}
await prCase("signed by root A's leaf for the committer", "leafA", 200);
await prCase("signed by root B's leaf, root B not installed", "leafB", 405);
await prCase("signed by root A's leaf whose SAN is m7r1's", "leafSal", 405);
await prCase("unsigned", null, 405);

// 4. Root A removed: the deviation.
check("DELETE root A", (await http("DELETE", `${ROOTS}/${rootSha}`, ADMIN)).status, 204);
const after = await http("GET", ROOTS, ADMIN);
check("GET after DELETE omits root A", after.json?.some?.((r) => r.sha256 === rootSha) ?? true, false,
  { listed: after.json?.length });
check("DELETE root A again", (await http("DELETE", `${ROOTS}/${rootSha}`, ADMIN)).status, 404);
await prCase("signed by root A's leaf after root A's removal", "leafA", 405);

// 5. Leave the repository as it was.
check("required_signatures off", (await http("DELETE", `${V3}/branches/main/protection/required_signatures`, PAT)).status, 204);
check("protection off main", (await http("DELETE", `${V3}/branches/main/protection`, PAT)).status, 204);
try { run("gpgconf", ["--kill", "all"]); } catch {}
rmSync(T, { recursive: true, force: true });
console.log(`RESULT ${ok ? "pass" : "fail"} (${results.filter((r) => r.pass).length} of ${results.length})`);
process.exit(ok ? 0 : 1);
