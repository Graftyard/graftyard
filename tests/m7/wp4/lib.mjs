// Shared by BF-62's hosted drivers on graft-m7w4 (`tests/m7/results/m7-wp4-bf62.md`): raw member calls through the
// install's own tools edge (tests/m1/wp7/edge.ts), the edge's API under m7w's PAT, and `scan`, which refuses a log
// line holding a token. Self-contained: no other install's files. Environment: M7W4 (the install's dir, default
// ~/.graft-m7w4), P (the install's prefix, default graft-m7w4; run 7 is graft-m7w7), GRAFT_EDGE, GRAFT_TOOLS_EDGE.
import { appendFileSync, readFileSync } from "node:fs";

export const W = process.env.M7W4 ?? `${process.env.HOME}/.graft-m7w4`;
export const PREFIX = process.env.P ?? "graft-m7w4";
export const EDGE = process.env.GRAFT_EDGE;
export const TOOLS = process.env.GRAFT_TOOLS_EDGE;
const TOOLS_TOKEN = readFileSync(`${W}/tools.token`, "utf8").trim();
export const ROW = `${W}/row`;
export const PAT = readFileSync(`${ROW}/m7w.pat`, "utf8").trim();
export const seed = JSON.parse(readFileSync(`${ROW}/seed.json`, "utf8"));
export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const secrets = [TOOLS_TOKEN, PAT, readFileSync(`${W}/bed.token`, "utf8").trim()];
export function scan(line) {
  if (secrets.some((s) => line.includes(s)) || /gh[pousr]_[A-Za-z0-9]{36}/.test(line)) throw new Error("a secret reached a log line");
  return line;
}
export const log = (m) => console.log(scan(`${new Date().toISOString()} ${m}`));
export const row = (file, v) => appendFileSync(file, scan(JSON.stringify(v)) + "\n");

async function post(url, body, headers, timeout) {
  for (let i = 0; ; i++) {
    try {
      const r = await fetch(url, { method: "POST", body: JSON.stringify(body), headers: { "content-type": "application/json", ...headers }, signal: AbortSignal.timeout(timeout) });
      const t = await r.text();
      if (!r.ok) throw new Error(`${r.status} ${t.slice(0, 200)}`);
      return JSON.parse(t);
    } catch (e) {
      if (i >= 3) throw e;
      await sleep(1500 * (i + 1));
    }
  }
}
/** One raw call to a member of `chain` on `site` (first generation's object unless `doName`): `{status, v}`.
 *  MEMBER_FRONT: a local bed's front (`tests/m7/wp4/load/bed.sh`), whose `/m` makes the same call in local workerd. */
const FRONT = process.env.MEMBER_FRONT;
async function bedMember(chain, site, path, body, deadline, doName) {
  const q = new URLSearchParams({ site, chain, path, ...(doName ? { name: doName } : {}) });
  const r = await fetch(`${FRONT}/m?${q}`, { method: body === undefined ? "GET" : "POST", body: body === undefined ? undefined : JSON.stringify(body),
    headers: { "content-type": "application/json" }, signal: AbortSignal.timeout(deadline + 30_000) });
  const t = await r.text();
  let v = t; try { v = JSON.parse(t); } catch { /* text body */ }
  return { status: r.status, v };
}
export const member = (chain, site, path, body, deadline = 30_000, doName = undefined) => FRONT
  ? bedMember(chain, site, path, body, deadline, doName)
  : post(`${TOOLS}/member`, { chain, site, path, body, deadline, gen: 1, do_name: doName }, { authorization: `Bearer ${TOOLS_TOKEN}` }, deadline + 30_000);
/** Each site's current voter object of `chain`, from the newest committed config any first-generation member
 * reports: a voter replaced since the group was made has a later generation's name (`repo:<r>#5#f1`). */
