import { Link } from "@tanstack/react-router";
import { useMutation, useQueryClient, useSuspenseQuery } from "@tanstack/react-query";
import { toast } from "sonner";
import { HugeiconsIcon } from "@hugeicons/react";
import { ArrowDown01Icon, StarIcon, ViewIcon, ViewOffIcon } from "@hugeicons/core-free-icons";
import { api, unwrap, type Schemas } from "@/api/client";
import { repoQuery } from "@/areas/core/queries";
import { ButtonGroup } from "@/components/ui/button-group";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import {
  starredQuery,
  watchersQuery,
  watchQuery,
  type WatchMode,
  type WatchState,
} from "./queries";

type Repo = { owner: string; repo: string };
type FullRepo = Schemas["full-repository"];

// ---- Star ----

// Toggles at once: the button and the count move before the PUT or DELETE answers, and
// snap back with a toast if it fails.
export function StarButton(r: Repo) {
  const queryClient = useQueryClient();
  const { data: starred } = useSuspenseQuery(starredQuery(r));
  const { data: repo } = useSuspenseQuery(repoQuery(r));
  const star = useMutation({
    mutationFn: async (next: boolean) => {
      const path = { params: { path: r } };
      await unwrap(
        next
          ? api.PUT("/user/starred/{owner}/{repo}", path)
          : api.DELETE("/user/starred/{owner}/{repo}", path),
      );
    },
    onMutate: async (next) => {
      const keys = [starredQuery(r).queryKey, repoQuery(r).queryKey];
      await Promise.all(keys.map((queryKey) => queryClient.cancelQueries({ queryKey })));
      const before = { starred, repo: queryClient.getQueryData<FullRepo>(repoQuery(r).queryKey) };
      queryClient.setQueryData(starredQuery(r).queryKey, next);
      queryClient.setQueryData<FullRepo>(
        repoQuery(r).queryKey,
        (old) => old && { ...old, stargazers_count: old.stargazers_count + (next ? 1 : -1) },
      );
      return before;
    },
    onError: (e, next, before) => {
      queryClient.setQueryData(starredQuery(r).queryKey, before?.starred);
      queryClient.setQueryData(repoQuery(r).queryKey, before?.repo);
      toast.error(
        next ? `Could not star ${r.owner}/${r.repo}` : `Could not unstar ${r.owner}/${r.repo}`,
        {
          description: e.message,
        },
      );
    },
    onSettled: () =>
      Promise.all([
        ...[starredQuery(r), repoQuery(r)].map(({ queryKey }) =>
          queryClient.invalidateQueries({ queryKey }),
        ),
        queryClient.invalidateQueries({ queryKey: ["repos", r.owner, r.repo, "stargazers"] }),
        queryClient.invalidateQueries({ queryKey: ["user", "starred"], exact: true }),
      ]),
  });
  return (
    <ButtonGroup>
      <Button
        variant="outline"
        size="sm"
        className="rounded-sm"
        aria-pressed={starred}
        onClick={() => star.mutate(!starred)}
        data-testid="star-button"
      >
        <HugeiconsIcon
          icon={StarIcon}
          strokeWidth={2}
          data-icon="inline-start"
          className={starred ? "fill-warning text-warning" : undefined}
        />
        {starred ? "Starred" : "Star"}
      </Button>
      <Button
        variant="outline"
        size="sm"
        className="rounded-sm tabular-nums"
        render={<Link to="/$owner/$repo/stargazers" params={r} />}
        nativeButton={false}
        aria-label={`${repo.stargazers_count} stargazers`}
        data-testid="star-count"
      >
        {repo.stargazers_count}
      </Button>
    </ButtonGroup>
  );
}

// ---- Watch ----

const MODES: Record<
  WatchMode,
  { label: string; hint: string; body?: { subscribed: boolean; ignored: boolean } }
