// BF-62's Worker load client (`tests/m7/results/m7-wp4-bf62.md`, "BF-62 after the verdict", plan 1; the lead's GO,
// 2026-12-06): row.mjs `split`'s command mix, sent by N Durable Object clients inside Cloudflare instead of one orb
// process, so the load can hold the 420 to 1,050 commands open that 300 a second needs. Modeled on Load34
// (`tests/am1/load34/load34.mjs`): each client is started by its alarm, keeps at most SLOTS fetches waiting for headers
// (a seventh would queue inside the runtime and inflate its sample), and flushes its samples to R2 as gzip chunks.
//
// What it adds over row.mjs:
//   - Many users. Each client sends as its share of the seeded users (plan.mjs `usersFor`), round robin, so no actor
//     passes DEMOTE_PER_MIN and every command stays Human (`crates/raft/src/admit.rs`).
//   - Rate steps. `spec.steps` is [[rate a second, seconds], ...]; each client sends rate / n a second in each step, at
//     even spacing with a random phase, and samples carry their step.
//   - A cap on commands in flight per client (`spec.maxInFlight`): a command past it is not sent and counts as
//     `skipped`, so offered and sent rates are both in the table and the client never hides a backlog in its samples.
// Samples are `[start on Cloudflare's clock, kind, ms, status, step]`: one per call (`comment`, `issue`, `ref`,
// `tree`, `commit`, `patch`, `pr`, `merge`, `release`) and one per command (`cmd:<kind>`, its calls' sum, the status of
// its last call). A sample leaves out the time spent waiting for a slot.
import { DurableObject } from "cloudflare:workers";
import { Slots } from "../../../am1/load34/plan.mjs";
import { onePack, pushResult, receiveBody } from "../../../am1/rest/wire.mjs";
import { kindOf, netOf, scaleKind, shedReason, stepAt, stepsMs, usersFor } from "./plan.mjs";

const sleep = (ms) => new Promise((r) => setTimeout(r, Math.max(0, ms)));
/** A v2 request body: each line as a pkt-line, `null` the delim-pkt, then a flush. */
const pktBody = (lines) => {
  const enc = new TextEncoder(), parts = [];
  for (const l of lines) parts.push(l === null ? "0001" : `${(enc.encode(l).length + 5).toString(16).padStart(4, "0")}${l}\n`);
  return enc.encode(parts.join("") + "0000");
};
const TAIL_MS = 130_000;
/** `/start`'s begins at once, and the tries of each on its first object [guess: well under the account's subrequest
 *  limits, and a refusal that clears within a few seconds]. */
const START_PAR = 24, START_TRIES = 5;
/** A client whose first object still refused its `begin` tries again on a fresh one, this many times, after 1, 2 and
 *  4 s: graft-m7full8's clients 9 and 151 refused all five tries on theirs ("internal error"). */
const FRESH_TRIES = 3;
/** The share of clients that must start for the load to run; the rest of the rate goes to those that did. */
const START_MIN = 0.98;
/** How often a running client's alarm checks that its run is still in memory (`Bf62Load.alarm`). */
const WATCHDOG_MS = 60_000;
/** How long a client keeps each `PATCH git/refs` time for the driver's rolling guard's window. */
const GUARD_KEEP_MS = 600_000;

class Run {
  constructor(obj, spec) {
    this.obj = obj; this.env = obj.env; this.spec = spec;
    this.t0 = spec.t0; this.end = spec.t0 + stepsMs(spec.steps);
    this.users = usersFor(spec.i, spec.n, spec.users);
    this.slots = new Slots();
    this.samples = []; this.errors = {}; this.refused = {}; this.inflight = new Set();
    this.pairs = [];
    this.state = "waiting"; this.stopped = false; this.u = 0; this.c = 0; this.opened = 0; this.branches = 0; this.lags = [];
    // Every call, and those that failed at the server (5xx, 429 or no answer): the driver's early abort reads the
    // answered share from them while the load runs (`plan.mjs` `earlyAbort`).
    this.calls = 0; this.failed = 0;
    // `PATCH git/refs` times of the last GUARD_KEEP_MS, `[end, ms]`, for the driver's rolling guard (`plan.mjs`
    // `rollingGuard`): the rerun's PATCH p50 rose from 4.6 s to 120 s over 10 minutes and nothing in the chain saw it.
    this.patches = [];
  }
  now() { return Date.now(); }
  note(kind, ms, code, step) { this.samples.push([this.now() - ms, kind, ms, String(code), step]); }
  err(e) { const k = String(e).slice(0, 90); this.errors[k] = (this.errors[k] ?? 0) + 1; }

