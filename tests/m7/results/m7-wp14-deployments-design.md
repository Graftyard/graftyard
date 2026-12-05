# M7-WP14, deployments with required reviewers (BF-86's deployment clause): the design before code

This file sets out the shapes before any code is written (`AGENTS.md`, "How to change the design"). The lead approved it on 2026-12-05 with the rulings folded in below: team ids in the snapshot and the review, the reviewer's current access re-checked, `wait_timer` from the job's `EnvWait` entry, F257 failing at once, and the formats. BF-86's clause is "a deployment to an environment with a required reviewer": pass when "the job waits for approval", fail on "an unapproved deployment job" (`build/BUILD-PLAN.md`, M7-WP14). SHARED's `rest:deployments` row (T1) asks for "Environments and deployments rows, approvals gate job queueing", with "a workflow with `environment:` protection and `gh api` deployment listing" as its oracle.

Nobody else holds this item. On 2026-12-05 I checked every open child thread of the lead:
- WP11 is on idle-restart fixes, WP1 on L0-10, WP12 on F229 network GC, and WP3 on the front-content row.
- The carried-rows thread is on the residency rerun, with the SAML design next.
- None of them mentions environments, required reviewers or deployments, and no `origin/` branch carries any of it.

## What exists today

- **Rows.** An environment exists only as the scope of a secret or variable (`env:<name>` on the core `actions_secret` and `actions_variable` rows, repository format 32.23; `crates/git/src/secrets.rs`). M4-WP3's design leaves protection rules unbuilt: "a job with `environment:` reads that environment's rows" with no approval (`tests/m4/results/m4-wp3-design.md`, Secrets and variables).
- **What the trigger sees.** `JobSpec.environment` holds the name when it is a literal. `crate::specs` drops a name that contains `${{`, so such a job reads no environment rows at all (`crates/actions/src/specs.rs`).
- **Two gates the shard already has.** Both hold jobs in the Actions shard, so the broker and `RunOwner` need no change:
  - `agent-ci` (0x15.13): `JobState::Held`, released by `ApproveRun`, an admin op the edge sends after its own write check.
  - `secrets-wait` (0x15.14): `JobState::SecretsWait`, released by `GateHeld`, expired by the leader's alarm through `QueueExpired`, and secrets read only once released.
- **What GHES 3.22 serves for this** (`ghes-3.22.json`):
  - `GET`, `PUT` and `DELETE /repos/{o}/{r}/environments/{name}`, plus the list.
  - `GET` and `POST /actions/runs/{id}/pending_deployments`.
  - `GET /actions/runs/{id}/approvals`.
  - The 4 deployment and 3 deployment-status routes.
  - 5 branch-policy routes and 5 custom-protection-rule routes.
  - Of those, none of the environment, deployment or review routes is served today; only the environment secrets and variables sub-routes are.
- **GitHub's documented rules:**
  - At most six reviewers, users or teams, and one approval from any of them releases the job.
  - `prevent_self_review` stops whoever triggered the run from approving it.
  - The wait timer is 1 to 43,200 minutes.
  - Admins may bypass unless the environment forbids it.
  - "All deployment protection rules must pass before a job referencing the environment is sent to a runner", and the job "cannot access environment secrets until one of the required reviewers approves it".
  - A rejected job fails the workflow, and a job not approved within 30 days fails.
  - [doc: GHES 3.22 "Deployments and environments", "Reviewing deployments", workflow syntax `jobs.<job_id>.environment`; docs.github.com "Deploying with GitHub Actions", "Using required reviews in workflows"]

## Shape

### The environment record (repository chain, core tier)

```rust
/// `PUT /repos/{o}/{r}/environments/{name}`: GHES's environment with its protection rules.
pub struct EnvironmentRecord {
    pub id: DbId,                          // the core tier's next id, as a hook's
    pub reviewers: SmallVec<[EnvReviewer; 6]>,
    pub prevent_self_review: bool,
    pub wait_timer: u16,                   // minutes, 0..=43_200
    pub can_admins_bypass: bool,           // GHES default true
    pub branch_policy: Option<BranchPolicy>, // None: every branch (see "Left out")
    pub created: Timestamp,
    pub updated: Timestamp,
}
pub enum EnvReviewer { User(AccountId), Team(TeamId) }
```

