// LR-7's soak load, its pure parts (`tests/m8/results/m8-wp7-plan.md`): what one minute sends, and how a window of
// minutes is judged. `soak.mjs` runs them in its Durable Object; `bed.mjs` checks the verdict against planted faults.

/** The plan's rates a second, per journey ("The load"). */
export const RATES = { read: 2, write: 1, web: 1 };
/** A minute is bad when more than this share of a journey's requests fail (`crates/release/src/traffic.rs`, `bad`;
 *  `cli/src/alerts.rs`, `bad_minutes`). */
export const BAD_SHARE = 0.05;
/** Fewer requests than this in a minute and one failure is more than 5%: the plan sends at least 60 a journey. */
export const MIN_REQ = 60;
/** A CI push's job counts bad when it has not started this long after the push [guess: a free runner polls within
 *  seconds, and BF-54's job starts measured well under it]. */
export const JOB_START_S = 300;

const REST = ["issue", "pulls", "commits"];
const WEB = ["repo", "pulls", "pull"];

/** Minute `m`'s commands, `{at, journey, kind}` with `at` in ms from the minute's start, evenly spaced per journey.
 *  Reads: REST, GraphQL and `ls-refs` in turn, with a shallow clone every 30 s. Writes: a push to its own branch first
 *  (deleted after), comments and issue edits in turn; every `every.pr` minutes one PR (pushed, opened, merged, its
 *  branch deleted) and every `every.ci` minutes, `every.ciAt` minutes in, one CI push whose workflow run the job reader
 *  follows. Web: three `graft-front` pages in turn. A shorter `minuteMs` (the bed) scales the counts with it. */
export function minutePlan(m, minuteMs = 60_000, rates = RATES, every = { pr: 10, ci: 10, ciAt: 5 }) {
  const s = minuteMs / 1000, out = [];
  const add = (journey, n, kind) => { for (let k = 0; k < n; k++) out.push({ at: Math.floor(((k + 0.5) * minuteMs) / n), journey, kind: kind(k, n) }); };
  const clones = Math.max(1, Math.round(s / 30));
  add("read", Math.round(rates.read * s), (k, n) => (k % Math.floor(n / clones) === 0 ? "clone" : k % 3 === 0 ? "ls-refs" : k % 3 === 1 ? "graphql" : `rest:${REST[Math.floor(k / 3) % REST.length]}`));
  add("write", Math.round(rates.write * s), (k) => (k === 0 ? "push" : k === 1 && m % every.pr === 0 ? "pr" : k === 2 && m % every.ci === every.ciAt % every.ci ? "ci-push" : k % 2 ? "comment" : "issue-edit"));
  add("web", Math.round(rates.web * s), (k) => `web:${WEB[k % WEB.length]}`);
  return out.sort((a, b) => a.at - b.at);
}

/** Whether one answer counts against its journey: a 5xx, as the edge's `bad`, or no answer at all (status 0). */
export const failed = (status) => status === 0 || status >= 500;

/** One minute is bad when more than BAD_SHARE of its requests failed. */
export const badMinute = (n, bad) => n > 0 && bad / n > BAD_SHARE;

/** The window's verdict from per-minute rows `{minute, journey, n, bad}`: per journey the minutes seen, the bad ones,
 *  and the thin ones (under `minReq` requests). The web budget covers web pages, Actions job starts (`job-start`) and
 *  webhook first attempts (`hook`), so `budget.web` is the union of their bad minutes (`design/DESIGN.md`, Downtime,
 *  SLOs). `allowed` is the window's whole bad minutes per budget (the plan's 0, 2 and 4 for 3 days). */
export function judge(rows, { minReq = MIN_REQ, allowed = { read: 0, write: 2, web: 4 } } = {}) {
  const by = {};
  for (const r of rows) {
    const j = (by[r.journey] ??= { minutes: 0, n: 0, bad: 0, badMinutes: [], thin: 0 });
    j.minutes++; j.n += r.n; j.bad += r.bad;
    if (badMinute(r.n, r.bad)) j.badMinutes.push(r.minute);
    if (r.n < minReq && !["job-start", "hook"].includes(r.journey)) j.thin++;
  }
  const union = (...js) => [...new Set(js.flatMap((j) => by[j]?.badMinutes ?? []))].sort((a, b) => a - b);
  const budget = { read: union("read"), write: union("write"), web: union("web", "job-start", "hook") };
  const pass = Object.fromEntries(Object.entries(budget).map(([k, v]) => [k, v.length <= allowed[k]]));
  return { journeys: by, budget, pass, allowed };
}

/** A CI push's job-start row: bad when its job had not started JOB_START_S after the push, or never started and the
 *  limit has passed by `now`; `null` while it may still start. */
export function jobStart({ pushedAt, startedAt }, now, limitS = JOB_START_S) {
  const limit = pushedAt + limitS * 1000;
  if (startedAt != null) return { bad: startedAt > limit, ms: startedAt - pushedAt };
  return now > limit ? { bad: true, ms: null } : null;
}

/** The Worker's wrangler config. */
export function config({ name, main = "soak.mjs" }) {
  return {
    name, main, compatibility_date: "2026-10-01", compatibility_flags: ["nodejs_compat", "global_fetch_strictly_public"],
    workers_dev: true, preview_urls: false, limits: { cpu_ms: 300_000 },
    durable_objects: { bindings: [{ name: "SOAK", class_name: "SoakLoad" }] },
    migrations: [{ tag: "v1", new_sqlite_classes: ["SoakLoad"] }],
    observability: { enabled: true },
  };
}
