import { useState } from "react";
import { createFileRoute, Link, useNavigate } from "@tanstack/react-router";
import { useQueryClient, useSuspenseQuery } from "@tanstack/react-query";
import { useForm } from "@tanstack/react-form";
import { toast } from "sonner";
import { HugeiconsIcon } from "@hugeicons/react";
import {
  ArrowLeft02Icon,
  Copy01Icon,
  Key01Icon,
  ShieldUserIcon,
  UserBlock01Icon,
  UserCheck01Icon,
  UserSwitchIcon,
} from "@hugeicons/core-free-icons";
import { api } from "@/api/client";
import { adminAccountQuery, staffUserQuery, staffUsersQuery } from "@/areas/admin/queries";
import type { StaffUser } from "@/areas/admin/stafftools-api";
import { DeleteAccount, DeletedBanner } from "@/areas/admin/undelete";
import { send, showFieldErrors, StateBadge, TextField, useWrite, when } from "@/areas/admin/ui";
import { userQuery } from "@/areas/core/queries";
import { UserAvatar } from "@/components/github";
import { Panel } from "@/components/panel";
import { Region } from "@/components/region";
import { Alert, AlertDescription, AlertTitle } from "@/components/reui/alert";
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
import { Field, FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Skeleton } from "@/components/ui/skeleton";

export const Route = createFileRoute("/stafftools/users/$username")({
  loader: ({ context: { queryClient }, params }) => {
    void queryClient.prefetchQuery(staffUserQuery(params.username));
    void queryClient.prefetchQuery(adminAccountQuery(params.username));
  },
  component: UserPage,
});

function UserPage() {
  const { username } = Route.useParams();
  return (
    <div className="flex flex-col gap-4">
      <Link
        to="/stafftools/users"
        className="text-muted-foreground flex items-center gap-1 text-sm hover:underline"
      >
        <HugeiconsIcon icon={ArrowLeft02Icon} strokeWidth={2} className="size-4" />
        Users
      </Link>
      <Region name="user" rows={3} fallback={<Skeleton className="h-24" />}>
        <UserRegions key={username} username={username} />
      </Region>
    </div>
  );
}

// The user record is the region every section reads; sections with their own reads are
// their own regions.
function UserRegions({ username }: { username: string }) {
  const { data: u } = useSuspenseQuery(staffUserQuery(username));
  return (
    <>
      <Header u={u} />
      <Region name="account" rows={1} fallback={null}>
        <DeletedBanner login={u.login} />
      </Region>
      <div className="grid items-start gap-4 lg:grid-cols-2">
        <div className="flex flex-col gap-4">
          <SiteAdmin u={u} />
          <Suspension u={u} />
        </div>
        <div className="flex flex-col gap-4">
          <Impersonation u={u} />
          <Rename u={u} />
        </div>
      </div>
      <Region name="danger zone" rows={1} fallback={null}>
        <DeleteAccount login={u.login} />
      </Region>
    </>
  );
}

const userKey = (login: string) => staffUserQuery(login).queryKey;

// Writes that change the user record show their result at once and roll back on failure.
function useUserPatch(u: StaffUser) {
  const queryClient = useQueryClient();
  return {
    apply(patch: Partial<StaffUser>) {
      const key = userKey(u.login);
      const before = queryClient.getQueryData(key);
      queryClient.setQueryData(key, { ...u, ...patch });
      return () => queryClient.setQueryData(key, before);
    },
  };
}

function Header({ u }: { u: StaffUser }) {
  return (
    <div className="flex flex-wrap items-center gap-3">
      <UserAvatar user={u} size="default" />
      <div className="min-w-0">
        <h1 className="flex items-center gap-2 text-xl font-semibold" data-testid="user-login">
          {u.login}
          {u.site_admin && (
            <StateBadge tone="info-light">
              <HugeiconsIcon icon={ShieldUserIcon} strokeWidth={2} />
              site admin
            </StateBadge>
          )}
          {u.suspended_at && <StateBadge tone="destructive-light">suspended</StateBadge>}
          {u.deleted && <StateBadge tone="destructive-light">deleted</StateBadge>}
        </h1>
        <p className="text-muted-foreground text-sm">
          {u.name ?? "No name"} · {u.email ?? "no email"} · joined{" "}
          {u.created_at ? when(u.created_at) : "date unknown"} · 2FA {u.two_factor ? "on" : "off"}
        </p>
      </div>
    </div>
  );
}

