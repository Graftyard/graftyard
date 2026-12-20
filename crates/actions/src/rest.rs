//! `rest:actions` reads for a run and its jobs, as GHES 3.22 renders them: `workflow-run`, `job`, and the
//! `{total_count, jobs}` list (the pinned description, `web/src/api/ghes.d.ts`, `components.schemas`). Pure renderers
//! over the shard's rows: the edge reads the rows and the repository and passes what GHES shows of them.
//!
//! - **Ids.** A run's `run_number` is its `RunNumber` (0x15.8, F119), else its id, for a run created before runs were
//!   numbered. A workflow's id is `workflow_id(repo, path)`, a hash of its repository and file, so no row keeps one
//!   and a run names its workflow's id without a read (F415).
//! - **Times.** A job's `created_at` is the run's; `started_at` and `completed_at` come from the runner's own step
//!   report when the edge kept one (`steps`); `completed_at` is the job's own `at`, when the shard completed it.
//! - **Steps** are the runner's `WorkflowStepsUpdate` rows, merged by number, which the edge stores beside the job's
//!   logs; a job with none shows `steps: []`, as GHES shows a queued job.

use serde_json::{Value, json};

use crate::job::{Conclusion, JobState, RunStatus, derive_run_status};
use crate::shard::{JobRow, WorkflowRun};
use graftyard_types::RepoId;

/// What GHES shows of the repository around a run: its owner and name, its `minimal-repository` JSON, and the
/// install's web and API roots.
pub struct Ctx<'a> {
    pub web: &'a str,
    pub api: &'a str,
    pub full_name: &'a str,
    pub repository: &'a Value,
}

pub fn conclusion_word(c: Conclusion) -> &'static str {
    match c {
        Conclusion::Success => "success",
        Conclusion::Failure => "failure",
        Conclusion::Cancelled => "cancelled",
        Conclusion::Skipped => "skipped",
        Conclusion::TimedOut => "timed_out",
        Conclusion::StartupFailure => "startup_failure",
    }
}

/// A job's `status` and `conclusion`. `Pending` (needs unmet) is GHES's `waiting`; `Assigned` is still `queued`
/// until the runner acquires it. A `Held` job is listed by no read (`visible_jobs`), so its words are `Pending`'s. A
/// job waiting for `AgentGate` (`SecretsWait`, 0x15.14) is GHES's `waiting` too, as a job waiting on a protection rule
/// reads [doc: GHES 3.22 `job.status` enum: `queued`, `in_progress`, `completed`, `waiting`, `requested`, `pending`].
pub fn job_status(s: &JobState) -> (&'static str, Option<&'static str>) {
    match s {
        JobState::Pending { .. } | JobState::Held { .. } | JobState::SecretsWait { .. } | JobState::EnvWait { .. } => {
            ("waiting", None)
        }
        JobState::Queued { .. } | JobState::Assigned { .. } => ("queued", None),
        JobState::InProgress { .. } => ("in_progress", None),
        JobState::Completed { conclusion, .. } => ("completed", Some(conclusion_word(*conclusion))),
    }
}

fn run_status(s: RunStatus) -> (&'static str, Option<&'static str>) {
    match s {
        RunStatus::Queued => ("queued", None),
        RunStatus::InProgress => ("in_progress", None),
        RunStatus::Completed(c) => ("completed", Some(conclusion_word(c))),
        // `agent-ci`: a run awaiting a writer's approval, as GitHub renders a fork pull request's run awaiting
        // approval (`decisions/DECISIONS.md`, "`agent-ci`").
        RunStatus::Held => ("completed", Some("action_required")),
    }
}

/// The jobs GHES lists for a run: none of a run held for approval, whose jobs GitHub creates only once it is approved
/// (`decisions/DECISIONS.md`, "`agent-ci`").
pub fn visible_jobs(jobs: &[JobRow]) -> impl Iterator<Item = &JobRow> {
    jobs.iter().filter(|j| !matches!(j.state, JobState::Held { .. }))
}

