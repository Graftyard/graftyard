// F229's harness never compares the orb's clock with the edge's (run 4b, `tests/m7/results/f229-network-gc-hosted.md`):
// an orb's clock may run tens of seconds off Cloudflare's (70 s ahead and unsynchronized on run 4b's orb, 3 s on the
// lead's). Run order is read by index, the edge's times are turned into orb times through an offset read from the
// edge's own `Date` header, and a wait's bound runs on the orb's monotonic clock. Pure, so
// `tests/m7/wp12/f229time.test.mjs` replays recorded runs through it.

// The first root run after index `before` that wrote a new cruft generation: the one holding X. A run's `keep` is its
// live pack, then every kept generation, so a new generation is a `keep` id past the first that the run before did
// not keep.
export function cruftRun(runs, before) {
  const r = runs.find((r, k) => r.index > before && r.keep.slice(1).some((id) => !(runs[k - 1]?.keep ?? []).includes(id)));
  return r ? { index: r.index, at: r.at } : null;
}

// The newest root run's index, 0 before the first.
export const newestRun = (runs) => runs.reduce((m, r) => Math.max(m, r.index), 0);

// orb time minus edge time, from samples of `{ sent, got, date }`: the orb's clock before and after one request, and
// the edge's `Date` header (whole seconds, truncated). The edge's true time at the header lies in [date, date + 1 s),
// and the header was written between `sent` and `got`, so each sample bounds the offset to an interval; the
// estimate is the middle of the tightest intersection, within about half a second plus the round trip.
export function edgeOffset(samples) {
  let lo = -Infinity, hi = Infinity;
  for (const { sent, got, date } of samples) {
    lo = Math.max(lo, sent - (date + 1000));
    hi = Math.min(hi, got - date);
  }
  if (!(lo <= hi)) {
    // Samples that disagree (a clock step in the middle): the median of their midpoints.
    const mids = samples.map(({ sent, got, date }) => (sent + got) / 2 - (date + 500)).sort((a, b) => a - b);
    return Math.round(mids[mids.length >> 1]);
  }
  return Math.round((lo + hi) / 2);
}

// An edge time as the orb's clock reads it.
export const toOrb = (edgeMs, offset) => edgeMs + offset;

// An orb time as Cloudflare's clock reads it, as the ISO string a Workers Logs search (`sweeplog.py --since`) takes,
// `marginMs` earlier to cover the offset's error. Run 5c's search started from the orb's clock, 68 s ahead, and missed
// every site's rehydrate line.
export const edgeSince = (orbMs, offset, marginMs = 5_000) => new Date(orbMs - offset - marginMs).toISOString();

// A deadline on the orb's monotonic clock: `ms` from now, immune to the wall clock stepping.
export function deadline(ms, mono = () => performance.now()) {
  const end = mono() + ms;
  return { passed: () => mono() > end, left: () => end - mono() };
}