  /** One API call as `tok` through the slots: `{status, body, ms}`; `ms` leaves out the slot wait. Status 0 is a
   *  fetch that threw or timed out. */
  async api(method, path, tok, body, repo = this.spec.repo) {
    await this.slots.take();
    const t = this.now();
    try {
      const r = await fetch(`${this.spec.edge}/api/v3/repos/${repo}${path}`, { method, signal: AbortSignal.timeout(120_000),
        headers: { authorization: `token ${tok}`, accept: "application/vnd.github+json", "user-agent": "graftyard-bf62cal",
          ...(body ? { "content-type": "application/json" } : {}) }, body: body && JSON.stringify(body) });
      this.slots.give();
      const text = await r.text();
      let b = null;
      try { b = text ? JSON.parse(text) : null; } catch { b = text.slice(0, 200); }
      // A test install's `server-timing` (`api::Timing`): the member read's own time, `tier`, which LR-6 reads as its
      // member read line beside the request's whole time.
      const tier = /(?:^|, )tier;dur=(\d+)/.exec(r.headers.get("server-timing") ?? "")?.[1];
      return { status: r.status, body: b, ms: this.now() - t, tier: tier === undefined ? null : Number(tier) };
    } catch (e) {
      this.slots.give();
      this.err(e);
      return { status: 0, body: String(e).slice(0, 200), ms: this.now() - t };
    }
  }

  /** One git call as `tok`: the edge's smart HTTP path under the repository, `{status, body, ms}` with the body read
   *  whole and dropped. Status 0 is a fetch that threw or timed out. */
  async git(method, path, tok, headers, body, keepText = false, repo = this.spec.repo) {
    await this.slots.take();
    const t = this.now();
    try {
      const r = await fetch(`${this.spec.edge}/${repo}.git${path}`, { method, signal: AbortSignal.timeout(120_000), body,
        headers: { authorization: `Basic ${btoa(`x:${tok}`)}`, "user-agent": "git/2.56.0", ...headers } });
      this.slots.give();
      // Read whole as before, but counted chunk by chunk unless the text is kept: LR-6's monorepo CI clone is a
      // depth-1 pack of 100 MB or more, which a client object's 128 MB would not hold.
      let bytes = 0, text = "";
      if (keepText) { const buf = await r.arrayBuffer(); bytes = buf.byteLength; text = new TextDecoder("latin1").decode(buf); }
      else if (r.body) { const rd = r.body.getReader(); for (let c; !(c = await rd.read()).done;) bytes += c.value.byteLength; }
      this.gitBytes = (this.gitBytes ?? 0) + bytes;
      return { status: r.status, body: r.status >= 400 ? `${bytes} bytes` : null, text, ms: this.now() - t };
    } catch (e) {
      this.slots.give();
      this.err(e);
      return { status: 0, body: String(e).slice(0, 200), ms: this.now() - t };
    }
  }

