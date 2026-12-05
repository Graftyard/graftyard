// L0-10's push under agent admission (`l010.mjs`, `pushSha`). A full agent share answers a push HTTP 200 with
// report-status `ng <ref> agent admission full, retry after <n>s` and a `remote:` line (crates/git/src/smart.rs,
// `Refusal::agent_full`; `design/DESIGN.md`, Shape, "Agent load and agent safety"), and admission before the leader can
// answer HTTP 429. Both are waited out and retried, not failures, up to a bound: more than ADMIT_STREAK_MAX in a row,
// or more than ADMIT_WAIT_MAX_S of waiting on one push, is a real refusal.
export const ADMIT_STREAK_MAX = 20;
export const ADMIT_WAIT_MAX_S = 300;

/// The seconds a push's stderr asks to wait, or null when it is not an admission answer.
export function admissionWait(err) {
  const m = err.match(/agent admission full, retry after (\d+)s|Retry this push in (\d+) seconds/);
  if (m) return Number(m[1] ?? m[2]);
  return /\b429\b/.test(err) ? 5 : null;
}

/// Runs `push()` until it succeeds, waiting out admission answers and recording each wait in `rec` (`waits`, `seconds`,
/// `after`: the server's values). Throws `{ admission: true }` past the bound, and rethrows anything else for the
/// caller's own retries.
export async function pushAdmitted(push, rec, sleep = (ms) => new Promise((r) => setTimeout(r, ms)), jitter = Math.random) {
  let streak = 0, waited = 0;
  for (;;) {
    try { return await push(); } catch (e) {
      const err = String(e.stderr ?? e.message);
      const s = admissionWait(err);
      if (s === null) throw e;
      if (streak >= ADMIT_STREAK_MAX || waited + s > ADMIT_WAIT_MAX_S) {
        throw Object.assign(new Error(`agent admission full past ${streak} waits and ${waited.toFixed(1)} s: ${err.slice(0, 300)}`), { admission: true });
      }
      const ms = 1000 * s + Math.floor(jitter() * 1000);
      streak++; waited += ms / 1000;
      rec.waits = (rec.waits ?? 0) + 1;
      rec.seconds = (rec.seconds ?? 0) + ms / 1000;
      (rec.after ??= {})[s] = (rec.after[s] ?? 0) + 1;
      await sleep(ms);
    }
  }
}
