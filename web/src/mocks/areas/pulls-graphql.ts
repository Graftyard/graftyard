import { http, HttpResponse } from "msw";
import type { PersistedRequest, PullMergeState, PullSummaries, RollupContext } from "@/api/graphql";
import persisted from "@/api/persisted.json";
import { gate } from "../http";
import { db } from "./core-db";
import {
  addEvent,
  eventBase,
  extra,
  reviewDecision,
  sync,
  threadStates,
  touch,
  viewer,
} from "./pulls-db";

// POST /api/graphql, persisted documents only, as the edge serves it. openapi-msw is
// REST-only, so this uses msw's own http. The first PullMergeState read of each pull
// request answers UNKNOWN, as GHES does while it computes the test merge, so the merge
// box's polling runs. PullSummaries is the list's badges; SetDraft and SetReady are
// convertPullRequestToDraft and markPullRequestReadyForReview, and ResolveThread and
// UnresolveThread the review thread mutations, each by node id.

const asked = new Set<string>();

const STATES = new Set([
  "BEHIND",
  "BLOCKED",
  "CLEAN",
  "DIRTY",
  "DRAFT",
  "HAS_HOOKS",
  "UNKNOWN",
  "UNSTABLE",
]);

type Pr = NonNullable<NonNullable<PullMergeState["repository"]>["pullRequest"]>;

const fail = (message: string) => HttpResponse.json({ data: null, errors: [{ message }] });

export const handlers = [
  http.post("/api/graphql", async ({ request }) => {
    const fault = await gate("graphql");
    if (fault) return fault;
    const body = (await request.json()) as PersistedRequest;
    const hash = body.extensions?.persistedQuery?.sha256Hash;
    const doc = Object.entries(persisted).find(([, d]) => d.sha256 === hash);
    if (!doc) return fail("PersistedQueryNotFound");
    const op = doc[0];
    if (op === "PullSummaries") return summaries(body.variables as { owner: string; name: string });
    if (op === "SetDraft" || op === "SetReady")
      return setDraft(String(body.variables.id), op === "SetDraft");
    if (op === "ResolveThread" || op === "UnresolveThread")
      return resolve(String(body.variables.id), op === "ResolveThread");
    if (op !== "PullMergeState") return fail(`Unknown operation ${op}`);
    const { owner, name, number } = body.variables as {
      owner: string;
      name: string;
      number: number;
    };
    const state = db.state(owner, name);
    const pr = state?.pulls.find((p) => p.number === number);
    if (!state || !pr) return HttpResponse.json({ data: { repository: null } });
    sync(state, pr);
    const key = `${owner}/${name}#${number}`;
    const first = !asked.has(key);
    asked.add(key);
    const computed = pr.state === "open" && !first && pr.mergeable !== null;
    const status = pr.mergeable_state.toUpperCase();
    const data: PullMergeState = {
      repository: {
        pullRequest: {
          mergeable: !computed ? "UNKNOWN" : pr.mergeable ? "MERGEABLE" : "CONFLICTING",
          mergeStateStatus: (computed && STATES.has(status)
            ? status
            : "UNKNOWN") as Pr["mergeStateStatus"],
          reviewDecision: reviewDecision(state, pr),
          headRefOid: pr.head.sha,
        },
      },
    };
    return HttpResponse.json({ data });
  }),
];

function summaries({ owner, name }: { owner: string; name: string }) {
  const state = db.state(owner, name);
  if (!state) return HttpResponse.json({ data: { repository: null } });
  const nodes = [...state.pulls]
    .sort((a, b) => b.number - a.number)
    .slice(0, 100)
    .map((pr) => {
      const contexts: RollupContext[] = db.checkRuns(pr.head.sha).map((r) => ({
        __typename: "CheckRun",
        status: r.status.toUpperCase(),
        conclusion: r.conclusion?.toUpperCase() ?? null,
      }));
      return {
        number: pr.number,
        reviewDecision: reviewDecision(state, pr),
        totalCommentsCount: pr.comments + pr.review_comments,
        statusCheckRollup: contexts.length ? { contexts: { nodes: contexts } } : null,
      };
    });
  const data: PullSummaries = { repository: { pullRequests: { nodes } } };
  return HttpResponse.json({ data });
}

function pullByNode(id: string) {
  for (const repo of db.repos()) {
    const state = db.state(repo.owner.login, repo.name);
    const pr = state?.pulls.find((p) => p.node_id === id);
    if (state && pr) return { state, pr };
  }
  return undefined;
}

function setDraft(id: string, draft: boolean) {
  const found = pullByNode(id);
  if (!found) return fail("Could not resolve to a node with that global id.");
  const { state, pr } = found;
  if (pr.state !== "open") return fail("Pull request is not open");
  if (pr.draft !== draft) {
    pr.draft = draft;
    const issue = state.issues.find((i) => i.number === pr.number);
    if (issue) issue.draft = draft;
    addEvent(state, pr.number, {
      ...eventBase(),
      event: draft ? "convert_to_draft" : "ready_for_review",
    });
    touch(state, pr);
    sync(state, pr);
  }
  const field = draft ? "convertPullRequestToDraft" : "markPullRequestReadyForReview";
  return HttpResponse.json({ data: { [field]: { pullRequest: { isDraft: draft } } } });
}

function resolve(id: string, resolved: boolean) {
  for (const repo of db.repos()) {
    const state = db.state(repo.owner.login, repo.name);
    for (const pr of state?.pulls ?? []) {
      const e = extra(state!, pr.number);
      const t = threadStates(e).find((x) => x.node_id === id);
      if (!t) continue;
      const next = { ...t, resolved, resolved_by: resolved ? viewer : null };
      e.threads.set(t.root_id, next);
      const field = resolved ? "resolveReviewThread" : "unresolveReviewThread";
      return HttpResponse.json({ data: { [field]: { thread: { id, isResolved: resolved } } } });
    }
  }
  return fail("Could not resolve to a node with that global id.");
}
