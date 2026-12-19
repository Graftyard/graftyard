// The soak bed's stand-in edge (`bed.mjs`), in the same local workerd as the soak client: it answers every kind the
// soak sends, records a workflow run for each push to `soak-ci/`, and delivers a signed webhook to the client's sink for
// each write, keeping each attempt for the deliveries list. `/_fake/plan` plants known faults, so the bed can check the
// client's verdict against them: every read 503 in `failReads` minutes, every delivery's first attempt 502 in
// `failHooks` minutes, and the CI job of `lateJobs` minutes starting past the client's limit.
import { DurableObject } from "cloudflare:workers";
import client, { SoakLoad } from "./soak.mjs";

export { SoakLoad };

const hex = (b) => [...new Uint8Array(b)].map((x) => x.toString(16).padStart(2, "0")).join("");
const html = () => new Response("<html>soak</html>", { headers: { "content-type": "text/html" } });

export class FakeEdge extends DurableObject {
  constructor(ctx, env) {
    super(ctx, env);
    this.sql = ctx.storage.sql;
    this.sql.exec(`CREATE TABLE IF NOT EXISTS runs (id INTEGER PRIMARY KEY, sha TEXT, started INTEGER);
      CREATE TABLE IF NOT EXISTS attempts (id INTEGER PRIMARY KEY, at INTEGER, event TEXT, status INTEGER, sent INTEGER)`);
  }
  async plan() { return this.plan_ ??= await this.ctx.storage.get("plan"); }
  minute(p, t = Date.now()) { return Math.floor((t - p.t0) / p.minuteMs); }

  /** One delivery: its first attempt is sent to the sink, signed, unless its minute plants a failure. */
  async deliver(p, origin, event) {
    const at = Date.now(), body = JSON.stringify({ action: event, at });
    let status = 502, sent = 0;
    if (!p.failHooks.includes(this.minute(p, at))) {
      const key = await crypto.subtle.importKey("raw", new TextEncoder().encode(p.hookSecret), { name: "HMAC", hash: "SHA-256" }, false, ["sign"]);
      const sig = `sha256=${hex(await crypto.subtle.sign("HMAC", key, new TextEncoder().encode(body)))}`;
      const r = await fetch(`${origin}/hook/${p.sinkKey}`, { method: "POST", body, headers: { "x-hub-signature-256": sig, "x-github-event": event } }).catch(() => null);
      status = r?.status ?? 0; sent = 1;
    }
    this.sql.exec("INSERT INTO attempts (at, event, status, sent) VALUES (?, ?, ?, ?)", at, event, status, sent);
  }

