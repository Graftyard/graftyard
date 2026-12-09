// BF-89 with BF-63 in one row (`tests/m7/results/m7-wp17-bf89-hosted-plan.md`, `m7-wp4-bf63-hosted-plan.md`; the
// lead's GO and rulings of 2026-12-08): `RestoredTo` and `ResetTo` through the real path, a customer-signed
// `RepoRestore` or `RepoReset` posted by `graftyard admin repo-restore` / `repo-reset`, then `graft-ops`' executor
// turning it into the repository leader's `/repair` or `/repo_reset`. No step calls `/repair` or `/repo_reset` itself:
// progress is read from graft-ops' own log lines (`Restored { entry, .. }`, `RepoReset n on repo:r: preparing ..`,
// `Reset { entry, .. }`, `PAGE graft-ops: ..`).
//
// One driver, two installs, the same steps:
//   BED=<f276bed dir> node tests/m7/wp17/bf89.mjs <front> <steps>   # tests/f276bed/anchor.sh at $0; graft-ops runs
//                                                                   # once per `/ops` on the front; its lines in dev.log
//   ROW=<row dir>     node tests/m7/wp17/bf89.mjs <edge> <steps>    # graft-m7q (tests/m7/wp17/run.sh): members through
//                     the tools edge (GRAFT_TOOLS_EDGE, TOOLS_TOKEN_FILE), graft-ops on its own 1-minute cron, its lines
//                     from `wrangler tail` in OPS_LOG; INSTALL_TOML and CUSTOMER_KEY for the CLI; SINK the hooksink
// Steps, in order (`all` runs them; a comma list runs those), after `hook`, which runs before the seed rows: t0 restore split1 reset-below check-below split2
// reset-above check-above replaced room logs. Each appends JSON lines to <dir>/bf89.jsonl (a line holding a token
// throws) and exits 1 on a failed check; state carries between steps in <dir>/bf89.state.json.
//
// Test-faults knobs, the lead's rulings (2026-12-08), each named in the results:
//   - `splitAt` (`/bench_seed {"splitAt"}`) on every voter for split1 and split2, 1 MB under the smallest voter: the
//     product's SPLIT_AT is 7 GiB, and the gate is the reset across a split, not the threshold (BF-62's precedent);
//   - `splitAt` on one follower for `room`, just above its SQLite: the prepare's room check is `stage_fits` against it;
//   - `/replace` on the leader for the voter that did not prepare: BF-11's stand-in, not the `ReplaceMember` intent
//     (graft-m7q has no spare site);
//   - `/bench_seed {"force": t}` for a snapshot of each tier after the seed rows, as BF-63's bed run.
// Gaps, by ruling: GC's windows stay the defaults (no restore here needs them shortened); `logs` is the deep fold audit
// and the voters' committed `/log` digests, not a native verify-replay.
import { execFileSync } from "node:child_process";
import { appendFileSync, closeSync, existsSync, openSync, readFileSync, readSync, statSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const [F, STEP = "all"] = process.argv.slice(2);
const root = resolve(dirname(fileURLToPath(import.meta.url)), "../../..");
const BED = process.env.BED, ROWD = process.env.ROW;
if (!F || !BED === !ROWD) throw new Error("usage: BED=<dir> or ROW=<dir> node tests/m7/wp17/bf89.mjs <front or edge> <steps>");
const D = BED ?? ROWD;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// ---- the install ----
let seed, TOKEN, CFG, KEY, TOOLS, TOOLS_TOKEN, OPS_LOG;
if (BED) {
  const s = JSON.parse(readFileSync(`${BED}/seed.json`, "utf8"));
  seed = { id: s.id, owner: s.login, name: s.repo };
  TOKEN = readFileSync(`${BED}/pat`, "utf8").trim();
  CFG = `${BED}/k/install.toml`; KEY = `${BED}/k/customer.key`; OPS_LOG = `${BED}/dev.log`;
} else {
  const s = JSON.parse(readFileSync(`${ROWD}/seed.json`, "utf8"));
  seed = { id: s.repo, owner: s.name.split("/")[0], name: s.name.split("/")[1] };
  TOKEN = readFileSync(`${ROWD}/m7w.pat`, "utf8").trim();
  ({ INSTALL_TOML: CFG, CUSTOMER_KEY: KEY, GRAFT_TOOLS_EDGE: TOOLS, OPS_LOG } = process.env);
  if (!CFG || !KEY || !TOOLS || !OPS_LOG || !process.env.TOOLS_TOKEN_FILE) throw new Error("ROW needs INSTALL_TOML, CUSTOMER_KEY, GRAFT_TOOLS_EDGE, TOOLS_TOKEN_FILE, OPS_LOG");
  TOOLS_TOKEN = readFileSync(process.env.TOOLS_TOKEN_FILE, "utf8").trim();
}
const CHAIN = `repo:${seed.id}`, CHILD = `repo-meta:${seed.id}`, R = `${seed.owner}/${seed.name}`, V3 = `/api/v3/repos/${R}`;
const STATE = `${D}/bf89.state.json`;
const st = existsSync(STATE) ? JSON.parse(readFileSync(STATE, "utf8")) : {};
const save = () => writeFileSync(STATE, JSON.stringify(st, null, 1), { mode: 0o600 });
let CUR = STEP;
const out = (v) => {
  const line = JSON.stringify({ at: new Date().toISOString(), step: CUR, ...v });
  if (line.includes(TOKEN) || (TOOLS_TOKEN && line.includes(TOOLS_TOKEN)) || /gh[pousr]_[A-Za-z0-9]{36}/.test(line)) throw new Error("a token reached a log line");
  appendFileSync(`${D}/bf89.jsonl`, line + "\n");
  console.log(line.length > 3000 ? line.slice(0, 3000) + "…" : line);
};
const must = (ok, what) => { if (!ok) { out({ fail: what }); process.exit(1); } };

// ---- members ----
// One raw member call. Retried on a transport error (the CLI's build blocks this process, and the bed's front closes
// the idle keep-alive socket meanwhile).
async function raw(chain, site, path, body, name) {
  for (let i = 0; ; i++) {
    try {
      if (BED) {
        const q = `${F}/m?site=${site}&chain=${encodeURIComponent(chain)}&path=${encodeURIComponent(path)}${name ? `&name=${encodeURIComponent(name)}` : ""}`;
        const r = await fetch(q, { method: body === undefined ? "GET" : "POST", body: body === undefined ? undefined : JSON.stringify(body), signal: AbortSignal.timeout(120_000) });
        const t = await r.text();
        try { return JSON.parse(t); } catch { return { status: r.status, text: t.slice(0, 300) }; }
      }
      const r = await fetch(`${TOOLS}/member`, { method: "POST", headers: { "content-type": "application/json", authorization: `Bearer ${TOOLS_TOKEN}` },
        body: JSON.stringify({ chain, site, path, body, deadline: 60_000, gen: 1, do_name: name }), signal: AbortSignal.timeout(120_000) });
      const t = await r.text();
      if (!r.ok) return { status: r.status, text: t.slice(0, 300) };
      return JSON.parse(t).v ?? null;
    } catch (e) {
      if (i >= 2) return { error: String(e).slice(0, 200) };
      await sleep(1500 * (i + 1));
    }
  }
}
// Each site's current voter of `chain`, from the newest committed config any member reports: a near check or
// `/replace` places a later generation (`repo:<r>#3#f1`).
const VOTERS = {};
async function voters(chain, fresh = false) {
  if (VOTERS[chain] && !fresh) return VOTERS[chain];
  const old = VOTERS[chain] ?? {};
  const sts = await Promise.all([0, 1, 2].map((s) => raw(chain, s, "/status", undefined, old[s])));
  const newest = sts.filter((v) => v?.config?.config?.normal?.voters).sort((a, b) => b.config.index - a.config.index)[0];
  VOTERS[chain] = newest ? Object.fromEntries(newest.config.config.normal.voters.map((v) => [v.site, v.do_name])) : old;
  return VOTERS[chain];
}
const member = async (s, path, body, chain = CHAIN) => raw(chain, s, path, body, (await voters(chain))[s]);
const all = (path, body, chain = CHAIN) => Promise.all([0, 1, 2].map((s) => member(s, path, body, chain)));
// The leader of `chain`. An idle group gives its leader up (`Host::keep_led`), so after 10 s without one a comment
// wakes the repository (the child follows the parent's writes).
async function leader(chain = CHAIN) {
  for (let i = 0; i < 60; i++) {
    const l = (await all("/status", undefined, chain)).map((v, s) => ({ s, role: v?.role, term: v?.term ?? 0 }))
      .filter((v) => v.role === "leader").sort((a, b) => b.term - a.term)[0];
    if (l) return l.s;
    if (i % 5 === 4) {
      await voters(chain, true);
      if (st.issue) await api("POST", `${V3}/issues/${st.issue}/comments`, { body: "wake" });
      // An idle child has no leader-only work and no write of the parent's reaches it: ask a voter to campaign, as a
      // lookup that finds no leader does.
      if (chain !== CHAIN) await member((i / 5) % 3 | 0, "/campaign", {}, chain);
    }
    await sleep(2000);
  }
  must(false, `no leader for ${chain} in 2 minutes`);
}

// ---- the API and git, as the PAT's user ----
async function api(method, path, body) {
  for (let i = 0; ; i++) {
    try {
      const r = await fetch(`${F}${path}`, { method, headers: { authorization: `token ${TOKEN}`, accept: "application/vnd.github+json",
        "user-agent": "graftyard-bf89", ...(body ? { "content-type": "application/json" } : {}) }, body: body && JSON.stringify(body), signal: AbortSignal.timeout(120_000) });
      const t = await r.text();
      let b; try { b = t ? JSON.parse(t) : null; } catch { b = t.slice(0, 200); }
      if (r.status !== 503 || i >= 2) return { status: r.status, body: b };
    } catch (e) { if (i >= 2) return { status: 0, body: String(e).slice(0, 200) }; }
    await sleep(3000);
  }
}
// The PAT for git's credential helper and the CLI's `--token-file`, written once per run (a new bed has a new PAT).
let patWritten = false;
function patFile() {
  const f = `${D}/.bf89.pat`;
  if (!patWritten) { writeFileSync(f, TOKEN, { mode: 0o600 }); patWritten = true; }
  return f;
}
// A clone of `branches` through the edge, each tip resolved and every object it reaches checked by `git fsck`.
function clone(branches) {
  const dir = execFileSync("mktemp", ["-d"], { encoding: "utf8" }).trim();
  writeFileSync(`${dir}/cred.sh`, `#!/bin/sh\n[ "$1" = get ] || exit 0\necho username=x\necho "password=$(cat "${patFile()}")"\n`, { mode: 0o700 });
  const git = (args, cwd = dir) => execFileSync("git", ["-c", "credential.helper=", "-c", `credential.helper=${dir}/cred.sh`, ...args],
    { cwd, encoding: "utf8", env: { ...process.env, GIT_TERMINAL_PROMPT: "0" }, stdio: ["ignore", "pipe", "pipe"] });
  try {
    git(["clone", "-q", "--bare", `${F}/${R}.git`, "wt"]);
    const heads = Object.fromEntries(branches.map((b) => [b, git(["rev-parse", `refs/heads/${b}`], `${dir}/wt`).trim()]));
    git(["fsck", "--connectivity-only", "--no-dangling"], `${dir}/wt`);
    return { ok: true, heads };
  } catch (e) {
    return { ok: false, error: String(e.stderr ?? e).slice(0, 300) };
  } finally { execFileSync("rm", ["-rf", dir]); }
}
// A branch deleted by `git push :ref`: REST's `DELETE git/refs` reads both whole tiers, which past ROWS_BYTES_MAX
// answer 503 (F310's class; at 20 MB of seed rows already).
function deleteBranch(branch) {
  const dir = execFileSync("mktemp", ["-d"], { encoding: "utf8" }).trim();
  writeFileSync(`${dir}/cred.sh`, `#!/bin/sh\n[ "$1" = get ] || exit 0\necho username=x\necho "password=$(cat "${patFile()}")"\n`, { mode: 0o700 });
  try {
    execFileSync("git", ["init", "-q"], { cwd: dir });
    execFileSync("git", ["-c", "credential.helper=", "-c", `credential.helper=${dir}/cred.sh`, "push", `${F}/${R}.git`, `:refs/heads/${branch}`],
      { cwd: dir, encoding: "utf8", env: { ...process.env, GIT_TERMINAL_PROMPT: "0" }, stdio: ["ignore", "pipe", "pipe"] });
    return true;
  } catch (e) {
    out({ deleteBranch: branch, error: String(e.stderr ?? e).slice(0, 300) });
    return false;
  } finally { execFileSync("rm", ["-rf", dir]); }
}
// A branch at a new commit made through the git data API on `base`.
async function commitOn(branch, base, tag, create) {
  const t = await api("POST", `${V3}/git/trees`, { ...(base ? { base_tree: base } : {}), tree: [{ path: `bf89/${tag}.txt`, mode: "100644", type: "blob", content: `${tag}\n` }] });
  must(t.status === 201, `tree ${tag}: ${t.status} ${JSON.stringify(t.body).slice(0, 200)}`);
  const c = await api("POST", `${V3}/git/commits`, { message: tag, tree: t.body.sha, parents: base ? [base] : [] });
  must(c.status === 201, `commit ${tag}: ${c.status} ${JSON.stringify(c.body).slice(0, 200)}`);
  let r = create ? await api("POST", `${V3}/git/refs`, { ref: `refs/heads/${branch}`, sha: c.body.sha }) : { status: 422 };
  // An existing branch (a rerun of t0) is moved instead.
  if (r.status === 422) r = await api("PATCH", `${V3}/git/refs/heads/${branch}`, { sha: c.body.sha, force: true });
  must(r.status === 201 || r.status === 200, `ref ${branch}: ${r.status} ${JSON.stringify(r.body).slice(0, 200)}`);
  return c.body.sha;
}
// A comment on the row's issue and a new issue, so a reset has core and metadata rows to undo.
async function writes(tag) {
  // A word per run, so a rerun step's search does not also find the issue an earlier attempt kept.
  const title = `issue ${tag} r${Date.now().toString(36)}`;
  const c = await api("POST", `${V3}/issues/${st.issue}/comments`, { body: `comment ${tag}` });
  const o = await api("POST", `${V3}/issues`, { title, body: `bf89 ${tag}` });
  must(c.status === 201 && o.status === 201, `writes ${tag}: ${c.status} ${o.status} ${JSON.stringify(o.body).slice(0, 200)}`);
  st.maxIssue = Math.max(st.maxIssue ?? 0, o.body.number);
  return { comment: c.body.id, issue: o.body.number, title };
}
// A time between two entries: what came before has committed and what comes after commits after it.
// t is on the leader's clock, which stamps each entry's `at` and which `index_at` compares t against: 500 ms after the
// last committed entry, and 2 s pass before anything else is written. The runner's clock is no stand-in: the first
// hosted try's orb ran 7.4 s behind Cloudflare, so its t fell before the two branches it was meant to follow.
async function mark() {
  await sleep(1500);
  const l = await leader();
  const applied = (await member(l, "/status"))?.applied;
  const e = (await member(l, `/log?from=${applied}&n=1`))?.[0];
  must(e?.committed && e.at > 0, `no committed entry at ${applied} to take t from: ${JSON.stringify(e).slice(0, 200)}`);
  await sleep(2000);
  return e.at + 500;
}

// ---- reads ----
const tiers = (at) => all("/fold", at ? { at } : {});
const short = (t) => t.map((v, s) => ({ site: s, core: [v?.core?.applied, v?.core?.digest?.slice(0, 12)], metadata: [v?.metadata?.applied, v?.metadata?.digest?.slice(0, 12), v?.metadata?.loaded] }));
async function settled(chain = CHAIN) {
  for (let i = 0; i < 90; i++) {
    const t = await all("/fold", {}, chain);
    const a = t.map((v) => v?.core?.applied);
    if (a.every((x) => x === a[0]) && t.every((v) => v?.metadata?.applied === a[0] && v?.metadata?.loaded)) return t;
    await sleep(2000);
  }
  return all("/fold", {}, chain);
}
const size = (s, chain = CHAIN) => member(s, "/bench_seed", { b030: { size: true } }, chain);
const sizes = (chain = CHAIN) => Promise.all([0, 1, 2].map((s) => size(s, chain)));
const gcStart = async () => (await member(await leader(), "/read", { q: { blobsNamed: [] } }))?.value?.startedAt;
// One voter's refs, every page, as {name: oid}: a follower answers by read-index (`index`) from its own fold, the
// leader a plain read (it answers a read-index read `notLeader`). A follower that names no leader (an idle group)
// answers `notLeader` too: a comment wakes the group and the read is asked again. No check counts those comments.
async function refsOn(s) {
  let v;
  for (let i = 0; i < 10; i++) {
    const role = (await member(s, "/status"))?.role;
    v = await member(s, "/read", { q: { lsRefs: { reads: [""], head: false } }, index: role !== "leader" });
    // A shed read (`busy`: the leader did not answer the read-index round in time) is asked again.
    if (v?.busy || v?.overloaded) { await sleep(1000); continue; }
    if (!v?.error?.notLeader) break;
    await api("POST", `${V3}/issues/${st.issue}/comments`, { body: "wake" });
    await sleep(1000);
  }
  const pages = v?.value?.pages;
  must(Array.isArray(pages) && pages.every((p) => p.next === null), `refs of site ${s}: ${JSON.stringify(v).slice(0, 200)}`);
  return Object.fromEntries(pages.flatMap((p) => p.refs));
}
const refsAll = () => Promise.all([0, 1, 2].map(refsOn));
// One voter's committed log, as {index: digest}, with the indexes of entries holding each event kind in `kinds`.
async function logOf(s, chain = CHAIN, kinds = []) {
  const digests = {}, found = Object.fromEntries(kinds.map((k) => [k, []]));
  for (let from = 1; ; ) {
    const page = await member(s, `/log?from=${from}&n=500`, undefined, chain);
    if (!Array.isArray(page) || page.length === 0) break;
    for (const e of page.filter((e) => e.committed)) {
      digests[e.index] = e.digest;
      for (const k of kinds) if ((e.kinds ?? []).some((x) => x[0] === k)) found[k].push(e.index);
    }
    from = page.at(-1).index + 1;
  }
  return { digests, found };
}
// The last committed entry at or before t on the leader's stored log: `index_at`'s answer for a recent t.
async function indexAt(t) {
  const l = await leader();
  let found = null;
  for (let from = 1; ; ) {
    const page = await member(l, `/log?from=${from}&n=500`);
    if (!Array.isArray(page) || page.length === 0) return found;
    for (const e of page) if (e.committed && e.at <= t) found = e.index;
    if (page.at(-1).at > t) return found;
    from = page.at(-1).index + 1;
  }
}
const releaseCount = async () => (await raw("release", 0, "/view", { from: 1_000_000 }))?.count;

// ---- graft-ops: its log lines since the last read (the bed's dev.log, or the hosted `wrangler tail` file) ----
let logAt = existsSync(OPS_LOG) ? statSync(OPS_LOG).size : 0;
function newLog() {
  const n = existsSync(OPS_LOG) ? statSync(OPS_LOG).size : 0;
  if (n <= logAt) return [];
  const fd = openSync(OPS_LOG, "r"), buf = Buffer.alloc(n - logAt);
  readSync(fd, buf, 0, buf.length, logAt); closeSync(fd); logAt = n;
  return buf.toString("utf8").split("\n").filter((l) => /graft-ops|PAGE|not prepared for this reset/.test(l)).map((l) => l.slice(0, 400));
}
// The site scripts' `PAGE member` lines about this repository's groups since a mark: the bed's dev.log from byte
// `mark.at`, or hosted the sites' Workers Logs from time `mark.ms` (tests/m7/wp4/logs.py), since `alarm-pages` pages
// there and not through graft-ops. The sixth start's replaced voter paged "not prepared for this reset" from site 0 and
// graft-ops' pages missed it.
const pageMark = () => ({ ms: Date.now() - 60_000, at: BED && existsSync(OPS_LOG) ? statSync(OPS_LOG).size : 0 });
function sitePages(mark) {
  const want = (m) => typeof m === "string" && m.includes("PAGE member") && (m.includes(`${CHAIN}#`) || m.includes(`${CHILD}#`));
  if (BED) return readFileSync(OPS_LOG).subarray(mark.at).toString("utf8").split("\n").filter(want).map((l) => l.slice(0, 400));
  const from = mark.ms, to = Date.now();
  const scripts = JSON.parse(readFileSync(`${dirname(CFG)}/sites.json`, "utf8")).map((s) => s.script);
  const iso = (ms) => new Date(ms).toISOString().replace(/\.\d+Z$/, "Z");
  const out = `${D}/sitepages.jsonl`;
  const lines = [];
  for (const s of scripts) {
    execFileSync("python3", [`${root}/tests/m7/wp4/logs.py`, iso(from - 60_000), iso(to + 60_000), s, out], { stdio: "ignore", timeout: 600_000 });
    for (const l of readFileSync(out, "utf8").split("\n").filter(Boolean)) {
      const m = JSON.parse(l)?.source?.message;
      if (want(m)) lines.push(`${s}: ${m}`.slice(0, 400));
    }
  }
  return lines;
}
// graft-ops' pages since the last step's check, read from OPS_LOG at the offset the state keeps, so no line between
// two steps' processes goes unread. Every one fails the step but `room`'s own `Room` refusal (once per isolate per
// `REPEAT_MS`, `exec-pages`) and, on the bed only, `vcpu`'s missing READ_TOKEN: the bed's graft-ops has no read
// token, while the hosted one has `$P-read` (run.sh `ops`), so a real page cannot hide behind an expected one.
function strayPages() {
  const n = existsSync(OPS_LOG) ? statSync(OPS_LOG).size : 0, from = Math.min(st.opsAt ?? 0, n);
  const text = from < n ? readFileSync(OPS_LOG).subarray(from, n).toString("utf8") : "";
  st.opsAt = n; save();
  const room = st.room ? new RegExp(`PAGE graft-ops: RepoReset ${st.room.entry} on repo:${seed.id}: refused, \\{"Room"`) : null;
  const bedVcpu = /PAGE graft-ops vcpu: reading \/containers\/usage: READ_TOKEN: Binding `READ_TOKEN` is undefined/;
  return text.split("\n").filter((l) => l.includes("PAGE graft-ops") && !(room && room.test(l)) && !(BED && bedVcpu.test(l)))
    .map((l) => l.slice(0, 400));
}
// A page about this repository: graft-ops' on a `RepoRestore` or `RepoReset` of it, or a member of its groups'.
const repoPage = (l) => l.includes("PAGE") && (l.includes(`repo:${seed.id}`) || l.includes(`repo-meta:${seed.id}`));
// One graft-ops run: the bed's front runs its scheduled handler; hosted, the next tick of its 1-minute cron.
async function opsRun() {
  if (BED) {
    newLog();
    const r = await fetch(`${F}/ops?cron=${encodeURIComponent("*/5 * * * *")}`).then((x) => x.json()).catch((e) => ({ outcome: String(e) }));
    await sleep(500);
    return { outcome: r.outcome, log: newLog() };
  }
  const log = [];
  for (let i = 0; i < 18 && !log.some((l) => l.includes("graft-ops") && /Restored|Reset|RepoRe/.test(l)); i++) { await sleep(5000); log.push(...newLog()); }
  return { log };
}
// The CLI, signed by the customer key. Its answer has no secret in it.
function admin(args) {
  const bin = process.env.GRAFTYARD ?? `${process.env.CARGO_TARGET_DIR ?? `${root}/target`}/release/graftyard`;
  const [cmd, pre] = existsSync(bin) ? [bin, []] : ["cargo", ["run", "-q", "-p", "graftyard", "--"]];
  return execFileSync(cmd, [...pre, "--config", CFG, "admin", ...args, "--key", KEY, "--edge", F, "--token-file", patFile()], { cwd: root, encoding: "utf8" }).trim();
}
// The CLI posts one entry; the `Release` count moves by one, whose number is the entry's.
function posted(cli, before, entry, what) {
  out({ cli: cli.slice(0, 600), release: [before, entry] });
  must(/"status":\s*201/.test(cli) && entry === before + 1, `the ${what} did not commit`);
}

// ---- the repairs ----
async function restore(t, refs) {
  const before = await releaseCount();
  const cli = admin(["repo-restore", R, "--refs", ...refs, "--to", String(t), "--reason", "bf89 restore"]);
  const entry = await releaseCount();
  posted(cli, before, entry, "RepoRestore");
  const t0 = Date.now(), pages = [];
  for (let i = 0; i < 40; i++) {
    const r = await opsRun();
    pages.push(...r.log.filter(repoPage));
    const m = r.log.find((l) => l.includes(`Restored { entry: ${entry},`))?.match(/to: Index\((\d+)\)/);
    out({ run: i, outcome: r.outcome, log: r.log.slice(-6) });
    if (m) return { entry, done: Number(m[1]), ms: Date.now() - t0, pages };
  }
  must(false, `graft-ops never reported RepoRestore ${entry} done`);
}
// One reset: the CLI commits the `RepoReset`, then graft-ops runs until it logs the entry done, or, with `stopOn`,
// until one of its lines matches. `between(to)` runs once, after the `Prepare` commits and before the next run.
async function reset(name, to, { between, stopOn, wantReady = 3 } = {}) {
  const start = await gcStart();
  out({ gcStart: start, to });
  must(start && start.at <= to, `GC's Start (${JSON.stringify(start)}) is not at or before ${to}: the reset would refuse NoLog`);
  const before = await releaseCount();
  const cli = admin(["repo-reset", R, "--to", String(to), "--reason", `bf89 ${name}`]);
  const entry = await releaseCount();
  posted(cli, before, entry, "RepoReset");
  let prep = [], prepTo = null, done = null, betweenOut = null, stopped = null;
  const pages = [], lines = [];
  for (let i = 0; i < 40 && done === null && stopped === null; i++) {
    const r = await opsRun();
    lines.push(...r.log);
    pages.push(...r.log.filter(repoPage));
    const m = r.log.find((l) => l.includes(`Reset { entry: ${entry},`))?.match(/to: Index\((\d+)\)/);
    if (m) { done = Number(m[1]); break; }
    if (stopOn) stopped = r.log.find((l) => stopOn.test(l)) ?? null;
    // Any `preparing` answer means the `Prepare` committed. Its first answer names `to`, but when that commit outlasts
    // lookup's CALL (3.5 s) the call is sent again and graft-ops logs the leader's prep state instead: `to` is then
    // the leader's own rule (`index_at`), the last committed entry at or before t.
    const p = r.log.find((l) => l.includes(`RepoReset ${entry} on`) && l.includes("preparing"));
    if (p && prepTo === null) prepTo = Number(p.match(/preparing (\d+)/)?.[1] ?? await indexAt(to));
    if (prepTo !== null && stopped === null) {
      if (between && betweenOut === null) betweenOut = await between(prepTo);
      // `wantReady` voters ready before the next run, so the `To` names them.
      for (let k = 0; k < 180; k++) {
        prep = await Promise.all([0, 1, 2].map((s) => member(s, "/reset_prep", { entry, to: prepTo })));
        if (prep.filter((x) => x?.ready).length >= wantReady || prep.some((x) => x?.refused)) break;
        await sleep(1000);
      }
    }
    out({ run: i, outcome: r.outcome, log: r.log.slice(-6), to: prepTo, resetPrep: prep.map((x) => x?.ready ? "ready" : x) });
  }
  const digests = prep.filter((x) => x?.ready).map((x) => x.ready.digests);
  const equal = digests.length > 0 && digests.every((d) => JSON.stringify(d) === JSON.stringify(digests[0]));
  const v = { entry, to: prepTo, done, prepared: digests.map((d) => d.map((x) => x.slice(0, 12))), preparedEqual: equal, pages, stopped, between: betweenOut };
  out(v);
  return { ...v, lines };
}

// ---- a split under light load, until the parent's slim ends (`Idle` but for the kept rows) ----
async function split(name) {
  const sz = await sizes();
  const at = Math.min(...sz.map((s) => s.dbBytes)) - 1e6;
  for (const s of [0, 1, 2]) await member(s, "/bench_seed", { splitAt: at });
  const l0 = await leader();
  await member(l0, "/bench_seed", { force: 1 });
  const applied0 = Math.max(...sz.map((s) => s.applied ?? 0));
  out({ splitAt: at, dbBytes: sz.map((s) => s.dbBytes), before: sz.map((s) => s.split?.state) });
  const t0 = Date.now();
  let last = "", n = 0, s503 = 0, other = {}, end = null;
  const steps = [];
  while (Date.now() - t0 < Number(process.env.SPLIT_MAX_MIN ?? 40) * 60_000) {
    // Light load: a comment a second, every fifth an issue.
    const w = n % 5 === 4 ? await api("POST", `${V3}/issues`, { title: `${name} load ${n}`, body: "b" })
      : await api("POST", `${V3}/issues/${st.issue}/comments`, { body: `${name} load ${n}` });
    if (w.status === 201 && w.body?.number) st.maxIssue = Math.max(st.maxIssue ?? 0, w.body.number);
    n++; if (w.status === 503) s503++; else if (w.status !== 201) other[w.status] = String(w.body?.message ?? w.body).slice(0, 120);
    const v = await size(await leader());
    const sp = JSON.stringify({ state: v.split?.state, done: v.split?.slim?.done });
    if (sp !== last) { const s = { s: Math.round((Date.now() - t0) / 1000), state: v.split?.state, slimDone: v.split?.slim?.done ?? null }; steps.push(s); out(s); last = sp; }
    if (v.split?.state?.seed && v.split.state.dropped && v.split.slim?.done) { end = v.split; break; }
    await sleep(1000);
  }
  save();
  for (const s of [0, 1, 2]) await member(s, "/bench_seed", { splitAt: null });
  const child = await Promise.all([0, 1, 2].map((s) => size(s, CHILD)));
  return { n, s503, other, steps, end, seedAfterSplit: end ? end.state.seed[0] > applied0 : false,
    child: child.map((c) => ({ seed: c?.split?.state?.seed, childLoaded: c?.split?.childLoaded })), min: +((Date.now() - t0) / 60_000).toFixed(1) };
}

// ---- checks ----
// The fold audit's refold once the snapshot after `index` is in: compares every voter per tier (`alarm: false`).
async function audit(index) {
  for (let i = 0; i < 120; i++) {
    const f = await member(await leader(), "/fold", {});
    if ([f?.core, f?.metadata].every((t) => t?.snapshots?.some((s) => s.to >= index))) break;
    await sleep(2000);
  }
  for (let i = 0; i < 90; i++) {
    const r = await member(0, "/bench_seed", { audit: CHAIN, force: true });
    const c = r?.chains?.find((x) => x.chain === CHAIN);
    if (c?.index >= index && c.tiers?.length === 2) return c;
    await sleep(2000);
  }
  return { timeout: true };
}
// The search hits for a title's phrase: `total_count`, the shards' count. The row's repository is public (`hook`):
// a private one's hits count only when the edge's whole-tier `read_core` of the `repo:` qualifier completes, which
// past ROWS_BYTES_MAX it does not, and `items` render from a whole-tier read too (F310's class).
async function search(title) {
  const r = await api("GET", `/api/v3/search/issues?q=${encodeURIComponent(`"${title}" repo:${R}`)}`);
  return r.status === 200 ? r.body.total_count : `status ${r.status}`;
}
// After a reset: every voter equal and past `done`; the kept writes read and the undone ones 404; the next issue
// number continues past every one opened after t; search finds the kept issue and not the undone one; every voter's
// refs are their values at t; the fold audit's refold matches every voter.
async function check(name) {
  const r = st.r[name];
  const t = await settled();
  const one = (k) => new Set(t.map((v) => v?.[k]?.digest)).size === 1;
  const kept = await api("GET", `${V3}/issues/comments/${st.kept[name].comment}`);
  const undone = await api("GET", `${V3}/issues/comments/${st.undone[name].comment}`);
  const keptIssue = await api("GET", `${V3}/issues/${st.kept[name].issue}`);
  const undoneIssue = await api("GET", `${V3}/issues/${st.undone[name].issue}`);
  let found = {};
  for (let i = 0; i < 20; i++) {
    found = { kept: await search(st.kept[name].title), undone: await search(st.undone[name].title) };
    if (found.kept === 1 && found.undone === 0) break;
    await sleep(3000);
  }
  const next = await api("POST", `${V3}/issues`, { title: `after ${name}`, body: "b" });
  const rs = await refsAll();
  const want = st.refsAt[name];
  const a = await audit(r.done);
  const v = {
    to: r.to, done: r.done, voters: short(t), coreEqual: one("core"), metadataEqual: one("metadata"),
    appliedPastDone: t.every((x) => x?.core?.applied >= r.done), keptComment: kept.status, undoneComment: undone.status,
    keptIssue: keptIssue.status, undoneIssue: undoneIssue.status,
    next: { status: next.status, number: next.body?.number, past: st.maxIssue }, search: found,
    refsAtT: rs.map((x) => JSON.stringify(x) === JSON.stringify(want)),
    audit: { index: a.index, alarm: a.alarm, tiers: a.tiers, missing: a.missing, timeout: a.timeout, error: a.error },
  };
  if (next.status === 201) st.maxIssue = Math.max(st.maxIssue, next.body.number);
  if (!v.refsAtT.every(Boolean)) v.refs = { want, got: rs };
  v.pass = v.coreEqual && v.metadataEqual && v.appliedPastDone && r.preparedEqual && kept.status === 200 && undone.status === 404 &&
    keptIssue.status === 200 && undoneIssue.status === 404 && next.status === 201 && next.body.number > v.next.past &&
    found.kept === 1 && found.undone === 0 && v.refsAtT.every(Boolean) && a.alarm === false;
  save();
  out(v);
  return v.pass;
}
// The push deliveries the hook's receiver recorded after a row: the bed's listener below, or the hosted row's
// hooksink (`SINK`, tests/m7/wp4/hooksink). Read from the receiver, since the deliveries API reads both whole tiers.
const SINK = BED ? null : process.env.SINK;
const received = [];
// Rows are told apart by the receiver's own order (`seq`), never by a time: the runner's clock is not the receiver's
// (the fifth hosted start's orb ran 7.4 s behind, so a runner "since" counted the t0 step's own pushes as the restore's).
async function hookRows() {
  return BED ? received.map((d, i) => ({ ...d, seq: i + 1 })) : await fetch(`${SINK}/dump`).then((r) => r.json()).catch(() => []);
}
async function hookPushes(after) {
  return (await hookRows()).filter((d) => d.event === "push" && d.seq > after).map((d) => d.ref);
}
// The receiver's last row once its deliveries have been quiet for 15 s (at most 2 minutes): what came before is
// earlier steps' deliveries.
async function hookMark() {
  let last = -1, quiet = 0;
  for (let i = 0; i < 40 && quiet < 5; i++) {
    const n = Math.max(0, ...(await hookRows()).map((d) => d.seq));
    quiet = n === last ? quiet + 1 : 0; last = n;
    await sleep(3000);
  }
  return last;
}

// ---- the steps ----
const steps = {
  // Before the seed rows (anchor.sh with BF89=1, or run.sh's `hook` before `seedrows`): `POST hooks` reads both whole
  // tiers, which past ROWS_BYTES_MAX answer 503 (F310's class). A push hook, JSON, to the bed's listener or SINK.
  async hook() {
    const url = BED ? "http://127.0.0.1:8899/h/1" : SINK && `${SINK}/h/${seed.id}`;
    must(url, "SINK");
    // Public, so search counts its documents past ROWS_BYTES_MAX (`search`), and a `Settings` row, which the search
    // consumer needs (`RepoInfo::of`).
    const p = await api("PATCH", V3, { private: false });
    must(p.status === 200, `public: ${p.status} ${JSON.stringify(p.body).slice(0, 200)}`);
    const h = await api("POST", `${V3}/hooks`, { name: "web", active: true, events: ["push"], config: { url, content_type: "json" } });
    must(h.status === 201, `hook: ${h.status} ${JSON.stringify(h.body).slice(0, 200)}`);
    st.hook = h.body.id; save();
    out({ hook: st.hook });
  },
  async t0() {
    // The issue first: its comments wake the group whenever a step needs its leader.
    const o = await api("POST", `${V3}/issues`, { title: "bf89", body: "b" });
    must(o.status === 201, `open issue: ${o.status} ${JSON.stringify(o.body).slice(0, 200)}`);
    st.issue = o.body.number; st.maxIssue = o.body.number; save();
    for (let i = 0; i < 120 && !(await gcStart()); i++) await sleep(1000);
    must(await gcStart(), "GC recorded no Start on the repository (GRAFTYARD_GC and GRAFTYARD_ROLLUP on the sites)");
    // A snapshot of each tier after the seed rows, so a prepare at t starts from one that holds them (seedrows writes
    // them outside the log).
    const l = await leader();
    const snaps0 = (await member(l, "/fold", {}))?.metadata?.snapshots?.length ?? 0;
    for (const t of [0, 1]) await member(l, "/bench_seed", { force: t });
    for (let i = 0; i < 90 && ((await member(l, "/fold", {}))?.metadata?.snapshots?.length ?? 0) <= snaps0; i++) await sleep(1000);
    must(st.hook, "no hook: run the `hook` step before the seed rows");
    // The refs at t: main (made here when the seed has none), `bf89-keep` and `bf89-gone`.
    let main = (await refsOn(l))["refs/heads/main"];
    if (!main) main = await commitOn("main", null, "main", true);
    st.main = main;
    st.keepAtT = await commitOn("bf89-keep", main, "keep-at-t", true);
    st.goneAtT = await commitOn("bf89-gone", main, "gone-at-t", true);
    st.kept = { "reset-below": await writes("below") };
    st.t = { "reset-below": await mark() };
    st.refsAt = { "reset-below": await refsOn(await leader()) };
    st.tiersAt = { "reset-below": short(await settled()) };
    // After t: `bf89-keep` force-pushed and `bf89-gone` deleted (the restore's two refs), and writes a reset undoes.
    st.keepAfter = await commitOn("bf89-keep", main, "keep-after-t", false);
    must(deleteBranch("bf89-gone"), "delete bf89-gone");
    st.undone = { "reset-below": await writes("undone-below") };
    save();
    out({ issue: st.issue, t: st.t["reset-below"], main, keepAtT: st.keepAtT, goneAtT: st.goneAtT, keepAfter: st.keepAfter, refsAtT: st.refsAt["reset-below"], voters: st.tiersAt["reset-below"] });
  },
  async restore() {
    const refs = ["refs/heads/bf89-keep", "refs/heads/bf89-gone"];
    // A rerun after its entry committed checks again without posting a second one.
    const hookAt = st.restore?.hookAt ?? await hookMark();
    const r = st.restore ?? await restore(st.t["reset-below"], refs);
    st.restore = { ...r, hookAt }; save();
    const rs = await refsAll();
    const refsOk = rs.map((x) => x["refs/heads/bf89-keep"] === st.keepAtT && x["refs/heads/bf89-gone"] === st.goneAtT);
    const c = clone(["bf89-keep", "bf89-gone"]);
    // A second run answers `Done` at the same index, and the log holds one `RestoredTo`.
    const again = await opsRun();
    const second = again.log.find((l) => l.includes(`Restored { entry: ${r.entry},`))?.match(/to: Index\((\d+)\)/)?.[1];
    const l = await leader();
    const restoredTo = (await logOf(l, CHAIN, ["RestoredTo"])).found.RestoredTo;
    // One push delivery per moved ref: wait for two, then 20 s more for any third. The bed's listener lives in this
    // process, so a rerun of the step keeps the first run's deliveries.
    let hooks = st.restore.hooks ?? [];
    if (!st.restore.hooks) {
      for (let i = 0; i < 40 && hooks.length < 2; i++) { await sleep(3000); hooks = await hookPushes(hookAt); }
      await sleep(20_000);
      hooks = await hookPushes(hookAt);
      st.restore.hooks = hooks; save();
    }
    const hooksOk = hooks.length === 2 && refs.every((x) => hooks.includes(x));
    // `Restored { to }` is the index the refs were read at (the last entry at or before t), not the `RestoredTo`'s.
    const pass = r.ms <= 120_000 && refsOk.every(Boolean) && c.ok && c.heads["bf89-keep"] === st.keepAtT && c.heads["bf89-gone"] === st.goneAtT &&
      Number(second) === r.done && restoredTo.length === 1 && r.pages.length === 0 && hooksOk;
    out({ entry: r.entry, to: r.done, ms: r.ms, refsOk, clone: c, secondRun: { done: Number(second), log: again.log.slice(-4) }, restoredToEntries: restoredTo, hooks, hooksOk, pages: r.pages, pass });
    must(pass, "restore");
  },
  async split1() {
    const v = await split("split1");
    const ok = v.s503 === 0 && !!v.end && v.seedAfterSplit && v.child.every((c) => c.seed && c.childLoaded);
    st.split1 = { seed: v.end?.state?.seed }; save();
    out({ ...v, pass: ok });
    must(ok, "split1");
  },
  async "reset-below"() {
    // t is before split1's `MetaSplit`: the parent comes back unsplit, and its next split reseeds the child.
    st.r = { "reset-below": await reset("reset-below", st.t["reset-below"]) };
    delete st.r["reset-below"].lines; save();
    must(st.r["reset-below"].done && st.r["reset-below"].preparedEqual, "reset-below");
  },
  async "check-below"() {
    const ok = await check("reset-below");
    const sp = await sizes();
    out({ parentSplit: sp.map((s) => s.split?.state), unsplit: sp.every((s) => !s.split?.state?.child) });
    must(ok && sp.every((s) => !s.split?.state?.child), "check-below");
  },
  async split2() {
    const v = await split("split2");
    // The child takes split2's seed in place of split1's (32.64 `MetaSeed`), restores it, and the parent's split
    // completes.
    const childLog = (await logOf(0, CHILD, ["Split"])).found.Split;
    const reseeded = v.child.every((c) => JSON.stringify(c.seed) === JSON.stringify(v.end?.state?.seed) && c.childLoaded) &&
      JSON.stringify(v.end?.state?.seed) !== JSON.stringify(st.split1.seed);
    const ok = v.s503 === 0 && !!v.end && v.seedAfterSplit && reseeded && childLog.length >= 2;
    st.split2 = { seed: v.end?.state?.seed }; save();
    out({ ...v, split1Seed: st.split1.seed, childSplitEntries: childLog, reseeded, pass: ok });
    must(ok, "split2");
  },
  async "reset-above"() {
    // t is after split2's `MetaSplit`: the parent stays split, the child keeps its seed.
    st.kept["reset-above"] = await writes("above");
    st.t["reset-above"] = await mark();
    st.refsAt["reset-above"] = await refsOn(await leader());
    st.undone["reset-above"] = await writes("undone-above");
    await commitOn("bf89-keep", st.keepAtT, "keep-after-t-above", false);
    save();
    st.r["reset-above"] = await reset("reset-above", st.t["reset-above"]);
    delete st.r["reset-above"].lines; save();
    must(st.r["reset-above"].done && st.r["reset-above"].preparedEqual, "reset-above");
  },
  async "check-above"() {
    const ok = await check("reset-above");
    const p = await size(await leader());
    const c = await Promise.all([0, 1, 2].map((s) => size(s, CHILD)));
    const same = !!p.split?.state?.child && c.every((x) => JSON.stringify(x?.split?.state?.seed) === JSON.stringify(p.split.state.seed) && x?.split?.childLoaded);
    out({ parentSplit: p.split?.state, childSeeds: c.map((x) => x?.split?.state?.seed), childLoaded: c.map((x) => x?.split?.childLoaded), same });
    must(ok && same, "check-above");
  },
  async replaced() {
    // A third reset, with one follower's voter replaced after the `Prepare` and before the `To`.
    st.kept.replaced = await writes("replaced");
    st.t.replaced = await mark();
    st.refsAt.replaced = await refsOn(await leader());
    st.undone.replaced = await writes("undone-replaced");
    save();
    const l = await leader();
    const site = Number(process.env.REPLACE_SITE ?? [0, 1, 2].find((s) => s !== l));
    st.replacedMark = pageMark(); save();
    const r = await reset("replaced", st.t.replaced, {
      wantReady: 2,
      between: async () => {
        const old = (await voters(CHAIN))[site];
        const a = await member(await leader(), "/replace", { site });
        const names = await voters(CHAIN, true);
        out({ replace: { site, old, now: names[site], answer: JSON.stringify(a).slice(0, 300) } });
        must(names[site] && names[site] !== old, `the voter on site ${site} was not replaced`);
        return { site, old, now: names[site] };
      },
    });
    st.r.replaced = { ...r, lines: undefined }; save();
    must(r.done, "replaced: the To did not commit on the other two");
    // The replaced voter applies the `To` once it has prepared.
    const t0 = Date.now();
    let caught = null;
    for (let i = 0; i < 200 && !caught; i++) {
      const s = await member(site, "/status");
      if (s?.applied >= r.done) caught = { applied: s.applied, s: Math.round((Date.now() - t0) / 1000) };
      else await sleep(3000);
    }
    const refusals = r.lines.concat(newLog()).filter((x) => x.includes("not prepared for this reset"));
    const ok = await check("replaced");
    // No page from graft-ops, and none from the sites: `alarm_page` must not page the refusal (`reset-to`). Workers
    // Logs arrive within a minute or two, so they are read after the checks.
    const site_pages = sitePages(st.replacedMark);
    const pass = ok && !!caught && r.pages.length === 0 && site_pages.length === 0;
    out({ replaced: r.between, caughtUp: caught, refusalLines: refusals.length, refusalSample: refusals.slice(-1), pages: r.pages, sitePages: site_pages, pass });
    must(pass, "replaced");
  },
  async room() {
    // A fourth reset with one follower's split_at just above its SQLite: it refuses `Room`, graft-ops pages, and no
    // voter drops a tier. graft-ops pages once per isolate per REPEAT_MS (`exec-pages`; the lead's ruling after the
    // sixth start, whose cron isolate recycled within a minute and paged twice), so the check is: a `Room` page, a
    // `PagedBefore` after it, and fewer pages than executor runs. The reset stays pending for RESET_TRY afterwards, so
    // this step runs last but `logs`.
    const l = await leader();
    const site = Number(process.env.ROOM_SITE ?? [0, 1, 2].filter((s) => s !== l).at(-1));
    const s0 = await size(site);
    // 5% above its SQLite: the reset's snapshots need more than half that room (a slimmed parent's 278 KB on 4.1 MB,
    // start 6; an unsplit one's are most of its SQLite), so the prepare refuses `Room`, and the room's writes stay
    // under it, so this voter has no split to start should it lead an unsplit group (the scoped row runs no splits).
    await member(site, "/bench_seed", { splitAt: Math.ceil(s0.dbBytes * 1.05) });
    // The bed's proof that the override outlives an isolate (the seventh start's member recycled between this call and
    // the prepare): ROOM_RESTART restarts the bed's workerd here.
    if (BED && process.env.ROOM_RESTART) {
      execFileSync("bash", ["-c", process.env.ROOM_RESTART], { stdio: "ignore", timeout: 300_000 });
      out({ restarted: true });
    }
    const before = await settled();
    const t = await mark();
    await writes("room");
    const r = await reset("room", t, { stopOn: /PAGE graft-ops: RepoReset \d+ on repo/ });
    // Each executor run that reaches the reset logs `Paged` or `PagedBefore` for it; more runs until one says
    // `PagedBefore` (at most 5).
    const runs = [...r.lines];
    const mine = (x, k) => x.includes(`graft-ops ${k}("RepoReset ${r.entry} on repo`);
    for (let i = 0; i < 5 && !runs.some((x) => mine(x, "PagedBefore")); i++) runs.push(...(await opsRun()).log);
    const after = await settled();
    await member(site, "/bench_seed", { splitAt: null });
    const page = runs.filter((x) => repoPage(x) && x.includes(`RepoReset ${r.entry} on repo`));
    const room = page.some((x) => x.includes("Room"));
    const paged = runs.filter((x) => mine(x, "Paged")).length, pagedBefore = runs.filter((x) => mine(x, "PagedBefore")).length;
    const firstPage = runs.findIndex((x) => mine(x, "Paged")), lastBefore = runs.findLastIndex((x) => mine(x, "PagedBefore"));
    const kept = after.every((v, i) => v?.metadata?.loaded && v?.core?.applied >= before[i]?.core?.applied) && new Set(after.map((v) => v?.core?.digest)).size === 1;
    // A `PagedBefore` after the first `Paged` also makes the pages fewer than the runs.
    const pass = !r.done && room && firstPage >= 0 && lastBefore > firstPage && kept;
    st.room = { entry: r.entry, site }; save();
    out({ site, refused: r.stopped, page, paged, pagedBefore, executorRuns: paged + pagedBefore, before: short(before), after: short(after), kept, pass });
    must(pass, "room");
  },
  async logs() {
    // The lead's ruling: the deep fold audit on the parent and the child (its refold against each fold's own digest
    // at the refold's index), and every voter's committed `/log` digests equal at every index they share.
    const res = {};
    // The child only when the parent is split: the scoped row after the seventh start runs no splits.
    const split = !!(await size(await leader()))?.split?.state?.child;
    for (const chain of split ? [CHAIN, CHILD] : [CHAIN]) {
      const l = await leader(chain);
      const t0 = Date.now();
      const start = await member(l, "/fold", { audit: { start: true, force: true, deep: true } }, chain);
      let last = null;
      for (let i = 0; i < 300 && !last; i++) {
        const a = await member(l, "/fold", { audit: {} }, chain);
        if (!a?.running && a?.last?.deep && a.last.at >= t0) last = a.last;
        else await sleep(3000);
      }
      const at = last ? await member(l, "/fold", { at: last.index }, chain) : null;
      const logs = await Promise.all([0, 1, 2].map((s) => logOf(s, chain).then((x) => x.digests)));
      const shared = Object.keys(logs[0]).filter((k) => k in logs[1] && k in logs[2]);
      const differ = shared.filter((k) => !(logs[0][k] === logs[1][k] && logs[1][k] === logs[2][k]));
      res[chain] = {
        started: start?.started, deep: last && { index: last.index, core: last.core?.slice(0, 12), metadata: last.metadata?.slice(0, 12) },
        foldAt: at && { core: at.core?.at?.slice(0, 12), metadata: at.metadata?.at?.slice(0, 12) },
        match: !!last && !!at && last.core === at.core?.at && (chain === CHILD || last.metadata === at.metadata?.at),
        logs: logs.map((x) => Object.keys(x).length), shared: shared.length, differ: differ.slice(0, 10),
      };
    }
    const pass = Object.values(res).every((x) => x.match && x.shared > 0 && x.differ.length === 0);
    out({ res, pass });
    must(pass, "logs");
  },
};

// The bed's hook listener: records each delivery's event and push ref, and answers 200. SINK_SKEW_MS stamps rows on a
// clock that far ahead of this process's, as the hosted hook sink's was of the fifth start's orb (7.4 s).
const sink = BED && createServer((req, res) => {
  let b = "";
  req.on("data", (d) => { b += d; });
  req.on("end", () => {
    let ref = null; try { ref = JSON.parse(b).ref ?? null; } catch {}
    received.push({ at: Date.now() + Number(process.env.SINK_SKEW_MS ?? 0), event: req.headers["x-github-event"], ref });
    res.end("ok");
  });
}).listen(8899, "127.0.0.1");
const order = ["t0", "restore", "split1", "reset-below", "check-below", "split2", "reset-above", "check-above", "replaced", "room", "logs"];
for (const s of STEP === "all" ? order : STEP.split(",")) {
  if (!steps[s]) { console.error(`no step ${s}`); process.exit(2); }
  CUR = s;
  out({ start: true });
  await steps[s]();
  const stray = strayPages();
  if (stray.length) out({ strayPages: stray });
  must(stray.length === 0, `graft-ops paged during ${s}`);
}
if (sink) sink.close();
