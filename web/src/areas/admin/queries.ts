import { queryOptions } from "@tanstack/react-query";
import { api, unwrap } from "@/api/client";
import { gy } from "@/areas/agents/api";
import { gyAdmin } from "./graftyard-admin-api";
import { stafftools } from "./stafftools-api";

// One factory per page region of the site admin console. Keys start with the REST path
// segments; private stafftools reads start with "_t", Graftyard's with "graftyard".

export const metaQuery = () =>
  queryOptions({
    queryKey: ["meta"],
    queryFn: ({ signal }) => unwrap(api.GET("/meta", { signal })),
  });

// ---- Users ----

export const staffUsersQuery = () =>
  queryOptions({
    queryKey: ["_t", "stafftools", "users"],
    queryFn: ({ signal }) => unwrap(stafftools.GET("/users", { signal })),
  });

export const staffUserQuery = (username: string) =>
  queryOptions({
    queryKey: ["_t", "stafftools", "users", username],
    queryFn: ({ signal }) =>
      unwrap(stafftools.GET("/users/{username}", { params: { path: { username } }, signal })),
  });

// ---- Organizations and repositories ----

export const staffOrgsQuery = () =>
  queryOptions({
    queryKey: ["_t", "stafftools", "orgs"],
    queryFn: ({ signal }) => unwrap(stafftools.GET("/orgs", { signal })),
  });

export const staffReposQuery = () =>
  queryOptions({
    queryKey: ["_t", "stafftools", "repos"],
    queryFn: ({ signal }) => unwrap(stafftools.GET("/repos", { signal })),
  });

// ---- Migrations ----

export const orgMigrationsQuery = (org: string) =>
  queryOptions({
    queryKey: ["orgs", org, "migrations"],
    queryFn: ({ signal }) =>
      unwrap(
        api.GET("/orgs/{org}/migrations", {
          params: { path: { org }, query: { per_page: 100 } },
          signal,
        }),
      ),
  });

export const userMigrationsQuery = () =>
  queryOptions({
    queryKey: ["user", "migrations"],
    queryFn: ({ signal }) =>
      unwrap(api.GET("/user/migrations", { params: { query: { per_page: 100 } }, signal })),
  });

// ---- Graftyard ----

export const installAppsQuery = () =>
  queryOptions({
    queryKey: ["_t", "stafftools", "apps"],
    queryFn: ({ signal }) => unwrap(stafftools.GET("/apps", { signal })),
  });

export const releaseEntriesQuery = () =>
  queryOptions({
    queryKey: ["graftyard", "release", "entries"],
    queryFn: ({ signal }) =>
      unwrap(gy.GET("/release/entries", { params: { query: { per_page: 100 } }, signal })),
  });

// ---- Undelete and the SiteAdmin bypass (M7-WP13) ----

export const adminAccountQuery = (login: string) =>
  queryOptions({
    queryKey: ["graftyard", "admin", "accounts", login],
    queryFn: ({ signal }) =>
      unwrap(gyAdmin.GET("/accounts/{login}", { params: { path: { login } }, signal })),
  });

export const deletedReposQuery = (owner: string) =>
  queryOptions({
    queryKey: ["graftyard", "admin", "owners", owner, "deleted"],
    queryFn: ({ signal }) =>
      unwrap(
        gyAdmin.GET("/owners/{login}/deleted", { params: { path: { login: owner } }, signal }),
      ),
  });

export const repoAuditQuery = (owner: string, repo: string) =>
  queryOptions({
    queryKey: ["graftyard", "admin", "repos", owner, repo, "audit"],
    queryFn: ({ signal }) =>
      unwrap(
        gyAdmin.GET("/repos/{owner}/{repo}/audit", { params: { path: { owner, repo } }, signal }),
      ),
  });
