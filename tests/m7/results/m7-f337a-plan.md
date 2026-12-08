# F337 (a) on a sealed install: feature flags that follow `FormatsEnable` (plan only, nothing built, $0)

On a sealed install, a committed `FormatsEnable` cannot turn on the site and edge feature switches tied to a format,
because only a site day sets their variables and nothing changes a sealed script's variables.
**Recommendation:** make each format-tied switch read "the variable is `1`, or the `Release` view has enabled
every format it writes". The edge already sends that way (F247, `edge-enabled-view`). The four switches that write
no format move to F337 (c): they can be set at install because they write nothing, and the cost is that they cannot
be turned on later. **Estimate:** about 3 agent-days at $0. The hosted proof is about $2 on its own row (stop $3),
or about $1 more on R47's sealed row if Ben runs the two together. It takes no Release format version, so it does
not collide with R47's dwell field.

SHARED's rule 2 ("Record formats and the two-release rule") lets a release write a format "only after the format is
recorded as enabled". A committed `FormatsEnable` in the `Release` fold is that record, and rule 3's check
(`check_reported`, `crates/release/src/group.rs`) has already run when it commits. The variable was the operator's
second key for the same fact. The sections below cover the switches, where the site can read the view, the two
ordering risks, and the build.

## 24 of 30 switches name their formats

`$0`, read from the code at main `d9211b33`. "Send" means the switch picks what the site sends, "consumer" that it
runs a cursor loop whose commands are the format, and "background" an alarm's planner. Paths are under
`workers/site/src` unless marked.

| Switch | Reader | Formats it needs | Kind | Other conditions it keeps |
| --- | --- | --- | --- | --- |
| `PUSH_TRIGGER` | `actions_trigger.rs` | 21.12 | send | |
| `PR_TRIGGER` | `actions_trigger.rs` | 21.4 | send | |
| `REUSABLE` | `actions_trigger.rs` | 21.9 | send | |
| `JOB_TOKENS` | `actions.rs` | 21.5, 18.14 | send | |
| `ACTIONS_CACHE` | `actions.rs` | 21.6 | send | the edge's cache already reads the view |
| `OIDC_HEAD_REF` | `actions.rs` | 21.7 | send | `ACTIONS_CACHE` |
| `OIDC_CLAIMS` | `actions.rs` | 21.8 | send | |
| `SECRETS_WAIT` | `actions.rs` | 21.14 | send | `AGENT_CI` |
| `SECRETS_BRANCH` | `actions.rs` | 21.15 | send | falls back to 21.14 |
| `ENVIRONMENTS` | `actions.rs` | 32.61, 21.16 | send | |
| `DEPLOYMENTS` | `actions.rs` | 32.63 | send | `ENVIRONMENTS` |
| `AGENT_CI` | `actions.rs` | 21.13 | send | |
| `ACTIVITY` | `activity.rs` | 32.19, 20.3 | consumer | |
| `APP_HOOKS` | `hookseq.rs` | 32.24 | send, consumer | |
| `AUDIT` | `audit.rs` | 16.3, 17.3, 18.4 | consumer | the edge's release must read them (below) |
| `REPO_AUDIT` | `repo_audit.rs` | 32.19 | consumer | the `AUDIT_STREAM` binding |
| `ROLLUP` | `archive.rs` | 32.25 | background | |
| `GC` | `archive.rs` | 32.45, 32.53 | background | `ROLLUP` |
| `GC_EXPIRE` | `archive.rs` | 32.53 | background | the edge sends `walked` first (below) |
| `GC_EXPIRE_NETWORK` | `archive.rs` | 32.60 | background | `GC`, `GC_EXPIRE`, shards that answer `x-graft-walked` |
| `LAST_PUSH` | `prsync.rs` | 32.47 | send | |
| `SPLIT_KEEP` | `split.rs` | 32.54 | send | |
| `INSIGHTS` | `insights.rs` | 32.48 | consumer | `GRAFTYARD_EDGE_ORIGIN`, the app key |
| `EMAIL` | `email.rs` | 32.41, 20.5 | consumer | the `EMAIL` binding, `MAIL_FROM`, `REPLY_DOMAIN`, the reply key |
| `SEARCH_LOST` | `search.rs` | none: an operator's loss marker | repair value | F337 (c) |
| `HOOKSEQ_RESET_BEFORE` | `hookseq.rs` | none: an operator's reset time | repair value | F337 (c) |
| `ARTIFACTS_V4` | `actions.rs` | none ("It writes no entry, so no format") | send | the edge's `GRAFTYARD_ARTIFACTS` |
| `INLINE_GC` | `archive.rs` | none: archive object format 2, whose readers every current release has | background | |
| edge `GRAFTYARD_ARTIFACTS` | `workers/edge/src/artifacts.rs` | none | route | |
| edge `GRAFTYARD_MIGRATIONS` | `workers/edge/src/migrations.rs` | none | route | |

No `decide` reads a switch or the enabled set: `Command::decide` sees only its fold and `deps`, and the only
`Release` dep is `ReleaseRows` (restores and resets). Every switch is a caller-side choice, so this change leaves
`decide` pure and changes no committed history.

The four format-less switches and the two repair values do not belong to (a). `ARTIFACTS_V4`, both edge routes and
`INLINE_GC` write no format that rule 2 governs, so `graftyard install` can set them from install.toml before the seal
without breaking it. Only turning one on after the seal stays impossible, which is F337 (c)'s class. The repair
values are (c)'s too.

## The site reads the view in the wrong order today

The view is one replica per isolate (`crates/lookup/src/view.rs`), so a switch can read it anywhere. It is loaded
only in some places:

