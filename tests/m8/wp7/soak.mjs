// LR-7's soak load client (`tests/m8/results/m8-wp7-plan.md`, step 0): one Durable Object whose alarm fires each
// minute, sends that minute's commands (`minutes.mjs` `minutePlan`) at even spacing, and counts every answer into a
// per-minute SQLite row by journey. Nothing lives only in memory: an object evicted or restarted mid-run resumes at the
// next minute from storage, which is what lets one run last 3 days where BF-62's client ran 108 minutes at most.
//
// Each minute's alarm also runs two readers (F409: neither journey reaches `SLO_STREAM`):
//   - job start: every CI push's workflow run, from the admin runs list and the REST jobs list, judged against
//     JOB_START_S from the push;
//   - webhook first attempt: the hook's deliveries list, each attempt with `redelivery: false`, good on a 2xx.
// The Worker is also the hook's sink (`/hook/<sinkKey>`): it checks `X-Hub-Signature-256`, answers 204, and counts what
// arrived each minute, so a delivery the list calls good but the sink never saw shows up.
//
// Routes, bearer TOKEN except the sink: `/start` {spec}, `/status` (the judged window and counts, no tokens), `/rows`,
// `/stop`. The spec: `t0` (a minute boundary), `minutes`, `minuteMs` (60,000; shorter in the bed), `edge`, `web`,
// `repo`, `main`, `users` ([{token}], round robin), `admin` (the repository admin's token, for the two readers),
// `issues` and `firstIssue`, `pull` (a PR the web pages show), `hook` (its id), `hookSecret`, `every` ({pr, ci, ciAt},
// default 10, 10, 5) and `jobStartS`.
import { DurableObject } from "cloudflare:workers";
import { onePack, pushResult, receiveBody } from "../../am1/rest/wire.mjs";
import { JOB_START_S, MIN_REQ, failed, jobStart, judge, minutePlan } from "./minutes.mjs";

const sleep = (ms) => new Promise((r) => setTimeout(r, Math.max(0, ms)));
/** A request without an answer in this long counts as failed (status 0). */
const CALL_MS = 60_000;
/** Deliveries pages the reader follows a minute, newest first, until it meets an attempt it has seen. */
const HOOK_PAGES = 5;

const pktBody = (lines) => {
  const enc = new TextEncoder(), parts = [];
  for (const l of lines) parts.push(l === null ? "0001" : `${(enc.encode(l).length + 5).toString(16).padStart(4, "0")}${l}\n`);
  return enc.encode(parts.join("") + "0000");
};
const hex = (b) => [...new Uint8Array(b)].map((x) => x.toString(16).padStart(2, "0")).join("");

export class SoakLoad extends DurableObject {
  constructor(ctx, env) {
    super(ctx, env);
    this.sql = ctx.storage.sql;
    this.sql.exec(`CREATE TABLE IF NOT EXISTS minutes (minute INTEGER, journey TEXT, n INTEGER, bad INTEGER, PRIMARY KEY (minute, journey));
      CREATE TABLE IF NOT EXISTS codes (journey TEXT, kind TEXT, status INTEGER, n INTEGER, PRIMARY KEY (journey, kind, status));
      CREATE TABLE IF NOT EXISTS jobs (sha TEXT PRIMARY KEY, minute INTEGER, pushed_at INTEGER, started_at INTEGER, done INTEGER);
      CREATE TABLE IF NOT EXISTS seen (id INTEGER PRIMARY KEY);
      CREATE TABLE IF NOT EXISTS sink (minute INTEGER PRIMARY KEY, n INTEGER, unsigned INTEGER)`);
    this.u = 0;
  }

  async spec() { return this.spec_ ??= await this.ctx.storage.get("spec"); }
  async stopped() { return (await this.ctx.storage.get("stopped")) === true; }
  count(minute, journey, kind, status) {
    const bad = failed(status) ? 1 : 0;
    this.sql.exec("INSERT INTO minutes VALUES (?, ?, 1, ?) ON CONFLICT (minute, journey) DO UPDATE SET n = n + 1, bad = bad + excluded.bad", minute, journey, bad);
    this.sql.exec("INSERT INTO codes VALUES (?, ?, ?, 1) ON CONFLICT (journey, kind, status) DO UPDATE SET n = n + 1", journey, kind, status);
  }

