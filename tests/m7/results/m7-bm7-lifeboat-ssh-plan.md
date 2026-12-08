# BM-7 clause 4: the SSH clone on a lifeboat-export restore, the plan

Status: **a plan at $0, for the operator's call and the lead's GO.** BM-7's clause 4 is "afterwards a developer's PAT
and SSH key, a user-owned repository and an org name work, and a PAT revoked after the cutoff fails". It has passed on
both restores except for the SSH clone (`tests/m7/results/m7-bm7-audit.md`, clause 4). F309's seventh window, today at
18:45Z, judges the SSH clone on a **vault** restore. This plan judges it on a **lifeboat-export** restore. It is needed
only if the operator reads clause 4 as applying to both restores (the audit's "What would close BM-7", item 4).

## What this adds, and what it doesn't

Both restores end in the same `restore apply`, one from the vault bucket and one from a directory (`--dir`). The
removed key's `Tokens` row is the same row on both. On graft-m7b the lifeboat restore already showed `late` off
`GET /user/keys` (`m7-wp7-lifeboat-restore.md`, "Checks"). So this row adds one thing: a clone through
`ssh.graftyard.dev` with the kept key on an install restored from a lifeboat export, and the removed key refused
there. If F309's window passes today, the remaining risk is that the lifeboat path loses something only an SSH session
reads. I expect that to be small [inference]. That is why this plan is optional.

## The pair: m7b's flow cut down, plus F309's window

| Part | graft-m7b (2026-12-04) | This row |
| --- | --- | --- |
| Prefix | `graft-m7b` | `graft-m7l`: no references in the repository, and no script under it on the install account [measured, 2026-12-08] |
| Source | three sites, edge, site day, export bucket, SSH off; `install` with the precreate (F306, $1.73) | the same, but the genesis is `release post` with **no precreate**, as `f309.sh src-genesis` does |
| Lifeboat | `m7b.sh boat` and `up`: orb services, a local CA, an R2 read token on the source's export bucket | the same |
| Writes | set A with `big` (6 inline pushes), cutoff, set B | set A with `BIG_PUSHES=0`, cutoff, set B: `late` PAT revoked, `late` SSH key removed, a push to `own`, `after` created |
| Loss and export | source cut off and torn down; `lifeboat export` to disk | the same |
| Destination | `restore apply --dir`, 4,106 chains, 37 min | `SSH_DST=1` (graft-m3f's Secrets Store host keys, read only, and its public host keys, as in `m7t.sh`), and `restore apply --dir --no-tokens`: only the chains the source wrote |
| Checks | `check.mjs`, `compare.py --entries` | the same, then `ready`: the `late` key's `Tokens` row reads `sshRemoved: true`, and `keep` names `m7ra` |
| Window | none | F309's window steps unchanged: `hold`, `window-pre`, `window` (w0 to w4), `window-post`, with the watchdog service and the Amp schedule |

**The driver:** a new `tests/m7/wp7/f309b.sh` with `m7b.sh`'s steps through `export`, then `f309.sh`'s `dst` with
`apply` on the export directory, `check`, `ready`, `hold`, the window steps and `down`. It adds a `src-genesis` with no
precreate. No product code changes. **The $0 drill first:** `f309drill.sh` and `chaindrill.sh` with the new driver's
seams, including the `w2fail` case, before any GO.

## The driver and its $0 drill

`tests/m7/wp7/f309b.sh` runs the pair's steps through `m7b.sh`, each after `m7p.sh`'s row gate, and the window's
steps through `f309.sh`, under `f309.sh`'s chain. `m7b.sh` now takes `P`, and with `SSH_DST=1` and `NO_TOKENS=1` it
deploys the destination with the SSH front and applies with `--no-tokens`, as `m7t.sh` does. `caught` waits for at
least `CAUGHT_CHAINS` chains (1 here, since a source with no precreate has no fixed count), and for a settled pass
after `up`. `check` now fails the step when `check.mjs` fails, which `m7t.sh` already did. `loss` reads the source's
last spend into `src-last`, so the row's spend keeps it once the source is torn down. If the row ends before `loss`,
`down` tears the source down. f309b's `hold` refuses a window more than 60 s past `WINDOW_AT`, so the window never
opens late, and `END_BY` ends the chain at a set time.

`DRIVER=f309b bash tests/m7/wp7/chaindrill.sh` runs the whole chain, `push` to `down`, against stubs: the Cloudflare
API and edge, the lifeboat's admin (`/status`, `/pass`), and the export endpoint. It makes no Cloudflare call. Every
case ends with the app's origin as recorded, sends no POST or DELETE of an app, and tears down the source once and
the destination. Where `up` ran, it starts and stops the lifeboat's services and leaves no hosts line:

| Case | What it checks |
| --- | --- |
| clean | the lifeboat catches up and holds set B's 7 chains; loss, export, `--no-tokens` apply, check and ready; one PUT out and one back; `chain: done` |
| wait | `WINDOW_AT` 200 s out: `hold` waits, and w0 comes after `WINDOW_AT` |
| toolate | the pair reaches `hold` past `WINDOW_AT`: no window, no PUT, teardown |
| w2fail | the destination accepts the removed key: the app reverts, and `down` runs window-post's probes and control before teardown |
| notcaught | the lifeboat never catches up: `caught` stops the row, and `down` tears the source down |
| noseb | set B never reaches the lifeboat: `caught-b` stops the row before the loss |
| endby | `END_BY` too close to `WINDOW_AT`: refused before any step |
| afterhold | the window set 20 s after `hold`, opened only after the zone's clearance arrives 5 s into the wait |
| nozone | no clearance (a stale one is removed at the start): no window, no PUT, teardown |
| joinfail | the destination's site c add fails every time, as a join's 500 does: `dst` stops after 3 tries, with no genesis |
| rttmiss | the first latency check leaves pair 1-2 unmeasured: one more `sites add` measures it, then one genesis, and the row runs on |
| rttnever | pair 1-2 is never measured: `dst` stops after 2 more checks, with no genesis |

**The real commands the drill stubs** run at $0 in `tests/m7/wp7/f309baudit.sh`. It uses a kept lifeboatbed
(`KEEP=1 B=<dir> bash tests/lifeboatbed/run.sh`), the release CLI and the row's own lifeboat builds, and runs each
command with m7b.sh's and f309b.sh's arguments, in the chain's order:

- `src-genesis`: `release post`, then f309b's own lines that record the genesis digest in install.toml.
- `boat`: `lifeboat init`, refused before the record and accepted after it; openssl for the local CA; `lifeboat
  bundle` without `--git`.
- `up`: start.sh under workerd and graft-blob, and the `/status` fields that `caught` reads.
- `caught`: m7b's own predicate.
- `export`: `lifeboat export`, and `restore plan --dir` with the cutoff as an ISO time and with a cursor in ms.
- `dst`: `genesis --restore-from lifeboat:<host> --cutoff`, `sign`, and `restore plan`.
- `apply`: that `restore apply` takes every argument m7b passes.

graft-m7l's first start (2026-12-08, 19:11Z) stopped at `boat`: `lifeboat init` refused a genesis that install.toml
didn't name, which the drill's stub had accepted. f309b's `src-genesis` now records the digest, as `install` does, and
the stub refuses an unnamed genesis as the real command does.

**Site bring-up guard.** F309's seventh start (2026-12-08, 17:19Z) reached genesis after a site join answered 500 and
a pairwise round trip was lost, and genesis refused. `m7b.sh` had the same weakness. Its `sites add` loop took its
status from the last `sleep`, so a site whose add failed three times still passed, and nothing checked the readings
before genesis. Each site's add must now exit 0 within 3 tries, and an add exits non-zero on any join that doesn't
answer 200. All three pairs must have a reading in `install.toml` before genesis. If one is missing, `sites add` runs
again, at most twice, and measures every pair still missing.

## Cost and stops

| Part | Estimate | Basis |
| --- | --- | --- |
| Source, about 50 minutes up (three shards, the lifeboat's catch-up, set A and B) | $0.3 to $0.5 | graft-m7b's source was $2.09, $1.73 of it the precreate [measured]; this row has none |
| Lifeboat | $0 on Cloudflare | graft-m7b: R2 reads only, inside the source's figure |
| Destination, about 45 minutes with three shards and three SSH fronts, `--no-tokens` apply | $0.3 to $0.6 | F309's estimate and its sixth start, $0.29 for the whole pair [measured] |
| **Row** | **about $0.6 to $1.1** | [inference] |

The lead's figure of about $4.1 is graft-m7b's whole row with the precreate and a 4,106-chain apply. Neither is needed
for the SSH line, as F309's pair showed, so this plan estimates about a quarter of that. If the operator wants the full
m7b shape (precreate, full apply), the row is about $4.1 to $4.5, and the stop below moves to $8.

**Stops:**
- **The row:** $3 on `graft-m7l` plus the vault account (as F309's), with `down` on any non-zero exit.
- **The window:** it opens only while the row reads under $2, as in F309.
- **Wall clock:** 3 hours from the source's `init`.
- **The window itself:** 10 minutes, with the watchdog at 12 and the schedule at 17, as in F309.

## The window: five minutes after the pair reaches `hold`

Ben's direction (2026-12-08): run as soon as possible, with no fixed time unless something needs one. So the row
starts as soon as the lead reports that F309's eighth window passed w1 to w3. The window is set when the pair reaches
`hold`, 5 minutes later on Cloudflare's clock (`WINDOW_AFTER_HOLD=300`), and not at the 16:00Z slot proposed earlier.
The pair reaches `hold` about 1 to 1.5 hours after the start.

Before the window opens, this thread asks WP3 (the BM-7 self-hosted row) to confirm that no `terraform apply` or
`destroy` is running on the zone, and to hold any until this thread reports the window closed and reverted, the way
WP7 does for F309. `hold` waits for that answer (the `ZONE_OK` file, written when WP3 answers). If the answer hasn't
arrived 60 s after the window's time, no window opens and the row tears down, so the window never opens late.

The row still stops at $3, the window opens only while the row reads under $2, and every revert layer stays.

**Before it runs:**
- F309's eighth window has passed w1 to w3 (the lead says so). If it failed, its fix comes first, and this row waits.
- No other thread runs an SSH row, an SSH probe, or a graft-m3f deploy in the window.
- Today's spend for the install account is counted by hand. A torn-down prefix drops out of `acctcost.py`'s read.

## Decisions for the operator and the lead

1. **Is this row needed?** Clause 4 read as one restore is met once F309's window passes. Read as both restores, it
   needs this row.
2. **The shape:** the cut-down pair (about $0.6 to $1.1, $3 stop), recommended; or m7b's full shape (about $4.1, $8
   stop).
3. **The window:** 2026-12-09 at 16:00Z, or another slot clear of 16:45 to 19:30Z.
4. **GO** once 1 to 3 are settled and the $0 drill passes.
