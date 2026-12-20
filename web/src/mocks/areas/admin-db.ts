import { HttpResponse } from "msw";
import type { Schemas } from "@/api/client";
import type { StaffOrg, StaffUser } from "@/areas/admin/stafftools-api";
import type { AdminAccount, Tombstone } from "@/areas/admin/graftyard-admin-api";
import { API, avatar, id, org, orgMembers, repositories, sha, user, users } from "../world";
import { DAY_MS, daysAgo, iso } from "./admin-time";

// The site admin console's store: users and orgs as stafftools sees them, and the tokens
// impersonation creates. Records are typed by the GHES 3.22 schema they are served as.
// Migrations and the Graftyard rows live in admin-ops-db.ts.

type SimpleUser = Schemas["simple-user"];
const DOCS = "https://docs.github.com/enterprise-server@3.22/rest/enterprise-admin";

// GitHub's error body for the statuses http.ts has no helper for.
export const refuse = (status: 403 | 404 | 409 | 422, message: string) =>
  HttpResponse.json({ message, documentation_url: DOCS, status: String(status) }, { status });

export const isLogin = (s: string) => /^[a-z\d](?:[a-z\d]|-(?=[a-z\d])){0,38}$/i.test(s);

// ---- Users ----

function staff(
  u: SimpleUser,
  extra: Partial<StaffUser> & { email: string | null; created_at: string },
): StaffUser {
  return {
    ...u,
    name: u.name ?? null,
    suspended_at: null,
    suspension_reason: null,
    ldap_dn: null,
    ldap_sync: "never",
    ldap_synced_at: null,
    two_factor: true,
    public_repos: 0,
    deleted: null,
    ...extra,
  };
}

const people: StaffUser[] = [
  staff(users.mira, {
    site_admin: true,
    email: "mira@graftyard.test",
    created_at: "2025-03-02T09:00:00Z",
    public_repos: 3,
    ldap_dn: "uid=mira,ou=people,dc=graftyard,dc=test",
    ldap_sync: "synced",
    ldap_synced_at: "2026-11-08T06:00:00Z",
  }),
  staff(users.devi, {
    site_admin: true,
    email: "devi@graftyard.test",
    created_at: "2025-03-04T11:20:00Z",
    public_repos: 1,
  }),
  staff(users.tomas, {
    email: "tomas@graftyard.test",
    created_at: "2025-04-12T08:00:00Z",
    public_repos: 2,
  }),
  staff(users.lin, {
    email: "lin@graftyard.test",
    created_at: "2025-05-20T14:45:00Z",
    two_factor: false,
  }),
  staff(user("priya", "Priya Natarajan"), {
    email: "priya@graftyard.test",
    created_at: "2025-09-01T10:00:00Z",
  }),
  staff(user("jun", "Jun Park"), {
    email: "jun@graftyard.test",
    created_at: "2026-01-15T16:30:00Z",
    two_factor: false,
  }),
  staff(user("sam", "Sam Achterberg"), {
    email: "sam@contractor.test",
    created_at: "2025-06-02T09:10:00Z",
    suspended_at: "2026-09-30T17:00:00Z",
    suspension_reason: "Contract ended 2026-09-30.",
  }),
  staff(user("release-bot", "Release automation"), {
    email: null,
    created_at: "2025-03-10T00:00:00Z",
    two_factor: false,
  }),
  // Tombstoned 12 days ago and still restorable.
  staff(user("noor", "Noor Haddad"), {
    email: "noor@graftyard.test",
    created_at: "2025-08-11T09:30:00Z",
    public_repos: 1,
    deleted: tombstone(daysAgo(12), "devi"),
  }),
];

export const viewer = "mira";

// ---- Tombstones (M7-WP13): a deleted user or org is kept 90 days, then purged ----

export function tombstone(deletedAt: string, by: string): Tombstone {
  return {
    deleted_at: deletedAt,
    retain_until: iso(Date.parse(deletedAt) + 90 * DAY_MS),
    deleted_by: by,
  };
}

export const findAccount = (login: string) => findUser(login) ?? findOrg(login);

export function accountView(a: StaffUser | StaffOrg): AdminAccount {
  const user = "suspended_at" in a;
  return {
    id: a.id,
    login: a.login,
    kind: user ? "user" : "organization",
    suspended: user ? !!a.suspended_at : false,
    deleted: a.deleted,
  };
}

// A deleted user's sessions and tokens are refused while the tombstone holds (the account row is suspended), and work
// again after an undelete.
export function deleteAccount(a: StaffUser | StaffOrg, by: string) {
  a.deleted = tombstone(new Date().toISOString(), by);
}

export const undeleteAccount = (a: StaffUser | StaffOrg) => void (a.deleted = null);

// An owner whose account is tombstoned hides its repositories.
export const ownerHidden = (login: string) => !!findAccount(login)?.deleted;

export function findUser(login: string) {
  return people.find((u) => u.login.toLowerCase() === login.toLowerCase());
}

export const listUsers = () => [...people].sort((a, b) => a.login.localeCompare(b.login));

export function createUser(login: string, email: string | null, suspended: boolean) {
  const u = staff(user(login, ""), {
    name: null,
    email,
    created_at: new Date().toISOString(),
    two_factor: false,
    suspended_at: suspended ? new Date().toISOString() : null,
    suspension_reason: suspended ? "Created suspended." : null,
  });
  people.push(u);
  return u;
}

export function renameUser(u: StaffUser, login: string) {
  const next = user(login, u.name ?? "");
  Object.assign(u, { ...next, id: u.id, node_id: u.node_id, site_admin: u.site_admin });
}

