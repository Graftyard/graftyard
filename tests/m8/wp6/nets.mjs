// LR-6's networks (`tests/m8/results/m8-wp6-plan.md`, Part 2, "The seed"): N - 1 read networks beside the write
// repository, made through a test-faults edge's `/_bed/identity` as the operator and the API as `m7w`:
//   - org `m8scale`, opened as an org with `m7w` as its admin, and every repository below public, so each of the row's
//     users reads all of them with its own token and no 2,000 x 100 grants;
//   - `m8scale/linux`, the monorepo, seeded from a bare torvalds/linux clone by tests/fanout/b034seed.mjs's plan
//     (tests/fanout/b034plan.py, about 5 GB), pushed by `git push` one plan line at a time;
//   - `m8scale/net<k>` for k in 2..N-1, each a mirror of a bare git/git clone at SMALL_TAG (default v1.0.0, about
//     3.3 MB packed), one `git push` each.
// Writes <out>/nets.json (0600): `[{repo, main, issues}]`, the write repository (seed.json's) first, then the monorepo,
// then the small networks, as drive.mjs NETS reads it. Resumable: a network whose main is already the seeded commit
// is kept, and the monorepo's plan resumes at its next line (`<plan>.<owner_repo>.done`).
//   node tests/m8/wp6/nets.mjs <edge> <bed token file> <out dir> <N> <linux bare> <linux plan> <git bare>
// Prints no token.
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const [EDGE, BEDFILE, OUT, N, LINUX, PLAN, GITGIT] = process.argv.slice(2);
if (!GITGIT) throw new Error("nets.mjs <edge> <bed token file> <out dir> <N> <linux bare> <linux plan> <git bare>");
const BED = readFileSync(BEDFILE, "utf8").trim(), PAT = readFileSync(`${OUT}/m7w.pat`, "utf8").trim();
const seed = JSON.parse(readFileSync(`${OUT}/seed.json`, "utf8"));
const ORG = process.env.ORG ?? "m8scale", ORG_ID = Number(process.env.ORG_ID ?? 7450001), SMALL_TAG = process.env.SMALL_TAG ?? "v1.0.0";
const OP = { account: null, key: null };
const TRI = { name: "Tri", sites: [0, 1, 2], home: 0, generation: 1, moving_from: null, at: 1 };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const say = (...a) => console.log(new Date().toISOString().slice(11, 19), ...a);
const shard = (tag, body) => createHash("sha256").update(tag).update(body).digest().readUInt32BE(0) % 1024;
const be64 = (n) => { const b = Buffer.alloc(8); b.writeBigInt64BE(BigInt(n)); return b; };

async function commit(chain, op, ...allowed) {
  for (let i = 0; ; i++) {
    let v = null, why;
    try {
      const r = await fetch(`${EDGE}/_bed/identity`, { method: "POST", headers: { "x-bed-token": BED },
        body: JSON.stringify({ chain, create: /^(names|tokens):/.test(chain), cmd: { cred: OP, op } }), signal: AbortSignal.timeout(120_000) });
      const t = await r.text();
      try { v = JSON.parse(t); } catch { v = null; }
      why = v?.outcome?.refused?.err ?? `${r.status} ${t.slice(0, 200)}`;
    } catch (e) { why = String(e).slice(0, 200); }
    if (!v?.outcome && i < 10) { await sleep(Math.min(2000 * (i + 1), 20_000)); continue; }
    if (!v?.outcome?.ok && !allowed.some((a) => String(why).startsWith(a))) throw new Error(`${chain} ${Object.keys(op)[0]}: ${why}`);
    return v.outcome;
  }
}
async function api(method, path, body) {
  for (let i = 0; ; i++) {
    const r = await fetch(`${EDGE}/api/v3${path}`, { method, headers: { authorization: `token ${PAT}`, accept: "application/vnd.github+json",
      "content-type": "application/json", "user-agent": "graftyard-m8scale" }, body: body && JSON.stringify(body), signal: AbortSignal.timeout(120_000) })
      .catch((e) => ({ status: 0, text: async () => String(e) }));
    const t = await r.text();
    if ((r.status >= 500 || r.status === 0) && i < 8) { await sleep(3000 * (i + 1)); continue; }
    let b; try { b = t ? JSON.parse(t) : null; } catch { b = t.slice(0, 200); }
    return { status: r.status, body: b };
  }
}

// The org: as seed.mjs makes `m7w`, but opened as an org, with m7w (seed.account) its admin.
const acct = `names:${shard("graftyard/names/account/", be64(ORG_ID))}`;
await commit(acct, { PutAccount: { id: ORG_ID, suspended: false, sessions_not_before: 0 } });
await commit(acct, { InitPlacement: { owner: ORG_ID, record: TRI } }, "RecordExists");
await commit(`names:${shard("graftyard/names/login/", Buffer.from(ORG))}`, { ClaimLogin: { login: ORG, kind: "Org", account: ORG_ID } }, "Taken");
await commit(acct, { SetAccountLogin: { account: ORG_ID, login: ORG } });
await commit(`authz:${ORG_ID}`, { Open: { kind: "Org", enterprise: null } }, "AlreadyOpened");
await commit(`authz:${ORG_ID}`, { SetMember: { user: seed.account, role: "Admin" } });
say(`org ${ORG} = ${ORG_ID}, ${seed.login} admin`);

