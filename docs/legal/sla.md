# Service level agreement

> **DRAFT for Ben's review.** This is a first draft written from the design and the code, not legal advice. Counsel
> must review it before anyone signs it or publishes it. Bracketed text, such as **[credit %]**, is a decision for
> Ben; [README](README.md) lists every open question.

This agreement covers the managed service, where Graftyard runs the install. For BYOC and self-hosted installs, the
customer runs the install in its own Cloudflare account, so Graftyard does not promise availability. Those customers
get the response targets in [Support](#support) and the release support in the [version and support
policy](../support-policy.md).

## Service levels

Availability is measured over a calendar month of 43,200 minutes. A minute is **bad** for a journey when more than 5%
of that journey's requests fail. That is GitHub's own definition (`design/DESIGN.md`, "Downtime", SLOs). A month's
availability for a journey is the share of its minutes that were not bad.

| Journey | What counts | Monthly target | Bad minutes allowed |
| --- | --- | --- | --- |
| Reads | git fetch and clone, REST and GraphQL reads | 99.99% | 4.3 |
| Writes | git push, merges, and other writes | 99.95% | 21.6 |
| Web and Actions | web pages, Actions job start, and a webhook's first delivery attempt | 99.9% | 43.2 |

These are the design's targets (`design/DESIGN.md`, "Downtime", SLOs). The edge records one row per minute per journey,
and the operator reads the bad minutes with `graftyard slo query` (`docs/admin-guide.md`, "SLOs"). The customer gets
the same report for their install on request.

**[Decision for Ben: whether the contract commits to these targets or to lower ones.]** The design's own reasoning
favors committing lower:

- A provider-wide event like Cloudflare's 2025-11-18 outage (about 190 minutes) breaks every monthly target in its
  month. Graftyard cannot prevent that inside Cloudflare (`design/DESIGN.md`, "Downtime").
- The design's annual targets are 99.95% for reads and 99.9% for writes, which absorb one such event a year
  (`design/DESIGN.md`, "Downtime").
- Cloudflare publishes no SLA for Durable Objects, where every write commits, and only 99.9% for R2 and Queues
  (`research/cloudflare-uptime.md`, findings 27 to 29, and implication 10). A contractual write target above 99.9% is
  backed by no provider promise.

One option is to commit to 99.9% a month for every journey and publish the design targets as objectives, not
promises.

## What is excluded

A minute does not count against the targets when it is caused by:

- **The evaluation placement (`Solo`),** which has no availability target (`design/DESIGN.md`, "Downtime", SLOs).
- **A stale-read drill or stale-read mode** that the customer signed with its own key. In that mode writes answer 503
  by design (`design/DESIGN.md`, "Shape", `StaleMode`).
- **Maintenance announced at least [N] days ahead.** The design has no planned downtime: a site-script release rolls
  one site a day after a drain (`design/DESIGN.md`, "Install operations", Site day). This exclusion exists only for
  work the design does not cover.
- **Limits the customer chose or exceeded:** pushes over the plan's body limit (`docs/runbook-413.md`), the rate and
  push caps an org admin set, and an org's own agent admission limits.
- **The customer's own systems:** its identity provider, LDAP directory, network, git clients, self-hosted runners,
  and webhook receivers.
- **[Decision for Ben: whether a Cloudflare-wide outage is excluded.]** The design cannot prevent one (see above).
  Excluding it makes the targets something the design can meet. Including it makes the service carry Cloudflare's
  risk.

## Service credits

**[Decision for Ben.]** The table below is a starting point only. Its tiers copy Cloudflare's own Workers SLA, which
credits 10% below 99.99%, 25% below 99.9% and 50% below 95% (`research/cloudflare-uptime.md`, finding 27):

| Monthly availability of the worst journey, below its target | Credit, as a share of that month's fee |
| --- | --- |
| Below target, at or above [99.0%] | **[10%]** |
| Below [99.0%], at or above [95.0%] | **[25%]** |
| Below [95.0%] | **[50%]** |

- The customer claims a credit within **[30]** days of the month's end, naming the minutes.
- Credits are the customer's only remedy for missing a target. They are capped at **[the month's fee]** and paid
  against a future invoice, not as cash.

## Data durability

The managed service runs every production chain on a three-site quorum across North America, Europe and Asia-Pacific.
A write is acknowledged only after two sites in two regions hold it (`design/DESIGN.md`, "Downtime", RPO and RTO).

| Loss | Data lost | Time to recover |
| --- | --- | --- |
| One data center, region, or site release | None for acknowledged writes | About 11.5 s per request; 11.0 to 12.9 s measured |
| The install's Cloudflare account, through compromise or a destructive deploy | Up to the vault's lag, about 30 s typically [guess]. A new install's first 12 to 25 minutes have no vault copy | A restore from the vault |

The design states these figures (`design/DESIGN.md`, "Downtime", RPO and RTO per durability class). **[Decision for
Ben: whether the contract promises the RPO or only describes it.]**

The design does not cover Actions logs, artifacts and caches against a site's region loss. They are kept in one site's
bucket and are lost with it (same table). Webhook delivery history is also lost with its site; delivery resumes
from where it stopped.

## Support

| Severity | What counts | First response |
| --- | --- | --- |
| Critical | An outage, data loss, or a security issue | Within 4 business hours |
| Everything else | Questions, bugs, and requests | Within 2 business days |

These are the targets in the [version and support policy](../support-policy.md), "Getting support", which the
operator set on 2026-12-18 (`FRAME.md`, "Operator decision, 2026-12-18, the version and support policy").
**[Decision for Ben: business hours in which time zone; whether critical issues get a 24x7 response; the support
address.]**
