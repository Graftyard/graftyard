// BF-64's writer on graft-m7ev (`tests/m7/results/m7-wp5-bf64.md`): the load the `LeaveEvaluation` moves under, through
// the product edge as the seeded user `bf64u` (`bf64-seed.mjs`). One loop per seeded repository posts issue comments on
// its issue #1, and one loop pushes a small commit to `bf64u/r3`'s main. Every answer, acked or not, is one line of
// <out>/writes.jsonl: `{at, done, kind, repo, n, wid, ok, status, id|tip, ms, err, rays}`, `at` when the write was sent
// and `ok` only for a 201 comment or a push git reported done. Every request a write sends carries `x-bf64-write: <wid>`,
// which the edge's Workers Logs keep, so `edgelog.py` finds each write's requests at the edge or shows it never got
// there; `rays` are the `cf-ray`s of its answers. Each git call writes curl's trace (`GIT_TRACE_CURL`, which redacts the
// token) to <out>/trace/<wid>.log, kept for a failed write and dropped for an acknowledged one. The loops stop when
// <out>/stop exists.
//   node tests/m7/hosted/bf64-writer.mjs write <edge url> <out dir> [comments per second per repo, default 1.5]
// `verify` reads every acked write back: each comment by id among its issue's comments with the same body, and each
// acked push's commit an ancestor of main. Prints `{acked, found, lost: [...]}` and writes <out>/verify.json.
//   node tests/m7/hosted/bf64-writer.mjs verify <edge url> <out dir>
import { execFile } from "node:child_process";
import { promisify } from "node:util";
import { appendFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const [MODE, EDGE, OUT, RATE] = process.argv.slice(2);
if (!["write", "verify"].includes(MODE) || !EDGE || !OUT) throw new Error("usage: bf64-writer.mjs write|verify <edge> <out>");
const PAT = readFileSync(join(OUT, "bf64u.pat"), "utf8").trim();
const seed = JSON.parse(readFileSync(join(OUT, "seed.json"), "utf8"));
const LOG = join(OUT, "writes.jsonl");
// A push's git timeout (BF64_PUSH_TIMEOUT_MS shortens it for a local check of a push that never answers).
const PUSH_TIMEOUT = Number(process.env.BF64_PUSH_TIMEOUT_MS ?? 120_000);
// GIT_TRACE_CURL takes an absolute path only (a relative one is read as a trace level).
const TRACE = resolve(OUT, "trace");
const PUSH_REPO = "bf64u/r3";
const host = new URL(EDGE).host;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const line = (v) => {
  const s = JSON.stringify(v);
  if (s.includes(PAT)) throw new Error("the PAT reached a log line");
  appendFileSync(LOG, s + "\n");
};
const gitEnv = { ...process.env, GIT_TERMINAL_PROMPT: "0", GIT_CONFIG_NOSYSTEM: "1", GIT_CONFIG_COUNT: "3",
  GIT_CONFIG_KEY_0: "http.extraHeader", GIT_CONFIG_VALUE_0: `Authorization: token ${PAT}`,
  GIT_CONFIG_KEY_1: "user.name", GIT_CONFIG_VALUE_1: "bf64u", GIT_CONFIG_KEY_2: "user.email", GIT_CONFIG_VALUE_2: "bf64u@bf64.test" };
// git runs as a child process the loops await, never `execFileSync`: a synchronous call blocks the event loop, so every
// comment in flight is timed as long as the git call (F246: graft-m7ev2's three 122 s comments were push 178's 120 s).
const run = promisify(execFile);
const git = async (dir, ...a) => (await run("git", ["-C", dir, ...a], { env: gitEnv, timeout: 120_000 })).stdout.trim();
// A git call that talks to the edge, as write `wid`: its requests carry `x-bf64-write`, and curl's trace (timestamps for
// the proxy CONNECT, TLS, each request sent and each answer's first line and `cf-ray`) goes to trace/<wid>.log.
const netGit = (wid, timeout, ...a) => {
  mkdirSync(TRACE, { recursive: true });
  return run("git", ["-c", `http.extraHeader=x-bf64-write: ${wid}`, ...a], {
    env: { ...gitEnv, GIT_TRACE_CURL: join(TRACE, `${wid}.log`), GIT_TRACE_CURL_NO_DATA: "1" }, timeout });
};
const rays = (wid) => {
  try { return [...readFileSync(join(TRACE, `${wid}.log`), "utf8").matchAll(/Recv header: cf-ray: (\S+)/gi)].map((m) => m[1]); } catch { return []; }
};
const settle = (wid, ok) => { if (ok) rmSync(join(TRACE, `${wid}.log`), { force: true }); };
const clean = (e) => String(e?.stderr ?? e?.message ?? e).replaceAll(host, "<edge>").slice(0, 200);

async function api(method, path, body, wid) {
  const r = await fetch(`${EDGE}/api/v3${path}`, {
    method, body: body ? JSON.stringify(body) : undefined, signal: AbortSignal.timeout(60_000),
    headers: { authorization: `token ${PAT}`, accept: "application/vnd.github+json", "content-type": "application/json",
      ...(wid ? { "x-bf64-write": wid } : {}) },
  });
  return { status: r.status, ray: r.headers.get("cf-ray"), v: await r.json().catch(() => null) };
}

async function comments(repo, issue, every) {
  for (let n = 0; !existsSync(join(OUT, "stop")); n++) {
    const t0 = Date.now();
    const body = `bf64 ${repo} ${n} ${t0}`;
    const wid = `c-${repo.replace("/", "-")}-${n}`;
    let r;
    try { r = await api("POST", `/repos/${repo}/issues/${issue}/comments`, { body }, wid); } catch (e) { r = { status: 0, err: clean(e) }; }
    line({ at: t0, done: Date.now(), kind: "comment", repo, n, wid, body, ok: r.status === 201, status: r.status, id: r.v?.id ?? null,
      ms: Date.now() - t0, rays: r.ray ? [r.ray] : [], err: r.status === 201 ? undefined : (r.err ?? JSON.stringify(r.v).slice(0, 200)) });
    await sleep(Math.max(0, every - (Date.now() - t0)));
  }
}

async function pushes(every) {
  const wt = mkdtempSync(join(tmpdir(), "bf64-push-"));
  const d = join(wt, "r");
  try {
    // A clone that fails is a failed write, logged, and tried again; it never stops the comment loops.
    for (let k = 0; !existsSync(join(OUT, "stop")); k++) {
      const t0 = Date.now();
      const wid = `clone-${k}`;
      try {
        await netGit(wid, 180_000, "clone", "-q", `${EDGE}/${PUSH_REPO}.git`, d);
        settle(wid, true);
        break;
      } catch (e) {
        line({ at: t0, done: Date.now(), kind: "clone", repo: PUSH_REPO, n: k, wid, ok: false, ms: Date.now() - t0, rays: rays(wid), err: clean(e) });
        rmSync(d, { recursive: true, force: true });
        await sleep(every);
      }
    }
    for (let n = 0; !existsSync(join(OUT, "stop")); n++) {
      const t0 = Date.now();
      writeFileSync(join(d, `w-${n}.txt`), `bf64 push ${n} ${t0}\n`);
      await git(d, "add", `w-${n}.txt`);
      await git(d, "commit", "-q", "-m", `bf64 push ${n}`);
      const tip = await git(d, "rev-parse", "HEAD");
      const wid = `push-${n}`;
      let ok = true, err;
      try { await netGit(wid, PUSH_TIMEOUT, "-C", d, "push", "-q", "origin", "HEAD:refs/heads/main"); } catch (e) {
        ok = false; err = clean(e);
      }
      const done = Date.now(), got = rays(wid);
      settle(wid, ok);
      if (!ok) try { await netGit(`${wid}-sync`, PUSH_TIMEOUT, "-C", d, "fetch", "-q", "origin", "main"); await git(d, "reset", "-q", "--hard", "FETCH_HEAD"); } catch {}
      line({ at: t0, done, kind: "push", repo: PUSH_REPO, n, wid, ok, tip, ms: done - t0, rays: got, err });
      await sleep(Math.max(0, every - (Date.now() - t0)));
    }
  } finally {
    rmSync(wt, { recursive: true, force: true });
  }
}

if (MODE === "write") {
  const every = 1000 / Number(RATE ?? 1.5);
  await Promise.all([
    ...Object.entries(seed.repos).map(([repo, { issue }]) => comments(repo, issue, every)),
    pushes(10_000),
  ]);
} else {
  const rows = readFileSync(LOG, "utf8").split("\n").filter(Boolean).map((l) => JSON.parse(l));
  const acked = rows.filter((r) => r.ok);
  const lost = [];
  for (const [repo, { issue }] of Object.entries(seed.repos)) {
    const have = new Map();
    for (let page = 1; ; page++) {
      const r = await api("GET", `/repos/${repo}/issues/${issue}/comments?per_page=100&page=${page}`);
      if (r.status !== 200) throw new Error(`${repo} comments page ${page}: ${r.status}`);
      for (const c of r.v) have.set(c.id, c.body);
      if (r.v.length < 100) break;
    }
    for (const w of acked.filter((w) => w.kind === "comment" && w.repo === repo)) {
      if (have.get(w.id) !== w.body) lost.push({ kind: "comment", repo, n: w.n, id: w.id, got: have.get(w.id) ?? null });
    }
  }
  const wt = mkdtempSync(join(tmpdir(), "bf64-verify-"));
  if (acked.some((w) => w.kind === "push")) try {
    await run("git", ["clone", "-q", "--no-checkout", `${EDGE}/${PUSH_REPO}.git`, join(wt, "r")], { env: gitEnv, timeout: 300_000 });
    for (const w of acked.filter((w) => w.kind === "push")) {
      try { await git(join(wt, "r"), "merge-base", "--is-ancestor", w.tip, "origin/main"); } catch { lost.push({ kind: "push", n: w.n, tip: w.tip }); }
    }
  } finally {
    rmSync(wt, { recursive: true, force: true });
  }
  const out = { acked: acked.length, comments: acked.filter((w) => w.kind === "comment").length,
    pushes: acked.filter((w) => w.kind === "push").length, found: acked.length - lost.length, lost };
  writeFileSync(join(OUT, "verify.json"), JSON.stringify(out, null, 2));
  console.log(JSON.stringify({ ...out, lost: out.lost.slice(0, 20) }));
  process.exit(lost.length ? 1 : 0);
}