fn hex(b: &[u8; 20]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn branch(r: &WorkflowRun) -> Option<&str> {
    r.head_ref.strip_prefix("refs/heads/")
}

/// A workflow's GHES id (F415): the first 6 bytes of SHA-256 over the repository id and the file's path, so it is
/// positive, under 2^53 (JavaScript's exact integers, which the web app and Octokit parse it as), and the same for every
/// run of the file and for the file itself, with no row kept. A file deleted and added again keeps its id, as on GHES.
pub fn workflow_id(repo: RepoId, path: &str) -> i64 {
    use sha2::Digest as _;
    let h = sha2::Sha256::new().chain_update(repo.0.0.to_be_bytes()).chain_update(path.as_bytes()).finalize();
    let mut b = [0u8; 8];
    b[2..].copy_from_slice(&h[..6]);
    (i64::from_be_bytes(b)).max(1)
}

/// A workflow's display name: its `name:`, else its path, as GHES names a workflow without one.
pub fn workflow_name(path: &str, src: &str) -> String {
    crate::workflow::parse(path, src)
        .workflow
        .name
        .as_ref()
        .and_then(|n| n.str())
        .map_or_else(|| path.to_owned(), str::to_owned)
}

/// GHES's `workflow` for the file at `path` named `name`. `state` is `active` for a file on the default branch and
/// `deleted` for one only runs name; the times are the file's last commit's, or the run's for a deleted one [inference:
/// no row keeps when a workflow was first seen].
pub fn workflow(c: &Ctx<'_>, repo: RepoId, path: &str, name: &str, active: bool, at: &str) -> Value {
    let id = workflow_id(repo, path);
    let file = path.rsplit('/').next().unwrap_or(path);
    json!({
        "id": id,
        "node_id": format!("W_{id}"),
        "name": name,
        "path": path,
        "state": if active { "active" } else { "deleted" },
        "created_at": at,
        "updated_at": at,
        "url": format!("{}/repos/{}/actions/workflows/{id}", c.api, c.full_name),
        "html_url": format!("{}/{}/blob/HEAD/{path}", c.web, c.full_name),
        "badge_url": format!("{}/{}/workflows/{file}/badge.svg", c.web, c.full_name),
    })
}

/// One run of the shard's `{"repoRuns": repo, "full": true}` list: the run, its number and actor, and each job's state,
/// which a `workflow-run` and the list's `status` filter read.
#[derive(Clone, Debug, serde::Deserialize)]
pub struct ListedRun {
    pub run: WorkflowRun,
    #[serde(default)]
    pub number: Option<u64>,
    #[serde(default)]
    pub actor: Option<(graftyard_types::AccountId, Box<str>)>,
    #[serde(default)]
    pub jobs: Vec<JobState>,
}

impl ListedRun {
    /// The run's creation time: the earliest time a job holds, as `rest_read` takes it [inference: no row keeps it].
    pub fn created(&self) -> Option<graftyard_types::Timestamp> {
        self.jobs
            .iter()
            .filter_map(|j| match j {
                JobState::Queued { since, .. }
                | JobState::Held { since, .. }
                | JobState::SecretsWait { since, .. }
                | JobState::EnvWait { since, .. } => Some(*since),
                JobState::Completed { at, .. } => Some(*at),
                _ => None,
            })
            .min()
    }
}

/// GHES 3.22's `GET actions/runs` filters [doc: GHES 3.22 REST, "List workflow runs for a repository"]: `actor` (a
/// login), `branch`, `event`, `status` (a status or a conclusion), `head_sha`, `created` (`>=`, `<=`, `>`, `<` or a
/// `from..to` range of dates or times), and the workflow, by `workflow_id`, for `workflows/{id}/runs`.
#[derive(Clone, Debug, Default)]
pub struct RunFilter {
    pub workflow: Option<i64>,
    pub actor: Option<String>,
    pub branch: Option<String>,
    pub event: Option<String>,
    pub status: Option<String>,
    pub head_sha: Option<String>,
    pub created: Option<(Option<i64>, Option<i64>)>,
}

impl RunFilter {
    pub fn parse(query: &str) -> RunFilter {
        let mut f = RunFilter::default();
        for (k, v) in query.split('&').filter_map(|kv| kv.split_once('=')) {
            let v = unpercent(v);
            if v.is_empty() {
                continue;
            }
            match k {
                "actor" => f.actor = Some(v),
                "branch" => f.branch = Some(v),
                "event" => f.event = Some(v),
                "status" => f.status = Some(v),
                "head_sha" => f.head_sha = Some(v.to_ascii_lowercase()),
                "created" => f.created = Some(created_range(&v)),
                _ => {}
            }
        }
        f
    }

    pub fn keeps(&self, r: &ListedRun) -> bool {
        let (status, conclusion) = listed_status(r);
        let at = r.created().map(|t| t.0 as i64);
        self.workflow.is_none_or(|w| workflow_id(r.run.repo, &r.run.workflow) == w)
            && self.actor.as_deref().is_none_or(|a| r.actor.as_ref().is_some_and(|(_, l)| l.eq_ignore_ascii_case(a)))
            && self.branch.as_deref().is_none_or(|b| branch(&r.run) == Some(b))
            && self.event.as_deref().is_none_or(|e| &*r.run.event == e)
            && self.status.as_deref().is_none_or(|s| s == status || Some(s) == conclusion)
            && self.head_sha.as_deref().is_none_or(|s| hex(&r.run.head_sha) == s)
            && self
                .created
                .is_none_or(|(from, to)| at.is_some_and(|t| from.is_none_or(|f| t >= f) && to.is_none_or(|u| t <= u)))
    }
}

fn unpercent(s: &str) -> String {
    let s = s.replace('+', " ");
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match (b[i], b.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok())) {
            (b'%', Some(x)) => {
                out.push(x);
                i += 3;
            }
            (c, _) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// GitHub's search date syntax for `created`, in milliseconds, inclusive at both ends: a bare date covers its day. A
/// value it cannot read matches nothing, as GitHub answers an empty list.
fn created_range(v: &str) -> (Option<i64>, Option<i64>) {
    const DAY: i64 = 86_400_000;
    let at = |s: &str, end: bool| -> Option<i64> {
        if let Some(t) = graftyard_wire::time::parse_iso(s) {
            return Some(t.0 as i64);
        }
        let t = graftyard_wire::time::parse_iso(&format!("{s}T00:00:00Z"))?.0 as i64;
        Some(if end { t + DAY - 1 } else { t })
    };
    let never = (Some(i64::MAX), Some(i64::MIN));
    let one = |s: &str, end| at(s, end).map_or(never, |t| (Some(t), Some(t)));
    if let Some((a, b)) = v.split_once("..") {
        let from = if a == "*" { None } else { at(a, false) };
        let to = if b == "*" { None } else { at(b, true) };
        return if (a != "*" && from.is_none()) || (b != "*" && to.is_none()) { never } else { (from, to) };
    }
    let (op, rest) = [">=", "<=", ">", "<"].iter().find_map(|o| v.strip_prefix(o).map(|r| (*o, r))).unwrap_or(("", v));
    match op {
        ">=" => (one(rest, false).0, None),
        ">" => (one(rest, true).1.map(|t| t.saturating_add(1)), None),
        "<=" => (None, one(rest, true).1),
        "<" => (None, one(rest, false).0.map(|t| t.saturating_sub(1))),
        _ => (one(rest, false).0, one(rest, true).1),
    }
}

fn listed_status(r: &ListedRun) -> (&'static str, Option<&'static str>) {
    let (mut status, conclusion) = run_status(derive_run_status(&r.jobs));
    if status == "queued" && r.jobs.iter().any(|s| matches!(s, JobState::EnvWait { .. })) {
        status = "waiting";
    }
    (status, conclusion)
}

/// A listed run as GHES's `workflow-run`, with its number, workflow id and actor.
pub fn listed_run(c: &Ctx<'_>, r: &ListedRun, actor: Option<&Value>, now: &str) -> Value {
    let created = r.created().map_or_else(|| now.to_owned(), graftyard_wire::time::iso);
    let jobs: Vec<JobRow> = Vec::new();
    let mut v = workflow_run(c, &r.run, &jobs, &created, now);
    let (status, conclusion) = listed_status(r);
    v["status"] = json!(status);
    v["conclusion"] = json!(conclusion);
    if let Some(n) = r.number {
        v["run_number"] = json!(n);
    }
    if let Some(a) = actor {
        v["actor"] = a.clone();
        v["triggering_actor"] = a.clone();
    }
    v
}

/// GHES's `workflow-run`. `created` is when the run was created (the shard's first job `since`, or the caller's).
pub fn workflow_run(c: &Ctx<'_>, run: &WorkflowRun, jobs: &[JobRow], created: &str, updated: &str) -> Value {
    let states: Vec<JobState> = jobs.iter().map(|j| j.state.clone()).collect();
    let (mut status, conclusion) = run_status(derive_run_status(&states));
    // M7-WP14's deployments: a run not started whose job waits on its environment's protection rules is GHES's
    // `waiting` [doc: GHES 3.22 `workflow-run` `status`, "waiting"]; the stored status stays `Queued`.
    if status == "queued" && states.iter().any(|s| matches!(s, JobState::EnvWait { .. })) {
        status = "waiting";
    }
    let id = run.id.0.0;
    let base = format!("{}/repos/{}/actions/runs/{id}", c.api, c.full_name);
    json!({
        "id": id,
        "name": run.workflow.rsplit('/').next().unwrap_or(&run.workflow),
        "node_id": format!("WFR_{id}"),
        "head_branch": branch(run),
        "head_sha": hex(&run.head_sha),
        "path": &*run.workflow,
        "display_title": run.workflow.rsplit('/').next().unwrap_or(&run.workflow),
        "run_number": id,
        "run_attempt": run.attempt,
        "referenced_workflows": [],
        "event": &*run.event,
        "status": status,
        "conclusion": conclusion,
        "workflow_id": workflow_id(run.repo, &run.workflow),
        "url": base,
        "html_url": format!("{}/{}/actions/runs/{id}", c.web, c.full_name),
        "pull_requests": [],
        "created_at": created,
        "updated_at": updated,
        "run_started_at": created,
        "jobs_url": format!("{base}/jobs"),
        "logs_url": format!("{base}/logs"),
        "check_suite_url": format!("{}/repos/{}/check-suites/{id}", c.api, c.full_name),
        "artifacts_url": format!("{base}/artifacts"),
        "cancel_url": format!("{base}/cancel"),
        "rerun_url": format!("{base}/rerun"),
        "previous_attempt_url": null,
        "workflow_url": format!("{}/repos/{}/actions/workflows/{}", c.api, c.full_name, workflow_id(run.repo, &run.workflow)),
        "head_commit": null,
        "repository": c.repository,
        "head_repository": c.repository,
    })
}

/// GHES's `job`. `steps` is the runner's last step report for it (`[{number, name, status, conclusion, started_at,
/// completed_at}]` in GHES's words), and `runner` the runner's id and name while one holds or held it.
pub fn job(
    c: &Ctx<'_>,
    run: &WorkflowRun,
    j: &JobRow,
    created: &str,
    steps: &[Value],
    runner: Option<(i64, &str)>,
) -> Value {
    let (status, conclusion) = job_status(&j.state);
    let id = j.spec.id.0.0;
    let first = steps.iter().find_map(|s| s["started_at"].as_str().map(str::to_owned));
    // The job's own end: a runner killed mid-step reports no end, and its last report is an earlier step's.
    let completed_at = match &j.state {
        JobState::Completed { at, .. } => Some(graftyard_wire::time::iso(*at)),
        _ => None,
    };
    let run_url = format!("{}/repos/{}/actions/runs/{}", c.api, c.full_name, run.id.0.0);
    json!({
        "id": id,
        "run_id": run.id.0.0,
        "run_url": run_url,
        "run_attempt": run.attempt,
        "node_id": format!("CR_{id}"),
        "head_sha": hex(&run.head_sha),
        "url": format!("{}/repos/{}/actions/jobs/{id}", c.api, c.full_name),
        "html_url": format!("{}/{}/actions/runs/{}/job/{id}", c.web, c.full_name, run.id.0.0),
        "status": status,
        "conclusion": conclusion,
        "created_at": created,
        "started_at": first.unwrap_or_else(|| created.to_owned()),
        "completed_at": completed_at,
        "name": &*j.spec.name,
        "steps": steps,
        "check_run_url": format!("{}/repos/{}/check-runs/{id}", c.api, c.full_name),
        "labels": j.spec.labels.iter().collect::<Vec<_>>(),
        "runner_id": runner.map(|r| r.0),
        "runner_name": runner.map(|r| r.1),
        "runner_group_id": runner.map(|_| 1),
        "runner_group_name": runner.map(|_| "Default"),
        "workflow_name": run.workflow.rsplit('/').next().unwrap_or(&run.workflow),
        "head_branch": branch(run),
    })
}

/// The runner's `WorkflowStepsUpdate` steps in GHES's words, merged into `kept` by number: its status codes are 3 (in
/// progress) and 6 (completed), its conclusions 2 (success), 3 (failure), 4 (cancelled), and 7 (skipped) [measured,
/// `tests/m4/wp3/runner-protocol.md`].
pub fn merge_steps(kept: &mut Vec<Value>, update: &Value) {
    for s in update["steps"].as_array().into_iter().flatten() {
        let Some(n) = s["number"].as_u64() else { continue };
        let status = match s["status"].as_u64() {
            Some(6) => "completed",
            Some(3) => "in_progress",
            _ => "queued",
        };
        let conclusion = match (status, s["conclusion"].as_u64()) {
            ("completed", Some(2)) => json!("success"),
            ("completed", Some(3)) => json!("failure"),
            ("completed", Some(4)) => json!("cancelled"),
            ("completed", Some(7)) => json!("skipped"),
            _ => Value::Null,
        };
        let row = json!({
            "name": s["name"], "number": n, "status": status, "conclusion": conclusion,
            "started_at": s["started_at"].as_str().map(trim_ms), "completed_at": s["completed_at"].as_str().map(trim_ms),
        });
        match kept.iter_mut().find(|k| k["number"].as_u64() == Some(n)) {
            Some(k) => *k = row,
            None => kept.push(row),
        }
    }
    kept.sort_by_key(|k| k["number"].as_u64());
}

/// `GET /_t/ui/repos/{o}/{r}/actions/runs/{id}/graph` (F62): each visible job of the run with the names of the jobs it
/// `needs:`, in the order the run created them, as the run page draws its graph. GHES 3.22's REST lists a run's jobs
/// but not their `needs`, which only the run's own `JobSpec`s keep.
pub fn graph(jobs: &[JobRow]) -> Value {
    let name = |id| jobs.iter().find(|j| j.spec.id == id).map(|j| &*j.spec.name);
    let out: Vec<Value> = visible_jobs(jobs)
        .map(|j| {
            let needs: Vec<&str> = j.spec.needs.iter().filter_map(|n| name(*n)).collect();
            json!({ "name": &*j.spec.name, "needs": needs, "job_id": j.spec.id.0.0,
                "environment": j.spec.environment.as_deref() })
        })
        .collect();
    json!({ "jobs": out })
}

/// `GET /_t/ui/repos/{o}/{r}/actions/workflows/{path}/source` (F62): a workflow file on the default branch, its `on:`
/// events, and its `workflow_dispatch` inputs in file order, or `null` without that trigger, as the run-workflow form
/// reads them. GHES 3.22's `workflow` names the file but not its triggers or inputs. An input's fields are the parser's
/// (`crate::workflow`), so a type the parser does not know reads as `string`.
pub fn workflow_source(path: &str, src: &str) -> Value {
    let parsed = crate::workflow::parse(path, src);
    let events = parsed.workflow.events.clone().unwrap_or_default();
    let dispatch = events.get("workflow_dispatch").map(|d| {
        let inputs = d["inputs"].as_object().cloned().unwrap_or_default();
        let order = crate::workflow::dispatch_input_order(src);
        let mut names: Vec<&String> = inputs.keys().collect();
        names.sort_by_key(|n| order.iter().position(|o| o == *n).unwrap_or(usize::MAX));
        let out: Vec<Value> = names
            .into_iter()
            .map(|n| {
                let mut input = inputs[n].clone();
                for (k, v) in [("description", json!("")), ("required", json!(false))] {
                    input.as_object_mut().map(|o| o.entry(k).or_insert(v));
                }
                if input.get("type").is_none() {
                    input["type"] = json!("string");
                }
                json!({ "name": n, "input": input })
            })
            .collect();
        Value::Array(out)
    });
    json!({ "path": path, "events": events.keys().collect::<Vec<_>>(), "dispatch": dispatch, "source": src })
}

/// The runner's millisecond timestamps to the second, as GitHub renders times (`graftyard_wire::time`).
fn trim_ms(t: &str) -> String {
    match t.split_once('.') {
        Some((s, _)) if t.ends_with('Z') => format!("{s}Z"),
        _ => t.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{JobId, RunId, RunnerId};
    use crate::labels::LabelSet;
    use crate::shard::JobSpec;
    use graftyard_types::{ChainId, DbId, Index, RepoId, Timestamp};

    /// GHES 3.22's required `workflow-run` and `job` fields (`web/src/api/ghes.d.ts`, the fields without `?`).
    const RUN_FIELDS: &[&str] = &[
        "id",
        "node_id",
        "head_branch",
        "head_sha",
        "path",
        "run_number",
        "event",
        "status",
        "conclusion",
        "workflow_id",
        "url",
        "html_url",
        "pull_requests",
        "created_at",
        "updated_at",
        "jobs_url",
        "logs_url",
        "check_suite_url",
        "artifacts_url",
        "cancel_url",
        "rerun_url",
        "workflow_url",
        "head_commit",
        "repository",
        "head_repository",
        "display_title",
    ];
    const JOB_FIELDS: &[&str] = &[
        "id",
        "run_id",
        "run_url",
        "node_id",
        "head_sha",
        "url",
        "html_url",
        "status",
        "conclusion",
        "created_at",
        "started_at",
        "completed_at",
        "name",
        "check_run_url",
        "labels",
        "runner_id",
        "runner_name",
        "runner_group_id",
        "runner_group_name",
        "workflow_name",
        "head_branch",
    ];

    fn row(id: i64, state: JobState) -> JobRow {
        JobRow {
            run: RunId(DbId(9)),
            spec: JobSpec {
                id: JobId(DbId(id)),
                name: "build".into(),
                labels: LabelSet::parse(["self-hosted", "linux"]).unwrap(),
                needs: Default::default(),
                matrix: Default::default(),
                environment: None,
                steps: "[]".into(),
            },
            state,
            version: 1,
        }
    }

    #[test]
    fn a_run_and_its_jobs_render_ghes_fields_and_states() {
        let run = WorkflowRun {
            id: RunId(DbId(9)),
            repo: RepoId(DbId(7)),
            workflow: ".github/workflows/ci.yml".into(),
            event: "workflow_dispatch".into(),
            head_sha: [0xab; 20],
            head_ref: "refs/heads/main".into(),
            trigger: (ChainId::Repo(RepoId(DbId(7))), Index(3)),
            attempt: 2,
            concurrency: None,
            fork: false,
        };
        let repo = json!({ "id": 7, "full_name": "o/r" });
        let c = Ctx { web: "https://h", api: "https://h/api/v3", full_name: "o/r", repository: &repo };
        let running = row(10, JobState::InProgress { runner: RunnerId(DbId(5)), lease_until: Timestamp(1) });
        let done = row(11, JobState::Completed { conclusion: Conclusion::Failure, at: Timestamp(1_763_100_000_000) });
        let r =
            workflow_run(&c, &run, &[running.clone(), done.clone()], "2026-11-14T00:00:00Z", "2026-11-14T00:01:00Z");
        for f in RUN_FIELDS {
            assert!(r.get(*f).is_some(), "workflow-run lacks {f}");
        }
        assert_eq!((r["status"].as_str(), r["conclusion"].as_str()), (Some("in_progress"), None));
        assert_eq!(r["head_branch"], "main");
        assert_eq!(r["jobs_url"], "https://h/api/v3/repos/o/r/actions/runs/9/jobs");

        // The runner's step report: one update starts step 2, the next completes it with failure and adds step 3.
        let mut steps = Vec::new();
        merge_steps(
            &mut steps,
            &json!({ "steps": [
            { "number": 2, "name": "Run make", "status": 3, "conclusion": 0, "started_at": "2026-11-14T00:00:05.120Z", "completed_at": null },
            { "number": 1, "name": "Set up job", "status": 6, "conclusion": 2, "started_at": "2026-11-14T00:00:04.000Z", "completed_at": "2026-11-14T00:00:05.000Z" } ]}),
        );
        merge_steps(
            &mut steps,
            &json!({ "steps": [
            { "number": 2, "name": "Run make", "status": 6, "conclusion": 3, "started_at": "2026-11-14T00:00:05.120Z", "completed_at": "2026-11-14T00:00:09.900Z" },
            { "number": 3, "name": "Complete job", "status": 6, "conclusion": 7, "started_at": "2026-11-14T00:00:10Z", "completed_at": "2026-11-14T00:00:10Z" } ]}),
        );
        let nums: Vec<u64> = steps.iter().map(|s| s["number"].as_u64().unwrap()).collect();
        assert_eq!(nums, [1, 2, 3]);
        assert_eq!(
            (steps[1]["status"].as_str(), steps[1]["conclusion"].as_str()),
            (Some("completed"), Some("failure"))
        );
        assert_eq!(steps[1]["completed_at"], "2026-11-14T00:00:09Z");
        assert_eq!(steps[2]["conclusion"], "skipped");

        let j = job(&c, &run, &running, "2026-11-14T00:00:00Z", &steps[..1], Some((5, "r-5")));
        for f in JOB_FIELDS {
            assert!(j.get(*f).is_some(), "job lacks {f}");
        }
        assert_eq!((j["status"].as_str(), j["completed_at"].as_str()), (Some("in_progress"), None));
        assert_eq!((j["run_id"].as_i64(), j["run_attempt"].as_u64()), (Some(9), Some(2)));
        assert_eq!(j["started_at"], "2026-11-14T00:00:04Z");
        assert_eq!(j["labels"], json!(["linux", "self-hosted"]));
        let k = job(&c, &run, &done, "2026-11-14T00:00:00Z", &[], None);
        assert_eq!((k["status"].as_str(), k["conclusion"].as_str()), (Some("completed"), Some("failure")));
        assert_eq!(k["completed_at"], graftyard_wire::time::iso(Timestamp(1_763_100_000_000)));
        assert!(k["runner_id"].is_null());
        // A job whose needs are unmet is GHES's `waiting`; one matched but not acquired is still `queued`.
        assert_eq!(job_status(&JobState::Pending { needs: Default::default() }).0, "waiting");
        assert_eq!(
            job_status(&JobState::Assigned { runner: RunnerId(DbId(5)), lease_until: Timestamp(1) }).0,
            "queued"
        );

        // `agent-ci`: a run held for approval reads as GitHub's run awaiting approval, with no jobs listed; once its
        // jobs are released it reads as any other.
        let held = [row(12, JobState::Held { needs: Default::default(), since: Timestamp(1) })];
        let h = workflow_run(&c, &run, &held, "2026-11-14T00:00:00Z", "2026-11-14T00:00:00Z");
        assert_eq!((h["status"].as_str(), h["conclusion"].as_str()), (Some("completed"), Some("action_required")));
        assert_eq!(visible_jobs(&held).count(), 0);
        let both = [done.clone(), held[0].clone()];
        assert_eq!(visible_jobs(&both).map(|j| j.spec.id).collect::<Vec<_>>(), [done.spec.id]);

        // `secrets-wait` (0x15.14): a job waiting for `AgentGate` is listed and reads GHES's `waiting`, as a job waiting
        // on a protection rule does, and its run reads `queued` beside a job not started yet, `in_progress` beside a
        // running one. The job's body is written for `crates/api/gh/validate.py` when `GRAFTYARD_REPLIES` is set.
        let wait = row(13, JobState::SecretsWait { needs: Default::default(), since: Timestamp(1), head: [7; 20] });
        let w = job(&c, &run, &wait, "2026-11-14T00:00:00Z", &[], None);
        assert_eq!((w["status"].as_str(), w["conclusion"].as_str()), (Some("waiting"), None));
        assert!(w["started_at"].is_string() && w["completed_at"].is_null() && w["runner_id"].is_null());
        assert_eq!(visible_jobs(std::slice::from_ref(&wait)).count(), 1);
        let r = workflow_run(&c, &run, std::slice::from_ref(&wait), "2026-11-14T00:00:00Z", "2026-11-14T00:00:00Z");
        assert_eq!((r["status"].as_str(), r["conclusion"].as_str()), (Some("queued"), None));
        let r2 =
            workflow_run(&c, &run, &[running.clone(), wait.clone()], "2026-11-14T00:00:00Z", "2026-11-14T00:00:00Z");
        assert_eq!(r2["status"], "in_progress");
        if let Ok(dir) = std::env::var("GRAFTYARD_REPLIES") {
            let v = json!({ "method": "GET", "path": "/repos/{owner}/{repo}/actions/jobs/{job_id}", "status": 200, "body": w });
            std::fs::write(format!("{dir}/secrets-wait-job.rest.json"), serde_json::to_vec_pretty(&v).unwrap())
                .unwrap();
        }
    }

    /// F415: a workflow's id is one per (repository, path), under 2^53, and every run of the file names it; the runs
    /// list's filters read GitHub's syntax: a bare `created` date covers its whole day and `>` excludes it, `status`
    /// matches a conclusion too, and `actor` ignores case.
    #[test]
    fn workflow_ids_and_run_filters_follow_ghes() {
        let (a, b) = (
            workflow_id(RepoId(DbId(7)), ".github/workflows/ci.yml"),
            workflow_id(RepoId(DbId(8)), ".github/workflows/ci.yml"),
        );
        assert!(a > 0 && a < 1 << 53 && b > 0 && b < 1 << 53);
        assert_ne!(a, b, "the same file in another repository is another workflow");
        assert_ne!(a, workflow_id(RepoId(DbId(7)), ".github/workflows/cd.yml"));
        let day = graftyard_wire::time::parse_iso("2026-12-19T00:00:00Z").unwrap().0;
        let listed = |path: &str, at: u64, c: Option<Conclusion>, login: &str| ListedRun {
            run: WorkflowRun {
                id: RunId(DbId(9)),
                repo: RepoId(DbId(7)),
                workflow: path.into(),
                event: "push".into(),
                head_sha: [0xab; 20],
                head_ref: "refs/heads/main".into(),
                trigger: (ChainId::Repo(RepoId(DbId(7))), Index(3)),
                attempt: 1,
                concurrency: None,
                fork: false,
            },
            number: Some(4),
            actor: Some((graftyard_types::AccountId(DbId(41)), login.into())),
            jobs: vec![match c {
                Some(conclusion) => JobState::Completed { conclusion, at: Timestamp(at) },
                None => JobState::Queued { labels: LabelSet::parse(["x"]).unwrap(), since: Timestamp(at) },
            }],
        };
        let late = listed(".github/workflows/ci.yml", day + 86_399_000, Some(Conclusion::Failure), "Octocat");
        let next = listed(".github/workflows/ci.yml", day + 86_400_000, None, "hubot");
        let keeps = |q: &str, r: &ListedRun| RunFilter::parse(q).keeps(r);
        assert!(keeps("created=2026-12-19", &late) && !keeps("created=2026-12-19", &next));
        assert!(!keeps("created=%3E2026-12-19", &late) && keeps("created=%3E2026-12-19", &next));
        assert!(keeps("created=2026-12-18..2026-12-19", &late) && !keeps("created=2026-12-18..2026-12-19", &next));
        assert!(!keeps("created=yesterday", &late), "an unreadable date matches nothing");
        assert!(keeps("status=failure", &late) && keeps("status=completed", &late) && !keeps("status=failure", &next));
        assert!(keeps("status=queued", &next));
        assert!(keeps("actor=octocat", &late) && !keeps("actor=octocat", &next));
        assert!(keeps("branch=main&event=push", &late) && !keeps("branch=dev", &late));
        assert!(keeps(&format!("head_sha={}", "AB".repeat(20)), &late));
        let w = RunFilter { workflow: Some(a), ..RunFilter::default() };
        assert!(w.keeps(&late) && !RunFilter { workflow: Some(b), ..RunFilter::default() }.keeps(&late));
        let repo = json!({ "id": 7 });
        let c = Ctx { web: "https://h", api: "https://h/api/v3", full_name: "o/r", repository: &repo };
        // The edge passes `graftyard_api::wire::account_json`, GHES's `simple-user`.
        let u = |k: &str| format!("https://h/api/v3/users/Octocat/{k}");
        let octocat = json!({ "login": "Octocat", "id": 41, "node_id": "MDQ6VXNlcjQx",
            "avatar_url": "https://h/identicons/Octocat.png", "gravatar_id": "", "url": "https://h/api/v3/users/Octocat",
            "html_url": "https://h/Octocat", "followers_url": u("followers"), "following_url": u("following{/other_user}"),
            "gists_url": u("gists{/gist_id}"), "starred_url": u("starred{/owner}{/repo}"),
            "subscriptions_url": u("subscriptions"), "organizations_url": u("orgs"), "repos_url": u("repos"),
            "events_url": u("events{/privacy}"), "received_events_url": u("received_events"), "type": "User",
            "site_admin": false });
        let v = listed_run(&c, &late, Some(&octocat), "2026-12-20T00:00:00Z");
        assert_eq!((v["run_number"].as_u64(), v["workflow_id"].as_i64()), (Some(4), Some(a)));
        assert_eq!((v["status"].as_str(), v["conclusion"].as_str()), (Some("completed"), Some("failure")));
        assert_eq!(v["workflow_url"], format!("https://h/api/v3/repos/o/r/actions/workflows/{a}"));
        assert_eq!(v["created_at"], "2026-12-19T23:59:59Z");
        assert_eq!(v["actor"]["login"], "Octocat");
        let wf = workflow(&c, RepoId(DbId(7)), ".github/workflows/ci.yml", "CI", true, "2026-12-19T00:00:00Z");
        assert_eq!((wf["id"].as_i64(), wf["state"].as_str()), (Some(a), Some("active")));
        assert_eq!(wf["badge_url"], "https://h/o/r/workflows/ci.yml/badge.svg");
    }

    /// F62's run graph: `needs` named by each job's name, and a held job's absence; and the run-workflow form's
    /// inputs in the order the file writes them, which the parser's map does not keep.
    #[test]
    fn the_graph_names_needs_and_the_source_keeps_input_order() {
        let mut build = row(1, JobState::InProgress { runner: RunnerId(DbId(5)), lease_until: Timestamp(1) });
        build.spec.name = "build".into();
        let mut test = row(2, JobState::Pending { needs: Default::default() });
        test.spec.name = "test (linux)".into();
        test.spec.needs = [JobId(DbId(1))].into_iter().collect();
        let mut deploy = row(3, JobState::Pending { needs: Default::default() });
        deploy.spec.name = "deploy".into();
        deploy.spec.needs = [JobId(DbId(2)), JobId(DbId(1))].into_iter().collect();
        deploy.spec.environment = Some("production".into());
        let held = row(4, JobState::Held { needs: Default::default(), since: Timestamp(1) });
        let g = graph(&[build, test, deploy, held]);
        assert_eq!(
            g,
            json!({ "jobs": [
                { "name": "build", "needs": [], "job_id": 1, "environment": null },
                { "name": "test (linux)", "needs": ["build"], "job_id": 2, "environment": null },
                { "name": "deploy", "needs": ["test (linux)", "build"], "job_id": 3, "environment": "production" },
            ] })
        );

        let src = "on:\n  push:\n  workflow_dispatch:\n    inputs:\n      zone:\n        type: choice\n        options: [a, b]\n        required: true\n      dry:\n        type: boolean\n        default: true\n      note:\n        description: why\njobs:\n  x:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo\n";
        let s = workflow_source(".github/workflows/d.yml", src);
        assert_eq!(s["events"], json!(["push", "workflow_dispatch"]));
        let names: Vec<&str> = s["dispatch"].as_array().unwrap().iter().map(|d| d["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["zone", "dry", "note"], "file order, not sorted");
        assert_eq!(
            s["dispatch"][0]["input"],
            json!({ "type": "choice", "options": ["a", "b"], "required": true, "description": "" })
        );
        assert_eq!(s["dispatch"][1]["input"]["default"], json!(true));
        assert_eq!(s["dispatch"][2]["input"], json!({ "type": "string", "description": "why", "required": false }));
        assert_eq!(s["source"], src);
        let plain = workflow_source("ci.yml", "on: [push]\njobs:\n  x:\n    runs-on: a\n    steps:\n      - run: b\n");
        assert_eq!(plain["dispatch"], Value::Null);
    }
}
