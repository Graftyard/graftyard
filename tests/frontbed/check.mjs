// F334 P1's hard lines on the front bed (`tests/m7/results/f334-front-plan.md`, phase 1, (b) and (c)):
//   (b) every repository command the edge committed through a front (`frontCommit` lines with `via: "front"`, which an
//       edge with FRONT_AUDIT=1 logs) answered the edge exactly what the leader answers for that request id when asked
//       afterwards: the leader's `/outcome_by_request` with the same body renders `done` again from its `request` row,
//       and the two are compared as JSON values: `ok.index` and `ok.out` (the client's reply and the command's output),
//       or `refused`. `ok.ack` (timestamps) is the commit's record, not the reply, and is left out.
//       The leader renders that answer from its fold now, not at the commit, so a reply whose resource a later command
//       changed differs only there: an issue the load comments on right after opening it re-renders with `comments`
//       1 and a later `updated_at`. Such a mismatch counts as `moved`, never `equal`, and only when every differing
//       field is one of MOVES and the leader's `comments` is not below the client's. VIA=direct checks the edge's
//       direct commits instead (`run.sh audit`), the control that shows the same `moved` without a front.
//   (c) zero `dup` rows on every voter (`/audit` `dupRows`, BF-12's double-apply count).
//   (d) with READBACK=1, every comment or issue a client was answered 201 for, through the front or direct, reads back
//       200 from the edge with the same body text (the reset arm's "acknowledged comments all read back").
// Prints one JSON line and exits 1 when any line fails.
//   MEMBER_FRONT=http://127.0.0.1:8851 M7W4=$B/k node tests/frontbed/check.mjs $B/dev.log [CHAIN]
import { readFileSync } from "node:fs";
import { voter, leaderOf, api } from "../m7/wp4/lib.mjs";

const [log, CHAIN = "repo:65536"] = process.argv.slice(2);
const lines = readFileSync(log, "utf8").split("\n").filter((l) => l.includes('"frontCommit"'));
const commits = lines.map((l) => JSON.parse(l.slice(l.indexOf("{")))).map((x) => x.frontCommit).filter((c) => c.chain === CHAIN);
const via = {};
for (const c of commits) via[c.via] = (via[c.via] ?? 0) + 1;
const leader = await leaderOf(CHAIN);
// `out.issue.authz` says where the leader took the owner's `Authz` for its render (`leader-render`): `dep` on a first
// send, `render` when asked by request id with the edge's whole render. The edge never sends it to a client
// (`workers/edge/src/api.rs`, `authz_source`), so it is the one field left out; the client's reply is in `out`.
const reply = (d) => {
  if (!d?.ok) return d?.refused ? { refused: d.refused } : { other: d };
  const out = structuredClone(d.ok.out);
  if (out?.issue) delete out.issue.authz;
  return { index: d.ok.index, out };
};
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
let checked = 0, equal = 0, notDone = 0, asked = 0;
const fields = {};
const diffs = [];
const VIA = process.env.VIA ?? "front";
const MOVES = new Set(["comments", "updated_at"]);
let moved = 0;
for (const c of commits.filter((c) => c.via === VIA && c.r.ok)) {
  checked++;
  const r = await voter(CHAIN, leader, "/outcome_by_request", JSON.parse(c.body), 30_000).catch((e) => ({ v: { error: String(e) } }));
  asked++;
  if (!r.v?.done) { notDone++; diffs.push({ rid: JSON.parse(c.body).rid, leader: r.v }); continue; }
  if (same(reply(c.r.ok), reply(r.v.done))) equal++;
  else {
    // Which top-level fields of the reply body differ, by name, over every mismatch.
    const fb = c.r.ok?.ok?.out?.issue?.reply?.body ?? {}, lb = r.v.done?.ok?.out?.issue?.reply?.body ?? {};
    const keys = [...new Set([...Object.keys(fb), ...Object.keys(lb)])].filter((k) => !same(fb[k], lb[k])).sort().join(",");
    const other = !same({ ...reply(c.r.ok), out: null }, { ...reply(r.v.done), out: null }) || !same(
      { ...c.r.ok?.ok?.out?.issue?.reply, body: null }, { ...r.v.done?.ok?.out?.issue?.reply, body: null });
    fields[keys + (other ? "+other" : "")] = (fields[keys + (other ? "+other" : "")] ?? 0) + 1;
    if (!other && keys && keys.split(",").every((k) => MOVES.has(k)) && (lb.comments ?? 0) >= (fb.comments ?? 0)) moved++;
  }
  if (!same(reply(c.r.ok), reply(r.v.done)) && diffs.length < 5) diffs.push({ rid: JSON.parse(c.body).rid, front: JSON.stringify(reply(c.r.ok)).slice(0, 300), leader: JSON.stringify(reply(r.v.done)).slice(0, 300) });
}
const dup = [];
for (const s of [0, 1, 2]) {
  const a = await voter(CHAIN, s, "/audit", undefined, 120_000).catch((e) => ({ v: { error: String(e) } }));
  dup.push(a.v?.dupRows ? a.v.dupRows.length : `error: ${JSON.stringify(a.v).slice(0, 120)}`);
}
let readback = null;
if (process.env.READBACK === "1") {
  readback = { acked: 0, read: 0, missing: [] };
  const acked = commits.map((c) => c.r.ok?.ok?.out?.issue?.reply).filter((r) => r?.status === 201 && r.body?.url);
  for (const r of acked) {
    readback.acked++;
    const g = await api("GET", new URL(r.body.url).pathname, undefined).catch((e) => ({ status: 0, body: String(e) }));
    if (g.status === 200 && g.body?.body === r.body.body) readback.read++;
    else if (readback.missing.length < 5) readback.missing.push({ url: r.body.url, status: g.status });
  }
}
const pass = checked > 0 && equal + moved === checked && dup.every((d) => d === 0) && (!readback || readback.read === readback.acked);
console.log(JSON.stringify({ chain: CHAIN, via, checked, equal, moved, notDone, fields, dup, readback, pass, diffs: diffs.slice(0, 5) }));
process.exit(pass ? 0 : 1);
