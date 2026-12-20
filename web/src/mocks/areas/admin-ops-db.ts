import type { Schemas } from "@/api/client";
import type { ReleaseEntry } from "@/areas/agents/api";
import type { InstallApp, StaffRepo } from "@/areas/admin/stafftools-api";
import { encodeEntry, type DecodedEntry } from "@/areas/admin/release-codec";
import { API, id, sha, users } from "../world";
import { db as core } from "./core-db";
import { ownerHidden } from "./admin-db";
import { unlockedUntil } from "./admin-undelete-db";
import { elapsed, iso, phaseAt, startedClock, total, type Clock, type Phase } from "./admin-time";

// Migrations and the Graftyard rows. Each
// long-running process is a clock plus the phases it walks; a read computes the state
// at that moment, so nothing drifts and a reload starts over.

type Repository = Schemas["repository"];

// ---- Org and user migrations ----

export type MigrationState = "pending" | "exporting" | "exported" | "failed";

// About 15 s from pending to exported: queue, then the export itself.
export const EXPORT_PHASES: readonly Phase<MigrationState>[] = [
  ["pending", 3000],
  ["exporting", 12000],
  ["exported", 0],
];
// An export that includes a repository with git data over the archive limit fails late.
const FAILING_PHASES: readonly Phase<MigrationState>[] = [
  ["pending", 3000],
  ["exporting", 8000],
  ["failed", 0],
];

type Migration = {
  owner: "org" | "user";
  ownerLogin: string;
  record: Schemas["migration"];
  clock: Clock;
  phases: readonly Phase<MigrationState>[];
  archiveDeleted: boolean;
  unlocked: Set<string>;
};

const migrations: Migration[] = [];

function migration(
  owner: Migration["owner"],
  ownerLogin: string,
  repos: Repository[],
  options: Omit<
    Schemas["migration"],
    | "id"
    | "owner"
    | "guid"
    | "state"
    | "repositories"
    | "url"
    | "created_at"
    | "updated_at"
    | "node_id"
  >,
  startedAt: number,
): Migration {
  const n = id();
  const base =
    owner === "org" ? `${API}/orgs/${ownerLogin}/migrations/${n}` : `${API}/user/migrations/${n}`;
  const failing = repos.some((r) => r.name === "raft") && !options.exclude_git_data;
  const m: Migration = {
    owner,
    ownerLogin,
    record: {
      ...options,
      id: n,
      owner: owner === "org" ? users.org : users.mira,
      guid: `${sha(`mig:${n}`).slice(0, 8)}-${sha(`mig2:${n}`).slice(0, 4)}-11ef-8e2a-${sha(`mig3:${n}`).slice(0, 12)}`,
      state: "pending",
      repositories: repos,
      url: base,
      created_at: iso(startedAt),
      updated_at: iso(startedAt),
      node_id: `MI_${sha(`mig:${n}`).slice(0, 12)}`,
      archive_url: `${base}/archive`,
    },
    clock: startedClock(startedAt),
    phases: failing ? FAILING_PHASES : EXPORT_PHASES,
    archiveDeleted: false,
    unlocked: new Set(),
  };
  migrations.push(m);
  return m;
}

const NO_EXCLUDES = {
  exclude_metadata: false,
  exclude_git_data: false,
  exclude_attachments: false,
  exclude_releases: false,
  exclude_owner_projects: false,
  org_metadata_only: false,
};

// Seeds: one finished export from last week, one that failed, both already terminal.
const weekAgo = Date.parse("2026-11-01T10:00:00Z");
migration(
  "org",
  "graftyard",
  core.repos().filter((r) => r.name === "web"),
  { ...NO_EXCLUDES, lock_repositories: false },
  weekAgo,
);
migration(
  "org",
  "graftyard",
  core.repos().filter((r) => r.name === "raft"),
  { ...NO_EXCLUDES, lock_repositories: true },
  weekAgo + 86_400_000,
);

export function migrationView(m: Migration, now = Date.now()): Schemas["migration"] {
  const at = phaseAt(m.phases, elapsed(m.clock, now));
  const created = Date.parse(m.record.created_at);
  const done = at.index === m.phases.length - 1;
  return {
    ...m.record,
    state: at.state,
    updated_at: iso(done ? created + total(m.phases) : now),
    archive_url: m.archiveDeleted ? undefined : m.record.archive_url,
  };
}

export const migrationState = (m: Migration) => phaseAt(m.phases, elapsed(m.clock)).state;

