// B0-28 on Rust (`build/BUILD-PLAN.md`, M7-WP17, "B0-28 on Rust"; M0-WP8's run in tests/m0/results/m0-wp8.md) on the
// anchored F276 bed (`anchor.sh` with B028=1, `BF63.md`, "B0-28 on the bed"): the product's own site, edge and graft-ops
// builds (test-faults) under a real trust anchor, GC on with expiry, inline GC, a shard-server per site.
//
//   node tests/f276bed/b028.mjs <front> <bed dir> <step>      # step: setup | days | restore | check | all
//
// Time is scaled, not skewed: one day is DAY_MS of wall time (default 75 s), on a wall-clock schedule: a day whose
// pushes overran its DAY_MS skips the days it overran (never day 0 or day 1), so the restore runs RESTORE_DAY days after
// t by the clock the windows are measured on. The chain's GC windows are shortened
// through the test-faults GC window hook (`/bench_seed {"gcWindows"}`, `GcEvent::Windows`) to the design's days at that
// scale: cruft 14, `ref_log` 35 (RESTORE_WINDOW), consumed packs 7, a GC run every day. A chain with GC on at a site
// with `GRAFTYARD_INLINE_GC` archives entries at its cruft keep, so the restore point ages out of every member's log by
// the shortened window alone (`log_archive::View::keep`). What no window covers is driven once a day, as M0-WP8's
// runner did: a forced snapshot of each tier on one voter (`/bench_seed {"force": t}`, as the design's daily
// snapshot), and each site's pack sweeper (`/_bed/sweep`, its Cron Trigger). Archiving, promotion, GC and truncation
// run on the members' own alarms.
//
// Days -DAYS_BEFORE..0 build history: `main` gets a push every day, `feature` every third day and `release` every
// fourth, every fifth push a stored pack (a 1.2 MB random blob, over INLINE_MAX) and the rest inline. At the end of
// day 0 the targets of `feature` and `release` are recorded with t, the restore's time. On day 1 `feature` is deleted
// and `release` force-pushed to an unrelated root commit; the pushes go on to day RESTORE_DAY. Then `restore`:
// `graftyard admin repo-restore` posts a customer-signed `RepoRestore` and graft-ops (run once per `/ops`) turns it
// into the leader's `/repair`. Then `check`, the row's pass line.
//
// Each step appends JSON lines to <bed>/b028.jsonl and exits 1 on a failed check; state is in <bed>/b028.state.json.
import { execFileSync } from "node:child_process";
import { createHash, randomBytes } from "node:crypto";
import { appendFileSync, closeSync, existsSync, mkdirSync, openSync, readdirSync, readFileSync, readSync, statSync, writeFileSync } from "node:fs";
import { DatabaseSync } from "node:sqlite";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const [F, B, STEP = "all"] = process.argv.slice(2);
if (!F || !B) throw new Error("usage: node tests/f276bed/b028.mjs <front> <bed dir> <step>");
const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const DAY = Number(process.env.DAY_MS ?? 75_000);
const BEFORE = Number(process.env.DAYS_BEFORE ?? 3);
const RESTORE_DAY = Number(process.env.RESTORE_DAY ?? 30);
const seed = JSON.parse(readFileSync(`${B}/seed.json`, "utf8"));
const TOKEN = readFileSync(`${B}/pat`, "utf8").trim();
const CHAIN = `repo:${seed.id}`, R = `${seed.login}/${seed.repo}`;
const STATE = `${B}/b028.state.json`;
const st = existsSync(STATE) ? JSON.parse(readFileSync(STATE, "utf8")) : {};
const save = () => writeFileSync(STATE, JSON.stringify(st, null, 1), { mode: 0o600 });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let CUR = STEP;
const out = (v) => {
  const line = JSON.stringify({ at: new Date().toISOString(), step: CUR, ...v });
  if (line.includes(TOKEN)) throw new Error("the PAT reached a log line");
  appendFileSync(`${B}/b028.jsonl`, line + "\n");
  console.log(line.length > 2000 ? line.slice(0, 2000) + "…" : line);
};
const must = (ok, what) => { if (!ok) { out({ fail: what }); process.exit(1); } };