  /** One command of M8-WP6's scale mix (`plan.mjs` `scaleKind`). Each call is sampled as its kind; a command is one
   *  call except a push and a developer fetch. */
  async scaleCommand(g, at, step) {
    const kind = scaleKind(at, this.spec.merges);
    const tok = this.users[this.u++ % this.users.length].token;
    let ms = 0, last = 0;
    const done = (k, r) => {
      this.note(k, r.ms, r.status, step);
      ms += r.ms; last = r.status; this.calls++;
      if (r.status >= 500 || r.status === 429 || r.status === 0) this.failed++;
      if (r.status >= 400 || r.status === 0) {
        const key = `${k} ${r.status} ${String(r.body?.message ?? r.body ?? "").slice(0, 80)}`;
        this.errors[key] = (this.errors[key] ?? 0) + 1;
      }
      if (r.status >= 500 || r.status === 429) {
        const key = `${step}\t${k}\t${r.status}\t${shedReason(r.body?.message ?? r.body)}`;
        this.refused[key] = (this.refused[key] ?? 0) + 1;
      }
      return r;
    };
    const v2 = { "git-protocol": "version=2", "content-type": "application/x-git-upload-pack-request" };
    // LR-6's networks (`spec.nets`, `plan.mjs` `netOf`): reads, pages, clones and fetches spread over them; writes go
    // to the write repository. Without `nets`, every command goes to `spec.repo` at `spec.main`, as before.
    const net = this.spec.nets?.[netOf(g, this.spec.nets.length)] ?? { repo: this.spec.repo, main: this.spec.main, issues: this.spec.issues };
    const fetchMain = (k, depth) => this.git("POST", "/git-upload-pack", tok, v2, pktBody(["command=fetch", null, "no-progress", "ofs-delta",
      `want ${net.main}`, ...(depth ? [`deepen ${depth}`] : []), "done"]), false, net.repo).then((r) => done(k, r));
    if (kind === "read") {
      // Issue reads go to a network's seeded issues; one with none reads its pulls or commits.
      const n = this.spec.firstIssue + (g % Math.max(1, net.issues ?? 0));
      // `commits/main`, not the commit list: the edge serves no `GET /repos/{o}/{r}/commits` (404, then 503 from the
      // whole-tier fallback), which failed about 10% of Part 1's requests (F419).
      const path = g % 3 && net.issues ? `/issues/${n}` : g % 2 ? "/pulls?per_page=30" : this.spec.nets ? "/commits/main" : "/commits?per_page=30";
      const r = await this.api("GET", path, tok, undefined, net.repo);
      done("read", r);
      // The member's share of the read, its `tier` stage: LR-6's learner read line.
      if (r.tier !== null && r.status === 200) this.note("tier", r.tier, r.status, step);
    } else if (kind === "graphql") {
      const [owner, name] = net.repo.split("/");
      done("graphql", await this.gql(tok, { query: "query($o: String!, $n: String!) { repository(owner: $o, name: $n) { issues(first: 10) { totalCount } } }",
        variables: { o: owner, n: name } }));
    } else if (kind === "web") {
      done("web", await this.page(tok, `/${net.repo}`));
    } else if (kind === "merge") {
      // A pull request merged (`cost.py`'s merges, 5% of metadata writes): a branch at main, one file by the git data
      // API, its PR, and the merge, then its branch deleted. The merge's own time is LR-6's merge line.
      const b = `scale-m/${this.spec.run}-${this.spec.i}-${this.branches++}`, main = this.spec.main;
      const ref = done("ref", await this.api("POST", "/git/refs", tok, { ref: `refs/heads/${b}`, sha: main }));
      const t = ref.status === 201 && done("tree", await this.api("POST", "/git/trees", tok, { base_tree: main, tree: [{ path: `${b}.txt`, mode: "100644", type: "blob", content: `${b}\n` }] }));
      const cm = t?.status === 201 && done("commit", await this.api("POST", "/git/commits", tok, { message: b, tree: t.body.sha, parents: [main] }));
      const up = cm?.status === 201 && done("patch", await this.api("PATCH", `/git/refs/heads/${b}`, tok, { sha: cm.body.sha }));
      const p = up?.status === 200 && done("pr", await this.api("POST", "/pulls", tok, { title: b, head: b, base: "main" }));
      if (p?.status === 201) done("merge", await this.api("PUT", `/pulls/${p.body.number}/merge`, tok, { merge_method: "squash" }));
      if (ref.status === 201) done("unref", await this.api("DELETE", `/git/refs/heads/${b}`, tok));
    } else if (kind === "comment") {
      done("comment", await this.api("POST", `/issues/${this.spec.firstIssue + (g % this.spec.issues)}/comments`, tok, { body: `scale comment ${this.spec.run} ${g}` }));
    } else if (kind === "push") {
      // A real receive-pack push of one new commit on main to its own branch (`cost.py`'s push_mb is 1 MB; this is
      // ACTIVITY's inline_push_kb, 40 KB), so the git cache validates it, then the branch is deleted over REST.
      const b = `refs/heads/scale/${this.spec.run}-${this.spec.i}-${this.branches++}`;
      const { pack, commit } = onePack(`${b.slice(11)}.bin`, new Uint8Array(40_960).map((_, k) => (k * 31 + g) & 255), this.spec.main, b, Math.floor(this.now() / 1000));
      const r = await this.git("POST", "/git-receive-pack", tok, { "content-type": "application/x-git-receive-pack-request" }, receiveBody(b, null, commit, pack), true);
      const why = r.status === 200 ? pushResult(r.text) : null;
      done("push", why === "ok" || r.status !== 200 ? r : { ...r, status: 409, body: why });
      if (why === "ok") done("unref", await this.api("DELETE", `/git/refs/${b.slice(5)}`, tok));
    } else if (kind === "ci") {
      await fetchMain("ci", 1);
    } else {
      const ls = done("ls-refs", await this.git("POST", "/git-upload-pack", tok, v2, pktBody(["command=ls-refs", null, "ref-prefix refs/heads/"])));
      if (ls.status === 200) await fetchMain("fetch", 1);
    }
    this.note(`cmd:${kind}`, ms, last, step);
  }

