import { useState } from "react";
import { createFileRoute } from "@tanstack/react-router";
import { useQuery, useSuspenseQuery } from "@tanstack/react-query";
import { useForm } from "@tanstack/react-form";
import { HugeiconsIcon } from "@hugeicons/react";
import {
  Add01Icon,
  CancelCircleIcon,
  Delete02Icon,
  Download04Icon,
  LockKeyIcon,
  SquareUnlock01Icon,
} from "@hugeicons/core-free-icons";
import { api, type Schemas } from "@/api/client";
import {
  orgMigrationsQuery,
  staffOrgsQuery,
  staffReposQuery,
  userMigrationsQuery,
} from "@/areas/admin/queries";
import { send, showFieldErrors, StateBadge, useWrite, when } from "@/areas/admin/ui";
import { PageHeader, Panel } from "@/components/panel";
import { Region } from "@/components/region";
import { Alert, AlertDescription, AlertTitle } from "@/components/reui/alert";
import { Badge } from "@/components/reui/badge";
import {
  Timeline,
  TimelineContent,
  TimelineDate,
  TimelineHeader,
  TimelineIndicator,
  TimelineItem,
  TimelineSeparator,
  TimelineTitle,
} from "@/components/reui/timeline";
import {
  AlertDialog,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import {
  Field,
  FieldDescription,
  FieldError,
  FieldLabel,
  FieldLegend,
  FieldSet,
} from "@/components/ui/field";
import { NativeSelect, NativeSelectOption } from "@/components/ui/native-select";
import { Spinner } from "@/components/ui/spinner";

export const Route = createFileRoute("/stafftools/migrations")({
  validateSearch: (s: Record<string, unknown>): { org?: string } => ({
    org: typeof s.org === "string" && s.org ? s.org : undefined,
  }),
  loader: ({ context: { queryClient }, location }) => {
    const q = new URLSearchParams(location.searchStr);
    void queryClient.prefetchQuery(staffOrgsQuery());
    void queryClient.prefetchQuery(exportsQuery(q.get("org") ?? "graftyard"));
  },
  component: Page,
});

function Page() {
  return (
    <>
      <PageHeader
        title="Migrations"
        description="Export an organization's repositories to an archive."
      />
      <Region name="organizations" rows={4}>
        <Exports />
      </Region>
    </>
  );
}

// ---- Organization exports ----

type Migration = Schemas["migration"];
type ExportState = "pending" | "exporting" | "exported" | "failed";
const EXPORT_STEPS: ExportState[] = ["pending", "exporting", "exported"];
const isActive = (m: Migration) => m.state === "pending" || m.state === "exporting";

// An export's source is an organization or, as `?org=@me`, the viewer's own account
// (`/user/migrations`). GHES 3.22 types no archive delete or unlock for the latter.
const ME = "@me";
const exportsQuery = (source: string) =>
  source === ME ? userMigrationsQuery() : orgMigrationsQuery(source);

function Exports() {
  const { data: orgs } = useSuspenseQuery(staffOrgsQuery());
  const { org = "graftyard" } = Route.useSearch();
  const navigate = Route.useNavigate();
  const [starting, setStarting] = useState(false);
  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center gap-2">
        <label className="flex items-center gap-2 text-sm">
          Source
          <NativeSelect
            size="sm"
            value={org}
            onChange={(e) => navigate({ search: (p) => ({ ...p, org: e.target.value }) })}
          >
            {orgs.map((o) => (
              <NativeSelectOption key={o.login} value={o.login}>
                {o.login}
              </NativeSelectOption>
            ))}
            <NativeSelectOption value={ME}>Your account</NativeSelectOption>
          </NativeSelect>
        </label>
        <Button size="sm" className="ml-auto" onClick={() => setStarting(true)}>
          <HugeiconsIcon icon={Add01Icon} strokeWidth={2} data-icon="inline-start" />
          Start an export
        </Button>
      </div>
      <Region name="migrations" rows={4}>
        <MigrationList key={org} org={org} />
      </Region>
      {starting && (
        <Region name="repositories" fallback={null}>
          <StartExport org={org} onClose={() => setStarting(false)} />
        </Region>
      )}
    </div>
  );
}

