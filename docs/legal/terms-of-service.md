# Terms of service

> **DRAFT for Ben's review.** This is a first draft written from the design and the code, not legal advice. Counsel
> must review it before anyone signs it or publishes it. Bracketed text, such as **[Entity]**, is a decision for
> Ben; [README](README.md) lists every open question. Where a section states a fact about the product, it cites the
> design or the code that makes it true.

## 1. Who these terms are between

These terms are between **[Entity, legal name and form]**, of **[registered address]** ("Graftyard", "we"), and the
organization that accepts them ("Customer", "you"). They cover Graftyard's software and services in each of the
deployment modes below. An order form or signed agreement that names these terms is part of them, and it wins where
the two disagree.

## 2. The service, by deployment mode

Graftyard is a git hosting product that presents the GitHub Enterprise Server 3.22 API and git protocols. One signed
release runs in all three modes (`design/DESIGN.md`, "Deployment modes"):

| Mode | Who runs it | Whose Cloudflare account holds your data |
| --- | --- | --- |
| **Managed** | Graftyard | Graftyard's accounts (a front account and one account per cell) |
| **BYOC** | You, with releases Graftyard signs | Your accounts: install, vault and runner |
| **Self-hosted** | You alone; Graftyard holds no key on the install | Your accounts |

- **Managed.** We provide the service. The [service level agreement](sla.md) applies.
- **BYOC and self-hosted.** We license the software to you, and provide signed releases, security fixes and support
  as the [version and support policy](../support-policy.md) describes. You run the install in your own Cloudflare
  account, and you are responsible for that account, its plan and its bills. No request path of a BYOC or self-hosted
  install calls Graftyard: we hold no Workers permission on your account, and we deliver releases as signed bundles
  (`design/DESIGN.md`, "Deployment modes", release control). In BYOC you can remove our signing key at any time
  (`docs/admin-guide.md`, "Revocation runbook: removing the vendor"). Afterwards the install refuses every entry we
  sign.
- **Evaluation.** An evaluation install (the `Solo` placement, or workerd under the evaluation flag) has no
  availability target and no region-loss guarantee (`design/DESIGN.md`, "Downtime", SLOs). It is not for production
  data. **[Decision for Ben: free, time-limited, or not offered.]**

## 3. Your account and your users

- You are responsible for everyone you let use the service under your account, including people who sign in through
  your identity provider (SAML, OIDC or LDAP) and agents acting with tokens you issue.
- Keep credentials secret. Graftyard stores only a hash of each personal access token or OAuth token, never the token
  itself (`design/SHARED.md`, "Identity and tokens", stored tokens), so we cannot recover a lost token. Revoke it and make another.
- A revoked token stops working for writes at once and for reads within 10 seconds (`design/SHARED.md`, "Known
  deviations from GitHub", token revocation).

## 4. Your content

- **You own your content:** the repositories, issues, pull requests, comments, Actions logs and artifacts, packages,
  and everything else you or your users put into the service.
- You give us only the rights we need to host, copy, transmit and display it in order to run the service for you,
  including the copies the design keeps for durability and recovery: three sites, the vault, and a lifeboat if you
  run one (`design/DESIGN.md`, "Downtime", RPO and RTO).
- You are responsible for having the right to put your content into the service.
- The [privacy policy](privacy-policy.md) says what personal data the product stores and for how long. The [data
  processing agreement](dpa.md) governs our processing of personal data in your content.

## 5. Acceptable use

You will not use the service to:

- break the law, or infringe anyone's rights;
- distribute malware, or host content meant to attack other systems;
- try to get around the service's limits: push caps, rate limits, or agent admission limits. Limits are named in
  refusals and in `docs/runbook-413.md`;
- probe, scan or test the security of a managed install without our written permission **[decision for Ben: a
  security disclosure address and safe-harbor text]**;
- resell the managed service without our agreement.

We may suspend access that breaks this section and puts the service or other customers at risk. We will tell you
promptly and restore access once the risk ends.

## 6. Fees

The fees are in your order form. **[Decision for Ben: pricing basis, billing period, currency, taxes, late payment,
and refunds.]** [Pricing options](pricing.md) sets out the options and the cost floor. It is not a price list.

## 7. Service levels and support

- **Managed:** the [service level agreement](sla.md), including its service credits.
- **All modes:** support as the [version and support policy](../support-policy.md) describes. Critical issues get a
  first response within 4 business hours, and everything else within 2 business days (`FRAME.md`, "Operator
  decision, 2026-12-18, the version and support policy").

## 8. Releases and changes

- Supported releases and the support window for each mode are in the [version and support
  policy](../support-policy.md).
- We will not change any GitHub Enterprise Server 3.22 API response for a client that does not opt in to a Graftyard
  feature. This is a design invariant (`AGENTS.md`, "Invariants never to break").
- We may change the service in other ways. We announce changes that remove a feature or break a documented interface
  in the release notes (`docs/release-notes.md`), as the support policy describes.

## 9. Confidentiality and security

- Each party keeps the other's confidential information confidential, and uses it only under these terms.
- In managed mode we protect your content with the measures in the [DPA](dpa.md), annex 2. **[Counsel: whether to
  attach a security annex.]**

## 10. Ending the agreement, and getting your data out

- **[Decision for Ben: term, renewal, and notice period.]** Either party may end the agreement for the other's
  material breach left unfixed for **[30]** days after notice.
- **Your data on exit.** Your repositories are plain git: you can clone or fetch every repository at any time. In BYOC
  and self-hosted, every copy, including the vault, stays in your own Cloudflare accounts. In managed, we keep your
  content available for export for **[N]** days after the agreement ends, then delete it. Some copies have their own
  retention (`design/SHARED.md`, "Repository repair, tombstones, and retention"):
  - a deleted repository or organization is kept 90 days, then purged;
  - the live log keeps 30 days of chain entries;
  - each member's Durable Object point-in-time recovery keeps 30 days.

  The [privacy policy](privacy-policy.md) lists the rest. **[Counsel: whether "delete" must include those copies, and
  how long backups may outlive termination.]**

## 11. Warranties and disclaimers

**[Counsel to draft.]** Notes for counsel:

- The design's targets and measurements are engineering statements, not warranties. Only the SLA's credits attach to
  availability.
- A Cloudflare-wide outage stops every managed install, and the design says so (`design/DESIGN.md`, "Tradeoffs
  accepted"). Cloudflare publishes no SLA for Durable Objects, where writes commit (`research/cloudflare-uptime.md`,
  finding 29).
- The GHES import (`graftyard import ghes`) has not been run on a real `ghe-migrator` archive yet
  (`docs/ghes-migration.md`; `decisions/OPEN-QUESTIONS.md`, F253). Any warranty covering migration should say so.

## 12. Limitation of liability

**[Counsel to draft.]** **[Decision for Ben: the cap, for example the fees paid in the 12 months before the claim, and
the exclusions.]**

## 13. Indemnities

**[Counsel to draft.]**

## 14. General

- **Governing law and courts:** **[jurisdiction]**.
- **Notices:** to **[legal contact address]** for Graftyard, and to the address on your order form for you.
- **Assignment, force majeure, entire agreement, severability:** **[counsel's standard text]**.
- **Changes to these terms:** we give **[30]** days' notice of a change that materially reduces your rights, and you
  may end the agreement before it takes effect.