function SiteAdmin({ u }: { u: StaffUser }) {
  const { apply } = useUserPatch(u);
  const { data: me } = useSuspenseQuery(userQuery());
  const self = me.login === u.login;
  const toggle = useWrite({
    run: async (promote: boolean) => {
      const undo = apply({ site_admin: promote });
      try {
        const path = { params: { path: { username: u.login } } };
        return await send(
          promote
            ? api.PUT("/users/{username}/site_admin", path)
            : api.DELETE("/users/{username}/site_admin", path),
        );
      } catch (e) {
        undo();
        throw e;
      }
    },
    invalidate: [userKey(u.login), staffUsersQuery().queryKey],
    failure: (promote) =>
      promote ? `Could not promote ${u.login}` : `Could not demote ${u.login}`,
    success: (_, promote) =>
      promote
        ? `${u.login} is now a site administrator`
        : `${u.login} is no longer a site administrator`,
  });
  return (
    <Panel title="Site administrator">
      <p className="text-sm">
        {u.site_admin
          ? "This user can open this console, see every repository, and bypass org and repository permissions. Every bypass is audited."
          : "This user has no site administration rights."}
      </p>
      <div className="mt-3 flex items-center gap-2">
        {u.site_admin ? (
          <Button
            size="sm"
            variant="outline"
            disabled={toggle.isPending || self}
            onClick={() => toggle.mutate(false)}
          >
            Demote to user
          </Button>
        ) : (
          <Button
            size="sm"
            disabled={toggle.isPending || !!u.suspended_at || !!u.deleted}
            onClick={() => toggle.mutate(true)}
          >
            <HugeiconsIcon icon={ShieldUserIcon} strokeWidth={2} data-icon="inline-start" />
            Promote to site admin
          </Button>
        )}
        {self && <span className="text-muted-foreground text-xs">You cannot demote yourself.</span>}
        {u.deleted && !u.site_admin ? (
          <span className="text-muted-foreground text-xs">Undelete first.</span>
        ) : (
          u.suspended_at &&
          !u.site_admin && <span className="text-muted-foreground text-xs">Unsuspend first.</span>
        )}
      </div>
    </Panel>
  );
}

