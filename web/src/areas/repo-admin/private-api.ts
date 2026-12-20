import createClient from "openapi-fetch";
import { waitForMocks, type Schemas } from "@/api/client";

// The private /_t/ui paths repository administration reads where GHES 3.22's REST API has
// no route: branch protection is per branch with no list of rules (GHES's own UI reads
// GraphQL's branchProtectionRules), and the API lists the installation of one
// authenticated app, not every app on a repository.
// Types follow openapi-typescript's shape so openapi-fetch and openapi-msw check them.

type RepoPath = { owner: string; repo: string };
type Json<T> = { content: { "application/json": T } };
type Invalid = Json<Schemas["validation-error"]>;

// One branch protection rule: the pattern, what it requires, and the branches it covers.
export type ProtectionRule = {
  pattern: string;
  protection: Schemas["branch-protection"];
  matching_branches: string[];
};

export type UiPaths = {
  "/repos/{owner}/{repo}/protection-rules": {
    get: {
      parameters: { path: RepoPath };
      responses: { 200: Json<ProtectionRule[]> };
    };
  };
  "/repos/{owner}/{repo}/installations": {
    get: {
      parameters: { path: RepoPath };
      responses: { 200: Json<Schemas["installation"][]>; 422: Invalid };
    };
  };
};

export const ui = createClient<UiPaths>({ baseUrl: "/_t/ui" });
ui.use(waitForMocks);
