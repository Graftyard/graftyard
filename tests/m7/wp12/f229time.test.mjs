// F229's harness clock rules (`f229time.mjs`), replayed on the runs the hosted rows recorded, read back through
// `/_bed/identity` `ranges` on 2026-12-06. Run 4b's `wake` stamped its start with an orb clock 70 s ahead of the edge
// and missed run 28; these replays must pick the cruft run whatever the orb's clock, ahead or behind.
//   node --test tests/m7/wp12/f229time.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { cruftRun, deadline, edgeOffset, edgeSince, newestRun, toOrb } from "./f229time.mjs";

// Run 4b (`f229u`, root 65553): 28 wrote the generation holding X. `wake` would read the root's newest run, 15,
// before its root push.
const run4b = [
  { index: 15, at: 1796542837923, keep: ["01M954RBRJT6HV7P2VYH77N5BP"] },
  { index: 28, at: 1796543545407, keep: ["01M955DXGQKYRVZWKP5E8R7KKK", "01M955DYKFKYRVZWKP5E8R7KKK"] },
  { index: 29, at: 1796544150919, keep: ["01M9560DYCGJ718SP1VJ0WDWPZ"] },
  { index: 30, at: 1796544337479, keep: ["01M956641M0PMC2D8W41S9GY6V"] },
];
// Run 3 (`f229s`, root 65548): 15 wrote the generation; there was no earlier run.
const run3 = [
  { index: 15, at: 1796495037026, keep: ["01M93Q5HHQABKA36YM62V9FKFP", "01M93Q5JW0ABKA36YM62V9FKFP"] },
  { index: 26, at: 1796495663699, keep: ["01M93QRQ4XFXG4A90APZ85ZBBK"] },
  { index: 29, at: 1796495850171, keep: ["01M93QYCYX11AFZA7D4EARSKGR"] },
];

// The harness's rule before this fix, copied: the first run with a new generation whose edge time is past the
// orb-stamped wake.
const oldRule = (runs, wokeOrb) =>
  runs.find((r, k) => r.at > wokeOrb && r.keep.slice(1).some((id) => !(runs[k - 1]?.keep ?? []).includes(id)));

// The wake as each run saw it, with the orb's clock `skew` off the edge: the root's newest run before the root push,
// read by index. The rule reads no time, so the skew cannot move its answer.
function wake(runs, beforeIndex, skew) {
  const seen = runs.filter((r) => r.index <= beforeIndex).map((r) => ({ ...r, orbAt: r.at + skew }));
  return cruftRun(runs, newestRun(seen));
}

for (const skew of [0, 70_000, -70_000]) {
  test(`run 4b's wake picks run 28 with the orb ${skew / 1000} s off the edge`, () => {
    assert.equal(wake(run4b, 15, skew)?.index, 28);
  });
  test(`run 3's runs pick run 15 with the orb ${skew / 1000} s off the edge`, () => {
    assert.equal(wake(run3, 0, skew)?.index, 15);
  });
}

// +70 s, the failure run 4b hit: the orb-stamped wake (07:53:08.8Z) is past run 28's edge time (07:52:25Z).
test("the old time rule misses run 28 at +70 s", () => {
  assert.equal(oldRule(run4b, 1796543588753), undefined);
});

// -70 s, the other direction: an orb clock behind stamps the wake early, so a generation written just before the
// wake looks newer. Run 3's run 15 with the root push 30 s after it: the old rule takes 15, which predates the wake;
// the index rule, which read 15 as the newest run before the push, waits for a later one.
test("the old time rule takes a pre-wake run at -70 s; the index rule does not", () => {
  assert.equal(oldRule(run3, run3[0].at + 30_000 - 70_000)?.index, 15);
  assert.equal(cruftRun(run3, 15), null);
});

test("no new generation since the wake reads as none yet", () => {
  assert.equal(cruftRun(run4b, 28), null, "29 and 30 keep no generation 28 did not");
  assert.equal(cruftRun([], 0), null);
});

// The edge's offset from `Date` headers, ahead and behind, within a second, and the cruft run's expiry in orb time.
for (const skew of [70_000, -70_000, 3_000]) {
  test(`edgeOffset reads a ${skew / 1000} s skew within a second`, () => {
    const samples = [0, 337, 812].map((ms) => {
      const edge = 1796543545407 + ms; // the edge's true time when it wrote the header
      return { sent: edge + skew - 40, got: edge + skew + 45, date: Math.floor(edge / 1000) * 1000 };
    });
    const off = edgeOffset(samples);
    assert.ok(Math.abs(off - skew) <= 1000, `${off} vs ${skew}`);
    const due = toOrb(run4b[1].at + 600_000, off);
    assert.ok(Math.abs(due - (run4b[1].at + 600_000 + skew)) <= 1000);
  });
}

// Run 5c: the orb 68 s ahead, the search started at the orb's 15:49:40Z and the first site's rehydrate line at
// Cloudflare's 15:48:59Z, after that start. A search from the edge's clock finds it; one from the orb's missed it.
for (const skew of [68_000, -68_000, 0]) {
  test(`edgeSince starts a Workers Logs search before a line logged just after it, the orb ${skew / 1000} s off`, () => {
    const start = Date.parse("2026-12-06T15:48:32Z"); // Cloudflare's time when the chain wrote rescue.since
    const samples = [0, 337, 812].map((ms) => ({ sent: start + ms + skew - 40, got: start + ms + skew + 45,
      date: Math.floor((start + ms) / 1000) * 1000 }));
    const since = Date.parse(edgeSince(start + skew, edgeOffset(samples)));
    const line = start + 1_000;
    assert.ok(since <= line && since >= start - 7_000, `${new Date(since).toISOString()}`);
    if (skew > 0) assert.ok(start + skew > line, "the orb's own clock would have started after the line");
  });
}

test("a deadline runs on the monotonic clock, not the wall clock", () => {
  let t = 1_000;
  const d = deadline(840_000, () => t);
  t += 839_999;
  assert.equal(d.passed(), false);
  t += 2;
  assert.equal(d.passed(), true);
});
