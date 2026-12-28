# Graftyard frame

This file states what Graftyard is, what the operator asked for, the goals and constraints every design choice answers to, and every decision the operator made. Read it before `design/DESIGN.md`. The original frame, with the run plan and every quote in context, is `history/FRAME.md`.

## What Graftyard is

Graftyard is a code host that unmodified GitHub clients treat as GitHub Enterprise Server (GHES) 3.22. It runs only on Cloudflare products, and it ships in three modes: managed, bring-your-own-cloud (BYOC), and self-hosted.

Graftyard was formerly called Tributary, a placeholder codename.

Every repository, fork network, owner, token shard, and name shard is a chain of entries. Each chain is a Raft group of three SQLite-backed Durable Objects on three sites in three regions. A push is acknowledged only after its entry is on two sites in two regions and its pack bytes are in R2 buckets on two of those sites (`design/DESIGN.md`, "Summary"). AI coding agents use Graftyard as GHES clients, and an agent layer adds leases, an activity feed, a task API, and host-enforced agent rules without changing what other clients see (`design/AGENT-LAYER.md`, "Summary").

## The request and the scope

The operator first asked for an AWS-native GitHub alternative with three deployment modes: self-hosted, BYOC, and a hosted managed service. The operator ranks uptime first and wants excellence everywhere else. Wire compatibility with GitHub matters. Rust was the likely service language, React the likely web frontend, and GPUI, the Rust UI framework that Zed uses, a candidate for a native app.

The design run produced that AWS design first. On 2026-10-26 the operator asked for a version built only on Cloudflare products, and later answers made the Cloudflare design the design of record (`decisions/DECISIONS.md`, "Cloudflare is the design of record"). The AWS design is now a summarized alternative in `alternatives/AWS.md`.

The last request was to clean the notes into "a single comprehensive folder of notes, cleaned, ready for an implementation by other agents." This folder is that deliverable. It is a design. Nobody has written product code, and every cost and capacity number is a guess until Milestone 0 measures it (`design/DESIGN.md`, "Build order from zero").

The stack choices that came out of the request are these:

- Service code is Rust compiled to WebAssembly through workers-rs [inference] (`design/DESIGN.md`, "Usage (caller's view)").
- The web app is React 19 on TanStack Start in SPA mode, with ReUI's free components and HugeIcons' free icons (`design/SHARED.md`, "Frontend and native app"; "Operator decision, 2026-11-08, web stack" below).
- A GPUI native app does not earn a place at launch (same section).

## Goals and quality attributes in priority order

Graftyard's goals, in order, are uptime, zero lost acknowledged pushes, and scale. The operator ranked uptime first in the original request. The 2026-10-24 decision "on the store" put downtime and scalability above build convenience, and the 2026-10-26 Cloudflare request kept "less downtime first, scale second."

The quality attributes, in priority order:

1. Availability of git reads and writes, pull request review and merge, and the REST and GraphQL APIs.
2. Durability. The system never loses an acknowledged push.
3. Wire compatibility.
4. Latency of git operations and page loads.
5. Cost and operational burden in each deployment mode.

When two attributes conflict, the higher one wins. For example, every `Tri` write pays one intercontinental round trip, which Milestone 0 measured at p50 107 to 189 ms under load and about 450 to 700 ms of commit p99 [measured], to buy RPO zero across regions (`design/DESIGN.md`, "Tradeoffs accepted").

## Constraints

### What wire compatible means

An unmodified client works after its user points it at a Graftyard host, the same way they point it at GHES today. Graftyard targets GHES 3.22. gh classifies any host that is not `github.com`, `*.ghe.com`, or `github.localhost` as GHES and derives `/api/v3/` and `/api/graphql` from it (`design/SHARED.md`, "Wire compatibility").

`research/clients.md` lists the clients that decide the question. `research/wire-census.md` and `research/actions-protocol.md` count the surfaces those clients touch. `design/SHARED.md`, "Surfaces, tiers, and oracles", gives each surface a tier and a conformance oracle, which is an unmodified real client that must pass. "Known deviations from GitHub" in the same document lists every place a client can observe a difference.

The agent layer adds no GHES path and changes no GHES 3.22 response for a client that does not opt in. Its Milestone 0 byte-diff row compares 1,000 REST and GraphQL requests with and without the layer deployed (`design/AGENT-LAYER.md`, "Build order").

### Cloudflare products only

Graftyard uses only Cloudflare products. A product enters the design only if the first table of `research/cloudflare.md` lists it with a usable status, and `design/DESIGN.md`, "Stack", copies that status. `scripts/check_design.py` enforces both. Workers KV, D1, Artifacts, and K2 are not used (`decisions/DECISIONS.md`, "KV, D1, and K2 are not used" and "Artifacts is not used").

workerd, the Workers runtime that runs outside Cloudflare, is the one exception. It runs only the read-only lifeboat and evaluation installs, under the defaults in "Four Cloudflare questions still carry the run's defaults" below. The Oracle Cloud VM that relayed plain SSH for `graftyard.dev` is gone: `ssh.graftyard.dev` was a Spectrum Worker app on the zone from 2026-11-20 and is offline from 2026-12-28 until production's cutover, and Cloudflare is the only product in any serving path ("Operator decision, 2026-11-20, SSH on Cloudflare only" and "Operator decision, 2026-12-28, SSH offline until production" below).

### Three deployment modes, one signed artifact

One signed artifact is used in all three modes. It holds `graft-front`, the edge, the three site script bundles, `graft-ops`, the container images, web assets, record formats and fold schemas, the operator CLI, and the lifeboat bundle (`design/DESIGN.md`, "Deployment modes"). That section's table states what varies by mode for each stateful component.

| Mode | Who operates it | Where it runs | Namespace |
| --- | --- | --- | --- |
| Managed | The vendor | A front account plus one Cloudflare account per cell, all owned by the vendor | One global, public, github.com-style namespace shared by every user and org |
| BYOC | The vendor and the customer, through signed intents that `graft-ops` executes inside the customer's account. The vendor holds no Workers permission | The customer's Cloudflare account | The install's own namespace, as on GHES |
| Self-hosted | The customer | The customer's own Cloudflare account, running the same artifact with no vendor token (`Keys { vendor: None }`) | The install's own namespace, as on GHES |

Self-hosted means the customer runs the same artifact in its own Cloudflare account. It does not mean production on the customer's own hardware.

## Operator decisions

Each section below quotes the operator verbatim from `history/FRAME.md`, typos included. The paragraph after each quote says how the design applies it. Readings the operator did not state are marked [inference]. `decisions/DECISIONS.md`, "Operator decisions", gives the evidence rows for each.

### Operator decision, 2026-10-24

> "yes it needs to have org and repo name uniquess as we will support public github style stuff"

The managed service supports public, github.com-style use. User and org logins are globally unique in one namespace, and repository names are unique per owner. The run also inferred, without the operator saying so, public repositories with anonymous read, forks and pull requests across owners, stars, follows, and search across everything a caller can see. BYOC and self-hosted installs keep their own namespace, as each GHES instance does. In the design, a managed front account holds the global `Names` and `Tokens` groups on its own three sites, and owners live in cells behind it. Logins are claimed on `Names` groups placed on `Tri`, so a continent loss never stalls a claim or loses a name (`design/DESIGN.md`, "Shape", managed cells and "Not needed here"). `design/SHARED.md`, "Names", defines the login rules.

### Operator decision, 2026-10-24, later

> "you can use dynamodb global tables if that helps worldwide"

This answered an AWS-design question: the namespace's global tier lived only in North American Regions, because Aurora DSQL multi-Region clusters cannot span continents. DynamoDB global tables have a multi-Region strong consistency form that spans exactly three Regions and can cross continents (`research/uptime.md#29`, `#30`, and `research/dynamodb.md`). The decision applies only to the AWS alternative in `alternatives/AWS.md`. The Cloudflare design uses no AWS service.

### Operator decision, 2026-10-24, last

> "also do a pass at the design and ensure byoc self installs would work too."

The run reads "byoc self installs" as both BYOC installs and self-hosted installs, because either reading needs the same install machinery. A design passes only if every stateful component states its form in each mode, and a self-hoster and a vendor SRE can walk install, upgrade, recovery, and exit against the text. `design/DESIGN.md`, "Deployment modes", has a row per stateful component for each mode, and `scripts/check_design.py` checks that every component has one. The Cloudflare design was walked as a BYOC install, a managed cell, and a self-hosted install (`history/review/cloudflare-byoc-walk.md`, `history/review/cloudflare-selfhost-walk.md`, `history/review/cloudflare-rewalk.md`).

The vendor already runs a BYOC platform for another product, with its own install model, release signing, and fleet rollouts. Graftyard reuses its release registry and signing unchanged, and `graft-ops` is the in-account executor that applies them (`design/SHARED.md`, "Release registry and signing", and `design/DESIGN.md`, "Deployment modes").

### Operator decision, 2026-10-24, on the store

> "im not trying to port but rather build an entire new, better scalable github that has less downtime"

No foundation is fixed because an earlier round chose it. Downtime and scalability outrank build convenience when foundations are compared, so keeping invariants inside database transactions counts only as far as it lowers outage risk. The round-4 arena and the Cloudflare arena both weighted downtime 3 in their rubrics (`history/review/cloudflare-rubric.md`). That weight decided the Cloudflare base: three-site Raft groups won over Cloudflare arena candidate 1, one Durable Object per aggregate with a Paired standby (`decisions/DECISIONS.md`, "Three-site Raft groups of SQLite Durable Objects are the commit point").

### Operator decision, 2026-10-26, Cloudflare

> "note all these in the docs. then, use again and come up with what this would look like entirely cloudflare native. only cloudflare technologies. they have stuff like cloudflare basin, etc."

The run read this as two asks. First, record the cost findings in the docs. They are in `research/costs.md` and `design/DESIGN.md`, "Cost", where the default install costs $264, $1,299, and $9,417 a month at 50, 300, and 2,000 developers [guess constants until Milestone 0]. Second, design a separate version that uses only Cloudflare products, with the same goals: GHES wire compatibility, less downtime first, scale second, and managed, BYOC, and self-hosted modes as far as Cloudflare allows them. At the time the run read "what this would look like" as a comparison, not a replacement [inference]. Later answers made the Cloudflare design the design of record. Cloudflare Basin was checked in `research/cloudflare.md`, found real, and is used for analytics only (`design/DESIGN.md`, "Stack").

### Operator decision, 2026-10-26, agents

> "read this. https://blog.cloudflare.com/next-git-platform-on-cloudflare why not artifacts? how can we take it a step further and make sure this is agent-friendly?"

The run read this as two asks. First, re-examine the rejection of Cloudflare Artifacts against current facts. `research/artifacts-recheck.md` did, and Artifacts still plays no role (`design/AGENT-LAYER.md`, "Artifacts' role"). Second, design an agent layer that makes AI coding agents first-class users without changing any GHES 3.22 response for clients that do not opt in. "Agent-friendly" adds users and does not relax wire compatibility [inference]. The layer is `design/AGENT-LAYER.md`, and the base changes that agent load forces are in `design/DESIGN.md`, "Shape", agent block. The run then asked seven questions about the layer and adopted a default for each. The next section lists them with the operator's answers.

### Operator decision, 2026-10-26, agents answered and graftyard

> "1 - offered is fine 2 - yes, include leases and tasks in v1 3 - sounds good as you decided 4 - default is fine 5 - sounds good 6 - sounds good 7 - ssh through spectrum read all fixes. do one final pass at everything. use for this, then clean up all notes so it is a single comprehensive folder of notes, cleaned, ready for an implementation by other agents. we are going to call this 'graftyard'."

Answers 1, 3, 4, 5, 6, and 7 keep the run's default. Answer 2 overrides it. Other documents cite a row as "agent-layer answer N" or "answer N".

| # | Question | Run default | Answer | Effect in the design |
| --- | --- | --- | --- | --- |
| 1 | Should Graftyard run its own agents (a controller, an agents account, Sandboxes, and model keys), or only host third-party agents? | Offered, off until an org enables it | Default kept | The org flag `agents_enabled` is off by default, and `POST .../tasks` for a Graftyard-run task returns 422 while it is off (`design/AGENT-LAYER.md`, "Tasks and the activity feed"). Model tokens dominate its cost: $182,400 a month at 2,000 developers at a guessed $2 a task, against a $9,417 base (`scripts/cost_agents.py`) |
| 2 | Are leases, a live who-is-working-on-what feed, and a task API must-haves for the first release? | No | Overridden: yes | Leases, the activity feed, and the task API ship in the agent layer's first release. The run reads "leases" to include the read side, the feed [inference]. They are grafted onto agent candidate A as chain state on the repository's group, not a rebase on candidate C (`decisions/DECISIONS.md`, "Leases and the task API are grafted onto A, not a rebase on C") |
| 3 | Should agent pushes get CI without a human click by default? | No: `ci: Approve`, as on GitHub, with `AutoReadOnly` opt-in per repository | Default kept | A 500-agent fleet needs about 75 approvals a minute under the default, so a Graftyard-run agent relies on the test command its controller runs in the Sandbox before each push (`design/AGENT-LAYER.md`, "Journeys", A1) |
| 4 | Should metadata child groups (base Milestone 7) move earlier so a 500-agent fleet can run on one repository at agent-layer launch? | No | Default kept | Fleets of that size on one repository wait for child groups at Milestone 7 (`design/AGENT-LAYER.md`, "Open questions and risks") |
| 5 | Is a 25% test-merge budget acceptable? | Yes | Default kept | `TEST_MERGE_BUDGET` is 0.25. With the git CPU Milestone 0 measured, test merges cost 0.21 vCPU at a 500-agent fleet's peak and set no extra warm shards, so `mergeable` polls get answers within the budget (`tests/m0/results/m0-wp9.md`, B0-34) (`design/AGENT-LAYER.md`, "Tradeoffs accepted") |
| 6 | In managed mode, per-tenant App keys or per-tenant agents accounts? | Per-tenant App keys | Default kept | Managed starts with per-tenant App keys in one agents account per cell. Per-tenant accounts stay the upgrade path (`design/AGENT-LAYER.md`, "Alternatives considered") |
| 7 | Keep SSH through Spectrum, or serve HTTPS only? | Keep SSH, subject to Milestone 0's Spectrum-to-Tunnel row on each plan | Default kept | SSH goes through Spectrum, Cloudflare Tunnel, and the SSH front container's outbound handler. Milestone 0's SSH row runs on Pro, Business, and Enterprise (`decisions/DECISIONS.md`, "SSH goes through Spectrum, Tunnel, and the container outbound handler") |