export function startMigration(
  owner: Migration["owner"],
  ownerLogin: string,
  repos: Repository[],
  options: Omit<
    Schemas["migration"],
    | "id"
    | "owner"
    | "guid"
    | "state"
    | "repositories"
    | "url"
    | "created_at"
    | "updated_at"
    | "node_id"
  >,
) {
  return migration(owner, ownerLogin, repos, options, Date.now());
}

export const listMigrations = (owner: Migration["owner"], ownerLogin: string) =>
  migrations
    .filter((m) => m.owner === owner && m.ownerLogin.toLowerCase() === ownerLogin.toLowerCase())
    .sort((a, b) => b.record.id - a.record.id);

export const findMigration = (owner: Migration["owner"], ownerLogin: string, migrationId: number) =>
  listMigrations(owner, ownerLogin).find((m) => m.record.id === migrationId);

// A locked repository stays locked until unlocked, whatever the export did.
export const isLocked = (m: Migration, repoName: string) =>
  m.record.lock_repositories && !m.unlocked.has(repoName);

export const deleteArchive = (m: Migration) => void (m.archiveDeleted = true);
export const archiveGone = (m: Migration) => m.archiveDeleted;
export const unlock = (m: Migration, repoName: string) => void m.unlocked.add(repoName);

// What a download returns: a small tar-like manifest, so the browser saves a real file.
export function archiveBytes(m: Migration) {
  const manifest = {
    version: "1.0.1",
    github_sha: sha("ghes-3.22.0"),
    guid: m.record.guid,
    repositories: m.record.repositories.map((r) => r.full_name),
    exported_at: migrationView(m).updated_at,
  };
  return new TextEncoder().encode(`schema.json\n${JSON.stringify(manifest, null, 2)}\n`);
}

// Every repository, with the migration that holds a lock on it and any site-admin unlock.
// A repository whose owner is tombstoned is hidden until the owner comes back.
export function staffRepos(): StaffRepo[] {
  return core
    .repos()
    .filter((r) => !ownerHidden(r.owner.login))
    .sort((a, b) => a.full_name.localeCompare(b.full_name))
    .map((r) => ({
      ...r,
      unlocked_until: unlockedUntil(r.full_name),
      locked_by_migration:
        migrations.find(
          (m) =>
            m.owner === "org" &&
            m.record.repositories.some((x) => x.id === r.id) &&
            isLocked(m, r.name),
        )?.record.id ?? null,
    }));
}

// ---- Graftyard: agent apps ----

// The Apps on this install. The install owns the first-party ones, so only those may be
// graftyard_run or mcp (design/AGENT-LAYER.md, "API reference"). Ids match the agents
// area's records (src/mocks/areas/agents-db.ts), which hold the flagged rows.
export const installApps: InstallApp[] = [
  {
    app_id: 9101,
    slug: "codex-connector",
    name: "Codex Connector",
    owned: false,
    description: "A third-party coding agent.",
  },
  {
    app_id: 9102,
    slug: "review-bot",
    name: "Review Bot",
    owned: false,
    description: "Leaves review comments.",
  },
  {
    app_id: 9001,
    slug: "graftyard-agent",
    name: "graftyard-agent",
    owned: true,
    description: "Runs Graftyard agent tasks.",
  },
  {
    app_id: 9002,
    slug: "graftyard-workspace",
    name: "graftyard-workspace",
    owned: true,
    description: "Pushes agent work to workspace forks.",
  },
  {
    app_id: 9003,
    slug: "graftyard-mcp",
    name: "Graftyard MCP",
    owned: true,
    description: "The install's MCP server.",
  },
  {
    app_id: 9004,
    slug: "graftyard-insights",
    name: "graftyard-insights",
    owned: true,
    description: "Overlap and provenance checks.",
  },
  {
    app_id: 9201,
    slug: "claude",
    name: "Claude",
    owned: false,
    description: "Anthropic's coding agent.",
  },
  {
    app_id: 9202,
    slug: "cursor",
    name: "Cursor",
    owned: false,
    description: "Cursor background agents.",
  },
  {
    app_id: 9203,
    slug: "devin",
    name: "Devin",
    owned: false,
    description: "Cognition's coding agent.",
  },
  {
    app_id: 9204,
    slug: "renovate",
    name: "Renovate",
    owned: false,
    description: "Dependency updates.",
  },
];

// ---- Graftyard: the release log ----

