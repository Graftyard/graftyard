# On-call runbook

This runbook is for whoever holds the pager for a Graftyard install. Each page names its source and says what happened
in one line. Find the line below by its start, read what it means, and do what the row says. The
[admin guide](admin-guide.md) has the commands in full.

## How pages reach you

Every component writes a `PAGE <source>: ...` line to Workers Logs and one point to the install's `pages` Analytics
Engine dataset. `graft-ops`'s pager runs every minute, reads the last 15 minutes of points, and sends each page not yet
sent to the destination `graftyard alerts init` set, at most 20 a run. Each page goes once, and a cause that lasts
repeats at most hourly until it clears. After a run that read and sent everything, the pager calls the destination's
heartbeat URL. Pages repeating every few minutes mean the pager's ledger fell back to one isolate: look for
`graft-ops pager ledger: site N` lines and check that site's script.

**If the heartbeat goes silent, the pager itself is broken.** Look in `graft-ops`'s Workers Logs for
`PAGE graft-ops pager:` lines: `PAGER_DEST` unreadable, the dataset unreadable (the read token lacks Account Analytics
Read), or a send that failed and will be retried.

## First moves for any page

1. Read the whole line. Most name the intent, site, chain, or repository.
2. Check whether a release roll or site day is running: the line names an intent, or `graft-ops`'s log shows one.
3. Nothing in Graftyard needs a human to keep serving reads and writes when one site fails. A page means something
   needs a decision, or a slow problem is building. Writes stop only when two sites of a group fail at once.
4. Most fixes are a signed entry: build it with `graftyard release entry`, sign it offline with `graftyard sign`, post
   it with `graftyard release post`. A 409 names the current digest; re-sign with `graftyard sign --prev <digest>`.

## Release and intent pages (`PAGE graft-ops: intent ...`)

`graft-ops` stops moving an intent when it pages, and tries again every 5 minutes.

| Line starts | Meaning | Do |
| --- | --- | --- |
| `intent <id>: gate breach (...) and no undo left; it needs a Halt or an Abort` | A rollout step got worse than the old version and every pre-signed undo is used | Sign `Halt` for the intent at once, find the cause, then `Abort` to a release every enabled format reads, or `Resume` |
| `intent <id>: ... for STUCK_DAY; it needs site <d>'s Normal or an Abort` | The intent has waited an hour on another site that is drained | Find why site d is drained. If a human drained it, sign `SiteMode Normal` for it; otherwise `Abort` the intent |
| `intent <id> undrain <s>`: `site <s> was drained by an intent key; its Normal is a human's` | A site day found its site drained by a person, and only a person ends that | When the site is healthy, sign `{"SiteMode": {"site": <s>, "mode": "Normal"}}` with an intent key and post it |
| `intent <id>: the move Workflow failed` or `step <n>'s move Workflow failed` | A Workflow moving groups for `ReplaceMember`, `RestorePlacement`, or `LeaveEvaluation` failed | Read the Workflow's instance output in the dashboard. Groups no leader answered are listed; they move once their site is back (`RestorePlacement`) |
| `intent <id>: no N for <script>'s <pct>% step` | The roll cannot find the old version to keep beside the new one | `Halt` the intent and check the script's deployments; usually a deploy outside `graft-ops` |
| `intent <id>: <why>` (steps) | The intent's steps could not be built, usually a release the bucket does not hold whole | Check the release bucket holds `release.json`, `release.sig`, and every file listed; `Abort` if not |
| `<kind> refused, UnreadableFormat: ...` | Something tried to roll back, point back, or abort below a release that reads an enabled format | Never force it. Pick a newer target that reads every enabled format |
| `<kind> refused, DrainGuard: ...` | A second automatic drain while another site is drained | See the next table |
| `<kind> refused, Equivocation: ...` | Two different entries were signed for the same place | Treat as a key compromise: follow the revocation runbook in the admin guide |
| `cannot start: ...` | `graft-ops` cannot read its own bindings or view | Check its Secrets Store bindings and that a `Release` member answers |

## Site health pages (`PAGE graft-ops: ...`)