// ---- members, through the front's `/m` (site 0's script) ----
async function raw(chain, site, path, body, name) {
  for (let i = 0; ; i++) {
    try {
      const q = `${F}/m?site=${site}&chain=${encodeURIComponent(chain)}&path=${encodeURIComponent(path)}${name ? `&name=${encodeURIComponent(name)}` : ""}`;
      const r = await fetch(q, { method: body === undefined ? "GET" : "POST", body: body === undefined ? undefined : JSON.stringify(body), signal: AbortSignal.timeout(120_000) });
      const t = await r.text();
      try { return JSON.parse(t); } catch { return { status: r.status, text: t.slice(0, 300) }; }
    } catch (e) {
      if (i >= 2) return { error: String(e).slice(0, 200) };
      await sleep(1500 * (i + 1));
    }
  }
}
// Each site's current voter, from the newest committed config any voter reports (tests/m7/wp17/bf89.mjs's `voters`).
let VOTERS = {};
async function voters(fresh = false) {
  if (Object.keys(VOTERS).length && !fresh) return VOTERS;
  const sts = await Promise.all([0, 1, 2].map((s) => raw(CHAIN, s, "/status", undefined, VOTERS[s])));
  const newest = sts.filter((v) => v?.config?.config?.normal?.voters).sort((a, b) => b.config.index - a.config.index)[0];
  if (newest) VOTERS = Object.fromEntries(newest.config.config.normal.voters.map((v) => [v.site, v.do_name]));
  return VOTERS;
}
const member = async (s, path, body) => raw(CHAIN, s, path, body, (await voters())[s]);
const all = (path, body) => Promise.all([0, 1, 2].map((s) => member(s, path, body)));
async function leader() {
  for (let i = 0; i < 60; i++) {
    const l = (await all("/status")).map((v, s) => ({ s, role: v?.role, term: v?.term ?? 0 })).filter((v) => v.role === "leader")
      .sort((a, b) => b.term - a.term)[0];
    if (l) return l.s;
    if (i % 5 === 4) { await voters(true); await member(i % 3, "/campaign", {}); }
    await sleep(2000);
  }
  must(false, `no leader for ${CHAIN} in 2 minutes`);
}
// One voter's refs, every page: a follower by read-index from its own fold, the leader a plain read.
async function refsOn(s) {
  let v;
  for (let i = 0; i < 10; i++) {
    const role = (await member(s, "/status"))?.role;
    v = await member(s, "/read", { q: { lsRefs: { reads: [""], head: false } }, index: role !== "leader" });
    if (v?.busy || v?.overloaded || v?.error?.notLeader) { await sleep(1000); continue; }
    break;
  }
  const pages = v?.value?.pages;
  must(Array.isArray(pages) && pages.every((p) => p.next === null), `refs of site ${s}: ${JSON.stringify(v).slice(0, 200)}`);
  return Object.fromEntries(pages.flatMap((p) => p.refs));
}
const size = (s) => member(s, "/bench_seed", { b030: { size: true } });
async function archiveKeys(s) {
  const rows = [];
  for (let after = 0; ;) {
    const v = await member(s, "/bench_seed", { b030: { archives: { after, n: 500 } } });
    const a = v?.archives ?? [];
    rows.push(...a);
    if (a.length < 500) return rows;
    after = a.at(-1).from;
  }
}
// The voters' storage: `/status` `base`, and b030's log first row, truncation and archive ranges.
async function storage() {
  return Promise.all([0, 1, 2].map(async (s) => {
    const [st_, sz] = await Promise.all([member(s, "/status"), size(s)]);
    return { site: s, role: st_?.role, applied: st_?.applied, base: st_?.base, logFirst: sz?.logFirst, logRows: sz?.logRows,
      truncatedTo: sz?.truncatedTo, archiveRanges: sz?.archiveRanges, archivedTo: sz?.archivedTo, promotedTo: sz?.promotedTo,
      alarms: (sz?.alarms ?? []).filter((a) => /archive|bucket/.test(a)) };
  }));
}

