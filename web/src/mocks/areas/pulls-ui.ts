import { createOpenApiHttp } from "openapi-msw";
import { UI_BASE, type UiPaths } from "@/areas/pulls/ui-api";
import { gate, notFound } from "../http";
import { db } from "./core-db";
import { commitsOf, extra, requirementsView, sync, threadStates } from "./pulls-db";

// The private /_t/ui routes behind the pull request pages (see web/src/areas/pulls/ui-api.ts).

const ui = createOpenApiHttp<UiPaths>({ baseUrl: UI_BASE });

function find(params: { owner: string; repo: string; pull_number: string }) {
  const state = db.state(params.owner, params.repo);
  const pr = state?.pulls.find((p) => p.number === Number(params.pull_number));
  if (!state || !pr) return undefined;
  sync(state, pr);
  return { state, pr };
}

export const handlers = [
  // The edge serves the diff and the commits here, from the git cache, not REST's
  // paginated pulls/{n}/files and pulls/{n}/commits.
  ui.get("/repos/{owner}/{repo}/pulls/{pull_number}/files", async ({ params, response }) => {
    const fault = await gate("files");
    if (fault) return response.untyped(fault);
    const files = db.state(params.owner, params.repo)?.files.get(Number(params.pull_number));
    return files ? response(200).json(files) : response.untyped(notFound());
  }),

  ui.get("/repos/{owner}/{repo}/pulls/{pull_number}/commits", async ({ params, response }) => {
    const fault = await gate("pulls-commits");
    if (fault) return response.untyped(fault);
    const ctx = find(params);
    if (!ctx) return response.untyped(notFound());
    return response(200).json(commitsOf(ctx.state, ctx.pr));
  }),

  ui.get("/repos/{owner}/{repo}/pulls/{pull_number}/events", async ({ params, response }) => {
    const fault = await gate("pulls-events");
    if (fault) return response.untyped(fault);
    const ctx = find(params);
    if (!ctx) return response.untyped(notFound());
    return response(200).json(extra(ctx.state, ctx.pr.number).events);
  }),

  ui.get(
    "/repos/{owner}/{repo}/pulls/{pull_number}/merge-requirements",
    async ({ params, response }) => {
      const fault = await gate("pulls-requirements");
      if (fault) return response.untyped(fault);
      const ctx = find(params);
      if (!ctx) return response.untyped(notFound());
      return response(200).json(requirementsView(ctx.state, ctx.pr));
    },
  ),

  ui.get("/repos/{owner}/{repo}/pulls/{pull_number}/threads", async ({ params, response }) => {
    const fault = await gate("pulls-threads");
    if (fault) return response.untyped(fault);
    const ctx = find(params);
    if (!ctx) return response.untyped(notFound());
    return response(200).json(threadStates(extra(ctx.state, ctx.pr.number)));
  }),
];
