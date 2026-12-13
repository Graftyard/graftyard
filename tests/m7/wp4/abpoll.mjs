// F334's `leader-drain` A/B row (`decisions/DECISIONS.md`, "`leader-drain`"; the lead's GO, 2026-12-08): every 10 s,
// each voter's `/stats?summary=1&reset=1` (the 10 s since the last read) to OUT, from `cal`'s start to the row's end.
// Every read also turns the voter's per-input `work` lines on (`work=1`, test installs) and sets its inbound bound's
// hold: the default (`hold=off`) until the load's third step starts (the steps `cal.jsonl`'s start kept), then HOLD_MS
// (500) with floor FLOOR (32), since INBOUND_FLOOR (256) would hold the limit at 256 at row (6)'s drain. Set on every
// read, so a voter that reset is back on the knob within one read. Step times come from `cal.jsonl`'s start line (the load's t0 is its `at` plus 30 s) on
// the orb's clock, which this moves to Cloudflare's by the edge's `Date` header, as the load clients run on it.
//   M7W4=~/.graft-m7cal P=graft-m7cal GRAFT_TOOLS_EDGE=... node tests/m7/wp4/abpoll.mjs OUT
import { appendFileSync, existsSync, readFileSync } from "node:fs";

const out = process.argv[2];
const marks = `${process.env.HOME}/.cache/${(process.env.P ?? "graft-m7cal").replace(/^graft-/, "")}/marks.log`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const HOLD_MS = Number(process.env.HOLD_MS ?? 500), FLOOR = Number(process.env.FLOOR ?? 32);
const KEEP = ["commitMs", "queueMs", "queueSlotMs", "queuePostMs", "heldAtAppend", "cycleMs", "roundMs", "confirmMs",
  "confirmSplit", "depsMs", "appendMs", "applyMs", "entries", "commands", "inputWait", "clientBound", "wasmMemMb",
  "admission", "shedReads", "foldReads", "inbound", "leadPhases"];
const done = () => existsSync(marks) && /chain: (down|done|exit)/.test(readFileSync(marks, "utf8"));
// START: the chain mark that starts the poll (`cal`; BF-62's full row, which runs no `cal`, polls from `before|load`).
const START = new RegExp(`chain: (${process.env.START ?? "cal"})\\b`);
const started = () => existsSync(marks) && START.test(readFileSync(marks, "utf8"));

// The orb clock less Cloudflare's, in ms, from the edge's `Date` header (1 s resolution; the median of five reads).
async function offset() {
  const xs = [];
  for (let i = 0; i < 5; i++) {
    const a = Date.now(), r = await fetch(lib.TOOLS, { method: "HEAD" }).catch(() => null), b = Date.now();
    const d = r && Date.parse(r.headers.get("date") ?? "");
    if (d) xs.push((a + b) / 2 - (d + 500));
    await lib.sleep(1100);
  }
  return xs.sort((p, q) => p - q)[xs.length >> 1] ?? 0;
}

// A restart after the row (the orb service's) writes nothing.
while (!started() || done()) {
  if (done()) process.exit(0);
  await sleep(10_000);
}
// The install's files exist only once `prep` and `seed` ran, so the shared helpers load now.
const lib = await import(process.cwd() + "/tests/m7/wp4/lib.mjs");
const chain = `repo:${lib.seed.repo}`, cal = `${lib.ROW}/cal.jsonl`;
const off = await offset();
lib.row(out, { t: Date.now(), offsetMs: Math.round(off) });

// Where the busiest Durable Objects ran in the last five minutes, from the account's GraphQL analytics, which drop a
// namespace's rows once teardown deletes it: `doev.py`'s object ids name the voters among them.
async function colos() {
  const q = `query($a:String!,$f:Time!,$t:Time!){viewer{accounts(filter:{accountTag:$a}){p:durableObjectsPeriodicGroups(
    limit:2000,filter:{datetime_geq:$f,datetime_leq:$t}){dimensions{objectId coloCode} sum{cpuTime}}}}}`;
  const now = Date.now();
  const r = await fetch("https://api.cloudflare.com/client/v4/graphql", { method: "POST",
    headers: { authorization: `Bearer ${process.env.CLOUDFLARE_API_TOKEN}`, "content-type": "application/json" },
    body: JSON.stringify({ query: q, variables: { a: process.env.CLOUDFLARE_ACCOUNT_ID,
      f: new Date(now - 300_000).toISOString(), t: new Date(now).toISOString() } }) }).then((x) => x.json());
  const by = new Map();
  for (const g of r.data?.viewer?.accounts?.[0]?.p ?? []) {
    const k = `${g.dimensions.objectId} ${g.dimensions.coloCode}`;
    by.set(k, (by.get(k) ?? 0) + g.sum.cpuTime / 1e6);
  }
  return [...by].sort((a, b) => b[1] - a[1]).slice(0, 12).map(([k, s]) => [...k.split(" "), +s.toFixed(1)]);
}
let switchAt = null, controlAt = Infinity, lastColos = 0;
for (;;) {
  const t = Date.now();
  if (t - lastColos >= 60_000) {
    lastColos = t;
    lib.row(out, { t, colos: await colos().catch((e) => String(e).slice(0, 120)) });
  }
  if (switchAt === null && existsSync(cal)) {
    const start = readFileSync(cal, "utf8").split("\n").filter(Boolean).map((l) => JSON.parse(l)).find((l) => l.start);
    // The steps the load kept: `fitSteps` drops from the top what CAL_STOP_LOAD would not cover (row (7) lost its
    // third step so), and with no third step the knob stays off.
    const steps = start?.start.steps ?? [];
    if (start && steps.length >= 3) {
      // The clients start each step on their own clock (Cloudflare's), at t0 plus the earlier steps' seconds.
      // A fourth step is the control: the hold back off and the `work` lines off, so it reads the second step's
      // drain on this install with no instrument running.
      const at = (k) => Date.parse(start.at) + 30_000 + steps.slice(0, k).reduce((s, x) => s + x[1], 0) * 1000 + off;
      switchAt = at(2);
      controlAt = steps.length >= 4 ? at(3) : Infinity;
      lib.row(out, { t, switchAt, controlAt });
    }
  }
  // KNOB=off (BF-62's full row): the defaults on every read, no `work` lines and no hold.
  const knob = process.env.KNOB === "off" || t >= controlAt ? "work=0&hold=off"
    : `work=1&${switchAt !== null && t >= switchAt ? `hold=${HOLD_MS}&floor=${FLOOR}` : "hold=off"}`;
  const sts = await lib.statuses(chain).catch(() => []);
  for (const s of sts) {
    const st = (await lib.voter(chain, s.site, `/stats?summary=1&reset=1&${knob}`, undefined, 15_000).catch(() => ({ v: {} }))).v ?? {};
    lib.row(out, { t, knob, site: s.site, role: s.role ?? s.error?.slice(0, 40) ?? null, term: s.term ?? null,
      ...Object.fromEntries(KEEP.map((k) => [k, st[k] ?? null])) });
  }
  if (done()) break;
  await lib.sleep(Math.max(0, 10_000 - (Date.now() - t)));
}
