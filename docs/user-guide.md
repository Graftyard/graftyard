# User guide

Graftyard looks like GitHub Enterprise Server 3.22 to the tools you already use. `git`, `gh`, GitHub Desktop, VS Code,
Terraform, Octokit, and Actions runners work against it unchanged. This guide covers what is specific to a Graftyard
install: signing in, tokens, git over HTTPS and SSH, gh, Actions, the lifeboat, the agent features, and the places
Graftyard behaves differently from GitHub.

Replace `git.example.com` below with your install's host.

## Signing in

Your administrator chooses how people sign in, and you may see one of these:

- **Password.** Open `https://git.example.com/login`. If the install has email set up, you can create your own
  account at `/signup` and reset a forgotten password from the sign-in page. Without email, your administrator
  creates your account.
- **SAML or LDAP.** Sign in with your company identity. Your first sign-in creates your account, named by your
  identity provider's username.
- **OIDC.** Sign in with your company identity. Your administrator creates your account first, under your identity
  provider's username; a sign-in with no matching account is refused.

Turn on two-factor authentication at `/settings/security`: an authenticator app, a security key, and recovery codes
are supported. A session lasts 14 days. The same page lists your sessions and your security log: sign-ins, factor
changes, and tokens and keys created or removed, for about the last 30 days. It shows no IP address or location.

To delete your account, use **Delete account** at `/settings/account`: type your login and "delete my account", and
your password or a two-factor code. You must first hand off any organization you are the last owner of. Your account
is suspended at once and purged after 14 days; until then a site admin can bring it back. The purge removes your
repositories, tokens, keys, email addresses and security log, and frees your login; issues and comments you wrote stay,
shown as `ghost`, the one user every deleted account shows as. The install's backup vault drops them about 35 days
later.

**A freed login can take over old mentions.** Once an account is purged, anyone can sign up with its login, and an
`@login` written before then in an issue or a comment now names the new holder: mentions are text, as on GitHub and
GitHub Enterprise Server. Only a new comment that mentions the login notifies the new holder.

Desktop tools that sign in through a browser, such as GitHub Desktop, VS Code, and Git Credential Manager, open the
install's `/login/oauth/authorize` page: sign in there and approve the app.

## Tokens

Git and gh need a token, not your password.

- **gh** gets its own token when you run `gh auth login` (below). This is the easiest way.
- **Personal access tokens** are made at `https://git.example.com/settings/tokens` while signed in in a browser:
  classic `ghp_` tokens with scopes, or fine-grained `github_pat_` tokens for you or one of your organizations, with
  all of the owner's repositories or 1 to 50 selected ones and the permissions you choose. Expiry is 7, 30, 60 or 90
  days, a date up to a year ahead, or none. The token is shown once. You can regenerate or delete a token there;
  "last used" is always blank. The "public repositories" choice is refused, and classic tokens answer 503 until your
  administrator enables format 17.6. A token cannot manage tokens: the page needs a browser session.
- **From a script**, `POST /api/graftyard/v1/user/tokens` with `{"owner": "<login>", "repositories": ["<name>"],
  "permissions": {"contents": "read"}}` (an empty `repositories` means all of them) issues a fine-grained token that
  never expires. Call it with a classic or gh token you already have; a fine-grained token cannot mint another.
- A site admin can issue a token for you with GHES's `POST /api/v3/admin/users/{login}/authorizations`; it lists as
  an impersonation by that admin.
- The install's first site admin gets a token from the operator, who creates the account with `graftyard admin
  account --token-out` ([admin guide](admin-guide.md), "The first site admin").

A revoked token stops working for writes at once and for reads within 10 seconds.

## gh

```
gh auth login --hostname git.example.com --git-protocol https
```

gh opens the device flow: it prints a code, you open `https://git.example.com/login/device`, sign in, enter the code,
and approve "GitHub CLI". gh then stores the token; `gh auth setup-git --hostname git.example.com` makes it git's
credential helper for the host. After that, the usual commands work:

```
gh repo clone octo/tool
gh pr create --fill
gh pr list
gh issue create --title "..." --body "..."
gh api user
```

With a token you already hold, such as the first site admin's from the operator, skip the device flow:

```
gh auth login --hostname git.example.com --git-protocol https --with-token <admin.pat
```

