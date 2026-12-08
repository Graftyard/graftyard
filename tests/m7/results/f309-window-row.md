# F309: BM-7's SSH clone from a vault-restored install, through a graft-m3f window (PASS, 2026-12-08)

F309 passes. On 2026-12-08, `ssh.graftyard.dev`'s one Spectrum app pointed at a destination restored from the vault
for 39 seconds. In that time:

- the kept key cloned the destination's main twice, and `fsck --strict` found the clone clean;
- the key removed after the cutoff was refused twice;
- the app went back to graft-m3f-edge on the first try.

The production probes passed before and after the window, the destination's key was refused once production was back,
and nothing of the row was left on either account [measured]. The plan, the drills and the nine earlier starts are in
`tests/m7/results/f309-window-plan.md`. This is the tenth start, run under the lead's GO with a $3 cap, a window only
under $2, at most 10 minutes and an automatic revert. Spend: $0.17.

## The pair

The row started at 20:53:25Z by Cloudflare's clock, from main `19189d714`, as the orb service `f309-row` with
`HOLD_FOR=300` and `HOLD_GO`. The times below are on the orb's clock, which ran 60 s ahead of Cloudflare's. The marks
are in `$L/marks.log`.

| Step | Orb time | What it did |
| --- | --- | --- |
| push, ssh-prep, src | 20:55:53 to 20:59:38 | images pinned, the source install up |
| src-genesis, vault, seed-a | 20:59:38 to 21:03:38 | the source's genesis, its vault, set A (m7ra/own and m7rorg/orgrepo answered 201) |
| cutoff | 21:03:44 | cutoff 21:03:00Z Cloudflare; "cutoff passed" at Cloudflare 21:03:05Z |
| seed-b | 21:04:08 | set B: m7ra's late PAT revoked (401) at 21:03:14Z Cloudflare, its late SSH key removed (204) at 21:03:16Z Cloudflare |
| plan-wait | 21:05:08 to 21:19:16 | 14 minutes for a stable plan |
| src-down | 21:19:16 | the vault holds 1 `feed/` object, and the plan reaches index 10; the source torn down |
| dst | 21:21:01 to 21:25:16 | three sites, pairs measured 113, 218 and 192 ms; destination genesis committed at index 3 |
| apply, check | 21:25:16 to 21:27:45 | check.mjs passed 14 of 14; its push after the restore made the destination's main `110a6242` |
| ready | 21:27:48 | keep's key names m7ra, late's is removed, and the host keys are graft-m3f's |
| hold | 21:28:01 | reached at Cloudflare 21:27:02Z; WINDOW_AT 21:32:02Z Cloudflare |

The destination edge's `FORMATS_ENABLED` was the committed list (`tests/m7/wp7/formats.txt`). WP3 confirmed that no
terraform was running on the zone and held its own row from 21:29:47Z. WP14's graft-m7l pairs never reached hold, so
the route was F309's. Hold released at Cloudflare 21:32:02Z.

## The window

| Mark | Orb time | Result |
| --- | --- | --- |
| window-pre | 21:33:24 | the app was recorded on graft-m3f-edge; 4 probes passed |
| w0 | 21:33:37 | PUT `ssh.graftyard.dev` to graft-m7f-dst-edge (`Rewritten`), watchdog armed for 21:45:37 |
| w1 | 21:34:05 | the kept key cloned m7ra/own in 27 s with head `110a6242`, the destination's main; `fsck --strict` clean |
| w2 | 21:34:08 | the late key was refused twice, `Permission denied (publickey)`, rc 128 |
| w3 | 21:34:15 | the kept key cloned again, head `110a6242` |
| reverted | 21:34:16 | revert try 1 `Rewritten`, and the first GET confirmed graft-m3f-edge; the watchdog disarmed |
| window-post | 21:34:26 | probes passed 5 s after the revert; the control (the destination's key through `ssh.graftyard.dev`) was refused |

The window ran 39 s from w0 to the revert. Each Spectrum read answered 200 on its first try, in 0.18 to 0.45 s.
These reads now retry and are logged (`cfget`), after the ninth start's empty read.

The probes, before and after the window:

- the host key served is SHA256:TMEOnXhyIwFeNgR39+c4dKwYPTRbXGjPtP2AM3twOoU, the pinned slot-A key;
- graft-m3f's sshd refused a random key;
- the Spectrum app matched the recorded one, on graft-m3f-edge;
- an anonymous `info/refs` read through graft-m3f's edge answered 200, with HEAD `8b9f9ba3eb2c`.

After the revert, a GET of the zone's apps showed one tcp/22 app: `ssh.graftyard.dev` on graft-m3f-edge, with
`modified_on` 21:33:16Z by Cloudflare's clock.

## Teardown

The chain ended with `chain: done` at 21:36:36Z, and down exited 0. Its read-back is empty on both accounts:

- no containers, scripts, buckets or queues with the prefix;
- no vault scripts or buckets;
- both row tokens deleted, with no tokens left.

Listed again afterwards, the install and vault accounts each held 0 graft-m7f scripts, buckets and queues [measured].
Row spend: $0.17.

## The earlier starts

| Start | Date | How it ended |
| --- | --- | --- |
| 1, 2 | 2026-12-07 | before the window: the source edge's empty `FORMATS_ENABLED`, then `plan-wait` taking vault errors for a stable plan |
| 3 | 2026-12-07 | before the window: set B before the cutoff by Cloudflare's clock (the orb ran 65 s ahead); the cutoff moved to Cloudflare's clock |
| 4 | 2026-12-07 | before the window: `plan-wait` ran out of reads before the source's crons first fired; it is bounded by time now |
| 5 | 2026-12-07 | stopped by hand: hold's limit would have killed it before its window; hold's limit now follows WINDOW_AT |
| 6 | 2026-12-07 | window: w1 cloned the destination, but f309.sh expected set A's head; reverted after 28 s |
| 7 | 2026-12-08 | before the window: a destination site's join failed on `unknown site`; `sites add` retries and every pair is measured before genesis |
| 8 | 2026-12-08 | window: w1 cloned the destination's main, then `git fsck -q` failed on git 2.56; reverted after 32 s |
| 9 | 2026-12-08 | before the window: window-pre's one Spectrum read came back empty after curl's 30 s; reads retry 3 times now, and unreadable is exit 9 |

Every start that opened a window reverted on its first try, and every read-back was empty.
