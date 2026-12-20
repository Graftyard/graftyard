// k16bed's entry (`run.sh`): the site script's own build with routes in front that drive one three-member group
// (`repo:<n>` with no owner, the test register) like a quiet repository: `/setup` joins it and makes site 0 lead, `/put`
// commits one put through the leader, and `/get` reads once from the leader and once by read-index from site 1.
// Everything else goes to the site script unchanged.
import site, * as classes from "./out/index.js";

// Durable Object duration bills while the object is not hibernatable: a request in flight, or a `setTimeout` pending
// (https://developers.cloudflare.com/durable-objects/concepts/durable-object-lifecycle/). Each site is its own
// isolate here, holding that site's member, so the time this isolate has any timer pending is the member's billable
// idle time. The wrapper counts it, with no timer of its own, and `/timers` reports it.
let iso = null;
const isoId = () => (iso ??= crypto.randomUUID().slice(0, 8));
const setT = globalThis.setTimeout.bind(globalThis), clearT = globalThis.clearTimeout.bind(globalThis);
// Each timer's interval [set, end]: end is when it fired or was cleared, or its due time if neither was seen (a timer
// set in one request and cleared from another may not report either here). `sets` counts timers by delay.
const open = new Map(), done = [], sets = {};
const close = (id) => { const t = open.get(id); if (t) { open.delete(id); done.push([t[0], Date.now(), t[2]]); } };
globalThis.setTimeout = (f, ms, ...a) => {
  sets[ms] = (sets[ms] ?? 0) + 1;
  const id = setT(() => { close(Number(id)); f(...a); }, ms);
  open.set(Number(id), [Date.now(), Date.now() + (ms ?? 0), ms]);
  return id;
};
// workerd's `setTimeout` returns an object, and wasm-bindgen clears a timer by its number, so timers are kept by number.
globalThis.clearTimeout = (id) => { close(Number(id)); clearT(id); };
// The time in [from, to] with any timer pending (`all`), and the same counting only timers of each delay, in ms.
function busy(from, to, only) {
  const now = Date.now();
  const xs = [...done, ...[...open.values()].map(([a, due, ms]) => [a, Math.min(now, due), ms])]
    .filter(([, , ms]) => only === undefined || ms === only).map(([a, b]) => [Math.max(a, from), Math.min(b, to)]).filter(([a, b]) => b > a)
    .sort((x, y) => x[0] - y[0]);
  let total = 0, cur = null;
  for (const [a, b] of xs) {
    if (!cur || a > cur[1]) { if (cur) total += cur[1] - cur[0]; cur = [a, b]; } else cur[1] = Math.max(cur[1], b);
  }
  return total + (cur ? cur[1] - cur[0] : 0);
}
function report(from, to) {
  const by = {};
  for (const ms of Object.keys(sets)) by[ms] = busy(from, to, Number(ms));
  return { iso: isoId(), from, to, all: busy(from, to), byDelay: by, sets: { ...sets } };
}

export const { Member, Registry, GitShard, HookSequencer, Inbox, LogRelay, RunnerBroker, SearchShard } = classes;

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
function rid() {
  const A = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";
  let v = BigInt(Date.now()) & 0xffff_ffff_ffffn;
  for (const b of crypto.getRandomValues(new Uint8Array(10))) v = (v << 8n) | BigInt(b);
  let out = "";
  for (let i = 25; i >= 0; i--) out += A[Number((v >> BigInt(5 * i)) & 31n)];
  return out;
}

export default class extends site {
  async fetch(req) {
    const env = this.env, url = new URL(req.url), chain = url.searchParams.get("chain") ?? "repo:900001";
    const stub = (s) => env[`MEMBER_${s}`].getByName(`${chain}#1#f${s}`);
    const call = async (s, path, body) => {
      const r = await stub(s).fetch(`https://member${path}`, body === undefined ? {} : { method: "POST", body: JSON.stringify(body) });
      const t = await r.text(); let v = t; try { v = JSON.parse(t); } catch {} return { status: r.status, body: v };
    };
    if (url.pathname === "/setup") {
      const record = { name: "Tri", sites: [0, 1, 2], home: 0, generation: 1, moving_from: null, at: 1 };
      for (const s of record.sites) {
        const me = { site: s, kind: "full", slot: s, generation: 1, do_name: `${chain}#1#f${s}` };
        await call(s, "/join", { chain, me, record });
      }
      let role = null;
      for (let i = 0; i < 50 && role !== "leader"; i++) {
        await call(0, "/campaign", {});
        role = (await call(0, "/status")).body?.role ?? null;
        if (role !== "leader") await sleep(200);
      }
      return Response.json({ role });
    }
    if (url.pathname === "/put") {
      const t = Date.now();
      const r = await call(0, "/commit", { rid: rid(), cmd: { kind: "put", key: "k", value: String(t) } });
      return Response.json({ status: r.status, ms: Date.now() - t });
    }
    // One read from the leader, and one read-index read from site 1's follower, as the edge's follower reads go.
    if (url.pathname === "/get") {
      const t = Date.now();
      const a = await call(0, "/read", { key: "k" }), b = await call(1, "/read", { key: "k", index: true });
      return Response.json({ status: [a.status, b.status], ms: Date.now() - t });
    }
    // A site's isolate's timer time between `from` and `to` (ms since the epoch): this isolate's, or with `?site=1|2`
    // that site's through its service binding.
    if (url.pathname === "/timers") {
      const site = url.searchParams.get("site");
      if (site && site !== env.SITE_ID) return env[`SITE_${site}`].fetch(req);
      return Response.json(report(Number(url.searchParams.get("from") ?? 0), Number(url.searchParams.get("to") ?? Date.now())));
    }
    return super.fetch(req);
  }
}
