#!/usr/bin/env bash
# oraclebed's gh oracle (`run.sh`): unmodified gh against the install's HTTPS host, which gh classifies as GHES. The
# commands of `crates/api/gh/README.md` and `crates/api/lfs/README.md` that a repository with one pushed branch can
# answer, and M8-WP4's four rows: `release list` (F166), `issue lock` and `unlock` (F152), `issue comment
# --edit-last` (F153) and `issue list -m` (F154), F371's `issue` and `pr` `close` and `reopen`, and F90's Actions
# access level on a private repository, F62 group 8's `repo list` and `users/{u}/repos`, and group 9's
# `user/orgs` and `user/repos`, F62 pulls' review thread resolve and unresolve, and F420's commit list. Prints
# `ok <command>` or `FAIL <command>: <output>` per command and exits 1 on any FAIL. The owner's token comes in GH_TOKEN_OWNER and reaches gh only through GH_ENTERPRISE_TOKEN.
#   GH_TOKEN_OWNER=<pat> bash tests/oraclebed/gh.sh <host> <owner/repo> <gh config dir>
set -uo pipefail
HOST=$1 R=$2 CFG=$3
mkdir -p "$CFG"
export GH_CONFIG_DIR=$CFG GH_HOST=$HOST GH_ENTERPRISE_TOKEN=$GH_TOKEN_OWNER GH_NO_UPDATE_NOTIFIER=1 GH_PROMPT_DISABLED=1
unset GH_TOKEN GITHUB_TOKEN GITHUB_ENTERPRISE_TOKEN GH_TOKEN_OWNER
W=$(mktemp -d); trap 'rm -rf "$W"' EXIT
fails=0
# run <label> <grep pattern the output must hold, or ""> gh args...
run() {
  local label=$1 want=$2; shift 2
  out=$(gh "$@" 2>&1); rc=$?
  if [ $rc = 0 ] && { [ -z "$want" ] || grep -qE -- "$want" <<<"$out"; }; then echo "ok $label"
  else echo "FAIL $label: rc $rc: $(head -c 400 <<<"$out" | tr '\n' ' ')"; fails=$((fails + 1)); fi
}
echo "client: $(gh --version | head -1)"

# A branch to open a pull request from, pushed with git over the same host.
git -c init.defaultBranch=main init -q "$W/src" && cd "$W/src" || exit 2
g() { git -c user.name=ob -c user.email=ob@oraclebed.test -c credential.helper= "$@"; }
U="https://x:$GH_ENTERPRISE_TOKEN@$HOST/$R.git"
mkdir -p .github/workflows && printf 'name: Oracle CI\non: workflow_dispatch\njobs:\n  a:\n    runs-on: x\n    steps:\n      - run: "true"\n' >.github/workflows/oci.yml
echo one >a && echo '# oraclebed' >README.md && g add a README.md .github && g commit -qm one && g push -q "$U" HEAD:refs/heads/main 2>&1 | tail -2
g checkout -qb ghf && echo two >b && g add b && g commit -qm two && g push -q "$U" ghf 2>&1 | tail -2
cd "$W" || exit 2

