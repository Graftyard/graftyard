//! M7-WP14's deployments, piece 2 (`graftyard_git::deployments`), on three real repository members: the REST
//! commands' rules, and `RunOwner`'s `RunChecksCmd` deployments. Every case ends with the members agreeing.

mod common;
use common::*;

use graftyard_git::deployments::{
    DeploymentState as S, JobDeployment, NewDeployment, NewStatus, count, deployment, deployments, statuses,
};
use graftyard_git::environments::{ENVIRONMENTS_MAX, EnvironmentRules, environment, environments};
use graftyard_git::issue_ops::{IssueErr, IssueOp, IssueOut};
use graftyard_git::issues::{
    AppId, CheckConclusion, CheckRunId, CheckRunUpdate, CheckStatus, CheckSuiteId, StatusId, StatusState, StatusUpdate,
};
use graftyard_git::run_checks::{RunChecksCmd, RunChecksErr, RunChecksOut};
use graftyard_identity::sealed::EnvName;

fn env(s: &str) -> EnvName {
    EnvName(s.into())
}

fn new(r: &str, e: &str, contexts: Option<&[&str]>) -> NewDeployment {
    NewDeployment {
        r#ref: r.into(),
        task: "deploy".into(),
        environment: env(e),
        description: None,
        payload: "{}".into(),
        transient: false,
        production: None,
        required_contexts: contexts.map(|c| c.iter().map(|x| Box::from(*x)).collect()),
    }
}

fn status(d: DbId, state: S) -> NewStatus {
    NewStatus {
        deployment: d,
        state,
        log_url: "".into(),
        environment_url: "".into(),
        description: "".into(),
        environment: None,
        auto_inactive: true,
    }
}

fn out(w: &mut World, who: Principal, op: IssueOp<graftyard_git::blob::BlobRef>) -> Result<IssueOut, IssueErr> {
    match w.commit(issue(who, op)) {
        Ok(RepoOut::Issue(c)) => Ok(c.out),
        Err(RepoErr::Issue { err, .. }) => Err(err),
        o => panic!("{o:?}"),
    }
}

fn create(w: &mut World, who: Principal, d: NewDeployment) -> Result<DbId, IssueErr> {
    out(w, who, IssueOp::CreateDeployment(Box::new(d))).map(|o| match o {
        IssueOut::Id(i) => i,
        o => panic!("{o:?}"),
    })
}

fn add(w: &mut World, who: Principal, s: NewStatus) -> Result<IssueOut, IssueErr> {
    out(w, who, IssueOp::CreateDeploymentStatus(Box::new(s)))
}

fn states(w: &mut World, d: DbId) -> Vec<S> {
    let f = w.fold();
    statuses(&*f.meta, d).into_iter().rev().map(|s| s.state).collect()
}

/// Members agree on both tiers' digests.
fn agree(w: &mut World) {
    use graftyard_fold::fold_digest;
    use graftyard_types::Tier;
    w.settle();
    let d: Vec<_> = w
        .repo
        .members
        .iter()
        .map(|m| {
            let f = &m.group_fold().fold;
            (fold_digest(&*f.core, Tier::Core), fold_digest(&*f.meta, Tier::Metadata))
        })
        .collect();
    assert!(d.windows(2).all(|x| x[0] == x[1]), "{d:?}");
}