// ---- git, as the PAT's user, through the edge ----
const W = `${B}/b028-work`;
function cred(dir) {
  writeFileSync(`${B}/.b028.pat`, TOKEN, { mode: 0o600 });
  writeFileSync(`${dir}/.cred.sh`, `#!/bin/sh\n[ "$1" = get ] || exit 0\necho username=x\necho "password=$(cat "${B}/.b028.pat")"\n`, { mode: 0o700 });
}
const git = (args, cwd = W, input) => execFileSync("git", ["-c", "credential.helper=", "-c", `credential.helper=${B}/.cred.sh`,
  "-c", "user.name=b028", "-c", "user.email=b028@bed", ...args], { cwd, encoding: "utf8", input, maxBuffer: 1 << 28,
  env: { ...process.env, GIT_TERMINAL_PROMPT: "0" }, stdio: [input === undefined ? "ignore" : "pipe", "pipe", "pipe"] }).trim();
const REMOTE = `${F}/${R}.git`;
let pushes = st.pushes ?? 0;
// One push of a new commit on `branch` (from its local tip, or a new root): a 1.2 MB random blob every fifth push,
// over INLINE_MAX, so a stored pack; the rest a few bytes, inline.
function push(branch, tag, { root: newRoot = false, force = false } = {}) {
  pushes++;
  const stored = pushes % 5 === 0;
  if (newRoot) git(["checkout", "-q", "--orphan", `tmp-${tag}`]), git(["rm", "-rq", "--cached", "."]), execFileSync("git", ["clean", "-fdxq"], { cwd: W });
  else git(["checkout", "-q", "-B", branch, `refs/heads/${branch}`]);
  mkdirSync(`${W}/d`, { recursive: true });
  writeFileSync(`${W}/d/${tag}.txt`, `${tag} ${pushes} ${Date.now()}\n`);
  if (stored) writeFileSync(`${W}/d/${tag}.bin`, randomBytes(1_200_000));
  git(["add", "-A"]);
  git(["commit", "-qm", tag]);
  if (newRoot) git(["branch", "-f", branch, "HEAD"]), git(["checkout", "-q", branch]), git(["branch", "-D", `tmp-${tag}`]);
  const t0 = Date.now();
  pushRetry(["push", "-q", ...(force ? ["--force"] : []), "origin", `refs/heads/${branch}:refs/heads/${branch}`]);
  st.pushes = pushes;
  return { branch, tag, stored, sha: git(["rev-parse", "HEAD"]).slice(0, 12), ms: Date.now() - t0 };
}
// A push the edge answered 5xx (a shed lookup on this 4-core bed) is sent again, as a client would, up to 4 times;
// each retry is counted in the state and the results.
function pushRetry(args) {
  for (let i = 0; ; i++) {
    try { return git(args); } catch (e) {
      const why = String(e.stderr ?? e);
      if (i >= 4 || !/50[23]|hung up|disconnect/.test(why)) throw e;
      st.pushRetries = [...(st.pushRetries ?? []), why.split("\n").find((l) => /error|fatal/.test(l))?.slice(0, 160) ?? why.slice(0, 160)];
      execFileSync("sleep", ["5"]);
    }
  }
}

// ---- graft-ops ----
let logAt = existsSync(`${B}/dev.log`) ? statSync(`${B}/dev.log`).size : 0;
function newLog() {
  const n = statSync(`${B}/dev.log`).size;
  if (n <= logAt) return [];
  const fd = openSync(`${B}/dev.log`, "r"), buf = Buffer.alloc(n - logAt);
  readSync(fd, buf, 0, buf.length, logAt); closeSync(fd); logAt = n;
  return buf.toString("utf8").split("\n").filter((l) => /graft-ops|PAGE/.test(l)).map((l) => l.slice(0, 500));
}
async function opsRun() {
  newLog();
  const r = await fetch(`${F}/ops?cron=${encodeURIComponent("*/5 * * * *")}`).then((x) => x.json()).catch((e) => ({ outcome: String(e) }));
  await sleep(500);
  return { outcome: r.outcome, log: newLog() };
}
const releaseCount = async () => (await raw("release", 0, "/view", { from: 1_000_000 }))?.count;

