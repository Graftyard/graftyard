// The BF-62 load client's pure parts (`cal.mjs` runs them in each client object, `drive.mjs` on the orb, and
// `cal.test.mjs` checks them): row.mjs `split`'s command mix, the rate steps, how the load's users split over N
// clients, the per-step summary of the samples, and the client's wrangler config.

/** One command of BF-62's mix, as row.mjs `one(i)` picks it from its index `g`: 70% a comment on a seeded issue, 10%
 *  an issue opened with a comment right after (while `opened` is under `cap`; past it, a branch step, as in row.mjs),
 *  10% a branch step (ref, git tree and commit, `PATCH` ref, PR, and a merge when `g % 100 < 85`), and the rest
 *  releases with tags. Returns [kind, merge]. */
export function kindOf(g, opened, cap) {
  const r = g % 100;
  if (r < 70) return ["comment", false];
  if (r < 80 && opened < cap) return ["issue", false];
  if (r < 90) return ["branch", r < 85];
  return ["release", false];
}

/** One command of M8-WP6's scale mix (LR-6, `tests/m8/results/m8-wp6-plan.md`), by its index `g`: the shares of
 *  `scripts/cost.py`'s `workload()` per thousand requests, which are the same at 300 and 2,000 developers (API 971.6,
 *  metadata 7.8, pushes 3.1, CI jobs 11.7, fetches 5.8 a thousand), rounded so each kind has whole slots in 1,000:
 *  API reads 972 (REST repository reads, GraphQL and web pages, 6:2:2), metadata writes 8 (a comment), pushes 3 (a
 *  receive-pack push of one 40 KB commit to its own branch, then the branch deleted), CI jobs 11 (a v2 shallow fetch of
 *  main) and developer fetches 6 (an ls-refs advertisement then a fetch of main). Returns the kind. A step's rate is
 *  requests a second, so a command is one request except a push and a developer fetch (two each). */
export function scaleKind(g, merges = false) {
  const r = g % 1000;
  if (r < 972) return r % 10 < 6 ? "read" : r % 10 < 8 ? "graphql" : "web";
  // `merges` (LR-6's merge line): the last comment slot is a pull request merged, 1 in 1,000 against cost.py's 0.39,
  // so a 6-hour window holds thousands of merges for its p99.
  if (r === 979 && merges) return "merge";
  if (r < 980) return "comment";
  if (r < 983) return "push";
  if (r < 994) return "ci";
  return "fetch";
}

/** LR-6's networks (`tests/m8/results/m8-wp6-plan.md`, Part 2): which of `nets` a scale-mix read, page, CI clone or
 *  fetch with index `g` goes to, as an index into `nets`. `nets[0]` is the repository the users write to (its issues,
 *  pushes, merges and comments), `nets[1]` the linux monorepo, the rest the small networks. Of every 100: 10 to the
 *  write repository, 25 to the monorepo and 65 spread over the small networks [guess: a monorepo's depth-1 checkout is
 *  about 250 MB and a small network's about 5 MB, so CI's mean checkout comes near cost.py's 80 MB]. With one
 *  network every command goes to it. */
export function netOf(g, n) {
  if (n <= 1) return 0;
  const r = g % 100;
  if (r < 10 || n === 2 && r >= 35) return 0;
  if (r < 35) return 1;
  return n === 2 ? 0 : 2 + (Math.floor(g / 100) * 65 + (r - 35)) % (n - 2);
}

/** Writes a scale-mix command makes on average: a comment 1 and a push 2 (the push and its branch's delete), over
 *  1,000: 0.014. Reads are not counted against DEMOTE_PER_MIN. */
export const SCALE_WRITES_PER_COMMAND = (8 * 1 + 3 * 2) / 1000;
/** With merges, one comment slot is a merge's 7 writes (ref, tree, commit, `PATCH`, PR, merge, the branch's delete). */
export const scaleWritesPerCommand = (merges) => SCALE_WRITES_PER_COMMAND + (merges ? 6 / 1000 : 0);

/** The step a moment falls in: `{k, rate, from, to}` with `from`/`to` in ms on the same clock as `t0`, or null
 *  before the first step and after the last. `steps` is [[rate per second, seconds], ...]. */
export function stepAt(now, t0, steps) {
  let from = t0;
  for (const [k, [rate, seconds]] of steps.entries()) {
    const to = from + seconds * 1000;
    if (now >= from && now < to) return { k, rate, from, to };
    from = to;
  }
  return null;
}

