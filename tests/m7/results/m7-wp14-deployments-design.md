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

SHARED's oracle lists `gh api` deployments, and GitHub creates one deployment object per job that references an environment. Piece 1 built the gate alone, since BF-86's pass needs only that. Piece 2's design, for the lead's review before code, is in "Piece 2: deployment rows and run-created environments" below.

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

## Piece 2: deployment rows and run-created environments (design for review, 2026-12-05)

From main `e3312a5e` (rebased onto `b1d32ba2`), branch `m7-deployments-2`. Nothing is built yet. Per the lead's rule, this design comes to the
lead before code because it needs a new repository format, a new event tag, and new refusals.

The scope, from the lead's message of 2026-12-05:
- GHES 3.22's deployments and deployment statuses for a job's environment.
- Creating a missing environment's row when a run names it.

The `deployment` and `deployment_status` webhooks come with the rows. Branch policies and custom protection rules stay
out, as in piece 1.

### What GHES 3.22 does [doc]

- **Deployment per job.** A job that references an environment creates one deployment for that environment. As the job
  moves, it creates deployment statuses whose `environment` is the environment's name, whose `environment_url` is the
  job's `environment.url` when set, and whose `state` is the job's status [doc: "Managing environments for deployment",
  "How environments relate to deployments"].
  - The status states are `error`, `failure`, `inactive`, `pending`, `success`, `queued` and `in_progress`
    (`deployment-status.state`). GraphQL's `DeploymentStatusState` adds `WAITING`.
  - `deployment: false` opts out of the deployment, but it is newer than 3.22's workflow syntax (left out in piece 1).
- **Run-created environments.** "Running a workflow that references an environment that does not exist will create an
  environment with the referenced name … the newly created environment will not have any protection rules or secrets
  configured. Anyone that can edit workflows in the repository can create environments via a workflow file" (same page).
- **REST routes, 7 in all:**
  - `GET` and `POST /repos/{o}/{r}/deployments`, `GET` and `DELETE /deployments/{id}`.
  - `GET` and `POST /deployments/{id}/statuses`, `GET /deployments/{id}/statuses/{status_id}`.
  - Reads need pull access, and `POST` and `DELETE` need push access.
  - A classic token needs `repo` or `repo_deployment` for each write. An App needs `deployments`.
  - `DELETE` removes the repository's only deployment whatever its state. Otherwise it removes only an inactive one,
    and answers 422 for an active one.
  - A status `POST` with `auto_inactive` (default true) adds an `inactive` status to each earlier deployment of the
    same environment whose last state is `success`, when that environment is non-production and non-transient.
    `environment_url` and `log_url` default to `""`, and setting `log_url` also sets `target_url`.
  - `POST /deployments` takes `ref` (required), `task` (default `deploy`), `auto_merge` (default true),
    `required_contexts`, `payload`, `environment` (default `production`), `description`, `transient_environment` and
    `production_environment` (default true only for `production`).
  - That `POST` answers 201, or 202 after an auto-merge, 409 on a merge conflict or a failed required context, and 422.
- **Webhooks.** `deployment.created` carries `deployment`, `workflow` and `workflow_run` (both nullable), `repository`
  and `sender`. `deployment_status.created` carries `deployment_status` and `deployment`. They are in `hooks.rs`'s event
  list, but nothing sends them.

### Shape

**Rows**, all metadata tier on the repository chain, pruned like nothing today (see "Retention" below):

```rust
pub struct DeploymentRecord {
    pub id: DeploymentId,                  // the metadata tier's next id
    pub sha: ObjectId, pub r#ref: Box<str>, pub task: Box<str>,
    pub environment: EnvName, pub original_environment: EnvName,
    pub description: Option<Box<str>>, pub payload: Box<str>,      // JSON text, as GitHub stores it
    pub transient: bool, pub production: bool,
    pub creator: Creator,                  // User(AccountId) | App(AppId): an Actions job's is ACTIONS_APP
    pub run: Option<(RunId, JobId)>,       // set for a job's deployment: its `workflow_run` and the dedupe key
    pub created: Timestamp, pub updated: Timestamp,
}
pub struct DeploymentStatusRecord {
    pub id: DeploymentStatusId, pub deployment: DeploymentId,
    pub state: DeploymentState,            // the 7 REST states plus Waiting (GraphQL's; REST renders it `waiting`)
    pub environment: EnvName, pub environment_url: Box<str>, pub log_url: Box<str>,
    pub description: Box<str>, pub creator: Creator, pub created: Timestamp,
}
```

