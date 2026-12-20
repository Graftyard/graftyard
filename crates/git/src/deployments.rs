//! A repository's deployments and deployment statuses (`design/SHARED.md`, `rest:deployments`; `build/BUILD-PLAN.md`,
//! M7-WP14; `tests/m7/results/m7-wp14-deployments-design.md`, "Piece 2").
//!
//! - **Rows**, all metadata tier: `deployment` (newest first by `-id`), `deployment_status` (by deployment, newest
//!   first), `deployment_env` (each environment's deployments, newest first, for `auto_inactive`), `deployment_job` (a
//!   job's deployment, which a replayed `RunOwner` round finds, so it writes nothing twice) and `deployment_count`. None
//!   is pruned: GitHub keeps deployments indefinitely.
//! - **One event**, `RepoEvent::Deployment` (tag `DEPLOYMENT_TAG`): `Created`, `Status` and `Deleted`.
//! - **Commands.** `IssueOp::CreateDeployment`, `CreateDeploymentStatus` and `DeleteDeployment` (push; an App needs
//!   `deployments`; an agent is refused), and `RunChecksCmd`'s `deployments`, `RunOwner`'s half, which writes a job's
//!   deployment, its statuses in order, and a run-created environment row.
//! - **Format** (`REPO_FORMAT_DEPLOYMENTS`): the three commands, a `RunChecksCmd` with deployments, and the event. It
//!   is main's newest repository format plus one when this merges (`decisions/DECISIONS.md`, "`format-order`"). No
//!   earlier command takes it, so every earlier entry keeps its bytes.

use graftyard_fold::{Read, Rows, Val};
use graftyard_identity::sealed::EnvName;
use graftyard_raft::Format;
use graftyard_types::{AccountId, DbId, Tier, Timestamp};
use serde::{Deserialize, Serialize};
use smallvec::SmallVec;

use crate::issue_ops::{IssueErr, RepoView};
use crate::refs::{ObjectId, RefName};
use crate::repo::RepoEvent;
use crate::tiers::{get_rec, int, put_rec};

/// The three deployment commands, `RunChecksCmd`'s `deployments`, and `RepoEvent::Deployment`. Main's newest
/// repository format plus one at merge (F324 took 32.62).
pub const REPO_FORMAT_DEPLOYMENTS: Format = Format { family: 0x20, version: 63 };
/// `RepoEvent::Deployment`'s wire tag: the next after main's last when this merges.
pub const DEPLOYMENT_TAG: u8 = 60;
/// Per repository [guess: GHES 3.22 documents none]. Past it `CreateDeployment` is 422 and a job gets none.
pub const DEPLOYMENTS_MAX: u64 = 100_000;
/// Per deployment [guess].
pub const STATUSES_MAX: usize = 1_000;
/// A deployment's `payload` and `description`, in bytes [guess].
pub const PAYLOAD_MAX: usize = 64 * 1024;
/// A status's description, in characters [doc: GHES 3.22, "Create a deployment status", `description`].
pub const DESCRIPTION_MAX: usize = 140;
/// An environment name [doc: GHES 3.22, "Managing environments for deployment": up to 255 characters].
pub const ENV_NAME_MAX: usize = 255;

/// A deployment status's state: GHES 3.22's REST enum, plus GraphQL's `WAITING`, which only `RunOwner` writes.
/// Wire tags: postcard stores the variants by position. Add one only at the end.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DeploymentState {
    Error,
    Failure,
    Inactive,
    Pending,
    Success,
    Queued,
    InProgress,
    Waiting,
}