- **Commands and storage.** `IssueOp::PutEnvironment { name: EnvName, record }` and `DeleteEnvironment { name }` are admin only, as the secret ops are. They write the core `environment` row keyed by name through a new `RepoEvent::Environment { name, record: Option<..> }`.
- **Validation in `decide`.** At most six reviewers, `wait_timer` at most 43,200, and the GHES name limits that `issue_ops`' environment check already applies.
- **Deleting.** Deleting an environment deletes its `env:` secrets and variables in the same entry. After that entry commits, the edge sends `ActionsOp::EnvDeleted { repo, env }` to each of the repository's Actions shards, which fails every job waiting on that environment [doc: GHES 3.22 "Managing environments for deployment": "Deleting an environment will delete all secrets and protection rules associated with the environment. Any jobs currently waiting because of protection rules from the deleted environment will automatically fail."].
- **Created by a run.** "Running a workflow that references an environment that does not exist will create an environment with the referenced name" (same page). Deferred to piece 2, beside the deployment rows `RunOwner` writes: piece 1's trigger creates no row, and such a job has no gate, as a new environment has no rules on GHES.
- **Listing.** The list route shows every `environment` row plus each `env:` scope that has a secret or variable and no row, the latter with no protection rules. A `gh secret set --env` environment therefore still appears, as it does now.

### The gate (Actions shard)

- **The snapshot at run creation.** `ActionsTrigger` already reads the repository on its leader when it creates a run. For each job whose environment has an `environment` row with reviewers or a timer, it records a snapshot of that row in the create's entry:

  ```rust
  ActionsOp::CreateRunGated { create: Box<ActionsOp>, gates: Vec<(JobId, EnvGate)> }
  ActionsEvent::EnvGates { run: RunId, gates: Vec<(JobId, EnvGate)> }
  pub struct EnvGate { env: EnvName, env_id: DbId, reviewers: SmallVec<[EnvReviewer; 6]> /* user and team ids */,
                       prevent_self_review: bool, wait_timer: u16 /* minutes */, admins_bypass: bool }
  ```

  The shard's `decide` then stays pure: it never reads the repository chain, and an edit to the rules after creation does not move a run already waiting. GitHub's behaviour on an edit mid-run is undocumented [inference]. A delete is documented, and `EnvDeleted` covers it.
