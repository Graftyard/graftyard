// The BF-62 load client's tests: `node --test tests/m7/wp4/load/cal.test.mjs` from the worktree root (the workerd half
// needs tests/m0's wrangler and is skipped with a note without it).
//   - The mix is row.mjs `one(i)`'s: 70/10/10/10, a merge on the branch steps at r < 85, and issues only while under
//     the cap.
//   - Steps and users split as the driver relies on: every user in one client, the rate steps' boundaries inclusive at
//     the start.
//   - A short run of the real client in local workerd against a fake edge: the fleet's rate per step lands near the
//     plan, every request goes as a seeded user under `token`, the users share the writes evenly, a branch step's
//     calls come in order, the 503 count in the table equals the edge's, and nothing of a token reaches R2.
import assert from "node:assert/strict";
import { existsSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { test } from "node:test";
import { gunzipSync } from "node:zlib";
import { SCALE_WRITES_PER_COMMAND, WRITES_PER_COMMAND, netOf, scaleKind, config, cursorIndex, earlyAbort, rollingGuard, fitSteps, followPoll, kindOf, perUserPerMin, placementGate, refusedTable, shedReason, slimProjected, slimShare, stepAt, summarize, untilDropped, usersFor, writesPerCommand } from "./plan.mjs";

const here = new URL(".", import.meta.url).pathname;

test("the mix is row.mjs one(i)'s", () => {
  const count = (cap) => {
    const c = {};
    let opened = 0;
    for (let g = 0; g < 10_000; g++) {
      const [k, merge] = kindOf(g, opened, cap);
      if (k === "issue") opened++;
      const key = k + (merge ? "+merge" : "");
      c[key] = (c[key] ?? 0) + 1;
    }
    return c;
  };
  // Under the cap: 7,000 comments, 1,000 issues, 500 branch steps with a merge and 500 without, 1,000 releases.
  assert.deepEqual(count(1e9), { comment: 7000, issue: 1000, "branch+merge": 500, branch: 500, release: 1000 });
  // Cap 100: the first 100 issue slots open issues (g % 100 in 70..79 for g < 1,000), then those slots are branch
  // steps with a merge, as row.mjs's `else if (r < 90)` makes them.
  assert.deepEqual(count(100), { comment: 7000, issue: 100, "branch+merge": 1400, branch: 500, release: 1000 });
  assert.ok(Math.abs(WRITES_PER_COMMAND - 1.95) < 1e-9);
  assert.ok(Math.abs(writesPerCommand(true) - 2.15) < 1e-9 && writesPerCommand(false) === WRITES_PER_COMMAND);
  // The client's order (`cal.mjs`: steps of 37 through the 100): any 60 consecutive commands hold 10 to 14 of the 20 (12 on average)
  // branch steps, where in order (step 1) some 60 hold all 20, and every 100 hold the whole mix.
  for (const [step, lo, hi] of [[37, 10, 14], [1, 0, 20]]) {
    const branch = (c) => kindOf((c * step) % 100, 1e9, 1e9)[0] === "branch";
    const counts = Array.from({ length: 100 }, (_, c0) => Array.from({ length: 60 }, (_, d) => branch(c0 + d)).filter(Boolean).length);
    if (step === 37) assert.ok(Math.min(...counts) >= lo && Math.max(...counts) <= hi, `${Math.min(...counts)}..${Math.max(...counts)}`);
    else assert.equal(Math.max(...counts), 20);
  }
});

test("the scale mix is cost.py's workload per thousand", () => {
  const c = {};
  for (let g = 0; g < 10_000; g++) c[scaleKind(g)] = (c[scaleKind(g)] ?? 0) + 1;
  // cost.py's workload() per 1,000 requests at 300 and 2,000 developers: API 971.6, metadata 7.8, pushes 3.1, CI jobs
  // 11.7, fetches 5.8; the API share splits REST reads, GraphQL and web pages 6:2:2.
  assert.deepEqual(c, { read: 5840, graphql: 1940, web: 1940, comment: 80, push: 30, ci: 110, fetch: 60 });
  assert.ok(Math.abs(SCALE_WRITES_PER_COMMAND - 0.014) < 1e-12);
  // MERGES: one of the 8 comment slots a thousand is a merge, and nothing else moves.
  const m = {};
  for (let g = 0; g < 10_000; g++) m[scaleKind(g, true)] = (m[scaleKind(g, true)] ?? 0) + 1;
  assert.deepEqual(m, { ...c, comment: 70, merge: 10 });
});

test("LR-6's networks: 10% to the write repository, 25% to the monorepo, the rest even over the small ones", () => {
  const count = (n) => { const c = Array(n).fill(0); for (let g = 0; g < 99_000; g++) c[netOf(g, n)]++; return c; };
  const c = count(100);
  assert.equal(c[0], 9_900);
  assert.equal(c[1], 24_750);
  // 98 small networks share 65%: each 643 to 670 of 99,000, none empty.
  const small = c.slice(2);
  assert.ok(Math.min(...small) >= 600 && Math.max(...small) <= 700, `${Math.min(...small)}..${Math.max(...small)}`);
  assert.deepEqual(count(1), [99_000]);
  assert.deepEqual(count(2), [74_250, 24_750]);
  assert.equal(count(3)[2], 64_350);
});

test("steps and users split as the driver relies on", () => {
  const steps = [[50, 60], [100, 60], [300, 30]];
  assert.equal(stepAt(999, 1000, steps), null);
  assert.deepEqual(stepAt(1000, 1000, steps), { k: 0, rate: 50, from: 1000, to: 61_000 });
  assert.equal(stepAt(61_000, 1000, steps).k, 1);
  assert.equal(stepAt(150_999, 1000, steps).k, 2);
  assert.equal(stepAt(151_000, 1000, steps), null);
  const users = Array.from({ length: 300 }, (_, k) => k);
  const all = Array.from({ length: 64 }, (_, i) => usersFor(i, 64, users));
  assert.deepEqual(all.flat().sort((a, b) => a - b), users);
  assert.ok(Math.max(...all.map((u) => u.length)) - Math.min(...all.map((u) => u.length)) <= 1);
  // 300 a second over 300 users at 1.95 writes a command is 117 a minute each: past DEMOTE_PER_MIN. 600 users is 58.5.
  assert.ok(perUserPerMin(300, 300, WRITES_PER_COMMAND) > 60 && perUserPerMin(300, 600, WRITES_PER_COMMAND) < 60);
});

test("the load's steps fit under its stop with the spend already on the meter", () => {
  // The third row's plan at $189 a million: $0.425, $0.851, $1.701 and $1.701, $4.678 in all.
  const plan = [[50, 45], [100, 45], [200, 45], [300, 30]];
  assert.deepEqual(fitSteps(plan, 1.8, 7, 189), { kept: plan, dropped: [], projected: 6.48 });
  // $2.40 after users: all four would reach $7.08, so the 300/s step goes, though it is not the costliest.
  assert.deepEqual(fitSteps(plan, 2.4, 7, 189), { kept: plan.slice(0, 3), dropped: [[300, 30]], projected: 5.38 });
  // At the stop exactly, a step does not run.
  assert.deepEqual(fitSteps([[100, 10]], 6.811, 7, 189).kept, []);
  assert.deepEqual(fitSteps(plan, 6.9, 7, 189), { kept: [], dropped: plan, projected: 6.9 });
});

test("the full row's load stops 5 minutes after MetaDropped, not before", () => {
  const after = 300_000, none = { split: null, seed: null, dropped: null };
  // No split yet: stage load, no stop. A failed read (null) changes nothing.
  let u = untilDropped(none, { child: null, seed: null, dropped: false }, 1_000, after);
  assert.deepEqual(u, { marks: none, stage: "load", stop: false });
  assert.deepEqual(untilDropped(none, null, 2_000, after), u);
  // `MetaSplit` alone is still stage load; the seed starts the restore stage and keeps its first-seen time.
  u = untilDropped(u.marks, { child: [{ RepoMeta: 1 }, 5], seed: null, dropped: false }, 10_000, after);
  assert.deepEqual([u.marks.split, u.stage], [10_000, "load"]);
  u = untilDropped(u.marks, { child: [{ RepoMeta: 1 }, 5], seed: [15, "k"], dropped: false }, 20_000, after);
  u = untilDropped(u.marks, { child: [{ RepoMeta: 1 }, 5], seed: [15, "k"], dropped: false }, 30_000, after);
  assert.deepEqual([u.marks.seed, u.stage, u.stop], [20_000, "restore", false]);
  // `MetaDropped` at 40 s: the load runs until 340 s and stops there, even if a later read fails.
  u = untilDropped(u.marks, { child: [{ RepoMeta: 1 }, 5], seed: [15, "k"], dropped: true }, 40_000, after);
  assert.equal(untilDropped(u.marks, null, 339_999, after).stop, false);
  assert.equal(untilDropped(u.marks, null, 340_000, after).stop, true);
});

test("the rerun's early abort takes each of its three lines at its boundary and no other", () => {
  const ok = { leaders: ["0@2", "1@3", "0@4"], calls: 1000, failed: 100, confirms: [100, 400, 600], trips: ["Confirm"] };
  assert.deepEqual(earlyAbort(ok), [], "2 changes, 90.0% answered and a 400 ms p50 all hold");
  assert.deepEqual(earlyAbort({ ...ok, leaders: [...ok.leaders, "2@5"] }), ["3 leader changes"]);
  assert.deepEqual(earlyAbort({ ...ok, failed: 101 }), ["answered 89.9%"]);
  assert.deepEqual(earlyAbort({ ...ok, calls: 0, failed: 0 }), ["no calls"]);
  // Confirm p50 over 500 ms aborts only with a Confirm step-down, and a step-down alone only with the slow p50.
  const slow = { ...ok, confirms: [400, 501, 900] };
  assert.deepEqual(earlyAbort(slow), ["confirm p50 501 ms with a Confirm step-down"]);
  assert.deepEqual(earlyAbort({ ...slow, trips: ["CommitErrors"] }), []);
  assert.deepEqual(earlyAbort({ ...ok, confirms: [500, 500, 900] }), [], "500 ms is not over 500");
  assert.deepEqual(earlyAbort({ ...slow, trips: [], leaders: ["0@2"] }), []);
  assert.equal(earlyAbort({ leaders: ["0@2", "1@3", "2@4", "0@5"], calls: 10, failed: 5, confirms: [900], trips: ["Confirm"] }).length, 3);
});

test("the next row's rolling guard takes each of its four lines at its boundary, inside its 10-minute window only", () => {
  const now = 3_600_000, m = 60_000;
  // Five leaders first seen inside the window are 4 changes; the first leader is never a change.
  const leaders = [["0@2", 0], ["1@3", now - 9 * m], ["0@4", now - 8 * m], ["1@5", now - 7 * m], ["2@6", now - 6 * m]];
  const ok = { now, leaders, answered: [[0, 0, 0], [now - 10 * m, 5000, 1000], [now, 6000, 1150]],
    confirms: [[now - m, 400], [now - m, 600], [now - m, 100]], trips: [[now - m, "Confirm"]],
    patches: Array.from({ length: 50 }, (_, i) => [now - m, i < 26 ? 10_000 : 20_000]) };
  // 4 changes, 85.0% of 1,000, a 400 ms p50 and a 10 s PATCH p50 all hold.
  const g = rollingGuard(ok);
  assert.deepEqual(g.why, []);
  assert.deepEqual([g.changes.length, g.calls, g.failed, g.answered, g.confirmP50, g.patches, g.patchP50], [4, 1000, 150, 85, 400, 50, 10_000]);
  assert.deepEqual(rollingGuard({ ...ok, leaders: [...leaders, ["0@7", now]] }).why, ["5 leader changes in 10 min"]);
  // A change at the window's start is outside it.
  assert.deepEqual(rollingGuard({ ...ok, leaders: [...leaders, ["0@7", now - 10 * m]] }).why, []);
  assert.deepEqual(rollingGuard({ ...ok, answered: [[0, 0, 0], [now - 10 * m, 5000, 1000], [now, 6000, 1151]] }).why, ["answered 84.9% in 10 min"]);
  // The failures before the window do not count, and under 1,000 calls in it never trips.
  assert.deepEqual(rollingGuard({ ...ok, answered: [[0, 0, 0], [now - 10 * m, 5000, 4000], [now, 5999, 4999]] }).why, []);
  assert.deepEqual(rollingGuard({ ...ok, confirms: [[now - m, 501], [now - m, 900], [now - m, 100]] }).why, ["confirm p50 501 ms with a Confirm step-down in 10 min"]);
  assert.deepEqual(rollingGuard({ ...ok, confirms: [[now - m, 501], [now - m, 900]], trips: [[now - 11 * m, "Confirm"], [now - m, "LoopLag"]] }).why, []);
  const slow = Array.from({ length: 50 }, (_, i) => [now - m, i < 25 ? 10_000 : 10_001]);
  assert.deepEqual(rollingGuard({ ...ok, patches: slow }).why, ["PATCH git/refs p50 10.0 s in 10 min"]);
  assert.deepEqual(rollingGuard({ ...ok, patches: slow.slice(1) }).why, [], "49 PATCHes are too few");
  assert.deepEqual(rollingGuard({ ...ok, patches: slow.map(([, ms]) => [now - 10 * m, ms]) }).why, [], "PATCHes that ended at the window's start");
});

test("the placement gate moves the group off a slow home or leader only", () => {
  // graft-m7full5's seed: site 0 at 9,281 ms against 3,329 and 2,584. Its home and leader: move to site 2, the fastest.
  assert.deepEqual(placementGate({ 0: 9281, 1: 3329, 2: 2584 }, 0, 0), { slow: [0, 1], fastest: 2, move: 2 });
  // graft-m7full6's: site 0, the home, 22% over site 1, moves there; site 2 is slow too but neither homes nor leads.
  assert.deepEqual(placementGate({ 0: 3916, 1: 3196, 2: 5327 }, 0, null), { slow: [0, 2], fastest: 1, move: 1 });
  // graft-m7full4's, the row that held: site 0, 14.6% over site 1, stays.
  assert.deepEqual(placementGate({ 0: 2883, 1: 2515, 2: 3034 }, 0, 0), { slow: [2], fastest: 1, move: null });
  // 15% over the fastest is not slow; past it is.
  assert.equal(placementGate({ 0: 2300, 1: 2000, 2: 2000 }, 0, 0).move, null);
  assert.equal(placementGate({ 0: 2301, 1: 2000, 2: 2100 }, 0, 0).move, 1);
});

test("the placement gate counts a site with a long seed tail as slow and never moves onto it", () => {
  // graft-m7full19's seed: site 2 had the lowest p50 and a p90 3.4 times the lowest. The p50 rule moved home and leader
  // there; with p90s the gate keeps them on site 0, which is within 15% of site 1.
  const p50s = { 0: 3531, 1: 3439, 2: 2773 }, p90s = { 0: 4474, 1: 4277, 2: 14542 };
  assert.deepEqual(placementGate(p50s, 0, 0), { slow: [0, 1], fastest: 2, move: 2 });
  assert.deepEqual(placementGate(p50s, 0, 0, 0.15, p90s), { slow: [2], fastest: 1, move: null });
  // The same tail on the home moves the group to the fastest site without one.
  assert.deepEqual(placementGate(p50s, 2, 2, 0.15, p90s), { slow: [2], fastest: 1, move: 1 });
  // graft-m7full14's, the widest tail of the rows that held (5,292 against 3,155): no site is tail-slow, and the p50
  // rule alone decides.
  assert.deepEqual(placementGate({ 0: 4371, 1: 3026, 2: 2623 }, 0, 0, 0.15, { 0: 5292, 1: 3888, 2: 3155 }),
    placementGate({ 0: 4371, 1: 3026, 2: 2623 }, 0, 0));
  // Twice the lowest p90 is not slow; past it is.
  assert.deepEqual(placementGate({ 0: 3000, 1: 3000, 2: 3000 }, 2, 2, 0.15, { 0: 4000, 1: 4000, 2: 8000 }).move, null);
  assert.deepEqual(placementGate({ 0: 3000, 1: 3000, 2: 3000 }, 2, 2, 0.15, { 0: 4000, 1: 4000, 2: 8001 }).move, 0);
});

test("the slim's share and projected spend", () => {
  const rows = 2_330_000, at = (k) => [{ Int: 2 ** 40 + k }];
  assert.equal(slimShare(null, rows), 0);
  assert.equal(slimShare({ table: 0, last: [{ Int: 7 }], done: false }, rows), 0);
  assert.equal(slimShare({ table: 1, last: at(1_165_000), done: false }, rows), 0.5);
  // A comment the load wrote after the seed rows (key above them) counts as the whole table, not more.
  assert.equal(slimShare({ table: 1, last: at(rows + 5), done: false }, rows), 1);
  assert.equal(slimShare({ table: 3, last: [], done: false }, rows), 1);
  // $5 at a quarter projects $20, past the plan's $17; below 5% there is no projection.
  assert.equal(slimProjected(5, 0.25), 20);
  assert.equal(slimProjected(0.4, 0.04), null);
});

test("the feed follower moves its cursor, counts entries behind, and pages past half the ring or on 410", () => {
  const c = (i) => { const b = Buffer.alloc(17); b[0] = 1; b.writeBigInt64BE(65536n, 1); b.writeBigUInt64BE(BigInt(i), 9); return b.toString("base64url"); };
  // The edge's own spelling (`FeedCursor::encode`): 23 characters, no padding.
  assert.equal(c(861).length, 23);
  assert.equal(cursorIndex(c(861)), 861);
  assert.equal(cursorIndex("AAAA"), null);
  // 5,000 entries since the last poll is within half the ring; 5,001 pages, and the cursor still moves.
  assert.deepEqual(followPoll(c(1000), 200, c(6000)), { cursor: c(6000), behind: 5000, gone: false, page: null });
  const far = followPoll(c(1000), 200, c(6001));
  assert.equal(far.cursor, c(6001));
  assert.match(far.page, /5001 entries/);
  // A 410 pages and keeps the cursor; a 503 keeps it quietly for the retry.
  assert.deepEqual(followPoll(c(1000), 410, undefined), { cursor: c(1000), behind: null, gone: true, page: "the followed cursor got 410" });
  assert.deepEqual(followPoll(c(1000), 503, undefined), { cursor: c(1000), behind: null, gone: false, page: null });
});

test("shed reasons read as the edge words them", () => {
  assert.equal(shedReason("the repository's tier rows did not answer; retry (repo:196608: every member asked shed the read: overloaded)"), "shed");
  assert.equal(shedReason("the repository's tier rows did not answer; retry (repo:196608: every member declined a read the leader never serves: overloaded (tierOff))"), "tierOff");
  assert.equal(shedReason("the repository's tier rows did not answer; retry (repo:196608: the leader answered no member's read index: overloaded (unanswered))"), "unanswered");
  assert.equal(shedReason("the merge's git cache is warming; retry"), "warming");
  assert.equal(shedReason(undefined), "other");
});

test("summarize counts per step", () => {
  const s = [[0, "comment", 10, "201", 0], [0, "cmd:comment", 10, "201", 0], [0, "release", 30, "503", 1], [0, "cmd:release", 30, "503", 1],
    [0, "skipped", 0, "cap", 1], [0, "comment", 20, "0", 1], [0, "cmd:comment", 20, "0", 1]];
  const [a, b] = summarize(s, [[1, 1], [2, 2]]);
  assert.deepEqual([a.sentPerS, a.okPerS, a.s503, a.calls], [1, 1, 0, 1]);
  assert.deepEqual([b.offeredPerS, b.sentPerS, b.okPerS, b.s503, b.s5xx, b.failed, b.skipped], [1.5, 1, 0, 1, 1, 1, 1]);
  assert.deepEqual(b.kinds.release, { n: 1, p50: 30, p99: 30, codes: { 503: 1 } });
});

const WRANGLER = process.env.WRANGLER_CLI ?? resolve(here, "../../../m0/node_modules/wrangler/wrangler-dist/cli.js");

test("the client in workerd", { skip: existsSync(WRANGLER) ? false : "tests/m0 has no wrangler (npm install there)", timeout: 360_000 }, async (t) => {
  const { unstable_dev } = await import(WRANGLER);
  const dir = mkdtempSync(join(tmpdir(), "bf62cal-"));
  const cfg = config({ name: "bf62cal-test", main: resolve(here, "fake.mjs"), flags: ["nodejs_compat"] });
  cfg.durable_objects.bindings.push({ name: "EDGE", class_name: "FakeEdge" });
  cfg.migrations[0].new_sqlite_classes.push("FakeEdge");
  // 150 ms an answer: a client at 10 commands a second holds a few commands, each up to six calls, in flight.
  cfg.vars = { TOKEN: "t0k3n-for-the-test", EDGE_DELAY_MS: "150" };
  writeFileSync(join(dir, "wrangler.json"), JSON.stringify(cfg));
  const w = await unstable_dev(cfg.main, { config: join(dir, "wrangler.json"), experimental: { disableExperimentalWarning: true }, logLevel: "error", persist: false });
  t.after(() => w.stop());
  const H = { authorization: "Bearer t0k3n-for-the-test" };
  const post = async (path, body) => { const r = await w.fetch(path, { method: "POST", headers: H, body: JSON.stringify(body) }); assert.equal(r.status, 200, `${path}: ${await r.clone().text()}`); return r.json(); };
  assert.equal((await w.fetch("/progress", { method: "POST", body: "{}" })).status, 401);

  const users = Array.from({ length: 40 }, (_, k) => ({ login: `u${k}`, token: `ghp_secrettest${String(k).padStart(4, "0")}` }));
  const n = 4, steps = [[10, 6], [20, 6]], t0 = Date.now() + 3_000;
  await post("/start", { spec: { run: "rt", n, t0, steps, edge: `http://${w.address}:${w.port}/edge`, repo: "o/r", main: "a".repeat(40),
    users, issues: 50, firstIssue: 4, issueCap: 5, maxInFlight: 40, deleteMerged: true } });
  let ps;
  for (let k = 0; k < 90; k++) {
    await new Promise((r) => setTimeout(r, 1_000));
    ps = await post("/progress", { run: "rt", n });
    if (ps.every((p) => p.state === "done")) break;
  }
  assert.ok(ps.every((p) => p.state === "done"), JSON.stringify(ps.map((p) => p.state)));

  const { keys } = await (await w.fetch("/list?prefix=runs/rt/", { headers: H })).json();
  const chunks = [];
  for (const k of keys) chunks.push(JSON.parse(gunzipSync(Buffer.from(await (await w.fetch(`/get?key=${encodeURIComponent(k)}`, { headers: H })).arrayBuffer())).toString()));
  assert.equal(chunks.filter((c) => c.done).length, n, "one last chunk per client");
  const samples = chunks.flatMap((c) => c.samples);
  const log = await (await w.fetch("/edge/_fake/log")).json();
  const table = summarize(samples, steps);

  // The fleet's sent rate per step is the plan's within 15% (each client sends rate / n, evenly spaced).
  for (const [k, [rate]] of steps.entries()) assert.ok(Math.abs(table[k].sentPerS - rate) <= rate * 0.15, `step ${k}: ${JSON.stringify(table[k]).slice(0, 300)}`);
  assert.equal(table.reduce((s, x) => s + x.skipped, 0), 0, "no client hit its cap or fell behind");
  // Every request went as one of the users, under `token`, and no user wrote more than twice the mean.
  const who = new Map();
  for (const e of log) { assert.ok(!e.who.startsWith("bad:"), e.who); who.set(e.who, (who.get(e.who) ?? 0) + 1); }
  assert.ok(who.size === users.length, `users seen ${who.size}`);
  const mean = log.length / users.length;
  assert.ok(Math.max(...who.values()) <= 2 * mean, `a user wrote ${Math.max(...who.values())} times, the mean ${mean}`);
  // The whole mix reached the edge, and a branch step's calls are in order: ref, tree, commit, PATCH ref, pull.
  const kinds = new Set(samples.map((s) => s[1]));
  for (const k of ["comment", "issue", "ref", "tree", "commit", "patch", "pr", "merge", "release", "cmd:comment", "cmd:branch", "cmd:issue", "cmd:release"]) assert.ok(kinds.has(k), `no ${k}`);
  // Issues: each one the clients sampled reached the edge, and no client opened more than its cap.
  const opened = log.filter((e) => e.method === "POST" && /\/issues$/.test(e.path)).length;
  assert.ok(opened > 0 && opened <= n * 5 && opened === samples.filter((s) => s[1] === "issue").length, `issues ${opened}`);
  const order = log.filter((e) => /\/git\/|\/pulls$/.test(e.path)).map((e) => `${e.method} ${e.path.replace(/.*\/repos\/o\/r/, "").replace(/heads\/.*/, "heads/b")}`);
  assert.equal(order[0], "POST /git/refs");
  // Each branch step that made its branch deletes it last, merged or not (`deleteMerged`), so no step leaves a branch
  // (graft-m7full2 kept 14,735). Some steps do not merge, so a delete per merge would leave theirs.
  const merges = log.filter((e) => e.method === "PUT" && e.path.endsWith("/merge")).length;
  const made = log.filter((e) => e.method === "POST" && e.path.endsWith("/git/refs")).length;
  const deletes = log.filter((e) => e.method === "DELETE" && /\/git\/refs\/heads\/load\//.test(e.path));
  assert.ok(merges > 0 && made > merges && deletes.length === made, `made ${made}, merges ${merges}, deletes ${deletes.length}`);
  assert.equal(samples.filter((s) => s[1] === "unref").length, made);
  // The table's 503 count is the edge's.
  const edge503 = log.filter((e) => e.path.endsWith("/releases")).length;
  assert.equal(samples.filter((s) => s[1] === "release").length, edge503);
  assert.ok(table.reduce((s, x) => s + x.s503, 0) > 0 && table.reduce((s, x) => s + x.s503, 0) < edge503);
  // The refused table counts each first answer: its 503s are the edge's, each a release, each with the shed reason the
  // fake's message names, and split by step as the samples are.
  const sums = chunks.filter((c) => c.done).map((c) => c.summary);
  const refused = refusedTable(sums, steps);
  assert.equal(refused.reduce((s, x) => s + x.s503, 0), samples.filter((s) => s[1] === "release" && s[3] === "503").length);
  assert.deepEqual(refused.map((x) => x.s503), table.map((x) => x.s503));
  for (const row of refused) {
    assert.deepEqual(Object.keys(row.byCall).filter((c) => row.byCall[c]), row.s503 ? ["release 503"] : []);
    assert.deepEqual(Object.keys(row.byReason), row.s503 ? ["shed 503"] : []);
  }
  // No token reached R2.
  assert.ok(!JSON.stringify(chunks).includes("secret"));
  assert.equal((await post("/forget", { run: "rt", n })).chunks, keys.length);
  assert.ok((await post("/progress", { run: "rt", n })).every((p) => p.state === "idle"));
  assert.deepEqual((await (await w.fetch("/list?prefix=runs/rt/", { headers: H })).json()).keys, [], "forget leaves no chunk");

  // M8-WP6's scale mix: every kind reaches the edge as a seeded user, git calls as v2 smart HTTP with Basic auth, a
  // push step's ref calls in order and its branch deleted, and no 5xx from the fake (it answers each kind).
  const scaleSteps = [[60, 6]];
  await post("/start", { spec: { run: "sc", n: 2, t0: Date.now() + 3_000, steps: scaleSteps, edge: `http://${w.address}:${w.port}/edge`, repo: "o/r",
    main: "a".repeat(40), users, issues: 50, firstIssue: 4, issueCap: 0, maxInFlight: 40, mix: "scale" } });
  for (let k = 0; k < 60; k++) {
    await new Promise((r) => setTimeout(r, 1_000));
    ps = await post("/progress", { run: "sc", n: 2 });
    if (ps.every((p) => p.state === "done")) break;
  }
  assert.ok(ps.every((p) => p.state === "done"), JSON.stringify(ps.map((p) => p.state)));
  const { keys: sk } = await (await w.fetch("/list?prefix=runs/sc/", { headers: H })).json();
  const sch = [];
  for (const k of sk) sch.push(JSON.parse(gunzipSync(Buffer.from(await (await w.fetch(`/get?key=${encodeURIComponent(k)}`, { headers: H })).arrayBuffer())).toString()));
  const ss = sch.flatMap((c) => c.samples), sTable = summarize(ss, scaleSteps);
  assert.ok(Math.abs(sTable[0].sentPerS - 60) <= 60 * 0.15, JSON.stringify(sTable[0]).slice(0, 300));
  // 360 commands over 2 clients, each stepping its 1,000 by 337: every kind, the 3-in-1,000 push included.
  for (const k of ["read", "graphql", "web", "comment", "push", "unref", "ci", "ls-refs", "fetch", "cmd:push", "cmd:fetch"]) assert.ok(ss.some((s) => s[1] === k), `no ${k}`);
  assert.equal(ss.filter((s) => !s[1].startsWith("cmd:") && !/^2/.test(s[3])).length, 0, JSON.stringify(sch.find((c) => c.done)?.summary?.errors));
  const slog = (await (await w.fetch("/edge/_fake/log")).json()).slice(log.length);
  assert.ok(slog.length > 0 && slog.every((e) => !e.who.startsWith("bad:")), "every scale request as a seeded user");
  // Each push is a receive-pack POST whose pack the client built (`wire.mjs` `onePack`), answered `ok`, then its branch
  // deleted over REST: as many deletes as pushes.
  const pushes = slog.filter((e) => e.method === "POST" && e.path.endsWith(".git/git-receive-pack")).length;
  assert.ok(pushes > 0 && pushes === slog.filter((e) => e.method === "DELETE" && e.path.includes("/git/refs/heads/scale/")).length, `pushes ${pushes}`);
  assert.equal((await post("/forget", { run: "sc", n: 2 })).chunks, sk.length);

  // graft-m7full8's `/start`: clients 9 and 151 of 240 refused every `begin` on their objects and nothing ran. A planted
  // refusal (`failBegin[i]`, the tries of client i it refuses) that clears on a fresh object starts every client
  // (client 3 on its first fresh object, client 1 on its second); one that never clears, on 2 of 100 clients, starts 98 (START_MIN), each sending a larger share, so the
  // fleet's offered rate is still the plan's; on 3 of 100 nothing runs.
  const many = Array.from({ length: 200 }, (_, k) => ({ login: `m${k}`, token: `ghp_secretmany${String(k).padStart(4, "0")}` }));
  const short = async (run, failBegin, n, steps) => {
    const r = await w.fetch("/start", { method: "POST", headers: H, body: JSON.stringify({ spec: { run, n, t0: Date.now() + 25_000, steps,
      edge: `http://${w.address}:${w.port}/edge`, repo: "o/r", main: "a".repeat(40), users: many, issues: 50, firstIssue: 4, issueCap: 0,
      maxInFlight: 40, deleteMerged: true, failBegin } }) });
    return { status: r.status, body: await r.json() };
  };
  const cleared = await short("rc", { 1: 6, 3: 5 }, 4, [[4, 3]]);
  assert.equal(cleared.status, 200, JSON.stringify(cleared.body));
  assert.deepEqual(cleared.body.clients, [[0, "rc-0"], [1, "rc-1.2"], [2, "rc-2"], [3, "rc-3.1"]]);
  assert.deepEqual(cleared.body.failed, []);
  await post("/forget", { run: "rc", n: 4, clients: cleared.body.clients });

  const never = { 9: 99, 51: 99 }, steps2 = [[20, 20]];
  const s2 = await short("rs", never, 100, steps2);
  assert.equal(s2.status, 200, JSON.stringify(s2.body));
  assert.equal(s2.body.started, 98);
  assert.deepEqual(s2.body.failed.map((f) => f[0]), [9, 51]);
  const c2 = s2.body.clients;
  for (let k = 0; k < 120; k++) {
    await new Promise((r) => setTimeout(r, 1_000));
    ps = await post("/progress", { run: "rs", n: 100, clients: c2 });
    if (ps.every((p) => p.state === "done")) break;
  }
  assert.equal(ps.length, 98);
  assert.ok(ps.every((p) => p.state === "done"), JSON.stringify(ps.map((p) => p.state)));
  const { keys: k2 } = await (await w.fetch("/list?prefix=runs/rs/", { headers: H })).json();
  const ch2 = [];
  for (const k of k2) ch2.push(JSON.parse(gunzipSync(Buffer.from(await (await w.fetch(`/get?key=${encodeURIComponent(k)}`, { headers: H })).arrayBuffer())).toString()));
  assert.ok(ch2.filter((c) => c.done).every((c) => c.summary.sending === 98), "each client spaced its sends over the 98 that started");
  const t2 = summarize(ch2.flatMap((c) => c.samples), steps2);
  // 98 clients at 20/98 a second each offer 20 a second; spaced over the 100 planned, the 98 would offer 19.6.
  assert.ok(Math.abs(t2[0].offeredPerS - 20) <= 20 * 0.1, JSON.stringify(t2[0]).slice(0, 200));
  await post("/forget", { run: "rs", n: 100, clients: c2 });

  const s3 = await short("rf", { 1: 99, 2: 99, 3: 99 }, 100, [[4, 3]]);
  assert.equal(s3.status, 500, JSON.stringify(s3.body));
  assert.equal(s3.body.started, 97);
  assert.ok((await post("/progress", { run: "rf", n: 100 })).every((p) => p.state === "idle"), "a refused start leaves no client armed");
});
