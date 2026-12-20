import { createFileRoute } from "@tanstack/react-router";
import { useSuspenseQuery } from "@tanstack/react-query";
import { metaQuery } from "@/areas/admin/queries";
import { PageHeader } from "@/components/panel";
import { Region } from "@/components/region";
import { Skeleton } from "@/components/ui/skeleton";

export const Route = createFileRoute("/stafftools/overview")({
  loader: ({ context: { queryClient } }) => {
    void queryClient.prefetchQuery(metaQuery());
  },
  component: Overview,
});

function Overview() {
  return (
    <PageHeader
      title="Overview"
      description={
        <Region name="instance version" fallback={<Skeleton className="h-4 w-48" />}>
          <Version />
        </Region>
      }
    />
  );
}

function Version() {
  const { data } = useSuspenseQuery(metaQuery());
  return (
    <span data-testid="installed-version">
      GitHub Enterprise Server {data.installed_version ?? "unknown"}, served by Graftyard on{" "}
      <code className="text-xs">ghes.graftyard.test</code>
    </span>
  );
}
