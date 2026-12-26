import { createFileRoute, Link } from "@tanstack/react-router";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  Alert02Icon,
  CheckmarkCircle02Icon,
  UserAdd01Icon,
  UserGroupIcon,
} from "@hugeicons/core-free-icons";
import { api, ApiError } from "@/api/client";
import { AuthCard, SignInFirst, signedOut } from "@/areas/account/auth-shell";
import { call } from "@/areas/account/queries";
import { Button } from "@/components/ui/button";

// The link an org invitation mail carries (M7-WP9): the signed-in person's pending
// membership, accepted with PATCH {state: "active"}. An invitation sent to an address goes
// to whoever verified that address, so one not yet verified finds no invitation here and
// is sent to the emails page. Outside the org layout: the invitee is not a member yet.
export const Route = createFileRoute("/orgs_/$org/invitation")({
  component: InvitationPage,
});

function InvitationPage() {
  const { org } = Route.useParams();
  const queryClient = useQueryClient();
  const key = ["user", "memberships", org];
  const membership = useQuery({
    queryKey: key,
    queryFn: () => call(api.GET("/user/memberships/orgs/{org}", { params: { path: { org } } })),
    retry: false,
  });
  // The active membership replaces the pending one in the cache, so coming back shows it,
  // and the viewer's organization lists and the org's people read again.
  const accept = useMutation({
    mutationFn: () =>
      call(
        api.PATCH("/user/memberships/orgs/{org}", {
          params: { path: { org } },
          body: { state: "active" },
        }),
      ),
    onSuccess: (m) => {
      queryClient.setQueryData(key, m);
      void queryClient.invalidateQueries({ queryKey: ["user", "orgs"] });
      void queryClient.invalidateQueries({ queryKey: ["orgs", org] });
      void queryClient.invalidateQueries({ queryKey: ["users"] });
    },
  });

  if (signedOut(membership.error)) return <SignInFirst what={`answer ${org}'s invitation`} />;
  if (membership.data?.state === "active") {
    return (
      <AuthCard
        icon={CheckmarkCircle02Icon}
        title={`You are a member of ${org}`}
        subtitle="Its repositories and teams are now open to you."
      >
        <div className="flex flex-col gap-2" data-testid="invitation-accepted">
          <Button render={<Link to="/orgs/$org" params={{ org }} />}>Go to {org}</Button>
        </div>
      </AuthCard>
    );
  }
  if (membership.isError) {
    const e = membership.error;
    const none = e instanceof ApiError && e.status === 404;
    return (
      <AuthCard
        icon={Alert02Icon}
        title={none ? "No invitation for you here" : "Could not open the invitation"}
        subtitle={
          none
            ? "It may have lapsed after 7 days, been cancelled, or gone to an address you have not confirmed yet."
            : e?.message
        }
      >
        <div className="flex flex-col gap-2" data-testid="invitation-missing">
          {none ? (
            <Button render={<Link to="/settings/emails" />}>Confirm an email address</Button>
          ) : (
            <Button onClick={() => void membership.refetch()}>Try again</Button>
          )}
        </div>
      </AuthCard>
    );
  }
  if (!membership.data) {
    return (
      <AuthCard icon={UserGroupIcon} title="Opening the invitation…">
        <p className="text-muted-foreground text-sm">One moment.</p>
      </AuthCard>
    );
  }
  const role = membership.data.role === "admin" ? "an owner" : "a member";
  return (
    <AuthCard
      icon={UserAdd01Icon}
      title={`Join ${org}`}
      subtitle={
        <>
          You are invited to join <span className="text-foreground font-medium">{org}</span> as{" "}
          {role}.
        </>
      }
    >
      <div className="flex flex-col gap-2" data-testid="invitation-pending">
        {accept.isError && (
          <p
            className="text-destructive text-sm"
            role="alert"
            data-testid="invitation-accept-error"
          >
            Could not join {org}
            {accept.error.message ? `: ${accept.error.message}` : "."} Try again.
          </p>
        )}
        <Button disabled={accept.isPending} onClick={() => accept.mutate()}>
          {accept.isPending ? "Joining…" : `Join ${org}`}
        </Button>
        <Button variant="ghost" render={<Link to="/" />}>
          Not now
        </Button>
      </div>
    </AuthCard>
  );
}
