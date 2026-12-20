import { useQueryClient } from "@tanstack/react-query";
import { HugeiconsIcon } from "@hugeicons/react";
import { StopCircleIcon } from "@hugeicons/core-free-icons";
import { api, type Schemas } from "@/api/client";
import { Button } from "@/components/ui/button";
import { runQuery } from "./queries";
import { send, useWrite } from "./write";

type Ref = { owner: string; repo: string; runId: number };
type Run = Schemas["workflow-run"];

const runKeys = ({ owner, repo, runId }: Ref) => [
  ["repos", owner, repo, "actions", "runs"],
  ["_t", "ui", "repos", owner, repo, "actions", "runs", runId],
];

// Shows a run as cancelling the moment the button is pressed.
function useRunPatch(ref: Ref) {
  const queryClient = useQueryClient();
  const key = runQuery(ref).queryKey;
  return (patch: Partial<Run>) => {
    const before = queryClient.getQueryData(key);
    queryClient.setQueryData(key, (r) => r && { ...r, ...patch });
    return () => queryClient.setQueryData(key, before);
  };
}

export function RunActions({ run, ...ref }: Ref & { run: Run }) {
  const patch = useRunPatch(ref);
  const path = { params: { path: { owner: ref.owner, repo: ref.repo, run_id: ref.runId } } };

  const cancel = useWrite({
    run: () => send(api.POST("/repos/{owner}/{repo}/actions/runs/{run_id}/cancel", path)),
    invalidates: () => runKeys(ref),
    optimistic: () => patch({ status: "completed", conclusion: "cancelled" }),
    success: () => "Cancelling this run",
    failure: "Could not cancel this run",
  });

  return (
    <div className="flex flex-wrap items-center gap-2" data-testid="run-actions">
      {run.status !== "completed" && (
        <Button
          variant="outline"
          size="sm"
          onClick={() => cancel.mutate(undefined)}
          disabled={cancel.isPending}
        >
          <HugeiconsIcon icon={StopCircleIcon} strokeWidth={2} data-icon="inline-start" />
          Cancel workflow
        </Button>
      )}
    </div>
  );
}
