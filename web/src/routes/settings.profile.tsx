import { createFileRoute, Link } from "@tanstack/react-router";
import { useMutation, useQueryClient, useSuspenseQuery } from "@tanstack/react-query";
import { useForm } from "@tanstack/react-form";
import { toast } from "sonner";
import { api, type Schemas } from "@/api/client";
import { userQuery } from "@/areas/core/queries";
import {
  applyServerErrors,
  failed,
  FieldErrors,
  formRules,
  SubmitButton,
  TextField,
} from "@/areas/account/kit";
import { call, emailsQuery } from "@/areas/account/queries";
import { PageHeader } from "@/components/panel";
import { Region } from "@/components/region";
import { Field, FieldLabel } from "@/components/ui/field";
import { NativeSelect, NativeSelectOption } from "@/components/ui/native-select";

export const Route = createFileRoute("/settings/profile")({
  loader: ({ context: { queryClient } }) => {
    void queryClient.prefetchQuery(userQuery());
    void queryClient.prefetchQuery(emailsQuery());
  },
  component: ProfilePage,
});

function ProfilePage() {
  return (
    <div className="flex flex-col gap-6">
      <PageHeader
        title="Public profile"
        description="What other people see on your profile and next to your work."
      />
      <Region name="profile" rows={8}>
        <ProfileForm />
      </Region>
    </div>
  );
}

type User = Schemas["private-user"];

const FIELDS = {
  name: "name",
  email: "email",
  bio: "bio",
  blog: "blog",
  company: "company",
  location: "location",
  twitter_username: "twitter_username",
};

function ProfileForm() {
  const queryClient = useQueryClient();
  const { data: user } = useSuspenseQuery(userQuery());
  const { data: emails } = useSuspenseQuery(emailsQuery());
  const verified = emails.filter((e) => e.verified);

  const save = useMutation({
    mutationFn: (body: Partial<Record<keyof typeof FIELDS, string>>) =>
      call(api.PATCH("/user", { body })),
    onSuccess: (updated) => {
      queryClient.setQueryData<User>(userQuery().queryKey, updated);
      // The public email is each address's visibility on the Emails page.
      void queryClient.invalidateQueries({ queryKey: emailsQuery().queryKey });
      toast.success("Profile updated");
    },
  });

  const form = useForm({
    ...formRules,
    defaultValues: {
      name: user.name ?? "",
      email: user.email ?? "",
      bio: user.bio ?? "",
      blog: user.blog ?? "",
      company: user.company ?? "",
      location: user.location ?? "",
      twitter_username: user.twitter_username ?? "",
    },
    onSubmit: async ({ value, formApi }) => {
      // Optimistic: the avatar menu and every other reader of the viewer see the change at once.
      const key = userQuery().queryKey;
      const previous = queryClient.getQueryData<User>(key);
      if (previous) {
        queryClient.setQueryData<User>(key, {
          ...previous,
          ...Object.fromEntries(Object.entries(value).map(([k, v]) => [k, v || null])),
        });
      }
      try {
        await save.mutateAsync(value);
        formApi.reset(value);
      } catch (error) {
        if (previous) queryClient.setQueryData(key, previous);
        applyServerErrors(form, error, FIELDS);
        failed("Saving the profile", error);
      }
    },
  });

  return (
    <form
      noValidate
      className="flex max-w-xl flex-col gap-4"
      onSubmit={(e) => {
        e.preventDefault();
        void form.handleSubmit();
      }}
      data-testid="profile-form"
    >
      <form.Field
        name="name"
        validators={{
          onChange: ({ value }) =>
            value.length > 255 ? "Name is too long (maximum is 255 characters)" : undefined,
        }}
      >
        {(field) => (
          <TextField
            field={field}
            label="Name"
            description="Your name may appear around Graftyard where you contribute or are mentioned."
            autoComplete="name"
          />
        )}
      </form.Field>
      <form.Field name="email">
        {(field) => (
          <Field data-invalid={field.state.meta.errors.length > 0 || undefined}>
            <FieldLabel htmlFor="f-email">Public email</FieldLabel>
            <NativeSelect
              id="f-email"
              className="w-full max-w-sm"
              value={field.state.value}
              onChange={(e) => {
                if (field.state.meta.errorMap.onServer) field.setErrorMap({ onServer: undefined });
                field.handleChange(e.target.value);
              }}
            >
              <NativeSelectOption value="">Don't show my email address</NativeSelectOption>
              {verified.map((e) => (
                <NativeSelectOption key={e.email} value={e.email}>
                  {e.email}
                </NativeSelectOption>
              ))}
            </NativeSelect>
            <p className="text-muted-foreground text-xs">
              Only verified addresses appear here. Manage them on the{" "}
              <Link to="/settings/emails" className="text-primary hover:underline">
                Emails
              </Link>{" "}
              page.
            </p>
            <FieldErrors field={field} />
          </Field>
        )}
      </form.Field>
      <form.Field
        name="bio"
        validators={{
          onChange: ({ value }) =>
            value.length > 160 ? "Bio is too long (maximum is 160 characters)" : undefined,
        }}
      >
        {(field) => (
          <div className="flex flex-col gap-1">
            <TextField
              field={field}
              label="Bio"
              multiline
              placeholder="Tell us a little bit about yourself"
            />
            <span
              className="text-muted-foreground self-end text-xs tabular-nums"
              data-testid="bio-count"
            >
              {field.state.value.length}/160
            </span>
          </div>
        )}
      </form.Field>
      <form.Field
        name="blog"
        validators={{
          onSubmit: ({ value }) =>
            value && !/^https?:\/\//.test(value)
              ? "URL must start with http:// or https://"
              : undefined,
        }}
      >
        {(field) => (
          <TextField field={field} label="URL" type="url" placeholder="https://example.com" />
        )}
      </form.Field>
      <div className="grid gap-4 sm:grid-cols-2">
        <form.Field name="company">
          {(field) => (
            <TextField
              field={field}
              label="Company"
              description="Mention an organization with @name."
            />
          )}
        </form.Field>
        <form.Field name="location">
          {(field) => <TextField field={field} label="Location" />}
        </form.Field>
      </div>
      <form.Field name="twitter_username">
        {(field) => <TextField field={field} label="X (Twitter) username" placeholder="handle" />}
      </form.Field>
      <form.Subscribe selector={(s) => [s.isSubmitting, s.isDirty] as const}>
        {([submitting, dirty]) => (
          <div className="flex items-center gap-3">
            <SubmitButton pending={submitting} disabled={submitting || !dirty}>
              Update profile
            </SubmitButton>
            {!dirty && <span className="text-muted-foreground text-xs">No unsaved changes</span>}
          </div>
        )}
      </form.Subscribe>
    </form>
  );
}
