// LR-6's cold start (K15, `tests/m8/results/m8-wp6-plan.md`, Part 0 item 2): just before the load, one depth-1 v2
// fetch of each read network's main, one network at a time, as a user of the row. The networks were seeded by `nets`
// before the `users` step, so a shard with no client request for an hour has stopped (`WARM_FOR`) and this is its
// lapsed network's next request. Each answer is read whole. One JSON line a network to <out>/cold.jsonl, then the
// count, p50, p99 and the slowest on stdout.
//   node tests/m8/wp6/cold.mjs <edge> <out dir>
// Reads <out>/nets.json and <out>/users.json; prints no token.
import { appendFileSync, readFileSync } from "node:fs";

const [EDGE, OUT] = process.argv.slice(2);
const nets = JSON.parse(readFileSync(`${OUT}/nets.json`, "utf8")).slice(1);
const users = JSON.parse(readFileSync(`${OUT}/users.json`, "utf8")).filter((u) => u.joined !== false);
const enc = new TextEncoder();
const pkt = (lines) => enc.encode(lines.map((l) => (l === null ? "0001" : `${(enc.encode(l).length + 5).toString(16).padStart(4, "0")}${l}\n`)).join("") + "0000");
const pct = (xs, p) => { const s = [...xs].sort((a, b) => a - b); return s[Math.min(s.length - 1, Math.floor(p * s.length))]; };
const out = [];
for (const [k, n] of nets.entries()) {
  const tok = users[k % users.length].token, t = Date.now();
  let status = 0, bytes = 0, err;
  try {
    const r = await fetch(`${EDGE}/${n.repo}.git/git-upload-pack`, { method: "POST", signal: AbortSignal.timeout(300_000),
      headers: { authorization: `Basic ${btoa(`x:${tok}`)}`, "user-agent": "git/2.56.0", "git-protocol": "version=2",
        "content-type": "application/x-git-upload-pack-request" },
      body: pkt(["command=fetch", null, "no-progress", "ofs-delta", `want ${n.main}`, "deepen 1", "done"]) });
    status = r.status;
    const rd = r.body.getReader();
    for (let c; !(c = await rd.read()).done;) bytes += c.value.byteLength;
  } catch (e) { err = String(e).slice(0, 120); }
  const row = { at: new Date(t).toISOString(), repo: n.repo, status, ms: Date.now() - t, bytes, err };
  appendFileSync(`${OUT}/cold.jsonl`, JSON.stringify(row) + "\n");
  out.push(row);
}
const ok = out.filter((r) => r.status === 200), ms = ok.map((r) => r.ms);
const slow = [...out].sort((a, b) => b.ms - a.ms)[0];
console.log(JSON.stringify({ cold: { networks: out.length, ok: ok.length, p50: pct(ms, 0.5), p99: pct(ms, 0.99), slowest: slow && { repo: slow.repo, ms: slow.ms, status: slow.status } } }));
process.exitCode = ok.length === out.length ? 0 : 1;