function Suspension({ u }: { u: StaffUser }) {
  const { apply } = useUserPatch(u);
  const [reason, setReason] = useState("");
  const [confirming, setConfirming] = useState(false);
  const write = useWrite({
    run: async (suspend: boolean) => {
      const undo = apply(
        suspend
          ? { suspended_at: new Date().toISOString(), suspension_reason: reason.trim() || null }
          : { suspended_at: null, suspension_reason: null },
      );
      try {
        const path = { username: u.login };
        return await send(
          suspend
            ? api.PUT("/users/{username}/suspended", {
                params: { path },
                body: reason.trim() ? { reason: reason.trim() } : {},
              })
            : api.DELETE("/users/{username}/suspended", { params: { path }, body: {} }),
        );
      } catch (e) {
        undo();
        throw e;
      }
    },
    invalidate: [userKey(u.login), staffUsersQuery().queryKey],
    failure: (suspend) =>
      suspend ? `Could not suspend ${u.login}` : `Could not unsuspend ${u.login}`,
    success: (_, suspend) => (suspend ? `${u.login} is suspended` : `${u.login} is unsuspended`),
    onSuccess: () => {
      setReason("");
      setConfirming(false);
    },
  });
  return (
    <Panel title="Suspension">
      {u.suspended_at ? (
        <>
          <Alert variant="destructive">
            <HugeiconsIcon icon={UserBlock01Icon} strokeWidth={2} />
            <AlertTitle>Suspended {when(u.suspended_at)}</AlertTitle>
            <AlertDescription data-testid="suspension-reason">
              {u.suspension_reason ?? "No reason was given."}
            </AlertDescription>
          </Alert>
          <Button
            size="sm"
            className="mt-3"
            disabled={write.isPending}
            onClick={() => write.mutate(false)}
          >
            <HugeiconsIcon icon={UserCheck01Icon} strokeWidth={2} data-icon="inline-start" />
            Unsuspend
          </Button>
        </>
      ) : (
        <div className="flex flex-col gap-2">
          <p className="text-sm">
            A suspended user cannot sign in, push, or use tokens, and frees their license seat.
          </p>
          <Input
            aria-label="Suspension reason"
            placeholder="Reason, shown in the audit log"
            className="rounded-sm"
            value={reason}
            maxLength={200}
            onChange={(e) => setReason(e.target.value)}
          />
          <div className="flex items-center gap-2">
            <Button
              size="sm"
              variant="destructive"
              disabled={write.isPending || u.site_admin || !!u.deleted}
              onClick={() => setConfirming(true)}
            >
              <HugeiconsIcon icon={UserBlock01Icon} strokeWidth={2} data-icon="inline-start" />
              Suspend
            </Button>
            {u.deleted ? (
              <span className="text-muted-foreground text-xs">
                A deleted account is already refused sign-in.
              </span>
            ) : (
              u.site_admin && (
                <span className="text-muted-foreground text-xs">
                  Demote a site admin before suspending.
                </span>
              )
            )}
          </div>
        </div>
      )}
      <AlertDialog open={confirming} onOpenChange={setConfirming}>
        <AlertDialogContent className="rounded-sm">
          <AlertDialogHeader>
            <AlertDialogTitle>Suspend {u.login}?</AlertDialogTitle>
            <AlertDialogDescription>
              They are signed out at once and cannot sign in, push, or use tokens until a site admin
              unsuspends them.
              {reason.trim() ? ` Reason: ${reason.trim()}` : " No reason is given."}
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel size="sm">Cancel</AlertDialogCancel>
            <Button
              size="sm"
              variant="destructive"
              disabled={write.isPending}
              onClick={() => write.mutate(true)}
            >
              Suspend
            </Button>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </Panel>
  );
}

function Rename({ u }: { u: StaffUser }) {
  const queryClient = useQueryClient();
  const goto = useNavigate();
  const rename = useWrite({
    run: (login: string) =>
      send(
        api.PATCH("/admin/users/{username}", {
          params: { path: { username: u.login } },
          body: { login },
        }),
      ),
    invalidate: [staffUsersQuery().queryKey],
    failure: `Could not rename ${u.login}`,
    success: (r) => r.message ?? "Rename queued",
    onSuccess: (_, login) => {
      queryClient.removeQueries({ queryKey: userKey(u.login) });
      void goto({ to: "/stafftools/users/$username", params: { username: login }, replace: true });
    },
    onError: (e) => showFieldErrors(e, form, { login: "login" }),
  });
  const form = useForm({
    defaultValues: { login: u.login },
    onSubmit: ({ value }) => rename.mutateAsync(value.login.trim()).catch(() => {}),
  });
  return (
    <Panel title="Rename">
      <form
        className="flex flex-col gap-3"
        onSubmit={(e) => {
          e.preventDefault();
          void form.handleSubmit();
        }}
      >
        <form.Field
          name="login"
          validators={{
            onSubmit: ({ value }) =>
              value.trim() === u.login
                ? "Choose a different login."
                : !/^[a-z\d](?:[a-z\d]|-(?=[a-z\d])){0,38}$/i.test(value.trim())
                  ? "Use letters, digits, and single hyphens."
                  : undefined,
          }}
        >
          {(field) => (
            <TextField
              field={field}
              label="New login"
              description="Old URLs redirect. Git remotes with the old login keep working until someone takes the name."
            />
          )}
        </form.Field>
        <div>
          <form.Subscribe selector={(s) => s.isSubmitting}>
            {(busy) => (
              <Button size="sm" variant="outline" type="submit" disabled={busy}>
                Rename user
              </Button>
            )}
          </form.Subscribe>
        </div>
      </form>
    </Panel>
  );
}

