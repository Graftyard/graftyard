# M8-WP4: F90 hosted on graft-m4a

**F90 passes hosted. An unmodified actions/runner 2.338.2 ran a private repository's composite action for a job in a
private repository of the same org. The launch reply's download token read only that action's repository, for an
hour. A public repository's job was refused "repository not found".** The day cost **$0.30** on the graft-m4a prefix
against a $1 stop, both runs included.

The lead's GO of 2026-12-19 named graft-m4a, after WP2's F318 chain tore down at 01:07Z. graft-m3f has no run service
(no `RUN_SERVICE_KEY` or `RUN_SERVICE_PUBLIC`, no Actions format), so it could not take a job. The day ran
`tests/m8/hosted/f90-day.sh chain` from main `2d5dac4cd`, then its `run` step a second time under a second GO. It made
no Secrets Store, zone, Spectrum, Terraform or signing call. Raw output is in `tests/m8/raw/f90/`.

## What ran

| Step | Result |
| --- | --- |
| Site day from `2d5dac4cd`, test-faults, INSIGHTS on, the live shard image `99adde9a…` (`tests/am3/hosted/fork-row.sh` `site`) | Sites a `dde1e33b`, b `b76bc4aa`, c `f928815d` at 01:28Z. Site a's `GRAFTYARD_*` flags equal before and after; crons `[]` |
| Edge day from `2d5dac4cd`, test-faults: the live `FORMATS_ENABLED` plus 32.70 | Edge `f3fb1fd1` at 01:33:36Z. F167's reader check passed for 32.70 on all three sites. Every other plain var equal; formats added: 32.70 only; edgever exit 0 |
| Run 1 (01:33 to 01:38Z) | The private caller's job ran the action and every scope fact held, but the scope step's bound read `expires_in_s` 3602 against ≤ 3600 (the orb's clock about 2 s behind the edge), so the job concluded Failure and the chain stopped before the public caller. Clean and teardown ran: 5 repositories deleted, 13 shards torn down. $0.14 |
| Run 2 (01:40 to 01:43Z), the bound 3300 to 3660 s | Every line below passed |
| Clean, teardown, read back | The 5 repositories deleted (204 each) and answer 404 after; `teardown.py --sweep --shardkill`: 10 shards torn down, none left running, the shardkill Worker deleted. Sites a, b, c, edge `f3fb1fd1` and ops `ac4cd9a5` with crons `[]` |

## Run 2, line by line

Repositories under `m3org/f90-r2-0140-*`, as m3org's admin, through product routes only (`tests/m8/hosted/f90.mjs`):

- `act` (private) holds a composite action at tag `v1`. Its access level read `none`, `PUT organization` answered 204,
  and the read-back was `organization`. A public repository's access level answers 422.
- **Private caller** (`priv`, private): a dispatched job on an ephemeral runner in the orb. The runner downloaded
  `m3org/f90-r2-0140-act@v1` and printed `hello f90 from m3org/f90-r2-0140-act`; Success in 40 s.
- **Token scope**, from a step of that job (`tests/m8/hosted/f90-scope.py`, run by a node action, since a `run:` step
  gets no job token): it called the launch service as the runner does and used the reply's `authentication.token`:

  | Check | Want | Got |
  | --- | --- | --- |
  | launch | 200 with `authentication` | 200, present |
  | `GET /repos/m3org/f90-r2-0140-act` | 200 | 200 |
  | the action's `tar_url` | 200 | 200 |
  | `GET` another private repository of the same org | 404 | 404 |
  | `PUT .../contents/` on the action's repository | 403 or 404 | 404 |
  | expires in | about an hour | 3601 s |

- **Public caller** (`pub`, public): the same `uses:` refused at launch, `Unable to resolve action
  'm3org/f90-r2-0140-act@v1', repository not found`; Failure in 14 s, and the action never ran.

## Cost

`PREFIX=graft-m4a tests/fanout/acctcost.py` from 01:27:25Z: $0.14 after run 1's teardown, **$0.30** after run 2's. The
account's UTC day read $2.60 before the day.
