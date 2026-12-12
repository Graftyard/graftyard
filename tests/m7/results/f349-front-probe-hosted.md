# F349's hosted row on graft-m7h (2026-12-12)

The front probe's hosted row (`decisions/DECISIONS.md`, "`front-probe`"; the lead's GO of 2026-12-12) on graft-m7h's
sealed-row harness: `tests/m7/r47/row4.sh` with `R47_ATTEMPT` 13 and up (`tests/m7/hosted/bm7sh.sh`, `F349`). Two
front-only releases on one sealed install whose `graft-ops` binds `FRONT` and `PROBE_HOST`:

1. **R1, F348's bug.** Its `front/` holds `f348.js`, so graft-ops' upload (test-faults) puts `{ssh: true}` back on the
   front's `EDGE` binding. The probe must breach on N+1's own 404 at 1%, once the deployment is `OVERRIDE_SETTLE` old,
   and graft-ops must page, since a `FrontRoll` carries no undo. The customer's `Abort` to R0 then returns the front.
   No such page in 30 minutes stops the row, and step 2 does not run.
2. **R2, a correct front.** Its 1% step must pass on the probe with `Starved(0)` counts, and the roll must end with no
   page and no `STEP_MIN_ENTRIES` alarm.

Stops: $5 on the prefix, a 3 h deadline from the chain's start, and teardown on any failed step.

## Attempt 13 lost its host during genesis and judged nothing

`BM7SH_ROW=13` from f349-probe eb76bb60b, started 01:45:22Z [measured, `tests/m7/raw/bm7sh-13/`]. Every step from
`start` to `sites` exited 0 by 01:49:47Z. `genesis` (the Tokens and Names precreate) started at 01:49:50Z, and its
last spend read was $0.40 at 02:00:00Z. The orb running the chain then became unreachable, and came back rebooted at
about 03:33Z. The chain service died with it, so the chain's EXIT trap never ran, and the install stood with no
`graft-ops` cron and its containers asleep. The lead's read at about 03:20Z: $0.27 since 02:00Z and $0.00 since
03:00Z.

**Spend.** $1.22 on the `graft-m7h` prefix from 01:45:22Z, read before teardown (`final.usd`).

**Teardown read back empty.** `row4.sh down` at 03:36Z: cron off; the deploy-token revoke exited 1 because no deploy
token existed yet (the `ops` step mints it, after genesis); teardown exit 0, with Terraform's 16 resources destroyed,
the gitshard image deleted, and `{"sweep": "graft-m7h", "left": []}`. Read-back: `scripts [] containers [] buckets []
queues [] workflows [] secrets [] tokens []`, no custom domain on the host, no `http_ratelimit` entrypoint on the
zone. A second API read at 03:40Z listed no graft-m7h container application and no script.

