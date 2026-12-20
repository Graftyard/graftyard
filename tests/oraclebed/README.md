# oraclebed: every GHES oracle against one install

`run.sh` brings up evalbed's evaluation install behind an HTTPS front on `oraclebed.test`, as a client sees GHES, and
runs every oracle M8-WP4 names against it: SHARED's client rows (`clients.sh`), git's own HTTP tests (`t/`), gh,
Octokit, Terraform's integrations/github provider, `validate.py` on every REST and GraphQL exchange those clients made,
and the L0-11 byte diff. Its header lists what each oracle runs and what the bed needs. LR-4 runs the same oracles
against a hosted install, under "LR-4" below.

## Local results, 2026-12-19

This tree, F62 group 8's owner repository lists built on main `8ffd231c`: product site, test-faults edge, git 2.56.0 for `t/` and 2.56.1
for the rest, gh 2.106.0, @octokit/rest 22.0.1, Terraform 1.17.1 with integrations/github 6.13.0. The install comes up
in about 2 minutes, and the oracles take about 7 minutes more.

| Oracle | Result | What fails |
| --- | --- | --- |
| clients | 29 pass, 0 fail | |
| `t/` | 413 pass, 14 fail, 97 n/a, 8 skip | The 14 M1-WP6 left as harness limits or tests that follow an n/a test: t5539 #3, t5541 #29, #35 and #36, t5550's 8 dumb-HTTP followers, and t5551 #5 (response headers) and #16. None is new |
| gh | 43 ok, 0 fail | `api user/orgs` and `api user/repos` (F62 group 9), `gh repo list`, `repo list ob --visibility public` and `api users/ob/repos` (F62 group 8), `gh issue close -r "not planned"`, `reopen`, `gh pr close` and `reopen` (F371), and `repos/{o}/{r}/readme` (F372), beside `release list`, `issue lock`, `unlock`, `comment --edit-last` and `issue list -m` (F166, F152 to F154) |
| Octokit | 21 ok, 0 fail | `paginate repos.listForUser` one per page (F62 group 8), `getContent` of a file and of the root, `getBranch`, `getReadme`, and a file created, updated and deleted through contents (F372) |
| Terraform | init, apply, a clean plan and destroy | `github_repository_file` beside the label and the issue (F372) |
| ssh | 17 ok, 0 fail | G32's deploy keys: `gh repo deploy-key add`, `list` and `delete`, then git over a local `graft-sshd` (below), and v0 fetch |
| validate.py | 99 cases, 0 fail | 49 REST and 50 GraphQL cases from 189 exchanges over 72 routes, gh's `RepositoryList`, `users/{username}/repos`, `user/orgs` and `user/repos` among them, against `ghes-3.22.json` and the SDL, the `deploy-key` replies among them |
| L0-11 byte diff | 208 replies, 0 differ | |
| wasm traps | 0 | |

### The ssh oracle

`ssh.sh` runs on local installs only. `run.sh` adds a workerd socket (`SSHE`, default 8819) that serves the edge with
the props a site's `EDGE` binding gives an SSH front (`{"ssh": true}`). `ssh.sh` builds `graft-sshd` from
`containers/ssh/server` and runs it on `SSHP` (default 8822) against that socket, with a static `/slots` answer in
place of `keys.graft`. Unmodified gh adds a read-only key and a write key to `ob/r`. Then git over SSH:
- clones with each key;
- the read-only key's push is refused;
- the write key's push lands and reads back over REST;
- its push to `ob/main` and its read of a new private `ob/ssh-private` are refused;
- protocol v0: a clone, a fetch past 40 local commits the edge lacks (3 negotiation rounds), and a shallow clone;
- after `gh repo deploy-key delete`, the deleted key is refused and the other still reads.

The same steps ran hosted on graft-m3f through `ssh.graftyard.dev` (`tests/m8/hosted/g32-smoke.sh`, 17 of 17,
2026-12-18; `tests/am1/results/install-m3f.md`, the G32 day).

### What the oracles found

- **G32's v0 half, built here.** A fetch over SSH without protocol v2 was refused; `graft-sshd` now serves it as the
  stateless rounds git's HTTP client sends (`decisions/DECISIONS.md`, "`ssh-v0`").
- **G32, built here.** SSH refused every deploy key, and `rest:deploy-keys` was not served
  (`decisions/DECISIONS.md`, "`deploy-keys`"). Its first run also found that `POST /keys` with a key the repository
  already holds answered 201 with the old key, where GHES answers 422 "key is already in use"; fixed.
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
- **F390, fixed here (2026-12-20).** gh filters an issue list through GraphQL's `filterBy`, never REST's query: its
  `mentioned` matched nothing, and `Repository.assignableUsers`, which `gh issue create -a` resolves logins through on
  an enterprise host, was not served, so the create failed. Run with `ONLY="gh validate"`: 54 gh ok, 0 fail, and 76
  replies valid against GHES 3.22.
