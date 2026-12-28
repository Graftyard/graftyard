# QA report: CODE slice

I tested in session `qa-code` against the shared preview at http://localhost:4173. The viewer was `mira`. I mostly ran at 1280x800@2x, with one pass at 390x844@2x. Repos: `graftyard/edge` (the big seed), `graftyard/raft` and `graftyard/web` (small), `graftyard/.github` (one commit, no root README), `mira/dotfiles` (no commits) and `graftyard/nope` (does not exist). Screenshot paths below are relative to this folder.

Overall: **ISSUES**. All 9 routes were covered, and the slice has 13 issues.

## Coverage

| Route | URLs tested | What I exercised | Result |
| --- | --- | --- | --- |
| `$owner.$repo.index.tsx` (overview, file tree, README, clone menu) | `/graftyard/edge`, `/graftyard/raft`, `/graftyard/web`, `/graftyard/.github`, `/mira/dotfiles`, `?fail=code-readme,code-tree-commits`, `?fail=code-languages,code-contributors` | Ref picker: filter, Branches/Tags tabs, picking a tag goes to `/tree/v0.2.0`. Branch and tag counts. Directory links. README render. Languages and contributors sidebar. "See contributor graphs". Clone menu: HTTPS/SSH/CLI tabs, copy button (shows Copied), Download ZIP/tarball. Faults and "Try again" recovery after clearing faults in the Mock panel. Narrow layout. Edit counts update after commits and branch deletes. | ISSUES (CODE-1, CODE-3) |
| `$owner.$repo.tree.$.tsx` | `/graftyard/edge/tree/main`, `/tree/v0.2.0/crates/wire/src`, `/tree/mira/idempotent-retry/crates/wire` (ref with a slash), `/tree/main/no/such/dir`, `/tree/nosuchref`, `/tree/main/README.md`, `/graftyard/nope/tree/main`, `/graftyard/raft/tree/main/src` (Add file), `?fail=code-tree`, `?fail=code-resolve` | Side file tree expand/collapse, `..` parent link, breadcrumbs. Tag shows "Switch to a branch to add files". Add file: empty name error, existing name error ("A file with this name already exists here."), nested `notes/qa.md` created, and it shows in the tree and the directory. Path that does not exist shows an empty state. Focus ring is visible on the ref picker. | ISSUES (CODE-3, CODE-4) |
| `$owner.$repo.blob.$.tsx` (edit, delete, commit dialog) | `/blob/main/crates/wire/src/retry.rs`, `#L9-L11`, `/blob/main/docs/images/topology.png` (binary image), `/blob/main/assets/fixtures/ghes-3.22-recordings.tar.zst` (LFS pointer), `/blob/main/README.md`, `?edit=true`, `/blob/v0.3.0/README.md` (edit and delete disabled with a reason), `/blob/main/crates` (a directory), `/blob/main/does/not/exist.rs`, `?fail=code-contents`, `?fail=code-put-file`, `?fail=code-delete-file` | Line click and shift-click set `#L3-L7`. A deep link highlights lines. Wrap, Copy code, Copy path, Raw download, Blame/History links, markdown Preview/Code toggle. Edit: empty message shows "Write a commit message.", Preview changes shows the diff, Enter submits, the commit shows at once and persists through client navigation (overview README, commit count 85 to 86, contributors 29 to 30). A faulted edit rolls back and shows "Commit failed … Your changes are still here." Delete: dialog, Escape closes it, a fault shows "Delete failed … unchanged", delete to main works, invalid and existing new-branch names give field errors, delete to a new branch works. | ISSUES (CODE-2, CODE-13) |
| `$owner.$repo.blame.$.tsx` | `/blame/main/crates/wire/src/error.rs`, `/blame/main/docs/images/topology.png`, `/blame/main/nope.rs`, `/blame/main/crates`, `?fail=code-blame` | Heat legend, commit links, line links go to `blob#L5`, View file, horizontal scroll for long lines, narrow layout, fault plus Try again. | ISSUES (CODE-5) |
| `$owner.$repo.commits.$.tsx` | `/commits/main`, `?author=lin`, `?author=nobody`, `?page=2..5`, `/commits/main/crates/wire/src/retry.rs`, `/commits/main/no/such/path`, `/commits/lin/learner-reads`, `?fail=code-commits` | Day grouping, expand a description, author filter, path filter (debounced, writes `?path=`), Clear filters, Newer/Older (disabled at both ends, 85 commits over 5 pages), copy SHA, browse at a commit, ref switch, empty state, fault. | ISSUES (CODE-11) |
| `$owner.$repo.commit.$sha.tsx` | `/commit/21cb3e06…db026`, `/commit/c69e7bf…` (via the parent link), `/commit/deadbeef`, `?fail=code-statuses`, `?fail=code-commit`, `?fail=code-create-status` | Header, parent link, Browse files, copy SHA, diff, "View … at", Statuses: Add form (empty context error, add a failure context, combined state goes to Failure from 3 contexts), fault rollback, Check runs empty state, narrow layout. | ISSUES (CODE-4, CODE-6, CODE-12) |
| `$owner.$repo.branches.tsx` | `/graftyard/edge/branches`, `?tab=yours/active/stale/all`, search, `/mira/dotfiles/branches`, `?fail=code-branches`, `?fail=code-rename-branch,code-delete-branch` | Tabs, search, ahead/behind, PR links (`/pull/1` renders), copy name. Create: empty, spaces, existing name, from tag v0.2.0 (lands in Stale, correct for a 10-month-old tip). Rename: same name, existing name, success, fault rollback. Delete: confirm dialog text, fault rollback, success; overview count goes 7 to 6. Default and protected rows have delete disabled. Empty state. Narrow layout. | ISSUES (CODE-7, CODE-10) |
| `$owner.$repo.tags.tsx` | `/graftyard/edge/tags`, `/graftyard/web/tags` (empty), `?fail=code-tags` | Sort by Tag both ways, filter ("No tags match."), annotated messages, tag links go to tree, commit links, copy SHA, zip/tar.gz, rows per page, empty state, fault. | ISSUES (CODE-1) |
| `$owner.$repo.pulse.tsx` (Insights) | `/graftyard/edge/pulse`, `?tab=contributors`, `?tab=commits`, `?tab=code-frequency`, `?tab=punch-card`, `?tab=traffic`, `/mira/dotfiles/pulse` (+ contributors, punch-card), `?fail=code-insights`, `?fail=code-punch-card` | Every subview renders by URL and from the side nav. Repo tab Insights is active. Empty states on dotfiles. Faults are contained. The charts briefly render at about 110px before they size to the container, so wait about 2 s before a screenshot. | ISSUES (CODE-8, CODE-9) |

