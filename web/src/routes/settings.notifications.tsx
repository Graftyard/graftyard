import { createFileRoute } from "@tanstack/react-router";
import { useMutation, useQueryClient, useSuspenseQuery } from "@tanstack/react-query";
import { toast } from "sonner";
import { failed, Section } from "@/areas/account/kit";
import { call, deliveryQuery } from "@/areas/account/queries";
import { ui, type Delivery } from "@/areas/account/ui-api";
import { PageHeader } from "@/components/panel";
import { Region } from "@/components/region";
import { RadioGroup, RadioGroupItem } from "@/components/ui/radio-group";

export const Route = createFileRoute("/settings/notifications")({
  loader: ({ context: { queryClient } }) => {
    void queryClient.prefetchQuery(deliveryQuery());
  },
  component: NotificationsPage,
});

function NotificationsPage() {
  return (
    <div className="flex flex-col gap-6">
      <PageHeader
        title="Notifications"
        description="Where and when Graftyard tells you about activity."
      />
      <Region name="delivery" rows={3}>
        <DeliveryChoice />
      </Region>
    </div>
  );
}

const DELIVERY: { value: Delivery; title: string; hint: string }[] = [
  { value: "Web", title: "On Graftyard", hint: "Notifications wait in your inbox." },
  { value: "Email", title: "Email", hint: "Each notification is mailed to you." },
  { value: "Both", title: "Both", hint: "Your inbox and your email." },
];

// M7-WP9: where notifications go. Email goes to the first verified address, and a reply to
// a notification email becomes a comment.
function DeliveryChoice() {
  const queryClient = useQueryClient();
  const { data } = useSuspenseQuery(deliveryQuery());
  const save = useMutation({
    mutationFn: (delivery: Delivery) => call(ui.PUT("/settings/delivery", { body: { delivery } })),
    onMutate: async (delivery) => {
      const key = deliveryQuery().queryKey;
      await queryClient.cancelQueries({ queryKey: key });
      const before = queryClient.getQueryData(key);
      queryClient.setQueryData(key, { ...data, delivery });
      return { before };
    },
    onError: (e, _, ctx) => {
      queryClient.setQueryData(deliveryQuery().queryKey, ctx?.before);
      failed("Saving where notifications go", e);
    },
    onSuccess: (s) => {
      queryClient.setQueryData(deliveryQuery().queryKey, s);
      toast.success("Delivery saved");
    },
  });
  const to = data.verified[0];
  return (
    <div className="max-w-2xl">
      <Section
        title="Delivery"
        description={
          to ? (
            <>
              Email goes to <span className="text-foreground font-medium">{to}</span>. Reply to a
              notification email to comment on its thread.
            </>
          ) : (
            "Verify an email address to get notifications by email."
          )
        }
      >
        <RadioGroup
          value={data.delivery}
          onValueChange={(v) => save.mutate(v as Delivery)}
          className="flex flex-col gap-0 rounded-sm border sm:flex-row"
          data-testid="delivery"
        >
          {DELIVERY.map((d) => (
            <label
              key={d.value}
              className="has-data-checked:bg-muted/50 flex flex-1 cursor-pointer items-start gap-3 border-b p-3 last:border-b-0 sm:border-r sm:border-b-0 sm:last:border-r-0"
            >
              <RadioGroupItem
                value={d.value}
                disabled={!to && d.value !== "Web"}
                className="mt-0.5"
              />
              <span>
                <span className="block text-sm font-medium">{d.title}</span>
                <span className="text-muted-foreground block text-xs">{d.hint}</span>
              </span>
            </label>
          ))}
        </RadioGroup>
      </Section>
    </div>
  );
}
