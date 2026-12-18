# Version and support policy

This is Graftyard's version and support policy for managed, BYOC, and self-hosted installs. The operator set it in
`FRAME.md`, "Operator decision, 2026-12-18, the version and support policy"; the rest follows from the design.

## What the design fixes

These follow from `design/SHARED.md`, "Release registry and signing" and "Record formats and the two-release rule",
and `design/DESIGN.md`, "Install operations".

- **One signed release for every mode.** A release is keyed by the SHA-256 of its `release.json` and signed by the
  release key. The same release runs managed, BYOC, and self-hosted.
- **Release timing by mode.**

  | Mode | How releases arrive |
  | --- | --- |
  | Managed | Weekly vendor waves, canary first; one site a day inside each install |
  | BYOC | Waves after the managed soak. The customer may stay up to two releases behind (N-2). Security fixes take an expedited lane |
  | Self-hosted | The customer pulls and signs their own rolls |

- **Rolling forward is gated; rolling back is limited by formats.** A release turns on a new record format only after
  every site, spare, and lifeboat runs a release that reads it. Once a format is enabled, no rollback, pointer, or
  abort may land on a release that cannot read it, and the install pages instead. A release whose phase is `retire`
  sets a rollback barrier: after it, recovery is roll forward only.
- **Retention.** Development bundles expire after 180 days. A release tagged `retention=customer` never expires.
  Every retire-phase release is tagged so, and so is every release a BYOC customer ever ran. Release records and
  signatures never expire.
- **No runtime path calls the vendor.** While the vendor is unreachable, an install keeps running the releases it
  holds and gets no upgrades or fixes.
- **The customer can remove the vendor** at any time with the revocation runbook in the
  [admin guide](admin-guide.md); the install then refuses every vendor-signed entry.

## Version numbers

The SHA-256 release id is the only identifier an install trusts. Every release also carries a date label,
`YYYY.MM.N` (year, month, sequence in the month), such as `2027.01.1`, so people can name it. A release's notes list
the formats it reads, the formats it may enable, and its phase (enable, retire, or none).

The GHES API version Graftyard presents (3.22 today) changes only in a release whose notes say so, and never inside a
security fix.

## What "supported" means

A supported release gets security fixes and fixes for data loss or an outage it causes. A release that is no longer
supported keeps running; the vendor only stops fixing it.

| Mode | Supported releases |
| --- | --- |
| Managed | Only the current release |
| BYOC | The current release and the two before it (N, N-1, N-2), matching the pin the design allows |
| Self-hosted | The current release and the one before it (N, N-1) |

A release stays supported for at least 90 days after the release that replaces it ships, except where a security fix
needs a format the old release cannot read, which the notice says.

## Security fixes

- A security fix ships as a new release on top of each supported release line, so a BYOC customer pinned at N-2 can
  take it without taking N.
- Critical fixes go out on the expedited lane: BYOC installs get them without waiting for the managed soak.
- Self-hosted operators get the security notice the same day the managed fix ships, with the fixed release attached,
  and never before managed is patched.
- Every notice says what is affected and what to do.

## Compatibility promises

- No GHES 3.22 response changes for a client that does not opt in to a Graftyard feature. This is an invariant
  (`AGENTS.md`, "Invariants never to break"), and a release that breaks it is a bug.
- The deviations from GitHub in `design/SHARED.md`, "Known deviations from GitHub", change only with a release note.
- `/api/graftyard/v1` routes keep their shape within a major version of the agent API; a breaking change gets a new
  path prefix, and the old one keeps working for at least two supported releases.
- The operator CLI's commands and flags keep working across supported releases. A removed flag is first deprecated in
  a release note.

## What the customer must keep current

- The lifeboat hosts and the vault Worker must run a supported release: a lifeboat on an old release blocks every
  format enable, and a vault on an old release cannot decode new rows.
- Customer-managed runners must stay at or above the release's runner floor.
- Cloudflare account settings the design depends on (Workers Paid, Containers, R2, the zone plan) are the customer's.

## Getting support

Email **support@graftyard.com** (a placeholder until M8-WP10 confirms the address).

| Severity | What counts | First response |
| --- | --- | --- |
| Critical | An outage, data loss, or a security issue | Within 4 business hours |
| Everything else | Questions, bugs, and requests | Within 2 business days |

Send with every report:

- the `PAGE` line, copied whole, when a page started it;
- the install id (`install` in `install.toml`);
- the release id the install runs (the SHA-256 of its `release.json`).

The [on-call runbook](on-call.md) says what each page means; a page it marks "escalate" is a support case.
