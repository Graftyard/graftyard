// F229 line 6.4's pinned clone, retried while the edge answers 503 (the lead's ruling of 2026-12-06, after run 5's
// three pinned clones got 503 one second after their shards were torn down, and no log line kept why). git never shows
// a 503's body, so the clone goes through a loopback proxy that forwards every request to the edge as git sent it and
// records each non-2xx answer: its status, the first 300 bytes of its body, the path and the time. A clone with a 503
// is tried again, 5, 10, 20 then 30 s apart, until `budgetMs` (90 s) since its first try has passed; any other failure
// ends it. A clone that succeeds after retries passes, with its attempts recorded.
import { execFile } from "node:child_process";
import { createServer } from "node:http";
import { promisify } from "node:util";

const run = promisify(execFile);
const HOP = new Set(["host", "connection", "content-length", "transfer-encoding", "expect", "keep-alive"]);

// A loopback proxy to `edge`, and the non-2xx answers it saw.
async function proxy(edge) {
  const seen = [];
  const server = createServer((req, res) => {
    const parts = [];
    req.on("data", (c) => parts.push(c));
    req.on("end", async () => {
      const headers = Object.fromEntries(Object.entries(req.headers).filter(([k]) => !HOP.has(k)));
      const body = parts.length ? Buffer.concat(parts) : undefined;
      try {
        const r = await fetch(`${edge}${req.url}`, { method: req.method, headers, body, signal: AbortSignal.timeout(300_000) });
        const buf = Buffer.from(await r.arrayBuffer());
        if (r.status >= 300) {
          seen.push({ at: new Date().toISOString(), status: r.status, path: req.url.split("?")[0],
            body: buf.subarray(0, 300).toString("latin1").replace(/[^\x20-\x7e]/g, " ") });
        }
        // fetch has already decoded the body, so its encoding and length go.
        const out = [...r.headers].filter(([k]) => !HOP.has(k) && k !== "content-encoding");
        res.writeHead(r.status, Object.fromEntries(out));
        res.end(buf);
      } catch (e) {
        seen.push({ at: new Date().toISOString(), status: null, path: req.url.split("?")[0], body: String(e).slice(0, 300) });
        res.writeHead(502);
        res.end();
      }
    });
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  // `closeAllConnections`: git's idle keep-alive sockets would hold `close` open.
  return { url: `http://127.0.0.1:${server.address().port}`, seen,
    close: () => new Promise((r) => { server.close(r); server.closeAllConnections(); }) };
}

// `git clone --mirror` of `${edge}${path}` into `dir`, with `config` as `-c` pairs (the shard pin), through the proxy.
// Returns `{ err, attempts, tries }`: `err` null once a try succeeds; `attempts` every non-2xx answer and failed try.
export async function cloneWithRetry({ edge, path, user, token, config = [], dir, budgetMs = 90_000,
  waits = [5_000, 10_000, 20_000, 30_000], sleep = (ms) => new Promise((r) => setTimeout(r, ms)), now = () => performance.now(), rm }) {
  const p = await proxy(edge);
  const attempts = [];
  const start = now();
  let err = null, tries = 0;
  try {
    for (;;) {
      tries++;
      rm(dir);
      const u = new URL(`${p.url}${path}`);
      u.username = user; u.password = token;
      const from = p.seen.length;
      err = null;
      try {
        await run("git", [...config.flatMap((c) => ["-c", c]), "clone", "-q", "--mirror", u.toString(), dir],
          { timeout: 600_000, maxBuffer: 1 << 26 });
      } catch (e) {
        err = String(e.stderr ?? e).split("\n").find((l) => /fatal|error/.test(l))?.slice(0, 160) ?? "failed";
      }
      const answers = p.seen.slice(from);
      attempts.push(...answers);
      if (!err) break;
      attempts.push({ at: new Date().toISOString(), try: tries, err: err.replaceAll(p.url, "<edge>") });
      const wait = waits[Math.min(tries - 1, waits.length - 1)];
      if (!answers.some((a) => a.status === 503) || now() - start + wait > budgetMs) break;
      await sleep(wait);
    }
  } finally {
    await p.close();
  }
  return { err: err?.replaceAll(p.url, "<edge>") ?? null, attempts, tries };
}
