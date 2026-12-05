//! A repository's deployment environments and their protection rules (`design/SHARED.md`, `rest:deployments`;
//! `build/BUILD-PLAN.md`, M7-WP14, BF-86's deployment clause; `tests/m7/results/m7-wp14-deployments-design.md`).
//!
//! - **Rows.** `RepoEvent::Environment` (tag `ENVIRONMENT_TAG`) writes the core `environment` row keyed by name, an
//!   `EnvironmentRecord`: its id, up to six reviewers (users or teams), `prevent_self_review`, the wait timer in
//!   minutes, and `can_admins_bypass`. `record: None` deletes it.
//! - **Commands.** `IssueOp::PutEnvironment` and `DeleteEnvironment`, admin only (an App needs `administration:
//!   write`, as GHES asks for `PUT /environments/{name}`). A put keeps the row's id and creation time; a delete also
//!   deletes the environment's `env:` secrets and variables in the same entry, as GHES deletes them [doc: GHES 3.22
//!   "Managing environments for deployment"]. Branch policies and custom protection rules are not built; the edge
//!   answers 422 for a non-null `deployment_branch_policy` (`decisions/OPEN-QUESTIONS.md`, F257's neighbour row).
//! - **The gate.** The Actions shard holds a job whose environment has reviewers or a wait timer until a reviewer's
//!   approval and the timer (`graftyard_actions`' `EnvGate`), from a snapshot of this row the trigger takes at run
//!   creation: `gate` gives it.
//! - **Format** (`REPO_FORMAT_ENVIRONMENTS`): the two commands and the event. It is main's newest repository format
//!   plus one when this merges (`decisions/DECISIONS.md`, "`format-order`"). A member reads it only after a site day
//!   onto a release that lists it, and the edge sends none before `FormatsEnable` enabled it. No earlier command takes
//!   it, so every earlier entry keeps its bytes.

use graftyard_fold::{Read, Rows, Val};
use graftyard_identity::TeamId;
use graftyard_identity::sealed::{EnvName, SecretScope};
use graftyard_raft::Format;
use graftyard_types::{AccountId, DbId, Timestamp};
use serde::{Deserialize, Serialize};
use smallvec::SmallVec;

use crate::repo::RepoEvent;
use crate::tiers::{get_rec, put_rec};

/// `IssueOp::PutEnvironment`, `DeleteEnvironment`, and `RepoEvent::Environment`. Main's newest repository format plus
/// one at merge.
pub const REPO_FORMAT_ENVIRONMENTS: Format = Format { family: 0x20, version: 61 };
/// `RepoEvent::Environment`'s wire tag: the next after main's last when this merges.
pub const ENVIRONMENT_TAG: u8 = 59;
/// GitHub's limits: six reviewers, a wait timer of at most 43,200 minutes (30 days) [doc: GHES 3.22 REST
/// "Deployment environments", `reviewers` and `wait-timer`].
pub const REVIEWERS_MAX: usize = 6;
pub const WAIT_TIMER_MAX: u16 = 43_200;
/// Environments per repository [guess: GitHub documents none for GHES].
pub const ENVIRONMENTS_MAX: usize = 1_000;

/// A required reviewer: a user, or a team of the owner org, any member of which may approve.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum EnvReviewer {
    User(AccountId),
    Team(TeamId),
}

/// The protection rules a `PUT /environments/{name}` sets, as `IssueOp::PutEnvironment` carries them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnvironmentRules {
    pub reviewers: SmallVec<[EnvReviewer; 6]>,
    pub prevent_self_review: bool,
    /// Minutes, 0 to `WAIT_TIMER_MAX`.
    pub wait_timer: u16,
    pub can_admins_bypass: bool,
}

impl Default for EnvironmentRules {
    /// GHES's defaults for an environment created with no body: no rules, and admins may bypass.
    fn default() -> EnvironmentRules {
        EnvironmentRules {
            reviewers: SmallVec::new(),
            prevent_self_review: false,
            wait_timer: 0,
            can_admins_bypass: true,
        }
    }
}

impl EnvironmentRules {
    /// Whether a job naming the environment waits: it has a reviewer or a wait timer.
    pub fn gates(&self) -> bool {
        !self.reviewers.is_empty() || self.wait_timer > 0
    }
}

/// The core `environment` row.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnvironmentRecord {
    pub id: DbId,
    pub rules: EnvironmentRules,
    pub created: Timestamp,
    pub updated: Timestamp,
}

fn key(n: &EnvName) -> Vec<Val> {
    vec![Val::Text(n.0.clone())]
}

pub fn environment(core: &(impl Read + ?Sized), n: &EnvName) -> Option<EnvironmentRecord> {
    get_rec(core, "environment", &key(n))
}

/// Every environment row, by name.
pub fn environments(core: &(impl Read + ?Sized)) -> Vec<(EnvName, EnvironmentRecord)> {
    core.prefix("environment", &[])
        .into_iter()
        .filter_map(|(k, _)| match k.first() {
            Some(Val::Text(n)) => {
                let name = EnvName(n.clone());
                let r = environment(core, &name)?;
                Some((name, r))
            }
            _ => None,
        })
        .collect()
}

/// Whether any environment of the repository has a protection rule, which F257's refusal of a dynamic name reads.
pub fn any_gated(core: &(impl Read + ?Sized)) -> bool {
    environments(core).iter().any(|(_, r)| r.rules.gates())
}

/// The environment a job's `environment: name` gates on: its row when it has reviewers or a timer, else none.
pub fn gate(core: &(impl Read + ?Sized), n: &EnvName) -> Option<EnvironmentRecord> {
    environment(core, n).filter(|r| r.rules.gates())
}

/// The events that delete environment `n` and its `env:` secrets and variables, for `IssueOp::DeleteEnvironment`.
pub(crate) fn delete_events(
    core: &(impl Read + ?Sized),
    n: &EnvName,
    actor: Option<AccountId>,
) -> SmallVec<[RepoEvent; 4]> {
    let scope = SecretScope::Env(n.clone());
    let mut evs: SmallVec<[RepoEvent; 4]> = SmallVec::new();
    for (name, _) in crate::secrets::secrets(core, &scope) {
        evs.push(RepoEvent::ActionsSecret { scope: scope.clone(), name, record: None, actor });
    }
    for (name, _) in crate::secrets::variables(core, &scope) {
        evs.push(RepoEvent::ActionsVariable { scope: scope.clone(), name, record: None, actor });
    }
    evs.push(RepoEvent::Environment { name: n.clone(), record: None, actor });
    evs
}

pub(crate) fn write_core(w: &mut dyn Rows, ev: &RepoEvent) {
    if let RepoEvent::Environment { name, record, .. } = ev {
        match record {
            Some(r) => put_rec(w, "environment", key(name), r),
            None => w.delete("environment", &key(name)),
        }
    }
}
