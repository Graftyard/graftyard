import { useSuspenseQuery } from "@tanstack/react-query";
import { HugeiconsIcon } from "@hugeicons/react";
import { ComputerIcon } from "@hugeicons/core-free-icons";
import type { Schemas } from "@/api/client";
import { Panel } from "@/components/panel";
import { Badge } from "@/components/reui/badge";
import { runnersQuery } from "./scope";

type Runner = Schemas["runner"];

// Read-only: runners register themselves from the CLI, just in time for one job each.
export function RunnerList({ owner, repo }: { owner: string; repo: string }) {
  const { data } = useSuspenseQuery(runnersQuery({ owner, repo }));

  return (
    <Panel
      title={`Self-hosted runners (${data.total_count})`}
      flush
      actions={
        <p className="text-muted-foreground text-xs" data-testid="runners-help">
          Runners register with{" "}
          <code className="font-mono">
            graftyard runners register --edge &lt;url&gt; --repo {owner}/{repo}
          </code>{" "}
          (JIT, one job each).
        </p>
      }
    >
      {data.runners.length === 0 ? (
        <p
          className="text-muted-foreground px-4 py-6 text-center text-sm"
          data-testid="runners-empty"
        >
          No self-hosted runners yet. Add one to run jobs on your own machines.
        </p>
      ) : (
        <ul className="divide-y" data-testid="runners">
          {data.runners.map((r) => (
            <li
              key={r.id}
              className="flex flex-wrap items-center gap-3 px-4 py-2.5 text-sm"
              data-runner={r.name}
            >
              <HugeiconsIcon
                icon={ComputerIcon}
                strokeWidth={2}
                className="text-muted-foreground size-4"
              />
              <div className="min-w-0 flex-1">
                <div className="flex items-center gap-2">
                  <span className="font-medium">{r.name}</span>
                  <span className="text-muted-foreground text-xs">
                    {r.os} · v{r.version}
                  </span>
                </div>
                <div className="mt-1 flex flex-wrap gap-1">
                  {r.labels.map((l) => (
                    <Badge
                      key={l.name}
                      variant={l.type === "custom" ? "info-light" : "outline"}
                      size="sm"
                      className="font-mono"
                    >
                      {l.name}
                    </Badge>
                  ))}
                </div>
              </div>
              <RunnerStatus runner={r} />
            </li>
          ))}
        </ul>
      )}
    </Panel>
  );
}

function RunnerStatus({ runner }: { runner: Runner }) {
  if (runner.status !== "online")
    return (
      <Badge variant="outline" data-runner-status="offline">
        Offline
      </Badge>
    );
  return runner.busy ? (
    <Badge variant="warning-light" data-runner-status="active">
      Active
    </Badge>
  ) : (
    <Badge variant="success-light" data-runner-status="idle">
      Idle
    </Badge>
  );
}
