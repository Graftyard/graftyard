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
  "admission", "shedReads", "foldReads"];
const done = () => existsSync(marks) && /chain: (down|done|exit)/.test(readFileSync(marks, "utf8"));
const started = () => existsSync(marks) && /chain: cal/.test(readFileSync(marks, "utf8"));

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
let switchAt = null;
for (;;) {
  const t = Date.now();
  if (switchAt === null && existsSync(cal)) {
    const start = readFileSync(cal, "utf8").split("\n").filter(Boolean).map((l) => JSON.parse(l)).find((l) => l.start);
    // The steps the load kept: `fitSteps` drops from the top what CAL_STOP_LOAD would not cover (row (7) lost its
    // third step so), and with no third step the knob stays off.
    const steps = start?.start.steps ?? [];
    if (start && steps.length >= 3) {
      // The clients start each step on their own clock (Cloudflare's), at t0 plus the earlier steps' seconds.
      switchAt = Date.parse(start.at) + 30_000 + (steps[0][1] + steps[1][1]) * 1000 + off;
      lib.row(out, { t, switchAt });
    }
  }
  const knob = switchAt !== null && t >= switchAt ? `hold=${HOLD_MS}&floor=${FLOOR}` : "hold=off";
  const sts = await lib.statuses(chain).catch(() => []);
  for (const s of sts) {
    const st = (await lib.voter(chain, s.site, `/stats?summary=1&reset=1&work=1&${knob}`, undefined, 15_000).catch(() => ({ v: {} }))).v ?? {};
    lib.row(out, { t, knob, site: s.site, role: s.role ?? s.error?.slice(0, 40) ?? null, term: s.term ?? null,
      ...Object.fromEntries(KEEP.map((k) => [k, st[k] ?? null])) });
  }
  if (done()) break;
  await lib.sleep(Math.max(0, 10_000 - (Date.now() - t)));
}