  async start(spec) {
    this.sql.exec("DELETE FROM minutes; DELETE FROM codes; DELETE FROM jobs; DELETE FROM seen; DELETE FROM sink");
    await this.ctx.storage.put("spec", spec);
    await this.ctx.storage.delete("stopped");
    this.spec_ = spec;
    await this.ctx.storage.setAlarm(spec.t0);
  }
  async stop() { await this.ctx.storage.put("stopped", true); await this.ctx.storage.deleteAlarm(); }

  /** One call: `{status, ms, body}`, status 0 when it threw or ran past CALL_MS. */
  async call(url, init, read = "json") {
    const t = Date.now();
    try {
      const r = await fetch(url, { ...init, signal: AbortSignal.timeout(CALL_MS) });
      const body = read === "json" ? await r.json().catch(() => null) : read === "text" ? await r.text() : (await r.arrayBuffer(), null);
      return { status: r.status, ms: Date.now() - t, body, headers: r.headers };
    } catch (e) { return { status: 0, ms: Date.now() - t, body: String(e).slice(0, 120) }; }
  }
  rest(s, method, path, tok, body) {
    return this.call(`${s.edge}/api/v3/repos/${s.repo}${path}`, { method, body: body && JSON.stringify(body),
      headers: { authorization: `token ${tok}`, accept: "application/vnd.github+json", "user-agent": "graftyard-soak", ...(body ? { "content-type": "application/json" } : {}) } });
  }
  git(s, path, tok, headers, body) {
    return this.call(`${s.edge}/${s.repo}.git${path}`, { method: "POST", body,
      headers: { authorization: `Basic ${btoa(`x:${tok}`)}`, "user-agent": "git/2.56.0", ...headers } }, "text");
  }
  /** A new commit on main to `ref`, as git pushes it: `{r, sha}` with r's status 409 when report-status refused it. */
  async push(s, ref, tok, m) {
    // The soak workflow rides in every push's tree (`s.workflow`, the seed's `.github/workflows/soak.yml`), so a CI
    // branch's commit names it and `on: push` finds it; it matches main's bytes, so no push changes it.
    const extra = s.workflow ? [[".github/workflows/soak.yml", new TextEncoder().encode(s.workflow)]] : [];
    const { pack, commit } = onePack(`soak/${ref.split("/").pop()}.bin`, new Uint8Array(4096).map((_, k) => (k * 31 + m) & 255), s.main, ref, Math.floor(Date.now() / 1000), extra);
    const r = await this.git(s, "/git-receive-pack", tok, { "content-type": "application/x-git-receive-pack-request" }, receiveBody(ref, null, commit, pack));
    const ok = r.status === 200 && pushResult(r.body ?? "") === "ok";
    return { r: ok || r.status !== 200 ? r : { ...r, status: 409 }, sha: commit, ok };
  }

  /** One command of minute `m`; each call is counted under the minute it was sent in. */
  async command(s, m, { journey, kind }) {
    const tok = s.users[this.u++ % s.users.length].token;
    const n = s.firstIssue + (m * 7 + this.u) % s.issues;
    const one = (k, r) => { this.count(m, journey, k, r.status); return r; };
    const v2 = { "git-protocol": "version=2", "content-type": "application/x-git-upload-pack-request" };
    if (kind === "clone") return one(kind, await this.git(s, "/git-upload-pack", tok, v2, pktBody(["command=fetch", null, "no-progress", "ofs-delta", `want ${s.main}`, "deepen 1", "done"])));
    if (kind === "ls-refs") return one(kind, await this.git(s, "/git-upload-pack", tok, v2, pktBody(["command=ls-refs", null, "ref-prefix refs/heads/"])));
    if (kind === "graphql") {
      const [o, name] = s.repo.split("/");
      const r = await this.call(`${s.edge}/api/graphql`, { method: "POST", headers: { authorization: `bearer ${tok}`, "content-type": "application/json", "user-agent": "graftyard-soak" },
        body: JSON.stringify({ query: "query($o: String!, $n: String!) { repository(owner: $o, name: $n) { issues(first: 10) { totalCount } } }", variables: { o, n: name } }) });
      return one(kind, r.status === 200 && r.body?.errors ? { ...r, status: 502 } : r);
    }
    if (kind.startsWith("rest:")) return one(kind, await this.rest(s, "GET", { "rest:issue": `/issues/${n}`, "rest:pulls": "/pulls?per_page=30", "rest:commit": `/commits/${s.main}` }[kind], tok));
    if (kind.startsWith("web:")) {
      const path = { "web:repo": `/${s.repo}`, "web:pulls": `/${s.repo}/pulls`, "web:pull": `/${s.repo}/pull/${s.pull}` }[kind];
      return one(kind, await this.call(`${s.web ?? s.edge}${path}`, { headers: { authorization: `token ${tok}`, accept: "text/html", "user-agent": "graftyard-soak" } }, "none"));
    }
    if (kind === "comment") return one(kind, await this.rest(s, "POST", `/issues/${n}/comments`, tok, { body: `soak ${m}` }));
    if (kind === "issue-edit") return one(kind, await this.rest(s, "PATCH", `/issues/${n}`, tok, { body: `soak edit ${m}` }));
    // A push to its own branch, deleted after; a PR's branch is opened, merged and deleted; a CI push's branch matches
    // the soak workflow's `on: push` and stays, and its commit is the job reader's key.
    const ref = `refs/heads/${kind === "pr" ? "soak-pr" : kind === "ci-push" ? "soak-ci" : "soak"}/${s.t0}-${m}`;
    const p = await this.push(s, ref, tok, m);
    one("push", p.r);
    if (!p.ok) return;
    if (kind === "ci-push") {
      this.sql.exec("INSERT OR IGNORE INTO jobs VALUES (?, ?, ?, NULL, 0)", p.sha, m, Date.now());
      return;
    }
    if (kind === "pr") {
      const pr = one("pr", await this.rest(s, "POST", "/pulls", tok, { title: `soak ${m}`, head: ref.slice(11), base: "main" }));
      if (pr.status === 201) one("merge", await this.rest(s, "PUT", `/pulls/${pr.body.number}/merge`, tok, { merge_method: "squash" }));
    }
    one("unref", await this.rest(s, "DELETE", `/git/${ref}`, tok));
  }