  /** A GraphQL query at the edge's `/api/graphql`, as `api` sends REST. */
  async gql(tok, body) {
    await this.slots.take();
    const t = this.now();
    try {
      const r = await fetch(`${this.spec.edge}/api/graphql`, { method: "POST", signal: AbortSignal.timeout(120_000), body: JSON.stringify(body),
        headers: { authorization: `bearer ${tok}`, "content-type": "application/json", "user-agent": "graftyard-scale" } });
      this.slots.give();
      const text = await r.text();
      let b = null;
      try { b = JSON.parse(text); } catch { b = text.slice(0, 200); }
      return { status: r.status === 200 && b?.errors ? 502 : r.status, body: b, ms: this.now() - t };
    } catch (e) { this.slots.give(); this.err(e); return { status: 0, body: String(e).slice(0, 200), ms: this.now() - t }; }
  }

  /** A web page, `graft-front`'s path under the edge's origin, read whole. */
  async page(tok, path) {
    await this.slots.take();
    const t = this.now();
    try {
      // `||`: run7.sh passes WEB unset as "", which `??` kept, so every page went to a bare path (status 0).
      const r = await fetch(`${this.spec.web || this.spec.edge}${path}`, { signal: AbortSignal.timeout(120_000),
        headers: { authorization: `token ${tok}`, accept: "text/html", "user-agent": "graftyard-scale" } });
      this.slots.give();
      await r.arrayBuffer();
      return { status: r.status, body: null, ms: this.now() - t };
    } catch (e) { this.slots.give(); this.err(e); return { status: 0, body: String(e).slice(0, 200), ms: this.now() - t }; }
  }

