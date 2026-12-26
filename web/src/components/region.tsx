import { Suspense, type ReactNode } from "react";
import { QueryErrorResetBoundary } from "@tanstack/react-query";
import { ErrorBoundary } from "react-error-boundary";
import { HugeiconsIcon } from "@hugeicons/react";
import { AlertCircleIcon, Refresh01Icon } from "@hugeicons/core-free-icons";
import { ApiError } from "@/api/client";
import { Alert, AlertDescription, AlertTitle } from "@/components/reui/alert";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";

// One page region: its own error boundary, its own Suspense, its own queries.
// "Try again" resets the failed queries inside this region only; a region that reads a
// TanStack DB collection passes onRetry to reload it.
export function Region({
  name,
  children,
  rows = 3,
  fallback,
  onRetry,
  hideNotFound,
  compact,
}: {
  name: string;
  children: ReactNode;
  rows?: number;
  fallback?: ReactNode;
  onRetry?: () => unknown;
  // A widget whose route the server does not serve (a 404) renders nothing.
  hideNotFound?: boolean;
  // A slot too small for the alert, such as the top bar, shows one retry button instead.
  compact?: boolean;
}) {
  return (
    <QueryErrorResetBoundary>
      {({ reset }) => (
        <ErrorBoundary
          onReset={() => {
            reset();
            onRetry?.();
          }}
          fallbackRender={({ error, resetErrorBoundary }) =>
            hideNotFound && error instanceof ApiError && error.status === 404 ? null : compact ? (
              <Button
                size="sm"
                variant="ghost"
                className="text-destructive"
                data-region-error={name}
                title={`Could not load ${name}: ${message(error)}`}
                aria-label={`Retry: could not load ${name} (${message(error)})`}
                onClick={resetErrorBoundary}
              >
                <HugeiconsIcon icon={AlertCircleIcon} strokeWidth={2} data-icon="inline-start" />
                <span className="hidden sm:inline">Retry</span>
              </Button>
            ) : (
              <Alert variant="destructive" data-region-error={name}>
                <HugeiconsIcon icon={AlertCircleIcon} strokeWidth={2} />
                <AlertTitle className="line-clamp-none">Could not load {name}</AlertTitle>
                <AlertDescription>
                  {message(error)}
                  <Button size="sm" variant="outline" className="mt-1" onClick={resetErrorBoundary}>
                    <HugeiconsIcon icon={Refresh01Icon} strokeWidth={2} data-icon="inline-start" />
                    Try again
                  </Button>
                </AlertDescription>
              </Alert>
            )
          }
        >
          <Suspense fallback={fallback === undefined ? <RegionSkeleton rows={rows} /> : fallback}>
            {children}
          </Suspense>
        </ErrorBoundary>
      )}
    </QueryErrorResetBoundary>
  );
}

const message = (error: unknown) => (error instanceof Error ? error.message : String(error));

export function RegionSkeleton({ rows = 3 }: { rows?: number }) {
  return (
    <div className="flex flex-col gap-2" aria-busy="true">
      {Array.from({ length: rows }, (_, i) => (
        <Skeleton key={i} className="h-5" style={{ width: `${90 - ((i * 17) % 40)}%` }} />
      ))}
    </div>
  );
}