/** The load's whole length in ms. */
export const stepsMs = (steps) => steps.reduce((s, [, seconds]) => s + seconds * 1000, 0);

/** Client `i` of `n`'s users: every n-th from i, so each user is in exactly one client and the clients' shares differ
 *  by at most one. Each user's write rate is then the client's rate over its users. */
export const usersFor = (i, n, users) => users.filter((_, k) => k % n === i);

/** The per-user write rate a plan reaches, in writes a minute, against DEMOTE_PER_MIN (60 committed writes a minute
 *  by one actor on one group, `crates/raft/src/admit.rs`): `rate` commands a second spread evenly over `users`, at
 *  `writes` writes a command. The driver refuses a plan at or above DEMOTE_PER_MIN, so every command stays Human. */
export const perUserPerMin = (rate, users, writes) => (rate * writes * 60) / users;

/** Writes a command makes on average under the mix once the issue cap is spent (the most it makes): comment 1, branch
 *  step 5 (ref, tree, commit, `PATCH` ref, PR) plus a merge on 15 of every 20, release 1. 1.95. */
export const WRITES_PER_COMMAND = 0.7 * 1 + 0.15 * 6 + 0.05 * 5 + 0.1 * 1;
/** With `deleteMerged`, each branch step also deletes its head branch, merged or not (graft-m7full2's 14,735 kept
 *  branches): 0.2 more, 2.15. */
export const writesPerCommand = (deleteMerged) => WRITES_PER_COMMAND + (deleteMerged ? 0.2 : 0);

/** The steps a load may run under its stop (the lead's GO for the third calibration row, 2026-12-07): `spent` is the
 *  prefix meter's total since the row's start, users and install included, and each kept step adds its commands at
 *  `usdPerM` dollars a million (run 7's $189). Steps are dropped from the top, the last and fastest, until `spent` plus
 *  the kept steps comes in under `stop`. */
export function fitSteps(steps, spent, stop, usdPerM) {
  const cost = ([rate, seconds]) => (rate * seconds * usdPerM) / 1e6;
  const kept = [...steps], dropped = [];
  const projected = () => spent + kept.reduce((s, x) => s + cost(x), 0);
  while (kept.length && projected() >= stop) dropped.unshift(kept.pop());
  return { kept, dropped, projected: +projected().toFixed(2) };
}

/** BF-62's full row (`drive.mjs`, UNTIL=dropped): the marks of the parent's split as the watch first saw them, in ms
 *  (`split` for `MetaSplit`, `seed` for `MetaSeed`, `dropped` for `MetaDropped`, each null until seen), updated from
 *  the leader's split state `st` (`SplitState`: `child`, `seed`, `dropped`) read at `now`. The stage is `load` until
 *  the seed and `restore` from it; the load is due to stop `afterMs` after `MetaDropped`. A state read that failed
 *  (`st` null) changes no mark. */
export function untilDropped(marks, st, now, afterMs) {
  const seen = (was, on) => was ?? (on ? now : null);
  const m = { split: seen(marks.split, st?.child), seed: seen(marks.seed, st?.seed), dropped: seen(marks.dropped, st?.dropped) };
  return { marks: m, stage: m.seed === null ? "load" : "restore", stop: m.dropped !== null && now - m.dropped >= afterMs };
}

/** How far a slim pass has gone through the seeded rows, 0 to 1, from its cursor (`SlimCursor`: `table`, the index in
 *  `SLIM_TABLES`, and `last`, the last key it slimmed): the seeded rows are comments (table 1) keyed 2^40 + k for
 *  k below `rows` (`seedrows.mjs`), and the tables before and after them hold a few hundred rows at most. */
export function slimShare(cursor, rows) {
  if (!cursor) return 0;
  if (cursor.done || cursor.table > 1) return 1;
  if (cursor.table < 1) return 0;
  const k = Number(cursor.last?.[0]?.Int ?? 2 ** 40) - 2 ** 40;
  return Math.min(1, Math.max(0, k / rows));
}

/** The slim stage's projected spend: `spent` dollars since it began, over the share of the pass done (`slimShare`).
 *  Null below `minShare`, where one meter read is most of the figure. */
