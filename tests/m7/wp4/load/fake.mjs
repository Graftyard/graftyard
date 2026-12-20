// cal.test.mjs's stand-in edge, in the same local workerd as the client: answers the mix's REST calls as Graftyard's
// edge shapes them (201 creates, 200 `PATCH` ref and merge), after EDGE_DELAY_MS, and keeps every request (method,
// path, the token's last 4 characters) in one object so the test can check what the clients sent. `/_fake/log`
// returns it.
import { DurableObject } from "cloudflare:workers";
import loader, { Bf62Load } from "./cal.mjs";

export { Bf62Load };

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let pushed = 0, first = 0;

export class FakeEdge extends DurableObject {
  constructor(ctx, env) {
    super(ctx, env);
    ctx.storage.sql.exec("CREATE TABLE IF NOT EXISTS log (at INTEGER, method TEXT, path TEXT, who TEXT)");
    this.n = 0;
  }
  async fetch(req) {
    const url = new URL(req.url);
    if (url.pathname === "/_fake/log") return Response.json(this.ctx.storage.sql.exec("SELECT * FROM log").toArray());
    const auth = req.headers.get("authorization") ?? "";
    const basic = auth.startsWith("Basic ") ? atob(auth.slice(6)).split(":")[1] ?? "" : "";
    const who = auth.startsWith("token ") || auth.startsWith("bearer ") ? auth.slice(-4) : basic ? basic.slice(-4) : `bad:${auth.slice(0, 6)}`;
    this.ctx.storage.sql.exec("INSERT INTO log VALUES (?, ?, ?, ?)", Date.now(), req.method, url.pathname, who);
    await sleep(Number(this.env.EDGE_DELAY_MS ?? 20));
    const p = url.pathname, n = ++this.n;
    const sha = (n * 2654435761 % 2 ** 32).toString(16).padStart(40, "0");
    // The scale mix's reads (`cal.mjs` `scaleCommand`).
    if (req.method === "GET" && /\/repos\/[^/]+\/[^/]+\/(issues\/\d+|pulls|commits|commits\/main)$/.test(p)) return Response.json(p.endsWith("s") ? [] : { number: 1 });
    if (req.method === "POST" && p === "/api/graphql") return Response.json({ data: { repository: { issues: { totalCount: 1 } } } });
    if (req.method === "GET" && /^\/[^/]+\/[^/.]+$/.test(p)) return new Response("<html>repo</html>", { headers: { "content-type": "text/html" } });
    if (req.method === "POST" && p.endsWith(".git/git-upload-pack")) {
      const body = new TextDecoder().decode(await req.arrayBuffer());
      const v2 = req.headers.get("git-protocol") === "version=2" && body.endsWith("0000");
      if (!v2 || !req.headers.get("authorization")?.startsWith("Basic ")) return new Response("bad git request", { status: 400 });
      return new Response(body.includes("command=ls-refs") ? `003d${"a".repeat(40)} refs/heads/main\n0000` : "0008NAK\n0000");
    }
    // A receive-pack push: a pack after the command's flush (`PACK`), answered `ok` for its ref as report-status does.
    if (req.method === "POST" && p.endsWith(".git/git-receive-pack")) {
      const body = new TextDecoder("latin1").decode(await req.arrayBuffer());
      const ref = body.match(/^[0-9a-f]{4}[0-9a-f]{40} [0-9a-f]{40} (\S+)\0/)?.[1];
      if (!ref || !body.includes("0000PACK")) return new Response("bad push", { status: 400 });
      const pl = (x) => `${(x.length + 4).toString(16).padStart(4, "0")}${x}`;
      return new Response(`${pl("unpack ok\n")}${pl(`ok ${ref}\n`)}0000`);
    }
    if (req.method === "GET" && p.endsWith("/git/ref/heads/main")) return Response.json({ ref: "refs/heads/main", object: { sha: "a".repeat(40), type: "commit" } });
    if (req.method === "POST" && p.endsWith("/comments")) return Response.json({ id: n }, { status: 201 });
    if (req.method === "POST" && p.endsWith("/issues")) return Response.json({ number: 1000 + n }, { status: 201 });
    if (req.method === "POST" && /\/git\/(refs|trees|commits)$/.test(p)) return Response.json({ sha }, { status: 201 });
    if (req.method === "PATCH" && p.includes("/git/refs/heads/")) return Response.json({ object: { sha } });
    if (req.method === "POST" && p.endsWith("/pulls")) return Response.json({ number: 5000 + n }, { status: 201 });
    if (req.method === "PUT" && p.endsWith("/merge")) return Response.json({ merged: true });
    if (req.method === "DELETE" && p.includes("/git/refs/heads/")) return new Response(null, { status: 204 });
    // Every 7th release is a 503, so the table's 503 count is checked against the edge's.
    if (req.method === "POST" && p.endsWith("/releases")) return n % 7 ? Response.json({ id: n }, { status: 201 }) : Response.json({ message: "the repository's tier rows did not answer; retry (repo:1: every member asked shed the read: overloaded)" }, { status: 503 });
    return Response.json({ message: "Not Found" }, { status: 404 });
  }
}

export default {
  async fetch(req, env) {
    const url = new URL(req.url);
    // stub.sh's tools edge: every member answers as a leader that shed nothing, so the driver's watch runs. With
    // STUB_ABORT set, the term moves on every 4 s and `/trace` answers one 900 ms entry confirm and one `Confirm`
    // step-down a read, so the early abort's three lines all trip (`stub.sh`, ABORT=1). With STUB_ABORT=guard the term
    // holds for the first 60 s of member reads, so the early abort passes, then moves every 2 s, so the rolling guard's
    // leader-change line trips (`stub.sh`, GUARD=1).
    if (url.pathname === "/tools/member") {
      const { path } = await req.json();
      const now = Date.now();
      // As a site build with `/trace?after=` answers: the rows pushed since, and the push count.
      first ||= now;
      if (env.STUB_ABORT && env.STUB_ABORT !== "guard" && path.startsWith("/trace")) {
        pushed += 2;
        return Response.json({ status: 200, v: { pushed, rows: [[now, 35, 1, 3 + 120_000 * 65536, now % 1e6, 900], [now, 36, 255, 2, 1200, 6]] } });
      }
      const term = env.STUB_ABORT === "guard" ? (now - first < 60_000 ? 1 : 2 + Math.floor((now - first - 60_000) / 2_000))
        : env.STUB_ABORT ? 1 + Math.floor(now / 4_000) % 1000 : 1;
      return Response.json({ status: 200, v: { role: "leader", term, now, shedReads: 0, shedBy: { rebuild: 0 } } });
    }
    if (url.pathname.startsWith("/edge/")) {
      const u = new URL(req.url); u.pathname = u.pathname.slice(5);
      const body = req.method === "GET" || req.method === "HEAD" ? undefined : await req.arrayBuffer();
      return env.EDGE.get(env.EDGE.idFromName("edge")).fetch(u, { method: req.method, headers: req.headers, body });
    }
    return loader.fetch(req, env);
  },
};