The console showed no React warnings and no uncaught errors on any page. The only console errors are logged API failures (404/422/503), and they match the error states listed below.

## Issues

### CODE-1: Tag and clone "Download" links navigate to an unreachable host (medium)
- Repro: open http://localhost:4173/graftyard/edge/tags and click **zip** on any row. The same happens with **Download ZIP** or **Download tarball** in the overview's **Code** menu.
- Expected: the archive downloads through the mocked `/api/v3/repos/{o}/{r}/zipball|tarball/{ref}` handlers, which exist in `web/src/mocks/areas/releases.ts:357-380` and which the releases area uses through `useDownload`.
- Actual: the tab navigates away from the app to `https://ghes.graftyard.test/api/v3/repos/graftyard/edge/zipball/refs/tags/v0.4.0-rc.1` and shows "This site can't be reached".
- Screenshot: `tag-zip-click.png`, `clone-menu.png`
- Suspected: `web/src/routes/$owner.$repo.tags.tsx:127-140` and `web/src/areas/code/slots.tsx:265-276` render plain `<a href={…zipball_url}>`. They should fetch through `api.GET` the way `web/src/areas/releases/parts.tsx:71-104` does.

### CODE-2: A failed commit to a new branch leaves the branch behind, and the retry then fails (medium)
- Repro: open http://localhost:4173/graftyard/edge/blob/main/rustfmt.toml?fail=code-delete-file, click Delete this file, choose **Create a new branch for this commit**, enter `qa/half` and click Commit deletion. You get "Delete failed". Click Commit deletion again.
- Expected: a failed write rolls back fully, so the retry works after the fault clears, or the dialog knows the branch already exists.
- Actual: the second attempt shows "Branch already exists". `qa/half` now shows on /branches. The same path exists for edit and add file through `putFile`.
- Screenshot: `delete-newbranch-retry-after-fault.png`, `branches-after-qa.png`
- Suspected: `web/src/areas/code/editor.tsx:210-227` (`onBranch`) creates the ref before the commit and never deletes it when `deleteFile` or `putFile` fails (lines 481-490 and 252-266).