- **Tables.**
  - `deployment`, keyed by id.
  - `deployment_status`, keyed by `(deployment, status id)`, so each deployment's statuses read newest first with one
    prefix scan.
  - `deployment_job`, keyed by job id, with the deployment's id. A replayed `RunOwner` round finds a job's deployment
    there and writes nothing twice.
- **One event: `RepoEvent::Deployment(DeploymentEvent)`.** Its tag is main's last plus 1 at merge (60 on `b1d32ba2`), and its
  variants are `Created(DeploymentRecord)`, `Status(DeploymentStatusRecord)` and `Deleted { id }`. A status also
  updates its deployment's `updated`.

**Commands.**

- **`IssueOp::CreateDeployment { .. }`**, the REST `POST`.
  - Needs push. An App needs `deployments: write`. An agent is refused, as the other repository-settings writes are.
  - `ref` must resolve: a branch, a tag, or a full SHA the repository holds. Otherwise it answers 422 "No ref found
    for: X" [inference: the message; 3.22's description gives none].
  - At most 1,000 statuses per deployment and 64 KiB of payload [guess: 3.22 documents neither].
- **`auto_merge`: not built.** The edge treats `auto_merge` as false. It never merges, and so never answers 202 or a
  409 merge conflict. A refusal here would break clients that leave the default, and GitHub's default merge creates a
  commit on the topic branch, which is a push this command can't make in band. Recorded as a new F row. Flip: a
  client measured to rely on the merge.
- **`required_contexts`.** Each named context must have a `success` commit status or a successful check run on the
  SHA, or the edge answers 409 "Conflict: Commit status checks failed for X" (the 409 is documented, the
  message an inference). An absent `required_contexts` means
  every unique context on the SHA, as GitHub documents, and `[]` skips the check. **This is one of the new refusals.**
  It reads only the repository's own fold, no dep (the lead's condition (a)), in `deployments::failed_contexts`:
  - the metadata `status` rows, keyed `(sha, -id)`, so the first row per context is its latest status;
  - the metadata `check_run` rows, keyed `(sha, run)`, newest run id first, the first per name its latest; a context
    with a status row takes the status. A run passes when it is completed with `success`, `neutral` or `skipped`.
