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

Step 2 on a correct front with the User-Agent fix: the row again from the fixed head, attempt 15, under the same $5
stop. It needs the lead's GO.