// ---- the buckets, read from wrangler's local R2 store: an object's bytes and which site's bucket holds it ----
function buckets() {
  const r2 = `${B}/state/v3/r2`, dbs = `${r2}/miniflare-R2BucketObject`;
  const out = {};
  for (const f of readdirSync(dbs).filter((x) => /^[0-9a-f]{64}\.sqlite$/.test(x))) {
    const db = new DatabaseSync(`${dbs}/${f}`, { readOnly: true });
    const blobs = (k) => {
      const o = db.prepare("SELECT blob_id FROM _mf_objects WHERE key = ?").get(k);
      if (!o) return null;
      return o.blob_id ? [o.blob_id] : db.prepare("SELECT blob_id FROM _mf_multipart_parts WHERE object_key = ? ORDER BY part_number").all(k).map((p) => p.blob_id);
    };
    const any = db.prepare("SELECT blob_id FROM _mf_objects WHERE blob_id IS NOT NULL LIMIT 1").get()?.blob_id
      ?? db.prepare("SELECT blob_id FROM _mf_multipart_parts LIMIT 1").get()?.blob_id;
    const site = [0, 1, 2].find((s) => any && existsSync(`${r2}/f276-packs-${s}/blobs/${any}`));
    if (site === undefined) continue;
    out[site] = {
      keys: (prefix) => db.prepare("SELECT key FROM _mf_objects WHERE key LIKE ?").all(`${prefix}%`).map((r) => r.key),
      bytes: (k) => { const b = blobs(k); return b && Buffer.concat(b.map((id) => readFileSync(`${r2}/f276-packs-${site}/blobs/${id}`))); },
    };
  }
  return out;
}

// ---- the steps ----
async function day(d, dayStart) {
  const did = [];
  if (d === 1) {
    pushRetry(["push", "-q", "origin", ":refs/heads/feature"]);
    did.push({ deleted: "feature" });
    did.push({ forced: push("release", `release-new-root-d${d}`, { root: true, force: true }) });
  }
  did.push(push("main", `main-d${d}`));
  if (d <= 0 && (d + 300) % 3 === 0) did.push(push("feature", `feature-d${d}`));
  if (d !== 1 && (d + 300) % 4 === 0) did.push(push("release", `release-d${d}`));
  save();
  // The day's snapshot of each tier, on the followers in turn (M0-WP8: "one follower, by to / SNAPSHOT_EVERY").
  const l = await leader();
  const writer = [0, 1, 2].filter((s) => s !== l)[(d + 300) % 2];
  for (const t of [0, 1]) await member(writer, "/bench_seed", { force: t });
  // Each site's pack sweeper, as its Cron Trigger, every third day.
  const sweeps = [];
  if ((d + 300) % 3 === 0) {
    for (const s of [0, 1, 2]) {
      const r = await fetch(`${F}/_bed/sweep?site=${s}&now=${Date.now()}`, { method: "POST", headers: { "x-bed-token": "f276-bed" } })
        .then((x) => x.json()).catch((e) => ({ error: String(e) }));
      sweeps.push({ site: s, swept: (r.swept ?? []).map((w) => w.kinds), failed: r.failed?.length, error: r.error });
    }
  }
  const sto = await storage();
  out({ day: d, pushes: did, snapshotOn: writer, sweeps, storage: sto.map((x) => [x.site, x.role, x.applied, x.base, x.archivedTo, x.promotedTo]) });
  const wait = dayStart + DAY - Date.now();
  if (wait > 0) await sleep(wait);
}

// t: 500 ms after the leader's last committed entry, on the leader's clock (bf89.mjs's `mark`).
async function mark() {
  await sleep(1500);
  const l = await leader();
  const applied = (await member(l, "/status"))?.applied;
  const e = (await member(l, `/log?from=${applied}&n=1`))?.[0];
  must(e?.committed && e.at > 0, `no committed entry at ${applied}: ${JSON.stringify(e).slice(0, 200)}`);
  await sleep(2000);
  return { t: e.at + 500, index: applied };
}