or set `GH_ENTERPRISE_TOKEN` and `GH_HOST=git.example.com` for one shell. A new install serves only pushes and clones
until the operator enables its formats ([admin guide](admin-guide.md), "Enabling a format"); before that `gh pr
create` answers 503 naming format 32.5. REST creates that Octokit or `gh api` send answer 404 until their own format:
`POST .../issues` until 32.29 and `POST .../pulls` until 32.52. Creating a repository (`gh repo create`, or the
`/new` page) needs format 32.13. Only a site admin creates organizations.

Set `GH_HOST=git.example.com` or pass `--hostname` when you use gh with more than one host.

## git over HTTPS

HTTPS is the default and needs nothing beyond a token:

```
git clone https://git.example.com/octo/tool.git
git push origin main
```

With gh set up as above, git asks gh for the token. Otherwise, use any credential helper, with your login as the user
name and the token as the password.

**Large pushes.** One HTTPS push is limited to about 90 MB on most installs. A larger push fails with a
`Push refused: over N MB` message, or with git's bare `HTTP 413`. The [413 runbook](runbook-413.md) explains both and
how to get the push through: SSH if the install has it, or several smaller pushes.

## git over SSH

SSH is off unless your administrator turned it on. When it is on:

1. Add your public key: `gh ssh-key add ~/.ssh/id_ed25519.pub --title laptop`, or
   `gh api -X POST user/keys -f title=laptop -f key="$(cat ~/.ssh/id_ed25519.pub)"`. If gh says the token lacks a
   scope, run `gh auth refresh -h git.example.com -s admin:public_key` first.
2. Clone with `git clone git@git.example.com:octo/tool.git`. Your administrator tells you if SSH uses another host
   name.

An SSH push is not held to the HTTPS cap. Its own cap is 2 GB unless your administrator set another; a larger one is
refused with `Push refused: over N MB, this install's limit for one push over SSH.`

## The web app

Open `https://git.example.com/` in a browser. You can browse code, blame, commits, branches, and compare views; read and
review pull requests with their diffs, checks, and merge requirements; work with issues, labels, milestones, and
releases; open an Actions run and its live logs from a commit's checks; manage your tokens, sessions, and authorized
GitHub Apps under `/settings`; and manage repository settings, branch protection, rules, webhooks, deploy keys,
environments, and Actions secrets.

Some pages are not served yet. Each page region loads on its own, so a region whose data is not served shows an error
and the rest of the page works. The Actions tab's run and workflow lists, search other than issues and pull requests,
marking files as viewed, resolving review threads, OAuth App and installation settings, saved and done
notifications, profile pages, some organization settings pages, and the site admin pages are among them
(`decisions/OPEN-QUESTIONS.md`, F62).

## Actions

Workflows in `.github/workflows/` run as on GHES, on runners your organization registers or on hosted runners if the
install has them.

- `push` and `pull_request` triggers run once your administrator has enabled their formats (21.12 for `push`, 21.4
  for `pull_request`). Until then, a repository admin starts a workflow with
  `POST /api/graftyard/v1/repos/{owner}/{repo}/actions/dispatch` `{"workflow": ".github/workflows/ci.yml", "ref":
  "main"}`.
- **`uses:` resolves inside the install only.** `uses: actions/checkout@v4` works only once the install holds an
  `actions/checkout` repository with that tag; a missing one fails the job with a 422. The install never fetches an
  action from github.com. Until your administrator loads the actions, write steps with `run:`, as in:

  ```yaml
  on: push
  jobs:
    build:
      runs-on: [self-hosted, linux, x64]
      steps:
        - run: echo "hello from $GITHUB_SHA"
  ```