**What changed for the rerun.** The chain pushes `tests/m7/r47/active.txt` before it creates anything (the prefix,
the attempt, its start and the owning thread), and sets it to `none` once `down` ends clean, so the lead's watchdog
knows what is standing when the owning orb is unreachable. The chain does not tear itself down on host loss; the
watchdog does, by prefix, after two runs without the orb (the lead's rule of 2026-12-12).

## Attempt 15 passed both steps on the fixed probe

`BM7SH_ROW=15` from f349-probe 0780ebcb9 (a9627d742's `User-Agent` fix plus the step 2 check below), started
17:08:56Z after the host had been up 13.3 h, with `tests/m7/r47/active.txt` pushed before `keys` (17:09:08Z)
[measured, `tests/m7/raw/bm7sh-15/`]. `PRODUCT=1 bash tests/edgeboot/run.sh` passed on a9627d742 before the start.
Every step through `r1` passed by 17:47:14Z. **Step 1 breached on N+1's 404 and paged; step 2's correct front
passed every probe read past `OVERRIDE_SETTLE`, with no page, and its roll ended.** The chain's own step 2 check
counted one read inside `OVERRIDE_SETTLE` and exited 1; under the lead's ruling below that read does not count, and the
check now starts past `OVERRIDE_SETTLE`. Spend $2.66; teardown read back empty.

### Step 1: R1 (F348's front) breached on N+1's 404 and paged 61 s after the deployment

| Time (Z) | Gate read (`graft-ops gate Front`) |
| --- | --- |
| 17:47:12 | 3 probes answered 200 from N (7d6f1d67): the deployment did not hold N+1 yet, so not taken |
| 17:47:14.5 | the 1% deployment: 3481d453 (N+1) 1%, 7d6f1d67 (R0) 99% |
| 17:47:16 | 3 of 3 probes: `404`, `Not Found\n`, front version 3481d453 (N+1); `-> Breach(GATE_PROBE …)`, 2 s after the deployment, inside `OVERRIDE_SETTLE`, so not taken |
| 17:48:14 | the same `404` breach, 60 s after the deployment |
| 17:48:15 | `PAGE graft-ops: intent 01M9NNVG…: gate breach (GATE_PROBE: Front N+1 3481d453… answered 404 Not Found …) and no undo left; it needs a Halt or an Abort`, **61 s after the deployment's `created_on`** (attempt 14: 63 s) |
| 17:49:24 | the customer's `Abort` to R0 committed (201); graft-ops returned the front to 7d6f1d67 at 100% (17:50:13) and ended the intent |
| 17:51:27 | `GET /api/v3/meta` through the front: 200 |

Both attempts paged on the first gate read past `OVERRIDE_SETTLE` (60 s), one cron minute after the deployment.

### Step 2: R2 (a correct front) passed on the probe through both steps

| Time (Z) | Gate read |
| --- | --- |
| 17:52:46 | `release roll R2` (intent 01M9NP5H…, the floor dwells: step 600 s, first day 3600 s) |
| 17:53:12 | 3 probes answered 200 from N (7d6f1d67): before the 1% deployment, not taken |
| 17:53:14.7 | the 1% deployment: e7897030 (N+1) 1%, 7d6f1d67 99% |
| 17:53:15 | 3 of 3 probes: `200` GHES meta, but from N (7d6f1d67): the override had not reached N+1 0.3 s after the deployment. `-> Breach(GATE_PROBE …)` in the log, inside `OVERRIDE_SETTLE`, so not taken and no page |
| 17:54:12 to 18:53:28 | 61 reads at 1%, each 3 of 3 `200` from e7897030 (N+1); counts `Starved(0)`; `probe Some(Pass) count Starved(0) -> Pass` |
| 18:53:29 | the first-day dwell met: graft-ops deployed e7897030 at 100% and committed the step |
| 18:54:13 to 19:04:21 | 12 reads at 100%, each 3 of 3 `200` from e7897030 |
| 19:04:41 | `release roll R2`: `{"roll": "done"}`; `GET /api/v3/meta`: 200 |

From 17:54:15Z (`OVERRIDE_SETTLE` past the deployment) to the roll's end: **72 probe reads, all 3 of 3 `200` from
N+1's version, 0 `Breach` verdicts, 0 `PAGE` lines, 0 `STEP_MIN_ENTRIES` or unjudged alarms, 0 `Starved` verdicts**; the 17:54:12Z read, 57 s after the deployment, passed too
[measured, `tests/m7/r47/probereads.py` and `logs.py` over Workers Logs; `step2-reads.jsonl`, `step2-logs.json`].

**The 17:53:15Z read, the lead's ruling (2026-12-12).** It does not count against step 2's line of no breach:
`graft-ops` leaves a `GATE_PROBE` breach younger than `OVERRIDE_SETTLE` unread by design (`ops::unread`), and nothing
paged. The chain's check, as committed for this attempt, started at the deployment's `created_on`, so it counted that
read (`breaches 1`, 73 of 74 reads from N+1) and exited 1, which tore the row down after the roll had ended. The check
now starts 61 s after `created_on`; rerun over this attempt's logs it reads 72 of 72 and 0 breaches.
**Owed, not in this row:** the judge logs such a read as `Breach`, the same word as a breach that pages. `ops::unread`
knows the deployment's age, so the log line could say `-> Breach (unread: N+1's deployment 0.3 s old, under
OVERRIDE_SETTLE)`; a reader of Workers Logs would then not need the deployment's time to tell the two apart.

### Teardown and spend

`down` from the chain's EXIT trap at 19:06:51Z: cron off, the deploy token revoked (401 after), teardown exit 0, and
`active.txt` set to `none` (19:09:20Z). Read-back: `scripts [] containers [] buckets [] queues [] workflows []
secrets [] tokens []`, no custom domain on the host, no `http_ratelimit` entrypoint; an API read at 19:10Z listed no
graft-m7h script. **$2.66** on the prefix from 17:08:58Z (`final.usd`, read at 19:06:52Z before teardown; the
teardown's own read gave $0.41 because the deleted scripts' usage no longer lists under the prefix, as attempt 14's
gave $0 after $2.23). The UTC day is $6.11 on graft-m7h with attempts 13 and 14.

## Attempt 14 found that the probe sent no User-Agent

`BM7SH_ROW=14` from f349-probe ab3e90817 (main 7c65d9d56), started 15:31:09Z after the host had been up 11.7 h, with
`tests/m7/r47/active.txt` pushed before `keys` [measured, `tests/m7/raw/bm7sh-14/`]. Every step through `r1` passed by
16:09:17Z. **Step 1 breached and paged as designed, but step 2 breached too, on a bug in the probe, and the row was
stopped.** Spend $2.23; teardown read back empty.

### Step 1: R1 (F348's front) breached on N+1's 404 and paged

| Time (Z) | Gate read (`graft-ops gate Front`) |
| --- | --- |
| 16:09:27 | 3 probes answered 403 from N (60cb44a3): the deployment did not hold N+1 yet, so not taken |
| 16:09:29 | the 1% deployment: 4e5eeaf9 (N+1) 1%, 60cb44a3 (R0) 99% |
| 16:09:31, 16:10:29 | 3 of 3 probes: `404`, body 10 bytes (`Not Found\n`), front version 4e5eeaf9 (N+1), edge bb00fd60; count `Starved(0)`; `-> Breach("GATE_PROBE: Front N+1 4e5eeaf9… answered 404 Not Found")` |
| 16:10:32 | `PAGE graft-ops: intent 01M9NG85…: gate breach (GATE_PROBE: Front N+1 4e5eeaf9… answered 404 Not Found …) and no undo left; it needs a Halt or an Abort`, 63 s after the deployment, past `OVERRIDE_SETTLE` |
| 16:11:27 | the customer's `Abort` to R0 committed (201); graft-ops returned the front to 60cb44a3 at 100% (16:11:28) and ended the intent |
| 16:12:29 | `GET /api/v3/meta` through the front: 200 |

**The version override reaches a front's N+1 through `FRONT` [measured].** Each probe after the deployment reported
the front version the override named, 4e5eeaf9, at 1%, so `front-probe`'s "not yet shown" holds on Cloudflare, as
`workflows-probe` measured for `WORKFLOWS`.

### Step 2: R2 (a correct front) breached on GHES's 403 for a missing User-Agent

| Time (Z) | Gate read |
| --- | --- |
| 16:14:28, 16:14:31 | 3 probes answered 403 from N (60cb44a3): before the 1% deployment, not taken |
| 16:14:30 | the 1% deployment: 79f1557a (N+1) 1%, 60cb44a3 99% |
| 16:15:28 to 16:31:27 | 17 reads, each 3 of 3: `403`, 269 bytes, front version 79f1557a (N+1), edge bb00fd60; `-> Breach("GATE_PROBE: Front N+1 79f1557a… answered 403 Request forbidden by administrative rules. Please make sure your request has a User-Agent header …")` |
| 16:15:31 to 16:30:31 | 11 `PAGE graft-ops` lines for intent 01M9NGGB…, one per repeat |
| 16:30:57 | stop request from the owning thread; the chain tore down |

**Cause [measured, the 403's body].** The edge admits a REST request only with a `User-Agent` and answers GHES's 403
otherwise (`graftyard_wire::serve`, `crates/wire/src/reply.rs`). `graft-ops`' probe is a binding call, which carries no
`User-Agent` of its own, and the probe set none. So every probe of any front, correct or not, answered 403. Step 1's
breach named the right answer, N+1's 404, only because F348's edge refuses before admission; on a correct front the
same probe breached on the 403. The native tests and the probe bed sent their own `User-Agent` (curl's), so neither
saw it.

**Fixed on f349-probe:** `gate::front_probe_headers` builds each probe's headers, with `User-Agent: graft-ops-probe`
(`PROBE_USER_AGENT`), and `exec.rs` sends them. The native test asserts a non-empty `User-Agent`; the probe bed's stub
edge now answers 403 to a request with none, as the edge does, and sends graft-ops' headers with curl's own
User-Agent removed; plant 486's ninth mutant drops the header and is caught.

### Teardown and spend

`down` at 16:30:57Z: cron off, the deploy token revoked, teardown exit 0, and `active.txt` set to `none` (16:33:38Z).
Read-back: `scripts [] containers [] buckets [] queues [] workflows [] secrets [] tokens []`, no custom domain on the
host, no `http_ratelimit` entrypoint; an API read at 16:34Z listed no graft-m7h container application or script.
**$2.23** on the prefix from 15:31:09Z (`final.usd`); the UTC day is $3.45 with attempt 13's $1.22.

## Owed

The judge's log label for a probe breach inside `OVERRIDE_SETTLE` (attempt 15, above), a one-line change, not made in
this row. The edge probe stays the named follow-on (`decisions/OPEN-QUESTIONS.md`, F349).