run "api user" '"login"' api user
run "repo view" "$R" repo view "$R"
# F420: main's commit list, newest first, and its path, author and paging filters. main holds the one commit "one".
run "api commits (F420)" '^one$' api "repos/$R/commits" -q '.[0].commit.message'
run "api commits?path=a&author=ob (F420)" '^1$' api "repos/$R/commits?path=a&author=ob@oraclebed.test" -q length
run "api commits?path=b (F420)" '^0$' api "repos/$R/commits?path=b" -q length
run "api commits?sha=ghf&per_page=1 (F420)" '^two$' api "repos/$R/commits?sha=ghf&per_page=1" -q '.[0].commit.message'
run "api readme (F372)" '^README.md$' api "repos/$R/readme" -q .path
run "label create" "" label create bug -R "$R" --color d73a4a --force
run "issue create" "/issues/" issue create -R "$R" -t "oraclebed issue" -b body -l bug
n=$(gh issue list -R "$R" --json number -q '.[0].number' 2>/dev/null)
run "issue list" "oraclebed issue" issue list -R "$R"
run "issue list --label bug --state all" "oraclebed issue" issue list -R "$R" --label bug --state all
run "issue list --json" '"number"' issue list -R "$R" --json number,title,state,labels,updatedAt
run "issue view" "oraclebed issue" issue view "$n" -R "$R"
run "issue comment" "#issuecomment-" issue comment "$n" -R "$R" -b "first comment"
run "issue comment --edit-last (F153)" "#issuecomment-" issue comment "$n" -R "$R" --edit-last -b "edited comment"
run "issue view --comments" "edited comment" issue view "$n" -R "$R" --comments
run "issue lock (F152)" "" issue lock "$n" -R "$R" -r off_topic
run "api issue locked" '^true$' api "repos/$R/issues/$n" -q .locked
run "issue unlock (F152)" "" issue unlock "$n" -R "$R"
run "api milestone" '"title"' api "repos/$R/milestones" -f title=v1.0
run "issue edit -m" "" issue edit "$n" -R "$R" -m v1.0
run "issue list -m (F154)" "oraclebed issue" issue list -R "$R" -m v1.0
# F390: the list's filters. ob opened both issues; the second is assigned to ob and mentions ob-w, the first neither.
run "issue create assigned (F390)" "/issues/" issue create -R "$R" -t "oraclebed assigned" -b "cc @ob-w" -a ob
filtered() { # <label> <want: numbers in order, comma-joined> <list args...>
  local label=$1 want=$2; shift 2
  local got; got=$(gh issue list -R "$R" --state all --json number -q '[.[].number] | map(tostring) | join(",")' "$@" 2>&1)
  if [ "$got" = "$want" ]; then echo "ok $label"; else echo "FAIL $label: want $want, got $got"; fails=$((fails + 1)); fi
}
m=$((n + 1))
filtered "issue list --assignee ob (F390)" "$m" --assignee ob
filtered "issue list --assignee ob-ro (F390)" "" --assignee ob-ro
filtered "issue list --author ob (F390)" "$m,$n" --author ob
filtered "issue list --mention ob-w (F390)" "$m" --mention ob-w
run "api issues?assignee=ob (F390)" "^$m\$" api "repos/$R/issues?assignee=ob&state=all" -q '[.[].number] | map(tostring) | join(",")'
run "api issues?mentioned=ob-w (F390)" "^$m\$" api "repos/$R/issues?mentioned=ob-w&state=all" -q '[.[].number] | map(tostring) | join(",")'
run "issue close -r 'not planned' (F371)" "" issue close "$n" -R "$R" -r "not planned"
run "api issue state_reason" '^not_planned$' api "repos/$R/issues/$n" -q .state_reason
run "issue reopen (F371)" "" issue reopen "$n" -R "$R"
run "issue close (F371)" "" issue close "$n" -R "$R"
run "pr create" "/pull/" pr create -R "$R" -H ghf -B main -t "oraclebed pr" -b body
run "pr list" "oraclebed pr" pr list -R "$R"
run "pr list --json" '"headRefName"' pr list -R "$R" --json number,title,state,headRefName,isDraft,url
run "pr view" "oraclebed pr" pr view ghf -R "$R"
run "pr view --json" '"mergeable"' pr view ghf -R "$R" --json number,title,state,body,mergeable,reviewDecision,headRefOid
run "pr close (F371)" "" pr close ghf -R "$R"
run "pr view closed" '^CLOSED$' pr view ghf -R "$R" --json state -q .state
run "pr reopen (F371)" "" pr reopen ghf -R "$R"
echo notes >"$W/notes.txt"
run "release create" "/releases/" release create v1 -R "$R" --target main --notes "first" "$W/notes.txt"
run "release list (F166)" "v1" release list -R "$R"
run "release view" "v1" release view v1 -R "$R"
run "api release assets (F166)" '"name"' api "repos/$R/releases/$(gh api "repos/$R/releases/tags/v1" -q .id)/assets"
# F62 pulls: a line comment's review thread, resolved and unresolved through GraphQL (repository 32.72).
pn=$(gh pr view ghf -R "$R" --json number -q .number 2>/dev/null)
head=$(gh pr view ghf -R "$R" --json headRefOid -q .headRefOid 2>/dev/null)
run "api pulls/{n}/comments" '"id"' api "repos/$R/pulls/$pn/comments" -f body=look -f commit_id="$head" -f path=b \
  -F line=1 -f side=RIGHT
