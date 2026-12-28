# QA report: PULLS slice (session `qa-pulls`)

Built app at http://localhost:4173, MSW mocks, viewer `mira`. Every PR number in `web/src/mocks/areas/pulls*.ts` and `core-db.ts` was opened: edge #1 (open, failing required check, changes requested), #5 (merged), #9 (draft, agent widgets), #14 (closed), #17 (agent draft, seeded by `agents-db.ts`), and raft #2 (long virtualized diff). Two PRs created during the run (#31 draft, #32 on the conflicting `release/0.4`) covered the conflicting case. All screenshots are in this folder.

## Coverage

| Route | URLs tested | Exercised | Result |
| --- | --- | --- | --- |
| `$owner.$repo.pulls.tsx` | `/graftyard/edge/pulls` with `state=open,closed,merged,all,bogus`, `author=lin`, `label=wire`, `review=none,required,approved,changes_requested`, `draft=draft,ready`, `sort=newest,oldest,updated,comments`, `q=#14`, `q=lin/`, `q=zzz`; `/graftyard/{raft,web,.github,nope}/pulls`, `/mira/dotfiles/pulls`; `?fail=pulls,graphql,issues-labels,issues-assignable` | Direct load and the repo tab; every filter, sort, and state tab; search (debounced, `#n`, branch); Clear filters; empty repo and no-match empty states; unknown repo; each read fault plus Try again through the Mock panel; the list refreshed after creating, closing, and labelling PRs; 390px viewport; keyboard focus | ISSUES |
| `$owner.$repo.compare.tsx` | `/graftyard/edge/compare` (no head), `?head=release/0.4` (diverged, conflicting), `?head=devi/ratelimit-on-errors`, `?head=mira/idempotent-retry` (existing PR), `?head=main` (same branch), `?base=mira/idempotent-retry&head=main`, `?head=devi/graphql-batching`, `?head=nonexistent`, `?base=nope&head=main`, `?fail=pulls-compare`, `?fail=code-branches`, `?fail=pulls-create`; `/graftyard/web/compare?head=lin/dark-diff` and Swap (behind case) | Reached from "New pull request"; both pickers; Swap; Files and Commits tabs; unified and split; Create pull request expand; empty title, which shows "Add a title."; a valid PR (#32, with Enter); a draft PR with the switch, Preview, and reviewers (#31, landing with lin and graftyard/edge pending); the create fault keeps the form with "Pull request not opened"; commit links; 390px viewport | ISSUES |
| `$owner.$repo.pull.$number.tsx` | edge `/pull/1`, `/5`, `/9`, `/14`, `/17`, `/31`, `/32`, `/999`, `/abc`; raft `/pull/2`; tabs `?tab=commits,checks,files`, `&view=split`, `&run=<id>`; faults `pull, pulls-events, comments, pulls-reviews, pulls-comments, pulls-threads, pulls-requirements, graphql, pulls-commits, files, repo, checks, pulls-suites, pulls-annotations, actions-annotations, code-statuses, pulls-check-run, post-comment, pulls-update, issues-issue-labels, issues-assignees, pulls-request-reviewers, pulls-rerun, pulls-merge` | **Conversation:** posting a comment (optimistic, persists across tabs), editing a comment, delete with a confirm dialog and Escape, comment fault rollback, title edit (empty shows "A title is required.", Escape cancels, save persists and writes a timeline event), close and reopen, base branch change, convert to draft and back, the reviewer, assignee, and label pickers (add, remove, each fault rolls back with a toast), a thread reply, resolve and unresolve, dismiss review (empty message is refused), agent widgets on #9 and #17, the session-log link. **Commits:** list and commit links. **Checks:** run list, `?run=`, re-run a single run (queued, in progress, done), Re-run all, the re-run fault, annotations, commit statuses. **Files:** file tree jump, unified and split, a 1,450-line virtualized file scrolled in both views, a line comment (empty is refused), Start a review with a pending badge, then Finish your review as Comment. **Review box:** own-PR labels, Request changes with an empty body (422 shown in the form), Approve on raft #2. **Merge box:** blocked states (changes requested, failing check, behind, conflicts, draft), Update branch, merge and squash default messages, Cancel, the merge fault (toast, PR stays open), a squash merge, Delete branch, the closed box, the merged box. The 390px viewport. | ISSUES |

Not covered: the write faults `pulls-review-create`, `pulls-review-submit`, `pulls-review-discard`, `pulls-review-dismiss`, `pulls-reply`, `pulls-comment`, `pulls-comment-edit`, `pulls-update-branch`, and the GraphQL draft and resolve writes; the Discard review button; rebase and merge-commit merges (only their default messages were checked). Viewed checkboxes do not exist in the UI (`web/src/areas/pulls/files-tab.tsx` has none, although `components/diff.tsx:68` leaves a header slot for one). The README does not promise them, so they are not filed as an issue.

## Issues

### PULLS-1 (high): "Delete branch" reports success but the branch stays deletable, and a second click fails with 422
- Repro: open http://localhost:4173/graftyard/edge/pull/5 (merged), or merge raft #2. Click **Delete branch**.
- Expected: the box changes to "devi/ratelimit-on-errors was deleted." with **Restore branch**, and the timeline shows a "deleted the head branch" event.
- Actual: the toast says "Deleted devi/ratelimit-on-errors", but the box still says "can be safely deleted" and still shows **Delete branch**. After a reload it is the same. A second click toasts "Changing the head branch failed: HTTP 422 (HTTP 422)" (the message repeats the status). No `head_ref_deleted` event appears. The branches API no longer lists the branch.
- Screenshot: `pr5-after-delete-branch.png`
- Suspected cause: `useHeadBranch` (`web/src/areas/pulls/mutations.ts:201-220`) calls `DELETE /git/refs/heads/...`, which the code area serves (`web/src/mocks/areas/code.ts:407-424`) and which drops only `code.branches`. `head_exists` comes from the pulls graph (`web/src/mocks/areas/pulls-db.ts:545`), and only `deleteBranch()` in `pulls-db.ts:816` updates that graph. Nothing calls it for this request, so the two stores disagree. Restore (`POST /git/refs`, `code.ts:369`) has the same split. The 422 text comes from `describe()` in `mutations.ts:54`. The action also has no confirmation step.

### PULLS-2 (medium): Auto-merge has no UI
- Repro: open any open PR, for example http://localhost:4173/graftyard/edge/pull/1 or raft #2 while its required check is pending, and look at the merge box.
- Expected: README ("Areas", `pulls`: "merge box, auto-merge") promises enable and disable auto-merge from the merge box.
- Actual: the box offers only a method select and the merge button. `rg -i auto.?merge web/src/areas/pulls` finds nothing, and the only mentions are the repo setting (`areas/repo-admin/general.tsx:405`) and a mock comment (`mocks/areas/pulls.ts:1169`). Enabling and disabling auto-merge could not be tested.
- Suspected location: `web/src/areas/pulls/merge-box.tsx` (`MergeForm`, around line 380).

### PULLS-3 (medium): Commit links on the PR Commits tab and the compare Commits tab fail for every commit except the head
- Repro: open http://localhost:4173/graftyard/edge/pull/1?tab=commits and click `817341f`.
- Expected: the commit page renders.
- Actual: `/graftyard/edge/commit/817341fd…` shows "Could not load this commit: Validation Failed" and "Could not load files: Validation Failed". `GET /repos/graftyard/edge/commits/817341f…` answers 422. The head `5ab886f` works. The same happens on `/graftyard/web/compare?head=lin/dark-diff`, where `5a40418` returns 422.
- Screenshot: `pr1-commit-link-broken.png`
- Suspected cause: the PR and compare commits come from the pulls graph (`web/src/mocks/areas/pulls-db.ts:148-160`, shas `sha(full:name:i)`), while `GET /commits/{ref}` (`web/src/mocks/areas/code.ts:508-518`) knows only the code area's commits (`code-repos.ts:186`, different shas such as `0f15f24`). The link is in `web/src/areas/pulls/commit-list.tsx:72`.

### PULLS-4 (medium): Compare against `devi/graphql-batching` fails although the picker offers it
- Repro: open http://localhost:4173/graftyard/edge/compare and pick compare `devi/graphql-batching`, or pick it as the base.
- Expected: a comparison, or at least a "nothing to compare" state.
- Actual: "Could not load comparison: Not Found".
- Screenshot: `compare-graphql-batching-404.png`
- Suspected cause: the branch picker reads `/branches` from the code area (`code-repos.ts:188` adds `devi/graphql-batching`), but compare resolves refs in the pulls graph (`mocks/areas/pulls.ts:957-960` with `resolveRef` in `pulls-db.ts:179`), whose plans (`pulls-seed.ts`) lack that branch.

### PULLS-5 (medium): A failing events or comments read takes down the whole conversation, merge box included
- Repro: open http://localhost:4173/graftyard/edge/pull/1?fail=pulls-events, or `?fail=comments`, `?fail=pulls-threads`, `?fail=pulls-comments`.
- Expected: only the timeline region errors. The merge box and the composer keep working, as README "Fault injection" says ("only the regions that read it show an error").
- Actual: one "Could not load conversation" alert replaces the description, the comments, and the merge box. With `pulls-reviews`, the sidebar is also replaced by "Could not load pull request details". Try again works after the fault is cleared.
- Screenshot: `pr1-fail-pulls-events.png`
- Suspected cause: the merge box is passed as a child of the `conversation` Region (`web/src/routes/$owner.$repo.pull.$number.tsx:99-105`, `Thread` at 193-207). `ConversationTab` suspends on `pullEventsQuery` (`areas/pulls/conversation-tab.tsx:61`), and the sidebar suspends on `reviewsQuery` (`areas/pulls/slots.tsx:30`).

### PULLS-6 (low): Split view of a virtualized diff misaligns rows that have long lines
- Repro: open http://localhost:4173/graftyard/raft/pull/2?tab=files&view=split and scroll inside `crates/raft/tests/joint_consensus.rs` to about line 1000.
- Expected: the old and new columns stay at 50/50 on every row.
- Actual: every `assert_eq!(…)` row (for example 1002, 1010, 1018, 1026) starts its right half far to the right, with the number gutter shifted and the code clipped ("Cor…").
- Screenshot: `pr2-split-virtualized-scrolled.png`
- Suspected cause: virtual rows are `absolute inset-x-0 min-w-max` (`web/src/components/diff.tsx:185`), and each split row is `grid grid-cols-2` (`diff.tsx:228`). With `min-w-max`, each row sizes its own columns from its content, so long rows grow wider than short ones. A fixed `grid-cols-[minmax(0,1fr)_minmax(0,1fr)]` or a shared width would fix it.

### PULLS-7 (low): Some sidebar and Files-tab writes do not show at once
- Repro: on http://localhost:4173/graftyard/edge/pull/1, open **Apply labels** and pick `docs`. With `?fail=issues-issue-labels`, nothing ever appears. Without the fault, the label appears only after the round trip. Line comments, replies, and edits on the Files tab also appear only after the server answers. Assignees and reviewers do show at once.
- Expected: README "Rules for an area": "Show writes at once where the UI can … and roll them back visibly".
- Actual: adding a label has no optimistic step. The optimistic update only filters the existing labels (`web/src/areas/pulls/mutations.ts:281-285`). `useLineComment` and `useReply` (`mutations.ts:391-411`) have no `apply` at all.

### PULLS-8 (low): The Conversation tab count is stale after posting or deleting a comment
- Repro: on http://localhost:4173/graftyard/edge/pull/1, post a comment.
- Expected: the badge goes from 7 to 8 at once.
- Actual: it stays at 7 until you switch tabs. After a delete, it also stays at 8 until a tab switch.
- Suspected cause: the count is `pr.comments + reviews.length` (`routes/$owner.$repo.pull.$number.tsx:144`). The issues `commentsCollection` `afterWrite` (`areas/issues/collections.ts:155-156`) invalidates the issue queries, not `pullQuery`.

### PULLS-9 (low): "Clear filters" leaves the old text in the search box
- Repro: on http://localhost:4173/graftyard/edge/pulls, type `retry`, then click **Clear filters**.
- Expected: the box empties along with `?q`.
- Actual: the URL drops `q` and the list shows 3 again, but the box still reads "retry".
- Screenshot: `list-clear-filters-stale-search.png`
- Suspected cause: the input is uncontrolled, `defaultValue={q}` (`web/src/routes/$owner.$repo.pulls.tsx:104`).

### PULLS-10 (low): The PR page overflows horizontally at 390px
- Repro: set the viewport to 390×844 and open http://localhost:4173/graftyard/edge/pull/1 (also `?tab=files` and `?tab=checks`).
- Expected: no horizontal page scroll.
- Actual: `document.documentElement.scrollWidth` is 490. The tab bar ("Files changed 3" ends at x=490) and the comment cards run off the right edge.
- Screenshot: `pr1-narrow.png`
- Suspected cause: the tab bar `nav` (`routes/$owner.$repo.pull.$number.tsx:156`) has no `overflow-x-auto` or wrap. The compare page and the list fit (scrollWidth 390).

### PULLS-11 (low): The `pulls-annotations` fault key does nothing for seeded PR check runs
- Repro: open http://localhost:4173/graftyard/edge/pull/1?tab=checks&fail=pulls-annotations.
- Expected: the Annotations region errors.
- Actual: the annotations load (200). Only `?fail=actions-annotations` breaks them, because the Actions handler (`web/src/mocks/areas/actions.ts:321-330`) answers first for runs Actions created, and those include every seeded PR #1 run. The Mock panel's `pulls-annotations` switch is therefore misleading on this page.

## Checked and fine
- The list's state tabs, filters, sorts, `#n` search, empty states, and the unknown-repo error all work. Read faults stay inside their regions, and Try again recovers.
- Compare: the existing-PR notice, the same-branch message, the behind state, Swap, the empty-title error, the create fault, and draft creation with reviewers all work.
- Header and Conversation: title edit, close and reopen, draft toggle, base change, comment add, edit, delete, and rollback, the label, assignee, and reviewer faults rolling back with toasts, resolve, reply, and dismissing a review with a required message.
- Checks: re-run moves through Queued and In Progress to Success, a failed re-run toasts, and the statuses fault stays contained.
- Merge: Update branch unblocks raft #2, a failed merge keeps the PR open, and a squash merge flips the header and box at once. The pending review and approve flows update the sidebar and requirements.
- The 1,450-line file virtualizes (51 rendered rows out of 28,924 px of scroll height).
- The console showed only the 404 and 503 errors the faults are meant to produce, plus repeated 404s for `/user/starred/graftyard/edge`. That read is outside this slice, from the shell star button. There were no React warnings or uncaught errors.