impl DeploymentState {
    pub fn name(self) -> &'static str {
        match self {
            DeploymentState::Error => "error",
            DeploymentState::Failure => "failure",
            DeploymentState::Inactive => "inactive",
            DeploymentState::Pending => "pending",
            DeploymentState::Success => "success",
            DeploymentState::Queued => "queued",
            DeploymentState::InProgress => "in_progress",
            DeploymentState::Waiting => "waiting",
        }
    }

    /// A REST `POST .../statuses` state; `waiting` is not one.
    pub fn parse(s: &str) -> Option<DeploymentState> {
        Some(match s {
            "error" => DeploymentState::Error,
            "failure" => DeploymentState::Failure,
            "inactive" => DeploymentState::Inactive,
            "pending" => DeploymentState::Pending,
            "success" => DeploymentState::Success,
            "queued" => DeploymentState::Queued,
            "in_progress" => DeploymentState::InProgress,
            _ => return None,
        })
    }

    /// A job's statuses move only forward: waiting < queued < in_progress < terminal < inactive.
    fn rank(self) -> u8 {
        match self {
            DeploymentState::Waiting => 0,
            DeploymentState::Queued | DeploymentState::Pending => 1,
            DeploymentState::InProgress => 2,
            DeploymentState::Success | DeploymentState::Failure | DeploymentState::Error => 3,
            DeploymentState::Inactive => 4,
        }
    }

    fn terminal(self) -> bool {
        self.rank() == 3
    }

    /// A deployment whose last status is this is active: GitHub marks one inactive "by adding any non-successful
    /// deployment status" [doc: GHES 3.22, "Delete a deployment"].
    fn active(self) -> bool {
        !matches!(self, DeploymentState::Inactive | DeploymentState::Failure | DeploymentState::Error)
    }
}

/// The metadata `deployment` row. `creator` is the user, or an App's bot account (`AppId::bot`), `ACTIONS_APP`'s for
/// a job's. `run` and `job` are set for a job's deployment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeploymentRecord {
    pub id: DbId,
    pub sha: ObjectId,
    pub r#ref: Box<str>,
    pub task: Box<str>,
    pub environment: EnvName,
    pub original_environment: EnvName,
    pub description: Option<Box<str>>,
    /// JSON text, as GitHub stores it.
    pub payload: Box<str>,
    pub transient: bool,
    pub production: bool,
    pub creator: AccountId,
    pub run: Option<DbId>,
    pub job: Option<DbId>,
    pub created: Timestamp,
    pub updated: Timestamp,
}

/// The metadata `deployment_status` row.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeploymentStatusRecord {
    pub id: DbId,
    pub deployment: DbId,
    pub state: DeploymentState,
    pub environment: EnvName,
    pub environment_url: Box<str>,
    /// `target_url` renders it too, as GitHub ties them.
    pub log_url: Box<str>,
    pub description: Box<str>,
    pub creator: AccountId,
    pub created: Timestamp,
}

/// Wire tags: postcard stores the variants by position. Add one only at the end.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeploymentEvent {
    Created(DeploymentRecord),
    /// Also sets its deployment's `updated`.
    Status(DeploymentStatusRecord),
    /// The deployment, its statuses, and its job row.
    Deleted {
        id: DbId,
    },
}

/// `POST /repos/{o}/{r}/deployments` as `IssueOp::CreateDeployment` carries it. `required_contexts: None` checks every
/// context on the SHA, and `Some([])` none. `production: None` is GitHub's default, true only for `production`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewDeployment {
    pub r#ref: Box<str>,
    pub task: Box<str>,
    pub environment: EnvName,
    pub description: Option<Box<str>>,
    pub payload: Box<str>,
    pub transient: bool,
    pub production: Option<bool>,
    pub required_contexts: Option<Vec<Box<str>>>,
}

/// `POST .../deployments/{id}/statuses` as `IssueOp::CreateDeploymentStatus` carries it. `environment: None` keeps the
/// previous status's environment, else the deployment's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewStatus {
    pub deployment: DbId,
    pub state: DeploymentState,
    pub log_url: Box<str>,
    pub environment_url: Box<str>,
    pub description: Box<str>,
    pub environment: Option<EnvName>,
    pub auto_inactive: bool,
}

/// One environment job's step, as `RunOwner` sends it in `RunChecksCmd`'s `deployments` (`graftyard_actions`'
/// `run_owner::deployments`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobDeployment {
    pub job: DbId,
    pub run: DbId,
    pub env: EnvName,
    pub sha: ObjectId,
    pub r#ref: Box<str>,
    pub state: DeploymentState,
}