export function deleteUser(u: StaffUser) {
  people.splice(people.indexOf(u), 1);
  for (let i = tokens.length - 1; i >= 0; i--) {
    if (tokens[i]!.user?.login === u.login) tokens.splice(i, 1);
  }
}

export function simple(u: StaffUser): SimpleUser {
  const { suspended_at, suspension_reason, ldap_dn, ldap_sync, ldap_synced_at, two_factor, ...s } =
    u;
  void [suspended_at, suspension_reason, ldap_dn, ldap_sync, ldap_synced_at, two_factor];
  const { created_at, public_repos, deleted, ...rest } = s;
  void [created_at, public_repos, deleted];
  return rest;
}

// ---- Impersonation tokens ----

const app = (name: string, client: string) => ({
  client_id: client,
  name,
  url: "https://docs.github.com/enterprise-server@3.22/rest/enterprise-admin/users",
});
const IMPERSONATION_APP = app("GitHub Site Administrator", "Iv1.site-admin-impersonation");

function token(
  u: StaffUser,
  note: string,
  scopes: string[],
  created: string,
  expires: string | null,
  appRef: ReturnType<typeof app>,
): Schemas["authorization"] {
  const n = id();
  const digest = sha(`token:${u.login}:${note}`);
  return {
    id: n,
    url: `${API}/authorizations/${n}`,
    scopes,
    token: "",
    token_last_eight: digest.slice(-8),
    hashed_token: digest,
    app: appRef,
    note,
    note_url: null,
    updated_at: created,
    created_at: created,
    fingerprint: null,
    user: simple(u),
    installation: null,
    expires_at: expires,
  };
}

const tokens: Schemas["authorization"][] = [
  token(
    findUser("lin")!,
    "Site admin impersonation token",
    ["repo"],
    "2026-11-07T18:00:00Z",
    null,
    IMPERSONATION_APP,
  ),
];

export const impersonationFor = (u: StaffUser) =>
  tokens.find((t) => t.user?.login === u.login && t.app.client_id === IMPERSONATION_APP.client_id);

// GHES answers 200 with the existing token when the scopes match, 201 with a new one.
export function impersonate(u: StaffUser, scopes: string[]) {
  const existing = impersonationFor(u);
  if (existing && [...(existing.scopes ?? [])].sort().join() === [...scopes].sort().join()) {
    return { status: 200 as const, auth: existing };
  }
  if (existing) tokens.splice(tokens.indexOf(existing), 1);
  const created = token(
    u,
    "Site admin impersonation token",
    scopes,
    new Date().toISOString(),
    null,
    IMPERSONATION_APP,
  );
  tokens.push(created);
  // The token is shown once, on creation.
  return {
    status: 201 as const,
    auth: { ...created, token: `gho_${sha(`${created.id}`).slice(0, 36)}` },
  };
}

export function revokeImpersonation(u: StaffUser) {
  const t = impersonationFor(u);
  if (t) tokens.splice(tokens.indexOf(t), 1);
}

// ---- Organizations ----

function orgSimple(login: string, description: string | null): Schemas["organization-simple"] {
  const n = login === org.login ? org.id : id();
  const url = `${API}/orgs/${login}`;
  return {
    login,
    id: n,
    node_id: `O_${sha(`org:${login}`).slice(0, 12)}`,
    url,
    repos_url: `${url}/repos`,
    events_url: `${url}/events`,
    hooks_url: `${url}/hooks`,
    issues_url: `${url}/issues`,
    members_url: `${url}/members{/member}`,
    public_members_url: `${url}/public_members{/member}`,
    avatar_url: login === org.login ? org.avatar_url : avatar(login),
    description,
  };
}

const orgs: StaffOrg[] = [
  {
    ...orgSimple(org.login, org.description),
    name: org.name ?? null,
    created_at: org.created_at,
    admins: ["mira", "devi"],
    members: orgMembers.length,
    repositories: repositories.length,
    deleted: null,
  },
  {
    ...orgSimple("graftyard-agents", "Workspace forks for Graftyard-run agents."),
    name: "Graftyard agents",
    created_at: "2026-04-02T10:00:00Z",
    admins: ["mira"],
    members: 1,
    repositories: 0,
    deleted: null,
  },
  {
    ...orgSimple("field-ops", null),
    name: "Field operations",
    created_at: "2026-07-19T13:00:00Z",
    admins: ["devi"],
    members: 2,
    repositories: 0,
    deleted: null,
  },
  // Tombstoned 20 days ago and still restorable.
  {
    ...orgSimple("legacy-tools", "Build tooling from before the move to Graftyard."),
    name: "Legacy tools",
    created_at: "2025-04-01T09:00:00Z",
    admins: ["tomas"],
    members: 3,
    repositories: 2,
    deleted: tombstone(daysAgo(20), "mira"),
  },
];

export const listOrgs = () => [...orgs].sort((a, b) => a.login.localeCompare(b.login));
export const findOrg = (login: string) =>
  orgs.find((o) => o.login.toLowerCase() === login.toLowerCase());

export function createOrg(login: string, admin: string, profileName: string | undefined) {
  const o: StaffOrg = {
    ...orgSimple(login, null),
    name: profileName ?? null,
    created_at: new Date().toISOString(),
    admins: [admin],
    members: 1,
    repositories: 0,
    deleted: null,
  };
  orgs.push(o);
  const { name, created_at, admins, members, repositories: r, deleted, ...wire } = o;
  void [name, created_at, admins, members, r, deleted];
  return wire;
}

export function renameOrg(o: StaffOrg, login: string) {
  Object.assign(o, { ...orgSimple(login, o.description), id: o.id, node_id: o.node_id });
}