### CODE-3: A repository with no commits shows errors instead of an empty state (medium)
- Repro: open http://localhost:4173/mira/dotfiles, then /mira/dotfiles/tree/main and /mira/dotfiles/commits/main.
- Expected: an empty-repo state (the directory component already has "This directory is empty / Add a file to start it."), with no README panel. Branches, tags and Insights on the same repo do show empty states.
- Actual: red boxes "Could not load files / Not Found / Try again" and "Could not load README / Not Found". Tree shows "Could not load this directory". Commits shows "Could not load commit history". `/graftyard/.github` (no root README) also shows a red "Could not load README" box instead of hiding the panel.
- Screenshot: `overview-dotfiles.png`, `dotfiles-tree-main.png`, `dotfiles-commits-main.png`, `overview-github.png`
- Console: `[error] {status: 404, … message: "Not Found"}` five times
- Suspected: `web/src/mocks/areas/code.ts:731-732` (tree-commits) and the resolve and commits handlers answer 404 when the default branch has no commit. `web/src/areas/code/slots.tsx:69-77` wraps "files" and "README" in a `Region` without `hideNotFound`, and has no empty branch for them.

### CODE-4: An unknown ref, repo, or commit SHA shows a raw API error with a useless "Try again" (medium)
- Repro: open http://localhost:4173/graftyard/edge/tree/nosuchref, http://localhost:4173/graftyard/edge/commit/deadbeef, or http://localhost:4173/graftyard/nope/tree/main.
- Expected: a not-found state such as "No branch, tag or commit named nosuchref" or "Commit not found", like the blob and tree pages already show for a missing path ("No file at …", "Nothing at …").
- Actual: "Could not load this directory / Not Found / Try again". The commit page shows three red boxes: "Could not load this commit / Validation Failed", "Could not load files / Validation Failed" and "Could not load statuses / Not Found". Retrying can never succeed.
- Screenshot: `tree-badref.png`, `commit-badsha.png`, `repo-missing.png`
- Console: `[error] {status: 422, … "Validation Failed"}` twice, `[error] {status: 404 …}`
- Suspected: `web/src/routes/$owner.$repo.tree.$.tsx:46` and the commit route's regions (`web/src/routes/$owner.$repo.commit.$sha.tsx:48-62`) do not handle a 404 or 422 from `resolveQuery` and `commitQuery`.

### CODE-5: Blame on a binary file, a directory, or a missing path shows an error box (medium)
- Repro: open http://localhost:4173/graftyard/edge/blame/main/docs/images/topology.png, then `/blame/main/crates` and `/blame/main/nope.rs`.
- Expected: an empty state like the blob page shows ("crates is a directory / Browse it", "No file at …", or "Blame is not available for binary files").
- Actual: "Could not load blame lines / Not Found / Try again" for the PNG. "Could not load blame / crates is not a file / Try again" for the directory and the missing path.
- Screenshot: `blame-binary.png`, `blame-dir.png`, `blame-missing.png`
- Suspected: `web/src/routes/$owner.$repo.blame.$.tsx:62` throws for any non-file. `web/src/mocks/areas/code.ts:751-758` returns 404 for binary blobs.

