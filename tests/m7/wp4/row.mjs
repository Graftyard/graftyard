// BF-62 (plus BF-9's split half and LF-17's hosted line) as a scaled split on graft-m7w4 (`tests/m7/results/
// m7-wp4-bf62.md`; the lead's GO, 2026-12-03): the seeded repository m7w/bf62 (about 420 MB on each member, below
// `CHILD_GROUP_AT`) is split with `splitAt` just under its size, under mixed load, on a site day with
// `GRAFTYARD_SPLIT_KEEP=1` and 32.54 in the edge's `FORMATS_ENABLED`. Lines, each appended to <row>/bf62.jsonl:
//
//   before  100 seeded comment bodies read by key through the parent's leader (`/read {"rows":{"keys"}}`); a feed
//           cursor opened (`/activity`); the hook sink's count; the insights clusters (labels on the agent PRs and
//           `/overlaps`); SQLITE_FULL counts
//   split   `splitAt` (min dbBytes - 1 MB) on every member, then `force` on the leader; then the seed gate (the seed
//           at or after `MetaSplit` within SEED_MAX_MIN, else exit 4 with no load); then until the slim pass is
//           done: mixed load at RATE commands/s (comments on seeded issues, 100 issues opened each with a comment
//           right after, PR opens on new branches, merges of them, releases with tags), every request's status
//           counted (a 503 on a metadata write fails the row), the split state every 10 s, and the spend every
//           5 min (the load stops at STOP_LOAD dollars, default 9, and the row records a partial). Run 8b:
//           LOAD_UNTIL=dropped stops the load LOAD_AFTER_MIN (5) after `MetaDropped` instead of at the slim's end
//   after   the 100 bodies again (equal), the feed cursor continued (no 410), the sink's deliveries (each opened
//           issue's comment after its open), the clusters again (unchanged), SQLITE_FULL, and LF-17's line: a new
//           head on a pre-seed agent ref after the slim, with its overlap check run and verdict; and `metaHalf`, the
//           stand-in for BF-62's `MetaHalf` line under G12's reading (the split as built has no halves: a slimmed field
//           must read the same from the child as before the split): the same 100 rows read straight from the child
//           `repo-meta:<id>` (`{"rows":{"child"}}`), each equal to its `before` bytes, none missing, none twice, and
//           how long this line waited for the child to answer all 100 (at most 60 s). LOAD_ONLY=1 (run 8b, the slim
//           not ended) skips `metaHalf`, LF-17's push and the move
//   idle    the stored feed ring across an idle eviction (`feed-ring-stored`): no load for IDLE_MIN (30) minutes; every
//           IDLE_EVERY (6) minutes each voter's `/status` (role, leader, ledTerm, boot, its ring's floor, through), one
//           poll of the `before` cursor (`?cursor=<before>&wait=0`). Passes when every poll answers 200 and some voter
//           came back on a new boot with its ring's floor and through as `after` left them; a 410 after a new boot fails
//           the fix. Who leads at each read is F302's leaderless spell, recorded either way
//   write   the first write after the idle window (`named-stored`): WRITE_GAP_S (300) seconds with no request, then one
//           `POST issues/{n}/comments`, timed (passes at 201 in under 2 s), then the voters' roles and how long until
//           the group had a leader (F302's leaderless spell), and each voter's resume split from its trace (`split`;
//           raw rows in write-trace.json)
//
//   node tests/m7/wp4/row.mjs <before|split|after|idle|write>
import { execFileSync } from "node:child_process";
import { appendFileSync, existsSync, readFileSync, unlinkSync, writeFileSync } from "node:fs";
import { EDGE, PREFIX, ROW, W, api, leaderOf, log, row, seed, sleep, statuses, voter } from "./lib.mjs";

const [line] = process.argv.slice(2);
// What this process dials first (run7.sh's NODE_OPTIONS, `ipv4first`): graft-m7full3's `before` died on IPv6.
console.log(JSON.stringify({ line, nodeOptions: process.env.NODE_OPTIONS ?? null, execArgv: process.execArgv,
  dnsOrder: (await import("node:dns")).getDefaultResultOrder() }));
const C = `repo:${seed.repo}`, R = seed.name, V3 = `/api/v3/repos/${R}`, V1 = `/api/graftyard/v1/repos/${R}`;
const OUT = `${ROW}/bf62.jsonl`;
const SINK = process.env.SINK;
const RATE = Number(process.env.RATE ?? 300);
const STOP_LOAD = Number(process.env.STOP_LOAD ?? 9);
const MAX_MIN = Number(process.env.MAX_MIN ?? 180);
const SAMPLE = 100;
const seeded = JSON.parse(readFileSync(`${ROW}/seedrows.json`, "utf8"));
const keys = Array.from({ length: SAMPLE }, (_, i) => 2 ** 40 + Math.floor((i * seeded.rows) / SAMPLE));
const ev = (v) => { row(OUT, { line, at: new Date().toISOString(), ...v }); log(JSON.stringify(v).slice(0, 600)); };
const size = async (s) => (await voter(C, s, "/bench_seed", { b030: { size: true } }, 60_000).catch((e) => ({ v: { error: String(e).slice(0, 120) } }))).v;
// The prefix's spend, or null when five reads failed: the load then carries on, and run7.sh's own reads drain the row.
const spend = () => {
  for (let i = 0; i < 5; i++) {
    try {
      const o = execFileSync("python3", ["tests/fanout/acctcost.py", readFileSync(`${W}/start.iso`, "utf8").trim()],
        { env: { ...process.env, PREFIX: `${PREFIX}-` }, encoding: "utf8", timeout: 120_000 });
      return JSON.parse(o.split("\n")[0]).prefix_usd;
    } catch { /* read again */ }
  }
  return null;
};

