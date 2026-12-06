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

**The driver** will be `tests/m7/wp7/f309.sh` (not yet written). It is m7p.sh's chain (`row_cap` from `$L/cap`, `read_cost` with
`unknown` draining, `step_max`, the `EXIT` trap) over m7t.sh's steps, with two changes: a `src-genesis` step that
posts the genesis with `release post`, and `apply` with `--no-tokens`. It also adds the window steps below. The driver
and a $0 drill of the window are written and run before any hosted step (below). Nothing else in the product changes.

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
2. `ssh-keyscan` of `ssh.graftyard.dev` must serve the slot-A key. Its output becomes the window's `known_hosts`, and
   every clone runs `StrictHostKeyChecking=yes`, so a success also proves the host key did not change.
3. **The production canary.**
   - A new ed25519 key is added to graft-m3f's `m3-member` (`POST /user/keys` over HTTPS).
   - `git clone git@ssh.graftyard.dev:m3-member/bf46-ssh.git` must pass. If it does not, production SSH is already
     down, and the window does not open.
   - The key exists only on graft-m3f, so the canary passes only when the app's origin is graft-m3f.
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

1. **The production canary**, retried every 10 s for at most 300 s: a clone of `m3-member/bf46-ssh` through
   `ssh.graftyard.dev` with the canary key must pass. That proves production SSH is back on graft-m3f.
2. **The control:** a clone with the destination's `keep` key through `ssh.graftyard.dev` must now be refused, so no
   traffic still reaches the destination.
3. `$L/reverted` is written, the watchdog service stops, the canary key is deleted from `m3-member`, and the schedule
   is cleared.
4. **Expected:** production SSH answers on graft-m3f within about 2 minutes of w4. Counted from w0 to the canary's
   pass, production SSH is off graft-m3f for about **3 to 5 minutes**. HTTPS on graft-m3f is not touched.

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
until the canary passes after the revert.

## The $0 drill, before the row

`tests/m7/wp7/f309drill.sh` (not yet written), on the pattern of `tests/m7/wp7/capdrill.sh`, runs the real `window` and watchdog steps
against a stub Spectrum API (a local HTTP server that records PUTs) and stub clones. It makes no Cloudflare call. The
drill passes only if each case below ends with the stub's origin back to the recorded value and no `DELETE` or `POST`
of an app:

- a clean window (one PUT out, one back);
- the chain killed with `-9` at w2: the watchdog reverts at its deadline;
- w1 hanging past the 10-minute cap: the trap reverts;
- a revert PUT that fails twice: the trap or watchdog retries until a `GET` matches;
- an app missing at w0: the step refuses before any PUT.

## Prerequisites for the GO

- **graft-m3f's `m3-member` PAT, for the canary.** This orb does not hold graft-m3f's state (`tests/am1/lf13/env-m3f.sh`
  reads `$HOME/.graft-m3f/m3/m3-tokens.txt`). The lead sends the `member` line as a file, or names the thread that
  holds it.
- **The canary repository.** `m3-member/bf46-ssh` answered `ls-remote` over HTTPS at 05:20Z. `m3-member/ssh-m3fcut`,
  the cutover's repository, answered 503 twice: "the repository's tier rows did not answer; retry (repo:3932162:
  repo:3932162#2#f1: 409)" [measured]. That is not this row's to fix. It is reported to the lead.

## Risks

- **Propagation of an update is unmeasured.** Some Cloudflare edges may still send connections to graft-m3f for a
  while after the PUT. The bracket at w1 to w3 covers that inside the window. After w4, the 300 s canary loop and the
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
app's origin for the window and one canary key, added and then deleted.
