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

## Attempt 14 waits for the hosts

The branch was rebased onto main 4e258e76 (f349-probe 09cc32400), and both edgeboot modes passed on it at $0, in
local workerd (`bash tests/edgeboot/run.sh` and `PRODUCT=1`, 2026-12-12 about 04:10Z). Attempt 14 is not started:
both self-hosted orb hosts rebooted together at 03:52Z, after this orb's host had also dropped at 02:00Z and 03:38Z,
so a 45-minute stability gate does not cover a 2.5 h row (the lead's ruling, 2026-12-12). It waits for Ben to look at
the hosts. Nothing of graft-m7h is standing.