export const slimProjected = (spent, share, minShare = 0.05) => (share >= minShare ? +(spent / share).toFixed(2) : null);

/** A feed cursor's entry index (`graftyard_git::feed::FeedCursor`: base64url of a version byte, the group's 8 bytes
 *  and the index's 8, big-endian), or null for anything else. */
export function cursorIndex(c) {
  if (typeof c !== "string") return null;
  const b = Buffer.from(c, "base64url");
  return b.length === 17 && b[0] === 1 ? Number(b.readBigUInt64BE(9)) : null;
}

/** One poll of BF-62's feed follower (`row.mjs follow`, the lead's ruling, 2026-12-09): from the cursor it held
 *  (`was`) and the poll's answer (`status`, its `cursor`), the cursor it holds next, the entries the poll moved past
 *  (`behind`), and whether it pages: a 410 (the cursor fell below every ring), or more than `pageAt` entries since the
 *  last poll (half of FEED_RING's 10,000: the spacing, not the split, nearly made a 410). Any other answer keeps the
 *  cursor for the next poll. */
export function followPoll(was, status, next, pageAt = 5_000) {
  const a = cursorIndex(was), b = cursorIndex(next);
  if (status === 200 && a !== null && b !== null) {
    const behind = b - a;
    return { cursor: next, behind, gone: false, page: behind > pageAt ? `${behind} entries since the last poll, past ${pageAt}` : null };
  }
  return { cursor: was, behind: null, gone: status === 410, page: status === 410 ? "the followed cursor got 410" : null };
}

/** The reason a 5xx or 429 names, as the edge words it (`api::read_failed`, `graftyard_lookup`): `shed` (every member
 *  shed the read: `overloaded`), `tierOff` (every member declined a read the leader never serves), `unanswered` (the
 *  leader answered no read index), `noLeader`, `warming` (the git cache), `admission` (a 429 or the leader's `full`),
 *  `timeout` (status 0), or `other`. */