  /** One command of the mix (row.mjs `one(i)`), as the next user. Each call is sampled; the command's sample is the
   *  sum of its calls' times and its last call's status. */
  async command(g, mixAt, step) {
    // The scale mix steps through its 1,000 by 337, coprime to 1,000, as BF-62's steps through 100 by 37, so a short
    // run still sends its rare kinds (a push is 3 in 1,000).
    if (this.spec.mix === "scale") return this.scaleCommand(g, mixAt, step);
    let [kind, merge] = kindOf(mixAt, this.opened, this.spec.issueCap);
    // `nogit` (bed.sh: no git cache shard runs there) sends a branch step's share as comments.
    if (kind === "branch" && this.spec.mix === "nogit") kind = "comment";
    const tok = this.users[this.u++ % this.users.length].token;
    let ms = 0, last = 0;
    const call = async (k, method, path, body) => {
      const r = await this.api(method, path, tok, body);
      this.note(k, r.ms, r.status, step);
      ms += r.ms; last = r.status;
      this.calls++;
      if (r.status >= 500 || r.status === 429 || r.status === 0) this.failed++;
      if (k === "patch") {
        const now = this.now();
        this.patches.push([now, r.ms]);
        while (this.patches.length && this.patches[0][0] < now - GUARD_KEEP_MS) this.patches.shift();
      }
      if (r.status >= 400 || r.status === 0) {
        const key = `${k} ${r.status} ${String(r.body?.message ?? r.body ?? "").slice(0, 80)}`;
        this.errors[key] = (this.errors[key] ?? 0) + 1;
      }
      // Each 5xx and 429, by step, call and reason (`plan.mjs` `shedReason`). Nothing is retried: this is each call's
      // first and only answer, so the count is BF-62's.
      if (r.status >= 500 || r.status === 429) {
        const key = `${step}\t${k}\t${r.status}\t${shedReason(r.body?.message ?? r.body)}`;
        this.refused[key] = (this.refused[key] ?? 0) + 1;
      }
      return r;
    };
    if (kind === "comment") {
      await call("comment", "POST", `/issues/${this.spec.firstIssue + (g % this.spec.issues)}/comments`, { body: `load comment ${this.spec.run} ${g}` });
    } else if (kind === "issue") {
      const k = this.opened++;
      const o = await call("issue", "POST", "/issues", { title: `cal issue ${this.spec.i}.${k}`, body: `opened under load ${g}` });
      if (o.status === 201) {
        const c = await call("comment", "POST", `/issues/${o.body.number}/comments`, { body: `first comment on ${o.body.number}` });
        // row.mjs `after` checks each pair's deliveries in order (BF-62's "a comment on #n is never delivered before #n opened").
        if (c.status === 201) this.pairs.push({ n: o.body.number, comment: c.body.id });
      }
    } else if (kind === "branch") {
      const b = `load/${this.spec.run}-${this.spec.i}-${this.branches++}`, main = this.spec.main;
      const ref = await call("ref", "POST", "/git/refs", { ref: `refs/heads/${b}`, sha: main });
      const t = ref.status === 201 && await call("tree", "POST", "/git/trees", { base_tree: main, tree: [{ path: `${b}.txt`, mode: "100644", type: "blob", content: `${b}\n` }] });
      const cm = t?.status === 201 && await call("commit", "POST", "/git/commits", { message: b, tree: t.body.sha, parents: [main] });
      const up = cm?.status === 201 && await call("patch", "PATCH", `/git/refs/heads/${b}`, { sha: cm.body.sha });
      const p = up?.status === 200 && await call("pr", "POST", "/pulls", { title: b, head: b, base: "main" });
      const m = p?.status === 201 && merge && await call("merge", "PUT", `/pulls/${p.body.number}/merge`, { merge_method: "squash" });
      // A merged PR's head branch is deleted, as GitHub's "automatically delete head branches" does, so the network's
      // refs stay near the branch steps in flight (the lead's ruling, 2026-12-07; `m7-wp4-bf62.md`, "named-refs").
      // A step that made its branch but did not merge it (a step with no merge, or a PR, patch or merge that failed)
      // deletes it too, as GitHub's would once its PR closed: the rerun of BF-62's full row (graft-m7full2) kept 14,735
      // `load/*` branches after 40 minutes, 160 made a minute against 4 merged, and the git cache's validate slowed with
      // them. Its PR, when it opened, stays as an open PR on a deleted head.
      if (ref.status === 201 && this.spec.deleteMerged) await call("unref", "DELETE", `/git/refs/heads/${b}`);
    } else {
      await call("release", "POST", "/releases", { tag_name: `cal-${this.spec.run}-${g}`, target_commitish: "main", name: `release ${g}` });
    }
    this.note(`cmd:${kind}`, ms, last, step);
  }

  live() { return this.now() < this.end && !this.stopped; }