- **Member alarms.** `Host::alarm` runs `F::on_alarm` (archive, activity, audit, actions trigger, the others) before
  the `refresh_beside(.., cold=true)` it does for `may_not_lead` (`host.rs`). A cold member sees an empty view on its
  first alarm, and a warm one sees the view from the previous refresh. The build moves the refresh ahead of
  `F::on_alarm`. It never waits, so a switch turns on at most one alarm after its view loads.
- **Member fetch (`actions.rs` routes).** `stale_until` refreshes the view beside `/commit` and the stale read
  (`member.rs`), not beside every route. `format_on` does the same `due()` check and `refresh_beside` itself, so a
  route that reads a switch keeps its view fresh.
- **Worker `queue` and `scheduled`.** They load nothing. `prsync`'s `LAST_PUSH` read and the cron's paths get a
  `refresh_beside` like `ssh_active`'s `ensure` in `fetch` (`lib.rs`).
- **The `Release` chain's own members** never read a view. No switch runs there.

An empty view reads as "off", which is what each switch does today until a site day sets it. Every member still
reads the older formats, so a switch that reads off for one alarm sends what it sent before and breaks nothing.

## Two orderings the variable enforced that the view does not

- **The edge's release.** `check_reported` counts every site and lifeboat, but not the edge. `AUDIT`'s cursor moves
  a `Names` and `Tokens` fold that the edge decodes, so the edge must run a reader first (`audit.rs`). With the
  variable, the site day came after the edge roll. The plan: `graftyard release entry`'s `FormatsEnable` refuses
  unless the edge's deployed release (`fold.deployed[Edge]`) has an upload whose `reads` holds the format. This is
  client-side, so it needs no Release format and no replay. Making the group refuse it in `decide` instead is a new
  refusal on committed history, which needs an activation point (`restore-gate-from`). If Ben wants that, it shares
  R47's Release format version rather than taking a second one.
- **`GC_EXPIRE` after the edge sends `walked` (32.53).** The edge and the site learn 32.53 from separate views. If a
  site expires objects first, an edge push without `walked` counts as walked 0 and is refused after an expiring
  `Collect` (`archive.rs`). That refusal is a retry, not lost data, but the build keeps the order anyway: expiry
  turns on only after the isolate has seen 32.53 for `EDGE_LAG` (proposed 10 minutes [guess]; the edge refreshes
  every `POINTER_TTL`, 5 s). `GC_EXPIRE_NETWORK` gets the same lag. "Seen" is in isolate memory, so a cold isolate
  waits the lag again, which only delays expiry.

## Build at $0, then one hosted row

| Piece | Where | Proof at $0 | Days |
| --- | --- | --- | --- |
| `format_on(env, var, &[Format])` and the 24 format-tied readers | `crates/lookup/src/view.rs`, the readers above | A unit test: off with the variable unset and the view empty, on with either one, off when the view holds only one of two formats | 0.75 |
| View refresh before `F::on_alarm`, and in `queue` and `scheduled` | `host.rs`, `lib.rs` | A native test that a refreshed view turns a consumer on within one alarm. `bash tests/edgeboot/run.sh` and `PRODUCT=1` (the edge links `graftyard_lookup`) | 0.5 |
| `EDGE_LAG` for `GC_EXPIRE` and `GC_EXPIRE_NETWORK` | `archive.rs` | A unit test on the lag: no expiry before it, expiry after | 0.25 |
| The edge-release refusal | `cli/src/release.rs` | A test: the refusal names the edge's release, and a fold whose edge reads the format signs | 0.25 |
| `graftyard install` sets the four format-less switches from install.toml | `cli/src/genesis.rs`, `deploy/install/README.md` | Existing seal tests, plus one for the install.toml switch | 0.25 |
| Local proof: a site build with no switch variables, then `FormatsEnable` 32.19, 20.3, 16.3, 17.3 and 18.4, after which the activity consumer runs and a transfer finishes | `tests/exportbed`'s site scripts in local workerd | The bed itself; about 11 min per site build | 0.75 |
| Design, DECISIONS and OPEN-QUESTIONS | `design/DESIGN.md` ("Install operations", Site day), SHARED rule 2's wording, a `flags-follow-enabled` entry with its flip | `check_design`, `check_names`, `check_links`, `check_plants` | 0.25 |

That is about 3 agent-days. One hosted row, which needs the lead's GO, shows the real point: on a sealed self-hosted
install with none of the variables set, one `FormatsEnable` set (activity and audit) commits, and within minutes a
repository transfer finishes and the activity feed shows a push. Alone, that is about 2 h of wall time and about $2
[inference from BM-7's rows at $1.85 and $2.79], with a $3 stop. On R47's row (a sealed install already rolling a
release), it adds about 30 minutes and about $1, under one stop of $5 for both.

## Ids and decisions needed

- **Ben:** this design (the view, with the variable kept as an override) or F337's recorded flip, a `SetSettings`
  intent that writes the variables. `SetSettings` closes (a) and (c) together but needs a Release format, a
  `graft-ops` upload change and a site day per change. The view closes (a) with none of those, and (c) can still take
  `SetSettings` later.
- **Ben:** whether the edge-release check lives in the CLI (planned) or in `decide`, which shares R47's Release format.
- **The lead:** three plant numbers (`format_on`, the alarm's refresh order, `EDGE_LAG`) and the F row this builds
  under. The ids I hold, F253 to F257 and plants 383 to 387, are M7-WP6's. No repository, Authz, Identity or Release
  format, R, BF, LF or A id is needed.
- **Order with R47:** neither blocks the other. R47's plan says F337 (a) must land first so that a sealed install can
  enable its dwell format. That enable is a `FormatsEnable` the CLI reads straight from the fold, so it does not
  wait on this change. The two share only `cli/src/release.rs`.
