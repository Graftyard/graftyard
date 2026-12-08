// BF-63's reset steps on the anchored F276 bed (`anchor.sh`, `BF63.md`), along the product path: the CLI's
// customer-signed `RepoReset` in `Release` (`graftyard admin repo-reset`), then the real `graft-ops` run through the
// front's `/ops` (its scheduled handler) until its log says `Reset { .. }` for the entry; no stand-in for the reset.
// Each step appends one JSON line to <bed>/bf63.jsonl and prints it.
//   node tests/f276bed/bf63.mjs <front> <bed dir> <step>     # step: t0 | reset-below | check-below | t1 |
//                                                            #       reset-above | check-above | all
// Reads per voter (site 0..2, member `repo:<id>#1#f<s>` through the front's `/m`): `/fold {}` and `/fold {"at": i}`
// (each tier's `applied`, `digest` and digest at i, what `{"q": {"tiers": true}}` answers), `/reset_prep {"entry",
// "to"}` (`{"ready": {"digests": [core, metadata]}}` once prepared), and the fold audit (`/bench_seed {"audit"}`), whose
// refold starts at the first snapshot after the newest reset.
import { execFileSync } from "node:child_process";
import { appendFileSync, readFileSync, writeFileSync, existsSync, statSync, openSync, readSync, closeSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const [F, B, STEP = "all"] = process.argv.slice(2);
const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const seed = JSON.parse(readFileSync(`${B}/seed.json`, "utf8"));
const CHAIN = `repo:${seed.id}`;
const STATE = `${B}/bf63.state.json`;
const st = existsSync(STATE) ? JSON.parse(readFileSync(STATE, "utf8")) : {};
const save = () => writeFileSync(STATE, JSON.stringify(st, null, 1));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const secretRe = new RegExp(seed.token.replace(/[^A-Za-z0-9]/g, ""), "g");
const out = (v) => {
  const line = JSON.stringify({ at: new Date().toISOString(), ...v }).replace(secretRe, "<pat>");
  appendFileSync(`${B}/bf63.jsonl`, line + "\n");
  console.log(line);
};

async function raw(s, path, body, chain, name) {
  const r = await fetch(`${F}/m?site=${s}&chain=${encodeURIComponent(chain)}&path=${path}${name ? `&name=${encodeURIComponent(name)}` : ""}`,
    { method: body === undefined ? "GET" : "POST", body: body === undefined ? undefined : JSON.stringify(body), signal: AbortSignal.timeout(120_000) });
  const t = await r.text();
  try { return JSON.parse(t); } catch { return { status: r.status, text: t.slice(0, 300) }; }
}
// Each site's current voter of the repository, from the newest committed config any first-generation member reports
// (its near check may have placed one again, `repo:<r>#3#f2`), as tests/m7/wp4/lib.mjs's `voters`.
async function voters() {
  const sts = await Promise.all([0, 1, 2].map((s) => raw(s, "/status", undefined, CHAIN)));
  const newest = sts.filter((v) => v?.config?.config?.normal?.voters).sort((a, b) => b.config.index - a.config.index)[0];
  return Object.fromEntries((newest?.config.config.normal.voters ?? []).map((v) => [v.site, v.do_name]));
}
const names = await voters();
const member = (s, path, body, chain = CHAIN) => raw(s, path, body, chain, chain === CHAIN ? names[s] : undefined);
async function api(method, path, body) {
  const r = await fetch(`${F}/api/v3/repos/${seed.login}/${seed.repo}${path}`, {
    method, headers: { authorization: `token ${seed.token}`, accept: "application/vnd.github+json", "user-agent": "f276bed-bf63",
      ...(body ? { "content-type": "application/json" } : {}) }, body: body && JSON.stringify(body) });
  const t = await r.text();
  let b; try { b = t ? JSON.parse(t) : null; } catch { b = t.slice(0, 200); }
  return { status: r.status, body: b };
}
const must = (ok, what) => { if (!ok) { out({ step: STEP, fail: what }); process.exit(1); } };
const tiers = (at) => Promise.all([0, 1, 2].map((s) => member(s, "/fold", at ? { at } : {})));
const short = (t) => t.map((v, s) => ({ site: s, core: [v.core?.applied, v.core?.digest?.slice(0, 16), v.core?.at?.slice(0, 16)],
  metadata: [v.metadata?.applied, v.metadata?.digest?.slice(0, 16), v.metadata?.at?.slice(0, 16), v.metadata?.loaded] }));
// Each voter's applied index caught up to the newest one any voter reports.
async function settled() {
  for (let i = 0; i < 60; i++) {
    const t = await tiers();
    const a = t.map((v) => v.core?.applied);
    if (a.every((x) => x === a[0]) && t.every((v) => v.metadata?.applied === a[0] && v.metadata?.loaded)) return t;
    await sleep(1000);
  }
  return tiers();
}
// The `Release` group's committed count: the number a `RepoReset` committed now carries (`ReleaseFold::count`).
const releaseCount = async () => (await member(0, "/view", { from: 1_000_000 }, "release")).count;
// One graft-ops run, and its log lines from dev.log since the last read.
let logAt = existsSync(`${B}/dev.log`) ? statSync(`${B}/dev.log`).size : 0;
function newLog() {
  const size = statSync(`${B}/dev.log`).size;
  if (size <= logAt) return [];
  const fd = openSync(`${B}/dev.log`, "r"), buf = Buffer.alloc(size - logAt);
  readSync(fd, buf, 0, buf.length, logAt); closeSync(fd); logAt = size;
  return buf.toString("utf8").split("\n").filter((l) => l.includes("graft-ops") || l.includes("reset ")).map((l) => l.slice(0, 400));
}
async function opsRun() {
  newLog();
  const r = await fetch(`${F}/ops?cron=${encodeURIComponent("*/5 * * * *")}`).then((x) => x.json());
  await sleep(500);
  return { outcome: r.outcome, log: newLog() };
}

// Writes: a comment on the issue and a new issue (its number from the core tier's counter), so a reset has core and
// metadata rows to undo. No title edit: on a repository past the edge's tier-read budget a `PATCH` reads the whole
// tiers and answers 503 (F310), already at 5 MB of seed rows.
async function writes(tag) {
  const c = await api("POST", `/issues/${st.issue}/comments`, { body: `comment ${tag}` });
  const o = await api("POST", "/issues", { title: `issue ${tag}`, body: "b" });
  must(c.status === 201 && o.status === 201, `writes ${tag}: ${c.status} ${o.status} ${JSON.stringify(o.body).slice(0, 200)}`);
  return { comment: c.body.id, issue: o.body.number };
}
// A time between two entries: the writes above have committed and the next ones commit after it.
async function mark() { await sleep(1500); const t = Date.now(); await sleep(1500); return t; }

// One reset along the product path: the CLI commits the `RepoReset`, then graft-ops runs until its log reports the
// entry done. Between runs every voter's `/reset_prep` is read, and its ready digests kept, before the `To` swaps
// them in (after it, the member drops its prepared tables and answers `not started`).
async function reset(name, to) {
  // GC's `Start` at or before `to`, or the leader refuses `NoLog`, which pages: checked before anything is posted.
  const start = (await member(0, "/read", { q: { blobsNamed: [] } }))?.value?.startedAt;
  out({ step: name, gcStart: start, to });
  must(start && start.at <= to, `GC's Start (${JSON.stringify(start)}) is not at or before ${to}: the reset would refuse NoLog`);
  const before = await releaseCount();
  const cli = execFileSync("cargo", ["run", "-q", "-p", "graftyard", "--", "--config", `${B}/k/install.toml`, "admin", "repo-reset",
    `${seed.login}/${seed.repo}`, "--to", String(to), "--reason", `bf63 ${name}`, "--key", `${B}/k/customer.key`, "--edge", F,
    "--token-file", `${B}/pat`], { cwd: root, encoding: "utf8" }).trim();
  const entry = await releaseCount();
  out({ step: name, cli, entry, release: [before, entry] });
  must(/"status":\s*201/.test(cli) && entry === before + 1, "the RepoReset did not commit");
  const runs = [];
  let prep = [], done = null;
  for (let i = 0; i < 40 && done === null; i++) {
    const r = await opsRun();
    runs.push(r);
    const line = r.log.find((l) => l.includes(`Reset { entry: ${entry},`));
    const m = line?.match(/to: Index\((\d+)\)/);
    if (m) { done = Number(m[1]); break; }
    const pre = r.log.find((l) => l.includes(`RepoReset ${entry} on`));
    const to = Number(pre?.match(/preparing (\d+)/)?.[1] ?? st.to?.[name] ?? NaN);
    if (!Number.isNaN(to)) {
      st.to = { ...st.to, [name]: to }; save();
      // Every voter ready before the next run, so the `To` names a quorum and the third prepares too.
      for (let k = 0; k < 120; k++) {
        prep = await Promise.all([0, 1, 2].map((s) => member(s, "/reset_prep", { entry, to })));
        if (prep.every((p) => p.ready)) break;
        await sleep(1000);
      }
    }
    out({ step: name, run: i, outcome: r.outcome, log: r.log, resetPrep: prep });
  }
  must(done !== null, `graft-ops never reported RepoReset ${entry} done`);
  const digests = prep.map((p) => p.ready?.digests);
  const equal = digests.every((d) => d && JSON.stringify(d) === JSON.stringify(digests[0]));
  out({ step: name, entry, to: st.to[name], done, prepared: digests, preparedEqual: equal });
  must(equal, "the voters' prepared digests differ");
  return { entry, to: st.to[name], done, digests: digests[0] };
}

// A leader, by the home voter's `/campaign` (the election `graftyard_lookup` starts on a client call), when none
// leads: a voter restored while the group was quiet comes back a follower with no alarm armed, and a group with no
// leader writes no post-reset snapshot, for which every refold waits (seen in this bed's second run).
async function lead() {
  for (let i = 0; i < 30; i++) {
    const sts = await Promise.all([0, 1, 2].map((s) => member(s, "/status")));
    if (sts.some((v) => v?.role === "leader")) return sts.findIndex((v) => v.role === "leader");
    await member(0, "/campaign", {});
    await sleep(1000);
  }
  return -1;
}

// The fold audit's refold on the leader, once its post-reset snapshot is in: its report at or past `index`.
async function audit(index) {
  const leader = await lead();
  for (let i = 0; i < 90; i++) {
    const f = await member(Math.max(leader, 0), "/fold", {});
    if ([f.core, f.metadata].every((t) => t?.snapshots?.some((s) => s.to >= index))) break;
    await sleep(2000);
  }
  for (let i = 0; i < 90; i++) {
    const r = await member(0, "/bench_seed", { audit: CHAIN, force: true });
    const c = r.chains?.find((x) => x.chain === CHAIN);
    if (c?.index >= index && c.tiers?.length === 2) return c;
    await sleep(2000);
  }
  return { timeout: true };
}

async function check(name, r) {
  const t = await settled();
  const one = (k) => new Set(t.map((v) => v[k]?.digest)).size === 1;
  const kept = await api("GET", `/issues/comments/${st.kept[name].comment}`);
  const undone = await api("GET", `/issues/comments/${st.undone[name].comment}`);
  const keptIssue = await api("GET", `/issues/${st.kept[name].issue}`);
  const undoneIssue = await api("GET", `/issues/${st.undone[name].issue}`);
  const a = await audit(r.done);
  const v = {
    step: name, to: r.to, done: r.done, voters: short(t), coreEqual: one("core"), metadataEqual: one("metadata"),
    appliedPastTo: t.every((x) => x.core.applied >= r.done), keptComment: [kept.status, kept.body?.body],
    undoneComment: undone.status, keptIssue: keptIssue.status, undoneIssue: undoneIssue.status,
    audit: { index: a.index, alarm: a.alarm, tiers: a.tiers, missing: a.missing, timeout: a.timeout, error: a.error },
  };
  v.pass = v.coreEqual && v.metadataEqual && v.appliedPastTo && kept.status === 200 && undone.status === 404 &&
    keptIssue.status === 200 && undoneIssue.status === 404 && a.alarm === false;
  out(v);
  return v.pass;
}

const steps = {
  async t0() {
    // GC's `Start` first: a reset reads each ref's value at `to` from `ref_log`, which starts with it (`NoLog` below).
    const started = async () => (await member(0, "/read", { q: { blobsNamed: [] } }))?.value?.started;
    for (let i = 0; i < 120 && !(await started()); i++) await sleep(1000);
    must(await started(), "GC recorded no Start on the repository (GRAFTYARD_GC and GRAFTYARD_ROLLUP on the sites)");
    // Force a snapshot of each tier after the seed rows, so a prepare at `to` starts from one that holds them
    // (seedrows writes them outside the log).
    const snaps0 = (await member(0, "/fold", {})).metadata?.snapshots?.length ?? 0;
    for (const t of [0, 1]) await member(0, "/bench_seed", { force: t });
    for (let i = 0; i < 60 && ((await member(0, "/fold", {})).metadata?.snapshots?.length ?? 0) <= snaps0; i++) await sleep(1000);
    const o = await api("POST", "/issues", { title: "bf63", body: "b" });
    must(o.status === 201, `open issue: ${o.status} ${JSON.stringify(o.body).slice(0, 200)}`);
    st.issue = o.body.number;
    st.kept = { "reset-below": await writes("below") };
    st.t = { "reset-below": await mark() };
    st.tiersAt = { "reset-below": short(await settled()) };
    st.undone = { "reset-below": await writes("undone-below") };
    save();
    out({ step: "t0", issue: st.issue, tBelow: st.t["reset-below"], voters: st.tiersAt["reset-below"] });
  },
  async "reset-below"() { st.r = { ...st.r, "reset-below": await reset("reset-below", st.t["reset-below"]) }; save(); },
  async "check-below"() { must(await check("reset-below", st.r["reset-below"]), "check-below"); },
  async t1() {
    st.kept["reset-above"] = await writes("above");
    st.t["reset-above"] = await mark();
    st.tiersAt["reset-above"] = short(await settled());
    st.undone["reset-above"] = await writes("undone-above");
    save();
    out({ step: "t1", tAbove: st.t["reset-above"], voters: st.tiersAt["reset-above"] });
  },
  async "reset-above"() { st.r["reset-above"] = await reset("reset-above", st.t["reset-above"]); save(); },
  async "check-above"() { must(await check("reset-above", st.r["reset-above"]), "check-above"); },
};
const order = ["t0", "reset-below", "check-below", "t1", "reset-above", "check-above"];
for (const s of STEP === "all" ? order : [STEP]) {
  if (!steps[s]) { console.error(`no step ${s}`); process.exit(2); }
  await steps[s]();
}
