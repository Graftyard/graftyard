# F309: BM-7's SSH line through a graft-m3f window (plan, 2026-12-06)

The operator ruled on 2026-12-06: "F309: use a graft-m3f window, no second zone" (`FRAME.md`, "Operator decision,
2026-12-06, F309 through a graft-m3f window"). So for one short planned window, production's `ssh.graftyard.dev`
Spectrum app may point at a test install's edge, then go back to graft-m3f. A second zone is off. This plan runs BM-7's
SSH line through that window: on a destination restored from the vault, a clone through Spectrum with the kept key
works, and the key removed after the cutoff is refused (`build/BUILD-PLAN.md`, BM-7: "a developer's PAT and SSH key
... work"; `decisions/OPEN-QUESTIONS.md`, F309). Nothing here has run. It waits on the lead's GO, the slot and the
stops.

## What is known (read-only, 2026-12-06 05:20Z)

- **The app.** The zone's only Spectrum app is `ssh.graftyard.dev`. It is `tcp/22`, `traffic_type: worker`,
  `origin_worker_name: graft-m3f-edge`, and its `origin_worker_id` equals that script's tag. `tls`, `ip_firewall`,
  `proxy_protocol`, `argo_smart_routing` and `edge_ips` are all null. It was created 2026-11-20T07:16:08Z and never
  modified [measured, `GET /zones/{zone}/spectrum/apps`]. Its host key is ED25519
  `SHA256:TMEOnXhyIwFeNgR39+c4dKwYPTRbXGjPtP2AM3twOoU` (slot A) [measured, `ssh-keyscan`].
- **The repoint is a PUT.** `graftyard ssh spectrum --hostname H --edge E` finds the app by hostname. If the app's
  origin is another script, the CLI rewrites it with `PUT /zones/{zone}/spectrum/apps/{id}` (`cli/src/ssh.rs`,
  `spectrum`, `Done::Rewritten`; `cli/src/cf.rs`, `update_spectrum_app`). It deletes only with `--delete`, and it
  creates only when no app has that hostname. The PUT body is `protocol`, `dns` (the same CNAME name) and
  `traffic_type`, plus `origin_worker_id` (`app_body`). Those are all the fields the live app sets, so the revert body
  rebuilds its config exactly. The zone's one `tcp/22` slot is never released.
- **No second app.** A second TCP app on the zone is refused with 11034, on `tcp/22` (2026-12-04) and on `tcp/2222`
  (2026-12-05) [measured, F309].
- **Same host key on the destination.** The destination's SshFront binds the same Secrets Store host keys as graft-m3f
  (read only, R60; `tests/m7/wp7/m7p.sh`, `ssh-prep`). Its edge serves graft-m3f's public host keys. So
  `ssh.graftyard.dev` keeps the same host key through the window, and no client gets a host-key warning.
- **graft-m3f's SSH traffic is light.** Its three SshFront namespaces took 2 to 29 Durable Object requests an hour from
  2026-12-04 12:00Z to 2026-12-06 04:00Z, with one hour at 117 (12-05 06:00Z). For comparison, B0-24a's load days
  took 22,000 to 138,000 a day [measured, GraphQL `durableObjectsInvocationsAdaptiveGroups`]. One SSH session makes
  several requests, so that is at most a few sessions an hour. They are most likely other threads' probes, not
  outside users [inference].

## 1. The pair: a small new restore pair

**The route: a new pair far below L0-10's size.** Other routes were considered:

- **Rerun a full pair** (m7t's or L0-10's size): the precreate costs about $1.7 and a 4,114-chain apply takes about 40
  minutes [measured, `tests/m7/results/m7-wp7-l010-m7r2.md`]. Neither is needed for the SSH line.
- **Reuse a pair:** none is up, because every M7-WP7 pair is torn down.
- **Point the app at an install that was not restored,** such as graft-m4a: that tests SSH, not BM-7's restore line.
- **A local bed:** it has no Spectrum, and Spectrum is the part that has never run on a restored install.
  `tests/restorebed` already covers the key's re-apply locally.

Only a small new pair runs BM-7's SSH line. It is the m7p/m7t flow (`tests/m7/wp7/m7p.sh` on `tests/m7/wp7/m7t.sh`)
cut down to what the line needs:

| Part | m7r2 (L0-10) | This row |
| --- | --- | --- |
| Prefix | `graft-m7r2` | `graft-m7f`: unused, no references and no live scripts, buckets or queues on the install account |
| Source | three sites, edge, site day, export bucket, SSH off | the same |
| Source genesis | `graftyard install`: the precreate of 3,072 `Tokens` and 1,024 `Names` groups, about $1.7 (F306) | `graftyard release post` of the signed genesis, with no precreate, as `tests/m7/wp7/l010bed.sh` installs its source. Shards are created on first use, which worked hosted when graft-m7r-src's precreate stopped at 331 of 1,024 `Names` (`tests/m7/results/m7-wp7-restore.md`, deviation 1) |
| Writes | set A, 10,000 agent commits, late session, set B | set A with `BIG_PUSHES=0` (two users with `keep` and `late` PATs and SSH keys, an org, `own`, `orgrepo`), cutoff, set B (`late` PAT revoked, `late` SSH key removed, one push to `own`, `after` created) |
| Vault | vault account | the same |
| Destination | SSH front, full apply (4,114 chains, 38 min) | SSH front (`SSH_DST=1`, graft-m3f's store and public host keys, read only), `restore apply --no-tokens`: only the chains set A touched, tens rather than thousands [guess] |
| Checks | `check.mjs`, `compare.py`, L0-10 resolve | `check.mjs` and `compare.py`, then the window |

Before the window, the row confirms the line will mean something:
- `plan.json` holds the `Tokens` shard of the `late` key's fingerprint.
- The signed manifest's re-apply list names that key's `RemoveSshKey`.
- The destination's `/_bed/identity` read of that row is `{"sshKey": null, "sshRemoved": true}`, and the `keep` key's
  row names `m7ra`, as on graft-m7r (`tests/m7/results/m7-wp7-restore.md`, "Checks").

So the refusal in the window is the re-applied removal, not a key the destination never had.

**The driver** is `tests/m7/wp7/f309.sh`. It runs m7p.sh's chain (`row_cap` from `$L/cap`, `read_cost` with `unknown`
draining, `step_max`, the `EXIT` trap) over m7t.sh's steps, with two changes: a `src-genesis` step that posts the
genesis with `release post`, and `apply` with `--no-tokens` (`NO_TOKENS=1` in m7t.sh). It adds `ready`, `canary` (option (1) only), the
window steps below and its own `down`. That `down` reverts the app first and never deletes one; m7p.sh's `down` deletes
its own tcp/2222 app by hostname. m7p.sh's chain gains `CHAIN_SCRIPT`, `CHAIN_MAX`, `STEP_LIMITS` and `STEP_DEFAULT`,
so f309.sh reuses it, and m7t.sh's `apply` takes `NO_TOKENS`. Nothing in the product changes.

**Cost and stops.**

| Part | Estimate | Basis |
| --- | --- | --- |
| Source, about 35 minutes up (three git shards, set A and B, a vault pull) | about $0.2 to $0.3 | graft-m7r-src without its precreate: $1.65 at 09:20 less the $1.48 precreate [measured, `m7-wp7-restore.md`, "Spend"] |
| Destination, about 45 minutes up with three git shards and three SSH fronts, apply of tens of chains | about $0.3 to $0.6 | graft-m3f with three shards and three fronts, about $0.52 an hour [measured, `FRAME.md`, 2026-12-02]; m7r2's destination was $2.68, nearly all of it the 38-minute apply |
| Vault account | $0.00 | every vault row so far |
| **Row** | **about $0.5 to $0.9** | [inference] |

**Proposed stops, for the lead to set:**
- **The row:** $3, prefix plus vault. `$L/cap` holds 3, and the operator can raise it live.
- **The window:** it opens only while the row reads under $2. Past that, the row tears down, and F309 stays open with
  the reason.
- **Per step:** 30 minutes for build and apply, 25 for `plan-wait`, 10 for the window (and its watchdog, below), 15 for
  the rest.
- **Wall clock:** 3 hours for the whole row.
- **Unexpected 5xx:** a revert.

Every way out runs the `EXIT` trap: the Spectrum revert first, then `down`. The destination's edge is never deleted
while the app points at it.

## 2. The window

**Before the window** (step `window-pre`, production untouched):

1. `GET /zones/{zone}/spectrum/apps` goes to `$L/spectrum-before.json`: the whole app object (`id`, `protocol`,
   `dns`, `traffic_type`, `origin_worker_id`, `origin_worker_name`, `modified_on`). The step refuses unless there is
   exactly one app named `ssh.graftyard.dev`, `tcp/22`, `traffic_type: worker`, whose origin is the current tag of
   `graft-m3f-edge`.
2. **The production probe** (`probe before`, below) must pass. If it does not, production SSH is already in trouble,
   and the window does not open. Its keyscan becomes the window's `known_hosts`, and every clone runs
   `StrictHostKeyChecking=yes`, so a success also proves the host key did not change.
4. The destination is ready:
   - `check.mjs` passed;
   - the `late` key's row reads `sshRemoved: true`;
   - the destination's `/api/graftyard/v1/meta/ssh` lists graft-m3f's six fingerprints;
   - the row reads under $2.
5. **The watchdog** starts as its own supervised orb service (`amp orb service start f309-watchdog`), outside the
   chain, with a deadline 12 minutes ahead.
   - At the deadline it compares the app's origin with `spectrum-before.json`.
   - Unless they match and `$L/reverted` exists, it runs the revert. It repeats every 15 s until a `GET` shows the
     recorded origin.
   - A chain that hangs, is killed with `-9`, or loses its shell cannot hold production past 12 minutes.
6. **An Amp schedule** fires at deadline plus 5 minutes. It wakes this thread to read the app and revert by hand. This
   third layer covers a dead watchdog.

**The window** (step `window`, hard cap 10 minutes from the PUT; its `EXIT` trap reverts):

| # | Action | Pass | Expected |
| --- | --- | --- | --- |
| w0 | `graftyard ssh spectrum --hostname ssh.graftyard.dev --edge graft-m7f-dst-edge`: the PUT | prints `Rewritten(<id>)` with the recorded `id`. `Created` or an error reverts at once | 1 s |
| w1 | A clone of `m7ra/own` with the `keep` key, retried every 10 s for at most 180 s | rc 0, head equal to set A's head (set B's push came after the cutoff), `fsck --strict` clean. The key exists only on the destination, so a pass proves the origin moved | about 70 s to the first pass, plus up to 40 s for an SSH front's cold start; then about 9 s for the clone |
| w2 | Two clones with the `late` key | both refused: `Permission denied (publickey)` | about 10 s |
| w3 | One more clone with the `keep` key | rc 0. This brackets w2, so the refusals came from the destination and not from an edge still on the old origin | about 9 s |
| w4 | `graftyard ssh spectrum --hostname ssh.graftyard.dev --edge graft-m3f-edge`: the revert, also run by the trap | `Rewritten(<id>)`. A `GET` shows the same `id`, `protocol`, `dns`, `traffic_type` and `origin_worker_id` as `spectrum-before.json`, and the zone holds one app | 1 s |

The expected window, w0 to w4, is **2 to 3 minutes**. The basis is 68 s from the 2026-11-20 create to the new origin's
first `ssh-keyscan` answer, and 8.7 s for a clone through it [measured, `tests/m6/results/m6-wp2.md`, "Cutover"].
Nobody has measured how fast an update spreads, as opposed to a create, so the 180 s limit at w1 bounds it. **No dst
answer by 180 s reverts**, and F309 records that result. The window's own limit is 10 minutes, and the watchdog's is
12.

**After the revert** (step `window-post`):

1. **The production probe** (`probe after`), retried every 10 s for at most 300 s, must pass with the same pinned host
   key. That shows production SSH is back on graft-m3f, to the strength stated below.
2. **The control:** a clone with the destination's `keep` key through `ssh.graftyard.dev` must now be refused, so no
   traffic still reaches the destination.
3. `$L/reverted` is written, the watchdog service stops, and the schedule is cleared (and, under option (1), the
   canary key is deleted from `m3-member`).
4. **Expected:** production SSH answers on graft-m3f within about 2 minutes of w4. Counted from w0 to the probe's
   pass, production SSH is off graft-m3f for about **3 to 5 minutes**. HTTPS on graft-m3f is not touched.

**The production probe, a weaker canary than a full clone** (the lead's ruling, 2026-12-06: option (3)). The plan
first called for a clone through `ssh.graftyard.dev` with a key added to graft-m3f's `m3-member`. **No graft-m3f
credential is reachable.** The M6 threads that last held `~/.graft-m3f` (T-01a20679-a80d and T-01a20679-a14f) no
longer exist, no live orb or 1Password item holds it, and minting one through the admin or bed routes needs a
credential of the same install. Setting a new `BED_TOKEN` on graft-m3f's edge would be a production edge change that
the window ruling does not cover. So the probe uses no credential. `probe before` and `probe after` each require all
of the following:

| Check | What it shows |
| --- | --- |
| `ssh-keyscan` serves the slot-A ED25519 key `SHA256:TMEOnX…`, the same key pinned at `probe before` | the connection reaches graft-m3f's `graft-sshd` (or one holding the same Secrets Store key) |
| A session with a new random ed25519 key, user `git`, gets `Permission denied (publickey)` | `graft-sshd` ran its `authenticate`, which asks the edge's key lookup (`/_graftyard/ssh/key`) and refuses on its 404 (`containers/ssh/server/main.go`). So the edge, its SSH front and the `Tokens` read answer, not only the TCP path |
| The Spectrum app's `GET` matches `spectrum-before.json`: the same `id`, `protocol`, `dns`, `traffic_type` and `origin_worker_id`, so the origin is `graft-m3f-edge` | the zone routes `ssh.graftyard.dev` to graft-m3f |
| An anonymous `GET /m3-member/bf46-ssh.git/info/refs?service=git-upload-pack` through graft-m3f's edge answers 200 with a `HEAD` line | the edge serves git reads for the canary repository (HTTPS, not SSH) |

All four passed against production from 06:42:04Z to 06:42:10Z on 2026-12-06, through `probe before` itself, reads
only and no PUT [measured]: slot A served, a random key refused with `Permission denied (publickey)`, and info/refs
200 with HEAD `8b9f9ba3`. The first such run failed the info/refs check against a live 200: the probe
kept only the last 300 bytes of the 434-byte body, which cut off the `HEAD` line. It now keeps the first 64 KiB, and
the drill's stub answers a body of production's length.

**Why it is weaker:** it never runs git over SSH for an authorized key. A fault that only affects an accepted
session, after `authenticate` (graft-sshd's exec of `git-upload-pack`, its smart-HTTP call to the edge, or the pack
stream), would pass the probe and still break clones. The refusal also proves only that the key lookup answered 404,
which a `Tokens` shard that is down could not produce: graft-sshd retries a 503 for 20 s and then refuses with the
same message, and the probe cannot tell those apart [inference from `authenticate`]. The control after the revert,
the destination's `keep` key refused through `ssh.graftyard.dev`, shows that no connection still reaches the
destination.

**Option (1), if graft-m3f's member PAT reaches this orb before Monday:** `f309.sh canary` adds a key to `m3-member`,
and both probes also run the full clone of `bf46-ssh` with it. `window-post` deletes the key. Without the PAT, `canary`
does nothing, and the probe runs its four checks. The row does not wait for the PAT.

**If the orb itself is lost in the window,** neither the chain nor the watchdog is left. The GO request will carry the
one revert command, so the lead can run it from its own orb:

```
graftyard ssh spectrum --account <install account> --zone <graftyard.dev zone> --hostname ssh.graftyard.dev --edge graft-m3f-edge
```

That is the same PUT, which needs zone Spectrum edit and account Workers Scripts read.

**During the window, graft-m3f SSH users** reach the destination, where their keys are unknown, so their sessions are
refused for those minutes. An open session may be cut at the PUT [unverified]. Clients see the same host key
throughout.

## 3. When

The window's minutes do not depend on the hour, because graft-m3f's SSH traffic is a few sessions an hour at most and
shows no daily pattern in two days of counts (above). What matters is:
- no other thread runs an SSH row or probe on graft-m3f during the window (BF-46's `ssh-probe.sh`, B0-24a, BF-53);
- no graft-m3f deploy runs then;
- the lead and Ben can be reached.

**Proposed:** 2026-12-07 (Monday), row from 15:00Z, window at about 16:00Z, which is 09:00 in Arizona (UTC−7). The
alternative is the first such morning after the GO. The lead holds graft-m3f's other SSH rows and deploys from 15:45Z
until the probe passes after the revert.

## The $0 drill, before the row

`tests/m7/wp7/f309drill.sh` runs the real `window-pre`, `window`, `window-post`, `revert` and `watchdog` steps and the
real `graftyard ssh spectrum` against a stub Cloudflare API (a local HTTP server holding one app and recording every
request) and stub clones whose answer follows the app's origin. It makes no Cloudflare call. The drill passes only if
each case below ends with the stub's origin back to the recorded value and no `DELETE` or `POST` of an app:

- a clean window (one PUT out, one back);
- the chain killed with `-9` at w2: the watchdog reverts at its deadline;
- w1 hanging past the 10-minute cap: the trap reverts;
- a revert PUT that fails twice: the trap or watchdog retries until a `GET` matches;
- an app missing at w0: the step refuses before any PUT.

**Result, 2026-12-06, $0: PASS, all five cases** (with the clone canary; the six-case rerun with the probe is below). Each case ended with the origin as recorded and no `POST` or
`DELETE`:

| Case | PUTs | What reverted |
| --- | --- | --- |
| clean | 2 | the window's w4 |
| kill9 | 2 | the watchdog at its deadline, after the window's tree was killed with -9 mid-w2 |
| hang | 2 | the window's cap at WIN_MAX (12 s in the drill); the watchdog then found it reverted and disarmed |
| badput | 4 | the revert's third try, after two PUTs answered 500 |
| missing | 0 | nothing to revert: `window-pre` refused no app, and `window` refused an app recorded and gone |

- **A mutant whose revert sends no PUT fails 4 of the 5 cases** (`missing` has nothing to revert).
- **The chain path:** `f309.sh chain window-pre window window-post` through m7p.sh's chain also passed, with the $3
  cap read from `$L/cap`, the under-$2 gate, and the watchdog disarmed after the revert.
- `tests/m7/wp7/capdrill.sh` still passes on the changed chain.

**Rerun with the production probe, 2026-12-06, $0: PASS, six cases.** The five above, now with the four probe checks
before and after (all 8 lines logged in `clean`), and a sixth, `probe`:
- a changed host key at `window-pre`: refused, no PUT;
- an info/refs 503 at `window-pre`: refused, no PUT;
- after a clean window, a `window-post` whose info/refs keeps answering 503: exits non-zero after `POST_MAX`, with
  the app already reverted.

## The 2026-12-07 starts, and the whole-chain drill

Five starts on 2026-12-07 ended before `window-pre`. None sent a Spectrum request, and each tore down to an empty
read-back on both accounts [measured]:

| Start | What stopped it | Spend |
| --- | --- | --- |
| 15:15Z, main a71cdcf05 | The source edge deployed with `FORMATS_ENABLED=""`: m7t.sh read `$L/formats.txt`, which earlier rows' state dirs held by hand and a fresh prefix did not. seed-a's repository create answered 503, "record format 32.13, which FormatsEnable has not enabled". Fixed: `tests/m7/wp7/formats.txt` | $0.05 |
| 15:42Z, main 2ef6d6cf | `plan-wait` took two identical "the bucket has no state/vault" errors (the vault's first pull not yet done) for a stable plan at 15:56Z, and the chain went on to `src-down` with 0 objects in the vault. The operator of the row stopped the chain after it. Fixed: only a plan that read counts | $0.01 |
| 17:01Z, main 444c1dc8 | The destination's `check.mjs` failed 3 of 14 at 17:42Z: m7ra/own's main was set B's `bbefa83d`, m7ra/after existed, and the clone held `b1.txt`. This orb's clock ran 65 s ahead of Cloudflare's (`date -u` 17:47:54 against the API's `Date` 17:46:49, three reads; `timedatectl`: not synchronized). The cutoff step waited on the orb clock for 17:20:00Z, so set B ran at about 17:19:12 to 17:19:37 by Cloudflare's time, before the cutoff, and was restored: the plan's newest row was 17:19:57.423. The restore was right by Cloudflare's clock. The chain went on to `ready` and `hold` because m7t.sh's `check` piped check.mjs into its log and lost its exit; the operator of the row set stop-after, and the lead chose to tear down at 17:49Z. Fixed: the cutoff on Cloudflare's clock, and `check` fails on check.mjs's exit | $0.12 |
| 18:18Z, main 3db5ed99 | The cutoff ran on Cloudflare's clock ("cutoff 18:27:00Z (Cloudflare 18:26:44Z, orb 18:27:48Z, orb ahead by 64 s)") and set B landed after it, at about 18:27:14 Cloudflare. `plan-wait` then ran out of its 20 one-minute reads at 18:49Z: reads 1 to 18 answered "no state/vault", read 19 (about 18:46:15 Cloudflare) read 3 objects and read 20 read 7, the same plan but not yet two equal reads. Workers Logs, which outlive the scripts, say why: site A's first scheduled invocation was the `7,22,37,52` cron at 18:37:42 and its first `*/15` at 18:45:35, whose round wrote `export/000029944485/0000000000` (29 chains, 155 entries) at 18:45:44. Neither cron fired at 18:30 or earlier: the source's site day had deployed the triggers at about 18:23, and a new trigger takes up to 15 minutes to propagate, missing invocations until it has [doc, Cron Triggers; measured]. The third start shows the same: deployed about 17:14, first cron 17:23:45, first export round 17:30:51. So the source wrote nothing until its crons fired, and the vault pulled within a minute after. Fixed: `plan-wait` is bounded by time, 40 minutes (propagation plus a full `*/15` cycle, and margin), with its chain limit at 45, and logs the feed's state beside each read | $0.19 |
| 19:20Z orb, main 1e642f93, WINDOW_AT 21:15Z | Nothing failed. All five pre-hold checks passed: the cutoff 19:30:00Z with the orb 63 s ahead and set B after it, check.mjs 14 of 14, the destination's formats identical to `formats.txt`, seed-a's creates 201, and 6 `feed/` objects in the vault with the plan at index 11. `plan-wait` took 3.5 minutes, and `ready` came 27 minutes after the push. But `hold` started at 19:46:58Z under the chain's fixed 3600 s limit for `hold`, which would have killed it, and torn the row down, at 20:46:58Z, 28 minutes before the window. At the lead's word the row stopped at 20:19:58Z (stop-after, and the hold step ended) for a sixth start with a 22:00Z window and `hold=7200`. Fixed: hold's limit follows WINDOW_AT | $0.12 |

So nothing that tears the source down may run against an empty vault, whatever `plan-wait` decides: m7p.sh's
`src-down` refuses unless the vault bucket holds a `feed/` object and `$L/plan.json` has a chain past index 0. A row
that is ending (`down`) still tears its source down.

The $0 window drill above could not see either miss, because it starts at `window-pre`. `tests/m7/wp7/chaindrill.sh`
runs the whole chain, `push` to `down`, from a clean state dir: the real f309.sh, m7p.sh and m7t.sh under m7p.sh's
chain, a stub CLI (only `ssh spectrum` real), a stub API and edge, and shims for node, npx, sudo and curl. Its seed
refuses a repository create unless the edge was deployed with 32.13. Three cases:

- **clean:** the vault answers "no state/vault" twice, then reads. The chain runs to `chain: done`, src-down's check
  passes, the window opens and reverts (2 PUTs), and the edge's `FORMATS_ENABLED` is the committed list.
- **empty:** the plan reads but the vault holds no `feed/` object. src-down refuses, the chain tears down, and the
  source is still torn down by `down`, with no Spectrum request.
- **nopull:** the vault never pulls. plan-wait fails after 20 reads, and the chain tears down with no Spectrum request.

**Result, 2026-12-07, $0: PASS, three cases.** Without the src-down check, `empty` fails: the chain goes on to
`dst` and the window.

**Cloudflare's clock.** A cutoff is compared with the times Cloudflare stamps on committed rows, so the steps that
take or wait for one read Cloudflare's clock, not the orb's: `tests/m7/wp7/cfclock.sh`'s `cf_now` reads the API's
`Date` header, and `cf_cutoff` picks the next whole Cloudflare minute, marks the cutoff with both clocks and the skew,
and waits until Cloudflare's time is the cutoff plus 5 s before set B. An unreadable `Date` fails the step; nothing
falls back to the orb clock. A sweep of the WP7 drivers for the orb clock against Cloudflare-side times:

| Where | Clock use | Change |
| --- | --- | --- |
| m7t.sh `cutoff` (the vault pair, and f309.sh, m7p.sh through it) | the cutoff and its wait | `cf_cutoff` |
| m7b.sh `cutoff` (the lifeboat pair) | the same | `cf_cutoff` |
| f309.sh `hold` | waits for WINDOW_AT, the operator's wall-clock slot | waits on `cf_now`, so a fast orb cannot open the window early |
| l010.mjs `ghs` | an App token's `iat`, 5 s back, checked against the edge's clock with 60 s of skew (`APP_JWT_SKEW_S`) | 60 s back, as `appauth.rs`'s `app_jwt`: a 65 s-fast orb's tokens would have been refused |
| seed.mjs `created` | an identity's creation time, for display | none: no cutoff reads it |
| m7b.sh `export`'s cursor plan, l010bed.sh, lifeboat-dry.sh | a cutoff on the orb's clock, against local workerd or a lifeboat on the same orb | none: same clock on both sides |
| the chain's step limits, spend checks, WIN_MAX, WATCH_MAX, W1_MAX, POST_MAX | durations | none: a constant skew cancels |

chaindrill.sh gains a fourth case, **skew**: the stub's `Date` header runs 65 s behind the orb, set B records
Cloudflare's time, and the stub check.mjs fails when set B came before the cutoff, as the real one did. With the old
scripts (main 444c1dc8) it fails as the row did: check.mjs fails 3 of 14 and the chain still opens the window. With
only the old cutoff step it fails at `check` (3 checks failed, teardown, no Spectrum request). With the new scripts it
passes: the cutoff mark reads `orb ahead by 65 s`, set B lands at Cloudflare's cutoff plus 6 s, and every check
passes [measured, $0, 2026-12-07].

**The first export round.** A fresh source writes its first `export/` object only when a site A cron first fires,
and a new install's crons take up to 15 minutes to propagate; the `*/15` round after that carries everything
reported. So the vault's first pull lands up to about 30 minutes after the source's site day, which a 20-read
`plan-wait` did not cover. `plan-wait` now waits up to 40 minutes (`PLAN_WAIT_MAX`), and beside each read
`tests/m7/wp7/feeddiag.py` appends to `$L/feeddiag.jsonl` the source export bucket's `export/` count and newest key,
the vault's `state/status` and `feed/` count, and site A's fired crons and last written round from Workers Logs, so a
slow first pull records whether the source wrote nothing or the vault missed it before `src-down` deletes the
bucket. WINDOW_AT is now the start plus 120 minutes, rounded up to the quarter hour on Cloudflare's clock.

**Hold's limit.** The chain kills any step past its limit, and `hold`'s was a fixed 3600 s, so a WINDOW_AT more than
an hour after `ready` could never be reached: the fifth start's would have ended 28 minutes before its window. f309.sh's
`chain` now sets `hold`'s limit to the time until WINDOW_AT plus 900 s, or the configured limit if that is larger, and
refuses a WINDOW_AT later than CHAIN_MAX less 1,800 s (the window and `down`), which the chain could not reach either.
chaindrill.sh's fifth case, **late**, sets WINDOW_AT 150 s after the chain starts and `hold=5` in STEP_LIMITS: the
chain must hold past the configured limit and open the window no earlier than WINDOW_AT. With main's f309.sh it fails
("chain: hold ran past 5 s, killed", exit 7, teardown, no Spectrum request). With the change it passes: hold ran 111 s, released at WINDOW_AT
plus 3 s, w0 came a second later, and the chain reached `chain: done`; the other four cases pass unchanged [measured,
$0, 2026-12-07].

## The sixth start: a window, stopped at w1

The sixth start (20:23Z Cloudflare, main 831260fb8, WINDOW_AT 22:00Z, `hold=7200`) passed all five pre-hold checks:

- the cutoff was 20:32:00Z, with the orb 64 s ahead, and set B landed at 20:32:16 Cloudflare;
- check.mjs passed 14 of 14;
- the destination's formats were the committed list;
- seed-a's creates answered 201;
- the vault held 1 `feed/` object, and the plan reached index 12.

`plan-wait` took 15 minutes. The first cron fired at 20:38, and the first `*/15` round wrote
`export/000029944605/0000000000` (29 chains, 171 entries) at 20:45:56. The window then ran, in orb time (about 64 s
ahead of Cloudflare's):

- **22:01:48, w0:** the PUT, answered `Rewritten`. The first clone try was refused: Spectrum had not yet propagated.
- **22:02:14, w1:** the kept key cloned m7ra/own through `ssh.graftyard.dev` from the destination after 25 s, with head
  `f21ccc0b`.
- **The stop:** f309.sh expected set A's head, `41fe16c4`, and exited 4.
- **22:02:16, reverted:** on the first try, 28 s after w0. The chain then tore down.
- **22:03:22, window-post, run by hand:** the chain skipped it after the exit, so it was run by hand. It is probes only,
  with no Spectrum write. The probe passed 8 s after the revert, and the control (the destination's key through
  production) was refused.

Row spend: $0.29. The read-back was empty on both accounts, and the app was back on graft-m3f-edge [measured].

The expectation was wrong, not the destination. check.mjs's "m7ra/own takes a push after the restore" moved the
destination's main from `41fe16c4` to `f21ccc0b` at 20:57:04, so only the destination could serve `f21ccc0b`. The w1
clone reached it, but w2 (the removed key refused) and w3 never ran. The lead counts w1 as supporting evidence only:
a refusal at w2 shows the destination refused the key only when kept-key clones succeed on both sides of it in the
same window, since a refusal while Spectrum still propagates looks the same. So the next window reruns w1, w2 and
w3, in that order.

**Fixed:**

- w1 and w3 expect the destination's main: the head check.log records for m7ra/own after check's push, or, when
  that line is missing, the destination's main read over HTTPS with the keep PAT before the PUT. Without either, no
  PUT is sent. w3 now checks its head too.
- A window that fails after w0 no longer skips window-post: `down` runs window-post's probes and control before the
  teardown when `w0-sent` is set and window-post has not run.

chaindrill.sh's stub check.mjs now pushes after the restore, as the real one does. Its `late` case has no push line,
so it exercises the HTTPS fallback. A sixth case, **w2fail**, has the destination accept the removed key: w2 fails,
the window reverts, and `down` runs window-post first. With main's f309.sh, clean, late, w2fail and skew fail at w1
(chain exit 4), as the row did. With the fix, all six cases pass [measured, $0, 2026-12-07].

## The seventh start: the destination's sites failed, no window

The seventh start (16:45:03Z Cloudflare, main cbdbb79d, WINDOW_AT 18:45Z, `hold=7200`) ran from push to src-down
as planned: the cutoff at 16:59:00Z with the orb 60 s ahead, `plan-wait` 5.5 minutes, and 2 `feed/` objects in the
vault with the plan at index 10. It failed in `dst` at 17:19:05Z, before T2, so no destination genesis was signed,
the row never reached `ready` or `hold`, and no Spectrum request was sent. The chain tore down: `down` exited 0, the
read-back was empty on both accounts, the app stayed on graft-m3f-edge, and the row spent $0.08 [measured].

The destination's `sites add` for site c (apac) failed three times:

- **17:11:16Z:** the latency probe's first join on site 2 answered the platform's 404 (a new workers.dev route), and the
  add rolled site c back.
- **17:13:18Z:** the join on site 2 answered 500, "Worker threw exception" on the probe (Ray a66d64cdbc4b2a95), and the
  add rolled site c back again. The probe and site c's own logs hold no event for it, so its cause is unknown.
- **17:15:24Z:** the third add measured 2→0 (139 ms) and 2→1 (224 ms) and deployed sites a and b with the new
  binding. Site 0's join for the 0–1 pair answered 500 (Ray a66d67e57a6ee551) 9 s after site a's new version, so the
  add exited 1 with site c recorded and 0–1 unmeasured.

Site a's Workers Logs show the cause of that 500: at 17:14:24 its member's `POST /join` threw `unknown site
SiteId(2)`. The member was still running site a's version from before site c existed. The source showed the same
thing at 16:48:00, when site 0's first join threw `unknown site SiteId(2)` and its rerun passed at 16:49:28
[measured: Workers Logs]. So this is our bug, not a platform fault: `sites add` joins right after it uploads the
version that binds the new site, and nothing retried the join. The platform's propagation of a new version is the
transient that it does not wait for [inference]. The probe's first 404 and 500 for site c are unexplained [unverified].

The row then went on with only two of three pairs. m7t.sh's retry loop around `sites add` returned the status of
its last `sleep`, which was 0, so three failed adds counted as success. The edge, the site day, and BED_TOKEN all
deployed (T1), and the genesis refused the system chains' `Tri` placement because it had no round-trip measurement
between sites 0 and 1.

**Fixed (branch `m7-f309-bringup`):**

- `sites add` tries a failed latency join again, `JOIN_TRIES` (4) times in all and 15 s apart, each time with a new
  member generation, and then fails, naming the site and the try count. This is the cause the logs show: a member
  that still runs the version from before the new site.
- m7t.sh's `install_side` takes WP14's guard from m7b.sh (main da5b722b). Each site's `sites add` must exit 0 within
  3 tries, and an add fails on any join that does not answer 200. `install.toml` must hold a reading for each of the
  three pairs (0–1, 0–2, 1–2) before anything else deploys. Otherwise `sites add` runs again, at most twice, to
  measure what is missing, then `dst` stops before T1 and before any genesis, with a mark naming why.
- chaindrill.sh's f309 driver runs WP14's three cases through m7t.sh. In **joinfail**, site c's add fails every time,
  and `dst` stops after 3 tries with no genesis. In **rttmiss**, pair 1–2 is unmeasured after the first check, and one
  more add measures it, so the window runs. In **rttnever**, the pair is never measured, and `dst` stops after 2 more
  checks with no genesis.
- At the operator's word (2026-12-08), the eighth window has no fixed slot. `hold` takes `HOLD_FOR=300` in place of
  WINDOW_AT, so WINDOW_AT becomes the time the pair reaches hold on Cloudflare's clock plus 5 minutes. With
  `HOLD_GO=<file>`, the window also waits for that file. The operator of the row writes it once WP3's thread, which
  runs BM-7's self-hosted row on the same zone, answers that no terraform is in progress. chaindrill's **holdfor**
  case checks both.

## The eighth start: a window, stopped at w1 on our own fsck flag

The eighth start (18:28:21Z Cloudflare, main 89eb97dd6, `HOLD_FOR=300`, WP3's clearance at 19:13:48Z) passed all
five pre-hold checks:

- the cutoff was 18:54:00Z, with the orb 60 s ahead, and set B landed at 18:54:21Z Cloudflare;
- check.mjs passed 14 of 14, and the destination's main after its push was `608a6913`;
- the destination's formats were the committed list (74);
- seed-a's creates answered 201;
- the vault held 1 `feed/` object, and the plan reached index 12.

The bring-up guard worked. The destination's latency check retried two joins that failed and measured all three
pairs (114, 174 and 231 ms). `plan-wait` took 7.7 minutes. The pair reached hold at 19:12:01Z Cloudflare. The window
ran, in orb time (about 60 s ahead of Cloudflare's):

- **19:18:38, w0:** the PUT.
- **19:19:09, w1:** the kept key cloned m7ra/own through `ssh.graftyard.dev` from the destination in 29 s, with head
  `608a6913`, the destination's main.
- **The stop:** f309.sh then ran `git fsck --strict -q`. This orb's git 2.56 refuses `-q` with "unknown switch `q'"
  (exit 129), so the step exited 4. The flag dates from the window driver's first commit. No earlier window reached it
  with a real clone, and both drills stub the clone, so neither ever ran it.
- **19:19:10, reverted:** 32 s after w0, on the first try. `down` ran window-post: the probe passed 8 s after the
  revert, and the control was refused.

Row spend: $0.10. The read-back was empty on both accounts, and the app was back on graft-m3f-edge [measured]. w2 and
w3 did not run.

**Fixed:** w1's fsck runs without `-q`, and its output goes to window.log. m7p.sh's spectrum-step fsck line loses
`-q` too. chaindrill's stub destination is now a real git repository, so w1 runs a real `fsck --strict` in every
case, and `clean` requires the "w1: fsck --strict clean" mark. A new $0 bed, `tests/m7/wp7/sshbed.sh`, then ran every
git and ssh line of w1 to w3, the probe and the control for real, unstubbed, against a local sshd with this orb's git
2.56.0 and OpenSSH 10.6p1:

- the keyscan and host-key fingerprint;
- the keep clone;
- `rev-parse`;
- `fsck --strict`;
- the late key's and a random key's "Permission denied (publickey)";
- the second keep clone;
- a wrong pinned host key, which is refused.

All passed (`tests/m7/wp7/sshbed.sh`, which sources `sshc`, `clone` and w1's fsck lines from f309.sh itself). With
main's `-q` line in place, the bed fails at w1's fsck with exit 4, as the row did [measured, $0].

## The ninth start: no window, stopped at window-pre on an empty Spectrum read

The ninth start (19:40:40Z Cloudflare, main abdc4e7e5, `HOLD_FOR=300`) passed all five pre-hold checks: set B landed
after the 19:58:00Z cutoff with the orb 60 s ahead; check.mjs passed 14 of 14, with the destination's main
`6ed33598` after its push; the formats were the committed list; seed-a's creates answered 201; and the vault held 2
`feed/` objects, with the plan reaching index 12. The pair reached hold at 20:14:55Z Cloudflare, and WP3 cleared the
zone at 20:16:49Z. Hold released at 20:19:59Z Cloudflare.

`window-pre` then exited 1 at 20:21:46Z orb with "ssh.graftyard.dev is not one tcp/22 app on graft-m3f-edge", and the
chain tore down: no PUT was sent, and the app's `modified_on` stayed 19:18:10Z. window.log's line was `before:  `, an
empty value: `app()` printed nothing at all, where a missing app prints `[]`. So the zone's read itself returned no
JSON. The step ran from 20:21:16Z to 20:21:46Z, exactly curl's 30 s limit, so a GET that timed out is the likely cause
[inference: the read's body and code were not logged]. The same GET and the scripts read both answered correctly
after the teardown. Row spend $0.07; the read-back was empty on both accounts [measured].

**Fixed:** every Cloudflare read f309.sh makes of the zone's apps or the scripts' tags (`cfget`) is tried 3 times,
10 s apart, until it answers `success: true` with a result, and each read is logged to window.log with curl's code and
time. `app()` returns 2 when all three fail. `window-pre` and `window` mark "unreadable after 3 reads" and exit 9,
apart from an app that reads and is wrong (exit 1); `probe` and `revert` count an unreadable read as a check or a try
that did not confirm. The CLI's own Spectrum GET and PUT have no read timeout, so `spectrum` runs under a 120 s
`timeout`, which a revert counts as one failed try. chaindrill's stub hangs the zone's app reads on request: `slowread`
(two hang at window-pre, the window still opens and reverts), `unreadable` (three hang: exit 9, no PUT) and
`slowrevert` (the revert's first two confirming reads hang, and it still confirms graft-m3f-edge).

## Prerequisites for the GO

- **graft-m3f's `m3-member` PAT is optional** (option (1), above). The probe needs no graft-m3f credential.
- **The canary repository.** `m3-member/bf46-ssh` answered `ls-remote` over HTTPS at 05:20Z. `m3-member/ssh-m3fcut`,
  the cutover's repository, answered 503 twice: "the repository's tier rows did not answer; retry (repo:3932162:
  repo:3932162#2#f1: 409)" [measured]. That is not this row's to fix: it is OPEN-QUESTIONS F331.

## Risks

- **Propagation of an update is unmeasured.** Some Cloudflare edges may still send connections to graft-m3f for a
  while after the PUT. The bracket at w1 to w3 covers that inside the window. After w4, the 300 s probe loop and the
  control cover it.
- **First use on the source:** set A's first writes each create their shard's group, about 13 s each (F215). So set A
  takes a few minutes, not seconds [measured on graft-m7r-src, inference here].
- **The vault pull:** the export feed's first round comes on the site's `*/15` cron. So `plan-wait` takes 5 to 20
  minutes (m7r2: 5 minutes).
- **`--no-tokens`:** the destination lacks the shards the source never created. A key lookup on a missing shard reads
  as no row (404, refused), which is why the row first proves that the `late` key's shard is restored and holds
  `sshRemoved: true`.

## Not in this row

A push over SSH, which `check.mjs` already covers over HTTPS for the restored install and which would lengthen the
window. BM-7's other lines, which passed on graft-m7t, graft-m7b and graft-m7r2. Any change to graft-m3f beyond the
app's origin for the window (and, under option (1), one canary key, added and then deleted).
