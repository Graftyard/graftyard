// Every milestone in build/BUILD-PLAN.md, with its state and the results that close it. The
// Status page renders all of it; the home page's status section renders the strip and the milestones under way.
// Sources: the plan's milestone status tables and work-package notes, tests/RESULTS.md, tests/am1/results/merge-p99.md,
// narrow-reads-3.md (gates 17 to 19), tests/m4/results/m4-wp1-hosted.md, m4-wp2.md, m4-wp3.md, m4-wp5.md,
// tests/m5/results/m5-wp1.md to m5-wp6.md, tests/am1/results/b033-closing.md, b034-mt19.md, b029-m3fmf.md,
// tests/am2/results/am2-wp1.md, am2-wp3.md, am2-wp4.md, tests/am3/results/lm3-gate.md, lm3-kill.md, lm3-kill-real.md,
// lm3-inrepo.md, lf7.md, lf8.md, tests/m6/results/m6-wp2.md, bf53.md and bm6-lifeboat.md, tests/am4/results/am4-wp1.md,
// am4-wp2.md and lf18.md, and tests/m7/results/m7-wp1-smoke.md, m7-wp9-bf80.md, m7-wp10-bf82.md, m7-wp11-bf83.md, m7-wp11-f264.md,
// bf85.md, m7-wp3-bf66.md, bf84-rerun.md, m7-wp6-bf65.md, m7-wp7-restore.md, m7-wp7-restore-time.md, bf86-caps.md,
// m7-wp3-managed-row.md, m7-wp3-front-content-row.md, m7-wp7-lifeboat-restore.md, m7-wp4-bf62.md, m7-wp5-bf64.md, f280-residency-hosted.md, f280-residency-rerun.md, m7-wp14-deployments-design.md, m7-wp7-l010.md, m7-wp7-l010-m7r2.md, tests/am3/results/fork-hosted-plan.md
// and lf19.md. The plan wins wherever this file is shorter or older.
export const asOf = '28 December 2026';
const row = (id: string) => ` <span class="rid">${id}</span>`;

export type State = 'done' | 'now' | 'next';
export interface Milestone {
  id: string;
  code: string;
  name: string;
  state: State;
  when: string;
  lead: string;
  groups?: { title: string; items: string[] }[];
  after?: string;
}
export const label: Record<State, string> = { done: 'Closed', now: 'Under way', next: 'Planned' };