### CODE-6: The commit page overflows horizontally on a narrow viewport (low)
- Repro: set the viewport to 390x844 and open http://localhost:4173/graftyard/edge/commit/21cb3e064d5e1b4ed6cbdc43b43f9931ab1db026.
- Expected: the diff scrolls inside its panel.
- Actual: the page scrolls sideways (document scrollWidth is 732 at a 390 viewport). "3 deletions" and the diff lines run off the right edge.
- Screenshot: `narrow-commit-21cb3e064d5e1b4ed6cbdc4.png`
- Suspected: `web/src/routes/$owner.$repo.commit.$sha.tsx:52`. The grid uses `minmax(0,1fr)` only at `lg:`, so below `lg` the single implicit column is `auto` and the files `<section>` (line 147) grows to the diff's width. It needs `grid-cols-1`, `min-w-0` or `minmax(0,1fr)` at every size.

### CODE-7: Branch rows are unreadable on a narrow viewport (low)
- Repro: set the viewport to 390x844 and open http://localhost:4173/graftyard/edge/branches.
- Expected: the branch name stays readable and badges wrap.
- Actual: names truncate to one character ("m", "r", "l"). The Default badge, avatar, "Protected" badge and "devi updated" overlap each other.
- Screenshot: `narrow-branches.png`
- Suspected: `web/src/routes/$owner.$repo.branches.tsx:230-268`. The `flex-1 min-w-0` name block shrinks to nothing next to the fixed-width ahead/behind (`w-28`) and PR (`w-16`) spans, and the badges have no `shrink-0`.

### CODE-8: The Insights "Traffic" subview is missing (medium)
- Repro: open http://localhost:4173/graftyard/edge/pulse?tab=traffic, or look at the Insights side nav.
- Expected: `web/README.md` lists the code area's Insights as "pulse, contributors, commits, code frequency, punch card, traffic".
- Actual: there is no Traffic entry. `?tab=traffic` falls back to Pulse. No traffic route, query, or `/traffic/*` mock handler exists in the web app.
- Screenshot: `insights-traffic.png`
- Suspected: `web/src/routes/$owner.$repo.pulse.tsx:21-27` (TABS) and `web/src/mocks/areas/code.ts` (it has no `/repos/{owner}/{repo}/traffic/views|clones|popular/*` handlers).