function MigrationList({ org }: { org: string }) {
  // Poll every 1.5 s while an export runs, so its state moves on screen.
  const { data } = useSuspenseQuery({
    ...exportsQuery(org),
    refetchInterval: (q) => (q.state.data?.some(isActive) ? 1500 : false),
  });
  if (data.length === 0) {
    return (
      <Panel>
        <p className="text-muted-foreground p-6 text-center text-sm">
          No exports for {org === ME ? "your account" : org} yet.
        </p>
      </Panel>
    );
  }
  return (
    <div className="flex flex-col gap-3" data-testid="migrations">
      {data.map((m) => (
        <MigrationCard key={m.id} org={org} m={m} />
      ))}
    </div>
  );
}

function MigrationCard({ org, m }: { org: string; m: Migration }) {
  const [confirming, setConfirming] = useState(false);
  const key = exportsQuery(org).queryKey;
  const own = org === ME;
  const state = m.state as ExportState;
  const download = useWrite({
    run: async () => {
      const { data, response } = own
        ? await api.GET("/user/migrations/{migration_id}/archive", {
            params: { path: { migration_id: m.id } },
            parseAs: "blob",
          })
        : await api.GET("/orgs/{org}/migrations/{migration_id}/archive", {
            params: { path: { org, migration_id: m.id } },
            parseAs: "blob",
          });
      if (!response.ok || !data)
        throw new Error(
          response.status === 404 ? "The archive is gone." : `HTTP ${response.status}`,
        );
      const url = URL.createObjectURL(data);
      const a = Object.assign(document.createElement("a"), {
        href: url,
        download: `migration-${m.guid}.tar.gz`,
      });
      a.click();
      URL.revokeObjectURL(url);
      return data.size;
    },
    invalidate: [],
    failure: `Could not download the archive of export #${m.id}`,
    success: (size) => `Downloaded the archive (${size} bytes)`,
  });
  const remove = useWrite({
    run: () =>
      send(
        api.DELETE("/orgs/{org}/migrations/{migration_id}/archive", {
          params: { path: { org, migration_id: m.id } },
        }),
      ),
    invalidate: [key],
    failure: `Could not delete the archive of export #${m.id}`,
    success: "Archive deleted. The migration record stays.",
    onSuccess: () => setConfirming(false),
  });
  const unlock = useWrite({
    run: (repo: string) =>
      send(
        api.DELETE("/orgs/{org}/migrations/{migration_id}/repos/{repo_name}/lock", {
          params: { path: { org, migration_id: m.id, repo_name: repo } },
        }),
      ),
    invalidate: [key, staffReposQuery().queryKey],
    failure: (repo) => `Could not unlock ${org}/${repo}`,
    success: (_, repo) => `Unlocked ${org}/${repo}`,
  });
  const failed = state === "failed";
  const step = failed ? 2 : EXPORT_STEPS.indexOf(state);
  return (
    <Panel
      title={
        <span className="flex items-center gap-2">
          Export #{m.id}
          <StateBadge
            tone={
              failed
                ? "destructive-light"
                : state === "exported"
                  ? "success-light"
                  : "warning-light"
            }
          >
            {isActive(m) && <Spinner className="size-3" />}
            <span data-migration-state={m.id}>{state}</span>
          </StateBadge>
        </span>
      }
      actions={<span className="text-muted-foreground text-xs">Started {when(m.created_at)}</span>}
    >
      <div className="grid gap-4 md:grid-cols-[14rem_minmax(0,1fr)]">
        <Timeline value={step + 1} className="self-start" data-testid={`timeline-${m.id}`}>
          {(failed ? (["pending", "exporting", "failed"] as const) : EXPORT_STEPS).map((s, i) => (
            <TimelineItem
              key={s}
              step={i + 1}
              className="group-data-[orientation=vertical]/timeline:ms-8"
            >
              <TimelineHeader>
                <TimelineSeparator />
                <TimelineIndicator
                  className={
                    s === "failed"
                      ? "border-destructive bg-destructive"
                      : i < step || (i === step && !isActive(m))
                        ? "border-primary bg-primary"
                        : i === step
                          ? "border-warning"
                          : undefined
                  }
                />
                <TimelineTitle className="text-sm capitalize">{s}</TimelineTitle>
              </TimelineHeader>
              <TimelineContent className="text-xs">
                <TimelineDate className="mb-0">
                  {i === step ? (isActive(m) ? "now" : when(m.updated_at)) : i < step ? "done" : ""}
                </TimelineDate>
              </TimelineContent>
            </TimelineItem>
          ))}
        </Timeline>
        <div className="flex min-w-0 flex-col gap-3 text-sm">
          {failed && (
            <Alert variant="destructive">
              <HugeiconsIcon icon={CancelCircleIcon} strokeWidth={2} />
              <AlertTitle>The export failed</AlertTitle>
              <AlertDescription>
                A repository's git data is over the archive size limit. Start again with git data
                excluded, or export it alone.
              </AlertDescription>
            </Alert>
          )}
          <div className="flex flex-wrap gap-1">
            {[
              ["lock_repositories", "locks repositories"],
              ["exclude_git_data", "no git data"],
              ["exclude_metadata", "no metadata"],
              ["exclude_attachments", "no attachments"],
              ["exclude_releases", "no releases"],
              ["exclude_owner_projects", "no projects"],
              ["org_metadata_only", "org metadata only"],
            ]
              .filter(([k]) => m[k as keyof Migration])
              .map(([, label]) => (
                <Badge key={label} variant="outline" size="sm">
                  {label}
                </Badge>
              ))}
          </div>
          <ul className="divide-y rounded-sm border">
            {m.repositories.map((r) => {
              return (
                <li key={r.id} className="flex items-center gap-2 px-3 py-1.5">
                  <span className="flex-1 font-medium">{r.full_name}</span>
                  {m.lock_repositories && !own && (
                    <Lock
                      m={m}
                      repo={r.name}
                      onUnlock={() => unlock.mutate(r.name)}
                      busy={unlock.isPending}
                    />
                  )}
                </li>
              );
            })}
          </ul>
          <div className="flex flex-wrap gap-2">
            <Button
              size="sm"
              variant="outline"
              disabled={state !== "exported" || !m.archive_url || download.isPending}
              onClick={() => download.mutate(undefined)}
            >
              <HugeiconsIcon icon={Download04Icon} strokeWidth={2} data-icon="inline-start" />
              Download archive
            </Button>
            {!own && (
              <Button
                size="sm"
                variant="destructive"
                disabled={state !== "exported" || !m.archive_url || remove.isPending}
                onClick={() => setConfirming(true)}
              >
                <HugeiconsIcon icon={Delete02Icon} strokeWidth={2} data-icon="inline-start" />
                Delete archive
              </Button>
            )}
            <AlertDialog open={confirming} onOpenChange={setConfirming}>
              <AlertDialogContent className="rounded-sm">
                <AlertDialogHeader>
                  <AlertDialogTitle>Delete the archive of export #{m.id}?</AlertDialogTitle>
                  <AlertDialogDescription>
                    The archive cannot be downloaded again. The migration record stays; start a new
                    export to get another archive.
                  </AlertDialogDescription>
                </AlertDialogHeader>
                <AlertDialogFooter>
                  <AlertDialogCancel size="sm">Cancel</AlertDialogCancel>
                  <Button
                    size="sm"
                    variant="destructive"
                    disabled={remove.isPending}
                    onClick={() => remove.mutate(undefined)}
                  >
                    Delete archive
                  </Button>
                </AlertDialogFooter>
              </AlertDialogContent>
            </AlertDialog>
            {state === "exported" && !m.archive_url && (
              <span className="text-muted-foreground self-center text-xs">Archive deleted.</span>
            )}
          </div>
        </div>
      </div>
    </Panel>
  );
}