export function shedReason(message) {
  const m = String(message ?? "");
  if (/declined a read the leader never serves/.test(m)) return "tierOff";
  // F173's `unanswered` names OVERLOADED too (`graftyard_lookup::unanswered_why`), so it is read before `shed`.
  if (/unanswered|answered no (member's )?read/i.test(m)) return "unanswered";
  if (/shed the read: overloaded|overloaded/.test(m)) return "shed";
  if (/no leader|has no leader/i.test(m)) return "noLeader";
  if (/warming/.test(m)) return "warming";
  if (/rate limit|admission|retry after/i.test(m)) return "admission";
  if (/abort|timeout|timed out/i.test(m)) return "timeout";
  return "other";
}

/** Every client's `refused` counts (`step\tcall\tstatus\treason`) as one table: per step, the 503s and 429s by call
 *  and by reason, and their rate over the step's seconds. */
export function refusedTable(summaries, steps) {
  const out = steps.map(([rate, seconds], k) => ({ step: k, rate, seconds, s503: 0, s429: 0, other5xx: 0, byCall: {}, byReason: {} }));
  for (const s of summaries) for (const [key, n] of Object.entries(s.refused ?? {})) {
    const [k, call, status, reason] = key.split("\t");
    const row = out[Number(k)];
    if (!row) continue;
    if (status === "503") row.s503 += n; else if (status === "429") row.s429 += n; else row.other5xx += n;
    row.byCall[`${call} ${status}`] = (row.byCall[`${call} ${status}`] ?? 0) + n;
    row.byReason[`${reason} ${status}`] = (row.byReason[`${reason} ${status}`] ?? 0) + n;
  }
  for (const row of out) row.per503S = +(row.s503 / row.seconds).toFixed(2);
  return out;
}

/** BF-62's rerun early abort (the lead's ruling, 2026-12-13; `tests/m7/results/f334-front-plan.md`, "The BF-62
 *  full-size rerun"), judged once, ABORT_AFTER_MIN (10) into the load, over the load so far. `leaders` is each leader
 *  (`site@term`) the watch saw, in order, the first being the one the load started on; `calls` and `failed` are the
 *  clients' calls and those that failed at the server (5xx, 429, no answer); `confirms` is each leader `Events`
 *  entry's storage confirm in ms (`Trace::EntryConfirm`); `trips` is each `STEP_DOWN` trip's cause. Returns the
 *  reasons to abort, empty when the load goes on. The full row plans no transfer, so every leader change counts. */
export function earlyAbort({ leaders, calls, failed, confirms, trips }) {
  const why = [];
  if (leaders.length - 1 > 2) why.push(`${leaders.length - 1} leader changes`);
  if (!calls) why.push("no calls");
  else if ((calls - failed) / calls < 0.9) why.push(`answered ${(((calls - failed) / calls) * 100).toFixed(1)}%`);
  const p50 = pct(confirms, 0.5);
  if (p50 !== null && p50 > 500 && trips.includes("Confirm")) why.push(`confirm p50 ${p50} ms with a Confirm step-down`);
  return why;
}

/** The rolling guard of BF-62's next full row (the lead's ruling, 2026-12-13, after the rerun on graft-m7full2), judged
 *  on every watch from the 10-minute check on, over the last `win` ms (10 minutes) on the member clock, `now`:
 *  - more than 4 leader changes: `leaders` is `[site@term, member ms first seen leading]`, the first the load started
 *    on, and a change is one first seen in the window;
 *  - answered under 85% of at least 1,000 calls: `answered` is `[member ms, calls, failed]` samples of the clients'
 *    running counts (monotone), the window's share from the last sample at or before its start;
 *  - a `Confirm` step-down in the window with the window's confirm p50 over 500 ms: `confirms` `[member ms, ms]`,
 *    `trips` `[member ms, cause]`;
 *  - `PATCH git/refs` p50 over 10 s over at least 50 PATCHes: `patches` `[member ms, ms]`, by its end (the rerun's
 *    rose from 4.6 s at 19:28 to 120 s by 19:38 while every other line held).
 *  Returns the reasons to stop, with the window's figures. The orb's clock is converted before the call: the rerun's
 *  ran 89.5 s ahead of the members'. */
export function rollingGuard({ now, win = 600_000, leaders, answered, confirms, trips, patches }) {
  const from = now - win, inWin = ([at]) => at > from && at <= now, why = [];
  const changes = leaders.filter(([, at], i) => i > 0 && at > from && at <= now).map(([k]) => k);
  if (changes.length > 4) why.push(`${changes.length} leader changes in 10 min`);
  const base = [...answered].reverse().find(([at]) => at <= from) ?? answered[0], top = answered.at(-1);
  const calls = top && base ? top[1] - base[1] : 0, failed = top && base ? top[2] - base[2] : 0;
  const share = calls ? (calls - failed) / calls : null;
  if (calls >= 1000 && share < 0.85) why.push(`answered ${(share * 100).toFixed(1)}% in 10 min`);
  const confirmP50 = pct(confirms.filter(inWin).map(([, ms]) => ms), 0.5);
  if (trips.some((t) => inWin(t) && t[1] === "Confirm") && confirmP50 > 500) why.push(`confirm p50 ${confirmP50} ms with a Confirm step-down in 10 min`);
  const ps = patches.filter(inWin).map(([, ms]) => ms), patchP50 = pct(ps, 0.5);
  if (ps.length >= 50 && patchP50 > 10_000) why.push(`PATCH git/refs p50 ${(patchP50 / 1000).toFixed(1)} s in 10 min`);
  return { why, changes, calls, failed, answered: share === null ? null : +(share * 100).toFixed(1), confirmP50, patches: ps.length, patchP50 };
}

/** The pre-load placement gate (`tests/m7/wp4/placement.mjs`; the lead's ruling, 2026-12-14, after graft-m7full5's
 *  site 0 seeded at 9.3 s a batch against 3.3 and 2.6 s and then led the load at about 600 commands a minute). `p50s`
 *  is each site's `/bench_seed` batch p50 in ms, by site. A site is slow when its p50 is over `margin` (15%) above the
 *  fastest site's: the leader's commit rate followed its site's seed p50 on three rows (2.88 s, 1,005 commands a
 *  minute; 3.92 s, 809; 9.30 s, 605), and only the first held 90% answered at 50 a second, so a home 22% over the
 *  fastest already costs the row (graft-m7full6).
 *  `p90s`, when given, is the same batches' p90: a site whose p90 is over `tail` (2) times the lowest site's is slow
 *  too, whatever its p50, and is never the fastest. graft-m7full19's site 2 seeded at the lowest p50 (2,773 ms) with a
 *  p90 of 14,542 ms (47 batches over 8 s, against 2 and 2 on the other sites), the gate moved home and leader there,
 *  and that leader's storage held its entries for 20 to 57 s at a time under load (`tests/m7/results/bf62-m7full19.md`).
 *  The worst p90 over the lowest on m7full12 to m7full18 was 1.68 (m7full14). `move` is the fastest site, when a slow
 *  site is the group's home or its leader; null otherwise. */
export function placementGate(p50s, home, leader, margin = 0.15, p90s = null, tail = 2) {
  const sites = Object.keys(p50s).map(Number);
  const low90 = p90s ? Math.min(...sites.map((s) => p90s[s])) : null;
  const tailSlow = (s) => p90s !== null && p90s[s] > tail * low90;
  const fastest = sites.filter((s) => !tailSlow(s)).sort((a, b) => p50s[a] - p50s[b])[0] ?? null;
  const slow = sites.filter((s) => tailSlow(s) || p50s[s] > (1 + margin) * p50s[fastest]);
  const move = slow.some((s) => s === home || s === leader) ? fastest : null;
  return { slow, fastest, move };
}

/** `Trace::StepDown`'s cause code (`workers/site/src/host.rs`, `step_down_code`) by name. */
export const STEP_DOWN_WHY = { 1: "CommitErrors", 2: "Confirm", 3: "LoopLag" };

export const pct = (xs, p) => { const s = [...xs].sort((a, b) => a - b); return s.length ? s[Math.min(s.length - 1, Math.floor(p * s.length))] : null; };

/** The per-step table from every client's samples. A sample is `[start ms, kind, ms, status, step]`; `cmd:<kind>`
 *  samples are whole commands (status is the last call's), others single calls, and `skipped` a command the client
 *  could not send because it already held its most in flight. Per step: commands offered (sent plus skipped), sent and
 *  answered a second, the calls' p50 and p99 by kind, and the codes by kind. */
export function summarize(samples, steps) {
  return steps.map(([rate, seconds], k) => {
    const mine = samples.filter((s) => s[4] === k);
    const cmds = mine.filter((s) => s[1].startsWith("cmd:")), skipped = mine.filter((s) => s[1] === "skipped").length;
    const byKind = {};
    for (const [, kind, ms, code] of mine) {
      if (kind === "skipped") continue;
      const b = (byKind[kind] ??= { n: 0, ms: [], codes: {} });
      b.n++; b.ms.push(ms); b.codes[code] = (b.codes[code] ?? 0) + 1;
    }
    const calls = mine.filter((s) => s[1] !== "skipped" && !s[1].startsWith("cmd:"));
    const code = (c) => calls.filter((s) => s[3] === c).length;
    return {
      step: k, rate, seconds, offeredPerS: +((cmds.length + skipped) / seconds).toFixed(1), sentPerS: +(cmds.length / seconds).toFixed(1),
      okPerS: +(cmds.filter((s) => /^2/.test(s[3])).length / seconds).toFixed(1), skipped,
      calls: calls.length, s503: code("503"), s429: code("429"), s5xx: calls.filter((s) => /^5/.test(s[3])).length, failed: code("0"),
      kinds: Object.fromEntries(Object.entries(byKind).sort().map(([kind, b]) => [kind, { n: b.n, p50: pct(b.ms, 0.5), p99: pct(b.ms, 0.99), codes: b.codes }])),
    };
  });
}

/** The client's wrangler config: `name` is `<prefix>-load`, so the row's teardown deletes it with the prefix, and its
 *  bucket the same. nodejs_compat: Load34's `Slots` module imports `../rest/wire.mjs`, which uses node:buffer.
 *  global_fetch_strictly_public: the edge is reached through the front door, as a client reaches it. */
export function config({ name, main = "cal.mjs", bucket = name, flags = ["nodejs_compat", "global_fetch_strictly_public"] }) {
  return {
    name, main, compatibility_date: "2026-10-01", compatibility_flags: flags, workers_dev: true, preview_urls: false,
    limits: { cpu_ms: 300_000, subrequests: 10_000_000 },
    durable_objects: { bindings: [{ name: "LOAD", class_name: "Bf62Load" }] },
    r2_buckets: [{ binding: "BUCKET", bucket_name: bucket }],
    migrations: [{ tag: "v1", new_sqlite_classes: ["Bf62Load"] }],
    observability: { enabled: true },
  };
}
