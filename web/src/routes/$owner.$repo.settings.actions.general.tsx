import { createFileRoute } from "@tanstack/react-router";
import { useSuspenseQuery } from "@tanstack/react-query";
import { actionsPermissionsQuery, type ActionsPermissions } from "@/areas/actions/queries";
import { PageHeader, Panel } from "@/components/panel";
import { Region } from "@/components/region";
import { Checkbox } from "@/components/ui/checkbox";
import { Field, FieldDescription, FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { RadioGroup, RadioGroupItem } from "@/components/ui/radio-group";
import { Textarea } from "@/components/ui/textarea";

export const Route = createFileRoute("/$owner/$repo/settings/actions/general")({
  loader: ({ context, params }) =>
    void context.queryClient.prefetchQuery(actionsPermissionsQuery(params)),
  component: ActionsGeneral,
});

function ActionsGeneral() {
  return (
    <div className="flex flex-col gap-4">
      <PageHeader
        title="Actions permissions"
        description="Which actions this repository's workflows may use, and what they may do."
      />
      <Region name="actions permissions" rows={8}>
        <PermissionsForm />
      </Region>
    </div>
  );
}

type Policy = "disabled" | "all" | "local_only" | "selected";

type Values = {
  policy: Policy;
  githubOwned: boolean;
  verified: boolean;
  patterns: string;
  shaPinning: boolean;
  token: "read" | "write";
  approveReviews: boolean;
  fork:
    | "first_time_contributors_new_to_github"
    | "first_time_contributors"
    | "all_external_contributors";
  retention: number;
};

const POLICIES: { value: Policy; label: string; help: string }[] = [
  {
    value: "all",
    label: "Allow all actions and reusable workflows",
    help: "Any action or reusable workflow can be used.",
  },
  {
    value: "local_only",
    label: "Allow graftyard actions and reusable workflows",
    help: "Only actions in repositories of this organization.",
  },
  {
    value: "selected",
    label: "Allow graftyard, and select non-graftyard, actions and reusable workflows",
    help: "Actions you list below, plus this organization's.",
  },
  { value: "disabled", label: "Disable actions", help: "No workflow in this repository runs." },
];

const FORK: { value: Values["fork"]; label: string }[] = [
  {
    value: "first_time_contributors_new_to_github",
    label: "Require approval for first-time contributors who are new to GitHub",
  },
  { value: "first_time_contributors", label: "Require approval for first-time contributors" },
  { value: "all_external_contributors", label: "Require approval for all external contributors" },
];

function toValues(p: ActionsPermissions): Values {
  return {
    policy: p.permissions.enabled ? (p.permissions.allowed_actions ?? "all") : "disabled",
    githubOwned: p.selected.github_owned_allowed ?? true,
    verified: p.selected.verified_allowed ?? false,
    patterns: (p.selected.patterns_allowed ?? []).join("\n"),
    shaPinning: p.permissions.sha_pinning_required ?? false,
    token: p.workflow.default_workflow_permissions,
    approveReviews: p.workflow.can_approve_pull_request_reviews,
    fork: p.fork.approval_policy,
    retention: p.retention.days,
  };
}

// Read-only: the edge serves these settings but not their PUTs, so every repository runs
// with the values shown here.
function PermissionsForm() {
  const { owner, repo } = Route.useParams();
  const { data } = useSuspenseQuery(actionsPermissionsQuery({ owner, repo }));
  const v = toValues(data);

  return (
    <form
      className="flex flex-col gap-4"
      data-testid="actions-permissions"
      onSubmit={(e) => e.preventDefault()}
    >
      <p className="text-muted-foreground text-sm">
        These are the settings Graftyard runs every repository with; they cannot be changed here.
      </p>
      <Panel title="Actions permissions">
        <RadioGroup value={v.policy} disabled className="gap-3">
          {POLICIES.map((p) => (
            <Field key={p.value} orientation="horizontal">
              <RadioGroupItem value={p.value} id={`policy-${p.value}`} disabled />
              <div>
                <FieldLabel htmlFor={`policy-${p.value}`}>{p.label}</FieldLabel>
                <FieldDescription className="text-xs">{p.help}</FieldDescription>
              </div>
            </Field>
          ))}
        </RadioGroup>
        {v.policy === "selected" && (
          <div
            className="mt-4 ml-6 flex flex-col gap-3 border-l pl-4"
            data-testid="selected-actions"
          >
            <Field orientation="horizontal">
              <Checkbox id="gh-owned" checked={v.githubOwned} disabled />
              <FieldLabel htmlFor="gh-owned">Allow actions created by GitHub</FieldLabel>
            </Field>
            <Field orientation="horizontal">
              <Checkbox id="verified" checked={v.verified} disabled />
              <FieldLabel htmlFor="verified">
                Allow actions by Marketplace verified creators
              </FieldLabel>
            </Field>
            <Field>
              <FieldLabel htmlFor="patterns">
                Allow specified actions and reusable workflows
              </FieldLabel>
              <Textarea
                id="patterns"
                className="min-h-20 rounded-sm font-mono text-xs"
                value={v.patterns}
                disabled
              />
              <FieldDescription className="text-xs">
                One per line or comma separated, such as <code>octo-org/octo-repo@*</code>.
              </FieldDescription>
            </Field>
          </div>
        )}
        <Field orientation="horizontal" className="mt-4">
          <Checkbox id="sha-pin" checked={v.shaPinning} disabled />
          <FieldLabel htmlFor="sha-pin">
            Require actions to be pinned to a full-length commit SHA
          </FieldLabel>
        </Field>
      </Panel>

      <Panel title="Workflow permissions">
        <RadioGroup value={v.token} disabled className="gap-3">
          <Field orientation="horizontal">
            <RadioGroupItem value="write" id="token-write" disabled />
            <div>
              <FieldLabel htmlFor="token-write">Read and write permissions</FieldLabel>
              <FieldDescription className="text-xs">
                The GITHUB_TOKEN can read and write every scope.
              </FieldDescription>
            </div>
          </Field>
          <Field orientation="horizontal">
            <RadioGroupItem value="read" id="token-read" disabled />
            <div>
              <FieldLabel htmlFor="token-read">
                Read repository contents and packages permissions
              </FieldLabel>
              <FieldDescription className="text-xs">
                A workflow asks for more with its own permissions key.
              </FieldDescription>
            </div>
          </Field>
        </RadioGroup>
        <Field orientation="horizontal" className="mt-4">
          <Checkbox id="approve" checked={v.approveReviews} disabled />
          <FieldLabel htmlFor="approve">
            Allow GitHub Actions to create and approve pull requests
          </FieldLabel>
        </Field>
      </Panel>

      <Panel title="Fork pull request workflows from outside collaborators">
        <RadioGroup value={v.fork} disabled className="gap-3">
          {FORK.map((o) => (
            <Field key={o.value} orientation="horizontal">
              <RadioGroupItem value={o.value} id={`fork-${o.value}`} disabled />
              <FieldLabel htmlFor={`fork-${o.value}`}>{o.label}</FieldLabel>
            </Field>
          ))}
        </RadioGroup>
      </Panel>

      <Panel title="Artifact and log retention">
        <Field className="max-w-xs">
          <FieldLabel htmlFor="retention">Days</FieldLabel>
          <Input id="retention" type="number" className="rounded-sm" value={v.retention} disabled />
          <FieldDescription className="text-xs">
            At most {data.retention.maximum_allowed_days} days.
          </FieldDescription>
        </Field>
      </Panel>
    </form>
  );
}
