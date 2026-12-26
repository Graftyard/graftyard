import { createFileRoute, Link, notFound } from "@tanstack/react-router";
import { ApiError } from "@/api/client";
import { Deliveries, HookEditor } from "@/areas/orgs/hooks";
import { deliveriesQuery, hookQuery } from "@/areas/orgs/queries";
import { PageHeader, Panel } from "@/components/panel";
import { Region } from "@/components/region";

// A webhook's settings and, for an existing hook, its recent deliveries.
export const Route = createFileRoute("/orgs/$org/settings/hooks/$hookId")({
  loader: async ({ context: { queryClient }, params }) => {
    if (params.hookId === "new") return;
    // An id that is not a number, or a hook GHES answers 404 for, is the not-found page.
    const id = Number(params.hookId);
    if (!/^\d+$/.test(params.hookId)) throw notFound();
    void queryClient.prefetchQuery(deliveriesQuery(params.org, id));
    await queryClient.fetchQuery(hookQuery(params.org, id)).catch((e: unknown) => {
      if (e instanceof ApiError && e.status === 404) throw notFound();
    });
  },
  component: HookPage,
});

function HookPage() {
  const { org, hookId } = Route.useParams();
  const id = hookId === "new" ? "new" : Number(hookId);
  return (
    <div className="flex flex-col gap-4">
      <PageHeader
        title={id === "new" ? "Add webhook" : "Manage webhook"}
        description={
          <Link to="/orgs/$org/settings/hooks" params={{ org }} className="hover:underline">
            Back to webhooks
          </Link>
        }
      />
      <Panel title="Settings" flush>
        <Region name="webhook" rows={6}>
          <HookEditor org={org} id={id} />
        </Region>
      </Panel>
      {id !== "new" && (
        <Panel title="Recent deliveries" flush>
          <Region name="deliveries" rows={4}>
            <Deliveries org={org} hookId={id} />
          </Region>
        </Panel>
      )}
    </div>
  );
}