pub(crate) type Evs = SmallVec<[RepoEvent; 4]>;

// ---- reads ----

fn rev(id: DbId) -> Val {
    int(-id.0)
}

pub fn deployment(meta: &(impl Read + ?Sized), id: DbId) -> Option<DeploymentRecord> {
    get_rec(meta, "deployment", &[rev(id)])
}

/// Every deployment, newest first.
pub fn deployments(meta: &(impl Read + ?Sized)) -> Vec<DeploymentRecord> {
    meta.prefix("deployment", &[]).into_iter().filter_map(|(k, _)| get_rec(meta, "deployment", &k)).collect()
}

/// Deployment `id`'s statuses, newest first.
pub fn statuses(meta: &(impl Read + ?Sized), id: DbId) -> Vec<DeploymentStatusRecord> {
    meta.prefix("deployment_status", &[int(id.0)])
        .into_iter()
        .filter_map(|(k, _)| get_rec(meta, "deployment_status", &k))
        .collect()
}

pub fn status(meta: &(impl Read + ?Sized), id: DbId, status: DbId) -> Option<DeploymentStatusRecord> {
    get_rec(meta, "deployment_status", &[int(id.0), rev(status)])
}

/// Deployment `id`'s newest status.
pub fn last(meta: &(impl Read + ?Sized), id: DbId) -> Option<DeploymentStatusRecord> {
    meta.scan("deployment_status", &[int(id.0)], 1)
        .into_iter()
        .find(|(k, _)| k.first() == Some(&int(id.0)))
        .and_then(|(k, _)| get_rec(meta, "deployment_status", &k))
}

/// How many deployments the repository holds.
pub fn count(meta: &(impl Read + ?Sized)) -> u64 {
    get_rec(meta, "deployment_count", &[]).unwrap_or(0)
}

fn job_deployment(meta: &(impl Read + ?Sized), job: DbId) -> Option<DbId> {
    get_rec(meta, "deployment_job", &[int(job.0)])
}

/// Environment `env`'s deployments, newest first.
fn of_env(meta: &(impl Read + ?Sized), env: &EnvName) -> Vec<DbId> {
    meta.prefix("deployment_env", &[Val::Text(env.0.clone())])
        .into_iter()
        .filter_map(|(k, _)| match k.get(1) {
            Some(Val::Int(n)) => Some(DbId(-n)),
            _ => None,
        })
        .collect()
}

// ---- decide ----

/// A ref as GitHub's create takes it: a full SHA, a branch, a tag, or a full ref name.
fn resolve(v: &RepoView<'_>, r: &str) -> Option<ObjectId> {
    if let Some(o) = ObjectId::parse_hex(r.as_bytes()) {
        return Some(o);
    }
    ["refs/heads/", "refs/tags/", ""]
        .iter()
        .filter_map(|p| RefName::parse(format!("{p}{r}").as_bytes()).ok())
        .find_map(|n| v.ref_value(&n))
}

/// The contexts on `sha` that are not a success, from the fold's own rows: each commit status (metadata `status`,
/// keyed by sha and newest first) and each check run (metadata `check_run`, keyed by sha), latest per context.
/// `wanted: None` checks every context on the SHA; a named context with no row fails.
pub(crate) fn failed_contexts(meta: &dyn Read, sha: &ObjectId, wanted: Option<&[Box<str>]>) -> Vec<Box<str>> {
    use crate::issues::{CheckRunUpdate, CheckStatus, StatusState, StatusUpdate};
    use crate::tiers::{Timed, sha_key};
    let mut latest: Vec<(Box<str>, bool)> = Vec::new();
    for (k, _) in meta.prefix("status", &[sha_key(sha)]) {
        let Some(Timed { rec: s, .. }) = get_rec::<Timed<StatusUpdate>>(meta, "status", &k) else { continue };
        if !latest.iter().any(|(c, _)| *c == s.context) {
            latest.push((s.context.clone(), s.state == StatusState::Success));
        }
    }
    let mut runs: Vec<CheckRunUpdate> = meta
        .prefix("check_run", &[sha_key(sha)])
        .into_iter()
        .filter_map(|(k, _)| get_rec::<Timed<CheckRunUpdate>>(meta, "check_run", &k).map(|t| t.rec))
        .collect();
    runs.sort_by_key(|r| std::cmp::Reverse(r.run.0));
    for r in runs {
        if !latest.iter().any(|(c, _)| *c == r.name) {
            let ok = r.status == CheckStatus::Completed && r.conclusion.is_some_and(|c| c.passes());
            latest.push((r.name.clone(), ok));
        }
    }
    match wanted {
        None => latest.into_iter().filter(|(_, ok)| !ok).map(|(c, _)| c).collect(),
        Some(w) => w.iter().filter(|c| !latest.iter().any(|(l, ok)| l == *c && *ok)).cloned().collect(),
    }
}