// Whether a repository is still locked reads from the stafftools repository index.
function Lock({
  m,
  repo,
  onUnlock,
  busy,
}: {
  m: Migration;
  repo: string;
  onUnlock: () => void;
  busy: boolean;
}) {
  const { data } = useQuery(staffReposQuery());
  const r = data?.find((x) => x.name === repo);
  if (!r || r.locked_by_migration !== m.id)
    return <span className="text-muted-foreground text-xs">unlocked</span>;
  return (
    <>
      <Badge variant="warning-light" size="sm">
        <HugeiconsIcon icon={LockKeyIcon} strokeWidth={2} />
        locked
      </Badge>
      <Button size="xs" variant="outline" disabled={busy} onClick={onUnlock}>
        <HugeiconsIcon icon={SquareUnlock01Icon} strokeWidth={2} />
        Unlock
      </Button>
    </>
  );
}

function StartExport({ org, onClose }: { org: string; onClose: () => void }) {
  const { data: repos } = useSuspenseQuery(staffReposQuery());
  const own = org === ME;
  // An account export names repositories in full; an organization's, by name.
  const mine = own ? repos : repos.filter((r) => r.owner.login.toLowerCase() === org.toLowerCase());
  const repoName = (r: (typeof repos)[number]) => (own ? r.full_name : r.name);
  const start = useWrite({
    run: (body: {
      repositories: string[];
      lock_repositories: boolean;
      exclude_git_data: boolean;
      exclude_metadata: boolean;
      exclude_attachments: boolean;
      exclude_releases: boolean;
    }) =>
      send(
        own
          ? api.POST("/user/migrations", { body })
          : api.POST("/orgs/{org}/migrations", { params: { path: { org } }, body }),
      ),
    invalidate: [exportsQuery(org).queryKey, staffReposQuery().queryKey],
    failure: "Could not start the export",
    success: (m) => `Export #${m.id} queued`,
    onSuccess: onClose,
    onError: (e) => showFieldErrors(e, form, { repositories: "repositories" }),
  });
  const form = useForm({
    defaultValues: {
      repositories: [] as string[],
      lock_repositories: false,
      exclude_git_data: false,
      exclude_metadata: false,
      exclude_attachments: false,
      exclude_releases: false,
    },
    onSubmit: ({ value }) => start.mutateAsync(value).catch(() => {}),
  });
  const options = [
    [
      "lock_repositories",
      "Lock the repositories",
      "Nobody can push or change them until you unlock them. Use it for a final export.",
    ],
    ["exclude_git_data", "Exclude git data", "Export metadata only, without commits."],
    [
      "exclude_metadata",
      "Exclude metadata",
      "Export git data only, without issues and pull requests.",
    ],
    ["exclude_attachments", "Exclude attachments", "Smaller archives, without uploaded files."],
    ["exclude_releases", "Exclude releases", "Without release assets."],
  ] as const;
  return (
    <Dialog open onOpenChange={(o) => !o && onClose()}>
      <DialogContent className="rounded-sm sm:max-w-lg">
        <DialogHeader>
          <DialogTitle>Export from {own ? "your account" : org}</DialogTitle>
          <DialogDescription>
            The archive is ready to download once the export finishes, and is kept for 7 days.
          </DialogDescription>
        </DialogHeader>
        <form
          id="start-export"
          className="flex flex-col gap-4"
          onSubmit={(e) => {
            e.preventDefault();
            void form.handleSubmit();
          }}
        >
          <form.Field
            name="repositories"
            validators={{
              onSubmit: ({ value }) =>
                value.length === 0 ? "Pick at least one repository." : undefined,
            }}
          >
            {(field) => (
              <FieldSet>
                <FieldLegend variant="label">Repositories</FieldLegend>
                {mine.length === 0 && (
                  <p className="text-muted-foreground text-sm">{org} has no repositories.</p>
                )}
                {mine.map((r) => (
                  <Field key={r.id} orientation="horizontal">
                    <Checkbox
                      id={`repo-${r.id}`}
                      checked={field.state.value.includes(repoName(r))}
                      onCheckedChange={(v) => {
                        field.setMeta((m) => ({
                          ...m,
                          errorMap: { ...m.errorMap, onServer: undefined },
                        }));
                        field.handleChange(
                          v
                            ? [...field.state.value, repoName(r)]
                            : field.state.value.filter((x) => x !== repoName(r)),
                        );
                      }}
                    />
                    <FieldLabel htmlFor={`repo-${r.id}`}>
                      {r.full_name}
                      {r.locked_by_migration && (
                        <span className="text-warning-foreground dark:text-warning text-xs">
                          {" "}
                          (locked)
                        </span>
                      )}
                    </FieldLabel>
                  </Field>
                ))}
                {field.state.meta.errors.length > 0 && (
                  <FieldError>{field.state.meta.errors.join(". ")}</FieldError>
                )}
              </FieldSet>
            )}
          </form.Field>
          <FieldSet>
            <FieldLegend variant="label">Options</FieldLegend>
            {options.map(([name, label, help]) => (
              <form.Field key={name} name={name}>
                {(field) => (
                  <Field orientation="horizontal" className="items-start">
                    <Checkbox
                      id={name}
                      checked={field.state.value}
                      onCheckedChange={(v) => field.handleChange(!!v)}
                    />
                    <div>
                      <FieldLabel htmlFor={name}>{label}</FieldLabel>
                      <FieldDescription className="text-xs">{help}</FieldDescription>
                    </div>
                  </Field>
                )}
              </form.Field>
            ))}
          </FieldSet>
        </form>
        <DialogFooter>
          <Button size="sm" variant="outline" onClick={onClose}>
            Cancel
          </Button>
          <Button size="sm" type="submit" form="start-export" disabled={start.isPending}>
            Start export
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