// Written in the plan's order; `milestones` below regroups them for the strip and the Status page alike.
const plan: Milestone[] = [
  {
    id: 'm0', code: 'M0', name: 'Measure the platform and the protocol', state: 'done', when: 'Closed 31 October',
    lead: 'Measured Cloudflare and the replication protocol on prototype code before any product code. Every number the design depends on was tested here, and no test hit its fail line.',
    groups: [{ title: 'Rerun since on the production Rust host', items: [
      'Commit at 100 commands/s: 6 of 6 runs under 600 ms, p99 244 to 377 ms' + row('B0-01'),
      'Group commit at 300 and 330 commands/s: 16 of 16 runs under 600 ms' + row('B0-02'),
      'A gray site during another site\'s deploy: 235 of 235 groups moved within 20 s, 0 failed writes' + row('B0-07'),
    ] }],
  },
  {
    id: 'm1', code: 'M1', name: 'Groups and git', state: 'done', when: 'Closed 4 November',
    lead: 'Replicated groups across three sites, and git push, clone and fetch over HTTPS with stock git. Packs are stored in R2 with a clone cache in front, plus basic accounts and tokens.',
    groups: [{ title: 'Gate', items: [
      '348 of 348 client checks on git 2.39.5, 2.51.0 and 2.56.0, with a site failing in half the runs' + row('BM-1'),
      'A 24-hour chaos run lost 0 of 904,294 acknowledged writes' + row('BM-1'),
    ] }],
  },
  {
    id: 'm2', code: 'M2', name: 'Issues, pull requests and merge', state: 'done', when: 'Closed 7 November',
    lead: 'Issues, pull requests, reviews, check runs, merge and the merge queue, LFS objects and release assets, with REST and GraphQL that match GHES 3.22.',
    groups: [{ title: 'Gate', items: [
      'gh 2.102.1, git and git-lfs 3.8.0 pass unmodified against the hosted edge',
      'A merge on a newly elected leader: p99 1.36 s in its region and 1.83 s from another continent' + row('BM-2'),
    ] }],
  },
  {
    id: 'm3', code: 'M3', name: 'Identity and authorization', state: 'done', when: 'Closed 9 November',
    lead: 'Fine-grained tokens, OAuth and device flows, GitHub Apps with installation tokens, single sign-on with OIDC, collaborators and invitations, repository transfers, and read replicas (learners) for busy repositories.',
    groups: [{ title: 'Gate', items: [
      '200 of 200 revoked tokens refused on the next push, over HTTPS' + row('BM-3'),
      'Terraform\'s own acceptance test for collaborators, 6 of 6 runs' + row('BF-34'),
    ] }],
    after: 'After Milestone 3, <code>git</code>, <code>gh</code>, Terraform and Octokit work against Graftyard unchanged, at human scale.',
  },
  {
    id: 'am1', code: 'AM1', name: 'Agent-scale safety and load', state: 'done', when: 'Closed 24 November',
    lead: 'What the host needs to carry hundreds of AI coding agents safely on one repository. Every feature is built, and the gate passed at 500 and at 5,000 agents on one repository, with people still merging beside them.',
    groups: [
      { title: 'New features', items: [
        '<b>Agent identity.</b> The host knows which commits and requests come from an agent, which vendor and kind of agent it is, and records provenance on each push.',
        '<b>Agent policy.</b> Protected paths an agent can\'t touch, a merge gate for agent changes, and per-org switches to turn agents on or off.',
        '<b>Tasks.</b> An API under <code>/api/graftyard/v1</code> to create and track agent tasks.',
        '<b>Leases.</b> An agent claims files or refs before it edits them, so two agents don\'t collide. Pushes outside the lease are refused.',
        '<b>Activity feed.</b> Agents long-poll for repository events instead of hammering the API.',
        '<b>Trust view.</b> An opt-in field that flags hidden characters and agent authors in issue and pull request text. Default GHES responses stay byte-identical.',
      ] },
      { title: 'Load handling for hundreds of agents on one repository', items: [
        '<b>Admission lanes.</b> Human and merge-queue commands always go first. Agents get a share, and past it they are refused cleanly with "retry after" instead of slowing people down.',
        '<b>Inline small packs and log archiving,</b> so one hot repository\'s log doesn\'t grow without bound.',
        '<b>Fan-out to more git cache shards</b> under heavy push load, and budgeted test merges.',
      ] },
      { title: 'The gate, on hosted test installs', items: [
        '500 agents pushing to one repository: commit p99 756 ms against 800 ms, merges p99 1,663 ms against 2 s, every API read served, and no leader change, on the median of three runs' + row('B0-29'),
        'A burst of 500 agent pushes in one second: 495 of 500 acknowledged within 5 s or refused cleanly, met at 90%' + row('B0-32'),
        '5,000 agents on one repository: 115 agent commands/s admitted against 110, human commits at p99 1,372 ms against 3.9 s, and no leader change, on the median of three runs' + row('B0-33'),
        'One 5 GB repository under that load with a warm site killed, then a hostile owner: every clone started within 5 s, human pushes p99 2.6 s against 3 s, the owner held to its share, and 0 Cloudflare API calls' + row('B0-34'),
        '500 open pull requests with the base moving 10 times a minute: Actions starts each run at p99 7.2 s against 10 s, with test merges inside their budget' + row('B0-35'),
        '1 MiB agent pushes on a repository led from another continent, then with every bucket failing: commit p99 1,834 ms against that case\'s 2 s bound, and 1,262 of 1,262 oversized pushes refused at once' + row('B0-31'),
        'The activity feed with the leader killed every 60 s: feed p99 2,954 ms between kills against 3 s, and no overlapping exclusive leases, met at 90%' + row('L0-12'),
        'Storage on a hot repository: its metadata moved to a child group under load, peaking at 7.74 GB against a 9.45 GB limit with no storage-full errors, met at 90%' + row('B0-30'),
        'Leases, refusals for six kinds of actor, the trust view on eight resources, and a byte-identical GHES default' + row('L0-11, L0-13, L0-16, LF-4, LF-12, LF-13'),
      ] },
    ],
    after: 'Three rows, B0-32, B0-33 and B0-34, are met on the lead\'s rulings, which the operator accepted by closing AM1. Clauses that need Graftyard\'s own agents move to AM3, and fleets this size on one repository stay off until metadata child groups pass (M7-WP4).',
  },
  {
    id: 'm4', code: 'M4', name: 'Webhooks, notifications, search, Actions and the web app', state: 'done', when: 'Closed 26 November',
    lead: 'Everything that reads the committed log: webhooks, notifications and search, the Actions engine and its runners, and the web app.',
    groups: [
      { title: 'Passing on a hosted test install', items: [
        'Webhooks: 12,325 of 12,325 deliveries arrived after a site was killed, none under a new GUID, and healthy hooks kept p99 1.07 s beside one timing out' + row('BF-57, BF-58'),
        'Notifications and search: an inbox rebuilt with read state kept, 10,000 stars listed, and EU documents kept in EU shards' + row('BF-5, BF-67, BF-68'),
        'Actions with an unmodified <code>actions/runner</code>: a killed runner\'s job fails at its lease end, required checks conclude after the commit path is killed, and secrets survive two key rotations while a fork pull request sees none' + row('BF-4, BF-56, BF-59'),
        'Merge queue workflows: a <code>merge_group</code> run on each queue ref built, and each ref deleted 10 s after its pull request landed or was ejected' + row('BF-37'),
        'A site killed during a 256-job matrix: runners polled the new leader\'s site 11.5 s later, and all 256 jobs ran exactly once' + row('BF-55'),
        'The web app under Playwright: every page renders with its first data in the HTML, and the live job log streams within 2 s and falls back when its relay dies' + row('BF-38, BF-61'),
        '2,500 runners polling one broker past its cap: 512 of 512 jobs succeeded, starting at p99 16.6 s against a 35 s line' + row('BF-54'),
        'Hosted runners on Cloudflare Sandboxes: 50 of 50 jobs from a cold start, never more than 20 at once under the per-owner cap, and no Sandbox left behind' + row('BF-60'),
        'The gate: an unmodified <code>actions/runner</code> ran a 2 by 4 matrix with a site taken down mid-run, and every leg finished exactly once' + row('BM-4'),
        'GitHub Actions parity: <code>actions/cache</code>, artifacts through the REST routes, the zip and <code>gh run download</code>, and OIDC tokens a cloud trust policy accepts' + row('BF-69, BF-70, BF-71, BF-75'),
        'Reusable workflows, <code>on: push</code>, the OIDC claims trust policies read, and an install on its own hostname' + row('BF-72, BF-73, BF-74, BF-78'),
        '<code>upload-artifact@v4</code> and <code>download-artifact@v4</code> through pinned forks: an unapproved pin fails as on GHES, with Graftyard\'s annotation on the check run, and passes once the pin map is approved' + row('BF-76'),
        'Each job\'s own <code>GITHUB_TOKEN</code> with its <code>permissions</code>, and a deleted repository\'s cache dropped' + row('BF-77'),
      ] },
    ],
  },
  {
    id: 'm5', code: 'M5', name: 'Release control and site days', state: 'done', when: 'Closed 25 November',
    lead: 'How a new version reaches an install: releases the customer signs, applied one site a day with the site drained first, and a pre-signed way back for every step.',
    groups: [
      { title: 'Passed on hosted test installs', items: [
        'The release group, its genesis and its keys: a genesis signed by another key is refused by the members themselves' + row('BF-41'),
        'The front door and pin-only pointers: 200,416 of 200,416 requests stayed pinned through a 601 s blackhole' + row('BF-8'),
        'The <code>graft-ops</code> executor runs every step: a rollback that can\'t read an enabled format is refused and pages, and with the Cloudflare API blocked a bad edge swaps back in 5.6 s' + row('BF-7, BF-43'),
        '<code>graft-ops</code> killed 134 times mid-rollout: every step committed once and in order, with one finish per intent' + row('BF-39'),
        'A whole release roll in order, with the vault upgraded under its own token and never an install token; the vault pulls every export endpoint, and a revoked export token is refused within 10 s' + row('BF-47, BF-49'),
        'The deploy, read and mint keys rotated under live traffic with no new script version, and 235 of 235 mints answered' + row('BF-46'),
        'Gate: a deliberately unreadable format sent to one site commits nothing, and its groups move to another site' + row('BM-5'),
        'Gate: with the vendor\'s token revoked mid-roll, the customer halts, removes the vendor key and aborts. Every site returns to the version it ran before, and a vendor-signed intent is refused' + row('BM-5'),
        'Gate: a bad <code>graft-ops</code> at 1% swaps back by its pre-signed pointer with the Cloudflare API blocked, after about 700 token mints, and returns to the last good version once unblocked' + row('BM-5'),
        'The SSH host keys, the MCP and Insights App keys, the MCP client secret and the secrets wrap key rotated under live traffic with no new script version: 0 failed SSH sessions in 47 rounds, 0 bad hook signatures, and 16 of 16 MCP logins through the switch' + row('BF-46'),
      ] },
    ],
  },
  {
    id: 'am2', code: 'AM2', name: 'graft-mcp, the remote MCP server', state: 'done', when: 'Closed 24 November',
    lead: 'An MCP server at <code>mcp.&lt;host&gt;</code> with its own sign-in and a consent page per client. Its tools cover coordination and provenance, and every text field comes through the trust view.',
    groups: [
      { title: 'The gate, on hosted test installs', items: [
        'Four MCP SDK clients, 30 of 30 calls each, with tool overhead p50 14 to 45 ms against 50 ms; 100 of 100 wrong-audience tokens refused, and a refreshed token keeps its scope' + row('L0-08, LF-6'),
        'A bad <code>graft-mcp</code> at 1% with the deploy token invalid: <code>graft-ops</code> pinned the last good version, and 119,218 of 119,218 sampled answers came from it' + row('LM-2'),
        'An approval through MCP, or by the agent\'s own requester, never satisfies the agent merge gate: 42 of 42 such merges refused' + row('L0-15'),
      ] },
    ],
    after: 'One known limit stays open: the swap-back is judged on too few requests at 1% (R47). Its fix, a held and judged 100% step, is built and gets its hosted read on the next MCP release.',
  },
  {
    id: 'am3', code: 'AM3', name: 'The controller and Graftyard-run agents', state: 'done', when: 'Closed 6 December',
    lead: 'Graftyard\'s own agents, off until an org turns them on. A controller in a separate account turns an assigned issue into a task, runs it in a Sandbox workspace whose network is closed by default, and keeps a session log for every run.',
    groups: [
      { title: 'Passed on a hosted test install', items: [
        'A Sandbox killed mid-task resumes: 10 of 10 tasks restarted in a new Sandbox from their last acknowledged push, at most 4.4 s of work lost and 20 of 20 late replays refused, with a real <code>claude</code> agent doing the work' + row('LM-3'),
        'A bad controller at 1% swaps back: its 5xx tripped the gate, and <code>graft-ops</code> pinned the last good version with the deploy token invalid' + row('LM-3'),
        'Containment: 0 of 800 escape attempts from a task\'s Sandbox got through the outbound router, and the controls still worked' + row('L0-02'),
        'Ceiling: 1,200 of 1,200 writes past a task\'s scope refused, with the App\'s shipped permissions and with widened ones' + row('L0-03'),
        'Agent CI: an agent\'s jobs start as a fork\'s would, and a job that reads secrets waits for a person\'s approval of its own head' + row('L0-04'),
        'Task rules with agents off and on, every create and cancel at the controller within 5 s; a pinned controller that held through a 10-minute release blackhole; 300 of 300 bad release entries refused; tokens scoped to the task' + row('L0-14, LF-7, LF-8, LF-9'),
        'Forks: <code>gh repo fork</code> into the base\'s network with no pack copied, a stopped fork create finished, a pull request from another network refused, and a fork\'s pull request merged at its reviewed head while a later push was not' + row('BF-79'),
        'Fork mode end to end: an assigned issue became a task in a workspace fork, with the lease on the base held by the agent and the draft pull request opened on the base from the fork' + row('LM-3 A3'),
        'In fork mode, no Sandbox starts until the workspace fork is ready, 500 of 500 pushes and mints outside a task\'s reach refused, and a pinned controller held tasks through a blocked deploy token' + row('F319, LF-9, F299'),
        'Prompt-only tasks in both modes, each opening its draft pull request on the base, and a cancelled task\'s Sandbox stopped within 2.4 s' + row('LM-3, F164'),
        'Provenance after a vault restore: 10,000 agent commits from 1,009 sessions, and every one of 10,528 commits names the same session or pull request before and after the restore into a new account' + row('L0-10'),
        'The fork-mode session URL: a reviewer who can read the private base reads a task\'s session log from the draft\'s commit, the fork stays hidden from them, and an anonymous read is refused; a prompt-only task opened its draft on the base' + row('LF-10, LM-3'),
        'Assigning the agent through GraphQL, rotating its keys with no new script version, agent audit fields, a task with failing tests pushing nothing, per-org limits, and a third-party agent end to end' + row('LF-19'),
      ] },
    ],
    after: 'Every LM-3 line passed on a hosted test install, the provenance row last, after a vault restore at Milestone 7\'s BM-7. Agents stay off until an org turns them on.',
  },
  {
    id: 'm6', code: 'M6', name: 'Region loss, SSH and the lifeboat', state: 'done', when: 'Closed 3 December',
    lead: 'Replacing a lost region\'s members with every account API token revoked, opt-in native SSH on port 22 through Cloudflare Spectrum, and the lifeboat: a read-only copy on the customer\'s own hosts that serves clones and reads when Cloudflare is down.',
    groups: [
      { title: 'Started early', items: [
        'Stock <code>git clone</code> and <code>git push</code> over SSH through Spectrum on a Pro zone, a removed key refused, and a session held 10 minutes' + row('B0-24d'),
        'SSH host keys rotated with clients learning the new set, and 20 of 20 SSH pushes from a suspended user refused' + row('BF-51, BF-52'),
        'The lifeboat: the main edge refuses its token, and it pulls the log and packs from followers with the R2 feed stopped' + row('BF-53'),
      ] },
      { title: 'The region-loss drill, 24 hours on a hosted test install (passed)', items: [
        'A site\'s members and containers failed for a day with every account API token revoked. <code>graft-ops</code> replaced them on the spare by itself: 3,169 of 3,169 groups moved, none left out, and no restore while the site was down' + row('BF-50'),
        'No script version created, and the spare read every enabled format' + row('BM-6'),
        'Every acknowledged write present: 36 of 36 register chains read back, and all 15 acknowledged pushes in a fresh clone, <code>fsck</code> clean' + row('BM-6'),
        'Groups return home: 3,169 of 3,169 back on their own sites after the fault lifted' + row('BM-6'),
        'With the main edge blocked, enrolled <code>gh pr list</code> worked against the lifeboat 5 of 5 times' + row('BM-6'),
      ] },
      { title: 'SSH through a day of front kills on a hosted test install (passed)', items: [
        '28,675 SSH sessions over 24 hours with a front killed every 10 minutes: 99.951% succeeded with the kills counted apart, and all 9,535 acknowledged pushes in the log' + row('B0-24a'),
      ] },
    ],
  },
  {
    id: 'am4', code: 'AM4', name: 'Insights, the predictor and Code Mode', state: 'done', when: 'Closed 8 December',
    lead: 'Conflict prediction between agents\' branches before a pull request exists, insights behind an agents page, and Code Mode behind an org switch.',
    groups: [
      { title: 'Passed on a hosted test install', items: [
        'The predictor found 66 of 66 textual conflicts on current tips with 0 false ones, push to verdict p95 26.2 s' + row('L0-05'),
        'The predictor\'s site stayed under half its CPU, worst minute 47.9%, and ran 0 predictions while that site led' + row('L0-06'),
        'Code Mode behind the org switch: 0 of 600 approvals and merges served through it or a token scoped to it' + row('LF-18'),
        'The insights App with both keys in the install account and none in an agents account' + row('LF-11'),
        'Overlap verdicts on a seeded repository: a check run on the second agent\'s head 3.1 s after its push, before any pull request, agent and overlap labels, and the verdict on a path-filtered feed poll' + row('LM-4 A5'),
        'Verdicts kept through a metadata child group split under load: the overlap check run reached the new head, and the verdict held' + row('LF-17'),
        'Session logs and provenance: an agent\'s session log with its verdict step, each changed line naming the session that wrote it, a provenance check run, and the commit read by an agent carrying the same pull request, sessions and sources, which a plain GHES client never sees' + row('LM-4 A6'),
      ] },
    ],
    after: 'Every LM-4 line passed on a hosted test install. Code Mode stays off until an org turns it on.',
  },
  {
    id: 'm7', code: 'M7', name: 'Breadth and modes', state: 'done', when: 'Closed 19 December',
    lead: 'Self-hosted installs and installs in the customer\'s own Cloudflare account, managed cell accounts, metadata child groups for very large repositories, a single-site evaluation mode, import from GHES, whole-install restore, and email.',
    groups: [
            { title: 'Passed on a hosted test install', items: [
        'A self-hosted install from Terraform with no vendor key, and after sealing it every deploy tool refused it' + row('M7-WP1'),
        'Email: notifications threaded within 2.4 s, 5 of 5 replies posted as comments, forged and unverified replies posted nothing, and mail held through a 10-minute sending outage arrived once each' + row('BF-80'),
        'Signup, verify and password reset links by email, each link good once' + row('BF-81'),
        '<code>gh auth login</code> through real sign-in pages, web and device flows, with TOTP, a security key or a recovery code, every replay refused, and an org\'s two-factor requirement' + row('BF-82'),
        'Renovate opened its pull request through the git object API; raw file URLs; the CODEOWNERS, last-push and signed-commit merge rules with GPG, SSH and S/MIME keys, where an S/MIME commit merged only under a root a site admin had added and only when its certificate named the committer' + row('BF-83'),
        'An admin console with audited site-admin access, and undelete of a repository, a user and an org with their history; a repository and a user still came back on day 89 and were refused on day 91' + row('BF-85'),
        'API rate limits held across 14 edge isolates on one key, each refusal a 403 with retry-after, for 20 ms at the median' + row('BF-66'),
        'Operations: deleted objects unreadable with the clone cache included, a learner placed from traffic counts, SLO points queryable, pages and a bucket health probe' + row('BF-84'),
        'Import from GHES: an archive imported with no webhook, run or notification fired, numbers, dates and authors kept, and every old id resolved' + row('BF-65'),
        'Restore from the vault to a chosen cutoff: 1,601 chains byte for byte, and a token revoked after the cutoff refused. A whole restore of 4,106 chains took 49 minutes 34 seconds' + row('BM-7'),
        'Restore from a lifeboat export after the source was torn down: 2,111 of 2,111 chains byte for byte, every write before the cutoff kept, tokens, keys, repositories and the org working, and a token revoked after the cutoff refused' + row('BM-7'),
        'Per-tenant caps: a capped account held to its limits while another account\'s pushes stayed at their baseline' + row('BF-86'),
        'Residency: every rule held, and a fork from another region pushing into an EU network left no object outside the network\'s own regions' + row('BF-86'),
        'Managed cell accounts behind a front: public rate limits with retry-after, each tenant\'s App key minting only for that tenant, a tenant whose stored keys were lost signing again 13.1 s after new ones were drawn, and a new account\'s content limit counted once at the front across two cells, refused at its 21st write' + row('M7-WP3'),
        'Deployment approvals: a job gated on a protected environment was never offered to a stock runner until a required reviewer approved it, a writer\'s approval and an admin bypass were refused, a rejection failed the run, and deleting the environment failed the waiting job' + row('BF-86'),
        'Provenance kept through a vault restore at scale: 10,000 agent commits pushed in 44 minutes, 4,114 chains restored into a new account in 41 minutes, 2,060 of 2,060 compared byte for byte, and every commit\'s session or pull request the same after as before' + row('L0-10, BM-7'),
        'Metadata child groups under load, at a scaled size: a split during 18,826 commands in 24 minutes with no comment, issue or release write refused, no storage-full error, feed cursors kept and deliveries in order' + row('BF-62'),
        'The metadata split moving its half to the child group: each member went from 422 MB to under 69 MB, and all 100 sampled rows read back from the child unchanged' + row('BF-62'),
        'The metadata split under load while its half moved, at a scaled size: 7,134 commands in 6.5 minutes, none refused with 503, no storage-full error, deliveries in order' + row('BF-62'),
        'Feed cursors kept through 30 idle minutes of the metadata group: 6 of 6 polls answered, none lost to a restart' + row('BF-62'),
        'Instance SAML against a real Okta org: a new user created on first sign-in, an existing user linked, a replayed assertion and a second user claiming the same name refused, and password sign-in back afterwards' + row('BF-86'),
        'Deployment records and statuses: a stock runner\'s environment job recorded its deployment from waiting to success, rejected and deleted runs recorded failure, all seven deployment routes answered as GHES does, and both deployment webhooks fired' + row('BF-86'),
        'SCIM from a real Okta org: Okta\'s own provisioning created a user in 27 s, who then signed in by SAML; a rename arrived in 12 s; unassigning suspended the user and cut off their token and session; reassigning restored them; an unassigned user got no account' + row('BF-86'),
        'LDAP sign-in against Okta\'s LDAP Interface: an account created on first sign-in, wrong passwords, unknown and suspended users refused alike, StartTLS and LDAPS, a certificate-name mismatch refused, and a site admin\'s suspension honoured' + row('BF-86'),
        'Paging on a managed cell: a front paged an owner\'s labels as octokit.paginate does, and pages 2 and 3 were served by the owner\'s own cell, which refused every call the front did not sign' + row('BF-9'),
        'A container registry: Docker pushed a 504 MB image in 60 s, and after deleting it locally pulled it back in 12 s byte for byte; a second push sent nothing, and a token without the packages scope was refused. The OCI conformance pull and push tests passed 49 of 49 on the local test bed' + row('BF-86'),
        'Leaving single-site evaluation mode under write load: every system group and owner moved to three sites, all 12,320 registry rows name the new sites, 18,251 of 18,251 acknowledged writes read back, and a vendor-signed move and a return to one site were refused' + row('BF-64'),
        'No failed write during the move to three sites: 13,907 of 13,907 writes answered through every step of the 59-minute move, each matched to the install\'s own request log, with writes arriving steadily throughout' + row('BM-7'),
        'Cloning over SSH from an install restored from the vault: with ssh.graftyard.dev pointed at the restored install, a kept key cloned the restored repository at its latest commit and the copy checked clean, a key added after the cutoff was refused, and the route returned to production in 39 s' + row('BM-7'),
        'Cloning over SSH from an install restored from a lifeboat export after its source was torn down: 25 of 25 chains byte for byte, a kept key cloned at the latest commit and checked clean, a key removed after the cutoff was refused, and the route returned to production in 51 s' + row('BM-7'),
        'A sealed self-hosted install keeps working, on separate rows: every deploy tool refused, and git, pull requests, an Actions job and a four-site-day release each ran' + row('BM-7'),
        'A sealed self-hosted install did it all in one run: a release rolled on real health checks, with the edge and front releases each judged on probes of the new version, seven formats turned on, the journeys and an Actions job, every step passing and nothing paged' + row('BM-7'),
        'Restoring or resetting one repository to a chosen point: done in 15 s with every member equal, including across a metadata split and a member replaced mid-reset' + row('BF-89, BF-63'),
        'The metadata split at full size, met at 90%: 320,453 commands in 108 minutes at 50/s, 97% of calls answered, and all 7,490,073 moved rows checked with none lost or doubled. 2.7% of metadata writes were refused with a retry' + row('BF-62'),
      ] },
      { title: 'Passed on a local test bed', items: [
        'Classic token scopes: tokens limited to <code>read:org</code>, <code>public_repo</code> or <code>repo</code> were each refused every call outside their scopes with the scope it needed named, a token made before the change kept its reach, and every reply matched GHES' + row('BF-88'),
      ] },
      { title: 'Gate', items: ['A self-hosted install with no vendor key passes the gates of Milestones 1 to 6, and two restores into new accounts lose no entry up to their cutoff' + row('BM-7')] },
    ],
  },
  {
    id: 'm8', code: 'M8', name: 'Launch readiness', state: 'now', when: 'Under way since 18 December',
    lead: 'Everything between a system that works on test installs and one a paying customer can run on: a production install, security fixes and review, documentation, scale and uptime over time, and every open question given an owner.',
    groups: [
      { title: 'Passed', items: [
        'Records that match the evidence: every gate row has a state and a link to its proof, checked in CI' + row('M8-WP1'),
        'Every GHES client check against one hosted install: 29 git clients, 35 gh commands, 20 Octokit calls, Terraform, and 0 of 208 byte differences' + row('LR-4'),
        'Operator tools for a whole install, run against a local install' + row('LR-12'),
        'A security review found five high-risk holes, all fixed; no high or critical finding is open' + row('M8-WP3'),
        'Deploy keys over SSH on ssh.graftyard.dev, including older git clients' + row('G32'),
        'A fresh tester installed, sealed and used a self-hosted install from the docs alone, for $1.86' + row('LR-8'),
        'A 24-hour fuzz of six sign-in and token parsers, about 5.8 billion runs, found nothing' + row('LR-3'),
        'A stopped export feed pages the operator on a hosted test install' + row('LR-5a'),
      ] },
      { title: 'Done 20 and 21 December', items: [
        'Restores skip a purged account, checked on both backup beds' + row('F406'),
        'Every Actions page, the commit list and the site admin pages now call only routes the edge serves' + row('F415, F420, F417'),
        'The git image builds from a list of mirrors' + row('F421'),
        'Rotating an App key or client secret' + row('apps rotate'),
        'Moving an owner to another placement on the same sites; the last operator tool' + row('M8-WP12'),
        'Release retention: every release a self-hosted customer ran is kept' + row('F376'),
        'Database members bill about 4× less per commit and 30× less per read' + row('K16'),
      ] },
      { title: 'Done 26 to 28 December', items: [
        'Every screen of the web app tested in a browser; 110 of 114 findings fixed, the rest features dropped on purpose' + row('web QA'),
        'Agent Apps registered through the import route, with no harness script' + row('R14'),
      ] },
      { title: 'Under way', items: [
        'The production install, waiting on the operator\'s pager and key ceremony' + row('M8-WP9'),
        'The 2,000-developer load run: part 1 ran for $12; part 2 is redesigned to about $90 and waits on production' + row('M8-WP6'),
      ] },
      { title: 'After that', items: [
        'A restore drill on the production install' + row('LR-5b'),
        'A multi-day run inside the uptime targets' + row('M8-WP7'),
        'Terms, privacy policy, data processing agreement, SLA and pricing' + row('M8-WP10'),
      ] },
      { title: 'Gate', items: ['A paying customer could run on the production install, with the docs, a support policy and published terms' + row('LR-11')] },
    ],
  },
];
// Closed first, then under way, then to come, each group in build order (Array.prototype.sort is stable), so the strip's
// segments and the Status page's sections always run in the same order.
const rank: Record<State, number> = { done: 0, now: 1, next: 2 };
export const milestones = [...plan].sort((a, b) => rank[a.state] - rank[b.state]);
export const count = (s: State) => milestones.filter((m) => m.state === s).length;