### CODE-9: Insights never count new commits, and the Commits "by day" chart is always empty (medium)
- Repro: commit an edit to README.md on main (it shows "Update README.md, 25 seconds ago" under Pulse's "Latest commits"), then look at Pulse, Contributors, and Commits.
- Expected: participation, "Commits in 4 weeks", contributor counts and the weekly chart include the new commit. "By day, week of …" shows the current week's commits.
- Actual: Pulse still says 49 commits in 52 weeks and 4 in 4 weeks. `/stats/commit_activity` still totals 49. Contributors does pick up the commit (mira 30), so the two views disagree. "By day, week of Nov 8" is all zeros for the seed even though the weekly chart has commits two days earlier. Today is 2026-12-26, so the 52-week window ends seven weeks ago.
- Screenshot: `pulse-after-new-commit.png`, `insights-commits.png`
- Suspected: `web/src/mocks/areas/code-stats.ts:60` pins `const NOW = Date.parse("2026-11-08T12:00:00Z")`, and `commitActivity` and `participation` (lines 84-125) window on it. `web/src/areas/code/insights.tsx:278,305` shows `data.at(-1)`, the empty week that contains NOW.

### CODE-10: The create-branch dialog keeps a stale server error, and the source picker shows a branch icon for a tag (low)
- Repro: on http://localhost:4173/graftyard/edge/branches, click New branch, enter `lin/learner-reads` and click Create branch. You get "Branch already exists". Change the name to `qa/from-tag` and pick the tag `v0.2.0` as Source.
- Expected: the error clears when the name changes, and the picker shows a tag icon for a tag.
- Actual: "Branch already exists" stays under the new name until the next submit. The picker shows the git-branch icon next to `v0.2.0`. The same icon appears on `/tree/v0.2.0`.
- Screenshot: `create-branch-from-tag.png`
- Suspected: `web/src/routes/$owner.$repo.branches.tsx:374,414` (`serverErrors` is reset only in `onSubmit`) and `web/src/areas/code/refs.tsx:86-91` (the icon only tells a SHA apart from everything else).

### CODE-11: The commits path filter input keeps a stale value after switching refs (low)
- Repro: on http://localhost:4173/graftyard/edge/commits/main, type `crates/raft` into Filter by path. You get 6 commits and `?path=crates%2Fraft`. Then switch the ref picker to `lin/learner-reads`.
- Expected: the filter carries over, or the input clears.
- Actual: the URL drops `?path` and the list shows all 20 commits on the page, but the input still says `crates/raft` and the header says "History of edge". The input disagrees with what is shown.
- Screenshot: `commits-branch-switch-stale-path.png`
- Suspected: `web/src/routes/$owner.$repo.commits.$.tsx:75` (`useState(path)` is never synced from the URL) together with `useSwitchRef` in `web/src/areas/code/refs.tsx:183-194`, which drops search params.

### CODE-12: A failed "Add status" has no inline error, and the toast covers the submit button (low)
- Repro: open http://localhost:4173/graftyard/edge/commit/21cb3e064d5e1b4ed6cbdc43b43f9931ab1db026?fail=code-create-status, click Add, enter context `ci/qa` and click Report status.
- Expected: the rollback shows an error in the form, as the file editor and delete dialog do.
- Actual: the optimistic row is removed (correct), but the only feedback is the toast "Could not add the status: Service Unavailable". The toast sits on top of the Report status button for several seconds. The same toast placement covers the Cancel button in the file editor.
- Screenshot: `status-fault.png`, `edit-fault.png`
- Suspected: `web/src/routes/$owner.$repo.commit.$sha.tsx:294-299`. `onError` sets only field errors, and a 503 has none.

### CODE-13: The blob header says "1 lines" (low)
- Repro: open any one-line file, for example `/graftyard/raft/blob/main/src/notes/qa.md` after creating it with Add file.
- Expected: "1 line".
- Actual: "1 lines · 10 Bytes".
- Screenshot: `raft-added-nested.png`
- Suspected: `web/src/areas/code/blob-view.tsx:169`.

## Notes and assumptions
- Writes live in the tab's in-memory store, and I made them in my own tab: a README edit on edge/main, deletes of `crates/wire/src/link.rs` and `retry.rs`, branches `qa/delete-retry`, `qa/half`, `qa/from-tag` → `qa/renamed`, deletion of `tomas/label-objects`, status `ci/qa`, and file `notes/qa.md` on raft. A reload resets them, so they do not affect other testers.
- These things worked and are not reported: fault containment for every read key I tried (`code-readme`, `code-tree-commits`, `code-tree`, `code-contents`, `code-resolve`, `code-branches`, `code-tags`, `code-commits`, `code-commit`, `code-statuses`, `code-blame`, `code-insights`, `code-punch-card`, `code-languages`, `code-contributors`), rollback for every write key (`code-put-file`, `code-delete-file`, `code-rename-branch`, `code-delete-branch`, `code-create-status`), Escape closing dialogs and popovers with focus returned to the trigger, and the narrow layouts of overview, blob, blame, commits, tags and Insights.
- When I first saw "Nothing to show." on the ref picker's Tags tab, it came from my tool clearing the filter without an input event. It does not reproduce with real typing.