  async go() {
    this.startLateMs = this.now() - this.t0;
    this.state = "running";
    const lag = (async () => { while (this.live()) { const t = this.now(); await sleep(500); this.lags.push(this.now() - t - 500); } })();
    const saver = (async () => { while (this.live()) { await sleep(this.spec.flushMs ?? 30_000); if (this.live()) await this.flush(false).catch((e) => this.err(e)); } })();
    // Each client sends at rate / n a second, evenly spaced from a random phase, so the fleet's sends do not line up.
    await sleep(this.t0 - this.now());
    // Spaced over the clients that started (`/start`'s `sending`), so the fleet still offers each step's rate. `/start`
    // may set it after t0 (graft-m7full8's took 44 s of the driver's 30), so `Bf62Load.sending` also moves it live.
    this.sending ??= (await this.obj.ctx.storage.get("sending")) ?? this.spec.n;
    let next = this.now() + Math.random() * 1000 * this.sending / this.spec.steps[0][0];
    while (this.live()) {
      const s = stepAt(next, this.t0, this.spec.steps);
      if (!s) break;
      await sleep(next - this.now());
      if (!this.live()) break;
      if (this.inflight.size < this.spec.maxInFlight) {
        // `g` names the command uniquely across clients. The kind comes from this client's own count, so each client
        // sends the whole mix whatever n is (by g alone, n = 200 would give client i only the kind of i % 100). The
        // count steps through the mix's 100 by 37, coprime to 100, so any minute of a client's commands holds each
        // kind in its share and its users' writes a minute stay near the mean (in order, the 20 branch steps of
        // r = 70..89 would fall in one stretch); the clients start spread over the 100.
        const g = this.c * this.spec.n + this.spec.i;
        const at = this.spec.mix === "scale" ? (this.c++ * 337 + Math.floor((this.spec.i * 1000) / this.spec.n)) % 1000
          : (this.c++ * 37 + Math.floor((this.spec.i * 100) / this.spec.n)) % 100;
        const p = this.command(g, at, s.k).catch((e) => this.err(e));
        this.inflight.add(p); void p.finally(() => this.inflight.delete(p));
      } else this.note("skipped", 0, "cap", s.k);
      next += 1000 * this.sending / s.rate;
      // A client that fell more than 2 s behind its schedule resumes from now: the sends it missed count as skipped.
      if (this.now() - next > 2000) {
        const missed = Math.floor((this.now() - next) * s.rate / (1000 * this.sending));
        for (let k = 0; k < missed; k++) this.note("skipped", 0, "late", s.k);
        next = this.now();
      }
    }
    this.state = "tail";
    this.cutAtTail = await Promise.race([Promise.allSettled([...this.inflight]).then(() => 0), sleep(TAIL_MS).then(() => this.inflight.size)]);
    void saver.catch(() => undefined);
    await lag;
    await this.flush(true);
    this.state = "done";
    // The spec holds the users' tokens: kept only while the run needs them.
    await this.obj.ctx.storage.delete("spec");
    await this.obj.ctx.storage.put("done", true);
  }
  summary() {
    const w = this.slots.waits, l = this.lags, mx = (xs) => (xs.length ? Math.max(...xs) : 0);
    return { i: this.spec.i, sending: this.sending ?? null, state: this.state, startLateMs: this.startLateMs ?? null, cutAtTail: this.cutAtTail ?? null, users: this.users.length,
      inflight: this.inflight.size, calls: this.calls, failed: this.failed, gitBytes: this.gitBytes ?? 0, patches: this.patches, pairs: this.pairs, errors: this.errors, refused: this.refused, slotWaits: { n: w.length, max: mx(w) }, lagMs: { n: l.length, max: mx(l) } };
  }
  async flush(done) {
    const chunk = { run: this.spec.run, i: this.spec.i, seq: this.seq = (this.seq ?? 0) + 1, done, samples: this.samples, ...(done ? { summary: this.summary() } : {}) };
    this.samples = [];
    const gz = await new Response(new Blob([JSON.stringify(chunk)]).stream().pipeThrough(new CompressionStream("gzip"))).arrayBuffer();
    // The boot: a client restarted by its watchdog alarm (`Bf62Load.alarm`) starts `seq` again, so its chunks must not
    // overwrite the earlier boot's.
    await this.env.BUCKET.put(`runs/${this.spec.run}/${this.spec.i}/${this.boot ?? 0}-${String(chunk.seq).padStart(5, "0")}.json.gz`, gz);
  }
}