"read all fixes. do one final pass at everything" became the final adversarial pass: three fresh reviewers, 43 findings, and 19 act-on items (`decisions/DECISIONS.md`, "Final pass"). The run reads "use for this" as "use poteto mode for this". The project is renamed Graftyard and delivered as one folder that implementing agents can build from. The Cloudflare design is the design of record, because every answer above is about it [inference].

During the run the operator added, verbatim, "rename [...] directory to simply 'graftyard'". The elided part names the old working folder, and `history/FRAME.md` has the full sentence. The workspace was renamed to `graftyard/` the same day and restructured in place. The record that implementers do not need moved into `history/`, and nothing was deleted (`history/README.md`).

**Note, 2026-10-31: answer 7's condition fired on Pro.** Milestone 0's Spectrum-to-Tunnel row (B0-24) ran on a Pro zone and failed its documented flip, "If Spectrum cannot reach a Tunnel origin on Pro or Business, SSH needs Enterprise for BYOC". The Spectrum API rejected `virtual_network_id` as "unknown field" (10012, pay-as-you-go accounts are limited to `protocol`, `dns`, and `origin_direct`), and refused even a plain SSH app on port 22 with "The requested protocol is not available" (13002) [measured, `tests/m0/results/m0-wp7.md`]. The Tunnel and container half, through `cloudflared access ssh`, served 99.886% of 2,637 sessions over 2.2 h with a container killed every 10 minutes. Applying the flip executes the operator's own condition and does not reverse answer 7, whose text above is unchanged: SSH stays, on Enterprise only for BYOC, and Pro installs serve git over HTTPS only. Business is not run and is treated like Pro until a Business zone runs the row [unverified] (`decisions/DECISIONS.md`, "SSH goes through Spectrum, Tunnel, and the container outbound handler"). The operator then refined the answer ("Operator decision, 2026-10-31, SSH ingress"): Pro installs may turn on SSH through `cloudflared access ssh`.

### Operator decision, 2026-10-28, commit latency

> "ok, i approve. continue on."

The operator approved keeping the three-site Raft base after Milestone 0 measured `Tri` commit p99 at 399 to 690 ms, over flip condition 1's 400 ms line. B0-01 now passes at a commit p99 of at most 600 ms and fails over 1 s, and flip condition 1's latency clause is 1 s. Durability outranks latency in the list above, so the base keeps RPO zero across regions (`decisions/DECISIONS.md`, "Keep `Tri` and gate commit p99 at 600 ms").

### Operator decision, 2026-10-28, latency accepted

> "just continue, latency is fine. continue the full build of the platform"

Every Milestone 0 latency gate that rests on the cross-region round now uses the measured network: 600 ms commit p99 and 1 s learner read p99 (`decisions/DECISIONS.md`, "Measured latency is accepted, and the build continues"). The build continues past Milestone 0 by `build/BUILD-PLAN.md`.

### Operator decision, 2026-10-28, B0-03 and B0-25

> "both is fine"

B0-03 passes at write and read RTO within 13 s at p99 (was 12 s) and B0-25 at 92% of pushes within three attempts (was 96%), the values Milestone 0 measured. Both fail lines are unchanged (`decisions/DECISIONS.md`, "B0-03 and B0-25 are restated to their measured values").

### Operator decision, 2026-10-29, B0-19 and pushes over the plan limit

> "let's skip b0-19. moving on." and, on the bare 413 for pushes over the plan limit, "sure, whatever you think is best"

B0-19, container starts with every account API token revoked, is skipped, so C8 stays [unknown] and warm shards stay sized to carry a day without a new start. An HTTPS push over the plan's body limit gets Cloudflare's bare `HTTP 413`, which Graftyard cannot replace, and the install docs and the 413 runbook name SSH for large pushes (`decisions/DECISIONS.md`, "Pushes over the plan's body limit get Cloudflare's 413"). Since 2026-10-31 they name SSH on Enterprise, or on Pro and Business when the install has the `cloudflared` SSH option on, and otherwise Enterprise or splitting the push ("Operator decision, 2026-10-31, SSH ingress").

### Operator decision, 2026-10-30, delegation

> "Stop waiting on me besides for the pro account. Do everything else and make the decisions. You are the pro."

The run now makes every Milestone 0 decision that does not need the Pro zone, and records each in `decisions/DECISIONS.md` with its evidence and flip condition. The operator's first use of this delegation decided four open items: the B0-07 gate counts groups active in the 50 s before a drain from the drain and other groups from their next request; B0-33's Human and merge-queue line is 1 s, as B0-01's fail line is; a PR with no recorded requester needs one more human approval; and agents may not write `refs/notes/ai` (`decisions/DECISIONS.md`, "Decisions under the operator's delegation, 2026-10-30"). Buying the Pro zone, or any paid add-on, still waits for the operator [inference].

### Operator decision, 2026-10-31, SSH ingress

> "ok. https by default. cloudflared as an option on pro for those who want it. ssh on enterprise. build to that"

Superseded by "Operator decision, 2026-11-19, native SSH on Pro": the `cloudflared` option and the Enterprise Tunnel ingress retire, and HTTPS stays the default.

This refines agent-layer answer 7 after its condition fired on Pro (the note under the answer table); answer 7's text is unchanged. HTTPS is the default git transport on every plan. On Pro, and on Business by the same plan table [unverified], an install may turn on an SSH option, off by default: a Tunnel public hostname of type `ssh` that clients reach with `cloudflared access ssh` as their SSH `ProxyCommand`. On Enterprise, SSH is native, through Spectrum on port 22 to the Tunnel's virtual network. Both ingresses end at the same SSH front containers, `graft-sshd`, and `ssh_outbound`. The run reads "on pro" to include Business, which has the same Spectrum plan entry and was not run [inference]. The option's path is the one Milestone 0 measured at 99.886% of 2,637 sessions over 2.2 h with kills [measured, `tests/m0/results/m0-wp7.md`], and its gate is B0-24a (`decisions/DECISIONS.md`, "SSH goes through Spectrum, Tunnel, and the container outbound handler").

### Operator decision, 2026-10-31, Pro only and no GHES

> "ok skip. get it done given our current pro plan. i won't have enterprise for a while, if at all. also don't have an active github enterprise either. just get it done given these limitations."

The operator had just been told that a Business zone would only confirm the Business cells of B0-20 and B0-21 and Spectrum's refusal on Business, and asked whether M1 can start. "skip" means no Business zone is bought. The build proceeds on the one Pro zone, `graftyard.dev`, and the one Milestone 0 account. There is no Business zone, no Enterprise zone, perhaps ever, and no GHES 3.22 instance. Milestone 0 is accepted as closed for starting M1: the rows short of their Pass value carry forward to the reruns the build plan already names, with no gate number changed, and a Fail value on any of them still sends the design back. Rows that need a plan the operator lacks stay not run, owned by the first install on that plan. The Enterprise Spectrum ingress stays designed and is not built until an Enterprise install exists; the SSH ingress decision above stands. Oracles that needed a GHES 3.22 appliance move to the pinned `ghes-3.22` descriptions and github.com, marked weaker [inference] (`decisions/DECISIONS.md`, "Decisions for a Pro-only build with no GHES, 2026-10-31").

### Operator decision, 2026-11-02, plain SSH through an Oracle Cloud VM

> "oracle has the free for forever tier ... spin up a subagent - use the oracle credentials to deploy a server that is free eligible. save the ssh key in 1password. use that server as the proxy for ssh as we can't have ssh unless on enterprise. i recognize this defeats the point of 'cloudflare' only but will make this an exception until go-live. eventually i will have the enterprise conversation with cloudflare."

Superseded by "Operator decision, 2026-11-19, native SSH on Pro" and ended by "Operator decision, 2026-11-20, SSH on Cloudflare only": the VM was deleted on 2026-11-20, after `ssh.graftyard.dev` moved to the Spectrum app.

This refines the SSH ingress decision of 2026-10-31 for the operator's own install, `graftyard.dev`. Until go-live, plain SSH on port 22 reaches the SSH front through one Oracle Cloud Always Free VM, which forwards TCP into the Tunnel public hostname that the `cloudflared` option uses, so a stock `git clone git@ssh.graftyard.dev:...` works with no `cloudflared` on the client. It is an exception to "Cloudflare products only", the only non-Cloudflare product in a serving path, and it ends at go-live. The VM's SSH key is kept in 1Password. The Enterprise Spectrum ingress stays the target: it is designed, and it is built when the operator has the Enterprise conversation with Cloudflare and an Enterprise zone exists. HTTPS stays the default, and the `cloudflared` option and its gate are unchanged. It was deployed and measured on 2026-11-03: `cloudflared access tcp` on port 22 at the DNS-only `ssh.graftyard.dev`, one Tunnel stream per connection, never terminating SSH and holding no git key or credential, with 249 of 249 sessions in 25 minutes [measured, `tests/m1/results/oci-ssh.md`] (`decisions/DECISIONS.md`, "Plain SSH through an Oracle Cloud Always Free VM until go-live (2026-11-02)"; `design/DESIGN.md`, Failure modes, `ssh relay`).

### Operator decision, 2026-11-06, BM-2 latency

The operator, Ben Kraus, chose to reword BM-2's latency clause rather than chase it with more code or move identity leaders. The clause becomes: the merge p99 on a freshly elected leader on the group's home site, with the client in that region, is at most 2 s, and on a freshly elected leader off the home site at most 3 s. BM-2's other clauses are unchanged: `gh pr` and `gh issue` journeys 2 and 3 pass, and a queue entry with a stale `parent_tip` is refused 100 times out of 100. The 2 s had been budgeted against nothing in the design, which assumes a client near the leader and moves leaders home by preferred-site transfer, and after the shard repack what remained off home was cross-region identity reads (`decisions/DECISIONS.md`, "BM-2's latency clause measures a home-site leader, with a looser bound off home"; `build/BUILD-PLAN.md`, M2-WP6).

### Operator decision, 2026-11-08, web stack

> "I want to use Tanstack Start, tanstack query, tanstack db, basically everything from tanstack. For ui components I want to use all components that are free from ReUI. And I want to use the free HugeIcons icons."

The operator also asked to start the web app (M4-WP5) now against a mocked API. This replaces Primer React. The web app is React 19 on TanStack Start, Router, Query, and DB, with TanStack Form, Table, and Virtual where a page needs them. Its components are shadcn/ui on Base UI plus ReUI's free primitives and examples, installed from the `@reui` registry with no license key. Its icons are the free HugeIcons set. Start runs in SPA mode, so the build is static assets and an HTML shell, and the design's rule of no Node server-side rendering tier holds [inference: SPA mode prerenders only the shell at build time]. Until the edge serves a page's routes, the app reads a mock that answers the pinned GHES 3.22 REST description (`decisions/DECISIONS.md`, "The web app is TanStack Start with ReUI and HugeIcons, started on a mocked API (2026-11-08)").

### Operator decision, 2026-11-16, 90% gates and a daily spend limit

> "the goal is to get within 90% of the goals for the runs. if we get to 90% of the way there, and it's a long tail of effort and testing to get the last 10% done, we note it and move on"

> "I still want to keep going and prove this out though. you are approved at $200/day spend for the entire account, starting now."

