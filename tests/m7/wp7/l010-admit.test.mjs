// $0 check of L0-10's agent-admission handling (`l010-admit.mjs`): a push answered with graft-m7q's report-status for a
// full agent share waits the server's retry-after and retries; anything else is not waited; the bounds make it a
// refusal. Run: node --test tests/m7/wp7/l010-admit.test.mjs
import assert from "node:assert/strict";
import { test } from "node:test";
import { ADMIT_STREAK_MAX, admissionWait, pushAdmitted } from "./l010-admit.mjs";

// git push's stderr for a refused ref, as graft-m7q's push printed it at 17:35:11Z.
const full = (n) => Object.assign(new Error("Command failed: git push"), {
  stderr: `remote: This repository is admitting agent writes at its agent share. Retry this push in ${n} seconds.        \n` +
    `To https://edge.example/l10org/mono.git\n ! [remote rejected]   1a128722 -> claude/s00659 (agent admission full, retry after ${n}s)\n` +
    "error: failed to push some refs to 'https://edge.example/l10org/mono.git'\n",
});

test("a full agent share is waited out for its retry-after, then the push is retried", async () => {
  const slept = [];
  let calls = 0;
  const rec = {};
  const out = await pushAdmitted(async () => { if (++calls === 1) throw full(2); return "pushed"; }, rec,
    async (ms) => { slept.push(ms); }, () => 0.5);
  assert.equal(out, "pushed");
  assert.equal(calls, 2);
  assert.deepEqual(slept, [2500]);
  assert.deepEqual(rec, { waits: 1, seconds: 2.5, after: { 2: 1 } });
});

test("the real clock waits about the server's 2 s", async () => {
  let calls = 0;
  const t0 = Date.now();
  await pushAdmitted(async () => { if (++calls === 1) throw full(2); }, {}, undefined, () => 0);
  const took = Date.now() - t0;
  assert.ok(took >= 1950 && took < 3000, `waited ${took} ms`);
});

test("a rejection that is not admission is not waited", async () => {
  const rec = {};
  const hook = Object.assign(new Error("x"), { stderr: " ! [remote rejected] main -> main (protected branch hook declined)\n" });
  await assert.rejects(pushAdmitted(async () => { throw hook; }, rec, async () => assert.fail("slept")), (e) => e === hook);
  assert.deepEqual(rec, {});
  assert.equal(admissionWait("fatal: error processing acks: 4"), null);
  assert.equal(admissionWait("error: RPC failed; HTTP 429 curl 22"), 5);
});

test("more than ADMIT_STREAK_MAX in a row, or over 300 s on one push, is a refusal", async () => {
  let calls = 0;
  const rec = {};
  await assert.rejects(pushAdmitted(async () => { calls++; throw full(1); }, rec, async () => {}, () => 0),
    (e) => e.admission === true);
  assert.equal(calls, ADMIT_STREAK_MAX + 1);
  assert.equal(rec.waits, ADMIT_STREAK_MAX);
  calls = 0;
  await assert.rejects(pushAdmitted(async () => { calls++; throw full(120); }, {}, async () => {}, () => 0),
    (e) => e.admission === true);
  assert.equal(calls, 3, "120 + 120 s waited, a third 120 would pass 300");
});
