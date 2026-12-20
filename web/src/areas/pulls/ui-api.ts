import createClient from "openapi-fetch";
import { waitForMocks, type Schemas } from "@/api/client";
import type { Requirement } from "./merge-rules";

// The private /_t/ui API the pull request pages read where GHES REST has no route: the
// diff and commits from the git cache, the PR-only timeline events, each review thread's
// state, and the merge requirements. The list's review and check badges, draft state and
// thread resolution go through GraphQL (src/api/graphql.ts). Hand-typed in
// openapi-typescript's shape, so the client and the mock agree on one contract.

type User = Schemas["simple-user"];
type Json<T> = { content: { "application/json": T } };
type Res<T> = { headers: { [name: string]: unknown } } & Json<T>;
type Params<P> = { query?: never; header?: never; path: P; cookie?: never };

type Get<P, R> = { parameters: Params<P>; requestBody?: never; responses: { 200: Res<R> } };

type RepoPath = { owner: string; repo: string };
type PullPath = RepoPath & { pull_number: number };

type Base = { id: number; actor: User; created_at: string };

// Events GHES puts on a pull request's timeline that the issue timeline does not own.
export type PullEvent = Base &
  (
    | { event: "merged"; commit_id: string; merge_method: MergeMethod | null; base_ref: string }
    | { event: "closed" | "reopened" | "ready_for_review" | "convert_to_draft" }
    | { event: "renamed"; rename: { from: string; to: string } }
    | { event: "base_ref_changed"; base: { from: string; to: string } }
    | { event: "head_ref_deleted" | "head_ref_restored"; ref: string }
    | { event: "branch_updated"; commit_id: string; base_ref: string }
    | {
        event: "review_requested" | "review_request_removed";
        requested_reviewer: User | null;
        requested_team: { slug: string; name: string } | null;
      }
    | { event: "review_dismissed"; review_id: number; dismissal_message: string; reviewer: User }
  );

export type MergeMethod = "merge" | "squash" | "rebase";

// The base branch's protection as it applies to one pull request, evaluated by the
// rules in merge-rules.ts.
export type MergeRequirements = {
  mergeable_state: string;
  requirements: Requirement[];
  required_checks: string[];
  required_approvals: number;
  strict: boolean;
  behind_by: number;
  head_exists: boolean;
};

// `node_id` is the thread's GraphQL id, which resolveReviewThread takes.
export type ThreadState = {
  root_id: number;
  node_id: string;
  resolved: boolean;
  resolved_by: User | null;
};

export type DraftComment = {
  path: string;
  body: string;
  line: number;
  side: "LEFT" | "RIGHT";
  start_line?: number;
  start_side?: "LEFT" | "RIGHT";
};

export type UiPaths = {
  // The diff from the merge base and the commits, oldest first, in their GHES shapes.
  "/repos/{owner}/{repo}/pulls/{pull_number}/files": {
    get: Get<PullPath, Schemas["diff-entry"][]>;
  };
  "/repos/{owner}/{repo}/pulls/{pull_number}/commits": { get: Get<PullPath, Schemas["commit"][]> };
  "/repos/{owner}/{repo}/pulls/{pull_number}/events": { get: Get<PullPath, PullEvent[]> };
  "/repos/{owner}/{repo}/pulls/{pull_number}/threads": { get: Get<PullPath, ThreadState[]> };
  "/repos/{owner}/{repo}/pulls/{pull_number}/merge-requirements": {
    get: Get<PullPath, MergeRequirements>;
  };
};

export const UI_BASE = "/_t/ui";

export const ui = createClient<UiPaths>({ baseUrl: UI_BASE });
ui.use(waitForMocks);