/// Push access creates and reports; a reader, an agent, and an App without `deployments` are refused. A ref resolves as a branch, a tag or a full
/// SHA, and an unknown one is 422 "No ref found". `production_environment` defaults to whether the name is
/// `production`. A status's environment falls back to the previous status's, then the deployment's.
#[test]
fn a_writer_creates_deployments_and_statuses_and_a_reader_and_an_agent_are_refused() {
    let mut w = World::new();
    w.set("refs/tags/v1", oid(2));
    assert_eq!(create(&mut w, user(READER), new("main", "production", Some(&[]))), Err(IssueErr::Forbidden));
    let a = create(&mut w, user(WRITER), new("main", "production", Some(&[]))).unwrap();
    let b = create(&mut w, user(WRITER), new("v1", "staging", Some(&[]))).unwrap();
    let sha = oid(1).hex();
    let c = create(&mut w, user(WRITER), new(&sha, "qa", Some(&[]))).unwrap();
    assert_eq!(create(&mut w, user(WRITER), new("nope", "qa", Some(&[]))), Err(IssueErr::Invalid("No ref found")));
    let f = w.fold();
    let (da, db, dc) =
        (deployment(&*f.meta, a).unwrap(), deployment(&*f.meta, b).unwrap(), deployment(&*f.meta, c).unwrap());
    assert_eq!((da.sha, db.sha, dc.sha), (oid(1), oid(2), oid(1)));
    assert!(da.production && !db.production, "production defaults by name");
    assert_eq!(da.creator, AccountId(DbId(WRITER)));
    assert_eq!(deployments(&*f.meta).iter().map(|d| d.id).collect::<Vec<_>>(), [c, b, a], "newest first");
    assert_eq!(count(&*f.meta), 3);
    assert_eq!(add(&mut w, user(READER), status(a, S::Success)), Err(IssueErr::Forbidden));
    let moved = NewStatus { environment: Some(env("production-eu")), ..status(a, S::InProgress) };
    add(&mut w, user(WRITER), moved).unwrap();
    add(&mut w, user(WRITER), status(a, S::Success)).unwrap();
    let f = w.fold();
    let s = statuses(&*f.meta, a);
    assert_eq!((&*s[0].environment.0, s[0].state), ("production-eu", S::Success), "the previous status's environment");
    assert_eq!(add(&mut w, user(WRITER), status(DbId(1), S::Success)), Err(IssueErr::NotFound));
    let long = NewStatus { description: "x".repeat(141).into(), ..status(a, S::Success) };
    assert!(matches!(add(&mut w, user(WRITER), long), Err(IssueErr::Invalid(_))));
    // An agent App is refused by the agent rule.
    w.flag(claude_row());
    let r = create(&mut w, app(CLAUDE), new("main", "production", Some(&[])));
    assert!(matches!(r, Err(IssueErr::Agent(_))), "{r:?}");
    // The fixture's installations hold no `deployments` permission, which GHES needs for these writes.
    let r = create(&mut w, app(PLAIN), new("main", "production", Some(&[])));
    assert_eq!(r, Err(IssueErr::Forbidden), "an App without deployments write");
    agree(&mut w);
}

/// `required_contexts`, read from the fold's own `status` and `check_run` rows on the SHA, latest per context
/// (condition (a)): absent checks every context, `[]` none, and a named context with no row fails. A failing
/// context is 409 and commits nothing; a later success on the same context lets it through.
#[test]
fn required_contexts_read_the_latest_status_and_check_run_per_context() {
    let mut w = World::new();
    let st = |id: i64, ctx: &str, state| {
        IssueOp::RecordStatus(StatusUpdate {
            id: StatusId(DbId(id)),
            sha: oid(1),
            context: ctx.into(),
            state,
            target_url: None,
            description: None,
            creator: AccountId(DbId(WRITER)),
        })
    };
    let run = |id: i64, name: &str, version: u64, conclusion: Option<CheckConclusion>| {
        IssueOp::RecordCheck(CheckRunUpdate {
            run: CheckRunId(DbId(id)),
            suite: CheckSuiteId(DbId(1)),
            app: AppId(DbId(5)),
            head_sha: oid(1),
            name: name.into(),
            version,
            status: if conclusion.is_some() { CheckStatus::Completed } else { CheckStatus::InProgress },
            conclusion,
            started: None,
            completed: None,
            external_id: None,
            details_url: None,
            output: None,
        })
    };
    // Nothing on the SHA: absent passes, a named context fails.
    create(&mut w, user(WRITER), new("main", "a", None)).unwrap();
    let conflict = Err(IssueErr::Conflict("Conflict: Commit status checks failed for main.".into()));
    assert_eq!(create(&mut w, user(WRITER), new("main", "a", Some(&["ci"]))), conflict);
    out(&mut w, user(WRITER), st(10, "ci", StatusState::Failure)).unwrap();
    out(&mut w, user(WRITER), st(11, "ci", StatusState::Success)).unwrap();
    out(&mut w, user(WRITER), st(12, "lint", StatusState::Pending)).unwrap();
    out(&mut w, user(WRITER), run(50, "build", 1, None)).unwrap();
    let before = count(&*w.fold().meta);
    assert_eq!(create(&mut w, user(WRITER), new("main", "a", None)), conflict, "every context: lint and build");
    assert_eq!(create(&mut w, user(WRITER), new("main", "a", Some(&["build"]))), conflict, "a running check");
    assert_eq!(count(&*w.fold().meta), before, "a refusal commits nothing");
    assert!(create(&mut w, user(WRITER), new("main", "a", Some(&["ci"]))).is_ok(), "the later status wins");
    assert!(create(&mut w, user(WRITER), new("main", "a", Some(&[]))).is_ok());
    out(&mut w, user(WRITER), run(50, "build", 2, Some(CheckConclusion::Success))).unwrap();
    out(&mut w, user(WRITER), st(13, "lint", StatusState::Success)).unwrap();
    assert!(create(&mut w, user(WRITER), new("main", "a", None)).is_ok(), "every context passes");
    agree(&mut w);
}