// git with a credential helper reading a 0600 file, as seed.mjs does.
const dir = mkdtempSync(join(tmpdir(), "m8nets-"));
writeFileSync(join(dir, ".tok"), PAT, { mode: 0o600 });
writeFileSync(join(dir, ".cred.sh"), `#!/bin/sh\n[ "$1" = get ] || exit 0\necho username=x\necho "password=$(cat "${dir}/.tok")"\n`, { mode: 0o700 });
const git = (args, cwd) => execFileSync("git", ["-c", "credential.helper=", "-c", `credential.helper=${dir}/.cred.sh`, "-c", "http.postBuffer=104857600", ...args],
  { cwd, stdio: ["ignore", "pipe", "pipe"], env: { ...process.env, GIT_TERMINAL_PROMPT: "0" }, maxBuffer: 1 << 26 }).toString().trim();

async function repo(name) {
  const full = `${ORG}/${name}`;
  let r = await api("GET", `/repos/${full}`);
  if (r.status !== 200) {
    const made = await api("POST", `/orgs/${ORG}/repos`, { name, private: false, visibility: "public" });
    if (made.status !== 201) throw new Error(`create ${full}: ${made.status} ${JSON.stringify(made.body).slice(0, 200)}`);
    for (let i = 0; i < 40 && (r = await api("GET", `/repos/${full}`)).status !== 200; i++) await sleep(3000);
  }
  if (r.body?.private !== false) throw new Error(`${full} is not public: ${JSON.stringify(r.body).slice(0, 200)}`);
  return full;
}
const remoteMain = (full) => { try { return git(["ls-remote", `${EDGE}/${full}.git`, "refs/heads/main"], dir).split(/\s/)[0] || null; } catch { return null; } };

const nets = [{ repo: seed.name, main: null, issues: seed.issues - 4 }];

// The monorepo, by b034seed.mjs's plan lines: `<commit> <ref> <bytes>`; main is the plan's last `main` line.
const linux = await repo("linux");
const lines = readFileSync(PLAN, "utf8").trim().split("\n").filter((l) => !l.startsWith("#")).map((l) => l.split(" "));
const doneFile = `${PLAN}.${linux.replace(/\//g, "_")}.done`;
let from = existsSync(doneFile) ? Number(readFileSync(doneFile, "utf8")) + 1 : 0;
const t0 = Date.now();
for (let i = from; i < lines.length; i++) {
  const [c, ref] = lines[i];
  for (let a = 0; ; a++) {
    try { git(["push", "-q", `${EDGE}/${linux}.git`, `+${c}:${ref}`], LINUX); break; } catch (e) {
      if (a >= 11) throw new Error(`linux line ${i + 1}: ${String(e.stderr ?? e).split("\n").filter(Boolean).slice(-2).join(" | ").slice(0, 200)}`);
      await sleep(15_000 * Math.min(a + 1, 6));
    }
  }
  writeFileSync(doneFile, String(i));
  if ((i + 1) % 10 === 0) say(`linux ${i + 1}/${lines.length} in ${Math.round((Date.now() - t0) / 1000)} s`);
}
const linuxMain = lines.filter(([, ref]) => ref === "refs/heads/main").at(-1)[0];
if (remoteMain(linux) !== linuxMain) throw new Error(`${linux}: main is not the plan's ${linuxMain}`);
nets.push({ repo: linux, main: linuxMain, issues: 0 });
say(`${linux} seeded at ${linuxMain.slice(0, 12)}`);

// The small networks: git/git at SMALL_TAG, one push each.
const small = git(["rev-parse", `${SMALL_TAG}^{commit}`], GITGIT);
for (let k = 2; k < Number(N); k++) {
  const full = await repo(`net${k}`);
  if (remoteMain(full) !== small) {
    for (let a = 0; ; a++) {
      try { git(["push", "-q", `${EDGE}/${full}.git`, `+${small}:refs/heads/main`], GITGIT); break; } catch (e) {
        if (a >= 5) throw new Error(`${full}: ${String(e.stderr ?? e).split("\n").filter(Boolean).slice(-2).join(" | ").slice(0, 200)}`);
        await sleep(10_000 * (a + 1));
      }
    }
  }
  nets.push({ repo: full, main: small, issues: 0 });
  if (k % 10 === 0) say(`${k} networks`);
}
writeFileSync(`${OUT}/nets.json`, JSON.stringify(nets, null, 1), { mode: 0o600 });
say(`nets.json: ${nets.length} networks`);