/** A load client, running one spec from its alarm. */
export class Bf62Load extends DurableObject {
  async begin(spec) {
    // Tests only: a planted refusal of client i's first `failBegin[i]` tries (`cal.test.mjs`).
    if ((spec.failBegin?.[spec.i] ?? 0) > spec.attempt) throw new Error("internal error; planted");
    await this.ctx.storage.deleteAll();
    this.run = null;
    await this.ctx.storage.put("spec", spec);
    await this.ctx.storage.setAlarm(Math.max(Date.now(), spec.t0 - 20_000));
  }
  /** Starts the run and returns: an alarm handler runs 15 minutes at most; the run's fetches keep the object in
   *  memory past that (Load34, measured 2026-11-20). The alarm then fires every WATCHDOG_MS while the run lasts, so
   *  an object reset under a long run (BF-62's full row: 2.4 h) starts it again from its stored spec as a new boot;
   *  the commands it held in flight and the samples since its last flush are lost. */
  async alarm() {
    if ((await this.ctx.storage.get("done")) || (await this.ctx.storage.get("stopped"))) return;
    const spec = await this.ctx.storage.get("spec");
    if (!spec) return;
    if (Date.now() < spec.t0 + stepsMs(spec.steps)) await this.ctx.storage.setAlarm(Math.max(Date.now(), spec.t0) + WATCHDOG_MS);
    if (this.run) return;
    const boot = ((await this.ctx.storage.get("boot")) ?? -1) + 1;
    await this.ctx.storage.put("boot", boot);
    this.run = new Run(this, spec);
    // A later boot's command numbers and branch names start past the earlier boots', so its refs and tags are new.
    this.run.boot = boot; this.run.c = this.run.branches = boot * 10_000_000;
    void this.run.go().catch((e) => { this.run.state = `failed ${String(e).slice(0, 120)}`; });
  }
  async progress() {
    if (this.run) return this.run.summary();
    const spec = await this.ctx.storage.get("spec");
    return { state: (await this.ctx.storage.get("done")) ? "done" : !spec ? "idle" : spec.t0 < Date.now() ? "lost" : "waiting" };
  }
  /** Kept in storage, so the watchdog never starts a stopped run again. */
  async stop() { if (this.run) this.run.stopped = true; await this.ctx.storage.put("stopped", true); }
  /** The clients that started, which `go` spaces its sends over. */
  async sending(n) { await this.ctx.storage.put("sending", n); if (this.run) this.run.sending = n; }
  async forget() { this.run = null; await this.ctx.storage.deleteAlarm(); await this.ctx.storage.deleteAll(); }
}

const json = (v, status = 200) => Response.json(v, { status });

