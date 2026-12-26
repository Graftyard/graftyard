import { HttpResponse } from "msw";
import { createOpenApiHttp } from "openapi-msw";
import type { Schemas } from "@/api/client";
import type { ExtPaths } from "@/areas/orgs/api";
import { gate, http, notFound, page, unprocessable } from "../http";
import { API, me, type Repository } from "../world";
import { db } from "./core-db";
import {
  allUsers,
  canon,
  findOrg,
  findUser,
  invitation,
  liveOrgs,
  log,
  minimalRepo,
  orgSimple,
  person,
  reachable,
  searchAudit,
  teamById,
  type OrgStore,
} from "./orgs-db";

// The organization itself: its profile, deletion, a queued rename, members and memberships, invitations, outside collaborators, its
// repository list, and the audit log.

const ext = createOpenApiHttp<ExtPaths>({ baseUrl: "/api/v3" });
const DOCS = "https://docs.github.com/enterprise-server@3.22/rest";

// GHES's validation error with a message the form shows under its field.
export function invalid(resource: string, field: string, code: string, message: string) {
  return HttpResponse.json(
    {
      message: "Validation Failed",
      documentation_url: DOCS,
      status: "422",
      errors: [{ resource, field, code, message }],
    },
    { status: 422 },
  );
}

const EMAIL_RE = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;
const URL_RE = /^https?:\/\/\S+\.\S+$/;
const LOGIN_RE = /^[a-z\d](?:[a-z\d]|-(?=[a-z\d])){0,38}$/i;
const viewer = me.login;

const ownerCount = (o: OrgStore) =>
  [...o.members.values()].filter((m) => m.role === "admin").length;

function membership(o: OrgStore, login: string): Schemas["org-membership"] | undefined {
  const m = o.members.get(login);
  const u = person(login);
  if (!m || !u) return undefined;
  return {
    url: `${API}/orgs/${o.org.login}/memberships/${u.login}`,
    state: "active",
    role: m.role,
    direct_membership: true,
    organization_url: o.org.url,
    organization: orgSimple(o),
    user: u,
    permissions: {
      can_create_repository: m.role === "admin" || o.org.members_can_create_repositories === true,
    },
  };
}

function orgRepos(o: OrgStore): Repository[] {
  return db.repos().filter((r) => r.owner.login === o.org.login);
}

// GET /orgs/{org}/repos and GET /users/{username}/repos share their sort.
export function sortRepos(list: Repository[], sort: string | null, direction: string | null) {
  const key = sort ?? "created";
  const dir = direction ?? (key === "full_name" ? "asc" : "desc");
  const value = (r: Repository) =>
    key === "full_name"
      ? r.full_name.toLowerCase()
      : key === "updated"
        ? (r.updated_at ?? "")
        : key === "pushed"
          ? (r.pushed_at ?? "")
          : (r.created_at ?? "");
  const sorted = [...list].sort((a, b) => value(a).localeCompare(value(b)));
  return dir === "desc" ? sorted.reverse() : sorted;
}

// The viewer's membership: active once they belong, pending while an invitation to their
// login waits for them.
function myMembership(o: OrgStore): Schemas["org-membership"] | undefined {
  const active = membership(o, viewer);
  if (active) return active;
  const inv = o.invitations.find((i) => i.login === viewer);
  if (!inv) return undefined;
  return {
    url: `${API}/orgs/${o.org.login}/memberships/${me.login}`,
    state: "pending",
    role:
      inv.role === "admin"
        ? "admin"
        : inv.role === "billing_manager"
          ? "billing_manager"
          : "member",
    organization_url: o.org.url,
    organization: orgSimple(o),
    user: findUser(me.login) ?? null,
  };
}

// A person removed from the org leaves every team too.
function dropFromTeams(o: OrgStore, login: string) {
  for (const t of o.teams) t.members.delete(login);
}