const INSTALL = "01JD3Q8Z4T6W7N2K5M9V0R1S3X";
const key = (seed: string) => sha(`key:${seed}`) + sha(`key2:${seed}`).slice(0, 24);
const signature = (seed: string) => ({
  key: key(seed.split(":")[0]!),
  sig: sha(`s:${seed}`) + sha(`s2:${seed}`) + sha(`s3:${seed}`).slice(0, 48),
});

const releaseId = (v: string) => sha(`release.json:${v}`) + sha(`release2.json:${v}`).slice(0, 24);
const intentId = (n: number) => `01JD${sha(`intent:${n}`).slice(0, 22).toUpperCase()}`;

const ENTRIES: Omit<DecodedEntry, "bound">[] = [
  {
    kind: "Genesis",
    body: {
      install: INSTALL,
      account: "acct_graftyard",
      evaluation: false,
      sites: ["weur", "enam", "apac"],
      keys: {
        generation: 0,
        customer: key("customer"),
        vendor: null,
        release: key("release"),
        drain: key("drain"),
        executor: key("executor"),
      },
      restore: null,
    },
    signatures: [signature("customer:genesis")],
  },
  {
    kind: "Keys",
    body: {
      generation: 1,
      customer: key("customer"),
      vendor: null,
      release: key("release"),
      drain: key("drain"),
      executor: key("executor"),
      agents_executor: key("agents_executor"),
      ring: [],
    },
    signatures: [signature("customer:keys1")],
  },
  {
    kind: "ReleaseUploaded",
    body: {
      release: releaseId("0.4.0"),
      versions: [
        ["AgentsFront", "7c1e…"],
        ["Controller", "9a42…"],
      ],
      reads: [{ family: 1, version: 3 }],
    },
    signatures: [signature("agents_executor:up1")],
  },
  {
    kind: "Intent",
    body: {
      id: intentId(1),
      issued_at: "2026-11-02T09:00:00Z",
      not_after: "2026-11-09T09:00:00Z",
      intent: { ControllerRoll: { release: releaseId("0.4.0") } },
      undo: [{ ControllerPointer: { pin: releaseId("0.3.2") } }],
    },
    signatures: [signature("customer:intent1")],
  },
  {
    kind: "IntentStep",
    body: { intent: intentId(1), step: 0 },
    signatures: [signature("agents_executor:step0")],
  },
  {
    kind: "IntentStep",
    body: { intent: intentId(1), step: 1 },
    signatures: [signature("agents_executor:step1")],
  },
  {
    kind: "ControllerPointer",
    body: {
      pin: releaseId("0.3.2"),
      reason: "graft-controller 1% gate: error rate 2.1% over 0.5%",
    },
    signatures: [signature("customer:undo1")],
  },
  {
    kind: "IntentDone",
    body: { intent: intentId(1) },
    signatures: [signature("agents_executor:done1")],
  },
  {
    kind: "Intent",
    body: {
      id: intentId(2),
      issued_at: "2026-11-06T09:00:00Z",
      not_after: "2026-11-13T09:00:00Z",
      intent: { Rotate: { secret: "AgentsAppKey", slot: 1 } },
      undo: [],
    },
    signatures: [signature("customer:intent2")],
  },
  {
    kind: "IntentStep",
    body: { intent: intentId(2), step: 0 },
    signatures: [signature("agents_executor:r0")],
  },
  { kind: "Halt", body: { intent: intentId(2) }, signatures: [signature("customer:halt2")] },
  {
    kind: "Resume",
    body: { intent: intentId(2), undo: [] },
    signatures: [signature("customer:resume2")],
  },
  {
    kind: "IntentDone",
    body: { intent: intentId(2) },
    signatures: [signature("agents_executor:done2")],
  },
];

export const releaseEntries: ReleaseEntry[] = ENTRIES.map((e, i) => {
  const prev = i === 0 ? null : sha(`digest:${i - 1}`) + sha(`digest2:${i - 1}`).slice(0, 24);
  const undo = e.kind === "ControllerPointer";
  return {
    index: i + 1,
    entry: encodeEntry({
      ...e,
      bound: {
        install: INSTALL,
        group: "Release",
        prev: undo ? null : prev,
        parent: undo ? intentId(1) : null,
      },
    }),
  };
});
// One entry in a format this console cannot read, to show the opaque case.
releaseEntries.push({
  index: releaseEntries.length + 1,
  entry: btoa(
    String.fromCharCode(0x47, 0x59, 0x52, 0x45, 2, ...new TextEncoder().encode("SiteMode v2")),
  ),
});