- **The waiting state.** `JobState::EnvWait { needs, since, env: EnvName }` is appended. A gated job enters it where it would have become `Queued`: at creation when it has no needs, or at `NeedsMet`. The fold applies this from the `gates` map; the pure `transition` table gets the edges below. No runner matches a waiting job, so no runner holds the job's token or environment secrets until the gate passes.
- **Edges added to `transition`:**
  - The wait timer runs from the job's own `EnvWait` entry, as GHES's does (the lead's ruling), not from run creation: `EnvWait.since` plus `wait_timer` minutes, so a job that waited on its needs first still waits its full timer.
  - `EnvWait` + `EnvApproved` → `Queued` once that time has passed (with no reviewers, the timer alone gates it). Otherwise the job stays in `EnvWait`, marked approved, and the leader's alarm commits `TimerDone` at that time.
  - `EnvWait` + `EnvRejected` → `Completed(Failure)`. Its dependents get `NeedsFailed`, so the run fails as GitHub's does.
  - `EnvWait` + `QueueExpired` → `Completed(Failure)` after `GATE_LIMIT`, 30 days [doc], not the 24 h `QUEUE_LIMIT`.
  - `EnvWait` + `EnvDeleted` → `Completed(Failure)`.
- **The review op.**

  ```rust
  ActionsOp::ReviewDeployments { run: RunId, envs: SmallVec<[DbId; 4]>, approve: bool,
                                 via: Option<EnvReviewer> /* None: admin bypass */, comment: Box<str> }
  ```

  The edge sends it as `ActionsActor::Admin(user)`, as it sends `ApproveRun`. `via` names the snapshot entry the edge matched: the user, or the team id whose membership it checked. `decide` refuses each of these:
  - an env id with no job of the run in `EnvWait`;
  - a `via` that is not in that job's snapshot, a team included, so an edge bug can release a job only on a listed reviewer or team, never an unlisted one (the lead's ruling);
  - `via = User(u)` with `u` not the actor;
  - `prevent_self_review` with the actor being the run's triggering actor (`ActionsFold::run_actor`, already recorded);
  - `via: None` when the snapshot says `admins_bypass: false`.

  The edge, not `decide`, checks team membership (from the owner's `Authz` fold) and admin status, as `ApproveRun` trusts the edge's write check. It also re-checks the reviewer's current access to the repository at review time (GHES: "The reviewers must have at least read access"), so a reviewer who lost access after the run was created cannot approve. Each accepted review commits `ActionsEvent::DeploymentReviewed { run, envs, approve, user, comment, at }`, which `/approvals` lists, and an `EnvApproved` or `EnvRejected` for every waiting job of those environments.
- **Secrets.** `job_config` reads `env:` rows only for a job the gate released, or one that never had a gate. Release is the fold's record, as `released` is for `SecretsWait`. An approved job therefore gets its environment's secrets, and one that is waiting or rejected never does.

### Expression environment names (F257, the lead's ruling: fail at once)

Today a job with `environment: ${{ ... }}` reads no environment rows, so with a gate it would run ungated: BF-86's fail cell.
- The trigger evaluates the name at creation over the contexts it already has (`github`, `inputs`, `vars`, `strategy`, `matrix`), and gates the job on the environment it names.
- A name that needs `needs` cannot be known at creation. Such a job fails at creation with an annotation naming the cause, unless no environment of the repository has protection rows at all, in which case it runs as today. A 30-day wait only an admin can end is worse than a clear failure (the lead). F257 records it, flip: a customer's workflow measured to need dynamic names.

### REST (the edge, GHES 3.22's bodies)

| Route | Behaviour |
| --- | --- |
| `GET /environments`, `GET/PUT/DELETE /environments/{name}` | Admin for writes, read access for reads. Rendered as `environment` with `protection_rules` (`wait_timer`, `required_reviewers`) and `deployment_branch_policy` null; `can_admins_bypass` is taken on `PUT` but not rendered, since GHES 3.22's `environment` has no such field |
| `GET /actions/runs/{id}/pending_deployments` | One `pending-deployment` per environment with a job of the run in `EnvWait`: `wait_timer`, `wait_timer_started_at`, `current_user_can_approve` (the same check the POST makes), and `reviewers` |
| `POST /actions/runs/{id}/pending_deployments` | `{environment_ids, state, comment}` → `ReviewDeployments`. 200 with the deployments it released. 422 when no job of those environments is waiting or the caller may not approve, as GitHub answers |
| `GET /actions/runs/{id}/approvals` | Each `DeploymentReviewed` of the run as `environment-approvals` |
| Run and job status | A waiting job is `waiting`, as `job_status` already renders `SecretsWait`. A run with a job in `EnvWait` and none running is `waiting` (in GHES's run `status` enum) |

The routes stay off until the edge's `FORMATS_ENABLED` holds both new formats, so no GHES response changes before that.

### Deployments (piece 2)

SHARED's oracle lists `gh api` deployments, and GitHub creates one deployment object per job that references an environment.
- **Rows.** Metadata-tier `deployment` and `deployment_status` rows on the repository chain, with `IssueOp::CreateDeployment` and `CreateDeploymentStatus`, serving the 4 plus 3 REST routes.
- **Who writes them.** `RunOwner`, which already appends check runs for each job, appends the deployment when a gated or environment job is created. It appends statuses as the job moves: `waiting`, `queued`, `in_progress`, then `success`, `failure` or `error`, with `environment_url` from the job's `url` once known.
- **Webhooks.** The `deployment`, `deployment_status` and `deployment_review` webhooks follow from those entries through `Webhooks`. They are already in `hooks.rs`' event list, but nothing sends them yet.
- **Timing.** This is a separate piece because BF-86's pass needs only the gate. I'd build it right after piece 1.

### Left out, each recorded with a reason

- **Branch policies** (5 routes; `deployment_branch_policy` non-null). `PUT` accepts only `null` here and answers 422 otherwise, with the routes 404 until built.
- **Custom deployment protection rules** (5 routes, the `deployment_protection_rule` webhook, `POST .../deployment_protection_rule`). They need GitHub App rule integrations and are in public preview on github.com [doc]. Out, by the lead's ruling.
- Both are one row in `decisions/OPEN-QUESTIONS.md`, filed with this piece.
- **`environment.deployment: false`.** This is newer than 3.22's syntax docs. A job always gets a deployment once piece 2 lands.

## Formats and ids (the lead's ruling)

- Repository format main's newest + 1 for piece 1: 32.61 as built, since F229 took 32.60 on main (`b9392f70`); `RepoEvent::Environment` is tag 59. Actions 0x15.16. Piece 2 shares the repository format if both land together, or takes its own at merge.
- Tags at main's last position + 1; plants the next free at merge (458 now), piece 2 the one after. The lead renumbers at merge, so nothing is pre-claimed.

## Tests and proof, at $0 first

- **Native tests** (`crates/actions/tests/gates.rs`, beside the `agent-ci` and `secrets-wait` cases):
  - A gated job takes no runner and reads no environment secret while waiting.
  - A listed reviewer's approval queues it; a non-listed user, a non-member of a listed team, and a self-review under `prevent_self_review` are refused.
  - An admin bypass works, and is refused when `can_admins_bypass` is false.
  - A rejection fails the job, skips its dependents and fails the run.
  - The wait timer holds an approved job until its `EnvWait` entry plus the timer, and the alarm releases it.
  - The 30-day expiry fails it.
  - Deleting the environment fails the jobs waiting on it.
  - A run naming a missing environment creates it with no rules.
  - A rule changed after creation does not move a waiting run.
  - Committed 0x15.15 history replays unchanged through the new `decide` (`AGENTS.md`, a new refusal runs on committed history).
- **REST bodies.** Each route's reply is validated against `ghes-3.22.json` with `crates/api/gh/validate.py`.
- **The runner.** An unmodified `actions/runner` 2.338.2 through `tests/m4/wp3/run-host.sh`: the gated job is not offered until approval, then runs and reads its environment secret.
- **A local bed on the real builds.** The edge and sites in local workerd with a runner. It sets up an environment with a required reviewer through `PUT /environments`, pushes a workflow, and checks:
  - the job reads `waiting`, and `pending_deployments` lists it;
  - the non-reviewer's `POST` gets 422;
  - the reviewer's `POST` releases it, and the run succeeds;
  - a second run is rejected and fails.
- **Before merge.** `edgeboot` (both modes) and the plants.
- **Hosted, only with your GO.** BF-86's deployment cell as one row on an existing test install with a runner, which I'd cost as a plan before running anything.

## Built: piece 1 at $0 (2026-12-05, branch `m7-deployments`)

What the design above says, with these changes: 32.61 (F229 took 32.60), `can_admins_bypass` not rendered (GHES 3.22's `environment` has no such field), and the run-created environment row deferred to piece 2. Recorded in `decisions/DECISIONS.md`, "`env-gates`", and `decisions/OPEN-QUESTIONS.md`, F257.

- **Native** [measured]: `cargo test -p graftyard-git` (47 binaries; the fold corpus's 63 new 32.61 rows and the wire tags' new rows added, none moved), `-p graftyard-actions`, `-p graftyard-api`, `-p graftyard-wire`; clippy on the workspace and wasm32 site and edge.
- **Plants**: `tests/m0carried/plant458.py` catches 5 of 5 (via ignored, self-review ignored, a job gated at its needs queued, its timer not from its own wait, a delete that reaches another repository). Plants 249, 252 and 286, re-anchored on the new formats list and job-status arm, catch 4 of 4.
- **REST bodies**: `crates/api/tests/environments.rs`'s 8 replies and envbed's 7 validate against `ghes-3.22.json` with `crates/api/gh/validate.py`, 0 failed. A required field removed fails it.
- **A local bed on the real builds** (`bash tests/envbed/run.sh`: three site scripts and one edge of the site's and edge's own test-faults builds in local workerd, the sites with `GRAFTYARD_ENVIRONMENTS=1`): 22 of 22 checks pass. A writer's `PUT` is 404 and a branch policy 422; the pushed run and its job read `waiting`; `pending_deployments` says the team's reviewer may approve and a writer may not; the writer's approval and the admin's bypass (`can_admins_bypass: false`) are 422 and the job still waits; the team reviewer's approval is 200 and the job is `queued`; `approvals` lists it; a rejection fails the job and the run; a delete fails the waiting job and the environment is 404. No wasm trap.
- **An unmodified `actions/runner` 2.338.2** (`HOST_GATE=production:100:90 bash tests/m4/wp3/run-host.sh <runner> deploy.yml <out>`; `runsvc_host` creates the run gated as `CreateRunGated` and commits the reviewer's `ReviewDeployments` 90 s in): the runner's session opened at 31 s, its first long poll answered empty at 81 s, the approval committed at 90.3 s, and the next poll carried the job at 90.5 s; `deploying to production` is in the step log and the job completed `Success`. The host exits 1 if a runner is matched before the approval [measured, local].
- **Hosted**: passed on graft-m4a, below.

## BF-86's deployment clause hosted on graft-m4a (2026-12-05, 16:45 to 16:58Z, $0.07)

The lead's GO, with a stop of $2 from the row's start, after WP3's fh9 tore down. Built from main `a29b3c48` (the
`m7-deployments` merge `6ad00606` plus test-only changes): the site with `worker-build --release --features
test-faults`, the edge by `deploy-edge.mjs --test-faults`, and the web build unchanged since `5385102c`. The script is
`tests/envbed/m4a.sh`. It ran as one `chain` under an orb service, and the raw logs are in `tests/m7/raw/bf86-m4a/`.
The release view's `current` was null before the site day and after teardown, at 674 entries.

The two rules after the 12-05 outage:
- **Self-teardown.** Any non-zero exit of `chain` runs `down`: edge-back if the edge day started and edge-back hasn't passed, then the same for site-back, then the shard sweep. Each part runs whatever the part before answered. A step that runs past its time limit counts as a failure, and so does a signal.
- **Spend.** The chain reads graft-m4a's prefix spend before each step and every 2 minutes during one. A read at or over the stop kills the step, and so does a read that fails five times.

Both were proved at $0 first with `DRILL=1` (`tests/envbed/m4a.sh`), in 7 cases:
- A clean run.
- A failure in the site day, in the drive, in site-back, or in teardown.
- A spend over the stop.
- An edge day that hangs past its time limit.

Each failure ran exactly the backs it needed, then teardown.

| Step | When | Read-back |
| --- | --- | --- |
| `state` | 16:45Z | Sites `040f4836` / `16678fad` / `de139973`, edge `5a1de79d` (59 formats), ops `ac4cd9a5`, crons `[]` |
| `site` | 16:45 to 16:46Z | `fork-row.sh site` with `--insights`. Every live flag and the live shard image `7efb8455` kept; `GRAFTYARD_PUSH_TRIGGER=1` and `GRAFTYARD_ENVIRONMENTS=1` added. Sites a `459ac20d`, b `2d34c02d`, c `3adb6e84`; `readers.py` recorded `a29b3c48` |
| `edge` | 16:47 to 16:51Z | `readers.py check` ok for 32.61 and 21.16 on every site. Edge `db3ed33c`, 59 → 61 formats; the plain-text diff is `FORMATS_ENABLED` alone; `edgever` exit 0 |
| `drive` | 16:51 to 16:54Z | `tests/envbed/drive.mjs` against the workers.dev edge, with logins `m7d*h1`: **24 of 24 PASS**. Details are below |
| `edge-back` | 16:55Z | Edge `9e0ce7d4`, 59 formats, and every plain binding equal to the row's before |
| `site-back` | 16:56 to 16:57Z | Sites a `4acec6ac`, b `65c77ad2`, c `7f809ced`. Site a's `GRAFTYARD_*` flags equal the row's before |
| `teardown` | 16:57Z | 3 shard containers of `m7dh1/app`'s network torn down (200); the sweep found none running. Afterwards the three applications read 0 active and 0 starting |
| `cost` | 16:58Z | **$0.07** on the graft-m4a prefix from 16:44:58Z |

The drive's checks:
- **Access.** A writer's environment `PUT` is 404, and a branch policy is 422. The admin's `PUT` is 200, with a `required_reviewers` rule that names the team.
- **The runner.** An unmodified actions/runner 2.338.2, registered for the repository before the first push, listened for 63 s and was not offered the waiting job. The job stayed `waiting`.
- **Who may approve.** `pending_deployments` says the team's reviewer may approve and the writer may not. The writer's approval and the admin's bypass (bypass off) are 422, and the job still waits.
- **The approval.** The reviewer's approval is 200. The runner then took the job (`Running job: deploy` at 16:54:06Z) and it completed `success` 15 s after the approval. `approvals` lists the approval.
- **A rejection** fails the second run.
- **A delete** of the environment fails the third run's waiting job, and the environment then answers 404.
- **Schema.** The 7 environment and review replies validate against `ghes-3.22.json` (`validate.py`, 0 failed).