- **Registering a runner.** A repository admin registers an ephemeral runner with the operator CLI, with their token
  in a file:

  ```
  graftyard runners register --edge https://git.example.com --token-file my.token --repo <owner>/<repo> \
    --labels self-hosted,linux,x64 --name ci-1 --out ci-1.jitconfig
  ./run.sh --jitconfig "$(cat ci-1.jitconfig)"      # in an actions/runner folder
  ```

  The runner is GitHub's own `actions/runner`; the install records it as 2.338.2, so use that release:
  `curl -LO https://github.com/actions/runner/releases/download/v2.338.2/actions-runner-linux-x64-2.338.2.tar.gz`,
  then unpack it into an empty folder. Run it on a machine that can reach the install's host.

  It draws the runner's key on your machine, registers it through
  `POST /api/graftyard/v1/repos/{owner}/{repo}/actions/runners`, and writes the `--jitconfig` value, key included, to
  a new 0600 file. `--owner-scope` registers it for all of the owner's repositories, which needs an owner admin. The
  runner takes one job; register again for the next. GHES's registration-token flow (`config.sh --url ... --token
  ...`) is not served; this route stands in for it.
- Read a run with `gh api repos/{owner}/{repo}/actions/runs/{id}`, its jobs with `.../runs/{id}/jobs`, and a job's
  log with `.../jobs/{id}/logs`, and in the web app. Logs and artifacts are kept 90 days, as GHES keeps them by
  default, and go when their repository is deleted. GHES's run and workflow lists (`.../actions/runs`,
  `.../actions/workflows`) answer 404; find a run's id from the commit's check runs (`gh api
  repos/{owner}/{repo}/commits/{sha}/check-runs`), or, as a repository admin, from
  `GET /api/graftyard/v1/repos/{owner}/{repo}/actions/runs`.
- `upload-artifact@v4` and `download-artifact@v4` pinned by SHA fail until an org admin approves the pin map, as on
  GHES. `actions/attest-build-provenance` does not work, because its toolkit accepts only github.com issuers.
- OIDC tokens for cloud providers come from `https://git.example.com/_services/token`.

## The lifeboat

If your organization runs a lifeboat, it is a read-only copy of the install that keeps serving clones, fetches, and
reads when Cloudflare is down. Enroll once while the main host is up:

```
graftyard lifeboat enroll --host lifeboat.example.com --edge https://git.example.com \
  --token-file ~/.config/graftyard/token --gh-config ~/.config/gh --out ~/.config/graftyard/lifeboat.token
```

`--token-file` holds your own token; it is read from the file, never the command line. The command writes a
`lifeboat:read` token into gh's `hosts.yml` for the lifeboat host and into the `--out` file for a git credential
helper. The main host refuses that token, and the lifeboat answers it only after about a minute. Running `enroll`
again revokes your earlier lifeboat tokens. During an outage, clone or fetch from `https://lifeboat.example.com/...`.
The lifeboat lags the main host by about 30 seconds and reports its lag in the `X-Graftyard-Lifeboat-Lag` header.

## Where Graftyard differs from GitHub

`design/SHARED.md`, "Known deviations from GitHub", lists each with the test that proves it. In short:

- One HTTPS push has a size cap (above). An `--atomic` push may update at most 10,000 refs.
- `refs/pull/N/head` and `refs/pull/N/merge` move within seconds of a push, not at once.
- A webhook gets one delivery attempt by default; a hook may opt in to automatic retries for 3 days.
- A revoked token keeps working for reads for up to 10 seconds.
- Notifications, feeds, `/issues`, and `/user/repos` lag a write by a few seconds.
- `mergeable` stays `null` until the test merge is computed, and while the install is over its test-merge budget.
- During a signed stale-read drill, reads may miss a just-acknowledged write and writes get 503.
- Residency rules can refuse a transfer or a cross-org pull request with a 422 that names the rule.
- Until your administrator enables format 18.30, a deleted repository's name stays taken for 90 days.
- REST search serves only `GET /search/issues`; GraphQL `search` works. Notifications need formats 32.19 and 20.3.

## Other endpoints

GitHub's other hosts live on the install's own host, or on a subdomain if your administrator set one up: GraphQL at
`/api/graphql`, Git LFS at `.../info/lfs`, raw files at `/{owner}/{repo}/raw/...` (or `raw.<host>`), archives under
`/_codeload/` (or `codeload.<host>`), and release asset uploads at `/api/uploads` (or `uploads.<host>`). Clients that
use GHES's paths find these on their own. The container registry answers `docker login git.example.com` (or
`containers.<host>`) once format 18.27 is enabled; one image layer over the push cap is refused with 413.

## The agent features

Graftyard adds features for AI coding agents under `https://git.example.com/api/graftyard/v1`. Nothing changes for a
client that does not use them: no GHES response or default changes (`design/AGENT-LAYER.md`, "GHES compatibility").
Each feature answers 503 until your administrator enables its format.

Bodies are JSON with snake_case fields, lists take `per_page` (at most 100) and return a `Link` header, and errors use
GitHub's error body. `design/AGENT-LAYER.md`, "API reference", has every field.

### Leases

A lease says "I am working on these paths" so other people and agents see it before they collide.

```
gh api -X POST https://git.example.com/api/graftyard/v1/repos/octo/tool/leases --input - <<'EOF'
{"paths": ["pkg/auth/**"], "mode": "shared", "ttl_seconds": 600, "intent": "Rework session refresh"}
EOF
```