> = {
  participating: {
    label: "Participating and @mentions",
    hint: "Only threads you take part in or are mentioned in.",
  },
  all: {
    label: "All activity",
    hint: "Every issue, pull request, and release.",
    body: { subscribed: true, ignored: false },
  },
  ignore: {
    label: "Ignore",
    hint: "Never notify, even when @mentioned.",
    body: { subscribed: false, ignored: true },
  },
};

export function WatchButton(r: Repo) {
  const queryClient = useQueryClient();
  const { data: watch } = useSuspenseQuery(watchQuery(r));
  const { data: watchers } = useSuspenseQuery(watchersQuery(r));

  const set = useMutation({
    mutationFn: async (mode: WatchMode) => {
      const path = { params: { path: r } };
      const body = MODES[mode].body;
      await unwrap(
        body
          ? api.PUT("/repos/{owner}/{repo}/subscription", { ...path, body })
          : api.DELETE("/repos/{owner}/{repo}/subscription", path),
      );
    },
    onMutate: async (mode) => {
      await queryClient.cancelQueries({ queryKey: watchQuery(r).queryKey });
      const before = queryClient.getQueryData<WatchState>(watchQuery(r).queryKey);
      queryClient.setQueryData<WatchState>(watchQuery(r).queryKey, { mode });
      return before;
    },
    onError: (e, mode, before) => {
      queryClient.setQueryData(watchQuery(r).queryKey, before);
      toast.error(`Could not change watching to "${MODES[mode].label}"`, {
        description: e.message,
      });
    },
    onSuccess: (_, mode) => toast.success(`Watching ${r.owner}/${r.repo}: ${MODES[mode].label}`),
    onSettled: () =>
      Promise.all(
        [watchQuery(r), watchersQuery(r)].map(({ queryKey }) =>
          queryClient.invalidateQueries({ queryKey }),
        ),
      ),
  });

  const watching = watch.mode === "all";
  const label = watch.mode === "ignore" ? "Ignoring" : watching ? "Unwatch" : "Watch";
  return (
    <>
      <ButtonGroup>
        <DropdownMenu>
          <DropdownMenuTrigger
            render={
              <Button
                variant="outline"
                size="sm"
                className="rounded-sm"
                data-testid="watch-button"
                data-mode={watch.mode}
              >
                <HugeiconsIcon
                  icon={watch.mode === "ignore" ? ViewOffIcon : ViewIcon}
                  strokeWidth={2}
                  data-icon="inline-start"
                />
                {label}
                <HugeiconsIcon icon={ArrowDown01Icon} strokeWidth={2} data-icon="inline-end" />
              </Button>
            }
          />
          <DropdownMenuContent align="end" className="w-72 rounded-sm">
            <DropdownMenuGroup>
              <DropdownMenuLabel>
                Notifications for {r.owner}/{r.repo}
              </DropdownMenuLabel>
              <DropdownMenuRadioGroup
                value={watch.mode}
                onValueChange={(v) => {
                  if (v !== watch.mode) set.mutate(v as WatchMode);
                }}
              >
                {(Object.keys(MODES) as WatchMode[]).map((m) => (
                  <DropdownMenuRadioItem
                    key={m}
                    value={m}
                    closeOnClick
                    className="items-start rounded-sm"
                    data-testid={`watch-${m}`}
                  >
                    <span className="flex flex-col">
                      <span className="font-medium">{MODES[m].label}</span>
                      <span className="text-muted-foreground text-xs">{MODES[m].hint}</span>
                    </span>
                  </DropdownMenuRadioItem>
                ))}
              </DropdownMenuRadioGroup>
            </DropdownMenuGroup>
          </DropdownMenuContent>
        </DropdownMenu>
        <Button
          variant="outline"
          size="sm"
          className="rounded-sm tabular-nums"
          render={<Link to="/$owner/$repo/watchers" params={r} />}
          nativeButton={false}
          aria-label={`${watchers.length} watchers`}
          data-testid="watch-count"
        >
          {watchers.length}
        </Button>
      </ButtonGroup>
    </>
  );
}