- **`IssueOp::CreateDeploymentStatus { deployment, state, .. }`.** Needs push. It refuses an unknown deployment (404),
  a state `waiting` (GitHub's REST enum does not list it), and a description over 140 characters (422).
  `auto_inactive` adds the `inactive` statuses GitHub adds, in the same entry. `environment` defaults to the previous
  status's environment, then the deployment's.
- **`IssueOp::DeleteDeployment { id }`.** Needs push. It refuses an active deployment while the repository holds more
  than one deployment, with 422, as 3.22's description states the rule repository-wide [doc]. "Active" means its last
  status is not `inactive`, `failure` or `error`, since GitHub marks one inactive by "adding any non-successful
  deployment status" [doc]. It also deletes the deployment's statuses and its `deployment_job` row. **This is the
  other new refusal.**
- **`RunChecksCmd` gains `deployments: Vec<JobDeployment>`**, `RunOwner`'s half, skipped from the bytes when empty, as
  `jobs` is. Each entry is one environment job's step: `{ job, run, attempt, env, url: Option<Box<str>>, sha, ref,
  state, at }`. `decide`, for each entry:
  - **The environment row.** With the job's first deployment, and only then (so a later status of a job whose
    environment an admin deleted does not bring it back; envbed found this), when the repository has no
    `environment` row named `env`, it writes one with
    `EnvironmentRules::default()` (no rules, admins may bypass), as GHES creates it. It does this only when
    `environments(core)` holds fewer than `ENVIRONMENTS_MAX`; past the limit the job still gets its deployment, and the
    row is skipped. This is the run-created environment. It writes `RepoEvent::Environment`, the piece-1 event, with
    `actor: None`. Its id comes from the core tier's next id, and the deployment's and statuses' from the metadata
    tier's. `RunChecksCmd::decide` cannot fail today, so it gains a `NeedIdBlock` refusal for an empty cursor, taken
    only when `deployments` is non-empty; `Repo::needs_block` then leases and resends it, as for issue commands. A
    committed `RunChecks` entry has no `deployments`, so this refusal never meets one.
  - **The deployment.** When `deployment_job` has no row for the job, it writes `Deployment::Created`, with creator
    `App(ACTIONS_APP)`, task `deploy`, payload `{}`, and `production: env == "production"` [inference: GitHub's
    default for an API create; it documents none for Actions]. It then writes the status for `state`.
  - **The status.** When the job's last status is at or past `state` in the order waiting < queued < in_progress <
    terminal, it writes nothing. This makes a replay, or a late round, commit nothing twice and never move a
    deployment back, as `workflow_job`'s rule does. A terminal state is `success`, `failure` or `error`.
  - **`auto_inactive`.** A job's terminal `success` status in a non-production environment sets the earlier successful
    deployments of that environment `inactive`. GitHub does this for Actions deployments [unverified]; the default
    `auto_inactive: true` suggests it.
- **`RunOwner`'s half** (`crates/actions/src/run_owner.rs`). Beside `steps`, a new pure `deployments(fold, entries)`
  reads each job with `spec.environment` from the same entries, and maps job states to deployment states:

  | Job event or state | Deployment status |
  | --- | --- |
  | Created, or `NeedsMet`, into `EnvWait` | `waiting` |
  | Into `Queued` (created, `NeedsMet`, `EnvApproved`, `TimerDone`) | `queued` |
  | `Acquired` | `in_progress` |
  | `Completed(Success)` | `success` |
  | `Completed(Failure \| TimedOut)`, including a rejection, the 30-day expiry and `EnvDeleted` | `failure` |
  | `Completed(Cancelled \| StartupFailure)` | `error` |
  | `Completed(Skipped)` (a dependency failed) | no deployment, as GitHub creates none for a skipped job [inference] |

  - **`url`: not carried (changed while building).** A job's deployment statuses render `environment_url: ""`.
    `JobSpec` was to gain `env_url`, serde-skipped when absent, but `ActionsEvent` is stored with postcard, and a
    postcard test showed that a trailing `skip_serializing_if` field fails to decode when it is absent: the bytes would
    not have stayed unchanged. So `JobSpec` keeps its 0x15.16 bytes and the URL waits for an Actions format of its
    own. Recorded as part of F328's row.
  - **The site gate.** Deployments go only where a site day set `GRAFTYARD_DEPLOYMENTS=1` beside
    `GRAFTYARD_ENVIRONMENTS` (`workers/site/src/actions.rs`, `deployments`), because the site cannot read the edge's
    `FORMATS_ENABLED`; the day that sets it comes after the one that enabled 32.63.
- **Webhooks** (`crates/git/src/hooks.rs`, `crates/api/src/webhooks.rs`).
  - `Deployment::Created` sends `deployment.created`, with `workflow` and `workflow_run` null, which the 3.22 schema
    allows: the `Webhooks` consumer does not read the run (F328).
  - `Deployment::Status` sends `deployment_status.created`.
  - `SUBSCRIPTIONS` gains both. `app_permission` maps both to `deployments`.
  - `deployment_review` (`approved` and `rejected`) is not in this piece. Its entry is on the Actions shard, which the
    `Webhooks` consumer doesn't read. It would need `RunOwner` to carry each `DeploymentReviewed` to the repository as
    one more `RunChecksCmd` field, and it can follow on its own.

### REST (the edge, GHES 3.22's bodies, `crates/api/src/deployments.rs`)

- **The 7 routes**, with bodies `deployment` and `deployment-status`.
  - Node ids `DE` (Deployment) and `DES` (DeploymentStatus), repository-scoped in `crates/wire/src/ids.rs`.
  - `creator` is `simple_user` of the user, or of the App's bot account (`github-actions[bot]` for `ACTIONS_APP`).
    `performed_via_github_app` is null (F328).
  - `statuses_url`, `repository_url`, `deployment_url`, `url`: the install's API base.
  - `log_url` and `target_url` both render the stored `log_url`, as GitHub ties them.
- **`GET /deployments`** filters by `sha`, `ref`, `task` and `environment`. It lists newest first, paged by
  `per_page`/`page` with a `Link` header. It scans the `deployment` table newest id first, since ids rise with time
  within a tier [inference: the metadata cursor only moves forward].
- **Classic scopes.** `usertok::classic_need` gains `repo_deployment` or `repo` for writes to `deployments`.
  `public_repo` doesn't cover them; GitHub lists only those two.
- **Off until enabled.** The routes stay 404 until the edge's `FORMATS_ENABLED` holds 32.63, as piece 1's waited for
  32.61, so no GHES response changes before then.

### Retention

GitHub keeps deployments and statuses indefinitely. They are not check rows, so the metadata tier's time-based prune
(`check_retention_days`) skips the three new tables. The limits are per repository: at most 100,000 deployments
[guess], past which `CreateDeployment` and a new job deployment are refused, with 422 for REST and nothing written for
a job. Recorded in F328's row with the other guesses.

### Formats and ids (proposed; the lead decides)

- **Repository format 32.63**: the three commands, the `RunChecksCmd` with `deployments`, and the event. It is the
  next free one, and nothing older carries them, so every committed entry keeps its bytes.
- **`RepoEvent::Deployment`**: tag main's last plus 1 at merge, 60 on `b1d32ba2`; F324 took 32.62 and added no tag.
- **Actions**: none. `RunOwner` reads the shard's fold and entries as they are, and `JobSpec.env_url` is serde-skipped
  when absent, so the 0x15.16 bytes don't change.
- **F328**: the open question for this piece. It records what isn't built (`auto_merge`, expression `environment.url`,
  `deployment_review` webhooks, `deployment: false`), the guessed limits, and the run-created row's GHES-unverified
  details. The flip for each is a client or a measurement.
- **Plant 461**: mutants for the new refusals and the order rule:
  - a status that moves a deployment back;
  - an active deployment deleted while another exists;
  - a missing required context taken;
  - a job deployed twice on a replay;
  - a run-created environment that overwrites an existing row's rules.

### Refusals on committed history (`AGENTS.md`)

The required-context and delete refusals are in new commands of a new format, and `RunChecksCmd`'s `NeedIdBlock`
needs a non-empty `deployments`. No committed entry carries either, so replaying committed history can't meet them:
`RunChecksCmd`'s new field is empty in every committed entry, and its `decide` on those entries is unchanged: its
bytes and format (32.21 or 32.24) are the same, and `RunOwner`'s request key for a round without deployments keeps its
old canon bytes. `deployments.rs`'s `only_a_run_checks_command_with_deployments_can_need_an_id_block` commits one with
no id left, and `gates.rs`'s existing rounds, which carry none, decide as before. No activation point is needed.

### Tests and proof, at $0

- **Native (`crates/git/tests/deployments.rs`):**
  - The three commands' permissions: read refused, push allowed, and an agent refused.
  - `ref` resolution.
  - `required_contexts`: the absent, empty, failed and passing cases.
  - `auto_inactive`.
  - The delete rule, for the only deployment and for an active one among many.
  - A `RunChecksCmd` replay writes nothing.
  - Statuses never move back.
  - A missing environment is created once, with no rules, and an existing one is left unchanged.
  - The run-created row at `ENVIRONMENTS_MAX` is skipped while the deployment is still written.
- **`run_owner` unit tests:** the job-to-deployment table above, from built entries, including a job queued and taken
  between two rounds, which gets all three statuses.
- **Goldens:** `fold_corpus` and `wire_tags` regenerated with `GRAFTYARD_PIN=1`, with no existing row moved.
- **REST bodies:** every route's reply, and both webhook payloads, checked by `validate.py` against `ghes-3.22.json`.
- **envbed grows a deployments half** (local workerd, the site's and edge's own test-faults builds):
  - A job naming `staging`, which doesn't exist, creates its row. `GET /environments` then lists it with no rules.
  - The approved `production` job of piece 1 gets one deployment with statuses `waiting`, `queued`, `in_progress`
    and `success` (with a real runner, as on graft-m4a), and the rejected run's deployment ends `failure`.
  - `gh api repos/{o}/{r}/deployments` and `.../statuses` read them (SHARED's oracle, through `gh` itself).
  - A REST `POST /deployments` with a failing required context answers 409, and with `[]` answers 201.
  - Deleting the active deployment among several answers 422.
  - A hook gets `deployment` and `deployment_status` deliveries.
- **Plant 461** catches every mutant. `edgeboot` runs in both modes, and `check_plants` and the doc checks pass.
- **Hosted:** none until you've seen the code, as you said.

### Decisions for the lead

1. **The formats and ids above.** I propose repository format 32.63 with event tag 60 at merge, and no Actions format.
2. **The two new refusals.** `required_contexts` answers 409, and deleting an active deployment answers 422, both as
   GHES documents them.
3. **`auto_merge` is not built.** It is treated as false, and recorded in F328.
4. **`deployment_review` webhooks** are left to a follow-on piece, since they need the Actions-shard-to-repository
   carry.

## Built: piece 2 at $0 (2026-12-06, branch `m7-deployments-2`)

What the design above says, with the lead's rulings of 2026-12-05 (32.63, tag 60, F328, plant 461; refusals with no
activation point; conditions (a) and (b)), and these changes: `JobSpec.env_url` is not added, so a job's statuses
render `environment_url: ""` (postcard does not decode a missing trailing field, so 0x15.16's bytes could not have
stayed unchanged); `deployment.created` sends `workflow` and `workflow_run` null; `performed_via_github_app` is null;
and the site sends a job's deployments only under `GRAFTYARD_DEPLOYMENTS=1`. Recorded in `decisions/DECISIONS.md`,
"`deployments`", and `decisions/OPEN-QUESTIONS.md`, F328.

**`auto_merge` (F328 (1)).** GHES defaults `auto_merge` to true and merges the default branch into the ref before it
creates the deployment, answering 409 on a conflict and 202 while it merges. Graftyard ignores it: a client that
leaves the default and relies on that merge gets 201 and a deployment of the ref as it stands.

- **Native** [measured]: `cargo test -p graftyard-git -p graftyard-actions -p graftyard-api -p graftyard-wire`, 1,107
  passed and 0 failed on main `a5c29743` (1,098 on `b1d32ba2`), with `crates/git/tests/deployments.rs` (6 cases), `crates/api/tests/deployments.rs`, the
  webhook seed's two new payloads, and the agent gate's deployment entry. The fold corpus's 66 new 32.63 rows and the
  wire tags' 16 new rows are added, none moved. Clippy on the workspace and wasm32 site and edge.
- **Condition (b)** [measured]: `crates/actions/tests/gates.rs`,
  `a_gated_jobs_deployment_is_written_once_after_the_lease_loop_resends_its_round`. The repository group holds no id
  block, so the first round's `RunChecksCmd` is refused `NeedIdBlock`; the bed's lease loop records one block and
  re-sends under the same request id; the job ends with exactly one `production` deployment reading waiting, queued,
  in_progress, success, the run-created environment exists, and one block was leased. The rejected run's job reads
  waiting, failure.
- **No change without deployments** [measured]: `only_a_run_checks_command_with_deployments_can_need_an_id_block`
  commits a `RunChecksCmd` without deployments on a chain with no metadata id, at 32.21 with no `deployments` key in
  its bytes, and refuses one with them. Every existing `gates.rs` round still passes on the unchanged request keys.
- **Plants**: `tests/m0carried/plant461.py` catches 6 of 6 (a status moving back, an active delete among others, a
  failing required context accepted, a job deployed again on a replay, a run-created environment overwriting an
  existing one's rules, a later status re-creating an environment an admin deleted).
- **REST bodies**: `crates/api/tests/deployments.rs`'s 10 replies and the `deployment.created` and
  `deployment_status.created` payloads validate against `ghes-3.22.json` with `crates/api/gh/validate.py`, 0 failed.
- **edgeboot**: `bash tests/edgeboot/run.sh` and `PRODUCT=1 bash tests/edgeboot/run.sh` both PASS, 0 wasm traps.
- **A local bed on the real builds, with an unmodified runner and `gh`** (`B=<dir> REPLIES=<dir> GH=1
  RUNNER=<actions-runner 2.338.2> JIT=<jitconfig> bash tests/envbed/run.sh`; three site scripts and one edge of the
  site's and edge's own test-faults builds in local workerd, the edge with 32.63 and the sites with
  `GRAFTYARD_DEPLOYMENTS=1`): 41 of 41 checks pass, no wasm trap. Piece 1's 22 still pass, now with the runner taking
  the approved job to `success` in 6 s. Then:
  - each run's job has exactly one `production` deployment by `github-actions[bot]`: the approved one reads waiting,
    queued, in_progress, success; the rejected one and the one whose environment was deleted read waiting, failure;
  - the deleted environment stays 404 after its job's failure status;
  - a push whose job names `staging`, which did not exist, creates it with no rules and a queued deployment at the
    pushed commit;
  - REST: a failing required context is 409 "Conflict: Commit status checks failed for main."; `[]` is 201 with the
    object payload; a reader's create is 403; an unknown ref is 422; a status is 201 and reads back; deleting the
    active deployment among others is 422; an inactive one deletes with 204 and then reads 404;
  - a hook gets `deployment.created` and `deployment_status.created`;
  - `gh api repos/{o}/{r}/deployments` and `.../statuses`, through a local HTTPS name and CA, list the same ids and
    states as the REST reads.

  envbed's 16 replies, including every deployment route's, validate against `ghes-3.22.json`, 0 failed. The first run
  found a bug: a job's failure status re-created `production` after an admin deleted it, because the run-created row
  was written on any step. It is now written only with the job's first deployment, with a native test and plant 461's
  sixth mutant. The bed needed three harness changes to run a real runner locally: an HTTPS front on the bed's host
  name with a local CA, the run service's key with its public half on the edge (`RUN_KEY_HEX`, migbed's default
  unchanged), and `GRAFTYARD_HOST` on the sites so the runner's token audience matches; 0x15.5 and 0x12.14 are left off
  so `acquirejob` mints no `GITHUB_TOKEN`, which needs graft-ops.
- **Hosted**: none, until the lead's GO; the plan is "Piece 2 hosted plan" below.

## Piece 2 hosted plan (graft-m4a, for the lead's GO; 2026-12-06)

Status: **plan only, nothing booked; no hosted row without the lead's GO.** graft-m4a is B0-02's SAML row's first (once
Ben approves the Okta org, `m7-wp14-saml-row-plan.md`); this row follows it. Piece 2 is on main (`4beaa863`). The
row is piece 1's row (above) with one more site day and more checks, run by the same script: `PIECE=2 bash
tests/envbed/m4a.sh chain`. Logs go to `tests/m7/raw/bf86-m4a-p2/`, and the logins are `m7d*h2` from id base 7870000,
so nothing collides with piece 1's `h1` rows.

### The days, in order

| Step | What | Limit |
| --- | --- | --- |
| `state` | Every script's version, the edge's format count, site a's flags and crons, the spend | 600 s |
| `site` | Site day from TREE (main `4beaa863` or later, test-faults) through `fork-row.sh site`: every live flag, `--insights` and the live shard image kept; `GRAFTYARD_PUSH_TRIGGER=1` and `GRAFTYARD_ENVIRONMENTS=1` added. `readers.py record` writes TREE for all three sites | 1,500 s |
| `edge` | `readers.py check m4a 32.61,21.16,32.63` (each site's build reads each format, else the step refuses, exit 3), then the edge from TREE with the live `FORMATS_ENABLED` plus those three; every other plain var kept; `edgever` | 2,400 s |
| `site2` | Site day from TREE again, **adding `GRAFTYARD_DEPLOYMENTS=1`** with every flag `site` set kept. Refuses unless site a's `GRAFTYARD_ENVIRONMENTS=1` is live. This is the lead's order: the flag ships only on the site day after the one that enables 32.63 | 1,500 s |
| `drive` | `drive.mjs` against the workers.dev edge with one unmodified actions/runner 2.338.2 and `GH=1`; then `validate.py` on every kept reply. Either failing fails the step | 1,800 s |
| `edge-back` | The edge with `formats.before`; every plain binding read back equal to the row's before | 2,400 s |
| `site-back` | Site day without `GRAFTYARD_PUSH_TRIGGER`, `GRAFTYARD_ENVIRONMENTS` and `GRAFTYARD_DEPLOYMENTS`; site a's flags read back equal to the row's before | 1,500 s |
| `teardown` | The runner stopped if it still runs; every shard container stopped (`teardown.py --sweep --shardkill`), failing while one runs | 600 s |
| `cost` | graft-m4a's prefix since `site` | 600 s |

Why a separate `site2` instead of adding the flag on `site`: with the flag on and 32.63 not yet enabled, `RunOwner`
would send `RunChecksCmd`s carrying deployments that the leader refuses until the edge day. That breaks nothing,
because the members read 32.63 from `site` on, but it is the order the lead ruled. Piece 1's three backs stay as
they were.

**Forward-only state, accepted as piece 1's.** The sites go back to TREE's build with the flags off, not to the
build before the row. The chains of `m7dh2/app` then hold 32.63 entries (deployments, statuses, the run-created
`staging`), and a member of an earlier build could not replay them (`design/DESIGN.md`, Shape, `cannot_follow`).
Main reads every earlier format, so TREE stays. The edge goes back to its exact before, so the 7 routes fall through
to their earlier replies once the row ends. The repository is left in place, as `m7dh1/app` was.

### What the drive checks (43 checks; the local bed passes all 43)

- **Piece 1's 22 again,** on the new formats: environment access, the waiting job, who may approve, the approval
  and the runner taking the job, a rejection, and a delete.
- **An environment job's deployment through the real runner.** Run 1's job has exactly one `production` deployment
  by `github-actions[bot]`, reading waiting, queued, in_progress, success. The rejected run's and the deleted
  environment's deployments read waiting, failure. The deleted environment stays 404 after its job's failure status.
  A job naming `staging`, which does not exist, creates it with no rules and a queued deployment at the pushed commit.
- **All 7 routes:**
  - `POST /deployments`:
    - a failing required context is **409** "Conflict: Commit status checks failed for main.";
    - `required_contexts: []` is 201 with the object payload;
    - a reader's create is 403 or 404;
    - an unknown ref is 422.
  - `GET /deployments` with `?sha=` and `?environment=`.
  - `GET /deployments/{id}` is 200, and 404 after a delete.
  - `POST` and `GET .../statuses`, and `GET .../statuses/{id}`.
  - `DELETE /deployments/{id}`: the active one among others is 422; an inactive one is 204.
- **Both webhooks.** A repository hook on `deployment` and `deployment_status` gets `deployment.created` and
  `deployment_status.created`. Each delivery's payload, read back through
  `GET /hooks/{id}/deliveries/{delivery_id}`, is kept as a `.webhook.json`. The hook URL is the edge's own
  `/envbed-hook`, so a delivery's result does not matter, only that it was recorded and rendered.
- **`gh api`** (gh 2.x, `GH_HOST` set to the workers.dev host) lists the same deployment ids and statuses as REST.
- **`validate.py`** checks every kept reply against `ghes-3.22.json`. The local bed keeps 17 REST replies and 4
  webhook payloads, and 0 fail.

### Stops and teardown

- **Spend stop $2.00** from `site`'s start. The chain reads graft-m4a's prefix spend before each step and every 2
  minutes during one. A read at or over the stop kills the step, and so does a read that fails five times. Piece 1's
  row cost $0.07 for the same shape with one site day fewer, so this one should cost **about $0.10**. A site day is
  pennies of build and deploy, and the containers run only during the drive.
- **Self-teardown on any exit.** Any non-zero exit of `chain` runs `down`: a step's failure, a step past its time
  limit, the stop, a refused `readers.py`, or a signal. `down` runs edge-back if the edge day started and edge-back
  has not passed, then site-back if a site day started (`site` or `site2`), then teardown. Each part runs whatever the
  part before answered. A chain started again after one that never ended runs `down` only.
- **Proved at $0** with `PIECE=2 DRILL=1` in 6 cases (2026-12-06):
  - a clean run;
  - a failure in `site2`, in `drive` and in `site-back`;
  - a spend over the stop before the first step;
  - `site2` hanging past its time limit.

  Each case ran exactly the backs it needed, then teardown. A failure in `site-back` ran it once more in `down`,
  then teardown. Piece 1's `DRILL=1` drive failure still runs edge-back, site-back and teardown.

### What the row needs before it starts

- **The GO, and m4a after the SAML row.** The SAML row leaves the sites forward on main (its plan, "Which
  install"), which this row's `site` day replaces with TREE anyway.
- **TREE:** a worktree at main `4beaa863` or later. **BUILD_LOG:** its site build (`worker-build --release
  --features test-faults`), ending "build exit 0". **WEB:** the web build's client directory.
- **RUNNER:** an unpacked actions/runner 2.338.2. **JIT:** `jitconfig` built from TREE.
- **`/tmp/ghes`:** `ghes-3.22.json`, `schema.docs-enterprise.graphql` and dotcom's `api.github.com.json` (validate.py's
  pinned inputs).
- **Not needed:** graft-ops' `GITHUB_TOKEN` minting. `FORMATS_ENABLED` keeps whatever 0x15.5 and 0x12.14 state the live
  edge has, and the workflow only echoes.

### Pass and fail

The row passes when `chain` exits 0. That means:
- all 43 drive checks pass;
- `validate.py` reports 0 failed;
- edge-back and site-back read back equal to the row's before;
- teardown's sweep finds no container running;
- the cost is under $2.

Any other outcome is a fail, and it is recorded with its logs. A drive failure that the local bed did not show goes to
`decisions/OPEN-QUESTIONS.md` under F328 before any rerun.

## Piece 2 hosted on graft-m4a (2026-12-07, 18:23 to 18:37Z, $0.06): PASS

The lead's GO of 2026-12-07, after B0-02's SAML row freed graft-m4a. The row was `PIECE=2 bash tests/envbed/m4a.sh
chain`, run as an orb service with a $2.00 stop from `site`'s start. TREE was main `658f009b`. It was built before
any step:
- the site with `worker-build --release --features test-faults` ("build exit 0");
- the web client with `VITE_MOCK_API=false npx vite build`;
- `jitconfig`;
- the GHES 3.22 descriptions at their pinned sha256.

envbed passed 43 of 43 at $0 on TREE's own site and edge builds just before the row (validate.py 17 REST and 5
webhook payloads, 0 failed). The raw logs are in `tests/m7/raw/bf86-m4a-p2/`, with the site days' logs in
`tests/am3/raw/fork-bf86m4a2-*`.

| Step | When | Read-back |
| --- | --- | --- |
| `state` | 18:23Z | Sites `6c114d70` / `c98de7aa` / `945f97b9` (the SAML row's, main `304049d2`), edge `23fcaede` (59 formats), ops `ac4cd9a5`, crons `[]`; none of the three flags set |
| `site` | 18:23 to 18:26Z | Every live flag, `--insights` and the live shard image `7efb8455` kept; `GRAFTYARD_PUSH_TRIGGER=1` and `GRAFTYARD_ENVIRONMENTS=1` added. Sites a `6b1f1056`, b `16136908`, c `90de7640`; `readers.py` recorded `658f009b` |
| `edge` | 18:26 to 18:28Z | `readers.py check` ok for 32.61, 21.16 and 32.63 on every site (32.63's reader `dbee69d8`). Edge `e7e973d9`, 59 → 62 formats; the plain-text diff is `FORMATS_ENABLED` alone; `edgever` exit 0 |
| `site2` | 18:28 to 18:29Z | `GRAFTYARD_DEPLOYMENTS=1` added, the rest kept: sites a `5b4e0bea`, b `ebfc467e`, c `f81286d7`. Site a reads `DEPLOYMENTS=1 ENVIRONMENTS=1 PUSH_TRIGGER=1` |
| `drive` | 18:29 to 18:33Z | **43 of 43 PASS**, then `validate.py`: **17 REST replies and 5 webhook payloads, 0 failed**. Details are below |
| `edge-back` | 18:34Z | Edge `16a7aea7`, 59 formats, equal to the row's before; every plain binding equal to the row's before |
| `site-back` | 18:35 to 18:36Z | Sites a `0f44332f`, b `fccd3d00`, c `937cdd5b` from `658f009b`, forward as planned. Site a's `GRAFTYARD_*` flags equal the row's before; none of the three flags is set on a, b or c (read again after the chain) |
| `teardown` | 18:36Z | The 2 shard containers of net 9175040 (`m7dh2/app`) torn down (200, 200); the sweep found none running. Read again after the chain: `graft-m4a-site-{a,b,c}-gitshard` all `{"active":0,"starting":0}` |
| `cost` | 18:36Z | **$0.06** on the graft-m4a prefix from 18:23:25Z (spend reads: $0.01 at the edge, $0.03 during the drive, $0.05 before site-back) |

The drive's piece-2 checks on Cloudflare:
- **The real runner.** An unmodified actions/runner 2.338.2 listened for 63 s and was not offered the waiting job.
  After the team reviewer's approval it ran the job (`Running job: deploy` at 18:32:25Z, `Succeeded` at 18:32:36Z;
  19 s after the approval).
- **Each job's deployment.** Run 1's job has one `production` deployment by `github-actions[bot]`, reading waiting,
  queued, in_progress, success. The rejected run's and the deleted environment's deployments read waiting, failure,
  and `production` stays 404 after the failure status. A job naming `staging` created it with no rules and a queued
  deployment at its commit.
- **The 7 routes.**
  - A failing required context is 409 "Conflict: Commit status checks failed for main."
  - `[]` is 201.
  - GET one deployment is 200.
  - A reader's create is refused, and an unknown ref is 422.
  - A status is 201, and GET one status is 200.
  - Deleting the active deployment among others is 422; an inactive one is 204, then 404.
- **Both webhooks.** The hook recorded `deployment.created` twice and `deployment_status.created` three times. All 5
  payloads, read back through the deliveries endpoint, validate.
- **`gh api`** against the workers.dev host lists the same 4 deployment ids and the `staging` statuses as REST.

**F328:** no new entry. Nothing in the row differed from the local bed, and F328's recorded gaps (`auto_merge`, job
statuses' empty `environment_url`, deployment_review webhooks) are unchanged.

**F332's hosted check: skipped, as the GO said.** The row enables neither Authz 0x12.25 nor 32.62 (the edge's
formats during the row were the live 59 plus 32.61, 21.16 and 32.63), and it creates no fork.

**State left:** the sites are on `658f009b` with the flags as before the row, and the edge is on its before formats.
`m7dh2/app`'s chains hold 32.63 entries, which main reads. Release `current` was not touched.