| Line starts | Meaning | Do |
| --- | --- | --- |
| `site <sick> burns DRAIN_BURN, but site <s> is drained, so the drain key cannot drain it` | Two sites are unhealthy; only one may be drained at a time | Find out why site s is still drained. If it is healthy, undrain it so the sick one can drain |
| `site <n> is lost and its continent has no spare` | A site is lost (signed `SiteLost`, or drained 24 h with zero acks) and no spare exists in its continent | Add a spare (`graftyard sites add-spare` on an unsealed install; a site intent on a sealed one). Groups run on two sites meanwhile |
| `site <n> is lost, but spare <m>'s release cannot read format <f>: no ReplaceMember` | The spare runs an old release | Roll the spare's site day to the current release first |
| `lifeboat <host> has sent no LifeboatDecoder for ...` | A registered lifeboat has been silent for 7 days. It also blocks every format enable | Fix the host, or retire it with `graftyard lifeboat remove` |
| `RepoRestore <n> on repo:<id>: refused, ...` or `RepoReset ...` | A `repo-restore` or `repo-reset` the customer signed was refused | Read the reason; sign a new one with a different time or ref |
| `Rotate <secret> to slot <n>, <step>: ...` | A rotation step failed, usually because the new slot's value is wrong | Fix the value in the idle slot; the next run tries again. Or sign `Abort` |
| `intent <id>: graft-ops refuses Rotate <secret> to slot <n>, the active slot` | The rotation names the slot already in use | Sign `Abort`, then a `Rotate` to the other slot |
| `intent <id>: graft-ops refuses Rotate ...` (other) | This `graft-ops` does not rotate that secret, or it is an agents-account secret | Sign `Abort`; rotate it the way the admin guide's table says |

## Cron pages (`PAGE graft-ops <job>: ...`)

| Line starts | Meaning | Do |
| --- | --- | --- |
| `graft-ops vcpu: account vCPU at X of Y (Z%), past the 70% alarm` | Containers are using most of the account's vCPU quota; new git shards may not start | File a quota increase; look for a hot network. Repeats hourly |
| `graft-ops vcpu: reading /containers/usage: ...` | The read token cannot read container usage (pages every minute) | Give the read token Workers Containers Read (`decisions/OPEN-QUESTIONS.md`, F279) |
| `graft-ops daily: GRAFTYARD_SITES: ...` or `daily: read token: ...` | The daily jobs cannot read the site table or the read token | Check `graft-ops`'s bindings |
| `graft-ops bucket location: ...` | A site's bucket is not in its site's region | Nothing changes on its own. Plan a bucket move with Terraform and a site day |
| `graft-ops place_learners: ...` | Read-heavy groups could not get learners near their readers | Reads still work, slower. Check the named groups' leaders |

## Vault and runner pages (`PAGE graft-ops: ...`)

| Line starts | Meaning | Do |
| --- | --- | --- |
| `vault status unread: ...` | `graft-ops` cannot read the vault's `/status` | Check the vault Worker exists and the status token matches `vault init --status-token-file` |
| `vault status is N s old` | No vault feed pass finished for over 10 minutes | Check the vault Worker's logs and crons in the vault account |
| `no vault copy invocation has finished: is its copy cron set?` or `vault copy status is N s old` | The copy cron is not running | Rerun `graftyard vault upgrade --account <vault account> --script <vault script> --release <current release> --release-key release.pub`, which sets both crons even when the release already serves. Pass `--script`: it defaults to `graft-vault`. Check with `GET accounts/<vault account>/workers/scripts/<vault script>/schedules`, which lists `* * * * *` and `*/1 * * * *` |
| `the vault's last pass failed` or `last copy pass failed` | A pass errored | Read the error; most clear on the next pass. A repeat means look at the vault's logs |
| `the vault trails the feed by N s with feed pages left unread` | The vault is over 5 minutes behind | Usually a burst; if it grows, check the vault's CPU limits and errors |
| `the vault missed N copies` | Objects the vault should hold are missing | Your backups have a hole. Check the export bucket and the vault's logs before anything else |
| `the vault could not decode N repository rows` | The vault runs a release older than the install's formats | Upgrade the vault: `graftyard vault upgrade` |
| `vault purge brake: N account purges in a week paused every erasure` | More accounts were purged in a week than the brake allows (20, or 5% of chains). Nothing is erased while it holds | Check the install's audit log for who deleted those accounts. If the deletes are real, the customer runs `graftyard vault purge --account <vault account> --bucket <vault bucket> --release-brake` with the vault account's token. If not, the install is compromised: do not release, rotate (admin guide, "Rotation runbook") and plan a restore from before the deletes |
| `the vault could not delete N purged chains' objects for a day` | The vault's deletes are refused, usually lock rules longer than 35 days | Check the vault bucket's lock rules (`vault init` sets 35 days); the vault retries daily. Until fixed, those accounts' bytes stay past 35 days |
| `the vault could not trust N purge markers` | A `Purged` row arrived that names another account or does not follow its chain | The vault erases nothing for it. Look for a forged or corrupted feed object; the count only grows, so it pages once per new total |
| `vault compaction trails the feed's lock by N h` | Compaction is behind on `feed/` objects past their lock | Usually a backlog on a vault's first day after upgrade; it catches up a batch a pass. If it grows, read the vault's logs |
| `runners status unread`, `graft-runners status is N s old` | Hosted runners are not reporting | Check `graft-runners` in the runner account |
| `graft-runners skipped N starts at X of Y runner-account vCPU` | Hosted runners hit the runner account's vCPU stop | Raise the runner account's quota, or lower owners' runner caps |