  async fetch(req) {
    const url = new URL(req.url), p = url.pathname, m = req.method;
    if (p === "/_fake/plan") { this.plan_ = await req.json(); await this.ctx.storage.put("plan", this.plan_); return Response.json({}); }
    const plan = await this.plan();
    if (p === "/_fake/sent") return Response.json(this.sql.exec("SELECT count(*) AS attempts, sum(sent) AS sent, sum(status = 204) AS ok FROM attempts").one());
    if (!req.headers.get("authorization")) return Response.json({ message: "Requires authentication" }, { status: 401 });
    const origin = url.searchParams.get("_origin");
    const now = Date.now(), failRead = plan.failReads.includes(this.minute(plan, now));
    const read = (r) => (failRead ? Response.json({ message: "planted" }, { status: 503 }) : r);
    const hook = (event) => this.ctx.waitUntil(this.deliver(plan, origin, event));
    // Reads.
    if (m === "GET" && /^\/api\/v3\/repos\/[^/]+\/[^/]+\/(issues\/\d+|pulls|commits\/[0-9a-f]{40})$/.test(p)) return read(Response.json(p.endsWith("s") ? [] : { number: 1 }));
    if (m === "POST" && p === "/api/graphql") return read(Response.json({ data: { repository: { issues: { totalCount: 1 } } } }));
    if (m === "POST" && p.endsWith(".git/git-upload-pack")) {
      const body = new TextDecoder().decode(await req.arrayBuffer());
      if (req.headers.get("git-protocol") !== "version=2" || !body.endsWith("0000")) return new Response("bad git request", { status: 400 });
      return read(new Response(body.includes("command=ls-refs") ? `003d${"a".repeat(40)} refs/heads/main\n0000` : "0008NAK\n0000"));
    }
    // Web pages.
    if (m === "GET" && /^\/[^/]+\/[^/.]+(\/pulls|\/pull\/\d+)?$/.test(p)) return html();
    // Writes.
    if (m === "POST" && p.endsWith(".git/git-receive-pack")) {
      const body = new TextDecoder("latin1").decode(await req.arrayBuffer());
      const [, sha, ref] = body.match(/^[0-9a-f]{4}[0-9a-f]{40} ([0-9a-f]{40}) (\S+)\0/) ?? [];
      if (!ref || !body.includes("0000PACK")) return new Response("bad push", { status: 400 });
      if (ref.startsWith("refs/heads/soak-ci/")) {
        const late = plan.lateJobs.includes(this.minute(plan, now));
        this.sql.exec("INSERT INTO runs (sha, started) VALUES (?, ?)", sha, now + (late ? (plan.jobStartS + 15) * 1000 : 3_000));
      }
      hook("push");
      const pl = (x) => `${(x.length + 4).toString(16).padStart(4, "0")}${x}`;
      return new Response(`${pl("unpack ok\n")}${pl(`ok ${ref}\n`)}0000`);
    }
    if (m === "POST" && p.endsWith("/comments")) { hook("issue_comment"); return Response.json({ id: 1 }, { status: 201 }); }
    if (m === "PATCH" && /\/issues\/\d+$/.test(p)) { hook("issues"); return Response.json({ number: 1 }); }
    if (m === "POST" && p.endsWith("/pulls")) { hook("pull_request"); return Response.json({ number: 77 }, { status: 201 }); }
    if (m === "PUT" && p.endsWith("/merge")) return Response.json({ merged: true });
    if (m === "DELETE" && p.includes("/git/refs/heads/")) return new Response(null, { status: 204 });
    // The two readers.
    if (m === "GET" && /^\/api\/graftyard\/v1\/repos\/[^/]+\/[^/]+\/actions\/runs$/.test(p)) {
      return Response.json({ runs: this.sql.exec("SELECT id, sha AS head_sha FROM runs ORDER BY id DESC").toArray() });
    }
    const jobs = p.match(/\/actions\/runs\/(\d+)\/jobs$/);
    if (m === "GET" && jobs) {
      const r = this.sql.exec("SELECT started FROM runs WHERE id = ?", Number(jobs[1])).toArray()[0];
      if (!r) return Response.json({ message: "Not Found" }, { status: 404 });
      const on = now >= r.started;
      return Response.json({ total_count: 1, jobs: [{ status: on ? "in_progress" : "queued", steps: on ? [{ name: "run" }] : [], started_at: new Date(on ? r.started : now).toISOString() }] });
    }
    if (m === "GET" && /\/hooks\/\d+\/deliveries$/.test(p)) {
      const per = Number(url.searchParams.get("per_page") ?? 30), before = Number(url.searchParams.get("cursor") ?? Number.MAX_SAFE_INTEGER);
      const rows = this.sql.exec("SELECT id, at, event, status FROM attempts WHERE id < ? ORDER BY id DESC LIMIT ?", before, per + 1).toArray();
      const more = rows.length > per;
      rows.length = Math.min(rows.length, per);
      const h = new Headers();
      if (more) { const u = new URL(req.url); u.searchParams.set("cursor", rows.at(-1).id); u.searchParams.delete("_origin"); h.set("link", `<https://install.example${u.pathname}${u.search}>; rel="next"`); }
      return Response.json(rows.map((a) => ({ id: a.id, delivered_at: new Date(a.at).toISOString(), redelivery: false, event: a.event, status_code: a.status })), { headers: h });
    }
    return Response.json({ message: "Not Found" }, { status: 404 });
  }
}

export default {
  async fetch(req, env) {
    const url = new URL(req.url);
    if (url.pathname.startsWith("/edge/")) {
      const u = new URL(req.url);
      u.pathname = u.pathname.slice(5);
      u.searchParams.set("_origin", url.origin);
      const body = req.method === "GET" || req.method === "HEAD" ? undefined : await req.arrayBuffer();
      return env.EDGE.get(env.EDGE.idFromName("edge")).fetch(u, { method: req.method, headers: req.headers, body });
    }
    return client.fetch(req, env);
  },
};
