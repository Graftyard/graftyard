// F229's network GC hosted on graft-m2b (tests/m7/results/f229-network-gc-hosted-plan.md), on the lead's GO of
// 2026-12-05 with a $1 stop. Drives the test-faults edge as the m2b owner (`tokens.txt` line 1) on its own root
// `m2b/f229` and fork `m2b/f229f`, and the bed routes behind the bed token. Each phase prints JSON lines and keeps what
// later phases need in $F229_HOME/state.json; token values stay in files and are never printed.
//
//   GRAFT_EDGE=... node tests/m7/wp12/f229.mjs <phase> [args]
//
// Phases:
//   setup     the root (created over REST, `main` pushed) and its fork; their repository ids, for GRAFTYARD_GC_CHAINS
//   windows   the GC window hook on both chains: cruft, ref_log and consumed keep F229_WIN_MS (10 min), every 2 min
//   doomed    branch `x` on the fork: 1,000 random 2 KiB blobs (a stored pack F over INLINE_MAX); then `x` deleted.
//             X is one of its blobs; F's id comes from the fork's markers
//   race      line 2: waits until the root's cruft holding X is about to expire, then, until the expiring network run
//             commits plus one push, every 45 s starts P_i to `refs/heads/p/<i>` of the fork: a commit on x's tip
//             adding one file, sent as a raw receive-pack whose pack is thin against x's tip (it carries neither X nor
//             x's tree), held F229_HOLD_MS (150 s) at the edge between its validate and its commit send
//             (`x-graft-push-hold-ms`), so pushes validated before the run commit after it. Each result: HTTP status,
//             report-status, and the root's `expired` before the push and after its answer
//   young     the young-member line: a second fork `m2b/f229g` created 4 minutes before the earliest expiring run,
//             so its `gc_start` is inside the window when the root plans that run; the site logs `expiry withheld`
//             (read by `sweeplog.py --grep`) until the window passes
//   guard     line 7: the same kind of push with `x-graft-test-walked: 0` (expect 503 GcBehind once an expiring
//             network run committed), then without it (expect it to commit)
//   state     the root's GC read (network runs, expired, confirmed, kept packs) and the fork's `Seen` (gcRoots)
//   heads     F and every pack the network runs consumed, in each bucket (pack and marker)
//   live      line 4: whether the confirming run's live pack's `.idx` names X, read from each bucket (R2 API)
//   verify    line 3: clones of the fork and the root pinned to shards 0, 1 and 2 and unpinned: X and every committed
//             P tip present (`git cat-file -e`), and `git fsck --connectivity-only`
import { execFileSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";

const [phase, ...args] = process.argv.slice(2);
const EDGE = process.env.GRAFT_EDGE;
if (!EDGE || !phase) throw new Error("usage: GRAFT_EDGE=.. node f229.mjs <phase>");
const M = `${process.env.HOME}/.graft-m2b`;
const NAME = process.env.F229_NAME ?? "f229";
const HOME = process.env.F229_HOME ?? `${M}/${NAME}`;
const BED = readFileSync(process.env.BED_TOKEN_FILE ?? `${M}/bed.token`, "utf8").trim();
const TOKEN = readFileSync(`${M}/tokens.txt`, "utf8").split("\n")[0].split(" ")[0];
// A rerun takes fresh repositories (F229_NAME, such as f229r): the root, its fork, and the young-member fork.
const OWNER = "m2b", ROOT = NAME, FORK = `${NAME}f`, FORK2 = `${NAME}g`;
const WIN = Number(process.env.F229_WIN_MS ?? 600_000);
mkdirSync(HOME, { recursive: true, mode: 0o700 });
const statePath = `${HOME}/state.json`;
const state = existsSync(statePath) ? JSON.parse(readFileSync(statePath, "utf8")) : {};
const save = () => writeFileSync(statePath, JSON.stringify(state, null, 2));
const out = (o) => console.log(JSON.stringify({ at: new Date().toISOString(), ...o }));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function bed(path, body, method = body === undefined ? "GET" : "POST") {
  const r = await fetch(`${EDGE}${path}`, {
    method, headers: { "x-bed-token": BED, "content-type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body), signal: AbortSignal.timeout(180_000),
  });
  const t = await r.text();
  try { return { status: r.status, json: JSON.parse(t) }; } catch { return { status: r.status, text: t.slice(0, 400) }; }
}
async function api(method, path, body) {
  const r = await fetch(EDGE + path, {
    method, signal: AbortSignal.timeout(300_000),
    headers: { accept: "application/vnd.github+json", authorization: `token ${TOKEN}`, "user-agent": "graftyard-f229/1",
      ...(body ? { "content-type": "application/json" } : {}) },
    body: body ? JSON.stringify(body) : undefined,
  });
  const text = await r.text();
  let json = null;
  try { json = JSON.parse(text); } catch {}
  return { status: r.status, json, text: text.slice(0, 300) };
}
const remote = (name) => {
  const u = new URL(`${EDGE}/${OWNER}/${name}.git`);
  u.username = "x"; u.password = TOKEN;
  return u.toString();
};
const git = (dir, ...a) => execFileSync("git", ["-C", dir, ...a], { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"], maxBuffer: 1 << 28, timeout: 600_000 });
const gitIn = (dir, input, ...a) => execFileSync("git", ["-C", dir, ...a], { input, maxBuffer: 1 << 28, timeout: 600_000 });
const work = `${HOME}/work`;

// The root's GC read (`graftyard_git::gc::read`) and the fork's member roots (its `Seen` of the root).
async function rootGc() {
  const r = await bed("/_bed/identity", { chain: `repo:${state.root}`, read: { ranges: true } });
  return r.json?.value?.gc ?? null;
}
async function forkSeen() {
  const r = await bed("/_bed/identity", { chain: `repo:${state.fork}`, read: { gcRoots: true } });
  return r.json?.value?.root_seen ?? null;
}
const summary = (gc) => gc && {
  runs: gc.runs.map((r) => r.index), expired: gc.expired, confirmed: gc.confirmed,
  network: gc.network.map(([i, n]) => ({ i, expired: n.expired, confirms: n.confirms, members: n.members.map(([m, p]) => [m, p.length]) })),
};

// One pkt-line.
const pkt = (s) => { const b = Buffer.from(s); return Buffer.concat([Buffer.from((b.length + 4).toString(16).padStart(4, "0")), b]); };

// P_i: a commit on x's tip adding `p/<i>`, sent as one raw receive-pack request whose pack is thin against x's tip
// (`pack-objects --thin`, so it carries neither X nor x's tree). `extra` are request headers (the guard's override).
async function pushP(i, extra = {}) {
  git(work, "checkout", "-q", "--detach", state.x.tip);
  writeFileSync(`${work}/p-${i}`, `${i} ${randomBytes(8).toString("hex")}\n`);
  git(work, "add", `p-${i}`); git(work, "commit", "-qm", `P ${i}`);
  const tip = git(work, "rev-parse", "HEAD").trim();
  const pack = gitIn(work, `${tip}\n^${state.x.tip}\n`, "pack-objects", "--revs", "--thin", "--stdout", "-q");
  const ref = `refs/heads/p/${i}`;
  const body = Buffer.concat([pkt(`${"0".repeat(40)} ${tip} ${ref}\0report-status agent=graftyard-f229\n`), Buffer.from("0000"), pack]);
  const t0 = Date.now();
  const r = await fetch(`${EDGE}/${OWNER}/${FORK}.git/git-receive-pack`, {
    method: "POST", body, signal: AbortSignal.timeout(300_000),
    headers: { authorization: `Basic ${Buffer.from(`x:${TOKEN}`).toString("base64")}`, "user-agent": "git/2.43.0",
      "content-type": "application/x-git-receive-pack-request", accept: "application/x-git-receive-pack-result", ...extra },
  });
  const text = Buffer.from(await r.arrayBuffer()).toString("latin1");
  const report = [...text.matchAll(/(unpack [^\n]*|ok refs\/[^\n]*|ng refs\/[^\n]*)/g)].map((m) => m[1]);
  const committed = r.status === 200 && report.some((l) => l === `ok ${ref}`);
  return { i, tip, ref, status: r.status, ms: Date.now() - t0, report, committed, body: committed ? undefined : text.replace(/[^\x20-\x7e]/g, " ").slice(0, 240) };
}

// The pack ids and kept packs in each bucket, through the bed's heads route on the network root.
async function heads(ids) {
  const r = await bed(`/_bed/heads?repo=${state.root}`, { ids });
  return (r.json ?? []).map((h) => ({ id: h.id.slice(-8), buckets: h.buckets.map((b) => `${b.site}:${b.pack ? "P" : "-"}${b.marker ? "M" : "-"}`).join(" ") }));
}

const phases = {
  async setup() {
    let root = await api("GET", `/api/v3/repos/${OWNER}/${ROOT}`);
    if (root.status === 404) root = await api("POST", "/api/v3/user/repos", { name: ROOT, private: false });
    if (!root.json?.id) throw new Error(`setup: root ${root.status} ${root.text}`);
    state.root = root.json.id;
    rmSync(work, { recursive: true, force: true });
    execFileSync("git", ["init", "-q", "-b", "main", work]);
    git(work, "config", "user.email", "f229@m2b.example"); git(work, "config", "user.name", "f229");
    try {
      git(work, "fetch", "-q", remote(ROOT), "main"); git(work, "reset", "-q", "--hard", "FETCH_HEAD");
    } catch {
      writeFileSync(`${work}/README`, "F229\n");
      git(work, "add", "README"); git(work, "commit", "-qm", "main");
      git(work, "push", "-q", remote(ROOT), "main");
    }
    let fork = await api("GET", `/api/v3/repos/${OWNER}/${FORK}`);
    if (fork.status === 404) fork = await api("POST", `/api/v3/repos/${OWNER}/${ROOT}/forks`, { name: FORK });
    if (!fork.json?.id) throw new Error(`setup: fork ${fork.status} ${fork.text}`);
    state.fork = fork.json.id;
    // The fork's `main` once its finish copied the root's branches.
    let ready = false;
    for (let i = 0; i < 30 && !ready; i++) {
      try { ready = git(work, "ls-remote", remote(FORK), "refs/heads/main").trim().length > 0; } catch {}
      if (!ready) await sleep(5000);
    }
    save();
    out({ phase: "setup", root: state.root, fork: state.fork, fork_ready: ready, gc_chains: `${state.root},${state.fork}` });
    if (!ready) throw new Error("setup: the fork never showed main");
  },

  async windows() {
    const w = { cruft_keep_ms: WIN, ref_log_keep_ms: WIN, consumed_keep_ms: WIN, every_ms: Number(process.env.F229_EVERY_MS ?? 120_000) };
    const res = {};
    for (const repo of [state.root, state.fork]) {
      const r = await bed(`/_bed/gc_windows?repo=${repo}`, w);
      res[repo] = { status: r.status, answer: r.json ?? r.text };
    }
    state.windows = { ...w, set: Date.now() };
    save();
    out({ phase: "windows", windows: w, chains: res });
    if (Object.values(res).some((r) => r.status !== 200 || r.answer?.recorded == null)) throw new Error("windows: not recorded on both chains");
  },

  async doomed() {
    git(work, "fetch", "-q", remote(FORK), "main");
    git(work, "checkout", "-q", "-B", "x", "FETCH_HEAD");
    mkdirSync(`${work}/d`, { recursive: true });
    for (let i = 0; i < 1000; i++) writeFileSync(`${work}/d/${String(i).padStart(4, "0")}`, randomBytes(2048));
    git(work, "add", "d"); git(work, "commit", "-qm", "x: 1,000 blobs");
    const tip = git(work, "rev-parse", "HEAD").trim();
    const X = git(work, "rev-parse", "HEAD:d/0000").trim();
    const objects = git(work, "rev-list", "--objects", tip, "--not", "FETCH_HEAD").trim().split("\n").map((l) => l.split(" ")[0]);
    git(work, "push", "-q", remote(FORK), "x");
    const m = await bed(`/_bed/markers?repo=${state.fork}&index=1`);
    const F = (m.json ?? []).filter((p) => p.stored).map((p) => p.id).at(-1);
    const t0 = Date.now();
    git(work, "push", "-q", remote(FORK), ":x");
    git(work, "checkout", "-q", "--detach");
    git(work, "branch", "-q", "-D", "x");
    rmSync(`${work}/d`, { recursive: true, force: true });
    state.x = { tip, X, F, objects: objects.length, deleted: t0 };
    save();
    out({ phase: "doomed", tip, X, F, objects: objects.length, deleted_at: new Date(t0).toISOString() });
  },

  async race() {
    const hold = Number(process.env.F229_HOLD_MS ?? 150_000);
    const wall = Date.now() + Number(args[0] ?? 2400) * 1000;
    state.p = state.p ?? [];
    let i = state.p.length;
    // X stays a root through the fork's `ref_log` for WIN after `x`'s delete, enters a cruft generation at the next
    // run, and expires WIN after that: start 4 minutes before the earliest expiring run.
    for (;;) {
      const gc = await rootGc();
      if (gc?.expired != null) break;
      if (Date.now() >= state.x.deleted + 2 * WIN - 240_000) break;
      if (Date.now() > wall) return out({ phase: "race", error: "no cruft generation near its keep before the wall" });
      out({ phase: "race", waiting: summary(gc) });
      await sleep(30_000);
    }
    const inflight = [];
    let expiredAt = null, after = 0;
    while (Date.now() < wall && after < 2) {
      const before = (await rootGc())?.expired ?? null;
      if (before != null && expiredAt == null) expiredAt = before;
      if (expiredAt != null) after++;
      const n = i++;
      inflight.push(pushP(n, { "x-graft-push-hold-ms": String(hold), "x-bed-token": BED }).then(async (r) => {
        const done = (await rootGc())?.expired ?? null;
        const row = { ...r, hold, expired_before: before, expired_after: done, t: Date.now() };
        state.p.push(row);
        save();
        out({ phase: "race", ...row });
      }));
      await sleep(Number(process.env.F229_EVERY_PUSH_MS ?? 45_000));
    }
    await Promise.all(inflight);
    const raced = state.p.filter((p) => p.hold && p.expired_before == null && p.expired_after != null);
    out({ phase: "race", pushes: state.p.length, committed: state.p.filter((p) => p.committed).length, expired: expiredAt,
      raced: raced.map((p) => ({ i: p.i, status: p.status, committed: p.committed })),
      pass: raced.length > 0 && raced.every((p) => p.committed || p.status === 503) });
  },

  async young() {
    // Wait for the moment the earliest expiring run comes due (as `race` does), then fork again.
    while (Date.now() < state.x.deleted + 2 * WIN - 240_000) await sleep(15_000);
    let f = await api("GET", `/api/v3/repos/${OWNER}/${FORK2}`);
    if (f.status === 404) f = await api("POST", `/api/v3/repos/${OWNER}/${ROOT}/forks`, { name: FORK2 });
    if (!f.json?.id) throw new Error(`young: fork ${f.status} ${f.text}`);
    state.fork2 = f.json.id; state.fork2_at = Date.now();
    save();
    out({ phase: "young", fork2: state.fork2, created: new Date(state.fork2_at).toISOString(),
      young_until_about: new Date(state.fork2_at + WIN + 120_000).toISOString() });
  },

  async guard() {
    const gc = summary(await rootGc());
    const forced = await pushP(`g${Date.now()}`, { "x-graft-test-walked": "0", "x-bed-token": BED });
    const plain = await pushP(`h${Date.now()}`);
    state.p = state.p ?? [];
    state.p.push({ ...forced, guard: "forced" }, { ...plain, guard: "plain" });
    save();
    const behind = /behind object GC/.test(forced.body ?? "");
    out({ phase: "guard", expired: gc?.expired ?? null, forced: { status: forced.status, committed: forced.committed, gc_behind: behind, body: forced.body },
      plain: { status: plain.status, committed: plain.committed, report: plain.report },
      pass: gc?.expired != null && forced.status === 503 && behind && plain.committed });
  },

  async state() {
    const gc = await rootGc();
    out({ phase: "state", root: summary(gc), keep: gc?.keep?.map((p) => p.Stored?.id?.slice(-8) ?? "inline"), fork_seen: await forkSeen(),
      since_delete_s: state.x ? Math.round((Date.now() - state.x.deleted) / 1000) : null });
  },

  async heads() {
    const gc = await rootGc();
    const consumed = new Set();
    for (const [, n] of gc?.network ?? []) for (const [, ps] of n.members) ps.forEach((p) => consumed.add(p));
    for (const r of gc?.runs ?? []) if (gc.network.some(([i, n]) => i === r.index && n.expired)) r.consumed.forEach((p) => consumed.add(p));
    const ids = [...new Set([state.x?.F, ...consumed].filter(Boolean))];
    const packs = await heads(ids);
    const f = packs.find((p) => p.id === state.x?.F?.slice(-8));
    const fGone = !!f && !/P/.test(f.buckets);
    out({ phase: "heads", confirmed: gc?.confirmed ?? null, expired: gc?.expired ?? null, F: state.x?.F?.slice(-8), F_gone: fGone,
      F_gone_before_confirm: fGone && gc?.confirmed == null, packs });
    if (fGone && gc?.confirmed == null) process.exitCode = 3;
  },

  async live() {
    const gc = await rootGc();
    const conf = (gc?.network ?? []).find(([, n]) => n.confirms != null);
    if (!conf) return out({ phase: "live", confirmed: null });
    const run = gc.runs.find((r) => r.index === conf[0]);
    const H = { authorization: `Bearer ${process.env.CLOUDFLARE_API_TOKEN}` };
    const base = `https://api.cloudflare.com/client/v4/accounts/${process.env.CLOUDFLARE_ACCOUNT_ID}/r2/buckets`;
    const per = {};
    for (const b of ["a", "b", "c"]) {
      per[b] = [];
      for (const id of run?.keep ?? []) {
        const key = `pack/${state.root}/${id}.idx`;
        const r = await fetch(`${base}/graft-m2b-site-${b}-packs/objects/${encodeURIComponent(key)}`, { headers: H });
        if (r.status !== 200) { per[b].push({ pack: id.slice(-8), status: r.status }); continue; }
        const buf = Buffer.from(await r.arrayBuffer());
        const n = buf.readUInt32BE(8 + 255 * 4);
        let hasX = false;
        for (let k = 0; k < n && !hasX; k++) hasX = buf.subarray(8 + 1024 + k * 20, 8 + 1024 + (k + 1) * 20).toString("hex") === state.x.X;
        per[b].push({ pack: id.slice(-8), objects: n, X: hasX });
      }
    }
    out({ phase: "live", confirming_run: conf[0], confirms: conf[1].confirms, buckets: per,
      pass: Object.values(per).some((l) => l.some((p) => p.X)) });
  },

  async verify() {
    const tips = (state.p ?? []).filter((p) => p.committed).map((p) => p.tip);
    const res = [];
    for (const name of [FORK, FORK2, ROOT]) {
      for (const shard of [0, 1, 2, null]) {
        const dir = `${HOME}/verify-${name}-${shard ?? "u"}`;
        rmSync(dir, { recursive: true, force: true });
        const h = shard == null ? [] : ["-c", `http.extraHeader=x-graft-shard: ${shard}`, "-c", `http.extraHeader=x-bed-token: ${BED}`];
        let err = null;
        try {
          execFileSync("git", [...h, "clone", "-q", "--mirror", remote(name), dir], { stdio: ["ignore", "pipe", "pipe"], timeout: 600_000 });
        } catch (e) { err = String(e.stderr ?? e).split("\n").find((l) => /fatal|error/.test(l))?.slice(0, 160) ?? "failed"; }
        const has = (o) => { try { git(dir, "cat-file", "-e", o); return true; } catch { return false; } };
        let fsck = null;
        if (!err) { try { git(dir, "fsck", "--connectivity-only", "--no-progress"); fsck = "ok"; } catch (e) { fsck = String(e.stderr ?? e).slice(0, 200); } }
        const row = { repo: name, shard: shard ?? "unpinned", err, fsck,
          X: err ? null : name === FORK ? has(state.x.X) : null,
          p_tips: err ? null : name === FORK ? `${tips.filter(has).length}/${tips.length}` : null };
        res.push(row);
        out({ phase: "verify", ...row });
        rmSync(dir, { recursive: true, force: true });
      }
    }
    const pass = res.every((r) => !r.err && r.fsck === "ok" && (r.repo !== FORK || (r.X && r.p_tips === `${tips.length}/${tips.length}`)));
    out({ phase: "verify", committed_p: tips.length, pass });
    if (!pass) process.exitCode = 4;
  },
};

if (!phases[phase]) throw new Error(`phase: ${Object.keys(phases).join(" ")}`);
await phases[phase]();