async function bodies() {
  const q = { q: { rows: { keys: keys.map((k) => ["comment", [{ Int: k }]]) } } };
  for (let i = 0; i < 20; i++) {
    if (i) await sleep(10_000);
    // Each voter in turn: a member answers only while it leads, and on this tier the leader can change within the
    // seconds `leaderOf` takes (F276's rerun), so the first voter that answers is the leader at that moment.
    let v = null;
    for (const s of [0, 1, 2]) {
      v = (await voter(C, s, "/read", q, 120_000).catch((e) => ({ v: { error: String(e) } }))).v;
      if (Array.isArray(v?.value)) break;
    }
    if (Array.isArray(v?.value)) {
      const out = {};
      for (const [, key, cols] of v.value) if (cols) out[key[0].Int] = Buffer.from(cols[0].Blob).toString("base64");
      return out;
    }
  }
  throw new Error("keys read");
}
async function clusters() {
  const out = {};
  for (const [x, a] of Object.entries(seed.agents)) {
    const l = await api("GET", `${V3}/issues/${a.pr}/labels`);
    out[x] = (Array.isArray(l.body) ? l.body.map((y) => y.name) : [`status ${l.status}`]).filter((n) => /^(overlap|agent):/.test(n)).sort();
  }
  const o = await api("GET", `${V1}/overlaps?paths=${encodeURIComponent("src/**")}`);
  out.overlaps = (o.body?.overlaps ?? []).map((r) => ({ ref: r.ref, pr: r.pr, shared: r.shared_paths })).sort((a, b) => a.pr - b.pr);
  return out;
}
// The sampled rows straight from the metadata child, in any order: `{key: base64 or null}` and keys answered twice.
async function childBodies() {
  const q = { q: { rows: { child: keys.map((k) => ["comment", [{ Int: k }]]) } } };
  for (const s of [0, 1, 2]) {
    const v = (await voter(`repo-meta:${seed.repo}`, s, "/read", q, 120_000).catch((e) => ({ v: { error: String(e) } }))).v;
    if (!Array.isArray(v?.value)) continue;
    const out = {}, twice = [];
    for (const [, key, cols] of v.value) {
      const k = key[0].Int;
      if (k in out) twice.push(k);
      out[k] = cols ? Buffer.from(cols[0].Blob).toString("base64") : null;
    }
    return { out, twice, site: s };
  }
  return null;
}
const sqliteFull = async () => (await Promise.all([0, 1, 2].map(size))).map((s) => s.sqliteFull ?? null);
// The hook sink's deliveries, 3 tries 2 s then 4 s apart; null when none answered, with the last error in `sinkErr`.
let sinkErr = null;
async function sinkDump() {
  let err;
  for (let i = 0; i < 3; i++) {
    if (i) await sleep(2000 * 2 ** (i - 1));
    try {
      const r = await fetch(`${SINK}/dump`, { signal: AbortSignal.timeout(30_000) });
      if (r.ok) return await r.json();
      err = `${r.status}`;
    } catch (e) { err = String(e.cause?.code ?? e).slice(0, 120); }
  }
  sinkErr = err;
  return null;
}
// A line that got no sink read at all: one `SINK-MISSING` mark (MARKS, the chain's marks.log) and a log line, so the
// row's check-ins see it and `after` reports its deliveries check as "no baseline", never as a pass.
const sinkMissing = () => {
  log(`SINK-MISSING ${line}: ${sinkErr}`);
  if (process.env.MARKS) appendFileSync(process.env.MARKS, `${new Date().toISOString().replace(/\.\d+Z$/, "Z")} MARK SINK-MISSING: ${line}: ${sinkErr}\n`);
};