TQ='query($o: String!, $r: String!, $n: Int!) { repository(owner: $o, name: $r) { pullRequest(number: $n) {
  reviewThreads(first: 10) { nodes { id isResolved path } } } } }'
tid=$(gh api graphql -f query="$TQ" -f o="${R%%/*}" -f r="${R#*/}" -F n="$pn" \
  -q '.data.repository.pullRequest.reviewThreads.nodes[0].id' 2>/dev/null)
RQ='mutation($id: ID!) { resolveReviewThread(input: {threadId: $id}) { thread { id isResolved } } }'
UQ='mutation($id: ID!) { unresolveReviewThread(input: {threadId: $id}) { thread { id isResolved } } }'
run "api graphql resolveReviewThread (F62)" '^true$' api graphql -f query="$RQ" -f id="$tid" \
  -q .data.resolveReviewThread.thread.isResolved
run "api graphql reviewThreads resolved (F62)" '^true$' api graphql -f query="$TQ" -f o="${R%%/*}" -f r="${R#*/}" \
  -F n="$pn" -q '.data.repository.pullRequest.reviewThreads.nodes[0].isResolved'
run "api graphql unresolveReviewThread (F62)" '^false$' api graphql -f query="$UQ" -f id="$tid" \
  -q .data.unresolveReviewThread.thread.isResolved
run "pr merge --squash" "" pr merge ghf -R "$R" --squash
# F415: the workflow list from main's `.github/workflows`, a workflow by file name and by its id, and the runs list,
# empty on this install, which creates no runs (no run-service key).
run "workflow list (F415)" "Oracle CI" workflow list -R "$R"
wid=$(gh api "repos/$R/actions/workflows/oci.yml" -q .id 2>/dev/null)
run "workflow view by id (F415)" "oci.yml" api "repos/$R/actions/workflows/$wid" -q .path
run "api actions/runs (F415)" '^0$' api "repos/$R/actions/runs" -q .total_count
run "api actions/permissions (F415)" '^true$' api "repos/$R/actions/permissions" -q .enabled
# F62 group 8: the owner's repository lists. ob/main and ob/bf16 are public (run.sh), ob/r is not.
O=${R%%/*}
run "repo list (F62)" "^$R\b" repo list
run "repo list <owner> --visibility public (F62)" "^$O/bf16\b" repo list "$O" --visibility public
run "api users/{u}/repos (F62)" '^bf16,main$' api "users/$O/repos" -q '[.[].name] | join(",")'
# F90: a private repository's Actions access level, its default and a change. (A bad level answers GitHub's request
# validation 422, which GHES 3.22's description of this route does not list, so validate.py would refuse the case.)
P="${R%%/*}/actions-private"
gh api user/repos -f name=actions-private -F private=true >/dev/null 2>&1
run "api actions access (F90)" '^none$' api "repos/$P/actions/permissions/access" -q .access_level
run "api actions access set (F90)" "" api -X PUT "repos/$P/actions/permissions/access" -f access_level=organization
run "api actions access read back (F90)" '^organization$' api "repos/$P/actions/permissions/access" -q .access_level
# F62 group 9: ob belongs to no org; its own repositories, actions-private among them, list through /user/repos.
run "api user/orgs (F62)" '^\[\]$' api user/orgs
run "api user/repos (F62)" '(^|,)actions-private(,|$)' api "user/repos?affiliation=owner,organization_member" -q '[.[].name] | join(",")'
echo "fails: $fails"
exit $((fails > 0))
