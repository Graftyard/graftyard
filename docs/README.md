# Graftyard documentation

These guides describe Graftyard as the code on `main` builds it. Where the code has a gap, the guide says so in a
**Gap** note instead of describing a step that does not work. Every `graftyard` command shown is one the CLI has; run
`graftyard <command> --help` for every flag.

| Guide | For | What it covers |
| --- | --- | --- |
| [Admin guide](admin-guide.md) | The operator of a BYOC or self-hosted install | Installing, sealing, site days and release rolls, formats, the vault and lifeboat, restore, repository repair, paging, SLOs, and the revocation and rotation runbooks, and upgrade notes |
| [Release notes](release-notes.md) | Operators and people signing in | What each release changes and what to do |
| [413 runbook](runbook-413.md) | The operator and whoever answers developers | Why a large HTTPS push fails, what git shows, and the ways to push it |
| [On-call runbook](on-call.md) | Whoever holds the pager | What each `PAGE` line means and what to do |
| [GHES migration guide](ghes-migration.md) | The operator moving repositories from GitHub Enterprise Server | `graftyard import ghes` stage by stage, and its limits |
| [User guide](user-guide.md) | People using git, gh, and the web app against an install | Signing in, tokens, git over HTTPS and SSH, gh, Actions, the lifeboat, the agent API, and where Graftyard differs from GitHub |
| [Version and support policy](support-policy.md) | Operators and customers | Release lines, version labels, support windows, security notices, and how to get support |
| [Commercial and legal drafts](legal/README.md) | Ben, then counsel | DRAFT terms of service, privacy policy, DPA, SLA, and pricing options, not legal advice |

The design of record is [design/DESIGN.md](../design/DESIGN.md), and the reasons for each choice are in
[decisions/DECISIONS.md](../decisions/DECISIONS.md). The guides cite design sections by heading.
