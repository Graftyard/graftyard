# BM-7 clause 4: the SSH clone on a lifeboat-export restore, graft-m7l (PASS, 2026-12-08)

The SSH clone passes on a lifeboat-export restore. On 2026-12-08, `ssh.graftyard.dev`'s one Spectrum app pointed at a
destination restored from a lifeboat's export with `restore apply --dir --no-tokens`, from w0's PUT at 22:21:59Z to the
revert at 22:22:50Z (orb). In that time:

- the kept key cloned the destination's main twice, and `fsck --strict` found the clone clean;
- the key removed after the cutoff was refused twice;
- the app went back to graft-m3f-edge on the first try.

The production probes passed before and after the window, and the destination's key was refused once production was
back. Nothing of the row was left on the account [measured]. F309's tenth window passed the same clone on a vault
restore an hour earlier (`tests/m7/results/f309-window-row.md`), so clause 4's SSH clone now holds on both restores.
The plan is `tests/m7/results/m7-bm7-lifeboat-ssh-plan.md`. This is the fifth start, run under the lead's GO with a $3
cap, a window only under $2, at most 10 minutes and an automatic revert. Spend: $0.07 on the row's own read, about $0.3
by the account's totals (below).

## The pair

The row started at 21:41:10Z (orb) from `m7-lifeboatbed-fix` `241ee9dbb`, as the orb service `m7l-chain`, with
`WINDOW_AFTER_HOLD=300`, `WINDOW_GRACE=600` and `ZONE_OK`. The orb's clock ran 4 s behind Cloudflare's. The times are
the orb's; the marks are in `tests/m7/raw/m7l/marks.log`.

| Step | Orb time | What it did |
| --- | --- | --- |
| preflight, push, ssh-prep, src, src-genesis | 21:41:10 to 21:45:29 | build's inputs present; images pinned; the source up; its genesis by `release post` with no precreate, the digest in install.toml |
| boat, up | 21:45:29 to 21:45:44 | the R2 read token, `lifeboat init`, the bundle, graft-blob and the bundle as orb services |
| caught | 21:45:55 to 22:00:57 | the lifeboat caught up 15 min after `up`, once the source's first */15 feed cron ran |
| seed-a, cutoff | 22:01:09 to 22:05:03 | set A; cutoff 22:05:00Z, \"cutoff passed\" at Cloudflare 22:05:07Z |
| seed-b, caught-b | 22:05:03 to 22:06:43 | set B (m7ra's late PAT revoked, its late SSH key removed, a push to own, `after` created); 13 chains read from the source and held |
| loss | 22:07:02 to 22:08:57 | the source's edge and R2's S3 host to loopback, `/status` saved as the cursor, the source's last spend read, the source torn down; its read-back empty |
| export | 22:09:11 to 22:09:12 | `lifeboat export`: 56,524 bytes |
| dst | 22:09:41 to 22:13:44 | three sites with the SSH front, pairs measured 97, 171 and 231 ms; the restore genesis from `lifeboat:lifeboat.m7l.test` |
| apply, check | 22:13:58 to 22:16:05 | `restore apply --dir --no-tokens` done on run 1; check.mjs passed every check, and its push after the restore made the destination's main `13e6224a` |
| ready | 22:16:12 | keep's key names m7ra, late's is removed, and the host keys are graft-m3f's |
| hold | 22:16:24 | reached at Cloudflare 22:16:28Z; WINDOW_AT 22:21:28Z Cloudflare |

`compare.py` found 25 of 25 chains byte-equal through their plan index. The `boat` step read
export-state 401 once on its new R2 token and passed on its second try (`m7b.sh`'s retry, graft-m7l's second start).

The zone's clearance was written at Cloudflare 22:17:27Z: a Spectrum GET showed `ssh.graftyard.dev`, tcp/22, on
graft-m3f-edge (modified 21:33:16Z, F309's tenth revert); WP3 confirmed no terraform on the zone and held its rows from
22:16:58Z; and F309's route had passed to this row at 21:43:16Z, 10 minutes after its revert. Hold released at
Cloudflare 22:21:34Z.

## The window

| Mark | Orb time | Result |
| --- | --- | --- |
| window-pre | 22:21:56 | the app was recorded on graft-m3f-edge; 4 probes passed |
| w0 | 22:21:59 | PUT `ssh.graftyard.dev` to graft-m7l-dst-edge (`Rewritten`), watchdog armed for 22:33:58 |
| w1 | 22:22:31 | the kept key cloned m7ra/own in 31 s with head `13e6224a`, the destination's main; `fsck --strict` clean |
| w2 | 22:22:42 | the late key was refused twice, `Permission denied (publickey)`, rc 128 |
| w3 | 22:22:49 | the kept key cloned again, head `13e6224a` |
| reverted | 22:22:50 | revert try 1 `Rewritten`, and the GET confirmed graft-m3f-edge; the watchdog disarmed at 22:22:54 |
| window-post | 22:23:04 | probes passed 6 s after the revert; the control (the destination's key through `ssh.graftyard.dev`) was refused |

The window ran 51 s from w0 to the revert. A GET of the zone's apps after it showed one tcp/22 app, `ssh.graftyard.dev`
on graft-m3f-edge, `modified_on` 22:22:54Z by Cloudflare's clock.

## Spend and teardown

The chain ended with `chain: done` at 22:24:58Z, and `down` exited 0. Its read-back, now one that fails on anything left
(`tests/m7/wp7/teardown.sh`), was empty for the source and the destination: no scripts, containers, buckets or queues
with the prefix, both row tokens deleted, no `/etc/hosts` lines, no orb services. Listed again afterwards, the install
account held 0 graft-m7l scripts, buckets, containers, queues and tokens [measured].

The row's own spend read was $0.07 (the prefix plus the source's last read). Torn-down scripts drop out of that read, so
the account's totals bound it: $2.63 for the whole account from 21:41Z to 22:26Z, which other rows shared. By start 4's
pattern this start cost about $0.2 to $0.3. With starts 1 to 4 the row spent about $0.8 to $1.1, under its $3 cap.

## The earlier starts

| Start | Time (orb) | How it ended |
| --- | --- | --- |
| 1 | 19:03 | before the window: `lifeboat init` refused a genesis install.toml did not name; `src-genesis` records it now |
| 2 | 20:16 | before the window: the bundle read export-state 401 15 s after its R2 token was minted; `boat` retries a 401 now |
| 3 | 20:28 | before the window: a new state dir had no release key pair (only `build` writes it); the chain's `preflight` refuses that now |
| 4 | 20:36 | before the window: the destination's site day failed on a queue consumer's 10013; it is deployed once more now, and the source teardown's one leftover queue was deleted by hand; teardown retries and fails loudly now |

None of the five starts touched Spectrum before this window, and every read-back ended empty.
