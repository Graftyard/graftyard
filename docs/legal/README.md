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

Writing the privacy policy against the code found three gaps, now closed. Actions logs (F405) expire at 90 days and go
with their repository, and account logs (F404) leave the live log after 30 days. Erasure (F406) is built: a deleted
account is purged 14 days after a self-service delete or 90 after a site admin's (at once with `"early": true`), the
vault erases it 35 days after that unless its purge brake holds, lifeboats drop it, and deleted repositories purge
themselves. None of it is hosted yet.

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

13. Settled (F406): the policy now states "erased within about 50 days of a self-service delete request; about 125
    days after an admin delete unless expedited, unless a purge brake is holding it". Confirm the wording.
14. Whether 30 days of security log is enough (F404 built it; GHES keeps 90), and whether to add IP addresses as F399
    proposes. The privacy policy then has to say so.
15. Retention of the Basin audit tables, which have none set.
16. Breach notice period in the DPA, and audit rights.
