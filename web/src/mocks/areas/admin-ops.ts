import { HttpResponse } from "msw";
import { createOpenApiHttp } from "openapi-msw";
import type { Schemas } from "@/api/client";
import { GRAFTYARD_BASE, type GraftyardPaths } from "@/areas/agents/api";
import { addAgentApp, agentApps } from "./agents-db";
import { gate, http, notFound, page, unprocessable } from "../http";
import { db as core } from "./core-db";
import { findOrg } from "./admin-db";
import {
  archiveBytes,
  archiveGone,
  deleteArchive,
  findMigration,
  installApps,
  isLocked,
  listMigrations,
  migrationState,
  migrationView,
  releaseEntries,
  startMigration,
  unlock,
} from "./admin-ops-db";

// Migrations and the two Graftyard site-admin paths.

const graftyard = createOpenApiHttp<GraftyardPaths>({ baseUrl: GRAFTYARD_BASE });
const DOCS = "https://docs.github.com/enterprise-server@3.22/rest";

const MIGRATION_OPTIONS = [
  "lock_repositories",
  "exclude_metadata",
  "exclude_git_data",
  "exclude_attachments",
  "exclude_releases",
  "exclude_owner_projects",
  "org_metadata_only",
] as const;

type MigrationBody = { repositories: string[] } & Partial<
  Record<(typeof MIGRATION_OPTIONS)[number], boolean>
> & {
    exclude?: "repositories"[];
  };

function migrationInput(owner: string, body: MigrationBody) {
  const names = body.repositories ?? [];
  if (!names.length && !body.org_metadata_only) {
    return { error: unprocessable("Migration", "repositories", "missing_field") };
  }
  const repos = names.map((n) =>
    core
      .repos()
      .find(
        (r) => r.full_name.toLowerCase() === (n.includes("/") ? n : `${owner}/${n}`).toLowerCase(),
      ),
  );
  if (repos.some((r) => !r))
    return { error: unprocessable("Migration", "repositories", "invalid") };
  const options = Object.fromEntries(MIGRATION_OPTIONS.map((k) => [k, !!body[k]])) as Record<
    (typeof MIGRATION_OPTIONS)[number],
    boolean
  >;
  return { repos: repos.map((r) => r!), options: { ...options, exclude: body.exclude } };
}

const strip = (m: ReturnType<typeof migrationView>, exclude: string | null) =>
  exclude === "repositories" ? { ...m, repositories: [] } : m;

const archive = (bytes: Uint8Array, guid: string) =>
  new HttpResponse(bytes, {
    status: 200,
    headers: {
      "Content-Type": "application/gzip",
      "Content-Disposition": `attachment; filename="migration-${guid}.tar.gz"`,
    },
  });