export default {
  async fetch(req, env) {
    if (req.headers.get("authorization") !== `Bearer ${env.TOKEN}`) return new Response("unauthorized", { status: 401 });
    const url = new URL(req.url);
    const stub = (name) => env.LOAD.get(env.LOAD.idFromName(name));
    const all = (n, f) => Promise.all(Array.from({ length: n }, (_, i) => f(i)));
    // The clients a route reaches: `/start`'s `clients` ([i, object name]), or every `<run>-<i>` of n.
    const clients = ({ run, n, clients: c }) => c ?? Array.from({ length: n }, (_, i) => [i, `${run}-${i}`]);
    const each = (b, f) => { const c = clients(b); return all(c.length, (k) => f(c[k][0], stub(c[k][1]))); };
    try {
      switch (url.pathname) {
        case "/start": {
          // Each client's `begin` alone, START_PAR at once, each tried START_TRIES times on its object: the F334 row's
          // four `/start`s each failed on one of 240 begins at once ("internal error", the rest canceled), and one
          // refusal failed them all (`tests/m7/results/m7-wp4-bf62.md`, "F334 reproduction, first try"). A client whose
          // object still refuses tries FRESH_TRIES fresh objects (`<run>-<i>.<k>`), its refused ones forgotten so none
          // runs. If START_MIN of the clients started, the load runs on them, each sending a larger share so the fleet
          // still offers the rate (`sending`); below it, nothing runs.
          const { spec } = await req.json();
          const started = [], failed = [];
          let next = 0;
          await all(Math.min(START_PAR, spec.n), async () => {
            for (let i = next++; i < spec.n; i = next++) {
              let err = null, attempt = 0;
              for (let f = 0; f <= FRESH_TRIES && err !== undefined; f++) {
                if (f) await sleep(1000 * 2 ** (f - 1));
                const name = f ? `${spec.run}-${i}.${f}` : `${spec.run}-${i}`;
                for (let k = 0; k < (f ? 1 : START_TRIES); k++) {
                  try { await stub(name).begin({ ...spec, i, attempt: attempt++ }); started.push([i, name]); err = undefined; break; }
                  catch (e) { err = e; if (!f && k + 1 < START_TRIES) await sleep(500 * (k + 1)); }
                }
                if (err !== undefined) await stub(name).forget().catch(() => undefined);
              }
              if (err !== undefined) failed.push([i, String(err).slice(0, 120)]);
            }
          });
          started.sort((a, b) => a[0] - b[0]);
          const why = { started: started.length, of: spec.n, failed: failed.sort((a, b) => a[0] - b[0]).slice(0, 10) };
          if (started.length < Math.floor(spec.n * START_MIN)) {
            await all(started.length, (k) => stub(started[k][1]).forget().catch(() => undefined));
            return json({ error: `${failed.length} of ${spec.n} clients did not start`, ...why }, 500);
          }
          if (failed.length) await all(started.length, (k) => stub(started[k][1]).sending(started.length));
          return json({ ...why, clients: started });
        }
        case "/progress": {
          return json(await each(await req.json(), (i, o) => o.progress().catch((e) => ({ i, state: `unreachable ${String(e).slice(0, 80)}` }))));
        }
        case "/stop": { const b = await req.json(); await each(b, (_, o) => o.stop().catch(() => undefined)); return json({ stopped: clients(b).length }); }
        case "/forget": {
          // Each client's state and its run's chunks, which the driver has collected by now: the third calibration row's
          // teardown, emptying 2,000-odd chunks one DELETE at a time, ran out its 600 s and left the bucket.
          const b = await req.json(), { run } = b;
          await each(b, (_, o) => o.forget().catch(() => undefined));
          let cursor, gone = 0;
          do {
            const l = await env.BUCKET.list({ prefix: `runs/${run}/`, cursor, limit: 1000 });
            if (l.objects.length) { await env.BUCKET.delete(l.objects.map((o) => o.key)); gone += l.objects.length; }
            cursor = l.truncated ? l.cursor : undefined;
          } while (cursor);
          return json({ forgot: clients(b).length, chunks: gone });
        }
        case "/list": {
          const prefix = url.searchParams.get("prefix") ?? "";
          if (!prefix.startsWith("runs/")) return json({ error: "runs/ keys only" }, 400);
          const keys = [];
          let cursor;
          do { const l = await env.BUCKET.list({ prefix, cursor, limit: 1000 }); keys.push(...l.objects.map((o) => o.key)); cursor = l.truncated ? l.cursor : undefined; } while (cursor);
          return json({ keys });
        }
        case "/get": {
          const key = url.searchParams.get("key") ?? "";
          if (!key.startsWith("runs/")) return json({ error: "runs/ keys only" }, 400);
          const o = await env.BUCKET.get(key);
          return o ? new Response(o.body, { headers: { "content-type": "application/gzip" } }) : json({ error: "not found" }, 404);
        }
      }
    } catch (e) { return json({ error: String(e) }, 500); }
    return json({ error: "not found" }, 404);
  },
};
