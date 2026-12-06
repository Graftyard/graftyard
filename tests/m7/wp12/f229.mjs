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
//   doomed    once the fork's `gc_start` exists (before it a ref move writes no `ref_log` row, so a deleted `x` would
//             never be a root: run 3's harness bug), branch `x` on the fork: 1,000 random 2 KiB blobs (a stored pack F
//             over INLINE_MAX); then `x` deleted. X is one of its blobs; F's id comes from the fork's markers
//   wake      x's tip stays a root through the fork's `ref_log` until a fork entry WIN after the delete prunes it, and
//             a root whose own refs and packs did not move plans no run whatever its forks did (`gc::plan`, F330). So:
//             fork ref creates until the fork's `gcRoots` no longer name x's tip, then one root ref create, after
//             which the root's next run writes the cruft generation holding X
//   young     the young-member line: a second fork `m2b/f229g` created 4 minutes before the cruft run's generation
//             comes due, so its `gc_start` is inside the window when the root plans that run; the site logs `expiry
//             withheld` (read by `sweeplog.py --grep`) until the window passes
//   race      line 2: waits until F229_LEAD_MS (30 s) before the earliest expiring run (the cruft run plus WIN, or the
//             young fork's `gc_start` plus WIN, whichever is later), then, until the expiring network run commits plus
//             two pushes, every 45 s starts P_i to `refs/heads/p/<i>` of the fork: a commit on x's tip adding one file,
//             sent as a raw receive-pack whose pack is thin against x's tip (it carries neither X nor x's tree), held
//             F229_HOLD_MS (240 s: run 3's expiring run landed 26 s after its earliest moment, so even the first push
//             commits after it rather than making X live first; under fetch's 300 s headers timeout) at the edge
//             between its validate and its commit send (`x-graft-push-hold-ms`), so pushes validated before the run
//             commit after it. Each result: HTTP status, report-status, and the root's `expired` before the push and
//             after its answer
//   rescue    line 6.1 (tests/m7/results/f229-rescue-plan.md, in place of `race` and `young`): from F229_RESCUE_LEAD_MS
//             (60 s) before the earliest expiring run until the root's `expired` is set, every 15 s P_i as in `race`,
//             with `x-graft-push-hold-until-expired` (300 s asked, the edge caps it at 240 s) and `x-graft-test-walked`
//             past any index: each waits at the edge after its validate until the root's expiring run commits, then
//             commits about 5 s after it. The order check, on the fork's log: every committed P's entry is after the
//             run's commit and before the fork's `Seen` of it, or the stage is invalid (exit 6, the chain tears down)
//   probe     lines 6.2 and 6.3, run by `rescue` 30 s after the run expired, before the confirming run: `/_bed/catchup` on the fork's shards
//             0, 1 and 2 (each answer's `rescued`), then a fork clone pinned to each: every committed P tip, X, fsck
//   afterdrop line 6.4: once the expiring run's held packs are gone from every bucket, every shard torn down
//             (`teardown.py --sweep`), then the fork cloned pinned to each shard: every committed P tip, X, fsck. A
//             clone the edge answers 503 is tried again for up to 90 s (`f229clone.mjs`), and every non-2xx answer
//             (status, first 300 bytes, path, time) is kept in the phase's log and `state.afterdrop`. Run alone
//             (`F229_STAGE=afterdrop` in `f229chain.sh`) on a fork whose rescue stage already ran and whose held packs
//             are gone, such as run 5's f229w
//   guard     line 7: a push on the fork's `main` (never on x, which may have expired) with `x-graft-test-walked: 0`
//             (expect 503 GcBehind once an expiring network run committed), then without it (expect it to commit)
//   since     now on Cloudflare's clock less 5 s, through the edge's `Date` offset, for a Workers Logs search's start
//   state     the root's GC read (network runs, expired, confirmed, kept packs) and the fork's `Seen` (gcRoots)
//   heads     F and every pack the network runs consumed, in each bucket (pack and marker)
//   live      line 4: whether the confirming run's live pack's `.idx` names X, read from each bucket (R2 API)
//   verify    line 3: clones of the fork and the root pinned to shards 0, 1 and 2 and unpinned: every committed P tip
//             present, and X too once a raced P committed (it reaches X; with none X expired legitimately)
//             (`git cat-file -e`), and `git fsck --connectivity-only`
import { execFileSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import { setDefaultResultOrder } from "node:dns";
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { cloneWithRetry } from "./f229clone.mjs";
import { cruftRun as firstCruftRun, deadline, edgeOffset, edgeSince, newestRun, toOrb } from "./f229time.mjs";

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
// The lead's bound for run 4: a phase that waits past its plan by more than one window plus a planner pass ends the
// row (the chain tears down) rather than waits.
const LATE = WIN + Number(process.env.F229_EVERY_MS ?? 120_000);
mkdirSync(HOME, { recursive: true, mode: 0o700 });
const statePath = `${HOME}/state.json`;
const state = existsSync(statePath) ? JSON.parse(readFileSync(statePath, "utf8")) : {};
const save = () => writeFileSync(statePath, JSON.stringify(state, null, 2));
const out = (o) => console.log(JSON.stringify({ at: new Date().toISOString(), ...o }));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
// Run 4's `wake` died on one read whose every connect failed ENETUNREACH (the orb has no IPv6 route, and that lookup
// tried only the edge's IPv6 addresses). IPv4 first, and a fetch whose connect failed (nothing was sent, so a POST is
// safe to send again) is tried up to 6 times, 10 s apart.
setDefaultResultOrder("ipv4first");
const CONNECT = new Set(["ENETUNREACH", "EHOSTUNREACH", "ECONNREFUSED", "EAI_AGAIN", "ENOTFOUND", "UND_ERR_CONNECT_TIMEOUT"]);
async function fetchRetry(url, init) {
  for (let k = 1; ; k++) {
    try {
      return await fetch(url, init);
    } catch (e) {
      const code = e?.cause?.code ?? e?.cause?.errors?.[0]?.code;
      if (k >= 6 || !CONNECT.has(code)) throw e;
      console.error(JSON.stringify({ at: new Date().toISOString(), retry: k, code, path: new URL(url).pathname }));
      await sleep(10_000);
    }
  }
}

async function bed(path, body, method = body === undefined ? "GET" : "POST") {
  const r = await fetchRetry(`${EDGE}${path}`, {
    method, headers: { "x-bed-token": BED, "content-type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body), signal: AbortSignal.timeout(180_000),
  });
  const t = await r.text();
  try { return { status: r.status, json: JSON.parse(t) }; } catch { return { status: r.status, text: t.slice(0, 400) }; }
}
async function api(method, path, body) {
  const r = await fetchRetry(EDGE + path, {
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
// A member's `gc::MemberRoots` (`{"gcRoots": true}`): its roots, `gc_start` and `Seen`.
async function memberRoots(repo) {
  const r = await bed("/_bed/identity", { chain: `repo:${repo}`, read: { gcRoots: true } });
  return r.json?.value ?? null;
}
async function forkSeen() {
  return (await memberRoots(state.fork))?.root_seen ?? null;
}
// An object id as the JSON gives it: hex, or ObjectId's derived form, 20 numbers.
const hex = (o) => (typeof o === "string" ? o : Buffer.from(o).toString("hex"));
// The orb's clock is never compared with the edge's (run 4b: 70 s apart; `f229time.mjs`). The root's first run after
// the one `wake` read before its root push that wrote a cruft generation: the one holding X.
async function cruftRun() {
  return firstCruftRun((await rootGc())?.runs ?? [], state.x.woke_after);
}
// orb minus edge, from three `Date` headers of the edge read now; each phase that turns an edge time into a wait reads
// it again.
async function offset() {
  const samples = [];
  for (let k = 0; k < 3; k++) {
    const sent = Date.now();
    const r = await fetchRetry(`${EDGE}/api/v3/meta`, { headers: { "user-agent": "graftyard-f229/1" }, signal: AbortSignal.timeout(30_000) });
    const got = Date.now();
    await r.arrayBuffer();
    samples.push({ sent, got, date: Date.parse(r.headers.get("date")) });
    await sleep(337);
  }
  const off = edgeOffset(samples);
  out({ phase, clock: { orb_minus_edge_ms: off } });
  return off;
}
// Sleeps until an orb wall time `t`, rechecking every 15 s.
async function sleepUntil(t) {
  while (Date.now() < t) await sleep(Math.min(15_000, Math.max(250, t - Date.now())));
}
// A wait's bound runs on the monotonic clock.
async function until(what, f, ms = 15_000, wall = 3_600_000) {
  const d = deadline(wall);
  for (;;) {
    const v = await f();
    if (v) return v;
    if (d.passed()) throw new Error(`${phase}: no ${what} within ${wall / 1000} s`);
    await sleep(ms);
  }
}
// The fork's log on its leader (`/_bed/log`), every page.
async function forkLog() {
  const all = [];
  for (let from = 1; ;) {
    const r = await bed(`/_bed/log?repo=${state.fork}&from=${from}`);
    if (r.status !== 200 || !Array.isArray(r.json)) throw new Error(`${phase}: /_bed/log ${r.status} ${r.text}`);
    if (!r.json.length) return all;
    all.push(...r.json);
    from = r.json.at(-1).index + 1;
  }
}
// The fork (or `name`) cloned pinned to `shard` (null: unpinned), with whether it has each of `objs`, and fsck.
function pinnedClone(name, shard, objs, tag) {
  const dir = `${HOME}/${tag}-${name}-${shard ?? "u"}`;
  rmSync(dir, { recursive: true, force: true });
  const h = shard == null ? [] : ["-c", `http.extraHeader=x-graft-shard: ${shard}`, "-c", `http.extraHeader=x-bed-token: ${BED}`];
  let err = null;
  try {
    execFileSync("git", [...h, "clone", "-q", "--mirror", remote(name), dir], { stdio: ["ignore", "pipe", "pipe"], timeout: 600_000 });
  } catch (e) { err = String(e.stderr ?? e).split("\n").find((l) => /fatal|error/.test(l))?.slice(0, 160) ?? "failed"; }
  return inspect(name, shard, objs, dir, err);
}
// A clone's `objs` present and its fsck, then the clone removed.
function inspect(name, shard, objs, dir, err) {
  const has = (o) => { try { git(dir, "cat-file", "-e", o); return true; } catch { return false; } };
  let fsck = null;
  if (!err) { try { git(dir, "fsck", "--connectivity-only", "--no-progress"); fsck = "ok"; } catch (e) { fsck = String(e.stderr ?? e).slice(0, 200); } }
  const got = err ? null : objs.filter(has);
  rmSync(dir, { recursive: true, force: true });
  return { repo: name, shard: shard ?? "unpinned", err, fsck, has: got };
}
// `pinnedClone`, with a 503 tried again for up to 90 s; `attempts` and `tries` say what it took.
async function retriedClone(name, shard, objs, tag) {
  const dir = `${HOME}/${tag}-${name}-${shard}`;
  const r = await cloneWithRetry({ edge: EDGE, path: `/${OWNER}/${name}.git`, user: "x", token: TOKEN, dir,
    config: [`http.extraHeader=x-graft-shard: ${shard}`, `http.extraHeader=x-bed-token: ${BED}`],
    rm: (d) => rmSync(d, { recursive: true, force: true }) });
  return { ...inspect(name, shard, objs, dir, r.err), tries: r.tries, attempts: r.attempts };
}
// The rescue stage's committed P tips, and whether a clone row has them all and X.
const rescueTips = () => (state.p ?? []).filter((p) => p.committed && p.rescue).map((p) => p.tip);
const whole = (row, tips) => !row.err && row.fsck === "ok" && row.has.includes(state.x.X) && tips.every((t) => row.has.includes(t));
// Line 6.1's order check, on the fork's log: each committed rescue P's entry after the expiring run (`at`) and before
// the fork's `Seen` of it. False when the stage is invalid (exit 6) or no P committed (exit 5).
async function orderCheck() {
  const gc = await rootGc();
  const run = gc?.runs.find((r) => r.index === gc.expired);
  const seen = (await forkSeen()) ?? null;
  const log = await forkLog();
  const committed = state.p.filter((p) => p.rescue && p.committed);
  const order = committed.map((p) => {
    const e = log.find((e) => e.committed && (e.refs ?? []).some(([name, tip]) => name === p.ref && tip === p.tip));
    const after = !!e && !!run && e.at > run.at;
    // A `Seen` of a newer run hides when this run's was: the stage cannot show its order, so it is invalid.
    const before = !!e && (seen == null || seen[0] < gc.expired || (seen[0] === gc.expired && e.index < seen[1]));
    return { i: p.i, entry: e?.index ?? null, entry_at: e?.at ?? null, after_run: after, before_seen: before, ok: after && before };
  });
  state.rescue = { expired: gc?.expired ?? null, run_at: run?.at ?? null, seen, order };
  save();
  const valid = order.every((o) => o.ok);
  out({ phase: "rescue", expired: gc?.expired ?? null, run_at: run?.at ?? null, fork_seen: seen, pushes: state.p.filter((p) => p.rescue).length,
    committed: committed.length, harness_timeouts: state.p.filter((p) => p.harness).length, order, valid,
    pass: valid && committed.length > 0 });
  if (!valid) process.exitCode = 6;
  else if (!committed.length) process.exitCode = 5;
  return valid && committed.length > 0;
}
const summary = (gc) => gc && {
  runs: gc.runs.map((r) => r.index), expired: gc.expired, confirmed: gc.confirmed,
  network: gc.network.map(([i, n]) => ({ i, expired: n.expired, confirms: n.confirms, members: n.members.map(([m, p]) => [m, p.length]) })),
};

// One pkt-line.
const pkt = (s) => { const b = Buffer.from(s); return Buffer.concat([Buffer.from((b.length + 4).toString(16).padStart(4, "0")), b]); };

// P_i: a commit on `base` (x's tip) adding `p/<i>`, sent as one raw receive-pack request whose pack is thin against
// `base` (`pack-objects --thin`, so it carries neither X nor x's tree). `extra` are request headers (the guard's
// override).
async function pushP(i, extra = {}, base = state.x.tip) {
  git(work, "checkout", "-q", "--detach", base);
  writeFileSync(`${work}/p-${i}`, `${i} ${randomBytes(8).toString("hex")}\n`);
  git(work, "add", `p-${i}`); git(work, "commit", "-qm", `P ${i}`);
  const tip = git(work, "rev-parse", "HEAD").trim();
  const pack = gitIn(work, `${tip}\n^${base}\n`, "pack-objects", "--revs", "--thin", "--stdout", "-q");
  const ref = `refs/heads/p/${i}`;
  const body = Buffer.concat([pkt(`${"0".repeat(40)} ${tip} ${ref}\0report-status agent=graftyard-f229\n`), Buffer.from("0000"), pack]);
  const t0 = Date.now();
  const r = await fetchRetry(`${EDGE}/${OWNER}/${FORK}.git/git-receive-pack`, {
    method: "POST", body, signal: AbortSignal.timeout(Number(extra["x-graft-push-hold-ms"] ?? 0) + 300_000),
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
    // GC started on both chains (`GcEvent::Start`), so x's delete writes the fork's `ref_log` row.
    // Planned: the first GC step after the site day, one planner pass.
    const started = await until("gc_start on root and fork", async () => {
      const [r, f] = [await memberRoots(state.root), await memberRoots(state.fork)];
      return r?.start && f?.start ? { root: r.start, fork: f.start } : null;
    }, 15_000, 120_000 + LATE);
    out({ phase: "doomed", started });
    git(work, "fetch", "-q", remote(FORK), "main");
    const base = git(work, "rev-parse", "FETCH_HEAD").trim();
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
    state.x = { tip, X, F, base, objects: objects.length, deleted: t0 };
    save();
    out({ phase: "doomed", tip, X, F, objects: objects.length, deleted_at: new Date(t0).toISOString() });
  },

  async wake() {
    // A fork ref create (main's tip, no objects) once WIN has passed since the delete prunes x's `ref_log` row.
    let n = 0;
    const pruned = await until("fork ref_log prune of x's tip", async () => {
      const m = await memberRoots(state.fork);
      if (m && !m.roots.map(hex).includes(state.x.tip)) return { read_at: m.read_at, roots: m.roots.length };
      if (Date.now() >= state.x.deleted + WIN) git(work, "push", "-q", remote(FORK), `${state.x.base}:refs/heads/w/${n++}`);
      return null;
    }, 30_000, Math.max(0, state.x.deleted + WIN - Date.now()) + 60_000 + LATE);
    // The root's own move: without it a quiet root plans no run, and X never reaches a cruft generation.
    git(work, "fetch", "-q", remote(ROOT), "main");
    state.x.woke = Date.now();
    state.x.woke_after = newestRun((await rootGc())?.runs ?? []);
    git(work, "push", "-q", remote(ROOT), "FETCH_HEAD:refs/heads/wake");
    save();
    const c = await until("the root's cruft run", cruftRun, 15_000, 120_000 + LATE);
    state.x.cruft = c;
    save();
    out({ phase: "wake", fork_pushes: n, pruned, woke: new Date(state.x.woke).toISOString(), after_run: state.x.woke_after, cruft_run: c.index,
      cruft_at: new Date(c.at).toISOString(), expires_from: new Date(c.at + WIN).toISOString() });
  },

  async race() {
    const hold = Number(process.env.F229_HOLD_MS ?? 240_000);
    const wallD = deadline(Number(args[0] ?? 2400) * 1000);
    state.p = state.p ?? [];
    let i = state.p.length;
    // The generation holding X may expire WIN after the cruft run, and not before the young fork's `gc_start` plus
    // WIN (`gc::young_member`): start F229_LEAD_MS before the later of the two.
    const start2 = state.fork2
      ? (await until("the young fork's gc_start", async () => (await memberRoots(state.fork2))?.start, 15_000, 120_000 + LATE)).at
      : 0;
    // Both times are the edge's (`gc_runs`' `at`, `gc_start`'s `at`), turned into the orb's clock.
    const off = await offset();
    const earliest = toOrb(Math.max(state.x.cruft.at, start2) + WIN, off);
    const from = earliest - Number(process.env.F229_LEAD_MS ?? 30_000);
    out({ phase: "race", cruft_at_edge: new Date(state.x.cruft.at).toISOString(), young_start_edge: start2 ? new Date(start2).toISOString() : null,
      earliest_orb: new Date(earliest).toISOString(), pushes_from_orb: new Date(from).toISOString() });
    // The past-plan bound on the monotonic clock, from the expiring run's planned moment.
    const late = deadline(Math.max(0, earliest - Date.now()) + 120_000 + LATE);
    for (;;) {
      const gc = await rootGc();
      if (gc?.expired != null) { process.exitCode = 5; return out({ phase: "race", error: `expired ${gc.expired} before the first push` }); }
      if (Date.now() >= from) break;
      if (wallD.passed()) { process.exitCode = 5; return out({ phase: "race", error: "the wall came before the earliest expiring run" }); }
      out({ phase: "race", waiting: summary(gc) });
      await sleep(Math.min(30_000, Math.max(1_000, from - Date.now())));
    }
    const inflight = [];
    let expiredAt = null, after = 0;
    while (!wallD.passed() && after < 2) {
      // Planned: the expiring run within one planner pass of `earliest`.
      if (expiredAt == null && late.passed()) {
        process.exitCode = 5;
        out({ phase: "race", error: `no expiring run within the planned moment plus ${(120_000 + LATE) / 1000} s` });
        break;
      }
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

  async rescue() {
    const wallD = deadline(Number(args[0] ?? 3600) * 1000);
    state.p = state.p ?? [];
    let i = state.p.length;
    const off = await offset();
    const earliest = toOrb(state.x.cruft.at + WIN, off);
    const from = earliest - Number(process.env.F229_RESCUE_LEAD_MS ?? 60_000);
    out({ phase, cruft_at_edge: new Date(state.x.cruft.at).toISOString(), earliest_orb: new Date(earliest).toISOString(),
      pushes_from_orb: new Date(from).toISOString() });
    const late = deadline(Math.max(0, earliest - Date.now()) + 120_000 + LATE);
    for (;;) {
      const gc = await rootGc();
      if (gc?.expired != null) { process.exitCode = 5; return out({ phase, error: `expired ${gc.expired} before the first push` }); }
      if (Date.now() >= from) break;
      if (wallD.passed()) { process.exitCode = 5; return out({ phase, error: "the wall came before the earliest expiring run" }); }
      out({ phase, waiting: summary(gc) });
      await sleep(Math.min(30_000, Math.max(1_000, from - Date.now())));
    }
    // Each P is held at the edge until the expiring run commits; the harness stops sending once it has.
    const hdrs = { "x-graft-push-hold-until-expired": "300000", "x-graft-test-walked": "1000000000", "x-bed-token": BED };
    const inflight = [];
    let expired = null;
    while (expired == null) {
      if (late.passed() || wallD.passed()) {
        process.exitCode = 5;
        out({ phase, error: `no expiring run within the planned moment plus ${(120_000 + LATE) / 1000} s` });
        break;
      }
      const n = i++;
      inflight.push(pushP(n, hdrs).then((r) => {
        const row = { ...r, rescue: true, harness: /hold-until-expired timed out/.test(r.body ?? "") || undefined, t: Date.now() };
        state.p.push(row);
        save();
        out({ phase, ...row });
      }));
      await sleep(Number(process.env.F229_RESCUE_EVERY_MS ?? 15_000));
      expired = (await rootGc())?.expired ?? null;
    }
    // A P that commits does so about 5 s after the run; one sent as the run committed holds to its cap and answers 503.
    // So the order check and `probe` go on 30 s after `expired` was seen, before the confirming run, and wait for the
    // stragglers only after.
    const all = Promise.all(inflight);
    await Promise.race([all, sleep(30_000)]);
    if (expired == null || !(await orderCheck())) return;
    // A probe that fails is a finding, not a reason to stop: the row goes on to the confirming run and `afterdrop`.
    await phases.probe();
    if (process.exitCode === 4) { state.probe_failed = true; save(); process.exitCode = undefined; }
    await all;
    await orderCheck();
  },

  async probe() {
    const tips = rescueTips();
    const res = [];
    for (const shard of [0, 1, 2]) {
      const before = (await rootGc())?.confirmed ?? null;
      let r = null;
      for (let k = 0; k < 6; k++) {
        r = await bed(`/_bed/catchup?repo=${state.fork}&shard=${shard}`, {});
        if (r.status === 200) break;
        out({ phase, shard, status: r.status, body: r.text });
        await sleep(15_000);
      }
      const c = r?.json ?? {};
      const clone = pinnedClone(FORK, shard, [state.x.X, ...tips], "probe");
      const row = { shard, status: r?.status, rescued: c.rescued ?? null, rehydrated: c.rehydrated != null, confirmed_before: before,
        clone: { err: clone.err, fsck: clone.fsck, X: clone.has?.includes(state.x.X) ?? null, tips: `${clone.has?.filter((o) => tips.includes(o)).length ?? 0}/${tips.length}` },
        // 6.2's `rescued` is judged on every site's lines since P's commit (`sweeplog.py --show`), since a shard may
        // have rescued before this call; a shard probed after the confirming run is recorded, not judged.
        judged: before == null, pass: whole(clone, tips) };
      res.push(row);
      out({ phase, ...row });
    }
    state.probe = res;
    save();
    const pass = res.every((r) => r.pass);
    out({ phase, pass });
    if (!pass) process.exitCode = 4;
  },

  async afterdrop() {
    // The held packs: the consumed packs of the expiring network run, deleted by the sweeper after the confirming run.
    const held = await until("the expiring run's held packs gone from every bucket", async () => {
      const gc = await rootGc();
      const run = gc?.runs.find((r) => r.index === gc.expired);
      if (!run || gc.confirmed == null) return null;
      const packs = await heads(run.consumed);
      out({ phase, confirmed: gc.confirmed, packs });
      return packs.length && packs.every((p) => !/P/.test(p.buckets)) ? packs : null;
    }, 120_000, Number(args[0] ?? 2700) * 1000);
    execFileSync("python3", ["tests/fanout/teardown.py", "--sweep"], {
      stdio: ["ignore", "pipe", "pipe"], timeout: 900_000,
      env: { ...process.env, INSTALL: "graft-m2b", BED_TOKEN_FILE: process.env.BED_TOKEN_FILE ?? `${M}/bed.token` },
    });
    const tips = rescueTips();
    const res = [];
    for (const shard of [0, 1, 2]) {
      const r = await retriedClone(FORK, shard, [state.x.X, ...tips], "afterdrop");
      const row = { shard: r.shard, err: r.err, fsck: r.fsck, X: r.has?.includes(state.x.X) ?? null,
        tips: `${r.has?.filter((o) => tips.includes(o)).length ?? 0}/${tips.length}`, tries: r.tries, attempts: r.attempts,
        pass: whole(r, tips) };
      res.push(row);
      out({ phase, ...row });
    }
    state.afterdrop = res;
    save();
    const pass = res.every((r) => r.pass);
    out({ phase, held: held.length, retried: res.filter((r) => r.tries > 1).map((r) => r.shard), pass });
    if (!pass) process.exitCode = 4;
  },

  async young() {
    // 4 minutes before the generation holding X comes due (an edge time, turned into the orb's clock), fork again.
    await sleepUntil(toOrb(state.x.cruft.at + WIN - 240_000, await offset()));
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
    const forced = await pushP(`g${Date.now()}`, { "x-graft-test-walked": "0", "x-bed-token": BED }, state.x.base);
    const plain = await pushP(`h${Date.now()}`, {}, state.x.base);
    state.p = state.p ?? [];
    state.p.push({ ...forced, guard: "forced" }, { ...plain, guard: "plain" });
    save();
    const behind = /behind object GC/.test(forced.body ?? "");
    out({ phase: "guard", expired: gc?.expired ?? null, forced: { status: forced.status, committed: forced.committed, gc_behind: behind, body: forced.body },
      plain: { status: plain.status, committed: plain.committed, report: plain.report },
      pass: gc?.expired != null && forced.status === 503 && behind && plain.committed });
  },

  // Now on Cloudflare's clock, less a margin, from the edge's `Date` headers: the last stdout line is the ISO time a
  // Workers Logs search starts from (`f229chain.sh`'s `rescue.since` and the teardown's sweep).
  async since() {
    const at = Date.now();
    console.log(edgeSince(at, await offset()));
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
    // The rescue stage has no young fork.
    for (const name of [FORK, ...(state.fork2 ? [FORK2] : []), ROOT]) {
      for (const shard of [0, 1, 2, null]) {
        const c = pinnedClone(name, shard, name === FORK ? [state.x.X, ...tips] : [], "verify");
        const row = { repo: name, shard: c.shard, err: c.err, fsck: c.fsck,
          X: c.err ? null : name === FORK ? c.has.includes(state.x.X) : null,
          p_tips: c.err ? null : name === FORK ? `${tips.filter((t) => c.has.includes(t)).length}/${tips.length}` : null };
        res.push(row);
        out({ phase: "verify", ...row });
      }
    }
    const needX = (state.p ?? []).some((p) => p.committed && !p.guard);
    const pass = res.every((r) => !r.err && r.fsck === "ok" &&
      (r.repo !== FORK || ((r.X || !needX) && r.p_tips === `${tips.length}/${tips.length}`)));
    out({ phase: "verify", committed_p: tips.length, pass });
    if (!pass) process.exitCode = 4;
  },
};

if (!phases[phase]) throw new Error(`phase: ${Object.keys(phases).join(" ")}`);
await phases[phase]();
