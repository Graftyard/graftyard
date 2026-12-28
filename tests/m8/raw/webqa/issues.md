# QA report: ISSUES slice

Session `qa-issues`, built app at http://localhost:4173, viewport 1280x800@2x, with narrow checks at 390x844@2x. Seed data came from `web/src/mocks/areas/core-db.ts` and `issues-db.ts`. Writes were done by client-side navigation (`__TSR_ROUTER__.navigate`) or clicks, so the in-memory store survived. A full reload resets it: after one, the issue created as #31 answers 404, which the brief says to expect.

Overall: **ISSUES**. All 8 routes were covered.

## Coverage

| Route | URLs tested | Exercised | Result |
| --- | --- | --- | --- |
| `$owner.$repo.issues.index.tsx` | `/graftyard/edge/issues` with `?page=2`, `?page=9` (clamped), `?sort=oldest\|comments\|updated`, `?q=%2312`, `?q=rate`, `?q=zzzz`, `?filters=` for state closed/all, author is/is not, label any/all/none, assignee is/none/is-not-none, milestone 2/none/not 2,4, label+milestone combined; `/mira/dotfiles/issues` (empty) | The Open/Closed/All counts match the seed (19/7/26) and stay right after create (20/7/27), close (18/8), label/milestone writes and a milestone delete. Also tested: filter bar built through the UI (Add filter > Label > has any of > bug), Clear, sort menu, search debounce, pager links, Labels/Milestones/New issue buttons, pinned card, faults `issues`, `issues-labels`, `issues-milestones`, `issues-assignable` with Try again, narrow layout, and the console (clean). | ISSUES (1, 2, 3, 5) |
| `$owner.$repo.issues.new.tsx` | `/graftyard/edge/issues/new` | An empty title shows the server 422 under the field plus an alert and a toast. A valid create with body, 2 labels, 2 assignees and milestone v0.5.0 goes to `/issues/31`, which shows everything with timeline events, and the list counts update. Also tested: picker filtering, Enter submits, autofocus on Title, Cancel, the `issues-create` fault (alert, form kept, nothing added to the list), the pickers' read faults, and narrow layout. | PASS |
| `$owner.$repo.issues.$number.tsx` | `/graftyard/edge/issues/2`, `/3`, `/4`, `/6`, `/17`, `/24`, `/29`, `/31` | Title edit: a blank title gets a 422 field error; a rename updates the title and adds a "changed the title" event. Description edit with preview. Comment: empty is blocked; posting bumps the comment count. Comment edit (empty is blocked, the edit shows "edited"), comment delete with a confirm dialog and Escape, and the count drops. Reactions toggle and add from the picker. Close as not planned and reopen. Lock with a reason shows the badge, the notice and a hidden composer; unlock. Pin shows a badge and a pinned card on the list. Label, assignee and milestone pickers update the sidebar, list and milestone counts. Faults: `issue`, `comments`, `issues-timeline`, `issues-reactions`, `markdown` (reads) and `issues-update`, `issues-issue-labels`, `issues-lock`, `post-comment`, `issues-react` (writes) all roll back with a toast or alert. Also checked narrow layout and keyboard (Escape closes the lock dialog and the title editor). | ISSUES (1, 6) |
| `$owner.$repo.labels.tsx` | `/graftyard/edge/labels`, `?q=zzz`, `/mira/dotfiles/labels` | Create: a blank name gets "Name can't be blank."; bad hex `zz12` gets "Use six hex digits." with no request sent; `#ABCDEF` is normalised; a duplicate `BUG` gets "Name has already been taken."; a valid label shows at once. Rename `perf` to `performance` reaches the issues, the filter and the open counts. Delete `wontfix` after a confirm removes it from closed #29. The open counts match the list. Faults `issues-labels`, `issues-label-delete`, `issues-label-update` roll back. Narrow layout checked. | PASS |
| `$owner.$repo.milestones.index.tsx` | `/graftyard/edge/milestones`, `?state=closed`, `?sort=due-desc\|complete\|incomplete\|title`, `/graftyard/raft/milestones` (empty) | Open/Closed counts (4/1, then 5/1 after create). Progress numbers match the list's milestone filter except for v0.5.0 (issue 1). Close and reopen move a milestone between tabs. Delete has a confirm with Cancel; after delete its issues lose the milestone. All sorts tested, plus the empty state and faults `issues-milestones`, `issues-milestone-update`, `issues-milestone-delete` (rolled back with a toast). | ISSUES (1) |
| `$owner.$repo.milestones.new.tsx` | `/graftyard/edge/milestones/new` | A blank title shows the 422 on the field; a duplicate `v0.4.0` gets "already been taken". Created with a description and a due date of Dec 31, 2026 from the calendar, then redirected to `/milestones/6`. | PASS |
| `$owner.$repo.milestones.$number.tsx` | `/graftyard/edge/milestones/2`, `/3`, `/6`, `/99` | Header, due/past-due text, progress, Open/Closed tabs, issue links, All milestones / Edit / New issue buttons. A missing milestone shows the region error "Not Found". Faults `issues-milestone` and `issues` tested. Narrow layout is broken (issue 4). | ISSUES (1, 4) |
| `$owner.$repo.milestones.$number_.edit.tsx` | `/graftyard/edge/milestones/6/edit`, `/2/edit` | Prefilled. A blank title shows the 422. Renaming, clearing the due date and saving redirect to the detail page, and the change shows in the list. The `issues-milestone` fault was tested. | PASS |

The console showed no errors or React warnings on any route at load. The only errors logged were the 404/503 messages from deliberately missing records and faults.

## Issues

### ISSUES-1 (high): issue #17 and agent PR #17 share a number in `graftyard/edge`, so #17 opens the wrong item and its milestone counts disagree