if (line === "before") {
  const b = await bodies();
  writeFileSync(`${ROW}/bodies.before.json`, JSON.stringify(b));
  const feed = await api("GET", `${V1}/activity?wait=0`);
  const cl = await clusters();
  const sz0 = (await Promise.all([0, 1, 2].map(size))).map((s) => s.dbBytes);
  const sink0 = await sinkDump();
  if (sink0 === null) sinkMissing();
  writeFileSync(`${ROW}/before.json`, JSON.stringify({ cursor: feed.body?.cursor, clusters: cl, sink: sink0?.length ?? null, dbBytes: sz0 }));
  ev({ bodies: Object.keys(b).length, feed: feed.status, cursor: !!feed.body?.cursor, clusters: cl, sqliteFull: await sqliteFull(),
    sizes: (await Promise.all([0, 1, 2].map(size))).map((s) => ({ dbBytes: s.dbBytes, role: s.role, split: s.split?.state })) });
} else if (line === "split") {
  const sizes = await Promise.all([0, 1, 2].map(size));
  const at = Math.min(...sizes.map((s) => s.dbBytes)) - 1e6;
  for (const s of [0, 1, 2]) ev({ splitAt: s, v: (await voter(C, s, "/bench_seed", { splitAt: at })).v });
  const lead = await leaderOf(C);
  ev({ force: lead, v: (await voter(C, lead, "/bench_seed", { force: 1 })).v, dbBytes: sizes.map((s) => s.dbBytes) });
  // `seed-after-split` gate (the lead's GO for run 8): no load on a split that moves nothing. `MetaSplit` commits after
  // `splitAt`, so its index is above every member's applied index read before it; the seed must be at or after it.
  // No seed within SEED_MAX_MIN (10), or a seed below that index, ends the row before the load (exit 4), and the
  // chain tears down.
  const applied0 = Math.max(...sizes.map((s) => s.applied ?? 0));
  const tSeed = Date.now();
  let gate = null;
  while (Date.now() - tSeed < Number(process.env.SEED_MAX_MIN ?? 10) * 60_000) {
    const l = await leaderOf(C).catch(() => null);
    const st = l === null ? null : (await size(l)).split?.state;
    if (st?.seed) { gate = { at: st.seed[0], key: st.seed[1], lead: l }; break; }
    await sleep(5_000);
  }
  const seedOk = !!gate && gate.at > applied0;
  ev({ seedGate: { seed: gate, applied0, ok: seedOk, waitedS: Math.round((Date.now() - tSeed) / 1000) } });
  if (!seedOk) process.exit(4);
  const t0 = Date.now();
  // The load: one command every 1000/RATE ms, in flight at most IN_FLIGHT, by kind. Merges and releases are rarer.
  const counts = {}, s503 = [], other = {};
  const count = (kind, st, body) => {
    const k = `${kind} ${st}`;
    counts[k] = (counts[k] ?? 0) + 1;
    if (st === 503) s503.push({ kind, at: new Date().toISOString(), msg: String(body?.message ?? body).slice(0, 160) });
    else if (st >= 400 && !other[k]) other[k] = String(body?.message ?? body).slice(0, 160);
  };
  let stop = false, stopped = null, inFlight = 0, opened = 0, branches = 0;
  const IN_FLIGHT = Number(process.env.IN_FLIGHT ?? 64);
  const pairs = [];
  // Through git's ref advertisement: `GET git/ref` reads the whole tiers, 503 on this tier (F275's rerun).
  const cred = `${ROW}/.row-cred.sh`;
  writeFileSync(cred, `#!/bin/sh\n[ "$1" = get ] || exit 0\necho username=x\necho "password=$(cat "${ROW}/m7w.pat")"\n`, { mode: 0o700 });
  const mainSha = execFileSync("git", ["-c", "credential.helper=", "-c", `credential.helper=${cred}`, "ls-remote", `${EDGE}/${R}.git`, "refs/heads/main"],
    { env: { ...process.env, GIT_TERMINAL_PROMPT: "0" }, encoding: "utf8" }).split("\t")[0];
  unlinkSync(cred);
  async function one(i) {
    const r = i % 100;
    if (r < 70) {
      const n = 4 + (i % (seed.issues - 4));
      const c = await api("POST", `${V3}/issues/${n}/comments`, { body: `load comment ${i}` });
      count("comment", c.status, c.body);
    } else if (r < 80 && opened < 100) {
      const k = opened++;
      const o = await api("POST", `${V3}/issues`, { title: `split issue ${k}`, body: `opened under the split ${k}` });
      count("issue", o.status, o.body);
      if (o.status === 201) {
        const c = await api("POST", `${V3}/issues/${o.body.number}/comments`, { body: `first comment on ${o.body.number}` });
        count("comment", c.status, c.body);
        if (c.status === 201) pairs.push({ n: o.body.number, comment: c.body.id });
      }
    } else if (r < 90) {
      const b = `load/b${branches++}`;
      const ref = await api("POST", `${V3}/git/refs`, { ref: `refs/heads/${b}`, sha: mainSha });
      count("ref", ref.status, ref.body);
      const t = await api("POST", `${V3}/git/trees`, { base_tree: mainSha, tree: [{ path: `load/${b.slice(5)}.txt`, mode: "100644", type: "blob", content: `${b}\n` }] });
      const cm = t.status === 201 && await api("POST", `${V3}/git/commits`, { message: b, tree: t.body.sha, parents: [mainSha] });
      const up = cm?.status === 201 && await api("PATCH", `${V3}/git/refs/heads/${b}`, { sha: cm.body.sha });
      count("commit", up?.status ?? t.status, up?.body ?? t.body);
      const p = await api("POST", `${V3}/pulls`, { title: b, head: b, base: "main" });
      count("pr", p.status, p.body);
      if (p.status === 201 && r < 85) {
        const m = await api("PUT", `${V3}/pulls/${p.body.number}/merge`, { merge_method: "squash" });
        count("merge", m.status, m.body);
      }
    } else {
      const rel = await api("POST", `${V3}/releases`, { tag_name: `v0.${i}`, target_commitish: "main", name: `release ${i}` });
      count("release", rel.status, rel.body);
    }
  }
  let last = "", lastSpend = Date.now(), done = false, i = 0, droppedAt = null, slimDone = false;
  const watch = (async () => {
    while (!done) {
      const lead = await leaderOf(C).catch(() => null);
      const v = lead === null ? {} : await size(lead);
      const sp = JSON.stringify({ state: v.split?.state, slim: v.split?.slim && { done: v.split.slim.done, table: v.split.slim.table } });
      if (sp !== last) { ev({ step: v.split, dbBytes: v.dbBytes, lead, sqliteFull: v.sqliteFull, min: +((Date.now() - t0) / 60_000).toFixed(1) }); last = sp; }
      slimDone = v.split?.slim?.done === true;
      done = slimDone;
      // Run 8b: LOAD_UNTIL=dropped ends the load LOAD_AFTER_MIN (5) after the parent's `MetaDropped`, the end of the
      // child's restore, instead of at the slim's end.
      if (process.env.LOAD_UNTIL === "dropped" && v.split?.state?.dropped && droppedAt === null) {
        droppedAt = Date.now(); ev({ dropped: true, min: +((droppedAt - t0) / 60_000).toFixed(1) });
      }
      if (droppedAt !== null && Date.now() - droppedAt >= Number(process.env.LOAD_AFTER_MIN ?? 5) * 60_000) done = true;
      if (Date.now() - lastSpend > 300_000) {
        lastSpend = Date.now();
        const usd = spend();
        ev({ spend: usd, counts, s503: s503.length });
        if (usd !== null && usd >= STOP_LOAD && !stop) { stop = true; stopped = { at: new Date().toISOString(), usd }; ev({ stopLoad: stopped }); }
      }
      if (Date.now() - t0 > MAX_MIN * 60_000) { ev({ timeout: `no slim end in ${MAX_MIN} min` }); break; }
      await sleep(10_000);
    }
    done = true;
  })();
  const step = 1000 / RATE;
  let next = Date.now();
  while (!done && !stop) {
    if (inFlight < IN_FLIGHT) {
      inFlight++;
      one(i++).catch((e) => count("throw", 0, String(e))).finally(() => inFlight--);
    }
    next += step;
    const d = next - Date.now();
    if (d > 0) await sleep(d); else if (d < -2000) next = Date.now();
  }
  while (inFlight > 0) await sleep(200);
  await watch;
  writeFileSync(`${ROW}/pairs.json`, JSON.stringify(pairs));
  const min = (Date.now() - t0) / 60_000;
  ev({ summary: true, min: +min.toFixed(1), sent: i, perSec: +(i / (min * 60)).toFixed(1), counts, s503, other, stopped, pairs: pairs.length, slimDone, droppedAt: droppedAt && new Date(droppedAt).toISOString() });
} else if (line === "after") {
  // The feed follower (`follow`), when one runs: stopped first, so its last poll is before this line's own read, and
  // its summary is this line's `follow`.
  let follow = null;
  if (existsSync(`${ROW}/follow.pid`)) {
    writeFileSync(`${ROW}/follow.stop`, new Date().toISOString());
    for (let t = Date.now(); Date.now() - t < 180_000 && !follow; await sleep(5_000)) {
      follow = readFileSync(OUT, "utf8").trim().split("\n").map((l) => JSON.parse(l)).find((v) => v.line === "follow" && v.summary)?.follow ?? null;
    }
    follow ??= { error: "the follower wrote no summary within 3 minutes" };
  }
  const before = JSON.parse(readFileSync(`${ROW}/before.json`, "utf8"));
  const b0 = JSON.parse(readFileSync(`${ROW}/bodies.before.json`, "utf8"));
  const b1 = await bodies();
  let same = 0;
  for (const [k, v] of Object.entries(b0)) if (b1[k] === v) same++;
  const st = await Promise.all([0, 1, 2].map(size));
  const feed = await api("GET", `${V1}/activity?cursor=${encodeURIComponent(before.cursor)}&wait=0`);
  // A 410 names the oldest cursor its member's ring holds, not the member: each voter's `/status` gives its ring's
  // floor (`feed.floor`) and boots, so the member whose floor is that index served it (the lead, run 5). The cursor is
  // base64url of [1, group u64, index u64].
  // F316: every voter's ring counters, read whether or not the feed answered 410 (`missPolls` is its flip signal).
  const sts = await statuses(C);
  const rings = sts.map((s) => ({ site: s.site, role: s.role, polls: s.feed?.polls ?? null, leaderPolls: s.feed?.leaderPolls ?? null,
    missPolls: s.feed?.missPolls ?? null, floor: s.feed?.floor ?? null, through: s.feed?.through ?? null }));
  let gone = null;
  if (feed.status === 410) {
    const o = feed.body?.oldest_cursor;
    const b = o ? Buffer.from(o.replace(/-/g, "+").replace(/_/g, "/"), "base64") : null;
    const at = (c) => (c ? Buffer.from(c.replace(/-/g, "+").replace(/_/g, "/"), "base64").readBigUInt64BE(9).toString() : null);
    gone = { oldest: b ? b.readBigUInt64BE(9).toString() : null, before: at(before.cursor),
      members: sts.map((s) => ({ site: s.site, role: s.role, boot: s.boot, boots: s.boots, floor: s.feed?.floor ?? null, through: s.feed?.through ?? null })) };
  }
  const loadOnly = process.env.LOAD_ONLY === "1";
  const pairs = existsSync(`${ROW}/pairs.json`) ? JSON.parse(readFileSync(`${ROW}/pairs.json`, "utf8")) : [];
  // Deliveries arrive within seconds; wait until every pair's comment arrived, at most SINK_WAIT_MS (5 min).
  // A sink read that never answered, here or at `before`, leaves the check with no baseline: it reports so, not a pass.
  let dump = null;
  for (let t = Date.now(); Date.now() - t < Number(process.env.SINK_WAIT_MS ?? 300_000); await sleep(10_000)) {
    dump = (await sinkDump()) ?? dump;
    if (dump && pairs.every((p) => dump.some((d) => d.event === "issue_comment" && d.comment === p.comment))) break;
  }
  if (dump === null) sinkMissing();
  const noBaseline = dump === null ? "the sink answered no read in this line" : before.sink == null ? "the sink answered no read at before" : null;
  const order = noBaseline ? [] : pairs.map((p) => {
    const open = dump.find((d) => d.event === "issues" && d.action === "opened" && d.n === p.n);
    const com = dump.find((d) => d.event === "issue_comment" && d.comment === p.comment);
    return { n: p.n, open: open?.seq ?? null, comment: com?.seq ?? null, ok: !!open && !!com && open.seq < com.seq };
  });
  // G12's stand-in for `MetaHalf`: the child serves every sampled row as it read before the split, within 60 s.
  let half = null;
  const t60 = Date.now();
  for (; !loadOnly && Date.now() - t60 < 60_000; await sleep(5_000)) {
    half = await childBodies();
    if (half && Object.keys(b0).every((k) => half.out[k] === b0[k])) break;
  }
  const metaHalf = half && {
    site: half.site, of: Object.keys(b0).length,
    same: Object.keys(b0).filter((k) => half.out[k] === b0[k]).length,
    missing: Object.keys(b0).filter((k) => half.out[k] == null).length,
    differ: Object.keys(b0).filter((k) => half.out[k] != null && half.out[k] !== b0[k]).length,
    twice: half.twice.length, ms: Date.now() - t60,
  };
  const cl = await clusters();
  // LF-17 hosted: a new head on a pre-seed agent ref after the slim; its job plans against the kept `path_set`.
  // Run 8b (LOAD_ONLY=1): the load line's checks only; the slim has not ended, so no metaHalf, LF-17 or move.
  const pushed = loadOnly ? null : JSON.parse(execFileSync("node", ["tests/m7/wp4/push.mjs", EDGE, ROW, "a1", "after-slim"], { encoding: "utf8" }).trim());
  let run = null;
  for (let t = Date.now(); pushed && Date.now() - t < 180_000 && !run; await sleep(5_000)) {
    const r = await api("GET", `${V3}/commits/${pushed.head}/check-runs`);
    run = (r.body?.check_runs ?? []).find((c) => c.name === "graftyard/overlap") ?? null;
  }
  const ov = await api("GET", `${V1}/overlaps?ref=${encodeURIComponent("graftyard/a1/work")}`);
  const verdict = (ov.body?.overlaps ?? []).find((r) => r.ref === seed.agents.a2.ref);
  const cl2 = await clusters();
  ev({
    bodies: { same, of: Object.keys(b0).length },
    metaHalf: loadOnly ? "skipped" : metaHalf ?? { error: "the child answered no read" },
    // With a follower, the clause is the follower's (`follow`); this read of the cursor left idle since `before` is
    // informational: a 410 here is ring retention (FEED_RING's 10,000 entries, `graftyard_git::feed::ring_floor`).
    feed: { status: feed.status, events: feed.body?.events?.length ?? null, cursor: !!feed.body?.cursor, gone, rings,
      ...(follow ? { informational: "ring retention: FEED_RING 10,000 entries (crates/git/src/feed.rs ring_floor)" } : {}) },
    follow,
    deliveries: noBaseline ? { pairs: pairs.length, verdict: "no baseline", why: noBaseline }
      : { pairs: pairs.length, inOrder: order.filter((o) => o.ok).length, bad: order.filter((o) => !o.ok).slice(0, 10) },
    clusters: { before: before.clusters, after: cl, unchanged: JSON.stringify(before.clusters) === JSON.stringify(cl) },
    lf17: { pushed, checkRun: run && { conclusion: run.conclusion, title: run.output?.title, head: run.head_sha }, verdict: verdict && { verdict: verdict.verdict, last_push: verdict.last_push }, clustersAfterPush: cl2 },
    sqliteFull: st.map((s) => s.sqliteFull ?? null),
    split: st.map((s) => ({ role: s.role, dbBytes: s.dbBytes, split: s.split })),
    // The move: each member's SQLite after the slim against its size before the split; passes under half.
    moved: { before: before.dbBytes ?? null, after: st.map((s) => s.dbBytes ?? null),
      pass: loadOnly ? "skipped" : Array.isArray(before.dbBytes) && st.every((s, i) => s.dbBytes > 0 && s.dbBytes < before.dbBytes[i] / 2) },
  });
} else if (line === "idle") {
  const before = JSON.parse(readFileSync(`${ROW}/before.json`, "utf8"));
  const MIN = Number(process.env.IDLE_MIN ?? 30), EVERY = Number(process.env.IDLE_EVERY ?? 6);
  const view = (s) => ({ site: s.site, role: s.role ?? null, leader: s.leader ?? null, term: s.term ?? null, ledTerm: s.ledTerm ?? null,
    boot: s.boot ?? null, floor: s.feed?.floor ?? null, through: s.feed?.through ?? null, error: s.error });
  const reads = [];
  const t0 = Date.now();
  for (let k = 0; k * EVERY <= MIN; k++) {
    if (k) await sleep(t0 + k * EVERY * 60_000 - Date.now());
    const voters = (await statuses(C)).map(view);
    const poll = await api("GET", `${V1}/activity?cursor=${encodeURIComponent(before.cursor)}&wait=0`);
    const r = { min: +((Date.now() - t0) / 60_000).toFixed(1), voters, poll: { status: poll.status, ms: poll.ms, events: poll.body?.events?.length ?? null,
      message: poll.status === 200 ? undefined : String(poll.body?.message ?? poll.body).slice(0, 160) } };
    reads.push(r);
    ev({ read: k, ...r });
  }
  // A voter that came back on a new boot: its ring after the boot, against the same voter's at the window's start.
  const first = reads[0].voters;
  const reboots = [];
  for (const r of reads.slice(1)) for (const v of r.voters) {
    const was = first.find((f) => f.site === v.site);
    if (was?.boot && v.boot && v.boot !== was.boot && !reboots.some((x) => x.site === v.site))
      reboots.push({ site: v.site, min: r.min, was: { boot: was.boot, floor: was.floor, through: was.through },
        // Kept: the new boot still holds the old floor (an emptied ring would start at `applied`); entries applied
        // meanwhile may only move `through` up.
        now: { boot: v.boot, floor: v.floor, through: v.through },
        ringKept: v.floor !== null && was.floor !== null && v.floor <= was.floor && v.through >= was.through });
  }
  const statuses200 = reads.filter((r) => r.poll.status === 200).length;
  const gone = reads.filter((r) => r.poll.status === 410).map((r) => r.min);
  const leaderless = reads.filter((r) => !r.voters.some((v) => v.role === "leader")).map((r) => r.min);
  // The ring holders: the voters whose ring held events at the window's start. A voter no poll reached holds an empty
  // ring (floor 0, through 0), so its reboot proves nothing; the line passes only when every holder came back on a new
  // boot with its ring kept.
  const holders = first.filter((v) => (v.through ?? 0) > 0).map((v) => v.site);
  const kept = holders.filter((s) => reboots.some((x) => x.site === s && x.ringKept));
  ev({ summary: true, polls: reads.length, ok: statuses200, gone, holders, kept, reboots, leaderless,
    pass: statuses200 === reads.length && holders.length > 0 && kept.length === holders.length });
} else if (line === "write") {
  // The idle line's last read woke the members, so the write first waits WRITE_GAP_S (300) with no request at all,
  // longer than an idle object lives, and is the first request after it; the voters are read only after it.
  await sleep(Number(process.env.WRITE_GAP_S ?? 300) * 1000);
  const c = await api("POST", `${V3}/issues/4/comments`, { body: "first write after the idle window" });
  const t = Date.now();
  const roles = (await statuses(C)).map((s) => ({ site: s.site, role: s.role ?? null, leader: s.leader ?? null, term: s.term ?? null, ledTerm: s.ledTerm ?? null,
    boot: s.boot ?? null }));
  const led = await leaderOf(C).catch(() => null);
  // F302's resume split: each voter's test-faults trace from the write, read before an idle eviction drops it. A
  // `/raft` handler's Workers Logs wall runs on with the ticker until the member's next input, so it is not the
  // answer's time; the leader's `AppendEnded` is. Kept per voter: AppendIssued/AppendEnded [peer, ms], Sync and
  // Confirm walls, and each `/raft` handler's own time (CallLeft at minus its entry). The raw rows go to write-trace.json.
  const KIND = { 13: "issued", 14: "ended", 31: "sync", 10: "confirm", 24: "callLeft", 4: "applied" };
  // Every member woke for this write (the gap outlasts an idle object), so its trace starts at the wake: `since=0`
  // needs no clock between the orb and the members.
  const traces = await Promise.all([0, 1, 2].map((s) => voter(C, s, "/trace?since=0").then((r) => r.v, () => null)));
  writeFileSync(`${ROW}/write-trace.json`, JSON.stringify(traces));
  const split = traces.map((rows, s) => {
    const o = { site: s };
    for (const [at, k, peer, , index, ms] of Array.isArray(rows) ? rows : []) {
      const name = KIND[k];
      if (!name) continue;
      const v = k === 24 ? [peer, at - index] : k === 13 || k === 14 ? [peer, ms] : k === 4 ? index : ms;
      (o[name] ??= []).length < 12 && o[name].push(v);
    }
    return o;
  });
  ev({ write: { status: c.status, ms: c.ms, timing: c.timing, message: c.status === 201 ? undefined : String(c.body?.message ?? c.body).slice(0, 160) },
    voters: roles, leaderAfter: led, leaderWaitMs: led === null ? null : Date.now() - t, split, pass: c.status === 201 && c.ms < 2000 });
} else if (line === "slim") {
  // BF-62's full row: the slim, unloaded, after `drive.mjs`'s load stopped (`tests/m7/results/m7-wp4-bf62.md`, "The
  // full row's rate and cost"). Every SLIM_EVERY (10) minutes the leader's slim cursor and size, and the prefix's
  // spend since this line began. The stage's plan is the slim's $7 to $10 plus idle's $6 to $7: past SLIM_WARN (17,
  // the plan's high) projected over the whole pass (`plan.mjs` `slimProjected`) it pages the lead once, before the
  // pass runs on, and past SLIM_PAGE (25.5, 150%) spent it pages again. Ends when the cursor is done (exit 0), or after
  // SLIM_MAX_H (14) hours (exit 5).
  const { slimProjected, slimShare } = await import("./load/plan.mjs");
  const EVERY = Number(process.env.SLIM_EVERY ?? 10) * 60_000, MAX_H = Number(process.env.SLIM_MAX_H ?? 14);
  const WARN = Number(process.env.SLIM_WARN ?? 17), PAGE = Number(process.env.SLIM_PAGE ?? 25.5);
  const page = (msg) => {
    ev({ page: msg });
    if (process.env.MARKS) writeFileSync(process.env.MARKS, `${new Date().toISOString().replace(/\.\d+Z$/, "Z")} MARK PAGE: ${msg}\n`, { flag: "a" });
  };
  const t0 = Date.now(), usd0 = spend(), paged = new Set();
  let done = false;
  while (!done) {
    const lead = await leaderOf(C).catch(() => null);
    const v = lead === null ? {} : await size(lead);
    const cur = v.split?.slim ?? null, share = slimShare(cur, seeded.rows);
    done = cur?.done === true;
    const usd = spend(), used = usd !== null && usd0 !== null ? +(usd - usd0).toFixed(2) : null;
    const projected = used === null ? null : slimProjected(used, share);
    ev({ slim: { min: +((Date.now() - t0) / 60_000).toFixed(1), lead, dbBytes: v.dbBytes ?? null, table: cur?.table ?? null, done, share: +share.toFixed(4),
      spend: usd, used, projected, perHour: used === null ? null : +((used * 3_600_000) / Math.max(1, Date.now() - t0)).toFixed(2) } });
    if (projected !== null && projected > WARN && !paged.has("warn")) { paged.add("warn"); page(`slim projected at $${projected} for the stage, past the plan's $${WARN}; $${used} spent at ${(share * 100).toFixed(0)}%`); }
    if (used !== null && used > PAGE && !paged.has("page")) { paged.add("page"); page(`slim stage at $${used}, past $${PAGE} (150% of its plan)`); }
    if (done) break;
    if (Date.now() - t0 > MAX_H * 3_600_000) { ev({ timeout: `no slim end in ${MAX_H} h` }); process.exit(5); }
    await sleep(EVERY);
  }
  ev({ summary: true, slimDone: true, hours: +((Date.now() - t0) / 3_600_000).toFixed(2) });
} else if (line === "follow") {
  // BF-62's "pre-split feed cursors continue with no 410" as a consumer that keeps reading across the split (the
  // lead's ruling, 2026-12-09): from `before`'s cursor, a poll every FOLLOW_EVERY (10) minutes, each moving the
  // cursor to the answer's (`plan.mjs` `followPoll`), through the load, the split, the restore and the slim, until
  // `after` writes <row>/follow.stop; then one last poll and the summary. Each poll's line has its status and the
  // entries it moved past. It pages on a 410 or more than FOLLOW_PAGE (5,000, half of FEED_RING's 10,000) entries
  // since the last poll. A 5xx or 429 keeps the cursor and is polled again within a minute. Ends itself after
  // FOLLOW_MAX_H (20) hours.
  const { cursorIndex, followPoll } = await import("./load/plan.mjs");
  const EVERY = Number(process.env.FOLLOW_EVERY ?? 10) * 60_000, PAGE_AT = Number(process.env.FOLLOW_PAGE ?? 5000);
  const STOP = `${ROW}/follow.stop`, MAX = Number(process.env.FOLLOW_MAX_H ?? 20) * 3_600_000;
  const page = (msg) => {
    ev({ page: msg });
    if (process.env.MARKS) writeFileSync(process.env.MARKS, `${new Date().toISOString().replace(/\.\d+Z$/, "Z")} MARK PAGE: follow: ${msg}\n`, { flag: "a" });
  };
  const start = JSON.parse(readFileSync(`${ROW}/before.json`, "utf8")).cursor;
  if (cursorIndex(start) === null) throw new Error("follow: before.json holds no feed cursor");
  let cur = start, polls = 0, ok = 0, gone = 0, other = 0, maxBehind = 0, pages = 0, last = false;
  const t0 = Date.now();
  for (;;) {
    last = existsSync(STOP) || Date.now() - t0 > MAX;
    const r = await api("GET", `${V1}/activity?cursor=${encodeURIComponent(cur)}&wait=0`);
    const p = followPoll(cur, r.status, r.body?.cursor, PAGE_AT);
    polls++;
    if (r.status === 200) ok++; else if (p.gone) gone++; else other++;
    if (p.behind !== null) maxBehind = Math.max(maxBehind, p.behind);
    ev({ poll: { n: polls, min: +((Date.now() - t0) / 60_000).toFixed(1), status: r.status, ms: r.ms, from: cursorIndex(cur), to: cursorIndex(p.cursor),
      behind: p.behind, events: r.body?.events?.length ?? null, message: r.status === 200 ? undefined : String(r.body?.message ?? r.body).slice(0, 160) } });
    if (p.page) { pages++; page(`poll ${polls}: ${p.page}`); }
    cur = p.cursor;
    if (last) break;
    // A refused poll is tried again within a minute; otherwise the next poll is EVERY on, or at once on the stop.
    const until = Date.now() + (r.status === 200 || p.gone ? EVERY : Math.min(EVERY, 60_000));
    while (Date.now() < until && !existsSync(STOP)) await sleep(5_000);
  }
  ev({ summary: true, follow: { polls, ok, gone, other, maxBehind, pages, from: cursorIndex(start), to: cursorIndex(cur), hours: +((Date.now() - t0) / 3_600_000).toFixed(2),
    pass: gone === 0 && ok > 0 && maxBehind <= PAGE_AT, stopped: existsSync(STOP) } });
} else if (line === "halfcheck") {
  // BF-62's `MetaHalf` over every moved row (`tests/m7/results/m7-wp4-bf62.md`, "BF-62 after the verdict", plan 4):
  // each `SLIM_KEEP` table paged to its end on every parent member through `/bench_seed {"halfcheck"}` (test-faults,
  // `workers/site/src/split.rs`), HALF_N (2,000) rows a page, the members at once. A page that fails is tried again up
  // to 10 times, 15 s apart. Passes when every page passed on a done pass (0 missing, twice, differ and kept) and each
  // member filled every seeded comment (`seedrows.json`'s rows); exit 6 otherwise.
  const TABLES = ["issue", "comment", "review", "release", "agent_task_meta"], N = Number(process.env.HALF_N ?? 2000);
  const cols = ["rows", "slimmed", "filled", "missing", "twice", "differ", "kept"];
  const one = async (s, table) => {
    const c = Object.fromEntries(cols.map((k) => [k, 0]));
    let after = [], pages = 0, notDone = 0, failed = 0;
    const t = Date.now();
    for (;;) {
      let v = null;
      for (let k = 0; k < 10; k++) {
        v = (await voter(C, s, "/bench_seed", { halfcheck: { table, after, n: N } }, 120_000).catch((e) => ({ v: { error: String(e).slice(0, 200) } }))).v;
        if (v?.count) break;
        await sleep(15_000);
      }
      if (!v?.count) return { site: s, table, error: String(v?.error ?? JSON.stringify(v)).slice(0, 200), pages, ...c };
      pages++;
      for (const k of cols) c[k] += v.count[k];
      if (!v.done) notDone++;
      if (!v.pass) failed++;
      if (v.next === null) break;
      after = v.next;
    }
    return { site: s, table, pages, failed, notDone, ...c, s: +((Date.now() - t) / 1000).toFixed(1) };
  };
  const per = (await Promise.all([0, 1, 2].map(async (s) => {
    const out = [];
    for (const t of TABLES) { const r = await one(s, t); ev({ half: r }); out.push(r); }
    return out;
  }))).flat();
  const comments = per.filter((r) => r.table === "comment");
  const pass = per.every((r) => !r.error && r.failed === 0 && r.notDone === 0 && r.missing + r.twice + r.differ + r.kept === 0)
    && comments.length === 3 && comments.every((r) => r.filled >= seeded.rows);
  // On a slim that has not ended (run7.sh's `salvage`, a stop during `slim`), `kept` is not counted and the comments
  // are not all moved, so `pass` cannot hold: `movedPass` says whether every row moved so far reads back from the
  // child (none missing, twice or different), and `slimDone` whether the pass had ended.
  const movedPass = per.every((r) => !r.error && r.missing + r.twice + r.differ === 0);
  const slimDone = per.every((r) => !r.error && r.notDone === 0);
  const sum = Object.fromEntries(cols.map((k) => [k, per.reduce((a, r) => a + (r[k] ?? 0), 0)]));
  ev({ summary: true, pass, movedPass, slimDone, seededRows: seeded.rows, ...sum, pages: per.reduce((a, r) => a + r.pages, 0), errors: per.filter((r) => r.error).length });
  if (!pass) process.exit(6);
} else throw new Error("line: before split after idle write slim halfcheck");
