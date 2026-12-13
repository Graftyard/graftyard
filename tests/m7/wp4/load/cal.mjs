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
import { kindOf, shedReason, stepAt, stepsMs, usersFor } from "./plan.mjs";

const sleep = (ms) => new Promise((r) => setTimeout(r, Math.max(0, ms)));
const TAIL_MS = 130_000;
/** `/start`'s begins at once, and the tries of each [guess: well under the account's subrequest limits, and a refusal
 *  that clears within a few seconds]. */
const START_PAR = 24, START_TRIES = 5;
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
  async api(method, path, tok, body) {
    await this.slots.take();
    const t = this.now();
    try {
      const r = await fetch(`${this.spec.edge}/api/v3/repos/${this.spec.repo}${path}`, { method, signal: AbortSignal.timeout(120_000),
        headers: { authorization: `token ${tok}`, accept: "application/vnd.github+json", "user-agent": "graftyard-bf62cal",
          ...(body ? { "content-type": "application/json" } : {}) }, body: body && JSON.stringify(body) });
      this.slots.give();
      const text = await r.text();
      let b = null;
      try { b = text ? JSON.parse(text) : null; } catch { b = text.slice(0, 200); }
      return { status: r.status, body: b, ms: this.now() - t };
    } catch (e) {
      this.slots.give();
      this.err(e);
      return { status: 0, body: String(e).slice(0, 200), ms: this.now() - t };
    }
  }

  /** One command of the mix (row.mjs `one(i)`), as the next user. Each call is sampled; the command's sample is the
   *  sum of its calls' times and its last call's status. */
  async command(g, mixAt, step) {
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
    let next = this.now() + Math.random() * 1000 * this.spec.n / this.spec.steps[0][0];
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
        const at = (this.c++ * 37 + Math.floor((this.spec.i * 100) / this.spec.n)) % 100;
        const p = this.command(g, at, s.k).catch((e) => this.err(e));
        this.inflight.add(p); void p.finally(() => this.inflight.delete(p));
      } else this.note("skipped", 0, "cap", s.k);
      next += 1000 * this.spec.n / s.rate;
      // A client that fell more than 2 s behind its schedule resumes from now: the sends it missed count as skipped.
      if (this.now() - next > 2000) {
        const missed = Math.floor((this.now() - next) * s.rate / (1000 * this.spec.n));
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
    return { i: this.spec.i, state: this.state, startLateMs: this.startLateMs ?? null, cutAtTail: this.cutAtTail ?? null, users: this.users.length,
      inflight: this.inflight.size, calls: this.calls, failed: this.failed, patches: this.patches, pairs: this.pairs, errors: this.errors, refused: this.refused, slotWaits: { n: w.length, max: mx(w) }, lagMs: { n: l.length, max: mx(l) } };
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
  async forget() { this.run = null; await this.ctx.storage.deleteAlarm(); await this.ctx.storage.deleteAll(); }
}

const json = (v, status = 200) => Response.json(v, { status });

export default {
  async fetch(req, env) {
    if (req.headers.get("authorization") !== `Bearer ${env.TOKEN}`) return new Response("unauthorized", { status: 401 });
    const url = new URL(req.url);
    const stub = (run, i) => env.LOAD.get(env.LOAD.idFromName(`${run}-${i}`));
    const all = (n, f) => Promise.all(Array.from({ length: n }, (_, i) => f(i)));
    try {
      switch (url.pathname) {
        case "/start": {
          // Each client's `begin` alone, START_PAR at once, each tried START_TRIES times on a fresh stub: the F334 row's
          // four `/start`s each failed on one of 240 begins at once ("internal error", the rest canceled), and one
          // refusal failed them all (`tests/m7/results/m7-wp4-bf62.md`, "F334 reproduction, first try").
          const { spec } = await req.json();
          const failed = [];
          let next = 0;
          await all(Math.min(START_PAR, spec.n), async () => {
            for (let i = next++; i < spec.n; i = next++) {
              for (let k = 0; ; k++) {
                try { await stub(spec.run, i).begin({ ...spec, i }); break; }
                catch (e) { if (k + 1 >= START_TRIES) { failed.push([i, String(e).slice(0, 120)]); break; } await sleep(500 * (k + 1)); }
              }
            }
          });
          if (failed.length) return json({ error: `${failed.length} of ${spec.n} clients did not start`, failed: failed.slice(0, 5) }, 500);
          return json({ started: spec.n });
        }
        case "/progress": {
          const { run, n } = await req.json();
          return json(await all(n, (i) => stub(run, i).progress().catch((e) => ({ i, state: `unreachable ${String(e).slice(0, 80)}` }))));
        }
        case "/stop": { const { run, n } = await req.json(); await all(n, (i) => stub(run, i).stop().catch(() => undefined)); return json({ stopped: n }); }
        case "/forget": {
          // Each client's state and its run's chunks, which the driver has collected by now: the third calibration row's
          // teardown, emptying 2,000-odd chunks one DELETE at a time, ran out its 600 s and left the bucket.
          const { run, n } = await req.json();
          await all(n, (i) => stub(run, i).forget().catch(() => undefined));
          let cursor, gone = 0;
          do {
            const l = await env.BUCKET.list({ prefix: `runs/${run}/`, cursor, limit: 1000 });
            if (l.objects.length) { await env.BUCKET.delete(l.objects.map((o) => o.key)); gone += l.objects.length; }
            cursor = l.truncated ? l.cursor : undefined;
          } while (cursor);
          return json({ forgot: n, chunks: gone });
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
