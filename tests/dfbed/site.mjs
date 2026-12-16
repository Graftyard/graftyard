// dfbed's site entry (`run.sh`): capbed's (`tests/capbed/site.mjs`: the site script's own build, test-faults, and
// `/mk?chain=C&record=R`) plus `/m?site=S&chain=C&path=P`, one raw call to member `C#1#fS`, as f276bed's, which the
// driver asks the repository leader for k with (`/bench_seed {"fanout": k}`).
import site, * as classes from "./out/index.js";

export const { Registry, GitShard, HookSequencer, Inbox, LogRelay, RunnerBroker, SearchShard } = classes;

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const RAFT = new Set(["/raft", "/campaign", "/suspect", "/ping", "/rtt", "/join"]);

export const { Member, RateCounter } = classes;

async function mk(env, chain, record) {
  const stub = (s) => env[`MEMBER_${s}`].getByName(`${chain}#${record.generation}#f${s}`);
  const call = async (s, path, body) => {
    const r = await stub(s).fetch(`https://member${path}`, {
      method: body === undefined ? "GET" : "POST",
      headers: { "x-cw-direct": "1" },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
    const t = await r.text();
    let v = t;
    try { v = JSON.parse(t); } catch {}
    return { status: r.status, body: v };
  };
  const joins = [];
  for (const s of record.sites) {
    const me = { site: s, kind: "full", slot: s, generation: record.generation, do_name: `${chain}#${record.generation}#f${s}` };
    joins.push((await call(s, "/join", { chain, me, record })).status);
  }
  let role = null;
  for (let i = 0; i < 50 && role !== "leader"; i++) {
    await call(record.home, "/campaign", {});
    role = (await call(record.home, "/status")).body?.role ?? null;
    if (role !== "leader") await sleep(200);
  }
  return { chain, joins, role };
}

export default class extends site {
  async fetch(req) {
    const url = new URL(req.url);
    if (url.pathname === "/m") {
      const s = url.searchParams.get("site"), chain = url.searchParams.get("chain");
      const stub = this.env[`MEMBER_${s}`].getByName(`${chain}#1#f${s}`);
      const body = req.method === "POST" ? await req.text() : undefined;
      return stub.fetch(`https://member${url.searchParams.get("path")}`, { method: req.method, headers: { "x-cw-direct": "1" }, body });
    }
    if (url.pathname === "/mk") {
      const record = JSON.parse(url.searchParams.get("record"));
      return Response.json(await mk(this.env, url.searchParams.get("chain"), record));
    }
    return super.fetch(req);
  }
}