const steps = {
  async setup() {
    const l = await leader();
    const gc = await member(l, "/read", { q: { blobsNamed: [] } });
    must(gc?.value?.started, "GC recorded no Start (GRAFTYARD_GC and GRAFTYARD_ROLLUP on the sites)");
    const w = { cruft_keep_ms: 14 * DAY, ref_log_keep_ms: 35 * DAY, consumed_keep_ms: 7 * DAY, every_ms: DAY };
    const r = await member(l, "/bench_seed", { gcWindows: w });
    must(r?.recorded, `gcWindows: ${JSON.stringify(r).slice(0, 300)}`);
    const after = await member(l, "/read", { q: { blobsNamed: [] } });
    must(after?.value?.keepMs === w.ref_log_keep_ms, `windows not applied: ${JSON.stringify(after?.value)}`);
    execFileSync("rm", ["-rf", W]);
    mkdirSync(W, { recursive: true });
    cred(B);
    execFileSync("git", ["init", "-q", "-b", "main", W]);
    git(["remote", "add", "origin", REMOTE]);
    // A rerun of setup starts from the `main` an earlier one pushed.
    const had = git(["ls-remote", "origin", "refs/heads/main"]).split(/\s/)[0];
    if (had) { git(["fetch", "-q", "origin", "+refs/heads/*:refs/remotes/origin/*"]); git(["reset", "-q", "--hard", "origin/main"]); }
    else { git(["commit", "-q", "--allow-empty", "-m", "root"]); pushRetry(["push", "-q", "origin", "main"]); }
    for (const b of ["feature", "release"]) {
      const there = git(["ls-remote", "origin", `refs/heads/${b}`]).split(/\s/)[0];
      if (there) { git(["branch", "-f", b, `origin/${b}`]); continue; }
      git(["branch", "-f", b, "main"]); pushRetry(["push", "-q", "origin", `${b}:refs/heads/${b}`]);
    }
    st.windows = w; st.gcStart = gc.value.startedAt; st.day = -BEFORE - 1; st.pushes = 0; save();
    out({ windows: w, recorded: r.recorded, gcStart: gc.value.startedAt, dayMs: DAY });
  },
  async days() {
    if (st.day0Start === undefined) st.day0Start = Date.now() + (BEFORE + 1) * DAY - DAY;
    st.skipped ??= [];
    while (st.day < RESTORE_DAY) {
      const wall = Math.floor((Date.now() - st.day0Start) / DAY);
      let d = st.day + 1;
      if (wall > d && d !== 0 && d !== 1) {
        const to = Math.min(wall, RESTORE_DAY, d < 0 ? 0 : RESTORE_DAY);
        for (let k = d; k < to; k++) st.skipped.push(k);
        d = to;
      }
      await day(d, st.day0Start + d * DAY);
      st.day = d; save();
      if (d === 0) {
        // The day-0 targets, from the runner's repository and the leader's refs, and t after them.
        const local = Object.fromEntries(["main", "feature", "release"].map((b) => [b, git(["rev-parse", `refs/heads/${b}`])]));
        const m = await mark();
        const lead = await refsOn(await leader());
        const objects = git(["rev-list", "--objects", local.feature, local.release]).split("\n").map((x) => x.slice(0, 40));
        st.t0 = { ...m, local, leader: { feature: lead["refs/heads/feature"], release: lead["refs/heads/release"] }, objects: objects.length };
        writeFileSync(`${B}/b028.objects.txt`, objects.join("\n") + "\n");
        save();
        out({ t0: st.t0 });
        must(lead["refs/heads/feature"] === local.feature && lead["refs/heads/release"] === local.release, "the leader's refs are not the pushed ones");
      }
    }
  },
  async restore() {
    must(st.t0, "no t0: run `days` first");
    const pre = await storage();
    const before = await Promise.all([0, 1, 2].map(refsOn));
    st.preRestore = { storage: pre, refs: before.map((r) => ({ feature: r["refs/heads/feature"] ?? null, release: r["refs/heads/release"] ?? null })) };
    save();
    out({ preRestore: st.preRestore, toIndex: st.t0.index });
    const n0 = await releaseCount();
    // The worktree's own CLI (`cargo run`, a no-op once anchor.sh built it), or GRAFTYARD.
    const [cmd, pre_] = process.env.GRAFTYARD ? [process.env.GRAFTYARD, []] : ["cargo", ["run", "-q", "-p", "graftyard", "--"]];
    const cli = execFileSync(cmd, [...pre_, "--config", `${B}/k/install.toml`, "admin", "repo-restore", R, "--refs",
      "refs/heads/feature", "refs/heads/release", "--to", String(st.t0.t), "--reason", "b028 day-30 restore",
      "--key", `${B}/k/customer.key`, "--edge", F, "--token-file", `${B}/.b028.pat`], { cwd: root, encoding: "utf8" }).trim();
    const entry = await releaseCount();
    out({ cli: cli.slice(0, 600), release: [n0, entry] });
    must(/"status":\s*201/.test(cli) && entry === n0 + 1, "the RepoRestore did not commit");
    const t0 = Date.now(), lines = [];
    let done = null;
    for (let i = 0; i < 40 && done === null; i++) {
      const r = await opsRun();
      lines.push(...r.log);
      const m = r.log.find((l) => l.includes(`Restored { entry: ${entry},`))?.match(/to: Index\((\d+)\)/);
      out({ run: i, outcome: r.outcome, log: r.log.slice(-6) });
      if (m) done = Number(m[1]);
      else await sleep(2000);
    }
    const refusals = lines.filter((l) => l.includes(`RepoRestore ${entry}`));
    st.restore = { entry, done, ms: Date.now() - t0, refusals };
    save();
    out({ restore: st.restore });
    must(done !== null, `graft-ops never reported RepoRestore ${entry} done; its lines: ${JSON.stringify(refusals.slice(-3))}`);
    const again = await opsRun();
    st.restore.secondRun = again.log.find((l) => l.includes(`Restored { entry: ${entry},`)) ?? null; save();
  },
  async check() {
    must(st.restore?.done, "no restore: run `restore` first");
    const want = st.t0.local;
    // 1. Both refs at their day-0 targets on every voter.
    const rs = await Promise.all([0, 1, 2].map(refsOn));
    const refs = rs.map((r, s) => ({ site: s, feature: r["refs/heads/feature"], release: r["refs/heads/release"] }));
    const refsOk = refs.every((r) => r.feature === want.feature && r.release === want.release);
    // 2. Every object they reach, read through the edge: a bare clone, `git fsck --full --strict`, and each object
    //    the runner's own repository says the day-0 targets reach read back whole with `cat-file --batch`.
    const dir = execFileSync("mktemp", ["-d", "-p", B], { encoding: "utf8" }).trim();
    let clone;
    try {
      git(["clone", "-q", "--bare", REMOTE, `${dir}/c.git`], dir);
      const heads = { feature: git(["rev-parse", "refs/heads/feature"], `${dir}/c.git`), release: git(["rev-parse", "refs/heads/release"], `${dir}/c.git`) };
      let fsck = "ok";
      try { git(["fsck", "--full", "--strict", "--no-dangling"], `${dir}/c.git`); } catch (e) { fsck = String(e.stderr ?? e).slice(0, 500); }
      const reached = git(["rev-list", "--objects", heads.feature, heads.release], `${dir}/c.git`).split("\n").map((x) => x.slice(0, 40));
      const wantObjs = readFileSync(`${B}/b028.objects.txt`, "utf8").trim().split("\n");
      const batch = execFileSync("git", ["cat-file", "--batch"], { cwd: `${dir}/c.git`, input: wantObjs.join("\n") + "\n", maxBuffer: 1 << 30 });
      // Each answer: "<oid> <type> <size>\n<bytes>\n", or "<oid> missing\n". Each object's bytes hashed again.
      let at = 0, read = 0, missing = 0, bad = 0;
      const types = {};
      while (at < batch.length) {
        const nl = batch.indexOf(10, at);
        const head = batch.subarray(at, nl).toString();
        const [oid, type, n] = head.split(" ");
        if (type === "missing") { missing++; at = nl + 1; continue; }
        const body = batch.subarray(nl + 1, nl + 1 + Number(n));
        const h = createHash("sha1").update(`${type} ${n}\0`).update(body).digest("hex");
        if (h !== oid) bad++;
        read++; types[type] = (types[type] ?? 0) + 1;
        at = nl + 1 + Number(n) + 1;
      }
      const same = reached.length === wantObjs.length && new Set(reached).size === new Set([...reached, ...wantObjs]).size;
      clone = { heads, fsck, reached: reached.length, want: wantObjs.length, sameSet: same, read, missing, badSha1: bad, types };
    } catch (e) {
      clone = { error: String(e.stderr ?? e).slice(0, 500) };
    } finally { execFileSync("rm", ["-rf", dir]); }
    // Each site's shard: `git fsck --strict` on its disk (`/_bed/fsck`).
    const shardFsck = [];
    for (const s of [0, 1, 2]) {
      const r = await fetch(`${F}/_bed/fsck?repo=${seed.id}&shard=${s}`, { method: "POST", headers: { "x-bed-token": "f276-bed" } }).then((x) => x.json()).catch((e) => ({ error: String(e) }));
      shardFsck.push({ site: s, ok: r.ok, out: (r.out ?? r.error ?? "").slice(0, 200) });
    }
    // 3. Archives: every committed `Archived` of an archive range (each voter's `archive_keys`, written as it applies
    //    one), and every committed snapshot, each in two site buckets with its digest, read from the buckets directly
    //    and through the product's own reader (b030 `verify`: SHA-256, contiguous indexes, `prev` chain).
    const keysBy = await Promise.all([0, 1, 2].map(archiveKeys));
    const l = await leader();
    const committed = keysBy[l];
    const sameKeys = keysBy.every((k) => JSON.stringify(k.map((x) => x.key)) === JSON.stringify(committed.map((x) => x.key)));
    const bk = buckets();
    const copies = (key, digest) => [0, 1, 2].filter((s) => {
      const b = bk[s]?.bytes(key);
      return b && (!digest || createHash("sha256").update(b).digest("hex") === digest);
    });
    const archives = committed.map((a) => ({ from: a.from, to: a.to, key: a.key, sites: copies(a.key, a.key.split("-").at(-1)) }));
    const verified = [];
    for (const a of committed) {
      const v = await member(l, "/bench_seed", { b030: { verify: { key: a.key } } });
      verified.push(v?.ok === true);
    }
    const fold = await member(l, "/fold", {});
    const snaps = ["core", "metadata"].flatMap((t) => (fold?.[t]?.snapshots ?? []).map((x) => ({ tier: t, to: x.to, key: x.key, sites: copies(x.key) })));
    const inline = [0, 1, 2].map((s) => bk[s]?.keys(`inline/${CHAIN}/`).length ?? 0);
    // 4. Truncation: each voter's stored log (b030 `logFirst`, the row a truncation keeps as its base) starts at or past
    //    the restore point, and the committed archive ranges cover 1..logFirst with no gap (no member truncated past a
    //    range with no committed `Archived`). `/status` `base` is reported beside it: a leader's in-memory log base
    //    stays where it was while it leads.
    const sto = await storage();
    let covered = 0, gap = null;
    for (const a of [...committed].sort((x, y) => x.from - y.from)) {
      if (a.from !== covered + 1) { gap = { after: covered, next: a.from }; break; }
      covered = a.to;
    }
    const trunc = sto.map((x) => ({ site: x.site, base: x.base, logFirst: x.logFirst, truncatedTo: x.truncatedTo, archivedTo: x.archivedTo,
      pastTo: x.logFirst >= st.restore.done, covered: x.logFirst <= covered, alarms: x.alarms }));
    const gc = (await member(l, "/read", { q: { ranges: true } }))?.value?.gc;
    const runs = gc?.runs ?? [];
    const v = {
      to: st.restore.done, t0Index: st.t0.index, entry: st.restore.entry, applied: sto.map((x) => x.applied),
      refsBefore: st.preRestore.refs, refsAfter: refs, refsOk, want, clone, shardFsck,
      archives: { count: committed.length, coveredTo: covered, gap, sameOnEveryVoter: sameKeys, inTwoBuckets: archives.filter((a) => a.sites.length >= 2).length,
        verified: verified.filter(Boolean).length, short: archives.filter((a) => a.sites.length < 2) },
      snapshots: { count: snaps.length, inTwoBuckets: snaps.filter((x) => x.sites.length >= 2).length, short: snaps.filter((x) => x.sites.length < 2) },
      inlineKeys: inline, truncation: trunc,
      gc: { runs: runs.length, expired: gc?.expired ?? null, windows: gc?.windows },
    };
    v.pass = refsOk && clone.fsck === "ok" && clone.sameSet && clone.missing === 0 && clone.badSha1 === 0 && clone.read === clone.want &&
      clone.heads.feature === want.feature && clone.heads.release === want.release &&
      committed.length > 0 && !gap && sameKeys && v.archives.inTwoBuckets === committed.length && v.archives.verified === committed.length &&
      snaps.length > 0 && v.snapshots.inTwoBuckets === snaps.length && trunc.every((x) => x.pastTo && x.covered);
    st.check = v; save();
    out(v);
    must(v.pass, "check");
  },
};
const order = ["setup", "days", "restore", "check"];
for (const s of STEP === "all" ? order : STEP.split(",")) {
  if (!steps[s]) { console.error(`no step ${s}`); process.exit(2); }
  CUR = s;
  await steps[s]();
}