const SCOPES = ["repo", "read:org", "user", "workflow", "admin:repo_hook", "gist"];

function Impersonation({ u }: { u: StaffUser }) {
  const [scopes, setScopes] = useState<string[]>(["repo"]);
  const [shown, setShown] = useState<string>();
  const create = useWrite({
    run: () =>
      send(
        api.POST("/admin/users/{username}/authorizations", {
          params: { path: { username: u.login } },
          body: { scopes },
        }),
      ),
    invalidate: [],
    failure: `Could not create an impersonation token for ${u.login}`,
    onSuccess: (auth) => {
      if (auth.token) {
        setShown(auth.token);
        toast.success(`Impersonation token created for ${u.login}`);
      } else {
        toast.info(
          "The existing token already has these scopes. GHES shows a token only when it is created.",
        );
      }
    },
  });
  const revoke = useWrite({
    run: () =>
      send(
        api.DELETE("/admin/users/{username}/authorizations", {
          params: { path: { username: u.login } },
        }),
      ),
    invalidate: [],
    failure: `Could not revoke the impersonation token for ${u.login}`,
    success: "Impersonation token revoked",
    onSuccess: () => setShown(undefined),
  });
  return (
    <Panel
      title={
        <span className="flex items-center gap-2">
          <HugeiconsIcon icon={UserSwitchIcon} strokeWidth={2} className="size-4" />
          Impersonation
        </span>
      }
    >
      <p className="text-sm">
        An impersonation token acts as {u.login}. Its use is audited under your name. Use it to
        reproduce what they see.
      </p>
      <fieldset className="mt-3 flex flex-wrap gap-x-4 gap-y-2" aria-label="Token scopes">
        {SCOPES.map((s) => (
          <Field key={s} orientation="horizontal" className="w-auto">
            <Checkbox
              id={`scope-${s}`}
              checked={scopes.includes(s)}
              onCheckedChange={(v) => setScopes((p) => (v ? [...p, s] : p.filter((x) => x !== s)))}
            />
            <FieldLabel htmlFor={`scope-${s}`} className="font-mono text-xs">
              {s}
            </FieldLabel>
          </Field>
        ))}
      </fieldset>
      {shown && (
        <Alert variant="success" className="mt-3">
          <HugeiconsIcon icon={Key01Icon} strokeWidth={2} />
          <AlertTitle>Copy the token now. It is not shown again.</AlertTitle>
          <AlertDescription>
            <span className="flex items-center gap-2">
              <code
                className="bg-muted rounded-sm px-1 py-0.5 text-xs break-all"
                data-testid="impersonation-token"
              >
                {shown}
              </code>
              <Button
                size="icon-xs"
                variant="ghost"
                aria-label="Copy token"
                onClick={() =>
                  void navigator.clipboard?.writeText(shown).then(() => toast.success("Copied"))
                }
              >
                <HugeiconsIcon icon={Copy01Icon} strokeWidth={2} />
              </Button>
            </span>
          </AlertDescription>
        </Alert>
      )}
      <div className="mt-3 flex items-center gap-2">
        <Button
          size="sm"
          disabled={create.isPending || scopes.length === 0 || !!u.suspended_at || !!u.deleted}
          onClick={() => create.mutate(undefined)}
        >
          Create impersonation token
        </Button>
        <Button
          size="sm"
          variant="destructive"
          disabled={revoke.isPending}
          onClick={() => revoke.mutate(undefined)}
        >
          Revoke
        </Button>
      </div>
      {u.deleted ? (
        <p className="text-muted-foreground mt-1 text-xs">A deleted user cannot be impersonated.</p>
      ) : u.suspended_at ? (
        <p className="text-muted-foreground mt-1 text-xs">
          A suspended user cannot be impersonated.
        </p>
      ) : (
        scopes.length === 0 && (
          <p className="text-destructive mt-1 text-xs">Pick at least one scope.</p>
        )
      )}
    </Panel>
  );
}