- **Not fixed, outside M8-WP4.** The web app's `/_t/ui/repos/{o}/{r}/readme` reads the default branch from the
  settings row alone, so a repository created without one (the bed's seed) answers 404 there while REST's readme
  answers from `main`.
- **Harness, fixed (2026-12-20).** `t/` sometimes counted 412: t5702 #60 ends its output with a pkt-line flush and no
  newline, so git's result line read `0000ok 60 - ...` and `report.py` skipped it. A result found mid-line now counts
  when it is the next test's number; the run that read 412 reads 413 with the same 14 fails.
- **Harness, fixed here.** The conformance front's mirror git did not trust a local CA, since git's test-lib unsets
  `GIT_SSL_CAINFO`. It now takes `SSL_CERT_FILE`. The slots must be public because git's tests clone anonymously.
  `CONFORMANCE_ADMIN_TOKEN` lets the front set a slot's default branch to its server repository's HEAD, which t5812's
  `master` needs.
- **Not product gaps.** `bytediff.py` replays `crates/api/gh/*.json` with their captured variables, so its
  `IssueSearch` asks `repo:o/r` and `PullRequestStatusChecks` asks node `PR_1`. Their refusals are the right answers.
  `validate` runs before the byte diff, so it checks only what a real client sent.

## LR-4: the hosted run

The lead gave its GO on 2026-12-18: prefix `graft-m8lr4`, a $5 or 2-hour stop, workers.dev only, no Terraform and no
zone call, and teardown by sweep.

**Driver.** `lr4.sh` runs `build`, `push`, then `row`. `row` runs `up`, `genesis`, `oracles`, `f285`, `f240` and
`g35`, and tears down on every way out. The install is `tests/m7/wp7/m7t.sh`'s source under the new prefix:
- three sites (a, b, c in enam, weur, apac);
- the test-faults edge on workers.dev with `--ssh-off`;
- `FORMATS_ENABLED` set to every format the site build reads (`workers/site/formats.txt`, 32.68 among them), less the
  test format 127.1.

The genesis goes in by `release post` with no `Tokens` or `Names` precreate (F306's $1.48), as `f309.sh` posts its
source. The meter is `tests/fanout/acctcost.py` on the prefix, read every 5 minutes. The row stops and tears down past
$5, past 2 hours from `up`, or when a step passes its own limit, which is how a hung Cloudflare call ends (the stall
rule: report, no retry). `down` is `tests/m7/wp7/teardown.sh`: `teardown.py --sweep`, then every script, container
application, bucket and queue under the prefix, read back empty.

**Oracles hosted.** `run.sh` with `HOSTED=<edge host>` skips the build and the install. It adds the hosts line for the
edge's own name and runs the recording front on 127.0.0.1:443, with a local CA certificate for that name. The front
forwards to the edge's real address (`-dial <ip>:443`), so every oracle, git's `t/` included, goes through the same
front, and `validate.py` reads what the front recorded. The seed is `seed.mjs` with Tri placements. Proven locally on
2026-12-18 against a kept bed behind a stand-in TLS front (`HOSTED_DIAL`, `HOSTED_CA`):
- clients 29 of 29, gh 35, Octokit 20, and Terraform apply, a clean plan and destroy;
- validate 0 of 87 cases failed, and the byte diff 0 of 208 differ;
- `t/` 412 pass with the same 14 M1-WP6 fails as the bed run.

**Reproductions.**
- F285: capbed's control round, 16 capa clients uncapped beside capb, through the hosted edge (`HOSTED=1
  KINDS=control`). Pass is no push failing "did not receive expected object".
- F240: l010's sessions, 8 at once, each starting with a base fetch of `main` while half the pull requests are
  squash-merged (`N=600` commits). With `L010_FETCH_TRACE=1`, a failed fetch logs its `x-github-request-id`s. Pass is 0
  "error processing acks".
- G35: Workers Logs on the sites and the edge, from `up` to the end, for `body changed in transit` and `bad update
  line`. Pass is 0 of each.

## LR-4 results, 2026-12-18

**Every oracle passes against a hosted install, and none of F285, F240 or G35 reproduced.** The run on graft-m8lr4,
from main `e823b343` plus this change (`5776e8cf8`), cost $0.39 on the prefix by its last read before teardown. The
account meter moved $0.85 from 15:33Z to the end, both runs included. Both installs were torn down and read back
empty, and the sweep found no shard running. Raw logs, scrubbed, are in `raw/lr4/`.

| Oracle | Hosted result |
| --- | --- |
| clients | 29 pass, 0 fail |
| `t/` | 413 pass, the same 14 M1-WP6 fails as the bed (each not-ok line matches), 97 n/a, 8 skip |
| gh | 35 ok, 0 fail, `gh issue close -r "not planned"` among them, on 32.68 |
| Octokit | 20 ok, 0 fail |
| Terraform | init, apply, a clean plan and destroy |
| validate.py | 86 cases from 169 exchanges over 61 routes, 0 fail |
| L0-11 byte diff | 208 replies, 0 differ |
| F285 | capbed's control round, 16 capa clients uncapped, 48 pushes of 512 KiB beside capb: 0 "did not receive expected object". capb's one failure was a client connection timeout after 300 s, not a git error |
| F240 | 600 commits, 59 base fetches 8 at once beside 33 squash merges: 0 "error processing acks", 0 fetch retries |
| G35 | Workers Logs on the three sites and the edge, 16:06 to 16:38Z: 0 `body changed in transit`, 0 `bad update line` |

Two things the first run found, both harness causes and both fixed here:
- **Compressed replies.** The front passed the client's `Accept-Encoding` on, Cloudflare compressed what local workerd
  does not, and validate read 27 replies as no JSON. The front now asks for no encoding on recorded paths.
- **The hosts line.** A second oracle run beside that run's F240 step pointed the edge's name at the local front for
  every process on the orb, so l010's push met the local CA. While a `HOSTED` run.sh is up, nothing else may use the
  edge's name. The second run ran its steps one after another.

Spend for the second run: up and genesis in 5.5 minutes, the oracles in 12.5 minutes, then F285, F240 and G35 in 12
minutes.
