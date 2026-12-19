# Commercial and legal drafts

> **DRAFT for Ben's review, not legal advice.** These are first drafts for `build/BUILD-PLAN.md`, M8-WP10, written
> from the design and the code at main `ca4eace4`. Ben owns them, and counsel must review each one before it is
> signed or published. LR-10 passes only once each one is published and linked from the site.

| Draft | What it covers |
| --- | --- |
| [Terms of service](terms-of-service.md) | The agreement for managed, BYOC, self-hosted, and evaluation installs |
| [Privacy policy](privacy-policy.md) | What an install stores about people, for how long, and who receives it |
| [Data processing agreement](dpa.md) | A skeleton for managed mode, with the subprocessor list |
| [Service level agreement](sla.md) | Availability targets from `design/DESIGN.md`'s SLOs, exclusions, credits, and support times |
| [Pricing options](pricing.md) | The cost floor from `scripts/cost.py` and pricing options; no committed prices (`FRAME.md`, "Out of scope") |

## What the drafts found in the product

Writing the privacy policy against the code found three gaps. Each one needs a ruling before the policy can promise
the usual things:

- **F406: no erasure.** Deleting an account only suspends it for 90 days. Nothing erases its data: email addresses,
  two-factor seeds and its security log stay on the members, in the vault and on any lifeboat. A repository purge is
  manual, and the vault keeps the purged repository's change entries.
- **F404: account logs are not cut at 30 days.** Only repository chains archive by age, so the security log's
  "about 30 days" is really whatever the account's last 2,000 log entries hold. SHARED's Residency section also still says sign-ins are kept
  with IP addresses, which no code does.
- **F405: Actions logs never expire,** and a repository's delete leaves them behind. Only artifacts have the 90-day
  rule.

## Questions for Ben

**Entity and contact**

1. The contracting entity's legal name, form, and registered address.
2. Governing law and courts.
3. Contact addresses for legal notices, privacy (and whether a data protection officer or EU/UK representative is
   needed), security disclosure, and support. `docs/support-policy.md` uses `support@graftyard.com` as a placeholder.

**What is sold**

4. Which modes are sold at launch: managed, BYOC, self-hosted, and whether evaluation is free, time-limited, or not
   offered.
5. Pricing basis and numbers ([pricing options](pricing.md)), billing period, currency, taxes, and late payment.
6. Whether Graftyard-run agents are offered with Graftyard's own model keys, and if so which model provider (it
   becomes a subprocessor).
7. Whether EU-only (residency) placement is offered at launch.

**Money back and liability**

8. Refund terms on cancellation.
9. Service credits: the tiers, the claim window, the cap, and whether credits are the only remedy ([SLA](sla.md)).
10. Whether the SLA commits to the design's targets (99.99% reads, 99.95% writes, 99.9% web) or to lower ones, and
    whether a Cloudflare-wide outage is excluded. Cloudflare gives no SLA for Durable Objects, where writes commit.
11. The liability cap and its exclusions.
12. Term, renewal, notice, and how long a managed customer's data stays exportable after the end.

**Data**

13. What an erasure request removes and when (F406), including the vault and lifeboats.
14. The security log's and account logs' retention (F404), and whether to add IP addresses as F399 proposes. The
    privacy policy then has to say so.
15. Actions log retention (F405).
16. Retention of the Basin audit tables, which have none set.
17. Breach notice period in the DPA, and audit rights.