/// `auto_inactive` marks earlier successful deployments of the same environment inactive, and leaves a production,
/// a transient, a failed one and another environment's alone. Delete: the only deployment whatever its state; with
/// others, only an inactive one, else 422.
#[test]
fn auto_inactive_and_the_delete_rule() {
    let mut w = World::new();
    let ok = |w: &mut World, e: &str, prod: bool, transient: bool| {
        let d = NewDeployment { production: Some(prod), transient, ..new("main", e, Some(&[])) };
        let id = create(w, user(WRITER), d).unwrap();
        add(w, user(WRITER), NewStatus { auto_inactive: false, ..status(id, S::Success) }).unwrap();
        id
    };
    let only = create(&mut w, user(WRITER), new("main", "solo", Some(&[]))).unwrap();
    assert_eq!(out(&mut w, user(WRITER), IssueOp::DeleteDeployment { id: only }), Ok(IssueOut::Done), "the only one");
    let old = ok(&mut w, "staging", false, false);
    let prod = ok(&mut w, "staging", true, false);
    let temp = ok(&mut w, "staging", false, true);
    let other = ok(&mut w, "qa", false, false);
    let failed = create(&mut w, user(WRITER), new("main", "staging", Some(&[]))).unwrap();
    add(&mut w, user(WRITER), status(failed, S::Failure)).unwrap();
    let del = |id| IssueOp::DeleteDeployment { id };
    let active = out(&mut w, user(WRITER), del(old));
    assert!(matches!(active, Err(IssueErr::Invalid(_))), "an active deployment among others: {active:?}");
    let new_one = ok(&mut w, "staging", false, false);
    add(&mut w, user(WRITER), status(new_one, S::Success)).unwrap();
    assert_eq!(states(&mut w, old), [S::Success, S::Inactive]);
    for (d, want) in [(prod, S::Success), (temp, S::Success), (other, S::Success), (failed, S::Failure)] {
        assert_eq!(states(&mut w, d).last(), Some(&want), "{d:?}");
    }
    assert_eq!(states(&mut w, new_one), [S::Success, S::Success], "its own statuses, none inactive");
    assert_eq!(out(&mut w, user(READER), del(old)), Err(IssueErr::Forbidden));
    assert_eq!(out(&mut w, user(WRITER), del(old)), Ok(IssueOut::Done), "an inactive one");
    assert_eq!(out(&mut w, user(WRITER), del(failed)), Ok(IssueOut::Done), "a failed one is not active");
    let f = w.fold();
    assert!(deployment(&*f.meta, old).is_none() && statuses(&*f.meta, old).is_empty());
    assert_eq!(out(&mut w, user(WRITER), del(old)), Err(IssueErr::NotFound));
    agree(&mut w);
}