const VOTERS = new Map();
export async function voters(chain, fresh = false) {
  const c = VOTERS.get(chain);
  if (c && !fresh && Date.now() - c.at < 60_000) return c.names;
  const sts = await Promise.all([0, 1, 2].map((s) => member(chain, s, "/status", undefined, 15_000).then((r) => r.v, () => null)));
  const newest = sts.filter((st) => st?.config?.config?.normal?.voters).sort((a, b) => b.config.index - a.config.index)[0];
  const names = newest ? Object.fromEntries(newest.config.config.normal.voters.map((v) => [v.site, v.do_name])) : {};
  VOTERS.set(chain, { at: Date.now(), names });
  return names;
}
/** `member` on the site's current voter. */
export async function voter(chain, site, path, body, deadline = 30_000) {
  const names = await voters(chain);
  try { return await member(chain, site, path, body, deadline, names[site]); }
  catch (e) { VOTERS.delete(chain); throw e; }
}
/** A voter's trace rows pushed since the last pull, in push order (`/trace?after=`), and the cursor moved past them:
 *  `cur[site]` is `{after, since}`. A pull by stamp (`since`, the last row's time) lost rows stamped before a row
 *  already read, such as an entry's confirm stamped at its sync (the rerun of BF-62's full row). A build without
 *  `after` answers `since` with an array, so both go. A voter whose isolate reset counts its pushes from 0 again, so a
 *  count below the cursor pulls from 0. Throws the voter's answer when it is neither. */
export async function traceRows(chain, site, cur, kinds, deadline = 30_000) {
  const c = (cur[site] ??= { after: 0, since: 0 });
  const pull = async (after) => (await voter(chain, site, `/trace?after=${after}&since=${c.since}&kinds=${kinds}`, undefined, deadline)).v;
  let v = await pull(c.after);
  if (v && Array.isArray(v.rows) && v.pushed < c.after) v = await pull(0);
  const rows = Array.isArray(v) ? v : Array.isArray(v?.rows) ? v.rows : null;
  if (!rows) throw new Error(String(typeof v === "string" ? v : JSON.stringify(v)).slice(0, 120));
  if (!Array.isArray(v)) c.after = v.pushed;
  if (rows.length) c.since = Math.max(c.since, ...rows.map((r) => r[0]));
  return rows;
}
export async function statuses(chain) {
  return Promise.all([0, 1, 2].map((s) => voter(chain, s, "/status", undefined, 15_000).then((r) => ({ site: s, ...r.v }), (e) => ({ site: s, error: String(e).slice(0, 100) }))));
}
export async function leaderOf(chain) {
  for (let i = 0; i < 30; i++) {
    const l = (await statuses(chain)).filter((s) => s.role === "leader").sort((a, b) => b.term - a.term)[0];
    if (l) return l.site;
    await sleep(1000);
  }
  throw new Error(`no leader for ${chain}`);
}
/** The edge's API as m7w: `{status, body, ms}`; `path` starts with /api/. */
export async function api(method, path, body, extra = {}) {
  const t0 = Date.now();
  try {
    const r = await fetch(`${EDGE}${path}`, { method, headers: { authorization: `token ${PAT}`, accept: "application/vnd.github+json",
      "user-agent": "graftyard-m7w4", ...(body ? { "content-type": "application/json" } : {}), ...extra },
      body: body && JSON.stringify(body), signal: AbortSignal.timeout(120_000) });
    const t = await r.text();
    let b; try { b = t ? JSON.parse(t) : null; } catch { b = t.slice(0, 300); }
    // A test edge's stages (`server-timing`), the member tries of each spread read (`x-graft-spread`, `gate-trace`)
    // and its read trace (`x-graft-trace`), so a slow reply names where it waited.
    const timing = Object.fromEntries(["server-timing", "x-graft-spread", "x-graft-trace"]
      .map((h) => [h, r.headers.get(h)]).filter(([, v]) => v));
    return { status: r.status, body: b, ms: Date.now() - t0, timing };
  } catch (e) {
    return { status: 0, body: String(e).slice(0, 200), ms: Date.now() - t0 };
  }
}
