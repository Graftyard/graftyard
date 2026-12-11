// BF-87's row on graft-m2b (tests/m7/results/bf87-plan.md): 100 objects that arrive inline on `m2b/bf87`, force-pushed
// away, leave every bucket's `archive/` path after the install's windows, and the vault writes their feed object again
// under `stripped/` a restore window after the install's 410; every fold rebuilds with the same digests. Each phase
// prints JSON lines; state is ~/.graft-bf87/row.json. Tokens are read from files and never printed.
//
//   GRAFT_EDGE=https://graft-m2b-edge.<sub>.workers.dev node tests/m7/wp15/bf87.mjs <phase>
//
//   windows    the GC window hook on repo 65560 (every window 10 min, consumed 5 min, runs every 2 min)
//   started    waits for the chain's GcEvent::Start
//   push       10 pushes of 10 random 2 KiB blobs each on branch `doomed`, each under INLINE_MAX so it rides inline
//   cut        force-pushes `doomed` away
//   watch      one sample: archive and gc reads, the inline keys in each bucket, the entries endpoint for each
//              doomed entry, the export token's view, and whether a doomed blob still fetches
//   fold       the leader's and every member's core and metadata digests at the archive's `to` (`/_bed/identity`)
//   big        3 pushes of 72 MiB random packs on branch `big-$RUN`, each longer to copy than most of a pass's copy share
//   snap       forces a snapshot of both tiers of each SNAP_REPOS repository (default the row's) through the edge's
//              `/_bed/snap_force`, and waits until each tier has one at the chain's index: test-faults shortens the GC
//              windows, not the snapshot cadence (vault6)
//   token      an install export token for the row (graftyard vault token) at ~/.graft-bf87/export.token
//   burst      forces a snapshot of both tiers of each BURST_REPOS repository at once, without waiting for them, so
//              about 30 chains come to owe small snapshots in the same minute (vault12, vault11's 08:31Z burst)
import { execFileSync } from "node:child_process";
import { createHash, randomBytes } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";