export const handlers = [
  // ---- The organization ----

  http.patch("/orgs/{org}", async ({ params, request, response }) => {
    const fault = await gate("orgs-profile-save");
    if (fault) return response.untyped(fault);
    const o = findOrg(params.org);
    if (!o) return response.untyped(notFound());
    const body = (await request.json()) ?? {};
    if (body.name !== undefined && body.name.length > 100) {
      return response.untyped(invalid("Organization", "name", "too_long", "Name is too long."));
    }
    if (body.description !== undefined && body.description.length > 160) {
      return response.untyped(
        invalid(
          "Organization",
          "description",
          "too_long",
          "Description is at most 160 characters.",
        ),
      );
    }
    for (const field of ["email", "billing_email"] as const) {
      const v = body[field];
      if (v && !EMAIL_RE.test(v)) {
        return response.untyped(invalid("Organization", field, "invalid", "Not an email address."));
      }
      if (v && /@example\.(com|org)$/i.test(v)) {
        return response.untyped(unprocessable("Organization", field, "reserved_domain"));
      }
    }
    if (body.billing_email === "") {
      return response.untyped(unprocessable("Organization", "billing_email", "missing_field"));
    }
    if (body.blog && !URL_RE.test(body.blog)) {
      return response.untyped(
        invalid(
          "Organization",
          "blog",
          "invalid",
          "URL must be a full address, such as https://example.com.",
        ),
      );
    }
    const blank = (v: string | undefined) => (v === undefined ? undefined : v.trim() || null);
    const { org } = o;
    if (body.name !== undefined) org.name = body.name.trim() || org.login;
    if (body.description !== undefined) org.description = blank(body.description) ?? null;
    for (const k of ["email", "blog", "location", "company", "twitter_username"] as const) {
      if (body[k] !== undefined) org[k] = blank(body[k]) ?? null;
    }
    if (body.billing_email !== undefined) org.billing_email = body.billing_email;
    if (body.default_repository_permission !== undefined) {
      org.default_repository_permission = body.default_repository_permission;
    }
    for (const k of [
      "members_can_create_repositories",
      "members_can_create_public_repositories",
      "members_can_create_private_repositories",
      "members_can_create_internal_repositories",
      "members_can_create_pages",
      "members_can_fork_private_repositories",
      "web_commit_signoff_required",
      "has_organization_projects",
      "has_repository_projects",
    ] as const) {
      if (body[k] !== undefined) org[k] = body[k];
    }
    if (body.members_can_create_repositories === false) {
      org.members_can_create_public_repositories = false;
      org.members_can_create_private_repositories = false;
      org.members_can_create_internal_repositories = false;
    }
    org.updated_at = new Date().toISOString();
    log("org.update", viewer, { data: { fields: Object.keys(body) } }, undefined, o);
    return response(200).json(org);
  }),

  http.delete("/orgs/{org}", async ({ params, response }) => {
    const fault = await gate("orgs-delete");
    if (fault) return response.untyped(fault);
    const o = findOrg(params.org);
    if (!o) return response.untyped(notFound());
    o.deleted = true;
    log("org.delete", viewer, {}, undefined, o);
    return response(202).json({});
  }),

  ext.get("/orgs/{org}/rename", async ({ params, response }) => {
    const fault = await gate("orgs-rename-status");
    if (fault) return response.untyped(fault);
    const o = findOrg(params.org);
    if (!o) return response.untyped(notFound());
    return response(200).json(o.rename);
  }),

  ext.post("/orgs/{org}/rename", async ({ params, request, response }) => {
    const fault = await gate("orgs-rename");
    if (fault) return response.untyped(fault);
    const o = findOrg(params.org);
    if (!o) return response.untyped(notFound());
    const login = (await request.json()).login.trim();
    if (!login) return response.untyped(unprocessable("Organization", "login", "missing_field"));
    if (!LOGIN_RE.test(login)) {
      return response.untyped(
        invalid(
          "Organization",
          "login",
          "invalid",
          "Use letters, digits, and single hyphens, at most 39 characters, not starting or ending with a hyphen.",
        ),
      );
    }
    if (login.toLowerCase() === o.org.login) {
      return response.untyped(
        invalid("Organization", "login", "invalid", "That is already this organization's name."),
      );
    }
    if (
      findUser(login) ||
      findOrg(login) ||
      ["admin", "stafftools", "settings", "orgs"].includes(login.toLowerCase())
    ) {
      return response.untyped(unprocessable("Organization", "login", "already_exists"));
    }
    Object.assign(o.rename, {
      login,
      queued_at: new Date().toISOString(),
      message: `Queued. ${o.org.login} becomes ${login} in the next maintenance window. Every repository URL redirects afterwards.`,
    });
    log("org.rename", viewer, { data: { new_login: login } }, undefined, o);
    return response(202).json(o.rename);
  }),

  ext.delete("/orgs/{org}/rename", async ({ params, response }) => {
    const fault = await gate("orgs-rename-cancel");
    if (fault) return response.untyped(fault);
    const o = findOrg(params.org);
    if (!o || !o.rename.login) return response.untyped(notFound());
    Object.assign(o.rename, { login: null, queued_at: null, message: "No rename is queued." });
    return response(204).empty();
  }),

  http.get("/organizations", async ({ query, response }) => {
    const fault = await gate("orgs-list");
    if (fault) return response.untyped(fault);
    const since = Number(query.get("since")) || 0;
    const perPage = Math.min(100, Number(query.get("per_page")) || 30);
    const list = liveOrgs().map(orgSimple);
    return response(200).json(list.filter((o) => o.id > since).slice(0, perPage));
  }),

  // ---- Repositories ----

  http.get("/orgs/{org}/repos", async ({ params, query, response }) => {
    const fault = await gate("orgs-repos");
    if (fault) return response.untyped(fault);
    const o = findOrg(params.org);
    if (!o) return response.untyped(notFound());
    const type = query.get("type") ?? "all";
    const mine = reachable(viewer);
    const list = orgRepos(o).filter((r) =>
      type === "public"
        ? r.visibility === "public"
        : type === "private"
          ? r.private
          : type === "internal"
            ? r.visibility === "internal"
            : type === "forks"
              ? r.fork
              : type === "sources"
                ? !r.fork
                : type === "member"
                  ? mine.has(r.full_name.toLowerCase())
                  : true,
    );
    const sorted = sortRepos(list, query.get("sort"), query.get("direction"));
    return response(200).json(
      page(sorted, query).map((r) => minimalRepo(r, mine.get(r.full_name.toLowerCase()))),
    );
  }),

  // ---- Members ----

  http.get("/orgs/{org}/members", async ({ params, query, response }) => {
    const fault = await gate("orgs-members");
    if (fault) return response.untyped(fault);
    const o = findOrg(params.org);
    if (!o) return response.untyped(notFound());
    const filter = query.get("filter") ?? "all";
    const role = query.get("role") ?? "all";
    const list = [...o.members]
      .filter(([, m]) => (role === "all" ? true : m.role === role))
      .filter(([, m]) => (filter === "2fa_disabled" ? !m.twoFactor : true))
      .flatMap(([login]) => person(login) ?? [])
      .sort((a, b) => a.login.localeCompare(b.login));
    return response(200).json(page(list, query));
  }),

  http.get("/orgs/{org}/members/{username}", async ({ params, response }) => {
    const fault = await gate("orgs-members");
    if (fault) return response.untyped(fault);
    const o = findOrg(params.org);
    if (!o) return response.untyped(notFound());
    return o.members.has(canon(params.username))
      ? response(204).empty()
      : response.untyped(notFound());
  }),

  http.delete("/orgs/{org}/members/{username}", async ({ params, response }) => {
    const fault = await gate("orgs-member-remove");
    if (fault) return response.untyped(fault);
    const o = findOrg(params.org);
    if (!o) return response.untyped(notFound());
    const login = canon(params.username);
    const m = o.members.get(login);
    if (!m) return response.untyped(notFound());
    if (m.role === "admin" && ownerCount(o) === 1) {
      return response.untyped(unprocessable("Membership", "role", "last_owner"));
    }
    o.members.delete(login);
    o.publicMembers.delete(login);
    dropFromTeams(o, login);
    log("org.remove_member", viewer, { user: person(login)?.login }, undefined, o);
    return response(204).empty();
  }),

  http.get("/orgs/{org}/memberships/{username}", async ({ params, response }) => {
    const fault = await gate("orgs-membership");
    if (fault) return response.untyped(fault);
    const o = findOrg(params.org);
    if (!o) return response.untyped(notFound());
    const m = membership(o, canon(params.username));
    return m ? response(200).json(m) : response.untyped(notFound());
  }),

  http.put("/orgs/{org}/memberships/{username}", async ({ params, request, response }) => {
    const fault = await gate("orgs-member-role");
    if (fault) return response.untyped(fault);
    const o = findOrg(params.org);
    if (!o) return response.untyped(notFound());
    const login = canon(params.username);
    const u = person(login);
    if (!u) return response.untyped(notFound());
    const role = (await request.json())?.role ?? "member";
    const m = o.members.get(login);
    if (m) {
      if (m.role === "admin" && role === "member" && ownerCount(o) === 1) {
        return response.untyped(unprocessable("Membership", "role", "last_owner"));
      }
      m.role = role;
      log("org.update_member", viewer, { user: u.login, data: { role } }, undefined, o);
      return response(200).json(membership(o, login)!);
    }
    // Not a member yet: GHES sends an invitation and answers a pending membership.
    if (!o.invitations.some((i) => i.login === login)) {
      o.invitations.unshift(
        invitation(
          { login, email: null },
          role === "admin" ? "admin" : "direct_member",
          [],
          person(viewer)!,
          new Date(),
          o,
        ),
      );
      log("org.invite_member", viewer, { user: u.login }, undefined, o);
    }
    return response(200).json({
      url: `${API}/orgs/${o.org.login}/memberships/${u.login}`,
      state: "pending",
      role,
      organization_url: o.org.url,
      organization: orgSimple(o),
      user: u,
    });
  }),

  http.delete("/orgs/{org}/memberships/{username}", async ({ params, response }) => {
    const fault = await gate("orgs-member-remove");
    if (fault) return response.untyped(fault);
    const o = findOrg(params.org);
    if (!o) return response.untyped(notFound());
    const login = canon(params.username);
    const pending = o.invitations.findIndex((i) => i.login === login);
    if (pending >= 0) {
      o.invitations.splice(pending, 1);
      return response(204).empty();
    }
    const m = o.members.get(login);
    if (!m) return response.untyped(notFound());
    if (m.role === "admin" && ownerCount(o) === 1) {
      return response.untyped(unprocessable("Membership", "role", "last_owner"));
    }
    o.members.delete(login);
    dropFromTeams(o, login);
    log("org.remove_member", viewer, { user: person(login)?.login }, undefined, o);
    return response(204).empty();
  }),

  http.get("/orgs/{org}/public_members", async ({ params, query, response }) => {
    const fault = await gate("orgs-public-members");
    if (fault) return response.untyped(fault);
    const o = findOrg(params.org);
    if (!o) return response.untyped(notFound());
    const list = [...o.publicMembers]
      .filter((l) => o.members.has(l))
      .flatMap((l) => person(l) ?? [])
      .sort((a, b) => a.login.localeCompare(b.login));
    return response(200).json(page(list, query));
  }),

  http.get("/orgs/{org}/public_members/{username}", async ({ params, response }) => {
    const fault = await gate("orgs-public-members");
    if (fault) return response.untyped(fault);
    return findOrg(params.org)?.publicMembers.has(canon(params.username))
      ? response(204).empty()
      : response.untyped(notFound());
  }),

  // GHES lets only the member themself publicize or conceal their own membership.
  http.put("/orgs/{org}/public_members/{username}", async ({ params, response }) => {
    const fault = await gate("orgs-publicize");
    if (fault) return response.untyped(fault);
    const login = canon(params.username);
    const o = findOrg(params.org);
    if (!o || !o.members.has(login)) return response.untyped(notFound());
    if (login !== viewer) {
      return response.untyped(
        HttpResponse.json(
          {
            message: "You can only publicize your own membership.",
            documentation_url: DOCS,
            status: "403",
          },
          { status: 403 },
        ),
      );
    }
    o.publicMembers.add(login);
    return response(204).empty();
  }),

  http.delete("/orgs/{org}/public_members/{username}", async ({ params, response }) => {
    const fault = await gate("orgs-publicize");
    if (fault) return response.untyped(fault);
    const login = canon(params.username);
    const o = findOrg(params.org);
    if (!o || login !== viewer) return response.untyped(notFound());
    o.publicMembers.delete(login);
    return response(204).empty();
  }),

  // ---- Invitations ----

  ext.get("/orgs/{org}/invitations", async ({ params, query, response }) => {
    const fault = await gate("orgs-invitations");
    if (fault) return response.untyped(fault);
    const o = findOrg(params.org);
    if (!o) return response.untyped(notFound());
    const list = o.invitations.map((i) => ({
      ...i,
      login: i.login && (person(i.login)?.login ?? i.login),
    }));
    return response(200).json(page(list, query));
  }),

  ext.post("/orgs/{org}/invitations", async ({ params, request, response }) => {
    const fault = await gate("orgs-invite");
    if (fault) return response.untyped(fault);
    const o = findOrg(params.org);
    if (!o) return response.untyped(notFound());
    const body = await request.json();
    const role = body.role ?? "direct_member";
    const teamIds = body.team_ids ?? [];
    if (teamIds.some((id) => !teamById(id, o))) {
      return response.untyped(
        invalid(
          "OrganizationInvitation",
          "team_ids",
          "invalid",
          "One of the teams does not exist.",
        ),
      );
    }
    let target: { login: string | null; email: string | null };
    if (body.invitee_id !== undefined) {
      const u = allUsers().find((x) => x.id === body.invitee_id);
      if (!u)
        return response.untyped(
          invalid("OrganizationInvitation", "invitee_id", "invalid", "No user has that id."),
        );
      const key = canon(u.login);
      if (o.members.has(key)) {
        return response.untyped(
          unprocessable("OrganizationInvitation", "invitee_id", "already_member"),
        );
      }
      if (o.invitations.some((i) => i.login === key)) {
        return response.untyped(
          unprocessable("OrganizationInvitation", "invitee_id", "already_invited"),
        );
      }
      target = { login: key, email: null };
    } else {
      const email = (body.email ?? "").trim().toLowerCase();
      if (!email)
        return response.untyped(unprocessable("OrganizationInvitation", "email", "missing_field"));
      if (!EMAIL_RE.test(email)) {
        return response.untyped(
          invalid("OrganizationInvitation", "email", "invalid", "Not an email address."),
        );
      }
      if (/@example\.(com|org)$/.test(email)) {
        return response.untyped(
          unprocessable("OrganizationInvitation", "email", "reserved_domain"),
        );
      }
      if (o.invitations.some((i) => i.email === email)) {
        return response.untyped(
          unprocessable("OrganizationInvitation", "email", "already_invited"),
        );
      }
      target = { login: null, email };
    }
    const inv = invitation(target, role, teamIds, person(viewer)!, new Date(), o);
    o.invitations.unshift(inv);
    o.invitationTeams.set(inv.id, teamIds);
    log(
      "org.invite_member",
      viewer,
      { user: target.login ?? target.email ?? undefined },
      undefined,
      o,
    );
    return response(201).json(inv);
  }),

  ext.delete("/orgs/{org}/invitations/{invitation_id}", async ({ params, response }) => {
    const fault = await gate("orgs-invite-cancel");
    if (fault) return response.untyped(fault);
    const o = findOrg(params.org);
    if (!o) return response.untyped(notFound());
    const i = o.invitations.findIndex((x) => x.id === Number(params.invitation_id));
    if (i < 0) return response.untyped(notFound());
    const [gone] = o.invitations.splice(i, 1);
    o.invitationTeams.delete(gone.id);
    log(
      "org.cancel_invitation",
      viewer,
      { user: gone.login ?? gone.email ?? undefined },
      undefined,
      o,
    );
    return response(204).empty();
  }),

  // The viewer's own memberships, which an invitation mail's link reads and accepts. The
  // seed org is one the viewer already belongs to; `tidepool` invited mira@okafor.dev, a
  // verified address of the viewer's, so its invitation is pending until accepted.
  http.get("/user/memberships/orgs/{org}", async ({ params, response }) => {
    const fault = await gate("orgs-my-membership");
    if (fault) return response.untyped(fault);
    const o = findOrg(params.org);
    const m = o && myMembership(o);
    return m ? response(200).json(m) : response.untyped(notFound());
  }),

  // Accepting makes the viewer a member with the invitation's role and teams, as GHES does.
  http.patch("/user/memberships/orgs/{org}", async ({ params, response }) => {
    const fault = await gate("orgs-accept");
    if (fault) return response.untyped(fault);
    const o = findOrg(params.org);
    const i = o ? o.invitations.findIndex((x) => x.login === viewer) : -1;
    if (!o || i < 0 || o.members.has(viewer)) return response.untyped(notFound());
    const [inv] = o.invitations.splice(i, 1);
    o.members.set(viewer, {
      role: inv.role === "admin" ? "admin" : "member",
      twoFactor: true,
      joined: new Date().toISOString(),
    });
    for (const id of o.invitationTeams.get(inv.id) ?? []) {
      teamById(id, o)?.members.set(viewer, "member");
    }
    o.invitationTeams.delete(inv.id);
    log("org.add_member", viewer, { user: me.login }, undefined, o);
    return response(200).json(myMembership(o)!);
  }),

  // ---- Outside collaborators ----

  http.get("/orgs/{org}/outside_collaborators", async ({ params, query, response }) => {
    const fault = await gate("orgs-outside");
    if (fault) return response.untyped(fault);
    const o = findOrg(params.org);
    if (!o) return response.untyped(notFound());
    const list = [...o.outside.keys()]
      .flatMap((l) => person(l) ?? [])
      .sort((a, b) => a.login.localeCompare(b.login));
    return response(200).json(page(list, query));
  }),

  http.put("/orgs/{org}/outside_collaborators/{username}", async ({ params, response }) => {
    const fault = await gate("orgs-outside-convert");
    if (fault) return response.untyped(fault);
    const o = findOrg(params.org);
    if (!o) return response.untyped(notFound());
    const login = canon(params.username);
    const m = o.members.get(login);
    if (!m) return response.untyped(notFound());
    if (m.role === "admin") {
      return response.untyped(
        HttpResponse.json(
          {
            message: "An owner cannot become an outside collaborator. Make them a member first.",
            documentation_url: DOCS,
            status: "403",
          },
          { status: 403 },
        ),
      );
    }
    // They keep access to the repositories they reached through teams, as collaborators.
    const repos = [...reachable(login, o).keys()];
    o.members.delete(login);
    o.publicMembers.delete(login);
    dropFromTeams(o, login);
    o.outside.set(login, repos);
    log(
      "org.convert_member_to_outside_collaborator",
      viewer,
      { user: person(login)?.login },
      undefined,
      o,
    );
    return response(204).empty();
  }),

  http.delete("/orgs/{org}/outside_collaborators/{username}", async ({ params, response }) => {
    const fault = await gate("orgs-outside-remove");
    if (fault) return response.untyped(fault);
    const o = findOrg(params.org);
    if (!o) return response.untyped(notFound());
    const login = canon(params.username);
    if (!o.outside.delete(login)) return response.untyped(notFound());
    log("org.remove_outside_collaborator", viewer, { user: person(login)?.login }, undefined, o);
    return response(204).empty();
  }),

  // ---- Audit log ----

  http.get("/orgs/{org}/audit-log", async ({ params, query, response }) => {
    const fault = await gate("orgs-audit");
    if (fault) return response.untyped(fault);
    const o = findOrg(params.org);
    if (!o) return response.untyped(notFound());
    const hits = searchAudit(
      o,
      query.get("phrase") ?? "",
      query.get("order") === "asc" ? "asc" : "desc",
      query.get("include") ?? "web",
    );
    return response(200).json(page(hits, query));
  }),
];
