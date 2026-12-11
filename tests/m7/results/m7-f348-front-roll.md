# F348's hosted check on graft-m7h (2026-12-10 and 11)

**F348 passed hosted on attempt 9 (2026-12-11).** graft-ops rolled `graft-front` as one `FrontRoll` of a front-only R1.
Through the rolled front, the unauthenticated `GET /api/v3/meta` answered 200, as it did before the roll. The org
repository create that 404'd on attempt 7 answered 201, and an issue, its comment and clone, push and clone all
passed. Teardown read back every class empty with no hand revoke. Spend was $2.61 under the $3 stop.

Attempt 8 (2026-12-10) stopped before the `FrontRoll`. Its section below explains the two harness causes that attempt 9
ran without.

## Attempt 9 passed every gate

`BM7SH_ROW=12`, under the lead's GO of 2026-12-10: started at 00:06Z on 2026-12-11 from `f348-run9` (main a81f8f58 plus
a guard that stops the row on any roll intent but a `FrontRoll`) [measured, `tests/m7/raw/bm7sh-12/`].

| Gate | Result |
| --- | --- |
| start to enable4 | every step exit 0; `seal` passed and every deploy tool refused after it |
| meta0 | **Pass.** `GET /api/v3/meta` through the Wrangler-deployed front: 200, `{"installed_version":"3.22.0",...}` |
| r1 | R1 `e1f76232` listed only `formats.txt` and `front/` (`index.js`, `index_bg.wasm`, `marker.js`); graft-ops committed its `ReleaseUploaded` after 2 min |
| roll4 | **Pass.** One intent, `FrontRoll` `01M9H8T3`, at 00:42:21Z; done at 02:05:13Z (1% for the 3,600 s first day, 100% held twice its 600 s dwell). The next `release roll` answered done, with no other intent |
| f348: the front's version | **Pass.** `graft-m7h-front` served 409f1c10 at 100%, tag `2-e1f76232…`, message `graft-ops upload` |
| f348: meta after the roll | **Pass.** `GET /api/v3/meta`: 200, the same body as before the roll |
| f348: seed | **Pass.** `POST /orgs/m7horg/repos` 201 (attempt 7's 404), team 201, membership 200, team grant 204, protection 200, `GET /user` as both users |
| f348: issue | **Pass.** `POST /repos/m7horg/app/issues` 201 #1, its comment 201, and the comment list shows it |
| f348: git | **Pass.** clone, push to `bm7sh-git`, and a second user's clone sees the pushed head |
| pagescan | **Pass.** 0 PAGE lines; 2 ALARM lines, one alarm logged twice (below) |
| down | cron off, deploy token revoked (401 after), teardown, spend: every part exit 0 |

**The `EDGE` binding read shows the binding, not its props.** Both the versions read and the beta workers read return
`{"name":"EDGE","service":"graft-m7h-edge","type":"service","environment":"production"}`. A version read never
returns props (F288), so this read would look the same under the bug. The evidence is the requests: under `{ssh:
true}` the edge answers 404 "Not Found" to `/api/v3/meta` and to the create before any read (attempt 7), and here
both answered as a site-less front's should.

**The gate judged nothing again, as F349 says.** All 87 front gate reads were `Starved(0)` with 0 answers on both
sides, and the 100% step committed under `STEP_MIN_ENTRIES` with the alarm "Front's 100% step applied 4 entries in 2 x
its dwell, under STEP_MIN_ENTRIES; committed unjudged by the share rules" (02:04:54Z). This roll passed because the
front was correct, not because the gate checked it.

**Spend.** $2.61 on the `graft-m7h` prefix at the end (`final.usd`), all of it on 2026-12-11; the day is $2.61 of $10.
The 100% step's last minutes cost about $0.06 a minute, which took the row close to its stop. The stop is fixed at the
chain's start (`LIMIT` in `tests/m7/r47/row4.sh`); no live setting raises it.

**Teardown read back empty.** The sweep revoked `graft-m7h-read` and left none: `{"sweep": "graft-m7h", "left": []}`.
Read-back: `scripts [] containers [] buckets [] queues [] workflows [] secrets [] tokens []`, no custom domain on the
host, no `http_ratelimit` entrypoint on the zone.

## Attempt 8 stopped before the FrontRoll (2026-12-10)

Attempt 8 of R47 row 4 (`BM7SH_ROW=11`, the lead's GO of 2026-12-10, $3 stop in the day's $10) stopped before the
`FrontRoll`. The roll opened with a Workflows day instead, and the 8 h spend
projection taken at its first 1% step, $5.37, passed the $3 stop. Teardown ran on its own and read back every class
empty, with no hand revoke. Both causes were in the row's harness, not in the product; attempt 9 ran with both fixed.

### The control before the roll passed

`meta0` read the unauthenticated `GET /api/v3/meta` through `graft-front` on its Wrangler version (fc48b702, no
`workers/tag`), before any roll: **200**, `{"installed_version":"3.22.0",...}` [measured, `tests/m7/raw/bm7sh-11/meta0.log`].
Attempt 7's front, after graft-ops' `FrontRoll`, answered 404 to every request off git's paths (F348). The same
request after a fixed `FrontRoll` is the half still owed.

### The roll did not reach the front

| Step | Result |
| --- | --- |
| start to enable4 | every step exit 0; `seal` passed and every deploy tool refused after it |
| meta0 | 200 through the R0 front |
| r1 | R1 `141366bc` uploaded by graft-ops after 6 min, listing `edge/`, `front/`, `ops/`, `site/`, `workflows/` and `formats.txt` |
| roll4 | the first intent was `SiteDay { target: Workflows }`, 17:37:17Z; its 1% step committed at 17:59:50Z; projection $2.34 now + $0.15 over 1,359 s carried to 8 h = $5.37, past $3: `STOP`, exit 4 |
| f348, pagescan | not run |
| down | cron off, $2.34 final, deploy token revoked, teardown, spend: every part exit 0 |

**Why the Workflows day.** R1 was R0's folder with a marker added to `front/` only, so every other script's files were
meant to match R0's and `ops::next_roll` to skip them. But the `r1` step also renames `workflows/entry.mjs` to
`entry.js` (graft-ops' upload takes `index.js`, `entry.js` or `worker.js` as the main module), so R1's `workflows/`
files differed from R0's and the order's `SiteDay { Workflows }` came first. Attempt 7's R1 did the same rename.

**Why the projection.** `roll4` projects the spend once any intent's first 1% step commits, at the plan's 8 h. A
`FrontRoll` alone at the floor dwells takes about 70 min, so 8 h overstated this row's roll by about 4 times.

**Fixed for a rerun (commit on `f348-hosted`, not run):** with `BM7SH_ROW>=11`, R1 holds `front/` and `formats.txt`
only, so its `ReleaseUploaded` names the front alone, and the projection carries the rate over 2 h. A front-only
upload's next intent is `FrontRoll` [measured native, a scratch test over `ops::next_roll` after a full roll of
release 1, not kept]. Every non-site script keeps R0 as its running release (`ReleaseFold::rolled`), and R1 names no
site, so no site day follows.

### Teardown read back empty with no hand revoke

The new sweep revoked `graft-m7h-read` and listed none left: `{"sweep": "graft-m7h", "left": []}`. The read-back:
`scripts [] containers [] buckets [] queues [] workflows [] secrets [] tokens []`, no custom domain on the host, and
no `http_ratelimit` entrypoint on the zone [measured, `tests/m7/raw/bm7sh-11/down-teardown.out`]. Workers Logs held
no PAGE and no ALARM line from the row's start to teardown.

### Spend

$2.34 on the `graft-m7h` prefix at the stop (`final.usd`), $1.71 of it the genesis precreate, as in attempt 7. After
teardown the prefix reads only $0.35 for the day, because deleted scripts no longer count; the row's `stops` adds each
earlier attempt's `final.usd` for that reason. The day is $7.66 of $10: attempts 5 to 7's $5.32 plus this $2.34.

### Owed

Done by attempt 9 (above). As planned then: a rerun with the fixes above: the `FrontRoll` by a `graft-ops` built from main 6c7d81cf, then `f348`'s gated checks
(the front serves graft-ops' upload of R1 at 100%; `GET /api/v3/meta` 200; the org repository create; an issue and its
comment; clone, push and clone). At attempt 8's rates it costs about $2.5, more than the $2.34 the day has left, so it
fits a fresh UTC day under a $3 stop. It needs the lead's GO.
