import { createOpenApiHttp } from "openapi-msw";
import { STAFFTOOLS_BASE, type StafftoolsPaths } from "@/areas/admin/stafftools-api";
import { gate, http, notFound, unprocessable } from "../http";
import { API } from "../world";
import { installApps, staffRepos } from "./admin-ops-db";
import {
  createOrg,
  createUser,
  deleteUser,
  findOrg,
  findUser,
  impersonate,
  isLogin,
  listOrgs,
  listUsers,
  refuse,
  renameOrg,
  renameUser,
  revokeImpersonation,
  simple,
  viewer,
} from "./admin-db";

// The site admin console's GHES operations on users and orgs, plus the private stafftools
// reads.
// Each write has its own fault key so the Mock panel can fail it alone.

const staff = createOpenApiHttp<StafftoolsPaths>({ baseUrl: STAFFTOOLS_BASE });
const queued = (what: string, url: string) => ({
  message: `Job queued to rename ${what}. It may take a few minutes to complete.`,
  url,
});

export const handlers = [
  // ---- Users ----
  staff.get("/users", async ({ response }) => {
    const fault = await gate("admin-users");
    if (fault) return response.untyped(fault);
    return response(200).json(listUsers());
  }),

  staff.get("/users/{username}", async ({ params, response }) => {
    const fault = await gate("admin-user");
    if (fault) return response.untyped(fault);
    const u = findUser(params.username);
    return u ? response(200).json(u) : response.untyped(notFound());
  }),

  http.post("/admin/users", async ({ request, response }) => {
    const fault = await gate("admin-user-create");
    if (fault) return response.untyped(fault);
    const body = await request.json();
    const login = body.login?.trim() ?? "";
    if (!login) return response.untyped(unprocessable("User", "login", "missing_field"));
    if (!isLogin(login)) return response.untyped(unprocessable("User", "login", "invalid"));
    if (findUser(login) || findOrg(login)) {
      return response.untyped(unprocessable("User", "login", "already_exists"));
    }
    if (body.email && !/^[^@\s]+@[^@\s]+\.[^@\s]+$/.test(body.email)) {
      return response.untyped(unprocessable("User", "email", "invalid"));
    }
    if (body.email && listUsers().some((u) => u.email === body.email)) {
      return response.untyped(unprocessable("User", "email", "already_exists"));
    }
    return response(201).json(simple(createUser(login, body.email ?? null, !!body.suspended)));
  }),

  http.patch("/admin/users/{username}", async ({ params, request, response }) => {
    const fault = await gate("admin-user-rename");
    if (fault) return response.untyped(fault);
    const u = findUser(params.username);
    if (!u) return response.untyped(notFound());
    const { login } = await request.json();
    if (!isLogin(login ?? "")) return response.untyped(unprocessable("User", "login", "invalid"));
    if ((findUser(login) && findUser(login) !== u) || findOrg(login)) {
      return response.untyped(unprocessable("User", "login", "already_exists"));
    }
    renameUser(u, login);
    return response(202).json(queued("user", `${API}/users/${login}`));
  }),

  http.delete("/admin/users/{username}", async ({ params, response }) => {
    const fault = await gate("admin-user-delete");
    if (fault) return response.untyped(fault);
    const u = findUser(params.username);
    if (!u) return response.untyped(notFound());
    if (u.login === viewer)
      return response.untyped(refuse(403, "You cannot delete your own account."));
    deleteUser(u);
    return response(204).empty();
  }),

  http.put("/users/{username}/site_admin", async ({ params, response }) => {
    const fault = await gate("admin-site-admin");
    if (fault) return response.untyped(fault);
    const u = findUser(params.username);
    if (!u) return response.untyped(notFound());
    if (u.deleted) {
      return response.untyped(refuse(403, "A deleted user cannot be a site administrator."));
    }
    if (u.suspended_at) {
      return response.untyped(refuse(403, "A suspended user cannot be a site administrator."));
    }
    u.site_admin = true;
    return response(204).empty();
  }),

  http.delete("/users/{username}/site_admin", async ({ params, response }) => {
    const fault = await gate("admin-site-admin");
    if (fault) return response.untyped(fault);
    const u = findUser(params.username);
    if (!u) return response.untyped(notFound());
    if (u.login === viewer) {
      return response.untyped(
        refuse(403, "You cannot demote yourself. Ask another site administrator."),
      );
    }
    u.site_admin = false;
    return response(204).empty();
  }),

  http.put("/users/{username}/suspended", async ({ params, request, response }) => {
    const fault = await gate("admin-suspend");
    if (fault) return response.untyped(fault);
    const u = findUser(params.username);
    if (!u) return response.untyped(notFound());
    if (u.deleted) return response.untyped(refuse(403, "A deleted user cannot be suspended."));
    // GHES: any account except a site administrator may be suspended.
    if (u.site_admin) {
      return response.untyped(
        refuse(403, "You cannot suspend a site administrator. Demote them first."),
      );
    }
    const body = await request.json().catch(() => null);
    u.suspended_at = new Date().toISOString();
    u.suspension_reason = body?.reason?.trim() || null;
    return response(204).empty();
  }),

  http.delete("/users/{username}/suspended", async ({ params, response }) => {
    const fault = await gate("admin-suspend");
    if (fault) return response.untyped(fault);
    const u = findUser(params.username);
    if (!u) return response.untyped(notFound());
    u.suspended_at = null;
    u.suspension_reason = null;
    return response(204).empty();
  }),

  http.post("/admin/users/{username}/authorizations", async ({ params, request, response }) => {
    const fault = await gate("admin-impersonate");
    if (fault) return response.untyped(fault);
    const u = findUser(params.username);
    if (!u) return response.untyped(notFound());
    if (u.deleted) return response.untyped(refuse(403, "A deleted user cannot be impersonated."));
    if (u.suspended_at) {
      return response.untyped(refuse(403, "A suspended user cannot be impersonated."));
    }
    const { scopes } = await request.json();
    if (!scopes?.length) {
      return response.untyped(unprocessable("OauthAccess", "scopes", "missing_field"));
    }
    const { status, auth } = impersonate(u, scopes);
    return status === 200 ? response(200).json(auth) : response(201).json(auth);
  }),

  http.delete("/admin/users/{username}/authorizations", async ({ params, response }) => {
    const fault = await gate("admin-impersonate");
    if (fault) return response.untyped(fault);
    const u = findUser(params.username);
    if (!u) return response.untyped(notFound());
    revokeImpersonation(u);
    return response(204).empty();
  }),

  // ---- Organizations ----
  staff.get("/orgs", async ({ response }) => {
    const fault = await gate("admin-orgs");
    if (fault) return response.untyped(fault);
    return response(200).json(listOrgs());
  }),

  http.post("/admin/organizations", async ({ request, response }) => {
    const fault = await gate("admin-org-create");
    if (fault) return response.untyped(fault);
    const body = await request.json();
    const login = body.login?.trim() ?? "";
    if (!login) return response.untyped(unprocessable("Organization", "login", "missing_field"));
    if (!isLogin(login)) return response.untyped(unprocessable("Organization", "login", "invalid"));
    if (findOrg(login) || findUser(login)) {
      return response.untyped(unprocessable("Organization", "login", "already_exists"));
    }
    const admin = findUser(body.admin ?? "");
    if (!admin) return response.untyped(unprocessable("Organization", "admin", "invalid"));
    if (admin.suspended_at || admin.deleted)
      return response.untyped(unprocessable("Organization", "admin", "invalid"));
    return response(201).json(
      createOrg(login, admin.login, body.profile_name?.trim() || undefined),
    );
  }),

  http.patch("/admin/organizations/{org}", async ({ params, request, response }) => {
    const fault = await gate("admin-org-rename");
    if (fault) return response.untyped(fault);
    const o = findOrg(params.org);
    if (!o) return response.untyped(notFound());
    const { login } = await request.json();
    if (!isLogin(login ?? ""))
      return response.untyped(unprocessable("Organization", "login", "invalid"));
    if ((findOrg(login) && findOrg(login) !== o) || findUser(login)) {
      return response.untyped(unprocessable("Organization", "login", "already_exists"));
    }
    renameOrg(o, login);
    return response(202).json(queued("organization", `${API}/orgs/${login}`));
  }),

  // ---- Repositories (every repository on the instance, as a site admin sees them) ----
  staff.get("/repos", async ({ response }) => {
    const fault = await gate("admin-repos");
    if (fault) return response.untyped(fault);
    return response(200).json(staffRepos());
  }),

  // The Apps on this install, for the agent apps page to pick from.
  staff.get("/apps", async ({ response }) => {
    const fault = await gate("admin-install-apps");
    if (fault) return response.untyped(fault);
    return response(200).json(installApps);
  }),
];