`gh api` sends a relative path to `/api/v3`, so these routes need the full URL. `curl` with
`Authorization: token <token>` works too.

- `mode` is `shared` (the default) or `exclusive`. An exclusive lease that overlaps another holder's exclusive lease
  answers 409 with the conflicts. A shared lease never refuses anything; its answer lists overlaps.
- An exclusive lease needs a live task's `session` (422 otherwise), a literal first path segment (`pkg/**`, not
  `**/auth`), and at most one per task. After 4 hours it counts as shared.
- `ttl_seconds` is 60 to 3600 (default 600). Renew with `POST .../leases/{id}/renew`, release with
  `DELETE .../leases/{id}`, and list with `GET .../leases?paths=...`.
- A fenced block whose info string is `graftyard-plan` in a draft pull request's body becomes a shared lease held by
  its author:

  ````
  ```graftyard-plan
  paths: pkg/auth/**, docs/auth.md
  intent: Rework session refresh
  ```
  ````

- A repository admin can set `leases: agents_exclusive` in the agent policy; then an agent's push into another
  holder's exclusive lease is refused with a message naming the lease.

### The activity feed

```
GET /api/graftyard/v1/repos/{owner}/{repo}/activity?cursor=<c>&wait=25&paths=pkg/**
```

A long poll that answers lease, task, agent push, verdict, and agent pull request events after `cursor`, waiting up to
`wait` seconds (at most 25) for the first. Keep the returned `cursor` for the next call. A 410 means the cursor is too
old; start again from `oldest_cursor`. It needs read access to the repository's contents.

### Tasks

The task API tracks work handed to an agent, with GitHub's agent task states.

- `POST /api/graftyard/v1/repos/{owner}/{repo}/tasks` with `{"issue_number": 12}` or `{"prompt": "..."}` creates a
  task that Graftyard's own agent runs; it needs write access and the org's `agents_enabled`. An outside agent records
  its own work with `{"kind": "external", "session": "<name>", "summary": "..."}`.
- `GET .../tasks`, `GET .../tasks/{id}`, `PATCH .../tasks/{id}` (the task's App only), `POST .../tasks/{id}/cancel`,
  and `GET .../tasks/{id}/log`.
- Task pages are at `https://git.example.com/{owner}/{repo}/_graftyard/sessions/{id}`.

### Coordination reads

- `GET .../overlaps?ref=<branch>` (or `pr=`, or `paths=`) lists other open work touching the same files, with each
  one's lease and verdict.
- `GET .../provenance?ref=main&path=<file>&line=<n>` says which pull request and agent session wrote a line.
- `Accept: application/vnd.graftyard.agent+json` adds `graftyard_trust` (hidden text in the body, and whether the
  author can push) to issues, pull requests, comments, reviews, review comments, releases, commits, and check runs;
  `graftyard_overlaps` and `graftyard_agent` to pull requests; and `graftyard_provenance` to a single commit's read
  (`GET /repos/{owner}/{repo}/commits/{sha}`).

### Settings and the session header

- A repository admin reads and writes the agent policy at `GET` and `PUT .../agents/policy`: `ci` (`approve` holds an
  agent's workflow runs for a writer's approval; `auto_read_only` runs them with a read-only token), extra protected
  paths, extra human approvals, and the lease rule.
- An org admin sets `agents_enabled`, the workspace (`fork` or `in_repo`), and Code Mode at `GET` and
  `PATCH /api/graftyard/v1/orgs/{org}/agents`.
- A held run is approved with `POST .../actions/runs/{id}/approve` or in the web app.
- Sending `X-Graftyard-Agent-Session: <session>` on a git or API request (for git, `git -c
  http.extraHeader="X-Graftyard-Agent-Session: <session>" push`) marks the actor as an agent in the audit log. It
  grants nothing.

### MCP

If the install runs it, Graftyard's MCP server is at `https://mcp.git.example.com`, with its own OAuth sign-in and
consent page. An org admin can turn on Code Mode at `mcp.<host>/codemode`.

### What agents are not allowed to do

When an org installs `graftyard-agent` or an admin flags a third-party App as an agent, that App's tokens cannot
approve, merge, mark ready for review, bypass rules, dispatch or re-run workflows, rename, release, or change hooks and
deploy keys. Its pushes must stay under its branch prefix and outside protected paths. Merges of its pull requests wait
for the `graftyard/agent-gate` status. Each refusal names the rule.