fn job(job: i64, e: &str, state: S) -> JobDeployment {
    JobDeployment { job: DbId(job), run: DbId(9), env: env(e), sha: oid(1), r#ref: "main".into(), state }
}

fn checks(n: u128, deployments: Vec<JobDeployment>) -> RepoCmd {
    RepoCmd::RunChecks(RunChecksCmd {
        suite: None,
        runs: Vec::new(),
        request: RequestId(Ulid(n << 40)),
        jobs: Vec::new(),
        deployments,
    })
}

/// `RunOwner`'s deployments: a job's deployment creates its environment once, as GHES does, an existing one keeps its
/// rules, and a later status of a job whose environment was deleted does not bring it back;
/// a job gets one deployment whose statuses only move forward, so a replayed or reordered state writes nothing; a
/// terminal state for a job with no deployment creates none; at `ENVIRONMENTS_MAX` the deployment is written without
/// a new environment row.
#[test]
fn a_jobs_deployment_is_written_once_and_its_statuses_only_move_forward() {
    let mut w = World::new();
    let rules = EnvironmentRules { wait_timer: 5, ..EnvironmentRules::default() };
    let put = IssueOp::PutEnvironment { name: env("production"), rules: rules.clone() };
    out(&mut w, user(OWNER), put).unwrap();
    let r = w.commit(checks(1, vec![job(1, "staging", S::Queued), job(2, "production", S::Waiting)]));
    assert_eq!(r, Ok(RepoOut::RunChecks(RunChecksOut::Applied(5))), "an environment, two deployments, two statuses");
    let f = w.fold();
    assert!(environment(&*f.core, &env("staging")).is_some_and(|e| e.rules == EnvironmentRules::default()));
    assert_eq!(environment(&*f.core, &env("production")).unwrap().rules, rules, "an existing row keeps its rules");
    let all = deployments(&*f.meta);
    let id = |j: i64| all.iter().find(|d| d.job == Some(DbId(j))).unwrap().id;
    let (staging, prod) = (id(1), id(2));
    assert_eq!(all.len(), 2);
    assert_eq!(deployment(&*f.meta, staging).unwrap().creator, graftyard_git::run_checks::ACTIONS_APP.bot());
    // Forward only: a replayed round, a state sent twice, and a backward one write nothing.
    let r = w.commit(checks(2, vec![job(1, "staging", S::Queued), job(2, "production", S::Waiting)]));
    assert_eq!(r, Ok(RepoOut::RunChecks(RunChecksOut::Applied(0))), "a replayed round writes nothing");
    w.commit(checks(3, vec![job(1, "staging", S::InProgress), job(1, "staging", S::Queued)])).unwrap();
    // An admin deletes production while its job waits; the job's failure does not bring the environment back.
    out(&mut w, user(OWNER), IssueOp::DeleteEnvironment { name: env("production") }).unwrap();
    w.commit(checks(4, vec![job(1, "staging", S::Success), job(2, "production", S::Failure)])).unwrap();
    assert!(environment(&*w.fold().core, &env("production")).is_none(), "a deleted environment stays deleted");
    w.commit(checks(5, vec![job(1, "staging", S::InProgress)])).unwrap();
    assert_eq!(states(&mut w, staging), [S::Queued, S::InProgress, S::Success]);
    assert_eq!(states(&mut w, prod), [S::Waiting, S::Failure]);
    // A cancelled job that never waited or queued: no deployment.
    w.commit(checks(6, vec![job(3, "staging", S::Error)])).unwrap();
    assert_eq!(deployments(&*w.fold().meta).len(), 2);
    // A second job's success marks the first job's staging deployment inactive (`auto_inactive` is GitHub's default).
    w.commit(checks(7, vec![job(4, "staging", S::Queued), job(4, "staging", S::Success)])).unwrap();
    assert_eq!(states(&mut w, staging), [S::Queued, S::InProgress, S::Success, S::Inactive]);
    agree(&mut w);
}

/// At `ENVIRONMENTS_MAX` a run creates no environment row, and the job's deployment is still written.
#[test]
fn a_run_at_the_environment_limit_creates_no_row_but_still_deploys() {
    let mut w = World::new();
    let evs: Vec<RepoEvent> = (0..ENVIRONMENTS_MAX)
        .map(|i| RepoEvent::Environment {
            name: env(&format!("e{i}")),
            record: Some(graftyard_git::environments::EnvironmentRecord {
                id: DbId(1_000_000 + i as i64),
                rules: EnvironmentRules::default(),
                created: Timestamp(1),
                updated: Timestamp(1),
            }),
            actor: None,
        })
        .collect();
    w.record_in(graftyard_git::environments::REPO_FORMAT_ENVIRONMENTS, evs);
    w.commit(checks(1, vec![job(1, "fresh", S::Queued)])).unwrap();
    let f = w.fold();
    assert_eq!(environments(&*f.core).len(), ENVIRONMENTS_MAX);
    assert!(environment(&*f.core, &env("fresh")).is_none());
    assert_eq!(deployments(&*f.meta).len(), 1);
    agree(&mut w);
}

/// Condition (b)'s refusal is only for a command with deployments: with no id left, one without deployments still
/// commits its check run, and one with them is refused `NeedIdBlock` and commits nothing.
#[test]
fn only_a_run_checks_command_with_deployments_can_need_an_id_block() {
    // A group that reads 32.21 as well, whose only block is a single id: Core's half, so Metadata has none.
    let now = Timestamp(10_000);
    let mut reads = repo_reads();
    reads.push(graftyard_git::run_checks::REPO_FORMAT_ACTIONS);
    let mut g = Group::new(ChainId::Repo(REPO), reads, RepoFold::new(REPO, AccountId(DbId(OWNER))), now);
    g.elect(now);
    let one = graftyard_types::IdBlock::new(graftyard_types::DbId::pack(0, 9, 0).unwrap(), 1).unwrap();
    g.on(g.leader(), now, |m, t| m.id_block(t, one)).unwrap();
    g.deliver(now);
    let run = CheckRunUpdate {
        run: CheckRunId(DbId(77)),
        suite: CheckSuiteId(DbId(1)),
        app: graftyard_git::run_checks::ACTIONS_APP,
        head_sha: oid(1),
        name: "build".into(),
        version: 1,
        status: CheckStatus::InProgress,
        conclusion: None,
        started: None,
        completed: None,
        external_id: None,
        details_url: None,
        output: None,
    };
    let plain = RunChecksCmd {
        suite: None,
        runs: vec![run],
        request: RequestId(Ulid(1 << 40)),
        jobs: Vec::new(),
        deployments: Vec::new(),
    };
    let with = RunChecksCmd {
        deployments: vec![job(1, "staging", S::Queued)],
        request: RequestId(Ulid(2 << 40)),
        ..plain.clone()
    };
    let commit = |g: &mut Group<RepoCmd>, c: RunChecksCmd| {
        let rid = c.request;
        let t = g.on(g.leader(), now, |m, t| m.commit(t, rid, RepoCmd::RunChecks(c))).unwrap().ticket;
        g.deliver(now);
        g.resolutions.iter().rev().find_map(|r| match r {
            Resolution::Ticket { ticket, result } if *ticket == t => Some(result.clone().map(|a| a.out)),
            _ => None,
        })
    };
    // Its bytes and format are what they were before deployments existed.
    let json = serde_json::to_value(&plain).unwrap();
    assert!(json.get("deployments").is_none(), "{json}");
    assert_eq!(plain.format(), graftyard_git::run_checks::REPO_FORMAT_ACTIONS);
    assert_eq!(with.format(), graftyard_git::deployments::REPO_FORMAT_DEPLOYMENTS);
    assert!(matches!(commit(&mut g, plain), Some(Ok(RepoOut::RunChecks(RunChecksOut::Applied(1))))));
    let r = commit(&mut g, with);
    assert!(
        matches!(r, Some(Err(CommitError::Refused { err: RepoErr::RunChecks(RunChecksErr::NeedIdBlock), .. }))),
        "{r:?}"
    );
}