const EDGE = process.env.GRAFT_EDGE;
const [phase] = process.argv.slice(2);
if (!EDGE || !phase) throw new Error("usage: GRAFT_EDGE=.. node bf87.mjs <phase>");
// RUN=bf87v (the vault rerun) keeps its own state; NAME names the row repository (bf87b on the rerun).
const HOME = `${process.env.HOME}/.graft-${process.env.RUN ?? "bf87"}`;
const M = `${process.env.HOME}/.graft-m2b`;
const BED = readFileSync(`${M}/bed.token`, "utf8").trim();
const OWNER_TOKEN = readFileSync(`${M}/tokens.txt`, "utf8").split("\n")[0].split(" ")[0];
const REPO = Number(process.env.ROW_REPO ?? 65560), OWNER = process.env.OWNER ?? "m2b", NAME = process.env.NAME ?? "bf87";
const CHAIN = `repo:${REPO}`;
const WIN = Number(process.env.BF87_WIN_MS ?? 600_000);
// Row 9 (tests/m7/results/bf87-vault-9-plan.md): runs every 30 minutes and a 30-minute cruft keep, so a GC run's live
// pack outlives a round of the vault's turns; ref_log and consumed keeps stay at WIN and WIN / 2.
const EVERY = Number(process.env.BF87_EVERY_MS ?? 120_000), CRUFT = Number(process.env.BF87_CRUFT_MS ?? WIN);
mkdirSync(HOME, { recursive: true, mode: 0o700 });
const statePath = `${HOME}/row.json`;
const state = existsSync(statePath) ? JSON.parse(readFileSync(statePath, "utf8")) : {};
const save = () => writeFileSync(statePath, JSON.stringify(state, null, 2));
const out = (o) => console.log(JSON.stringify({ at: new Date().toISOString(), phase, ...o }));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function bed(path, body, method = body === undefined ? "GET" : "POST") {
  const r = await fetch(`${EDGE}${path}`, {
    method, headers: { "x-bed-token": BED, "content-type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body), signal: AbortSignal.timeout(180_000),
  });
  const t = await r.text();
  try { return { status: r.status, json: JSON.parse(t) }; } catch { return { status: r.status, text: t.slice(0, 400) }; }
}
const remote = () => {
  const u = new URL(`${EDGE}/${OWNER}/${NAME}.git`);
  u.username = "x"; u.password = OWNER_TOKEN;
  return u.toString();
};
// A connection that never opened sent nothing, so it is retried, up to 3 times, 30 s apart: vault12's first start ended
// when one push's connect to the edge timed out after 300 s. Any other failure is thrown at once.
const git = (dir, ...a) => {
  for (let n = 0; ; n++) {
    try {
      return execFileSync("git", ["-C", dir, ...a], { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"], maxBuffer: 1 << 28, timeout: 600_000 });
    } catch (e) {
      if (n === 3 || !/unable to access .*(Connection timed out|Could not resolve|Failed to connect)/.test(String(e.stderr ?? ""))) throw e;
      console.error(JSON.stringify({ at: new Date().toISOString(), retry: a[0], n, err: String(e.stderr).split("\n")[0] }));
      execFileSync("sleep", ["30"]);
    }
  }
};
const ranges = async () => (await bed("/_bed/identity", { chain: CHAIN, read: { ranges: true } })).json?.value ?? null;
async function until(what, f, every = 15_000, wall = 1_800_000) {
  const t0 = Date.now();
  for (;;) {
    const v = await f();
    if (v) return v;
    if (Date.now() - t0 > wall) throw new Error(`${phase}: no ${what} within ${wall / 1000} s`);
    await sleep(every);
  }
}
// The leader's stored log, every page (`/_bed/log`): index, `at` and the packs each entry names.
async function log() {
  const all = [];
  for (let from = 1; ;) {
    const r = await bed(`/_bed/log?repo=${REPO}&from=${from}`);
    if (r.status !== 200 || !Array.isArray(r.json)) throw new Error(`/_bed/log ${r.status} ${r.text}`);
    if (!r.json.length) return all;
    all.push(...r.json);
    from = r.json.at(-1).index + 1;
  }
}
// R2 listing of a prefix in each content bucket, through the install account's token.
async function listed(prefix) {
  const res = {};
  for (const b of ["a", "b", "c"]) {
    const u = `https://api.cloudflare.com/client/v4/accounts/${process.env.CLOUDFLARE_ACCOUNT_ID}/r2/buckets/graft-m2b-site-${b}-packs/objects?prefix=${encodeURIComponent(prefix)}&per_page=1000`;
    const r = await fetch(u, { headers: { authorization: `Bearer ${process.env.CLOUDFLARE_API_TOKEN}` } }).then((r) => r.json());
    res[b] = (r.result ?? []).map((o) => o.key);
  }
  return res;
}
async function entry(i) {
  const tok = existsSync(`${HOME}/export.token`) ? readFileSync(`${HOME}/export.token`, "utf8").trim() : null;
  if (!tok) return { status: "no token" };
  const r = await fetch(`${EDGE}/api/graftyard/v1/export/chains/${CHAIN}/entries?from=${i}&limit=1`, { headers: { authorization: `Bearer ${tok}` }, signal: AbortSignal.timeout(60_000) });
  const body = Buffer.from(await r.arrayBuffer());
  // The first 200 body's sha256 is kept; every later 200 must match it (the stored row byte for byte).
  const sha = r.status === 200 ? createHash("sha256").update(body).digest("hex") : undefined;
  if (sha) (state.entrySha ??= {})[i] ??= sha;
  return { status: r.status, bytes: body.length, same: sha ? sha === state.entrySha[i] : undefined,
    gone: r.status === 410 ? body.toString().slice(0, 200) : undefined };
}

const phases = {
  async windows() {
    const w = { cruft_keep_ms: CRUFT, ref_log_keep_ms: WIN, consumed_keep_ms: Math.round(WIN / 2), every_ms: EVERY };
    const r = await bed(`/_bed/gc_windows?repo=${REPO}`, w);
    state.windows = { ...w, set: Date.now() };
    save();
    out({ windows: w, status: r.status, answer: r.json ?? r.text });
    if (r.status !== 200) process.exit(1);
  },

  async started() {
    const v = await until("gc_start", async () => {
      const r = await bed("/_bed/identity", { chain: CHAIN, read: { gcRoots: true } });
      return r.json?.value?.start ? r.json.value : null;
    }, 15_000, 900_000);
    state.start = v.start;
    save();
    out({ start: v.start });
  },

  // The rerun's seed (bf87-vault-rerun-plan.md): three one-file pushes on `main`, before the feed is on.
  async seed() {
    const dir = `${HOME}/work`;
    rmSync(dir, { recursive: true, force: true });
    mkdirSync(dir, { recursive: true });
    execFileSync("git", ["init", "-q", "-b", "main", dir]);
    git(dir, "config", "user.email", "bf87@m2b.example"); git(dir, "config", "user.name", "bf87");
    // A reused row repository (vault5's m2b/bf87d) already has `main`: the seed builds on it. Right after a site day
    // the fetch can fail while members restart (vault6's first start): it is retried, and only a repository with no
    // `main` starts a new history.
    for (let n = 0; ; n++) {
      try { git(dir, "fetch", "-q", remote(), "main"); git(dir, "reset", "-q", "--hard", "FETCH_HEAD"); break; } catch (e) {
        const heads = (() => { try { return git(dir, "ls-remote", "--heads", remote(), "main"); } catch { return null; } })();
        if (heads === "") break;
        if (n === 20) throw new Error(`seed: cannot fetch the existing main: ${String(e.stderr ?? e.message).split("\n")[0]}`);
        await sleep(15_000);
      }
    }
    for (let n = 0; n < 3; n++) {
      writeFileSync(`${dir}/SEED`, `${n} ${new Date().toISOString()}\n`);
      git(dir, "add", "SEED"); git(dir, "commit", "-qm", `seed ${n}`);
      git(dir, "push", "-q", remote(), "main");
    }
    // vault12 (F355): a fresh clone must see `main` at the last push, or the seed fails and the row ends before the
    // vault. bf87g refused its fetch with a pack no bucket held; bf87h advertised no refs after its seed.
    const want = git(dir, "rev-parse", "HEAD").trim();
    const fresh = `${HOME}/fresh`;
    for (let n = 0; ; n++) {
      rmSync(fresh, { recursive: true, force: true });
      try {
        execFileSync("git", ["clone", "-q", "--branch", "main", remote(), fresh], { stdio: ["ignore", "pipe", "pipe"], timeout: 600_000 });
        const got = git(fresh, "rev-parse", "HEAD").trim();
        if (got === want) break;
        throw new Error(`main at ${got}, not ${want}`);
      } catch (e) {
        if (n === 5) throw new Error(`seed: ${OWNER}/${NAME} is not fetchable after the seed: ${String(e.stderr ?? e.message).split("\n")[0]}`);
        await sleep(15_000);
      }
    }
    rmSync(fresh, { recursive: true, force: true });
    out({ seeded: 3, fetched: want });
  },

  // Whether the chain's first stored index is past its GcEvent::Start, so the feed's first object for it starts past
  // Start (F241's condition). Exits 1 while it is not.
  async past() {
    const r = await ranges();
    const start = state.start?.index;
    out({ first: r?.first, start, archived: r?.archived && { from: r.archived.from, to: r.archived.to } });
    if (!(start && r?.first > start)) process.exit(1);
  },

  async push() {
    const dir = `${HOME}/work`;
    rmSync(dir, { recursive: true, force: true });
    mkdirSync(dir, { recursive: true });
    execFileSync("git", ["init", "-q", "-b", "main", dir]);
    git(dir, "config", "user.email", "bf87@m2b.example"); git(dir, "config", "user.name", "bf87");
    try { git(dir, "fetch", "-q", remote(), "main"); git(dir, "reset", "-q", "--hard", "FETCH_HEAD"); }
    catch { writeFileSync(`${dir}/README`, "BF-87\n"); git(dir, "add", "README"); git(dir, "commit", "-qm", "main"); git(dir, "push", "-q", remote(), "main"); }
    git(dir, "checkout", "-q", "-B", "doomed");
    const doomed = [];
    const pushes = [];
    // Ten pushes of ten 2 KiB random blobs (about 21 KB packed each): every one under INLINE_MAX, so inline.
    for (let p = 0; p < 10; p++) {
      mkdirSync(`${dir}/d${p}`, { recursive: true });
      for (let i = 0; i < 10; i++) writeFileSync(`${dir}/d${p}/${i}`, randomBytes(2048));
      git(dir, "add", `d${p}`); git(dir, "commit", "-qm", `doomed ${p}`);
      const t0 = Date.now();
      git(dir, "push", "-q", remote(), "doomed");
      pushes.push({ p, ms: Date.now() - t0 });
    }
    const tip = git(dir, "rev-parse", "HEAD").trim();
    for (const l of git(dir, "rev-list", "--objects", tip, "--not", "main").trim().split("\n")) doomed.push(l.split(" ")[0]);
    const blobs = git(dir, "ls-tree", "-r", "--object-only", "HEAD").trim().split("\n").filter((o) => !doomed.includes(o) ? false : true);
    // The entries that carry each push's pack, and their kinds, from the leader's log.
    const entries = (await log()).filter((e) => (e.packs ?? []).length).map((e) => ({ index: e.index, packs: e.packs.map((p) => (p.inline ? `inline ${Buffer.from(p.inline, "base64").length} B` : "stored")) }));
    state.push = { tip, doomed, blobs: blobs.length, sample: blobs.slice(0, 3), at: Date.now(), entries };
    save();
    out({ pushes, tip, doomed_objects: doomed.length, blobs: blobs.length, entries });
  },

  // The third rerun's large packs (clause 3, the lead's GO of 2026-12-09): BIG pushes (default 3) of BIG_MIB (default
  // 72) MiB of random bytes each on branch `big`. The edge's 80,000,000-byte cap bounds one pack, so each is about 8 to
  // 10 s of vault copy at bf87w's 7.6 to 10 MB/s, and a pass that reaches one with less of its copy share left
  // suspends it.
  // The branch is the run's own: a reused row repository already has an earlier run's, which refused vault6's pushes as
  // not fast-forwards.
  async big() {
    const dir = `${HOME}/big`;
    const branch = `big-${process.env.RUN ?? "bf87"}`;
    rmSync(dir, { recursive: true, force: true });
    mkdirSync(dir, { recursive: true });
    execFileSync("git", ["init", "-q", "-b", branch, dir]);
    git(dir, "config", "user.email", "bf87@m2b.example"); git(dir, "config", "user.name", "bf87");
    const pushes = [];
    const mib = Number(process.env.BIG_MIB ?? 72);
    for (let p = 0; p < Number(process.env.BIG ?? 3); p++) {
      for (let i = 0; i < mib; i++) writeFileSync(`${dir}/b${p}-${i}`, randomBytes(1 << 20));
      git(dir, "add", "."); git(dir, "commit", "-qm", `big ${p}`);
      const t0 = Date.now();
      git(dir, "push", "-q", remote(), branch);
      pushes.push({ p, ms: Date.now() - t0 });
    }
    rmSync(dir, { recursive: true, force: true });
    const entries = (await log()).filter((e) => (e.packs ?? []).some((k) => !k.inline)).map((e) => e.index);
    state.big = { at: Date.now(), entries };
    save();
    out({ pushes, mib, entries });
  },

  // A snapshot of both tiers of each repository past its last inline write (vault7, the lead's ruling of 2026-12-10).
  // On product timing the next day's entry makes one due long before the vault strips (`graftyard_fold::snapshot_due`);
  // here the GC windows are minutes and the cadence is not, so the row forces one through the product's job, whose
  // `Archived` commits through `/snapshot_commit` and reaches the vault from the log as any other. Run after the row's
  // last push: a snapshot at the chain's index then is past every entry a later collect can strip.
  async snap() {
    const repos = (process.env.SNAP_REPOS ?? String(REPO)).split(",").map(Number);
    const all = [];
    for (const r of repos) {
      const chain = `repo:${r}`;
      const tiers = async () => (await bed("/_bed/identity", { chain, read: { tiers: true } })).json?.value ?? null;
      const target = (await tiers())?.core?.applied;
      if (!target) throw new Error(`snap: ${chain} answered no tiers`);
      const past = (t) => (t?.snapshots ?? []).some((x) => x.to >= target);
      const forced = {};
      for (const tier of [0, 1]) {
        const f = await bed(`/_bed/snap_force?repo=${r}&tier=${tier}`);
        forced[tier] = f.json ?? f.text ?? f.status;
      }
      const t = await until(`${chain}'s snapshots at ${target}`, async () => {
        const v = await tiers();
        return past(v?.core) && past(v?.metadata) ? v : null;
      }, 15_000, 1_200_000);
      const one = { repo: r, target, forced, core: t.core.snapshots.map((x) => x.to), metadata: t.metadata.snapshots.map((x) => x.to) };
      (state.snaps ??= []).push({ ...one, at: Date.now() });
      all.push(one);
    }
    save();
    out({ snaps: all });
  },

  // vault12: vault11's second burst on purpose. Each repository's two forced jobs commit their `Archived` within a
  // minute or two, so the vault comes to owe them all at once, as the backfill made it on vault11 at 08:31Z.
  async burst() {
    // Each answer is logged; the first that is not 2xx stops the burst (not the row), so a broken path forces nothing
    // more on the install.
    const repos = (process.env.BURST_REPOS ?? "").split(",").filter(Boolean).map(Number);
    const forced = {};
    let stopped = null;
    for (const r of repos) {
      for (const tier of [0, 1]) {
        let f;
        try { f = await bed(`/_bed/snap_force?repo=${r}&tier=${tier}`); } catch (e) { f = { status: 0, text: String(e.message) }; }
        forced[`${r}/${tier}`] = f.status;
        out({ force: `${r}/${tier}`, status: f.status, answer: f.json ?? f.text });
        if (f.status < 200 || f.status > 299) { stopped = `${r}/${tier}`; break; }
      }
      if (stopped) break;
    }
    (state.bursts ??= []).push({ at: Date.now(), repos, forced, stopped });
    save();
    out({ burst: Object.entries(forced).filter(([, s]) => s >= 200 && s <= 299).length / 2, forced, stopped });
  },

  // One small commit on `main`: the archive's clock is the newest applied entry's `at` (`log_archive::View::now`),
  // so the doomed entries archive only once an entry lands a cruft keep after them.
  async tick() {
    const dir = `${HOME}/work`;
    git(dir, "checkout", "-q", "main");
    try { git(dir, "pull", "-q", "--ff-only", remote(), "main"); } catch {}
    writeFileSync(`${dir}/TICK`, `${new Date().toISOString()}\n`);
    git(dir, "add", "TICK"); git(dir, "commit", "-qm", "tick");
    git(dir, "push", "-q", remote(), "main");
    try { git(dir, "checkout", "-q", "doomed"); } catch {}
    (state.ticks ??= []).push(Date.now());
    save();
    out({ tick: state.ticks.length });
  },

  async cut() {
    const dir = `${HOME}/work`;
    const t0 = Date.now();
    git(dir, "push", "-q", remote(), ":doomed");
    state.cut = { at: t0 };
    save();
    out({ ms: Date.now() - t0 });
  },

  async token() {
    execFileSync(`${process.cwd()}/target/release/graftyard`, ["--config", `${M}/install.toml`, "vault", "token", "--key", `${M}/customer.key`,
      "--scope", "install", "--holder", "bf87-row", "--days", "1", "--out", `${HOME}/export.token`], { stdio: ["ignore", "ignore", "pipe"] });
    out({ token: "written" });
  },

  async watch() {
    const r = await ranges();
    const inline = await listed(`inline/${CHAIN}/`);
    const arch = await listed(`archive/${CHAIN}/`);
    const idx = [...new Set(Object.values(inline).flat().map((k) => Number(k.split("/").at(-1).split("-")[0])))].sort((a, b) => a - b);
    const want = (state.push?.entries ?? []).map((e) => e.index);
    const probes = {};
    for (const i of want) probes[i] = await entry(i);
    let fetchable = null;
    if (state.push?.sample?.length) {
      const dir = `${HOME}/probe`;
      rmSync(dir, { recursive: true, force: true });
      execFileSync("git", ["init", "-q", dir]);
      try { git(dir, "fetch", "-q", "--depth=1", remote(), state.push.sample[0]); fetchable = true; }
      catch (e) { fetchable = String(e.stderr ?? e).split("\n").find((l) => /fatal|error/.test(l))?.slice(0, 120) ?? false; }
    }
    out({
      since_cut_s: state.cut ? Math.round((Date.now() - state.cut.at) / 1000) : null,
      archived: r?.archived && { from: r.archived.from, to: r.archived.to, key: r.archived.key }, first: r?.first,
      gc: r?.gc && { runs: (r.gc.runs ?? []).map((x) => ({ i: x.index, at: new Date(x.at).toISOString().slice(11, 19), covered: x.covered })), archived: r.gc.archived },
      inline_keys: Object.fromEntries(Object.entries(inline).map(([b, ks]) => [b, ks.length])), inline_indexes: idx,
      archive_objects: Object.fromEntries(Object.entries(arch).map(([b, ks]) => [b, ks.length])),
      entries: probes, fetchable,
    });
    save();
  },

  // The leader's core and metadata digests now and at the archive's `to` (`{"tiers": true, "at": to}`), kept per
  // sample in state, so a later sample after the GC runs and the sweep shows whether either moved.
  async fold() {
    const r = await ranges();
    const to = r?.archived?.to ?? null;
    const t = (await bed("/_bed/identity", { chain: CHAIN, read: to ? { tiers: true, at: to } : { tiers: true } })).json?.value;
    const pick = (x) => x && { applied: x.applied, digest: x.digest, at: x.at, snapshots: (x.snapshots ?? []).map((s) => s.to) };
    const s = { t: Date.now(), to, first: r?.first, core: pick(t?.core), metadata: pick(t?.metadata) };
    (state.folds ??= []).push(s);
    save();
    const base = state.folds.find((f) => f.to === to && f.core?.at);
    out({ ...s, same_at_to_as_first_sample: base ? base.core.at === s.core?.at && base.metadata?.at === s.metadata?.at : null });
  },
};

if (!phases[phase]) throw new Error(`phase: ${Object.keys(phases).join(" ")}`);
await phases[phase]();