## Site and storage pages

| Line starts | Meaning | Do |
| --- | --- | --- |
| `PAGE member <name>: site <n> refused entry <i> and cannot follow: ...` | One site's member rejected a committed entry; it stops following that group | The group runs on two sites. Check whether site n runs an older release than the leader; a site day halts here |
| `PAGE member <name>: both followers on this release refused entry <i>; the leader truncated it` | A leader wrote an entry no follower accepts | Likely a bad release. `Halt` the current intent |
| `PAGE site <n>: archive <key> is in <h> of <need> buckets; the log is not truncated` | An archive did not reach enough buckets | Check R2 for the named key; the log keeps its entries meanwhile |
| `PAGE site <n> sweep: network <id>: pack <p> is in no bucket its marker names` | A pack is missing from every bucket | Restore the repository from the vault (`graftyard admin repo-restore` or a full restore) |
| `PAGE site <n> sweep: network <id>: site <s>'s copy of pack <p> fails its marker` | One copy of a pack is corrupt | The other copies serve; check the bucket and object |
| `PAGE site <n> sweep: network <id>: markers for pack <p> disagree` | Two sites record a pack differently | Escalate to engineering with the line |
| `PAGE site <n> sweep: network <id>: site <s>'s <key> names no archived entry` | An inline object with no entry | Escalate; nothing is lost |
| `PAGE shard network <id>: ...` | A git shard found a commit's base missing from disk and from GC's packs | A defect in garbage collection: escalate with the line |
| `PAGE site <n> fold audit: <chain>'s voters disagree with its refold at <i>` | A group's state differs between sites | Escalate with the line; do not restart the group |
| `PAGE fold live-row mismatch: <chain> site <s> ...` | A site's rows do not match their digest | Escalate with the line |

## Edge and front pages

| Line starts | Meaning | Do |
| --- | --- | --- |
| `PAGE release <variant>: ...` | The edge refused a posted `Release` entry the group pages on (`UnreadableFormat`, `DrainGuard`, `Equivocation`) | As the same variants in the first table |
| `PAGE graft-ops mint errors past MINT_ERROR_RATIO: submitting the pre-signed OpsPointer` | During an `OpsRoll`, the new `graft-ops` fails to mint tokens; the edge is rolling it back | Watch for the pointer's commit; then `Abort` the roll |
| `PAGE mint errors past MINT_ERROR_RATIO, but this isolate has no Release record` | Same, but the edge cannot roll back | `Halt` the `OpsRoll` and sign its undo by hand |
| `PAGE graft-front: <script> pinned to <v> answered from <other>` | A request reached a version other than the pinned one | A deploy outside `graft-ops`, or a pointer not applied. Check the script's deployments |
| `PAGE graft-front: <script> answered with no version` | A script answered without its version header | The same; usually a version not built from a release |
| `PAGE graft-agents-front: release/entries refused, ...` | The agents account cannot read the install's `Release` entries | Check `graftyard-agent`'s App key and the agents account's view |
| `PAGE graft-agents-ops: ...` | The agents account's `graft-ops`; the lines mean what the install's do | As above |
| `PAGE test: graftyard alerts init reached this destination; no action needed` | The test page from `alerts init` | Nothing |

## Email Sending's daily quota

Email is not paged. Cloudflare caps the account's Email Sending at a daily quota of messages to unverified recipients:
200 a day on 2026-12-20 for the account `graft-prod` shares with the test installs, none of which binds `EMAIL`. Read
it and today's use with `GET accounts/<id>/email/sending/limits` (`quota.value`, `usage.sent`, `usage.over_quota`).
Over the quota, a notice is held and goes out once the quota allows, but a verify, reset or sign-in mail is logged as
`mail: ... not sent: E_DAILY_LIMIT_EXCEEDED` in the edge's Workers Logs and lost, and the person asks again.

When `usage.sent` passes about 150 in a day, or that line appears, request an increase before the next day: in the
dashboard, **Manage account > Settings > Limits**, **Request increase**, product Email Sending, limit daily sending.
Cloudflare also raises the quota on its own as the account's sending reputation grows. Test installs that turn mail on
draw from the same quota, so none should run with `--email` beside production.

## Not pages

- The lifeboat's lag alarm (past 5 minutes) and unserved-pack alarm (past an hour) are log lines on the lifeboat host.
- A step that commits without enough traffic to judge logs an `ALARM` line, not a page.
- An `ALARM` in any log is for the next working day, not the pager.

## After the page

Write down what fired, what you did, and what you would change. If a page was noise, raise it: each threshold above is
tagged [guess] in `design/DESIGN.md` until a measurement sets it.
