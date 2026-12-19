# Data processing agreement (skeleton)

> **DRAFT for Ben's review.** This is a skeleton written from the design and the code, not legal advice. Counsel must
> review it and supply the clauses marked **[counsel]**, including any standard contractual clauses for transfers,
> before anyone signs it. Bracketed text is a decision for Ben; [README](README.md) lists every open question.

This agreement applies when Graftyard processes personal data on the Customer's behalf under the [terms of
service](terms-of-service.md). It forms part of those terms.

## 1. Roles, by deployment mode

| Mode | Where the data is | Graftyard's role |
| --- | --- | --- |
| Managed | Graftyard's Cloudflare accounts | **Processor** for the Customer's content and its users' personal data |
| BYOC | The Customer's Cloudflare accounts | **Not a processor in normal operation.** No request path calls Graftyard, and Graftyard holds no Workers permission on the Customer's accounts (`design/DESIGN.md`, "Deployment modes", release control). Graftyard becomes a processor only for what the Customer sends it, such as support cases |
| Self-hosted | The Customer's Cloudflare accounts | As BYOC, with no Graftyard key on the install at all |

**[Counsel: confirm the BYOC analysis.]** In BYOC, Graftyard signs releases that run with the Customer's data, but it
cannot read that data. Its signed bundles go into an install bucket, and the install's own `graft-ops` deploys them
with the Customer's deploy token (`design/DESIGN.md`, "Deployment modes"). The rest of this agreement is written for
managed mode, and for support data in every mode.

## 2. Subject matter, duration, nature and purpose

- **Subject matter:** hosting git repositories and their collaboration data (issues, pull requests, reviews, Actions
  runs, packages), and the accounts of the people who use them.
- **Duration:** the term of the agreement, plus the deletion period in section 8.
- **Nature and purpose:** storing, replicating, serving, and backing up that data so that the Customer's users can use
  the service. The [privacy policy](privacy-policy.md) describes each kind of data and how long it is kept.

## 3. Categories of data subjects and personal data

- **Data subjects:** the Customer's users, including employees and contractors, outside collaborators, and people
  named or quoted in the Customer's content.
- **Personal data:**
  - account data: login, name, email addresses, avatar, password hash, two-factor factors, and SSH and GPG public keys;
  - token hashes;
  - sessions, and the security log (no IP address, `decisions/DECISIONS.md`, "`security-log`");
  - the audit trail of actions;
  - content the Customer's users write, including git commits, which carry author names and email addresses;
  - Actions logs.
- **Special categories:** none intended. **[Counsel: the Customer's content may contain anything its users push.]**

## 4. Graftyard's obligations

**[counsel: standard Article 28(3) terms]**: processing only on documented instructions, confidentiality of personnel,
security (annex 2), subprocessors (section 5), assistance with data subject requests and with security and impact
assessments, deletion or return at the end (section 8), and audits (section 7).

## 5. Subprocessors

The Customer authorizes the subprocessors in annex 1. Graftyard gives **[30]** days' notice of a new subprocessor,
and the Customer may object on reasonable grounds **[counsel: what happens on objection]**.

## 6. Personal data breaches

Graftyard notifies the Customer without undue delay, and within **[48]** hours of becoming aware of a personal data
breach affecting the Customer's data. The notice says what is known, what is affected, and what to do, as the support
policy requires of every security notice (`docs/support-policy.md`, "Security fixes").

## 7. Audits

**[counsel]**: Graftyard makes available the information needed to show compliance. **[Decision for Ben: whether to
offer third-party reports, and on-site audits on what notice.]**

## 8. Deletion and return

At the end of the agreement, the Customer can export its repositories with git and the API at any time before
deletion. Graftyard then deletes the Customer's data within **[N]** days. Some copies are deleted on their own
schedule, and the deletion period must cover them (`design/SHARED.md`, "Repository repair, tombstones, and
retention"; `design/DESIGN.md`, "Downtime", RPO and RTO):

- the live log of each chain, 30 days;
- Durable Object point-in-time recovery, 30 days;
- deleted repositories and organizations, held 90 days, then purged;
- the vault, which holds the install-scoped export **[decision for Ben: vault retention after termination]**.

**[Counsel: whether the deletion period runs from the end of these windows.]**

## 9. International transfers

**[counsel]**

- Each managed install places its three sites in different regions: North America, Western Europe and Asia-Pacific
  by default (`design/DESIGN.md`, "Usage (caller's view)", `graftyard sites add --region`). Every acknowledged write is held in two
  regions.
- EU residency placements and the Data Localization Suite are design options for managed EU cells
  (`design/DESIGN.md`, "Stack").

**[Decision for Ben: whether EU-only placement is offered at launch.]**

## Annex 1. Subprocessors

| Subprocessor | What it does | Where | When it applies |
| --- | --- | --- | --- |
| Cloudflare, Inc. | Runs the whole service: Workers, Durable Objects, R2, Queues, Containers, Analytics Engine, Basin, and the zone (`design/DESIGN.md`, "Stack") | The install's regions, and Cloudflare's network for traffic | Always |
| Cloudflare, Inc., Email Sending and Email Routing | Sends account mail (sign-up, verification, password reset) and notifications, and receives reply-by-email (`workers/edge/src/mail.rs`; `design/DESIGN.md`, "Stack") | Cloudflare | Only on an install with email turned on (`--email`) |
| **[Model provider, by name]** | Runs the model for Graftyard-run agents. The router passes only the inference path, with the model key attached (`design/AGENT-LAYER.md`, the `Allowed::ModelInference` rule) | **[provider's regions]** | Only if Graftyard-run agents are turned on with Graftyard's own model keys; with the Customer's own keys, the provider is the Customer's (`design/AGENT-LAYER.md`, "Deployment modes", controller) |

Email Sending is a Cloudflare product, so the email feature adds no subprocessor beyond Cloudflare. It is listed
separately because it is beta (`research/cloudflare.md`, the products table) and applies only with `--email`.

The Customer's own identity provider (SAML, OIDC or LDAP), webhook receivers, self-hosted runners and container
registries are the Customer's choices, not Graftyard's subprocessors.

## Annex 2. Security measures

**[counsel to shape; facts from the design]**

- **Durability:** every acknowledged write sits on two sites in two regions. A separate vault account, which the
  install's own tokens cannot reach, holds a signed export (`design/DESIGN.md`, "Deployment modes", vault).
- **Credentials:** tokens are stored as hashes only (`design/SHARED.md`, "Identity and tokens"). Sessions last 14
  days (`workers/edge/src/ui.rs`, `SESSION_DAYS`). Two-factor authentication is available: TOTP, WebAuthn, and
  recovery codes.
- **Access:** permissions are checked on every write by the group that commits it (`design/DESIGN.md`, "Shape").
  Revoked tokens stop writes at once and reads within 10 s.
- **Releases:** every release is signed, and an install refuses unsigned entries. A BYOC customer can remove
  Graftyard's key (`docs/admin-guide.md`, "Revocation runbook: removing the vendor").
- **Threat model:** `design/threat-model.md`, reviewed internally for LR-3 (`FRAME.md`, "Operator decision,
  2026-12-18, LR-3 takes an internal threat-model review").
