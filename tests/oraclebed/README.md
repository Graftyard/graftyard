# oraclebed: every GHES oracle against one install

`run.sh` brings up evalbed's evaluation install behind an HTTPS front on `oraclebed.test`, as a client sees GHES, and
runs every oracle M8-WP4 names against it: SHARED's client rows (`clients.sh`), git's own HTTP tests (`t/`), gh,
Octokit, Terraform's integrations/github provider, `validate.py` on every REST and GraphQL exchange those clients made,
and the L0-11 byte diff. Its header lists what each oracle runs and what the bed needs. LR-4 runs the same oracles
against a hosted install, under "LR-4" below.

## Local results, 2026-12-18

This tree, F371 and F372 built on main `95db89e8`: product site, test-faults edge, git 2.56.0, gh 2.106.0,
@octokit/rest 22.0.1, Terraform 1.17.1 with integrations/github 6.13.0. The install comes up in about 2 minutes, and the
oracles take about 6 minutes more.

| Oracle | Result | What fails |
| --- | --- | --- |
| clients | 29 pass, 0 fail | |
| `t/` | 412 pass, 14 fail, 97 n/a, 8 skip | The 14 M1-WP6 left as harness limits or tests that follow an n/a test: t5539 #3, t5541 #29, #35 and #36, t5550's 8 dumb-HTTP followers, and t5551 #5 (response headers) and #16. None is new. t5702 #60 runs `git upload-pack` locally and did not print its result line in this run (413 passed in the run before) |
| gh | 35 ok, 0 fail | `gh issue close -r "not planned"`, `reopen`, `gh pr close` and `reopen` (F371), and `repos/{o}/{r}/readme` (F372), beside `release list`, `issue lock`, `unlock`, `comment --edit-last` and `issue list -m` (F166, F152 to F154) |
| Octokit | 20 ok, 0 fail | `getContent` of a file and of the root, `getBranch`, `getReadme`, and a file created, updated and deleted through contents (F372) |
| Terraform | init, apply, a clean plan and destroy | `github_repository_file` beside the label and the issue (F372) |
| validate.py | 86 cases, 0 fail | 39 REST and 47 GraphQL cases from 170 exchanges over 61 routes, against `ghes-3.22.json` and the SDL |
| L0-11 byte diff | 208 replies, 0 differ | |
| wasm traps | 0 | |

### What the oracles found

- **F373, fixed here.** A depth-1 clone within about 10 s of a push failed "did not receive expected object". The
  git cache's composed answer left out objects that a chain part not yet in the head held
  (`containers/git/server/compose.go`, `missingFromHead`). Hosted runs the same code.
- **Fixed here.** `GET git/ref/{ref}` and `git/matching-refs/{ref}` did not decode a percent-encoded `/`, which
  Octokit's `git.getRef` sends. The `DELETE` and `PATCH` ref routes already did.
- **Fixed here.** The agent routes' JSON replies (`/api/graftyard/v1`) carried no `content-type`, so the byte diff
  flipped behind a proxy.
- **F371, fixed here.** `closeIssue`, `reopenIssue`, `closePullRequest` and `reopenPullRequest` were not served, so
  `gh issue close` and `reopen` and `gh pr close` and `reopen` failed. They ride format 32.68 (`gql-state`).
- **F372, fixed here.** `GET contents/{path}`, `GET readme` and `GET branches/{branch}` answered 404, and `PUT` and
  `DELETE contents/{path}` were not served. That broke Octokit's `getContent`, Terraform's `github_repository_file`
  and `gh repo view`'s README.
- **Not fixed, outside M8-WP4.** The web app's `/_t/ui/repos/{o}/{r}/readme` reads the default branch from the
  settings row alone, so a repository created without one (the bed's seed) answers 404 there while REST's readme
  answers from `main`.
- **Harness, fixed here.** The conformance front's mirror git did not trust a local CA, since git's test-lib unsets
  `GIT_SSL_CAINFO`. It now takes `SSL_CERT_FILE`. The slots must be public because git's tests clone anonymously.
  `CONFORMANCE_ADMIN_TOKEN` lets the front set a slot's default branch to its server repository's HEAD, which t5812's
  `master` needs.
- **Not product gaps.** `bytediff.py` replays `crates/api/gh/*.json` with their captured variables, so its
  `IssueSearch` asks `repo:o/r` and `PullRequestStatusChecks` asks node `PR_1`. Their refusals are the right answers.
  `validate` runs before the byte diff, so it checks only what a real client sent.

## LR-4: the hosted plan

Nothing here has run. It waits on the lead's GO, the stop below and an install.

**Install.** A fresh small install from main with the test-faults edge: one site, the edge and one git shard, as BF-83's
graft-m7r was. No other thread's install changes. The genesis goes in by `graftyard release post` with no `Tokens` and
`Names` precreate (F306's $1.48), as `tests/m7/results/f309-window-plan.md` plans its source. Every format this tree
knows is enabled at genesis, as the bed's bundle is. The seed is `seed.mjs` through the hosted edge's
`/_bed/identity`.

**Work before the run, at $0.** `run.sh` gets a `HOSTED=<host>` mode that skips the bed's build, install, `/etc/hosts`
line and front, and points every oracle at the host. validate.py then reads the exchanges from a recording proxy that
the client oracles go through, the same `front/` with the host as its target.

**Run.** Every oracle as above, then the open rows' reproductions:

- F285: capbed's control round, 16 clients for one round, against the hosted edge. Pass is 0 "did not receive
  expected object".
- F240: l010's base fetches 8 at once beside squash merges, with each fetch's request id. Pass is 0 "error processing
  acks".
- G35: the same window's Workers Logs. Pass is 0 `body changed in transit` lines.

**Cost.** About $1.50 to $3 [inference]:

- The install and seed, about 35 minutes up, about $0.30. graft-m7r-src without its precreate cost $0.20 to $0.30 for
  35 minutes.
- The oracles and reproductions, about 20 minutes of client traffic: a few thousand requests and a few hundred pushes,
  under $0.50.
- One git shard container up for the hour, about $0.50.
- Teardown with `tests/fanout/teardown.py --sweep`, so no shard stays up (K8).

**Stop.** $5, read with `tests/fanout/acctcost.py` every 15 minutes. The run stops and tears down at $5 or at 2 hours,
whichever comes first.

**Pass.** Every oracle passes, and the three reproductions pass. F240 and G35 close as not reproduced if neither shows
here either, with both the local and the hosted evidence (the lead's ruling of 2026-12-18).
