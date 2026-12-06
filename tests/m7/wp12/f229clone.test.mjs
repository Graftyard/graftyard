// `cloneWithRetry` against a local smart-HTTP server (git http-backend) that answers 503 for its first N requests:
// the clone that passes after retries records each 503's status and body, and one that never gets past 503 stops at
// its budget. node --test tests/m7/wp12/f229clone.test.mjs
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { cloneWithRetry } from "./f229clone.mjs";

const backend = join(execFileSync("git", ["--exec-path"], { encoding: "utf8" }).trim(), "git-http-backend");

// A bare repository `r.git` with one commit, served by git http-backend; the first `fail` requests answer 503.
async function edge(fail) {
  const root = mkdtempSync(join(tmpdir(), "f229clone-"));
  const work = join(root, "w");
  execFileSync("git", ["init", "-q", "-b", "main", work]);
  writeFileSync(join(work, "f"), "x\n");
  execFileSync("git", ["-C", work, "-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qam", "c", "--allow-empty"]);
  execFileSync("git", ["-C", work, "add", "f"]);
  execFileSync("git", ["-C", work, "-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "f"]);
  execFileSync("git", ["clone", "-q", "--bare", work, join(root, "r.git")]);
  const tip = execFileSync("git", ["-C", work, "rev-parse", "HEAD"], { encoding: "utf8" }).trim();
  let n = 0;
  const pins = [];
  const server = createServer((req, res) => {
    pins.push(req.headers["x-graft-shard"]);
    if (n++ < fail) {
      res.writeHead(503, { "content-type": "application/json" });
      return res.end(JSON.stringify({ warming: true, n }));
    }
    const u = new URL(req.url, "http://x");
    const cgi = spawn(backend, [], { env: { GIT_PROJECT_ROOT: root, GIT_HTTP_EXPORT_ALL: "1", REQUEST_METHOD: req.method,
      PATH_INFO: u.pathname, QUERY_STRING: u.search.slice(1), CONTENT_TYPE: req.headers["content-type"] ?? "",
      GIT_PROTOCOL: req.headers["git-protocol"] ?? "", REMOTE_USER: "x" } });
    req.pipe(cgi.stdin);
    const out = [];
    cgi.stdout.on("data", (c) => out.push(c));
    cgi.on("close", () => {
      const b = Buffer.concat(out);
      const split = b.indexOf("\r\n\r\n");
      const head = b.subarray(0, split).toString().split("\r\n");
      const headers = {};
      let status = 200;
      for (const l of head) {
        const [k, ...v] = l.split(":");
        if (k.toLowerCase() === "status") status = parseInt(v.join(":"));
        else headers[k] = v.join(":").trim();
      }
      res.writeHead(status, headers);
      res.end(b.subarray(split + 4));
    });
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  return { url: `http://127.0.0.1:${server.address().port}`, root, tip, pins,
    close: () => new Promise((r) => { server.close(r); server.closeAllConnections(); }) };
}

const rm = (d) => rmSync(d, { recursive: true, force: true });

test("a clone that gets 503 twice passes on its third try, with both 503s recorded", async () => {
  const e = await edge(2);
  const dir = join(e.root, "out");
  const waits = [];
  const r = await cloneWithRetry({ edge: e.url, path: "/r.git", user: "x", token: "t", config: ["http.extraHeader=x-graft-shard: 1"],
    dir, sleep: async (ms) => { waits.push(ms); }, rm });
  assert.equal(r.err, null);
  assert.equal(r.tries, 3);
  const five = r.attempts.filter((a) => a.status === 503);
  assert.equal(five.length, 2);
  assert.match(five[0].body, /"warming":true,"n":1/);
  assert.equal(five[0].path, "/r.git/info/refs");
  assert.deepEqual(waits, [5_000, 10_000]);
  execFileSync("git", ["-C", dir, "cat-file", "-e", e.tip]);
  assert.ok(e.pins.every((p) => p === "1"), "the shard pin reaches the edge on every request");
  await e.close();
  rm(e.root);
});

test("a clone that never gets past 503 stops within its budget", async () => {
  const e = await edge(1_000);
  // A clock that moves only when the retry sleeps.
  let slept = 0;
  const r = await cloneWithRetry({ edge: e.url, path: "/r.git", user: "x", token: "t", dir: join(e.root, "out"),
    budgetMs: 90_000, sleep: async (ms) => { slept += ms; }, now: () => slept, rm });
  assert.notEqual(r.err, null);
  // 5 + 10 + 20 + 30 = 65 s; another 30 s would pass 90 s.
  assert.equal(slept, 65_000);
  assert.equal(r.tries, 5);
  assert.equal(r.attempts.filter((a) => a.status === 503).length, 5);
  await e.close();
  rm(e.root);
});

test("a failure that is not a 503 is not retried", async () => {
  const e = await edge(0);
  const r = await cloneWithRetry({ edge: e.url, path: "/missing.git", user: "x", token: "t", dir: join(e.root, "out"),
    sleep: async () => assert.fail("no retry"), rm });
  assert.notEqual(r.err, null);
  assert.equal(r.tries, 1);
  await e.close();
  rm(e.root);
});