fn env_ok(e: &EnvName) -> Result<(), IssueErr> {
    if e.0.is_empty() || e.0.chars().count() > ENV_NAME_MAX {
        return Err(IssueErr::Invalid("an environment name is 1 to 255 characters"));
    }
    Ok(())
}

fn push(v: &mut RepoView<'_>, evs: &mut Evs, ev: DeploymentEvent) {
    let ev = RepoEvent::Deployment(ev);
    v.apply(&ev);
    evs.push(ev);
}

/// `IssueOp::CreateDeployment`: its deployment's id.
pub(crate) fn create(
    v: &mut RepoView<'_>,
    d: &NewDeployment,
    creator: AccountId,
    evs: &mut Evs,
) -> Result<DbId, IssueErr> {
    env_ok(&d.environment)?;
    if d.payload.len() > PAYLOAD_MAX || d.description.as_ref().is_some_and(|x| x.len() > PAYLOAD_MAX) {
        return Err(IssueErr::Invalid("a deployment's payload or description is too long"));
    }
    if d.task.is_empty() || d.task.len() > 255 {
        return Err(IssueErr::Invalid("a task is 1 to 255 characters"));
    }
    let Some(sha) = resolve(v, &d.r#ref) else { return Err(IssueErr::Invalid("No ref found")) };
    if count(v.meta()) >= DEPLOYMENTS_MAX {
        return Err(IssueErr::Invalid("a repository has at most 100,000 deployments"));
    }
    let failed = failed_contexts(v.meta(), &sha, d.required_contexts.as_deref());
    if !failed.is_empty() {
        return Err(IssueErr::Conflict(format!("Conflict: Commit status checks failed for {}.", d.r#ref).into()));
    }
    let id = v.next_id(Tier::Metadata)?;
    let rec = DeploymentRecord {
        id,
        sha,
        r#ref: d.r#ref.clone(),
        task: d.task.clone(),
        environment: d.environment.clone(),
        original_environment: d.environment.clone(),
        description: d.description.clone(),
        payload: d.payload.clone(),
        transient: d.transient,
        production: d.production.unwrap_or(&*d.environment.0 == "production"),
        creator,
        run: None,
        job: None,
        created: v.at(),
        updated: v.at(),
    };
    push(v, evs, DeploymentEvent::Created(rec));
    Ok(id)
}

/// `IssueOp::CreateDeploymentStatus`: the new status's id.
pub(crate) fn add_status(
    v: &mut RepoView<'_>,
    s: &NewStatus,
    creator: AccountId,
    evs: &mut Evs,
) -> Result<DbId, IssueErr> {
    let dep = deployment(v.meta(), s.deployment).ok_or(IssueErr::NotFound)?;
    if s.state == DeploymentState::Waiting {
        return Err(IssueErr::Invalid("state is not one of the REST states"));
    }
    if s.description.chars().count() > DESCRIPTION_MAX {
        return Err(IssueErr::Invalid("description is too long (maximum is 140 characters)"));
    }
    if let Some(e) = &s.environment {
        env_ok(e)?;
    }
    if s.log_url.len() > 2_048 || s.environment_url.len() > 2_048 {
        return Err(IssueErr::Invalid("a URL is at most 2,048 bytes"));
    }
    if statuses(v.meta(), dep.id).len() >= STATUSES_MAX {
        return Err(IssueErr::Invalid("a deployment has at most 1,000 statuses"));
    }
    let environment = s
        .environment
        .clone()
        .or_else(|| last(v.meta(), dep.id).map(|l| l.environment))
        .unwrap_or_else(|| dep.environment.clone());
    let id = v.next_id(Tier::Metadata)?;
    let rec = DeploymentStatusRecord {
        id,
        deployment: dep.id,
        state: s.state,
        environment,
        environment_url: s.environment_url.clone(),
        log_url: s.log_url.clone(),
        description: s.description.clone(),
        creator,
        created: v.at(),
    };
    push(v, evs, DeploymentEvent::Status(rec));
    if s.auto_inactive && s.state == DeploymentState::Success {
        inactivate_prior(v, &dep, creator, evs)?;
    }
    Ok(id)
}

/// GitHub's `auto_inactive`: an `inactive` status on each earlier deployment of the same environment whose last state is
/// `success`, when that deployment is non-production and non-transient [doc: GHES 3.22, "Create a deployment status",
/// `auto_inactive`].
fn inactivate_prior(
    v: &mut RepoView<'_>,
    dep: &DeploymentRecord,
    creator: AccountId,
    evs: &mut Evs,
) -> Result<(), IssueErr> {
    for id in of_env(v.meta(), &dep.environment).into_iter().filter(|i| i.0 < dep.id.0) {
        let Some(d) = deployment(v.meta(), id) else { continue };
        if d.production || d.transient || last(v.meta(), id).map(|l| l.state) != Some(DeploymentState::Success) {
            continue;
        }
        let sid = v.next_id(Tier::Metadata)?;
        let rec = DeploymentStatusRecord {
            id: sid,
            deployment: id,
            state: DeploymentState::Inactive,
            environment: d.environment.clone(),
            environment_url: "".into(),
            log_url: "".into(),
            description: "".into(),
            creator,
            created: v.at(),
        };
        push(v, evs, DeploymentEvent::Status(rec));
    }
    Ok(())
}

/// `IssueOp::DeleteDeployment`: the repository's only deployment whatever its state, else only an inactive one, 422
/// for an active one [doc: GHES 3.22, "Delete a deployment"].
pub(crate) fn delete(v: &RepoView<'_>, id: DbId) -> Result<Evs, IssueErr> {
    deployment(v.meta(), id).ok_or(IssueErr::NotFound)?;
    let active = last(v.meta(), id).is_none_or(|l| l.state.active());
    if active && count(v.meta()) > 1 {
        return Err(IssueErr::Invalid(
            "We cannot delete an active deployment unless it is the only deployment in a given environment.",
        ));
    }
    Ok(smallvec::smallvec![RepoEvent::Deployment(DeploymentEvent::Deleted { id })])
}

/// `RunChecksCmd`'s `deployments`, in order: for each step, the job's deployment once (its `deployment_job` row), with
/// the run-created environment row when the repository has none of that name (no rules, as GHES creates it, while under
/// `ENVIRONMENTS_MAX`), and its status only when it moves forward. A terminal step for a job with no deployment
/// creates none: a job cancelled or failed before it ever waited or queued has none on GitHub [inference].
pub(crate) fn job_events(v: &mut RepoView<'_>, steps: &[JobDeployment], evs: &mut Evs) -> Result<(), IssueErr> {
    use crate::environments::{ENVIRONMENTS_MAX, EnvironmentRecord, EnvironmentRules, environment, environments};
    let creator = crate::run_checks::ACTIONS_APP.bot();
    for s in steps {
        if env_ok(&s.env).is_err() {
            continue;
        }
        let dep = match job_deployment(v.meta(), s.job) {
            Some(id) => id,
            None if s.state.terminal() || count(v.meta()) >= DEPLOYMENTS_MAX => continue,
            None => {
                // The environment is created with the job's deployment, as GHES does, and only then: a later status
                // of a job whose environment an admin deleted does not bring it back.
                if environment(v.core(), &s.env).is_none() && environments(v.core()).len() < ENVIRONMENTS_MAX {
                    let id = v.next_id(Tier::Core)?;
                    let at = v.at();
                    let record = EnvironmentRecord { id, rules: EnvironmentRules::default(), created: at, updated: at };
                    let ev = RepoEvent::Environment { name: s.env.clone(), record: Some(record), actor: None };
                    v.apply(&ev);
                    evs.push(ev);
                }
                let id = v.next_id(Tier::Metadata)?;
                let rec = DeploymentRecord {
                    id,
                    sha: s.sha,
                    r#ref: s.r#ref.clone(),
                    task: "deploy".into(),
                    environment: s.env.clone(),
                    original_environment: s.env.clone(),
                    description: None,
                    payload: "{}".into(),
                    transient: false,
                    production: &*s.env.0 == "production",
                    creator,
                    run: Some(s.run),
                    job: Some(s.job),
                    created: v.at(),
                    updated: v.at(),
                };
                push(v, evs, DeploymentEvent::Created(rec));
                id
            }
        };
        if last(v.meta(), dep).is_some_and(|l| l.state.rank() >= s.state.rank()) {
            continue;
        }
        // A job's status may be `waiting`, which the REST create refuses (`add_status`).
        let d = deployment(v.meta(), dep).expect("the job's deployment");
        let id = v.next_id(Tier::Metadata)?;
        let rec = DeploymentStatusRecord {
            id,
            deployment: dep,
            state: s.state,
            environment: s.env.clone(),
            environment_url: "".into(),
            log_url: "".into(),
            description: "".into(),
            creator,
            created: v.at(),
        };
        push(v, evs, DeploymentEvent::Status(rec));
        if s.state == DeploymentState::Success {
            inactivate_prior(v, &d, creator, evs)?;
        }
    }
    Ok(())
}

// ---- the fold ----

pub(crate) fn write_meta(w: &mut dyn Rows, ev: &DeploymentEvent, at: Timestamp) {
    match ev {
        DeploymentEvent::Created(d) => {
            put_rec(w, "deployment", vec![rev(d.id)], d);
            put_rec(w, "deployment_env", vec![Val::Text(d.environment.0.clone()), rev(d.id)], &());
            if let Some(j) = d.job {
                put_rec(w, "deployment_job", vec![int(j.0)], &d.id);
            }
            let n = count(w) + 1;
            put_rec(w, "deployment_count", Vec::new(), &n);
        }
        DeploymentEvent::Status(s) => {
            put_rec(w, "deployment_status", vec![int(s.deployment.0), rev(s.id)], s);
            if let Some(mut d) = deployment(w, s.deployment) {
                d.updated = at;
                put_rec(w, "deployment", vec![rev(d.id)], &d);
            }
        }
        DeploymentEvent::Deleted { id } => {
            let Some(d) = deployment(w, *id) else { return };
            for (k, _) in w.prefix("deployment_status", &[int(id.0)]) {
                w.delete("deployment_status", &k);
            }
            w.delete("deployment", &[rev(*id)]);
            w.delete("deployment_env", &[Val::Text(d.environment.0.clone()), rev(*id)]);
            if let Some(j) = d.job {
                w.delete("deployment_job", &[int(j.0)]);
            }
            let n = count(w).saturating_sub(1);
            if n == 0 { w.delete("deployment_count", &[]) } else { put_rec(w, "deployment_count", Vec::new(), &n) }
        }
    }
}

/// The ids a deployment event assigns, which the metadata cursor passes.
pub(crate) fn assigned_id(ev: &DeploymentEvent) -> Option<DbId> {
    match ev {
        DeploymentEvent::Created(d) => Some(d.id),
        DeploymentEvent::Status(s) => Some(s.id),
        DeploymentEvent::Deleted { .. } => None,
    }
}