export const handlers = [
  // ---- Org migrations ----
  http.get("/orgs/{org}/migrations", async ({ params, query, response }) => {
    const fault = await gate("admin-migrations");
    if (fault) return response.untyped(fault);
    if (!findOrg(params.org)) return response.untyped(notFound());
    const list = listMigrations("org", params.org).map((m) =>
      strip(migrationView(m), query.get("exclude")),
    );
    return response(200).json(page(list, query));
  }),

  http.post("/orgs/{org}/migrations", async ({ params, request, response }) => {
    const fault = await gate("admin-migration-start");
    if (fault) return response.untyped(fault);
    if (!findOrg(params.org)) return response.untyped(notFound());
    const input = migrationInput(params.org, await request.json());
    if (input.error) return response.untyped(input.error);
    return response(201).json(
      migrationView(startMigration("org", params.org, input.repos, input.options)),
    );
  }),

  http.get("/orgs/{org}/migrations/{migration_id}", async ({ params, query, response }) => {
    const fault = await gate("admin-migration");
    if (fault) return response.untyped(fault);
    const m = findMigration("org", params.org, Number(params.migration_id));
    return m
      ? response(200).json(strip(migrationView(m), query.get("exclude")))
      : response.untyped(notFound());
  }),

  http.get("/orgs/{org}/migrations/{migration_id}/archive", async ({ params, response }) => {
    const fault = await gate("admin-migration-archive");
    if (fault) return response.untyped(fault);
    const m = findMigration("org", params.org, Number(params.migration_id));
    if (!m || archiveGone(m) || migrationState(m) !== "exported")
      return response.untyped(notFound());
    // GHES redirects to a signed storage URL; the mock serves the bytes directly.
    return response.untyped(archive(archiveBytes(m), m.record.guid));
  }),

  http.delete("/orgs/{org}/migrations/{migration_id}/archive", async ({ params, response }) => {
    const fault = await gate("admin-migration-archive-delete");
    if (fault) return response.untyped(fault);
    const m = findMigration("org", params.org, Number(params.migration_id));
    if (!m || archiveGone(m) || migrationState(m) !== "exported")
      return response.untyped(notFound());
    deleteArchive(m);
    return response(204).empty();
  }),

  http.get(
    "/orgs/{org}/migrations/{migration_id}/repositories",
    async ({ params, query, response }) => {
      const fault = await gate("admin-migration");
      if (fault) return response.untyped(fault);
      const m = findMigration("org", params.org, Number(params.migration_id));
      return m
        ? response(200).json(page(m.record.repositories.map(minimal), query))
        : response.untyped(notFound());
    },
  ),

  http.delete(
    "/orgs/{org}/migrations/{migration_id}/repos/{repo_name}/lock",
    async ({ params, response }) => {
      const fault = await gate("admin-migration-unlock");
      if (fault) return response.untyped(fault);
      const m = findMigration("org", params.org, Number(params.migration_id));
      if (
        !m ||
        !m.record.repositories.some((r) => r.name === params.repo_name) ||
        !isLocked(m, params.repo_name)
      ) {
        return response.untyped(notFound());
      }
      unlock(m, params.repo_name);
      return response(204).empty();
    },
  ),

  // ---- The viewer's own migrations ----
  http.get("/user/migrations", async ({ query, response }) => {
    const fault = await gate("admin-user-migrations");
    if (fault) return response.untyped(fault);
    return response(200).json(
      page(
        listMigrations("user", "mira").map((m) => migrationView(m)),
        query,
      ),
    );
  }),

  http.post("/user/migrations", async ({ request, response }) => {
    const fault = await gate("admin-user-migration-start");
    if (fault) return response.untyped(fault);
    const input = migrationInput("mira", await request.json());
    if (input.error) return response.untyped(input.error);
    return response(201).json(
      migrationView(startMigration("user", "mira", input.repos, input.options)),
    );
  }),

  http.get("/user/migrations/{migration_id}/archive", async ({ params, response }) => {
    const fault = await gate("admin-user-migration-archive");
    if (fault) return response.untyped(fault);
    const m = findMigration("user", "mira", Number(params.migration_id));
    if (!m || migrationState(m) !== "exported") return response.untyped(notFound());
    return response.untyped(archive(archiveBytes(m), m.record.guid));
  }),

  http.get("/user/migrations/{migration_id}/repositories", async ({ params, query, response }) => {
    const fault = await gate("admin-user-migrations");
    if (fault) return response.untyped(fault);
    const m = findMigration("user", "mira", Number(params.migration_id));
    return m
      ? response(200).json(page(m.record.repositories.map(minimal), query))
      : response.untyped(notFound());
  }),

  // ---- Graftyard: agent apps ----
  graftyard.get("/agents/apps", async ({ response }) => {
    const fault = await gate("agents-apps");
    if (fault) return response.untyped(fault);
    return response(200).json(agentApps.map((a) => a.row).sort((a, b) => a.app_id - b.app_id));
  }),

  graftyard.put("/agents/apps/{app_id}", async ({ params, request, response }) => {
    const fault = await gate("agents-app-save");
    if (fault) return response.untyped(fault);
    const appId = Number(params.app_id);
    const app = installApps.find((a) => a.app_id === appId);
    if (!app) return response.untyped(notFound());
    const body = await request.json();
    if (!["graftyard_run", "third_party", "mcp"].includes(body.kind)) {
      return response(422).json(error("AgentApp", "kind", "invalid"));
    }
    if (body.kind !== "third_party" && !app.owned) {
      return response(422).json({
        ...error("AgentApp", "kind", "invalid"),
        message: `${body.kind} is only for an App this install owns. ${app.slug} is not one.`,
      });
    }
    const confine = body.confine?.trim() || null;
    if (confine && !/^refs\/heads\/[\w./*-]+$/.test(confine)) {
      return response(422).json(error("AgentApp", "confine", "invalid"));
    }
    const row = { app_id: appId, slug: app.slug, kind: body.kind, confine };
    const rec = agentApps.find((a) => a.row.app_id === appId);
    if (rec) rec.row = row;
    else addAgentApp(row, app.name, app.description, app.owned);
    return response(200).json(row);
  }),

  graftyard.delete("/agents/apps/{app_id}", async ({ params, response }) => {
    const fault = await gate("agents-app-delete");
    if (fault) return response.untyped(fault);
    const i = agentApps.findIndex((a) => a.row.app_id === Number(params.app_id));
    if (i < 0) return response.untyped(notFound());
    agentApps.splice(i, 1);
    return response(204).empty();
  }),

  // ---- Graftyard: the release log ----
  graftyard.get("/release/entries", async ({ query, response }) => {
    const fault = await gate("agents-release");
    if (fault) return response.untyped(fault);
    const after = Number(query.get("after")) || 0;
    const perPage = Math.min(100, Number(query.get("per_page")) || 30);
    const rest = releaseEntries.filter((e) => e.index > after);
    const items = rest.slice(0, perPage);
    const headers: Record<string, string> = {};
    if (rest.length > items.length) {
      headers.Link = `<${GRAFTYARD_BASE}/release/entries?after=${items.at(-1)!.index}&per_page=${perPage}>; rel="next"`;
    }
    return response(200).json(items, { headers });
  }),
];

// GHES lists a migration's repositories as minimal-repository, whose license has no nulls.
function minimal(r: Schemas["repository"]): Schemas["minimal-repository"] {
  const { license, ...rest } = r;
  return {
    ...rest,
    license: license && {
      key: license.key,
      name: license.name,
      url: license.url,
      node_id: license.node_id,
      spdx_id: license.spdx_id ?? undefined,
    },
  };
}

const error = (resource: string, field: string, code: "invalid" | "missing_field") => ({
  message: "Validation Failed",
  documentation_url: DOCS,
  errors: [{ resource, field, code }],
});