A hosted gate row is met when its measured result reaches 90% of each target: a rate or count at 90% of its goal (such as 45 of 50 jobs finishing), or a latency within 10% over its bound (such as a 1 s p99 met at 1.1 s) [inference: the operator gave the rule in words, so "within 90%" is read the same way for limits and for goals]. When a row reaches that and what is left is a long tail of work and reruns, the row is recorded as met at 90%, with its gap in `decisions/OPEN-QUESTIONS.md`, and work moves on. The rule does not relax correctness: a lost acknowledged push, a broken quorum rule, a GHES response change for a client that did not opt in, or any other invariant in `AGENTS.md` still fails its row outright. Spend is at most $200 a day across the whole Cloudflare account, counted per UTC day from 2026-11-16 20:30Z and read with `tests/fanout/acctcost.py`, after per-install meters missed most of a $2,328 bill for 2026-10-27 to 2026-11-16 (graft-m1's runs and idle containers were on no meter).

### Operator decision, 2026-11-17, $300 for 2026-11-17

> "raise to $300 total spend today"

> "GET. THIS. BUILT. I want results."

For the UTC day 2026-11-17 the account-wide spend limit is $300 instead of $200, read with `tests/fanout/acctcost.py` as before. Hosted rows run in parallel, one install each, attributed by script prefix. The 90% rule and the invariants above are unchanged. Later days return to $200 unless the operator says otherwise.

### Operator decision, 2026-11-18, a separate commit bound for rehomed groups

> "separate bound is fine"

The orchestrator asked, for B0-31 and `decisions/OPEN-QUESTIONS.md` F81, whether a repository group whose leader is rehomed onto another continent than its owner's identity groups keeps the 1.1 s commit line (which would need a dependency lease) or gets a separate bound. The operator chose the separate bound. Such a group's buckets-up commit p99 is bounded at 2 s, failing over 3 s; every group led on its owner's continent keeps its own line. The bound is the measured floor plus one round: on B0-31 m3fr16 the cross-continent `deps:all` p99 was 820 ms and the round p99 510 ms, about 1.33 s before any queueing [measured, `tests/am1/results/lm1-rows-m3f.md`, "Rows m3fr16"]. The 90% rule applies to it as to any line. The dependency lease stays the recorded fallback in `decisions/DECISIONS.md`, "F81".

### Operator decision, 2026-11-19, Pro plan

> "1. Pro is fine."

The orchestrator asked, after the cost-lever review, whether the default zone plan could be Pro instead of Business at 300 and 2,000 developers: Pro list is $25 a month against Business's $250, and Business has a 200 MB request body limit where Pro has 100 MB (`research/cloudflare.md`, Workers) and a "100% Uptime" SLA (`research/cloudflare-uptime.md`, finding 29), which Pro does not carry [inference: no Pro SLA was found]. The operator chose Pro. The default zone plan is Pro at every tier, so the default HTTPS push body limit is 100 MB, and `scripts/cost.py` prices Pro at 50, 300, and 2,000 developers. Business (200 MB) and Enterprise (up to 5 GB, and native SSH through Spectrum) remain install options for an install that needs them, priced outside the tables [inference: the operator named the default only]. A push over 100 MB on the default plan gets Cloudflare's bare 413, and the install docs and the 413 runbook name the `cloudflared` SSH option where the install has it on, and otherwise Enterprise or splitting the push, as before; an install whose pushes fall between 100 and 200 MB can move to Business instead [inference] (`decisions/DECISIONS.md`, "`pro-default`").

### Operator decision, 2026-11-19, B0-29's commit line

> "Move the target"

The orchestrator asked whether B0-29's commit p99 of 600 ms (660 at 90%) should move, since one entry in flight cannot meet it. On run 7, A-B-A row 1 and the within-network control, `/stats` commit p99 was 817, 717 and 781 ms with no admission queue. The two rounds alone, the entry in flight plus the command's own, were p99 587, 603 and 570 ms, and the freeze wait made 37–45% of the tail [measured, `tests/m0/results/b029-tail.md`]. The best freeze change, a late join, was predicted to reach 610–758 ms [inference] (`decisions/DECISIONS.md`, "B0-29 late join deferred"). The operator moved the line instead of funding round-time work. B0-29's commit p99 is at most 800 ms: two rounds at p99 plus one median round for the freeze wait, 770 ms rounded up. It still fails over 1 s. The 90% rule applies, and the row's other lines are unchanged. The 600 ms line for 100 commands/s on `Tri` (DESIGN, Milestone 0) is unchanged. It is a different row, with one round per command and no freeze.

### Operator decision, 2026-11-19, native SSH on Pro

> "build full support for native git over SSH, so a stock `git clone git@<host>:owner/repo.git` and `git push` work on a Pro zone, with no `cloudflared` on the client"

Ben Kraus asked for this after B0-24c: a Pro zone created a TCP Spectrum application on port 22 with a Worker origin (`traffic_type: "worker"`), and raw TCP from the Internet reached the Worker's `connect()` handler both ways, held 600 s with 1 MiB echoed byte-exact [measured, `tests/m0/results/m0-wp7.md`, "B0-24c: Spectrum Worker application on Pro (2026-11-19)"]. B0-24d then measured the next two hops in the install account: a Worker called a Durable Object's `connect()`, and the object piped the socket to its own container's port 22 [measured, `tests/m6/results/m6-wp2.md`]. Cloudflare's blog documents that chain and calls it private beta (https://blog.cloudflare.com/grpc-workers/) [doc].

What it changes. SSH, on Pro and Business (Business by the same plan table [unverified]) and on Enterprise, goes through a Spectrum TCP application on port 22 whose Worker origin is the edge. The edge's `connect()` hands the socket to a per-site `SshFront` Durable Object, which pipes it to `graft-sshd` in its container, and `graft-sshd` runs git as the same smart-HTTP requests HTTPS clients make, so SSH runs the same read gate and write path (`design/DESIGN.md`, Shape, "SSH front"). This reverses the split of "Operator decision, 2026-10-31, SSH ingress": the `cloudflared access ssh` option retires (only the M0 prototype ever ran it), Cloudflare Tunnel leaves the Stack, and the Enterprise Spectrum-to-Tunnel ingress (B0-24b) is dropped. HTTPS stays the default, and SSH stays off by default per install; an install turns it on, and `graftyard.dev` turns it on. The Oracle Cloud relay of "Operator decision, 2026-11-02, plain SSH through an Oracle Cloud VM" retires once the operator points `graftyard.dev`'s SSH hostname at the Spectrum app; this change does not touch the VM or `ssh.graftyard.dev`. The price of Worker-origin apps is not published [unverified], and the hosted end to end on `graft-m3f` passed on 2026-11-20 [measured, `tests/m6/results/m6-wp2.md`] (`decisions/DECISIONS.md`, "SSH goes through a Spectrum Worker application to the SSH front (2026-11-19)").

### Operator decision, 2026-11-20, SSH on Cloudflare only

> "Yes you can take out the oracle vm and go pure cloudflare for ssh"

The orchestrator asked to cut `ssh.graftyard.dev` over from the Oracle Cloud relay VM to the Spectrum Worker app and retire the VM, once the native SSH path of "Operator decision, 2026-11-19, native SSH on Pro" had passed hosted. The operator approved, with a $5 stop on the install that serves the hostname.

What it changes. `ssh.graftyard.dev` is a Spectrum TCP app on port 22 whose Worker origin is `graft-m3f-edge`. A stock `git clone git@ssh.graftyard.dev:...` and `git push` worked through it with no `cloudflared`, read back over HTTPS, on 2026-11-20 [measured, `tests/m6/results/m6-wp2.md`, "Cutover"]. The VM, its network, the M0 Tunnel `graft-m0-ssh`, and `ssh-m0.graftyard.dev` are deleted, and its 1Password key is marked retired. This ends the 2026-11-02 exception: Cloudflare is the only product in any serving path, and workerd for the lifeboat and evaluation installs is the one exception left. Clients see a new host key, `graft-sshd`'s, not the M0 bed's the VM passed through. The hostname now depends on the shared test install `graft-m3f`, so its deploys refuse to drop SSH while the app points at it (`workers/site/sshguard.mjs`).

### Operator decision, 2026-11-20, leader-side render, three gate lines, and load clients on Cloudflare

> "1. Go for leader side rendering. You may reverse. 2. Agree and approved. 3. Approved but with the constraint of needing approval for spend estimates above what we are spending now"

The orchestrator brought the operator an independent review of the failing Milestone 0 rows (thread T-01a1f697-3c0e-7728-b532-d291447f507b, 2026-11-20), with three asks. The operator approved all three:

1. **Leader-side render.** The 2026-11-14 decline of leader-side render (`decisions/DECISIONS.md`, "`admission-stored-bytes`", "Open, for a second change") is reversed. A repository's leader builds an issue command's `HostedDir.authz` render from the `Authz` fold it already read as that entry's dependency, and the edge stops sending the owner's `AuthzFold` as hex. That takes about 10 KB off each issue command [measured, LM-1 round 15b] and removes the render from `ENTRY_MAX`'s count (`decisions/OPEN-QUESTIONS.md`, F70 and F100). The cost the 2026-11-14 entry named is accepted: the reply renders from the leader's read of the fold, not the edge's. A grant that changes between the two reads therefore changes the reply, which is the fold the command was decided against.
2. **Three gate lines are re-based on measured floors.**
   - B0-34's clone line is clone-cache hits at p99 ≤ 1 s in steady state, and every clone ≤ 5 s through the kill and cold phases. It was "clone time to first byte p99 at most 1 s throughout". Misses that race the tip wait on a catch-up, because `ls-refs` is linearizable to the group and the shard's disk is not, so they cannot reach 1 s [measured, `tests/am1/results/b034-mt7.md`].
   - B0-33's Human and merge-queue line is set the way B0-29's was: two loaded rounds at p99 plus one median round. It is measured on the first valid B0-33 run after the whole-tier read leaves REST writes and the self-inflicted step-downs are fixed, then recorded here as a fixed number. Until then the 1 s line stands, and the fail column is unchanged.
   - A row gated on commit p99 is judged over three runs on fresh placements, not one. It passes when the median run's p99 meets the line, and no run passes its fail line. On one build, B0-29's commit p99 was 717 ms on a leader whose setup confirm p50 was 44 ms, and 2,102 and 2,386 ms at 65 and 70 ms [measured, `tests/am1/results/b029-m2b.md`].
3. **Load clients move inside Cloudflare,** as Milestone 0's `Load9` objects were (`tests/m0/results/m0-wp9.md`, "Load"). This removes the orb's egress proxy from every client clock (`decisions/OPEN-QUESTIONS.md`, A32, A33, R32). Constraint: a row whose spend estimate is above the current rate needs the operator's approval first. The current rate is about $2 to $5 per row, and $55 to $61 a day across the account on 2026-11-19 [measured, `tests/fanout/acctcost.py`].

The 90% rule, the daily spend limit, and every invariant in `AGENTS.md` are unchanged.

### Operator decision, 2026-11-21, a standing row queue

> "Yes, apply option 3 with those guardrails"

The operator asked how to speed the run up. The orchestrator measured that hosted rows cost $1 to $5 each and take 30 to 40 minutes, and that most of the wait was a finished thread waiting for the orchestrator to read its verdict and grant its next row. It proposed a standing pre-approved queue, and the operator approved it with two guardrails:

- A thread that owns an install may run its next hosted row as soon as the fix that row tests is merged, without a per-row grant. It sends verdict lines within 30 minutes of the row's done line, as before.
- Each row stops at $10, and each install stops at $40 per UTC day, read with `tests/fanout/acctcost.py` by script prefix (the runner account counts toward `graft-m4a`). Within these caps this replaces item 3's approval for each row above the current rate. A row whose estimate is above $10 still needs the operator's approval.
- A row runs only from merged `main`, never from an unmerged branch. Its site day is from `main`.
- A thread whose rows fail twice in a row on the same cause stops, and brings the orchestrator its analysis before a third row.

The orchestrator still reviews and merges every code change. The account-wide limit of $200 a day, the $180 hard stop, the 90% rule, and every invariant in `AGENTS.md` are unchanged.

### Operator decision, 2026-11-22, B0-33's commit line and three-run medians

> "Approve both: line A and three-run medians"

The 2026-11-20 decision left B0-33's Human and merge-queue line to be measured on the first valid run and recorded here. The orchestrator brought two readings of that run, sabA (`tests/am1/results/b033-rebase.md`), and the operator chose the first:

- **B0-33's Human and merge-queue commit p99 is at most 3,912 ms.** That is B0-29's sampler on sabA's trace: two loaded rounds at p99 (3,620 ms) plus one median round (292 ms) [measured]. The alternative was the `/stats` reading, 2 × 1,136 + 359 = 2,631 ms. The 90% rule applies, so a run meets it at 4,347 ms. It replaces the 1 s line. The row's other pass lines and its fail column are unchanged.
- **B0-33 is judged on the median of three runs on fresh placements,** as the 2026-11-20 decision sets for every row gated on commit p99. The run passes when the median run's p99 meets the line and no run passes its fail line. The reason is placement variance: across five m64-shaped rows the leader took about the same inputs (306 to 347 a second) at the same CPU, and its ticker stalls ran from 2.0 to 19.2 a minute by colo (EWR, IAD, ORD, ATL) [measured, `tests/am1/results/nochange-row.md`]. The cause is [inference] (`decisions/OPEN-QUESTIONS.md`, A41). One row against one row cannot measure a lever at this load.

The daily spend limit, the standing row queue, the 90% rule, and every invariant in `AGENTS.md` are unchanged.

### Operator decision, 2026-11-22, B0-33 measured before a design flip, and a $50 research budget

> "I will take your recommendation for all decisions" and "You may spend up to $50 for the research you need"

The three-run baseline admitted 76.5, 98.0, and 79.0 agent commands a second, under B0-33's 100 fail line, which reopens ref lanes (`build/BUILD-PLAN.md`, B0-33) [measured, `tests/am1/results/b033-baseline.md`]. A second opinion found that one group cannot reach 140 a second on any host measured, that the leader takes 78 to 88% of every round, and that about 6 ms per command sits in series with the round even on a leader whose loop is on time [inference, from the baseline's traces]. The orchestrator recommended measuring before a design change, and the operator took every recommendation:

- **No design flip yet.** Ref lanes, and any rewording of B0-33's pass or fail lines, wait for three $0 measurements: what the leader's 6 ms per command is made of, joined from Workers Logs' invocation times to the baseline traces; what share of B0-33's commands ref lanes would move, since pull request records stay on the base branch's group (`decisions/DECISIONS.md`, "One group per repository, one entry in flight, and group commit", Beat); and the leader-clock finding recorded against A41 and the confirm results that rest on the leader's clock.
- **Edge refusal at the leader's advertised rate is built,** because every outcome needs it: it keeps an over-offered leader's loop on time, so `suspect` reports fall, and it adds no throughput.
- **One quarter-load row runs:** one group at about 63 agent commands a second (1,250 agents) on three fresh placements, to measure a leader below its capacity.
- **Then the orchestrator brings the operator one of three calls:** cut the per-command cost and rerun; take the ref-lanes flip; or reword the fail lines and record the slow-host gap.
- **Research budget.** B0-33's research rows may spend up to $50 in total from 2026-11-22 15:30Z, beyond what the install had spent that day, and `graft-m2b`'s $40 daily cap rises by that amount while the budget lasts. Each row still stops at $10.
- **L0-15's remaining halves stay where the plan builds them.** The feed half passed hosted in LM-1. The `AgentGate` half needs `graft-mcp` (AM2), the `/log` and prompt halves need session logs (AM3-WP4), and the Code Mode half needs Code Mode (AM4-WP3), so LM-2, LM-3, and LM-4 carry them. AM2-WP1 starts now, since it depends on M3-WP3, M3-WP4, and AM1-WP2 and not on Milestone 5.

The daily spend limit, the $180 hard stop, the standing row queue, the 90% rule, and every invariant in `AGENTS.md` are unchanged.

### Operator decision, 2026-11-23, a leaked workers.dev subdomain stays public

> "Accept the subdomain exposure, no history rewrite"

Commit `5ea920e4` (BF-39 hosted on `graft-m4a`) committed the install account's workers.dev subdomain six times in `tests/m4/raw/wp4/siteday69.log`, and the repository is public. The merge into main (`7db2a284`) redacted it as `<workers-subdomain>`, as days 60 to 68 are, but `5ea920e4` stays in main's history and on branch `m5-wp4-bf39-hosted`.

- **Accepted as public.** The subdomain is an address, not a credential: each test install still needs its own tokens. History is not rewritten, and the subdomain is not changed.
- **The leak scan before a merge** reads each new or changed file whole, compressed files decompressed, against both account ids, both workers subdomains, the zone id, and the orb's home directory path. Scanning only a diff's added lines missed this one.

### Operator decision, 2026-11-23, the runner account stands in as BF-47's vault account

> "Yes use the runner account for the vault"

BF-47's hosted row (`build/BUILD-PLAN.md`, M5-WP5) needs a vault account apart from the install's, because `release roll` refuses a vault account or token equal to the install's (`decisions/DECISIONS.md`, "`vault-roll`"). The orchestrator recommended the runner account, which hosted row vh1 already used as a stand-in, and the operator took it:

- **The runner account is the vault account for test installs** until go-live, under `CLOUDFLARE_VAULT_API_TOKEN` scoped to the vault's Worker and bucket. Its spend counts toward `graft-m4a`, as the runner account's does.
- **What it does not test.** The runner account also holds `graft-runners`, so the vault is not isolated from Actions runners the way "Every install runs a vault account" requires in production (`decisions/DECISIONS.md`). A production install still gets its own vault account; BF-47's verdict records the stand-in.

### Operator decision, 2026-11-23, B0-33's agent line at 110 a second

> "Set B0-33's agent line to 110/s and record it in FRAME"

B0-33's read-memo set kept two runs, mrB and msA, which admitted 107.3 and 106.8 agent commands a second against the 140 line and its 90% line of 126 [measured, `tests/am1/results/b033-readmemo.md`]. The memo cut leader CPU per event by 42% and did not move that line. LM-1's seal/byte design found no leader-side lever that would (`tests/am1/results/seal-bytes-design.md`). The orchestrator recommended 110, and the operator took it:

- **B0-33's pass line is at least 110 agent commands a second admitted** (`build/BUILD-PLAN.md` and `design/DESIGN.md`, B0-33). The fail line stays under 100 a second, which reopens ref lanes, so the pass line keeps 10% above it. mrB and msA are under 110 itself; they meet it under the 90% rule (99), and the fail line still binds below 100.
- **The hosted figure is about 2,100 agents a group** at journey 9's mix, against the design's 3,000 at 150 a second (`design/AGENT-LAYER.md`, "Journeys", A1, step 11). Fleets above that on one repository wait for metadata child groups, as LM-1 already says.
- **What 110 does not change.** B0-33's other lines stand as written, including zero `suspect` reports, read as the next entry says, and the gate is still judged as the median of three runs on fresh placements. The daily spend limit, the $180 hard stop, the standing row queue, the 90% rule, and every invariant in `AGENTS.md` are unchanged.

### Operator decision, 2026-11-23, B0-33's `suspect` line counts reports that start an election

> "Get it done. Always be asking how we can move the needle and don't wait for me to approve things unless it is a large cost"

Under that direction the orchestrator settled A48, which asked whether B0-33's "zero `suspect` reports" counts every report a voter steps or only those that move a leader. A report counts toward `SUSPECT` only from two distinct colos, so one colo's reports cannot start an election by design (`decisions/DECISIONS.md`, "`Colo(0)` is `Colo::UNKNOWN`") [doc]. Every B0-33 run since `SUSPECT` had Reported rows from one colo, LAX, all refused: blB 2, pgA 2,262, pfA 8,282 and mrB 8 [measured, `tests/fanout/colos.py` on each run's `tsave`; `tests/am1/results/b033-readmemo.md`]. Read literally, the line failed every run on the edge's colo spread, not on the group.

- **B0-33's line counts `suspect` reports that start an election:** a Reported row whose verdict is `started` or `won`. Refused reports (`promised`, or any other verdict that starts nothing) are recorded beside the verdict and do not fail it. The pass and fail columns say so (`build/BUILD-PLAN.md` and `design/DESIGN.md`, B0-33).
- **Leader changes still count on their own:** zero in the window, unchanged. A report that starts an election fails the row even if no leader changes.
- **A48 is closed.** Other rows' `suspect` lines (B0-29, B0-32) are unchanged: they have not met this case.

### Operator decision, 2026-11-23, B0-33's merge-queue and refusal-shape lines

> "Get it done. Always be asking how we can move the needle and don't wait for me to approve things unless it is a large cost"

Under that direction the orchestrator settled two B0-33 lines that the three kept runs (mrB, msA, erDA) failed as worded, on edge refusal's Row B2 split (`tests/am1/results/edge-refusal.md`, "Row B2").

- **"Any merge-queue command waiting over 2 s" reads MergeQueue-class commands:** the merge queue consumer's `Build` and `QueueMerge`. B0-33 offers none. The pushes the harness logs as `merge` (the admin PAT's push to an `a1m-` ref before each PR merge) are Human class at the edge, because `admit_class` answers Agent, Bot or Human and no host path builds `AdmitClass::MergeQueue` [measured, code and erDA's trace]. Read as the Human lane, the fail column would sit under the row's own 3,912 ms Human pass line. The six such pushes over 2 s (mrB 1, erDA 5) were lane wait behind frozen agent-heavy batches: freeze wait 550 to 1,197 ms and held 116 to 858 ms, against own rounds of 0 to 380 ms [measured]. They count toward the Human line, which they pass.
- **"Every refusal in the `ng` or 429 shape" reads Agent-class refusals,** and every Human or Bot 503 must carry `Retry-After`. Admission never refuses Human or Bot in the agent shape by design. A Human 503 is unavailability: a shed read or a shard that is still `warming`. erDA's 4,669 Agent-class 503s were member sheds of the write's row read. The orchestrator cleared edge refusal's design for code: a shed row read for an Agent-classed write answers the 429 shape, as the advert refusal already does on those routes, and a plain PAT or a Bot App is untouched. Its 215 upload-pack `warming` 503s carried no `Retry-After`, so they still fail the line until the edge adds one, after a GHES byte-diff check.
- **What does not change.** The 3,912 ms Human line, the 110 agent line, the median of three runs, and every other line stand. The home git shard's catch-up lag, which made merges answer `warming` after `MERGE_WAIT` on all three runs and on B0-32's m3fk2B, stays open as a fix of its own.

### Operator decision, 2026-11-24, BF-50's "every API token revoked" reads the install's own tokens

> "Get it done. Always be asking how we can move the needle and don't wait for me to approve things unless it is a large cost"

Under that direction the orchestrator settled how graft-m6a's BF-50 rows read "Lose site A with every API token revoked" (`build/BUILD-PLAN.md`, M6-WP1). The account token the harness runs on cannot be revoked and re-created from inside the account, which is why B0-19 was skipped ("Operator decision, 2026-10-29, B0-19 and pushes over the plan limit").

- **Revoked:** every token the install holds. That is `graft-ops`' `DEPLOY_TOKEN`, minted and revoked before the loss so `graft-ops` holds a dead token through both rows, and no Worker on the install holds any other.
- **The harness's own token** only reads logs, cost and script versions from the loss until the restore, and deploys nothing. Each row records every script's version list unchanged across that span (BM-6's "no script version is created").
- **What the row then shows:** replacement and recovery need nothing from the Cloudflare API, because the executor key, the Workflows coordinator and the members do all of it. That is the claim the line exists for (`design/DESIGN.md`, "Downtime").
- **What it does not show:** that the account's own control plane being unreachable changes nothing. That stays B0-19's question, and B0-19 stays skipped.

### Operator decision, 2026-11-24, AM1 closed and the runner account stands in as the agents account

> "Use the runner account as the agents stand-in, and close AM1 in BUILD-PLAN"

- **AM1 is closed.** LM-1 is met, so AM1-WP6 is met (`build/BUILD-PLAN.md`, AM1-WP6, "State (2026-11-24)"). B0-33, the last open row, passed on the h1 set's median plus the closing run clA. B0-32, B0-33 and B0-34 are met on the lead's rulings under the operator's direction of 2026-11-23, and the operator accepted those rulings by closing AM1.
- **The runner account is the agents account for test installs** until go-live: `graft-agents-front`, the controller, its `graft-ops` and its Sandboxes for AM3's hosted rows (`build/BUILD-PLAN.md`, AM3-WP1). Its spend counts toward `graft-m4a`, as the runner account's does, under the same $40 install cap.
- **What it does not test.** The runner account also holds `graft-runners` and the vault stand-in, so the agents account is not isolated from Actions runners or the vault as `design/AGENT-LAYER.md` ("Failure modes", "Deployment modes") requires in production. A production install still gets its own agents account; each AM3 hosted verdict records the stand-in.

### Operator decision, 2026-11-24, AM2 closed

> "Yes close AM2"

- **AM2 is closed.** LM-2 is met, so AM2-WP4 is met (`build/BUILD-PLAN.md`, AM2-WP4, "State (2026-11-24)"): the MCP row (L0-08 on m3fa2 and m3fa3), the swap-back of a bad `graft-mcp` at 1% with the API blocked (R47 row r1 on graft-m4a), and L0-15's `AgentGate` half (42 of 42 on graft-m3f).
- **What stays open, not as gate lines:** R47's 100% hold for `FrontRoll` and `McpRoll` is in code and is read hosted on the next `McpRoll` row on graft-m4a; R47's `OpsRoll` and `ControllerRoll` gates stay pending; A51 lands with AM3-WP1's controller (`decisions/OPEN-QUESTIONS.md`).

### Operator decision, 2026-11-24, M5 closes after BF-46's new rows, and M4 holds for cache, artifacts, and OIDC

> "Do your recommendation: close M5 after BF-46's rows pass, hold M4 for cache, artifacts and OIDC"

- **M5 closes when BF-46's hosted rows for the five rotations R45 added pass** (`SshHostKeys`, `McpAppKey`, `McpClientSecret`, `InsightsAppKey`, `SecretsWrapKey`; `build/BUILD-PLAN.md`, M5-WP6). Every other M5 row is met. The lead closes M5 in BUILD-PLAN once those rows pass, with no further operator decision. Known limits, not gate lines: `McpAppKey` and `InsightsAppKey` have no reader yet, so their rows read the probe and the switch only; BF-47 ran with the runner account as the vault account and a minimal Worker as the Workflows script (R10); BF-49's hosted revocation was pulled by `pull.py`, not the vault Worker; BM-5's revocation clause moved no pinned script.
- **M4 stays open until `actions-cache`, `actions-artifacts`, and `actions-oidc` each have a gate row in M4-WP3 and it passes hosted** (`decisions/OPEN-QUESTIONS.md`, F116). Every M4 row written today is met. `graftyard actions import` and a hosted read of `GITHUB_TOKEN` minting stay known limits, not gate lines.

### Operator decision, 2026-11-25, graft-m6a's total spend rises to $70

> "Raise graft-m6a's total to $70"

- **graft-m6a may spend at most $70 in total since it was created**, up from the $40 in its approval (`tests/m6/results/m6-wp1.md`). Its $20 a UTC day stays, and so do each row's stops. At the raise the install had spent $31.35, and m6aL2 plus BM-6's journey 5 drill were estimated to take it to about $55 to $60.

### Operator decision, 2026-11-25, M4 holds for GitHub Actions parity

> "If I told you I want as close to GitHub spec as possible within reason, with a few reasonable caveats, what would you do here?" … "Go with that plan: record it in FRAME and start the work"

- **M4 stays open until BF-72 to BF-78 pass hosted**, beside BF-69 to BF-71, which passed (`build/BUILD-PLAN.md`, M4-WP3). They close the gaps a workflow or trust policy written for GitHub would hit:
  - BF-72: reusable workflows (job-level `uses:`, `with:`, `secrets: inherit`, outputs), and `job_workflow_ref` naming the called workflow (`decisions/OPEN-QUESTIONS.md`, F118);
  - BF-73: the OIDC claims `actor` and `actor_id` (F120), `run_number` (F119), `head_ref` and `base_ref` (F121), and the `sub` customization routes (F122), each read by a relying party's trust policy;
  - BF-74: an install edge on a custom hostname in `graftyard.dev`, with `graftyard oidc bic-rule` applied and the Python-urllib JWKS fetch read before and after (F130);
  - BF-75: the artifacts REST routes, the zip, `gh run download`, delete, and per-artifact `retention-days` (F131);
  - BF-76: `upload-artifact@v4` and `download-artifact@v4` through the `graftyard-actions` forks and the pin map (`design/SHARED.md`, "Actions");
    - Ruled by the operator (2026-11-25, "Build the full annotation so it matches GHES exactly"): an unapproved SHA pin fails exactly as on GHES, with the pin-map annotation on the job's check run, not only an error at job setup.
  - BF-77: a repository delete that drops its cache entries (F125's cache half), and a hosted read of `GITHUB_TOKEN` minting and its `permissions`.
  - BF-78, added by the lead under this decision (2026-11-25): `on: push`. `ActionsTrigger` starts runs only for `pull_request` and `merge_group`, and the edge only for `workflow_dispatch`, so a workflow on `push`, the most common trigger, never runs, though `design/SHARED.md`, "Actions", has a push entry start a run. BF-73's second run is a `workflow_dispatch` run until then.
- **Known limits that stay, not gate lines:** the `x5t` header (F123: AWS, Vault, and MinIO select keys by `kid`); `graftyard actions import`; an unapproved SHA pin to `upload-artifact@v4` failing until an org admin approves the pin map, as on GHES; and `FormatsEnable` of the Actions formats on a test install (F124).
- **Cost:** the code is $0. Each hosted row runs on graft-m4a with a stop of at most $3, inside its $40 a UTC day; `graftyard.dev` is the Pro zone the vendor already has, so the custom hostname adds no paid product.

### Operator decision, 2026-11-26, M4 closed

> "GO, close M4"

- **M4 is closed.** Every M4-WP3 gate row the 2026-11-25 parity decision named passed hosted on graft-m4a: BF-69 to BF-71 (2026-11-25), BF-72 to BF-75 and BF-78 (2026-11-25 to 26), BF-77's delete half and its token half on the rerun (2026-11-26 06:42Z), and BF-76 in r1 and r2 (2026-11-26 10:24Z) (`build/BUILD-PLAN.md`, Milestone 4, "State (2026-11-26)"). Every acceptance row in M4-WP1 to M4-WP6, BM-4 included, was already met hosted.
- **What stays open, not as gate lines:** the `x5t` header (F123); `graftyard actions import`; `FormatsEnable` of the Actions formats on a test install (F124); and F136's two gaps in the pull-request list (`long-running` without GHES's age limit, and the schema's non-null label description).

### Operator decision, 2026-11-26, a model key for LM-3's real-harness kill case

> "Let's do it. What paid key do you need"
>
> "Instead of an Anthropic key can you use the same url amp is configured for and I can give you the key for it"
>
> "It uses sonnet class but the name of the model might be different, try different ones after taking my key"

- **LM-3 runs its real-harness case.** "A Sandbox killed mid-task resumes" (`build/BUILD-PLAN.md`, AM3-WP1) passed on the scripted harness. Its real-harness case now runs as its own hosted row: 10 in-repo tasks under Claude Code, each Sandbox killed once at a random point, under the same Pass and Fail.
- **The model endpoint is the operator's token proxy, not a new Anthropic account.** The operator's workspace already reaches models through `https://token-proxy.workinprogress.dev`, and he supplied a key for it, stored as the project secret `TOKEN_PROXY_KEY`. On 2026-11-26 the proxy answered Anthropic's Messages API at `/v1/messages`, with `x-api-key` or `Authorization: Bearer`, streaming, and Anthropic's `usage` block, for `claude-sonnet-5-5`, `claude-sonnet-5`, `claude-sonnet-4-6` and `claude-sonnet-4-5-20250929` [measured]. The row uses `claude-sonnet-5-5`. The key reaches only test installs, through the controller's `MODEL_KEY` Secrets Store binding on the runner account, and the route's model arm points at the proxy's host. The Sandbox never holds it (`design/AGENT-LAYER.md`, A3 step 5). The secret is deleted from the store and from the project when the row's results are in, and the operator rotates the key. Model tokens count against the stop below, not against the Cloudflare daily limit.
- **Stop:** $25 in model tokens, counted by the row from each response's `usage` at Anthropic's list price for the model, because the proxy has no provider-side limit we can read. Add $3 on graft-m4a and the runner account. The row starts only after AM2's in-repo row tears down, and after the controller sends the key in the `x-api-key` header.

### Operator decision, 2026-11-30, BM-6's span may spend $13

> "Yes to both: $13 for BM-6, and count kills separately for B0-24a"

- **BM-6's journey 5 span on graft-m6a stops at $13, not the standing $10**, for this span only. graft-m6a's $20 a UTC day and $70 total stay. The span had spent $7.04 by 13:05Z, and one container on the faulted site answers 503 to every teardown until the fault lifts. With it, restore2 and `home` projected to about $11.2 against $10, so without the raise "groups return home" would go unread (`tests/m6/results/m6-wp1.md`).

### Operator decision, 2026-11-30, B0-24a counts sessions cut by a kill separately

> "Yes to both: $13 for BM-6, and count kills separately for B0-24a"

- **B0-24a's 99.9% line is read on the sessions not cut by a kill.** A `destroy()` kill ends every session in flight on the killed front, which puts a floor of about one failure per kill under the rate as written (`tests/m6/results/m6-wp2.md`, "What the gate can reach with clean kills"). A session is in the kill class when it was on the killed front, failed with a kill-shaped error, and ended within 1 s of the kill. The kill is timed with the median of its own and its two neighbours' clock offsets, and no kill counts more sessions than its front reported open. Every other failure counts, F170's included. Results show the reading as written beside it.
- **Lost pushes still fail the row**, whichever class cut them.

### Operator decision, 2026-12-01, F173's boot resume removed after the graft-m3f loop

> "Show me the cause before any site day" and "make sure $7/hr spend is stopped", then "Approved: remove the boot resume, site day on m3f once it passes"

- **The incident.** B0-24a's d2 site day on `graft-m3f` (from main `61df3690`, 2026-12-01 00:15 to 00:35Z) started a loop of Durable Object work with no client: about 1,900 site-a `Member` objects alarmed every 61 s, DO requests rose from about 25 a minute to 61,000 to 66,000 a minute, and the install spent about $3 at up to $7/h. The lead rolled the three site scripts back to d1's versions through the deployments API at 01:10:55Z, and the requests fell to baseline within 2 minutes (`tests/m6/results/m6-wp2.md`, "B0-24a d2, the stop row, and the m3f incident").
- **The cause.** F173's boot resume (`013d652a`): a restored leader resumed its stored term, appended noops, armed its fold alarm, and was woken by that alarm after eviction to resume again. Each noop commit put its chain in the export feed's next round, whose `/status` woke more idle groups (`decisions/DECISIONS.md`, "`no-boot-resume`").
- **The decision.** The boot resume is removed. F173's resume on a follower's ReadIndex and rule 12 stay. A reads-only group loses the 2.7 s restart protection the boot resume gave (26 of 64 sim seeds raise the term again). The next site day on `graft-m3f` runs from the fixed main, and no row runs on it until 15 minutes pass the loop gate.

### Operator decision, 2026-12-01, B0-24a's gate stays as written, and graft-m6a's total rises to $75

> "Yes go ahead in both"

- **B0-24a's gate stays as written: a session one client retry would have saved still counts as failed.** The background banner timeouts of d1 and d4 trace to a dead band of client source ports, 51001 to 51020, upstream of the client host, not to Graftyard or Spectrum (F177 in `decisions/OPEN-QUESTIONS.md`; `tests/m6/results/m6-wp2.md`, "The F177 echo probe"). The harness reserves that band and logs each session's source port, and B0-24a reruns from main with it once the ports-reserved confirmation probe ends clean. d1 and d4 stay NOT MET as recorded.
- **graft-m6a may spend at most $75 in total since it was created**, up from $70, so the restore can bring its groups home and F165's restart-window fix (`a826cf3a`) is proved in a fault window. At the raise the install had spent $66.06, and its groups were on the spare with site A drained after the F165 and F168 cell (`tests/m6/results/m6-wp1.md`). Its $20 a UTC day and each row's stops stay.

### Operator decision, 2026-12-02, the edge-refusal revisit waits until after Milestone 6

> "Defer it until after M6; finish d5 and run d6 first"

- **No work on revisiting `edge-refusal`'s advert (A50 in `decisions/OPEN-QUESTIONS.md`) until Milestone 6 closes.** B0-24a's d5 record and its d6 rerun come first. The revisit needs its own B0-33-shaped row on `graft-m2b` and is a candidate for AM4.

### Operator decision, 2026-12-02, B0-24a's d6 row may spend $20

> "Yes take $20"

- **B0-24a's d6 row on `graft-m3f` stops at $20, not the standing $10**, for this row only, counted from its site day's start (02:06:37Z). By 04:32Z it had spent $0.68, at about $0.52 an hour with three git shards and three SSH fronts up all day, so $10 would have stopped the load near 22:30Z, about 19 h in and short of the 24 h the gate reads. The full 24 h projects to about $12.5 (`acctcost.py`, `prefix_usd`). graft-m3f's $40 a UTC day, the account's $180 hard stop, and the row's other stops stay.

### Operator decision, 2026-12-03, transactional email in Milestone 7

> "Add to M7. Make sure they are beautifully styled emails with react-email and on brand"

- **Email is built in Milestone 7, as M7-WP9** (`build/BUILD-PLAN.md`): notification email for pull requests, reviews, issues and comments, reply-by-email, and account email (signup verification, password reset, sign-in and key notices, and invitations by email). `design/DESIGN.md`, "Stack", has listed Email Sending and Email Routing from the start, but no milestone scheduled them, and M4 closed without them.
- **Every message is a React Email template, on brand with graftyard.com.** It uses the site's logo, palette, and type, has a plain-text part, and has a dark variant where the client supports one. BF-81 renders each template in Gmail, Outlook, and Apple Mail, light and dark.
- Mail stays off every core path, as "Stack" requires. The cost is the design's existing "Email Sending" line, a product already in "Stack", so this adds no new paid product.

### Operator decision, 2026-12-03, the plan's gaps get homes

> "Yes, add all three packages and place the rest as proposed"

- **The finding.** Three read-only audits compared `design/DESIGN.md`, `design/SHARED.md`, and `design/AGENT-LAYER.md` with `build/BUILD-PLAN.md` and the code. Many items the design specifies had no work package and no gate row. Most were marked "not yet" or "deferred" in a milestone that then closed on gate rows that never tested them (M1 to M4). The audit is in the thread's artifact "Graftyard: what the plan is missing (2026-12-03)".
- **Three new packages, each with a gate row:**
  - Launch sign-in, M7-WP10 (BF-82): real OAuth web and device pages (F55), and TOTP, WebAuthn, and recovery codes.
  - Milestone 2 surfaces left open, M7-WP11 (BF-83): `raw-content`, `rest:git` objects, the `CODEOWNERS`, last-push, and signature merge rules that refuse every merge today, GPG keys, and the GCM clone oracle.
  - Operations, M7-WP12 (BF-84): object and blob GC, `graft-ops`'s Cloudflare API crons, Analytics Engine counters and SLO data, Basin SLO tables, paging on `PAGE` lines, and the bucket readiness probe.
- **The rest, placed as proposed:**
  - M7-WP13 (BF-85): the admin console behind Access, the `SiteAdmin` bypass (F54), and undelete.
  - M7-WP14 (BF-86): SAML, SCIM, LDAP, and managed users; residency rules for forks and transfers; per-tenant caps and per-agent-token rate limits; and the T1 surfaces `rest:deployments` with environment approvals, the container registry, `rest:markdown`, reaction writes, and ARC.
  - AM3-WP6 (LF-19): the agent-layer items. These are GraphQL agent assignment, agent App key rotation, the agent audit fields, test-before-push, per-org agent concurrency caps, the agent ruleset template, the provenance and agent media-type fields, vendor agents (A2) on real code, and the `ControllerPointer` hold.
  - M7-WP3 builds the managed agents account per cell, and M7-WP5 builds the evaluation install's agent parts.
  - M7-WP17: repository repair (`RestoredTo`, `ResetTo`), placed by the lead (T-01a17bda) on 2026-12-08 under this decision as a design item the plan missed. `design/SHARED.md`, "Repository repair, tombstones, and retention", specifies both and no package built them: B0-28 passed on M0-WP8's prototype only, and BF-63's hosted half waits on `ResetTo` (`decisions/OPEN-QUESTIONS.md`, F269).
- **No milestone reopens.** M1 to M5 stay closed; their leftovers are now M7 and AM3 work. AM3 and M7 now gate on these rows. Each hosted row keeps the standing caps: $10 a row and $40 an install per UTC day.

## Four Cloudflare questions still carry the run's defaults

The run asked these on 2026-10-26 and adopted a default for each. The operator's numbered answers match the agent-layer list in content, so these four stay unanswered [inference]. Each default is the run's choice, not the operator's. `decisions/DECISIONS.md` and `design/DESIGN.md`, "Open questions and risks", track them.

1. May Graftyard run workerd plus Docker on non-Cloudflare hardware for (a) a read-only lifeboat, (b) evaluation, (c) production? Default: yes, yes, no. Self-hosted then means the customer's own Cloudflare account, and the lifeboat is the only off-Cloudflare component in production (`design/DESIGN.md`, "Deployment modes").
2. May managed users get a lifeboat on vendor hardware for Cloudflare-wide outages? Default: no, so managed has no service during one (`design/DESIGN.md`, "Tradeoffs accepted").
3. Is a home-grown Raft over Durable Objects acceptable as the commit point? Default: yes, gated by Milestone 0's 48-hour linearizability run, with Cloudflare arena candidate 1 as the fallback (`design/DESIGN.md`, "Synthesis decision").
4. Should BYOC require the Enterprise plan? Default: no. Pro carries 100 MB HTTPS pushes and Business 200 MB, and pushes over 200 MB need Enterprise.

## Out of scope

These are outside what Graftyard builds. Each one names where the design says so.

- The AWS design. It is a summarized alternative, and `alternatives/AWS.md` names the conditions under which it would be the better choice.
- Production on workerd or any non-Cloudflare hardware. workerd runs only the lifeboat and evaluation installs, unless the operator answers question 1 above otherwise (`design/DESIGN.md`, "Deployment modes").
- A writable lifeboat (`design/DESIGN.md`, "Alternatives considered"), and any lifeboat for managed mode under the current default (`design/DESIGN.md`, "Deployment modes").
- Workers KV, D1, Artifacts, K2, and any product that `research/cloudflare.md` does not list, such as AI Gateway (`design/AGENT-LAYER.md`, "Alternatives considered").
- A GPUI native app at launch (`design/SHARED.md`, "Frontend and native app").
- Any agent surface under `/api/v3/agents/*`, and any new webhook event for agents that GHES clients would see (`design/AGENT-LAYER.md`, "Alternatives considered").
- Ref lanes for agent prefixes, a coordination Durable Object per repository, and a WebSocket feed (`design/AGENT-LAYER.md`, "Alternatives considered").
- Surfaces whose tier is Out in `design/SHARED.md`, "Surfaces, tiers, and oracles".
- Pricing for an Enterprise contract, Actions runner compute, and the Sandbox compute and model tokens of Graftyard-run agents. The cost tables state these exclusions (`design/DESIGN.md`, "Cost").

### Operator decision, 2026-12-03, M6 closed

> "GO, close M6 and start on F182"

- **M6 is closed.** Every M6 gate row passed hosted: BF-50 and BM-6 on graft-m6a (2026-11-27 to 12-01), BF-51, BF-52, BF-53 and B0-24d, and B0-24a on the Spectrum ingress, MET by the FRAME rule on d6 (graft-m3f, 2026-12-02 to 03): 99.951% of 28,675 sessions with kills apart (99.777% as written), 143 kills, and 9,535 of 9,535 acknowledged pushes in the log (`build/BUILD-PLAN.md`, Milestone 6, "State (2026-12-03)"; `tests/m6/results/m6-wp2.md`, "B0-24a d6").
- **What stays open, not as gate lines:** F182, upload-pack answers that reached git with their bytes corrupted in 5 of d6b's sessions, all through site a's shard, each refused by git; it is a correctness item and comes first. Then F179 and F180, the SSH key-lookup budget and the 90 s stall, and the edge-refusal revisit (A50) the 2026-12-02 decision deferred until after M6. F165 and F168 passed on 12-01.

### Operator decision, 2026-12-04, mail clients, Zero Trust and the vault account

> "skip the three email inbox email check. I enabled Zero trust. I created a separate vault account i just need to give you a token for"

- **BF-81 drops its mail-client half.** BF-81 no longer reads each template in Gmail, Outlook and Apple Mail. The templates' check is the Chromium render of both colour schemes (`web/emails/shots.sh`), and the rest of BF-81 (verification, reset, sign-in notice, invitation, plain-text links) stands. F213 is closed by this decision, not measured: how Gmail and Outlook for Windows render dark mode stays an [inference].
- **Zero Trust is on in the test account.** F233's Access application on `/api/graftyard/v1/admin/*` can be built on its own GO. Access is free under 50 users (`research/cloudflare.md`).
- **The vault has its own account.** It replaces the runner account as the vault account for test installs (the 2026-11-23 decision above). Its token is the project secret `CLOUDFLARE_VAULT_API_TOKEN`, and its account id is `CLOUDFLARE_VAULT_ACCOUNT_ID`. It is on Workers Paid. Its spend counts toward the account-wide limit, not toward `graft-m4a`. BM-7's self-hosted install uses it.

### Operator decision, 2026-12-04, R2 in the vault account and no more test accounts

> "R2 is activated. no more cloudflare test accounts, use what we have"

- **R2 is on in the vault account.** BM-7 and M7-WP7's restore rows can create buckets there (read back with the vault token: `GET /accounts/{id}/r2/buckets` answered success).
- **No more Cloudflare test accounts.** Test rows use the install account, the runner account and the vault account only. A row whose design needs a fourth account, such as BF-9's managed-cell half with each cell in an account of its own (`decisions/OPEN-QUESTIONS.md`, F284) or managed mode's agents account per cell, runs on these three or is met by its local bed, with the gap recorded.

### Operator decision, 2026-12-06, AM3 closed

> "GO, close AM3 and update the site"

- **AM3 is closed.** Every LM-3 clause has passed on a hosted test install (`build/BUILD-PLAN.md`, AM3-WP5, "State (2026-12-06)"; `tests/am3/results/lm3-gate.md`): A3 end to end in both modes, prompt-only tasks included (fork rows fh9 and fh10 on graft-m4a, 2026-12-05), the task rules row (L0-14), containment (L0-02), ceiling (L0-03), agent CI (L0-04), a Sandbox killed mid-task resumes, and a bad controller at 1% swaps back. The provenance row, L0-10, passed at BM-7 on graft-m7r2 (2026-12-05, `tests/m7/results/m7-wp7-l010-m7r2.md`): 10,000 agent commits, and all 10,528 expected commits resolve to the same session or pull request before and after the vault restore.
- **What stays open, not as gate lines:** the hosted reads that ride later rows (F326 on the next graft-m4a edge day, A57 after an edge day), F200 as a known gap, F146's verdict pass-through in AM4-WP2, managed mode's agents account per cell in M7-WP3, and F309, the Spectrum zone's one TCP app, which belongs to BM-7's SSH line, not to AM3.

### Operator decision, 2026-12-06, F309 through a graft-m3f window

> "F309: use a graft-m3f window, no second zone"

The lead brought the operator F309's three options for BM-7's SSH line. The zone's one TCP Spectrum app is production's `ssh.graftyard.dev` on graft-m3f. A second app was refused with 11034 on `tcp/22` and on `tcp/2222` (`decisions/OPEN-QUESTIONS.md`, F309). The options were a graft-m3f window, a second Pro zone, or carrying the line open. The operator chose the window.

- **A graft-m3f SSH window is allowed for BM-7's SSH line.** For one short planned window, `ssh.graftyard.dev` may point at a test install's edge, then go back to `graft-m3f-edge`. The app is repointed in place (`PUT`, `graftyard ssh spectrum`'s rewrite), never deleted and created again, so the zone's one `tcp/22` slot is never given up. The revert runs on any exit, a clone through `ssh.graftyard.dev` against graft-m3f proves production SSH is back, and the window needs the lead's GO, which sets its time and stops. This narrows "Operator decision, 2026-11-20, SSH on Cloudflare only" for that window only: the hostname still depends on graft-m3f, and `workers/site/sshguard.mjs` still guards it.
- **No second zone.** BM-7's SSH line does not get a second Pro zone or any new paid product.
- **The plan:** `tests/m7/results/f309-window-plan.md`.

### Operator decision, 2026-12-06, BF-62's full row, G12, F309's time, Okta and F329

> "1a. 2a. 3 time zone is good skip the optional copy. 4. I have signed up and have an instance at integrator-9129834.okta.com. Prompt me for whatever you need access wise. 5a."

The lead brought the operator five open calls (this thread, 2026-12-06).

- **BF-62's full-size row waits for the calibration row.** WP4's $8 calibration row on `graft-m7cal` prices it; the lead brings the operator a firmer cost, and the full row runs only on the operator's approval of that number (`tests/m7/results/m7-wp4-bf62.md`, "BF-62 after the verdict").
- **G12, reading (a).** BF-62's `MetaHalf` clause reads as: every row the split moved reads from the child the same as it read from the parent before the split, with zero missing or doubled, checked across the whole table and within 60 s. No per-entry halves are built (`decisions/DECISIONS.md`, "A split moves only the text `decide` never reads" stands).
- **F309's window: Monday 2026-12-07, row from 15:00Z, window at about 16:00Z (09:00 Arizona).** The optional `~/.graft-m3f` copy is skipped, so the window's checks are the credential-free probe (`tests/m7/results/f309-window-plan.md`, option (3)).
- **Okta Integrator Free org approved** as a new outside account at $0: `integrator-9129834.okta.com`, signed up by the operator. Its API token is the project secret `OKTA_API_TOKEN`. It is used only for BF-86's SAML row (`tests/m7/results/m7-wp14-saml-row-plan.md`); the edge never calls Okta.
- **F329, option (a).** Build an operator command that checks a network's packs against its chain's log and deletes the packs no entry names, past `LOOKUP_SETTLED`. Running it on graft-m2b's five B0-33 networks follows the command's own tests and the lead's GO.

### Operator decision, 2026-12-07, BF-62's full row waits for the git data trace

> "(a) Wait for the trace, then bring me the full-row decision"

The third calibration row (`tests/m7/results/m7-wp4-bf62.md`, "Calibration row, third try") put the full row at about $180 to $220, and found the install answers BF-62's mix at about 95 commands a second, held by the branch steps' git data calls. The lead offered three options: wait for a $0 trace of that ceiling, run the full row now at the reachable rate, or lower BF-62's 300 commands a second.

- **The full row waits.** WP4 traces why `ref` and `tree` calls reach 70 to 100 s above about 95 commands a second, at $0, and brings the ceiling's cause, the lever that moves it most, and its cost.
- **Then the lead brings the operator the full-row decision** with that trace: its cost, and whether the row can reach 300 commands a second. BF-62's 300 commands a second stays as written until then.

### Operator decision, 2026-12-07, F309's window moves to the same afternoon

> "Yes, run F309 today with the window at 11:45 Arizona"

F309's two morning starts on 2026-12-07 stopped before the window, with production untouched: the source edge first deployed without its format list, and then plan-wait took two "no state/vault" errors for a stable plan (`tests/m7/results/f309-window-plan.md`, "The 2026-12-07 starts, and the whole-chain drill"). Both are fixed, and src-down now refuses an empty vault. The plan says the window's hour does not matter, because graft-m3f's SSH traffic shows no daily pattern.

- **F309's window: 2026-12-07 at 18:45Z (11:45 Arizona)**, from main with the fixes, on the same plan and stops: $3, at most 10 minutes, and the automatic revert. If the pair has not reached hold by 18:45Z, the row tears down and does not open late.

### Operator decision, 2026-12-07, F309 runs again this afternoon

> "Run it again this afternoon once the clock fix is in"

F309's third start passed the vault's first pull, but its destination failed `check.mjs`. The orb's clock ran about 65 s ahead of Cloudflare's, and `m7t.sh`'s cutoff step waits on the orb clock, so set B's writes landed before the cutoff by Cloudflare's clock and the restore rightly kept them. The product was correct. The row tore down with no window, and production was untouched.

- **A fourth start runs on 2026-12-07 once the cutoff step reads Cloudflare's clock** and the whole-chain drill passes a skewed-clock case. The window is the start plus about 105 minutes, no later than 22:00Z (15:00 Arizona), on the same plan and stops. Otherwise the lead re-slots.

### Operator decision, 2026-12-07, F309's seventh window and BF-86's LDAP directory

> "Yes, 11:45 Arizona tomorrow for the F309 window, and go with (A) for LDAP"

F309's sixth start opened its window at 22:00Z on 2026-12-07 and reverted cleanly after 28 s, but stopped at w1 on a stale head check in `f309.sh`, so the removed key's refusal (w2) and the second keep clone (w3) did not run (`tests/m7/results/f309-window-plan.md`, "The sixth start: a window, stopped at w1"). The fix is on main. BF-86's LDAP sign-in is built and passes locally against GLAuth; its hosted row needed a directory reachable from Workers' `connect()`.

- **F309's seventh window: 2026-12-08 at 18:45Z (11:45 Arizona)**, from main with the w1 fix, on the same plan and stops: $3, at most 10 minutes, and the automatic revert. The whole SSH line (w1, w2 and w3) runs in that one window. If the pair has not reached hold by 18:45Z, the row tears down and does not open late.
- **BF-86's LDAP row uses option (A): Okta's LDAP Interface** on the approved org `integrator-9129834.okta.com` (`integrator-9129834.ldap.okta.com`, LDAPS on 636). The org now serves BF-86's SAML, SCIM and LDAP rows, still at $0. If the Integrator Free plan does not offer the LDAP Interface, the row stops and comes back to the operator; a paid Okta plan is a new cost and needs the operator's approval.

### Operator decision, 2026-12-08, AM4 closed and BM-7's self-hosted row

> "1, a. 2 yes close."

- **AM4 is closed.** Every LM-4 clause has passed on a hosted test install (`build/BUILD-PLAN.md`, AM4-WP4, "State (2026-12-08)"): both predictor rows, A5 and A6 on a seeded repository, LF-11, LF-17 and LF-18. Code Mode stays off until an org turns it on.
- **BM-7's "passes the gates of Milestones 1 to 6" takes option (A).** The BM-1 to BM-6 passes on the test installs count, and one self-hosted row on a sealed install adds a release roll, a new format and short journeys, at about $3 to $5 with an $8 stop, once F247 is fixed (`tests/m7/results/m7-bm7-audit.md`). Rerunning every gate on a self-hosted install, about $25 or more over three days, is not run.

### Operator decision, 2026-12-08, BF-62 at 50 commands a second

> "Gate it at 50/s, but hold the full row until M7's other rows pass"

WP4's row (8) and its analysis (`tests/m7/results/m7-wp4-bf62.md`, "F334 row (8)" and "BF-62's 300 commands a second") showed that one leader answers BF-62's mix at about 50 to 60 commands a second on a typical host, held by each call's reads through `fresh`, so 300 a second is not reachable on this design for this mix. B0-02's 573 a second was bench commands with nothing to read.

- **BF-62's rate is 50 commands a second offered of its mix,** about 1.8 times journey 9's 27.6 (`design/DESIGN.md`, "Build order from zero", Milestone 7's rows; `build/BUILD-PLAN.md`, M7-WP4). Its other five lines stand. B0-02's 300 a second stays the commit path's throughput gate.
- **The full-size row waits** until every other M7 row has passed. It costs about $96 to $124, over the $40 install day, so the lead then brings the operator its one-row cap (about a $130 stop on one install).

### Operator decision, 2026-12-08, F309's eighth window and no waiting on the clock

> "you have my ok but you shouldn't wait if it's not dependent on time for whatever reason. do everything as soon as possible as you can"

F309's seventh start failed in the destination's bring-up on 2026-12-08: a site join answered 500, a round-trip pair went unmeasured, and genesis refused. It tore down at $0.08 with no window opened and Spectrum untouched (`tests/m7/results/f309-window-plan.md`). The driver loops let a failed `sites add` through. The guard is on main for `m7b.sh` and goes into `m7t.sh` next.

- **F309's eighth window opens as soon as the pair reaches hold**, from a main with the guard, on the same plan and stops: $3, at most 10 minutes, the automatic revert, and no window while over $2. The lifeboat-restore SSH pair follows as soon as F309 passes.
- **No work waits on a clock time unless something needs one,** such as a platform cadence, a UTC-day budget, or two rows that share the zone. Rows that share the zone coordinate directly instead of taking fixed slots.

### Operator decision, 2026-12-09, BF-62's full row at a $130 stop

> "Approve the $130 cap, start BF-62 once vault5 and row 4 pass"

- **BF-62's full-size row runs on one install with a $130 stop,** an exception to the $40 install day for this row only, as for graft-m6a's $70 and B0-24a's $20. Its plan is `tests/m7/results/m7-wp4-bf62.md`, "The full row's rate and cost": seed to about 7.0 GB a member, 50 commands a second of BF-62's mix until the leader crosses `SPLIT_AT` on its own and through the child's restore, then the slim and the whole-table `MetaHalf` check, about $96 to $124. The chain tears down on reaching $130 or on any non-zero exit. The account's $180 hard stop and the two-fail rule still apply.
- **It starts once BF-87's vault rerun (vault5) and BM-7's sealed self-hosted row (row 4) have passed,** the last other M7 rows (the operator decision of 2026-12-08, "BF-62 at 50 commands a second"). The start follows the daily budget, not a fixed clock time: most of its spend should fall in one UTC day.
- **2026-12-10, the operator on the vault condition:** "Wait for vault9 to pass, then start BF-62". vault5's later reruns carry the condition, now vault9. Row 4 has passed (attempt 7), so vault9's pass is the only gate left.
- **2026-12-10, after vault9 failed only its try rule** (33 networks went 11 or 12 passes untried, 20:49 to 21:12Z, before the strip-once fix; every other clause passed on the lead's readings): "Start BF-62 tonight under the $130 cap, run vault10 after". BF-62 no longer waits on the vault. BF-87's vault rerun moves to vault10.

### Operator decision, 2026-12-11, the lead decides BF-87, BF-62, the front and graft-m3f's site day

> "your call on all of the above."

The lead brought four questions: how BF-87's vault side closes after vault10 to vault12 failed only the try rule (`tests/m7/results/bf87-vault-budget.md`); when to build the per-group front that BF-62 needs at 50/s on 7 GB members (`tests/m7/results/m7-wp4-bf62.md`, "F354 in the bed" and "F0 to F3 and the search cut"); whether to plan a graft-m3f site day; and the site's BF-62 first-write line. The operator handed all four to the lead. The lead's rulings:

- **BF-87 is not closed with a gap.** The try rule stays as written. The vault's copies move into their own scheduled invocation with about 30 s of copy time (option (a) in `tests/m7/results/bf87-vault-budget.md`, about 3 to 4 agent days), then one confirmation row on graft-m2b under the usual $3 stop. A gap below 90% would leave a vault that falls behind a burst of owed snapshots, which is a production behaviour, not a test artefact.
- **The per-group front starts now, and BF-62's gate stays at 50 commands a second.** A lower rate would still need a full-size row of about $100 to prove, and the local bed shows the front's faster reads hold leadership where nothing else does. WP4 plans it in phases first; each phase ends in a $0 bed check. BF-62's full-size rerun waits for the front and comes back to the operator with its cost, as the $130 cap required.
- **The BF-62 first-write line stays in "Still to pass".** It has not passed: 2.7 to 4.2 s against a 2 s line.
- **graft-m3f gets a site day** for F355 (`gc-covered-promotion`), F353 and `search-diff`, all merged and not deployed. The lead approves its plan and window; it is not held for the front or the vault split.
- **Closing M7 stays the operator's call.** M7 now waits on the front and the vault split, weeks rather than days.

### Operator decision, 2026-12-13, BF-62's full rerun at a $140 stop

> "Approve the $140 stop and lift that install's $40 cap; start the BF-62 rerun"

- **BF-62's full-size rerun runs on one install with a $140 stop,** replacing the $130 stop of 2026-12-09 and, like it, an exception to the $40 install day for this row only. The plan and its cost are `tests/m7/results/f334-front-plan.md`, "The BF-62 full-size rerun": about $112 to $137, on main with the per-group front, after phase 4 on the bed.
- **It aborts itself 10 minutes into the load** (`ABORT_AFTER_MIN=10`) on more than 2 leader changes, under 90% answered, or confirm p50 over 500 ms with a `Confirm` step-down, and tears down; a failing load costs about $28 to $30.
- **A second full-size start needs the operator again.** The two-row rule applies: a failed row comes back with its analysis, not a rerun.

### Operator decision, 2026-12-13, BF-62's second full-size row at a $140 stop

> "Approve the next BF-62 row at a $140 stop, site day first"

- **BF-62 gets a second full-size row on one install with a $140 stop,** again an exception to the $40 install day for this row only. The first rerun, graft-m7full2, stopped at $40.23 when every git ref update timed out behind callers that had already given up (`tests/m7/results/f334-front-plan.md`, "The BF-62 full-size rerun on graft-m7full2"). The plan and its cost, about $107 to $138, are in the same file, "The next row: plan and cost".
- **A site day comes first,** so the git container image with `gone-validate` ships before the seed (`AGENTS.md`, Invariants).
- **It aborts itself 10 minutes into the load** (`ABORT_AFTER_MIN=10`), and the in-chain rolling guard tears it down on any 10-minute window with more than 4 leader changes, under 85% answered, a `Confirm` trip with p50 over 500 ms, or `PATCH git/refs` p50 over 10 s.
- **A third full-size start needs the operator again.** The two-row rule applies: if this row fails on the same cause, it comes back with its analysis, not a rerun.

### Operator decision, 2026-12-14, BF-62's restart on graft-m7full4 at a $140 stop

> "Approve the restart on graft-m7full4 at the $140 stop"

- **BF-62's full-size row restarts on graft-m7full4 with a $140 stop,** again an exception to the $40 install day for this row only. graft-m7full3 seeded 7.02 GB members and then tore down before its load, about $24 spent, when the orb's IPv6 route failed the hook-sink read in `before`. The gate never ran, so that start does not count as a failed row of the gate. The harness fix is on main at `a8b83768`: every chain Node process dials IPv4 first, and a missing sink read reports "no baseline", never a pass.
- **The row's plan, guard and abort stay as in the 2026-12-13 decision:** a site day first, `ABORT_AFTER_MIN=10`, the in-chain rolling guard, and teardown on any non-zero exit.
- **Another full-size start needs the operator again.**

### Operator decision, 2026-12-14, BF-62's full-size rows start without asking

> "Just start the new runs when done"

- **Each BF-62 full-size row now starts as soon as its fix and its $0 bed check pass,** without coming back to the operator first. Each row keeps a $140 stop, an exception to the $40 install day for that row only, with a site day first when the image changes, `ABORT_AFTER_MIN=10` and the in-chain rolling guard.
- **The account's $180 hard stop still holds,** so at most one full-size row runs per UTC day.
- **A row that fails on the same cause as the row before it stops the series:** the lead brings the analysis and a fix before the next row, and reports each row's result and spend to the operator.

### Operator decision, 2026-12-14, graft-m7full5 at a $160 stop

> "Raise the stop to $160 for graft-m7full5"

- **graft-m7full5, BF-62's next full-size row, stops at $160** instead of $140, again an exception to the $40 install day for this row only. Its price from graft-m7full4's measured rates is about $135 to $151, so a $140 stop would likely cut it during the restore or the slim. The rest of the 2026-12-14 standing decision holds: it starts on its own at 00:01Z on 2026-12-15, after its site day, with `ABORT_AFTER_MIN=10` and the in-chain rolling guard.
- **The account's $180 hard stop still holds** for that UTC day. The row's salvage step, which saves the split's moved-row evidence before teardown, fires at $152.

### Operator decision, 2026-12-14, graft-m7full5 starts now

> "no more waiting. just get it DONE"

- **graft-m7full5 starts at once on 2026-12-14** instead of at 00:01Z on 2026-12-15, with its $160 stop. That waives the one-full-row-per-UTC-day rule, and the account's $180 hard stop and $200 limit, for 2026-12-14 and this row only: the day already carried about $65, so it ends at about $205 to $225.
- **Every later day returns to the $180 hard stop and the $200 limit.**

### Lead ruling, 2026-12-15, graft-m7full7 at a $150 stop

- **graft-m7full7, BF-62's next full-size row, starts at once on 2026-12-15** from main `86ad67e3`, whose placement gate moves a home or leader that seeded 15% slower than the fastest site (`tests/m7/results/bf62-m7full6.md`). graft-m7full5 and graft-m7full6 shed at the leader's admission on slower hosts; the gate is the fix the two-row rule asked for.
- **Its stop is $150 and its salvage fires at $142,** so the UTC day, which already carried about $29 from graft-m7full6, stays under the account's $180 hard stop without an operator waiver. The 2026-12-14 one-row-a-day rule exists for that stop, so a second row inside it follows the operator's "no more waiting".
- **If it moves leadership to the fastest site and still sheds under 90% answered,** the limit is the leader's rate itself, and the lead brings the operator a lower row rate or more leader admission before another row.

### Operator decision, 2026-12-15, graft-m7full8 starts now

> "Start m7full8 now, waive today's $180 stop for this row only"

- **graft-m7full8 starts at once on 2026-12-15** instead of at 00:00Z on 2026-12-16, from main with `comment-by-id` (`aed0f186`, `tests/m7/results/bf62-m7full7.md`), at 50 commands/s with its $160 stop and salvage at $152. That waives the account's $180 hard stop and $200 limit for 2026-12-15 and this row only: the day already carried about $59, so it ends at about $195 to $220.
- **Every later day returns to the $180 hard stop and the $200 limit.**

### Operator decision, 2026-12-15, $500 for BF-62's full-size rows

> "yes, have $500 for this effort even. GET IT BUILT AND DONE. NO MORE WAITING"

- **BF-62's full-size rows have $500 from graft-m7full8 on,** counted by each row's final spend, graft-m7full8's included. Inside it the account's $180 hard stop, its $200 limit and the one-row-a-day rule do not hold a row back: the next row starts as soon as its fix is on main and the row before it is torn down.
- **Each row keeps its own stop of $160, with salvage at $152.** A row whose stop would carry the total past $500 does not start; the lead brings the operator the result instead.
- **A row that fails on the same cause as the row before it stops the series for a lead analysis,** as before. A fix to a new cause goes straight to the next row.
- **Days and spend outside BF-62's rows keep the $180 hard stop and the $200 limit.**

### Operator decision, 2026-12-17, BF-62 met at 90% if halfcheck passes

> "Count BF-62 as met at 90% if halfcheck passes; no more rows"

- **BF-62 is met at 90% on graft-m7full20** (main `35442d81`, `tests/m7/results/bf62-m7full20.md`) if that row's `MetaHalf` check over every moved row passes. The load ran to its own stop, 320,453 commands in 108 minutes, and 97.06% of all calls and 97.27% of metadata writes were answered. 8,503 of 311,756 metadata writes answered 503, against the gate's "no metadata write gets 503". Those are refused writes a client retries, not lost ones, so the 90% rule (2026-11-16) applies; a lost or doubled half would still fail the row.
- **No more BF-62 rows.** `cold-lapse` (main `dddc2dd1`) is measured on hedgebed only. The 503s are recorded as BF-62's gap in `decisions/OPEN-QUESTIONS.md`, beside F368.
- **If halfcheck fails, BF-62 is not met,** and the lead brings the operator the result.

### Operator decision, 2026-12-18, M7 closes after one combined sealed row, and M8 is added

> "Yes to all three: run the sealed row, close M7, add M8 and start the $0 packages"

The lead's close-out audit (2026-12-17) found two things. First, the plan ends at M7 with 192 open rows in `decisions/OPEN-QUESTIONS.md` that name no open package. Second, BM-7's self-hosted clause was recorded as passed above ("Row 4 has passed (attempt 7)") although that attempt's own logs show `seed exit 1` and `actions exit 1` (`tests/m7/raw/bm7sh-10/seed.log`, `actions.log`). Its `results` file read 0 for both, because those phases ended in the echo of the code, a harness fault fixed on main `10b4c57c`.

- **That record is withdrawn.** Attempt 7 passed the seal, the release roll and the format enable. It did not pass the journeys or the Actions job, and its edge and front rolls were committed without being judged (F349). Attempts 9 and 15 passed the front roll alone.
- **M7 closes when one combined sealed row passes.** The row runs on graft-m7h: seal, a release roll on real gates with an edge probe judging the `EdgeRoll` (F349's named follow-on, built first at $0), `FormatsEnable`, the journeys and an Actions job, all in one chain whose every step exits with its own code. It stops at $5 on the prefix and keeps the $10 row cap. The lead closes M7 on its pass and brings a failure to the operator.
- **What leaves M7 for M8.** BF-87's 35-day lock read, due 2027-01-12, becomes M8-WP2's. So does the first write after idle within 2 s: it is F302's question, not BF-62's.
- **M8, launch readiness, is the last milestone** (`build/BUILD-PLAN.md`, "Milestone 8"). It gives every open row a package, or marks it as backlog, and it ends when a paying customer could run on Graftyard. Its $0 packages start now: M8-WP1, WP2, WP3, WP4 and WP8. The 2,000-developer scale run (WP6), the production install (WP9) and the commercial and legal work (WP10) each start only after the operator approves a costed plan. The standing caps hold for every other hosted row.

### Operator decision, 2026-12-18, the version and support policy

> "Go with your defaults for all five support-policy points"

The five open points in `docs/support-policy.md` take the lead's recommended defaults:

1. **Support window.** BYOC supports the current release and the two before it (N, N-1, N-2). Self-hosted supports N and N-1. Managed supports only the current release. A release stays supported for at least 90 days after the release that replaces it ships.
2. **Version labels.** The SHA-256 release id stays the only identifier an install trusts. Every release also carries a date label, `YYYY.MM.N`, such as `2027.01.1`, for people to name it.
3. **Security notices for self-hosted.** Self-hosted operators get the notice the same day the managed fix ships, with the fixed release attached, not before managed is patched.
4. **Support channel.** One support email address. Response targets: critical (an outage, data loss, or a security issue) within 4 business hours; everything else within 2 business days.
5. **BYOC retention.** `retention=customer` keeps every release a BYOC customer ever ran, not only retire-phase releases.

### Operator decision, 2026-12-18, LR-3 takes an internal threat-model review

> "Skip the outside firm for now, use the internal review"

LR-3's review of `design/threat-model.md` is an internal adversarial review by a fresh-context reviewer that has not seen M8-WP3's work, not an outside firm. LR-3 still passes only with no open finding rated high or critical. An outside review can be added later, for example before the first paying customer, as a costed plan for the operator.

### Operator decision, 2026-12-19, the first write after idle is accepted as measured

> "Accept the 3.3 s first write and file the idle-read follow-up"

F302's 2 s line for the first write after idle is not a launch gate. The operator accepts the time M8-WP2 step 2b measured on graft-m4a with `colo-resolve` deployed: after 300 s with no request, a write on a new edge isolate takes 3.3 s at the client at the median and 8.1 s at p90, and a warm isolate 2.1 to 2.9 s (`tests/m8/results/m8-wp2-step2b-m4a.md`). Keeping groups awake to meet the line, $751 to $2,493 a month at 50 developers and $22,903 to $75,996 at 2,000, is declined. The cause left, `auth` and `resolve` each reading a group idle for minutes in 1.2 to 2.2 s, is a post-launch follow-up (`decisions/OPEN-QUESTIONS.md`, F397), not a launch item.

### Operator decision, 2026-12-19, the production install shares the test account

> "Share account."

M8-WP9's production install runs in the existing Cloudflare account "Graftyard", beside the test installs, under its own script prefix, instead of in a new install account. `graftyard.dev` stays where it is, so there is no zone or registrar move and no Pro overlap, and `ssh.graftyard.dev`'s Spectrum app moves its Worker origin from graft-m3f's edge to production's. The production vault uses the existing vault account (`CLOUDFLARE_VAULT_ACCOUNT_ID`), which stays separate from the install account as the design requires.

What this accepts: every account-scoped fault of a test row reaches production too. That includes an abuse action, a leaked or revoked account token, the shared container quota, and a bad account setting (`design/DESIGN.md`, "Tradeoffs accepted", one install account per install). The lead's guardrails:

- Every teardown and sweep refuses the production prefix.
- A test row's container load leaves production's quota room.
- Production's spend counts toward the account's $180 stop and $200 limit.
- No test row deploys to production's scripts, zone host or Spectrum app.

Moving production to its own account later is the zone move M8-WP9's first plan priced.

### Operator decision, 2026-12-20, the production install, the scale run and the soak

> "Approve the production install, scale test and soak as proposed"

Three costed plans are approved as written:

- **M8-WP9, the production install** (`tests/m8/results/m8-wp9-plan.md`). This covers step 4's in-place origin change of `ssh.graftyard.dev`'s Spectrum app to production's edge, and step 8's whole teardown of graft-m3f, 7 days after the cutover, keeping `SSH_HOST_KEY_A` and `_B`. Running cost is about $116 to $265 a month, about $15 one-time, and about $10 to $15 a year for the validation domain. Step 1 waits on the operator's five step-0 items (`tests/m8/results/m8-wp9-ben-steps.md`).
- **M8-WP6, the scale run** (`tests/m8/results/m8-wp6-plan.md`). Part 1 calibrates at 300 developers with a $15 stop on `graft-m8scale`. Part 2 is LR-6, a 6-hour peak window at 2,000 developers, with a $200 stop on the prefix for that row's UTC day. That exceeds the $10 row cap and the $40 install cap for that row and day only. The bill margin is ±25%, and N is 100 networks, as the plan proposes. On Part 2's day, no other row runs above $10. The account's $180 stop still applies unless the operator lifts it for that day; the chain stops at whichever comes first.
- **M8-WP7, the SLO soak** (`tests/m8/results/m8-wp7-plan.md`). It runs on `graft-prod` for 72 hours after M8-WP9's first site day, with a $20 a day stop on `graft-m8soak`. The soak org's identity rows stay in production as tombstones after cleanup.

### Operator decision, 2026-12-20, Cloudflare spend kept to a minimum

> "To be clear token spend for inference is absolutely fine but cloudflare spend needs to be minimized. Do as much as you can given those constraints"

Model inference has no limit. Cloudflare spend is kept as low as the remaining gates allow:

- Work runs at $0 on Cloudflare by default: native tests, local workerd beds, CI and documents. A hosted row, site day, or new script, bucket or container needs the lead's GO, and the GO names why no $0 bed can carry the row.
- Standing installs that no remaining gate uses are torn down. graft-m4a was torn down on 2026-12-20 (`tests/m8/raw/spendcut/m4a-teardown.log`). graft-m2b's site crons were removed the same day (saved in `tests/m8/raw/spendcut/`). graft-m2b stays for BF-87's 35-day read on 2027-01-12, and graft-m3f stays until M8-WP9 moves `ssh.graftyard.dev` to production.
- WP6's Part 2 scale run is held. The earlier approval stands, but Part 2 starts only once K16's cause is fixed or priced and the estimate is brought back to the operator.
- The production install and the soak still run as approved, since M8 cannot close without them.

### Operator decision, 2026-12-21, scale run shape F; production with no lifeboats

> "1, option F. 2 - can we use the same cloudflare account? also skip number 2.4, the small linux servers."

- **LR-6 runs as shape F** (`tests/m8/results/m8-wp6-plan.md`, "Part 2 under $200"): 2,000 developers at the 3× peak rate, 30 networks, a 3-hour window and a 1-hour seed, about $81 to $101 with K16's fix, under the existing $200 prefix stop and the account's $180 stop. It runs after `graft-prod`'s first site day, on a UTC day of its own. If production's analytics show that K16's fix saved nothing, the lead runs shape G instead under the same stops.
- **`graft-prod` runs with no lifeboat.** M8-WP9's step 6 is dropped, and so are step 0's lifeboat items: the two hosts, the validation account and domain, and its DNS token. With no lifeboat, nothing needs a second Cloudflare account. During a Cloudflare-wide outage, production then serves nothing, the same tradeoff managed mode already accepts (`design/DESIGN.md`, "Tradeoffs accepted", and the front door's provider-wide row). LR-9 (it serves `ssh.graftyard.dev` and passes LR-5's drill) and LR-5's drill do not need a lifeboat. R50, the lifeboat's public certificate, moves to Backlog. A lifeboat can be added later without a new install. If it is, its validation zone may live in the "Graftyard" account, with a DNS token scoped to that one zone.

### Operator decision, 2026-12-26, production's step 0 deferred; Ben keeps the key ceremony

> "Tear down graft-m1 and graft-m6a too. Defer pager and key ceremony." Then: "Let's keep this but defer for now."

- **Both step-0 items are deferred**: the pager destination with its heartbeat, and the offline key ceremony (`tests/m8/results/m8-wp9-ben-steps.md`). Nothing in M8-WP9 runs until Ben says he is ready to start production, and the lead does not ask about them before then.
- **Ben does the key ceremony himself.** The customer and release keys are generated and kept on his machine, as the plan wrote. The lead offered to generate them itself, since its Cloudflare token already reaches every resource; Ben declined. The keys are a second lock outside Cloudflare, so a leaked account token alone cannot rewrite production or its backups.
- **What waits on it**: LR-9 and LR-5's drill directly, and LR-6 and LR-7 because each runs after `graft-prod`'s first site day. BF-87's 35-day read (LR-2) and LR-10 do not.
- **graft-m1 and graft-m6a are torn down** (`tests/m8/raw/spendcut/`). graft-m6a's read-back was empty on 2026-12-26. graft-m1's last six buckets were too large to empty object by object, so each carries a lifecycle rule that expires every object and multipart upload after one day (set 2026-12-27 04:35Z); the lead's watchdog deletes the empty buckets.

### Operator decision, 2026-12-28, SSH offline until production

> "is all idle spend shut down on cloudflare?" Then: "can you shut down the ssh stuff too?"

- **`ssh.graftyard.dev` is offline.** Its Spectrum app (`tcp/22`, Worker origin `graft-m3f-edge`) was deleted on 2026-12-28, and its config is saved in `tests/m8/raw/spendcut/ssh-graftyard-dev.spectrum.json`. A stock `git clone git@ssh.graftyard.dev:...` now fails to connect. HTTPS is unchanged.
- **M8-WP9's step 4 creates the app again** with production's edge as its origin (`tests/m8/results/m8-wp9-plan.md`). The zone's one `tcp/22` slot is free until then.
- **graft-m3f keeps its scripts and the `SSH_HOST_KEY_A` and `_B` secrets**, which production binds. Its SSH front containers stop on their own an hour after their last session, and with no app nothing starts them. Its deploys no longer need `--ssh`, since no app names its edge.
- **Orphans left by earlier teardowns were deleted the same day**: graft-m1's and graft-m4a's PR-sync queues, the `graft-m7-workflows` workflows, and graft-m7s's three container applications. graft-m1's six expired buckets were deleted. graft-m3e's three pack buckets, each holding more than 1,000 small packs, carry the same one-day expiry rule from 03:27Z, and the lead's watchdog deletes them once empty.
