import createClient from "openapi-fetch";
import { ApiError, waitForMocks, type Schemas } from "@/api/client";

// The calls this area makes that GHES 3.22 does not describe, typed by hand in
// openapi-typescript's shape so the client and the mock check them the same way.
//
// - `/api/v3/orgs/{org}/invitations*` is github.com's invitation API. GHES 3.22 only has
//   `PUT /orgs/{org}/memberships/{username}`, which cannot invite by email or into teams.
// - `/api/v3/orgs/{org}/rename` stands in for a rename an org owner can run. GHES 3.22 only
//   renames through the site admin's `PATCH /admin/organizations/{org}`. A rename is a
//   queued job: it shows as pending until a site admin's maintenance window runs it, and
//   the owner can cancel it before then.

type Json<T> = { headers: { [name: string]: unknown }; content: { "application/json": T } };
type Empty = { headers: { [name: string]: unknown }; content?: never };
type ValidationFailed = Json<Schemas["validation-error"]>;
type NotFound = Json<Schemas["basic-error"]>;

export type InvitationRole = "admin" | "direct_member" | "billing_manager";

export type OrganizationInvitation = {
  id: number;
  node_id: string;
  login: string | null;
  email: string | null;
  role: InvitationRole;
  created_at: string;
  failed_at: string | null;
  failed_reason: string | null;
  inviter: Schemas["simple-user"];
  team_count: number;
  invitation_teams_url: string;
  invitation_source: "member" | "scim";
};

export type PendingRename = {
  // The login the org will have once the job runs, or null when nothing is queued.
  login: string | null;
  queued_at: string | null;
  message: string;
};

type OrgPath = { org: string };

export type ExtPaths = {
  "/orgs/{org}/invitations": {
    get: {
      parameters: {
        query?: { per_page?: number; page?: number };
        header?: never;
        path: OrgPath;
        cookie?: never;
      };
      requestBody?: never;
      responses: { 200: Json<OrganizationInvitation[]>; 404: NotFound };
    };
    post: {
      parameters: { query?: never; header?: never; path: OrgPath; cookie?: never };
      requestBody: {
        content: {
          "application/json": {
            invitee_id?: number;
            email?: string;
            role?: InvitationRole;
            team_ids?: number[];
          };
        };
      };
      responses: { 201: Json<OrganizationInvitation>; 404: NotFound; 422: ValidationFailed };
    };
  };
  "/orgs/{org}/invitations/{invitation_id}": {
    delete: {
      parameters: {
        query?: never;
        header?: never;
        path: OrgPath & { invitation_id: number };
        cookie?: never;
      };
      requestBody?: never;
      responses: { 204: Empty; 404: NotFound };
    };
  };
  "/orgs/{org}/rename": {
    get: {
      parameters: { query?: never; header?: never; path: OrgPath; cookie?: never };
      requestBody?: never;
      responses: { 200: Json<PendingRename>; 404: NotFound };
    };
    post: {
      parameters: { query?: never; header?: never; path: OrgPath; cookie?: never };
      requestBody: { content: { "application/json": { login: string } } };
      responses: { 202: Json<PendingRename>; 404: NotFound; 422: ValidationFailed };
    };
    delete: {
      parameters: { query?: never; header?: never; path: OrgPath; cookie?: never };
      requestBody?: never;
      responses: { 204: Empty; 404: NotFound };
    };
  };
};

export const ext = createClient<ExtPaths>({ baseUrl: "/api/v3" });
ext.use(waitForMocks);

// A failed write. A 422 carries GHES's `errors[]`, kept by field so a form can show each
// message under its input.
export class WriteError extends ApiError {
  readonly fields: Record<string, string>;
  constructor(status: number, body: unknown) {
    super(status, body);
    this.fields = {};
    const errors =
      body && typeof body === "object" && "errors" in body && Array.isArray(body.errors)
        ? (body.errors as { field?: string; code?: string; message?: string }[])
        : [];
    for (const e of errors) {
      if (e.field) this.fields[e.field] = e.message ?? CODES[e.code ?? ""] ?? `Is ${e.code}.`;
    }
    if (status === 422 && errors.length) {
      this.message = Object.values(this.fields).join(" ") || this.message;
    }
  }
}

// GHES validation codes, and the mock's own, as sentences.
const CODES: Record<string, string> = {
  missing_field: "Required.",
  invalid: "Not valid.",
  already_exists: "Already taken.",
  too_long: "Too long.",
  reserved_domain: "This domain is reserved and cannot receive mail.",
  last_owner: "An organization needs at least one owner.",
  already_member: "Already a member of this organization.",
  already_invited: "Already has a pending invitation.",
  cycle: "A team cannot be nested under itself or its own child team.",
  secret_nesting: "Secret teams cannot be nested or have child teams.",
  not_allowed: "The enterprise does not allow organizations to change this hook.",
  too_many: "Pin at most six repositories.",
};

type Result<T> = { data?: T; error?: unknown; response: Response };

// unwrap for writes: keeps the 422 body so forms can show field errors.
export async function send<T>(call: Promise<Result<T>>): Promise<T> {
  const { data, error, response } = await call;
  if (!response.ok) throw new WriteError(response.status, error);
  return data as T;
}

export function messageOf(e: unknown) {
  return e instanceof Error ? e.message : String(e);
}