  /** The job reader: each CI push not yet judged, by its run's jobs. */
  async readJobs(s, now) {
    const pending = this.sql.exec("SELECT sha, minute, pushed_at FROM jobs WHERE done = 0").toArray();
    if (!pending.length) return;
    const runs = await this.call(`${s.edge}/api/graftyard/v1/repos/${s.repo}/actions/runs`, { headers: { authorization: `token ${s.admin}`, "user-agent": "graftyard-soak" } });
    for (const j of pending) {
      const run = runs.status === 200 ? (runs.body?.runs ?? []).find((r) => r.head_sha === j.sha) : null;
      let startedAt = null;
      if (run) {
        const jobs = await this.rest(s, "GET", `/actions/runs/${run.id}/jobs`, s.admin);
        // A job that reported steps started at its first step's `started_at`; one in progress with none yet started
        // by this read at the latest (the REST job's `started_at` is its queue time until a step reports).
        const first = (jobs.body?.jobs ?? []).filter((x) => x.status !== "queued" && x.status !== "waiting")
          .map((x) => (x.steps?.length && x.started_at ? Date.parse(x.started_at) : now));
        if (first.length) startedAt = Math.min(...first);
      }
      const v = jobStart({ pushedAt: j.pushed_at, startedAt }, now, s.jobStartS ?? JOB_START_S);
      if (!v) continue;
      this.sql.exec("UPDATE jobs SET started_at = ?, done = 1 WHERE sha = ?", startedAt, j.sha);
      this.count(j.minute, "job-start", "job-start", v.bad ? 504 : 200);
    }
  }

  /** The delivery reader: each first attempt not yet seen, counted under the minute it was delivered in. */
  async readHooks(s) {
    let url = `${s.edge}/api/v3/repos/${s.repo}/hooks/${s.hook}/deliveries?per_page=100`;
    for (let page = 0; url && page < HOOK_PAGES; page++) {
      const r = await this.call(url, { headers: { authorization: `token ${s.admin}`, accept: "application/vnd.github+json", "user-agent": "graftyard-soak" } });
      if (r.status !== 200 || !Array.isArray(r.body)) return;
      let fresh = 0;
      for (const a of r.body) {
        if (a.redelivery || this.sql.exec("SELECT 1 FROM seen WHERE id = ?", a.id).toArray().length) continue;
        fresh++;
        this.sql.exec("INSERT INTO seen VALUES (?)", a.id);
        const m = Math.floor((Date.parse(a.delivered_at) - s.t0) / s.minuteMs);
        if (m >= 0) this.count(m, "hook", a.event ?? "hook", a.status_code >= 200 && a.status_code < 300 ? 200 : a.status_code || 0);
      }
      if (!fresh) return;
      // The `next` link names the install's own host; only its cursor is taken, against `s.edge`.
      const next = r.headers?.get("link")?.match(/<([^>]+)>;\s*rel="next"/)?.[1];
      const cursor = next && new URL(next).searchParams.get("cursor");
      url = cursor ? `${s.edge}/api/v3/repos/${s.repo}/hooks/${s.hook}/deliveries?per_page=100&cursor=${cursor}` : null;
    }
  }