Repro:
1. Open http://localhost:4173/graftyard/edge/issues?page=2. The row "#17 Honour If-Modified-Since on issue lists" links to `/graftyard/edge/issues/17`.
2. Click it. The page shows "Benchmark learner reads and pick the learner by lag #17" (codex-connector's draft PR) instead.
3. Open http://localhost:4173/graftyard/edge/milestones/3. The header says "3 open", but the list under it shows only 2 issues (#6, #27).
4. Open `/graftyard/edge/issues?filters=[{"f":"milestone","op":"is_any_of","v":["none"]}]`. The list includes issue #17. The seed plan in `issues-db.ts` puts #17 in milestone 3 (v0.5.0), but the PR took it.

Expected: issue numbers are unique per repository, so #17 opens the issue in the list and every count agrees with its list. Actual: `GET /repos/graftyard/edge/issues?state=all` returns two records with `number: 17` (`17:3:Benchmark learner…` and `17:-:Honour If-Modified-Since…`).

Screenshots: `issue-17-duplicate.png`, `list-17.png`, `milestone-3-mismatch.png`.

Suspected cause:
- `web/src/mocks/areas/agents-db.ts:904-905` seeds a PR with the hard-coded `number: 17`.
- `web/src/mocks/areas/issues-db.ts:533` seeds issue 17 on top of core-db's issues 1–16.
- `find()` in `web/src/mocks/areas/issues.ts` and `byNumber` in `issues-db.ts` take the first match. `issuesCollection`, keyed by number (`web/src/areas/issues/collections.ts:81`), keeps only one of the two.

The PR needs a free number, for example 31 or higher, chosen the way `openAgentPull` does with `max+1`, at seed time after issues-db.

### ISSUES-2 (medium): the search box keeps old text after `q` is cleared by navigation

Repro:
1. Open http://localhost:4173/graftyard/edge/issues?q=rate. The list shows 1 open issue.
2. Click the repository's **Issues** tab.
3. The URL becomes `/graftyard/edge/issues` and the list shows all 19 open issues, but the search input still reads "rate". Browser back and forward have the same mismatch.

Expected: the input reflects the URL's `q`. Actual: it keeps the stale value, so the box claims a filter that is not applied.

Screenshot: `search-stale.png`.

Suspected cause: `web/src/routes/$owner.$repo.issues.index.tsx:148` uses an uncontrolled `defaultValue={q}`, so a later change to `q` never reaches the input. Fix it with a key on `q` or a controlled value.

### ISSUES-3 (low): after an `issues` fault, "Try again" on the list leaves the "pinned issues" region showing its error

Repro:
1. Pin #2.
2. Open http://localhost:4173/graftyard/edge/issues?fail=issues. Both "Could not load pinned issues" and "Could not load issues" appear.
3. Clear the fault in the Mock panel and click **Try again** on the issues region.
4. The list reloads (19/7/26), but "Could not load pinned issues — Service Unavailable" stays until its own Try again is clicked, even though the data it needs is loaded.

Screenshot: `fault-pinned-stuck.png`.

Suspected cause: both regions read `issuesCollection`, but each `Region` has its own error boundary, and reloading the collection does not reset the pinned region's boundary. See `web/src/routes/$owner.$repo.issues.index.tsx:107-113`.

### ISSUES-4 (low): the milestone detail header breaks at 390 px

Repro: at viewport 390x844, open http://localhost:4173/graftyard/edge/milestones/2.

Actual: the title is clipped to "v0.4." and butts against "All milestones". "Past due by Nov 20, 2026" and "Created by mira 2 months ago" wrap one word per line in a column about 90 px wide.

Expected: the three buttons wrap below the title, as the issue page's header does.

Screenshot: `narrow-milestone.png`.

Suspected cause: `web/src/routes/$owner.$repo.milestones.$number.tsx:90`. The `<div className="flex gap-2">` button group neither wraps nor shrinks, so it starves the `min-w-0 flex-1` title column at line 65.

### ISSUES-5 (low): a repository with no issues shows "No results matched your search." as its headline

Repro: open http://localhost:4173/mira/dotfiles/issues. It shows "No results matched your search." above "There are no issues here yet." No search or filter is active.

Expected: a plain empty-state headline when `filtered` is false.

Suspected cause: `web/src/routes/$owner.$repo.issues.index.tsx:405`, which prints the headline unconditionally.

### ISSUES-6 (low): a timeline read fault hides the whole conversation, including the issue body and the comment box

Repro: open http://localhost:4173/graftyard/edge/issues/2?fail=issues-timeline. Only "Could not load comments" shows: the opening post, the existing comments and the composer are gone. The comments read itself works, since `?fail=comments` shows the same region error. Try again recovers once the fault is cleared.

Expected: a failed timeline read shows its error in the timeline only, so the body and the comment box stay usable. That is how reactions behave: they hide alone.

Screenshot: `fault-timeline.png`.

Suspected cause: `useTimelineEvents` is read inside the `Thread` component, which wraps the whole `comments` region (`web/src/routes/$owner.$repo.issues.$number.tsx`, `IssuePage` and `Thread`). The timeline events have no `Region` of their own.

## Notes (not filed)

- Reaction buttons show empty boxes in headless screenshots. This is the orb's Chromium lacking an emoji font; the DOM holds the right emoji.
- Once, after a failed lock on #3, clicking the composer's **Comment** button through agent-browser sent no request. A DOM click on the same button posted it, and a second run on #4 posted normally. I could not reproduce it reliably. It may have been the error toast covering the button at that scroll position.
- Toggling a fault off in the Mock panel also strips `?fail=` from the URL, as documented. Clearing only sessionStorage while `?fail=` is still in the URL keeps the fault on, as `faults.ts` intends.
