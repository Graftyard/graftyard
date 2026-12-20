import { mocksReady } from "@/mocks/browser";
import { ApiError, WEB_HEADER } from "./client";
import persisted from "./persisted.json";

// GraphQL goes out only as persisted documents: the operation name, its variables, and
// the hash of its text in src/api/persisted.json, which the edge embeds and looks up.
// web/scripts/check-persisted.mjs checks each hash against its text.

export type Operation = keyof typeof persisted;

export type PullMergeState = {
  repository: {
    pullRequest: {
      mergeable: "MERGEABLE" | "CONFLICTING" | "UNKNOWN";
      mergeStateStatus:
        | "BEHIND"
        | "BLOCKED"
        | "CLEAN"
        | "DIRTY"
        | "DRAFT"
        | "HAS_HOOKS"
        | "UNKNOWN"
        | "UNSTABLE";
      reviewDecision: "APPROVED" | "CHANGES_REQUESTED" | "REVIEW_REQUIRED" | null;
      headRefOid: string;
    } | null;
  } | null;
};

export type RollupContext =
  | { __typename: "CheckRun"; status: string; conclusion: string | null }
  | { __typename: "StatusContext"; state: string };

export type PullSummaryNode = {
  number: number;
  reviewDecision: "APPROVED" | "CHANGES_REQUESTED" | "REVIEW_REQUIRED" | null;
  totalCommentsCount: number | null;
  statusCheckRollup: { contexts: { nodes: RollupContext[] } } | null;
};

// The pull request list's review and check badges (F62): the newest 100, as the REST list reads them.
export type PullSummaries = { repository: { pullRequests: { nodes: PullSummaryNode[] } } | null };

// The draft and thread mutations' payloads, of which the pages read nothing: they refresh after.
type Done = Record<string, unknown>;

type Results = {
  PullMergeState: PullMergeState;
  PullSummaries: PullSummaries;
  SetDraft: Done;
  SetReady: Done;
  ResolveThread: Done;
  UnresolveThread: Done;
};

export type PersistedRequest = {
  operationName: Operation;
  variables: Record<string, unknown>;
  extensions: { persistedQuery: { version: 1; sha256Hash: string } };
};

type Reply<T> = { data?: T | null; errors?: { message: string }[] };

export async function graphql<O extends Operation>(
  operationName: O,
  variables: Record<string, unknown>,
  signal?: AbortSignal,
): Promise<Results[O]> {
  await mocksReady();
  const body: PersistedRequest = {
    operationName,
    variables,
    extensions: { persistedQuery: { version: 1, sha256Hash: persisted[operationName].sha256 } },
  };
  const response = await fetch("/api/graphql", {
    method: "POST",
    headers: { "content-type": "application/json", accept: "application/json", ...WEB_HEADER },
    body: JSON.stringify(body),
    signal,
  });
  const reply = (await response.json().catch(() => undefined)) as Reply<Results[O]> | undefined;
  const retryAfter = response.headers.get("retry-after");
  if (!response.ok) throw new ApiError(response.status, reply, retryAfter);
  if (reply?.errors?.length)
    throw new ApiError(response.status, { message: reply.errors[0].message }, retryAfter);
  if (!reply?.data) throw new ApiError(response.status, { message: "No data" }, retryAfter);
  return reply.data;
}