  async alarm() {
    const s = await this.spec();
    if (!s || (await this.stopped())) return;
    const now = Date.now(), m = Math.floor((now - s.t0) / s.minuteMs), end = s.t0 + s.minutes * s.minuteMs;
    // The readers run on past the last minute, so the last jobs and deliveries are judged.
    const tail = Math.max(s.minuteMs, (s.jobStartS ?? JOB_START_S) * 1000 + s.minuteMs);
    if (now < end + tail) await this.ctx.storage.setAlarm(s.t0 + (m + 1) * s.minuteMs);
    void this.readJobs(s, now).catch(() => undefined);
    void this.readHooks(s).catch(() => undefined);
    if (now >= end) return;
    // This minute's commands at their offsets. The alarm returns at the minute's end; the calls still out finish in
    // the background, as BF-62's did, and count under this minute.
    const start = s.t0 + m * s.minuteMs, every = { pr: 10, ci: 10, ciAt: 5, ...s.every };
    for (const c of minutePlan(m, s.minuteMs, s.rates, every)) {
      await sleep(start + c.at - Date.now());
      if (await this.stopped()) return;
      void this.command(s, m, c).catch(() => undefined);
    }
  }

  async status() {
    const s = await this.spec();
    if (!s) return { state: "idle" };
    const now = Date.now(), cur = Math.floor((now - s.t0) / s.minuteMs);
    // Whole minutes only: the minute in progress and the one before it (calls still out) are not judged yet.
    const rows = this.sql.exec("SELECT minute, journey, n, bad FROM minutes WHERE minute < ?", cur - 1).toArray();
    const minReq = Math.round(MIN_REQ * s.minuteMs / 60_000);
    return {
      state: (await this.stopped()) ? "stopped" : now < s.t0 ? "waiting" : cur < s.minutes ? "running"
        : now < s.t0 + s.minutes * s.minuteMs + Math.max(s.minuteMs, (s.jobStartS ?? JOB_START_S) * 1000 + s.minuteMs) ? "tail" : "done",
      minute: cur, ...judge(rows, { minReq, allowed: s.allowed }),
      codes: this.sql.exec("SELECT journey, kind, status, n FROM codes ORDER BY journey, kind, status").toArray(),
      jobs: this.sql.exec("SELECT count(*) AS n, sum(done) AS done FROM jobs").one(),
      sink: this.sql.exec("SELECT coalesce(sum(n), 0) AS n, coalesce(sum(unsigned), 0) AS unsigned FROM sink").one(),
    };
  }
  rows() { return this.sql.exec("SELECT minute, journey, n, bad FROM minutes ORDER BY minute, journey").toArray(); }

  /** The webhook sink: a delivery whose signature matches the hook's secret is counted under its minute. */
  async sinkHit(body, sig) {
    const s = await this.spec();
    if (!s) return 404;
    const key = await crypto.subtle.importKey("raw", new TextEncoder().encode(s.hookSecret ?? ""), { name: "HMAC", hash: "SHA-256" }, false, ["sign"]);
    const ok = sig === `sha256=${hex(await crypto.subtle.sign("HMAC", key, body))}`;
    const m = Math.floor((Date.now() - s.t0) / s.minuteMs);
    this.sql.exec("INSERT INTO sink VALUES (?, 1, ?) ON CONFLICT (minute) DO UPDATE SET n = n + 1, unsigned = unsigned + excluded.unsigned", m, ok ? 0 : 1);
    return ok ? 204 : 401;
  }
}

export default {
  async fetch(req, env) {
    const url = new URL(req.url), o = env.SOAK.get(env.SOAK.idFromName("soak"));
    if (url.pathname === `/hook/${env.SINK_KEY}` && req.method === "POST") {
      return new Response(null, { status: await o.sinkHit(await req.arrayBuffer(), req.headers.get("x-hub-signature-256")) });
    }
    if (req.headers.get("authorization") !== `Bearer ${env.TOKEN}`) return new Response("unauthorized", { status: 401 });
    switch (url.pathname) {
      case "/start": { const { spec } = await req.json(); await o.start(spec); return Response.json({ started: spec.t0 }); }
      case "/status": return Response.json(await o.status());
      case "/rows": return Response.json(await o.rows());
      case "/stop": await o.stop(); return Response.json({ stopped: true });
    }
    return Response.json({ error: "not found" }, { status: 404 });
  },
};

