# SHELL slice QA report

Session `qa-shell`, against the built preview at http://localhost:4173 (1280x800 @2x, plus 390x844 @2x). I read the code but did not edit any repository file. Every screenshot named below is in this folder, and I looked at each one.

Overall: **ISSUES**. All 13 routes in the slice load. Every nav entry (7 repo tabs, 5 org tabs, 14 repo-settings, 9 org-settings, 11 user-settings, 7 admin, 5 user-menu items, and 4 palette "Go to" items) goes to a page that renders, with the right entry marked active. The problems are in the repository and organization layouts: how they handle data that is missing or not found, and a few visual defects.

## Coverage

| Route file | URLs tested | Exercised | Result |
| --- | --- | --- | --- |
| `__root.tsx` | `/`, every page below | Logo link; search box (click, `/`, `Mod+K` toggle, Escape, typing "edge"/"raft", arrow keys + Enter, the "Search everything" Enter → `/search?q=edge`, each Go to item, `?fail=search` → "Search is unavailable for every type."); typing `/` inside a form field does not open the palette; notifications bell → `/notifications`, and `?fail=notifications` gives the "could not load" label and icon; Mock panel (lists the keys, switch on/off, "Clear all faults", badge count); theme toggle (persists across a reload); user menu (keyboard open, Escape gives focus back, all 5 items); Tab order and focus rings; 390px width; `?fail=user` | ISSUES (SHELL-5, SHELL-7) |
| `index.tsx` | `/`, `/?fail=repos`, `/?fail=user`, `/?fail=feed,stars` | Repo list (7 repos, each link), feed "Show more" (18→24 items), Your stars (updates after a star), Your agent tasks; each fault stays in its own region and Try again recovers | PASS |
| `$owner.$repo.tsx` | `/graftyard/edge`, `/graftyard/raft`, `/graftyard/web`, `/graftyard/.github`, `/mira/dotfiles`, `/mira/raft-notes`, `/mira/mira`, `/graftyard/nope`, `?fail=repo`, `?fail=watch,stars,admin-repo-forks` | Header on all 5 seeded repos plus 2 extra; h1 link; all 7 tabs on edge, .github and dotfiles (each loads; active tab correct); active tab on detail pages; Star (optimistic, survives navigation, unstar, and `star-toggle` fault rolls back with a toast); Watch menu (All activity, Participating, and `watch-update` fault rolls back with a toast); watchers/stargazers count links; Fork dialog (Escape, Cancel, empty name gives "A name is required.", a valid fork shows a toast, the count goes to 4, and the fork appears on home); forks count menu; clone menu (HTTPS/SSH/CLI tabs, Copy → "Copied", ZIP/tarball links, Escape) | ISSUES (SHELL-1, SHELL-2, SHELL-4, SHELL-6) |
| `$owner.$repo.index.tsx` | same repos | About (language, license, open-issues link → issues; counts match: edge 22 = 19 issues + 3 PRs, raft 2 = 1 + 1, web 2), topics, sidebar widgets | ISSUES (SHELL-3) |
| `orgs.$org.tsx` | `/orgs/graftyard` + 5 tabs, `?fail=org`, `/orgs/nope-org` | Header, verified badge, location/blog, every tab, fault contained to the header | ISSUES (SHELL-1) |
| `$owner.$repo.settings.tsx` | `/graftyard/edge/settings/*` (14 sections), also on .github and dotfiles | Clicked every sidebar link; each renders with no region error and the right active entry; 390px layout | PASS |
| `$owner.$repo.settings.index.tsx` | `/graftyard/edge/settings`, `?fail=x` | Redirects to `/settings/general` and keeps `?fail=` | PASS |
| `orgs.$org.settings.tsx` | `/orgs/graftyard/settings/*` (9 sections) | Clicked every sidebar link; each renders | PASS |
| `orgs.$org.settings.index.tsx` | `/orgs/graftyard/settings`, `?fail=x` | Redirects to `/profile` and keeps search | PASS |
| `settings.tsx` | `/settings/*` (11 sections) | Clicked every sidebar link; each renders; 390px layout | PASS |
| `settings.index.tsx` | `/settings`, `?fail=x` | Redirects to `/settings/profile` | PASS |
| `stafftools.tsx` | `/stafftools/*` (7 sections) | Clicked every sidebar link; each renders; 390px layout | PASS |
| `stafftools.index.tsx` | `/stafftools`, `?fail=x` | Redirects to `/stafftools/overview` | PASS |
| Not found | `/nobody-here`, `/this/is/a/very/deep/url/that/does/not/exist`, `/graftyard/edge/nope-tab`, `/graftyard/nope`, `/graftyard/nope/issues`, `/graftyard/nope/settings`, `/nobody-here/nope`, `/orgs/nope-org`, `/orgs/nope-org/settings`, `/settings/nope`, `/stafftools/nope` | User, deep URL and unknown tab get the proper "Not found" page. A missing repo or org does not (SHELL-1) | ISSUES |

Console: the home, edge, org, settings and admin pages log no errors or React warnings. Each region that fails with a 404 (SHELL-1, SHELL-3, SHELL-4) logs `[error] {status: 404, ... message: "Not Found"}` once per failed query, because a thrown query error reaches the error boundary. `agent-browser errors` stayed empty throughout.

## Issues

### SHELL-1: A nonexistent repository or organization shows a "Could not load" error with Try again, not a not-found page (medium)

- Repro: open http://localhost:4173/graftyard/nope (also `/graftyard/nope/issues`, `/graftyard/nope/settings`, `/nobody-here/nope`, `/settings/nope`, `/stafftools/nope`) and http://localhost:4173/orgs/nope-org.
- Expected: the app's "Not found / No page lives at this address." page, as `/nobody-here` and `/graftyard/edge/nope-tab` show.
- Actual: the repo layout renders with "Could not load repository / Not Found / Try again" twice (header and About), the full tab strip pointing at a repo that does not exist, and an empty main column. `/graftyard/nope/settings` shows 8 region errors. `/orgs/nope-org` shows the org tab strip and 5 region errors. Try again can never succeed. `/settings/nope` and `/stafftools/nope` fall through to the repo route as owner `settings` or `stafftools`, so a mistyped settings or admin URL says "Could not load repository".
- Screenshots: `notfound-repo.png`, `notfound-repo-settings.png`, `notfound-settings-nope.png`, `notfound-org.png`; for comparison, `notfound-user.png`, `notfound-deep.png`.
- Console: one `[error] {status: 404 ...}` per failed region.
- Suspected: `web/src/routes/$owner.$repo.tsx:12-15` and `web/src/routes/orgs.$org.tsx:13-16` only `prefetchQuery` in the loader. `web/src/routes/$owner.index.tsx:62-74` shows the working pattern: `ensureQueryData` in `beforeLoad`, and `throw notFound()` on an `ApiError` 404.

### SHELL-2: Watch and Star are missing from the header of mira/dotfiles, mira/raft-notes, mira/mira and graftyard/.github (high)

- Repro: open http://localhost:4173/mira/dotfiles or http://localhost:4173/graftyard/.github. Compare with http://localhost:4173/graftyard/web.
- Expected: Watch (with count) and Star (with count) buttons, as on edge, raft and web. These are repos the home page lists as the viewer's own.
- Actual: only Fork and Code appear. The network log shows 404s for `GET /api/v3/repos/mira/dotfiles/subscription`, `/subscribers?per_page=100` and `/user/starred/mira/dotfiles`. The slot region uses `hideNotFound`, so the whole "watch and star" widget disappears. The viewer cannot star or watch their own repositories. Forks created in the session (for example mira/web) have the same gap. Releases and environments return 404 for these repos the same way (`releases-db.ts:289`, `deployments-db.ts:402`).
- Screenshots: `repo-mira-dotfiles.png`, `repo-graftyard--github.png` (no Watch or Star) beside `repo-graftyard-edge.png`.
- Suspected: `web/src/mocks/world.ts:264-268`. `findRepo` searches only `repositories = [edge, raft, web]`, while the other repos live in the core store (`db.addRepo` in `mocks/areas/orgs-db.ts:248` and `mocks/areas/code-repos.ts:312`). Its callers are in `web/src/mocks/areas/activity.ts:115,123,377,406,418,425,436`. They should look up `db.state(owner, repo)`, as the code area does.

### SHELL-3: Overviews of empty repos show "Could not load files / Not Found / Try again" where an empty state belongs (medium)

- Repro: open http://localhost:4173/mira/dotfiles, http://localhost:4173/mira/raft-notes, or a repo you just forked (fork graftyard/web, then open http://localhost:4173/mira/web).
- Expected: an empty-repository state (for example "This repository is empty" with the clone URL), with no destructive error. `graftyard/.github` has no root README, so it should show no README panel, not an error.
- Actual: two red alerts, "Could not load files: Not Found" and "Could not load README: Not Found", each with a Try again that cannot succeed. The bar also reads "0 branches" while the header shows `main` as the default branch. On `graftyard/.github` the file list renders, but "Could not load README / Not Found" appears below it. The Actions tab on `.github` and dotfiles shows "Could not load workflows / Not Found" the same way (the actions slice covers that page).
- Screenshots: `repo-mira-dotfiles.png`, `repo-raft-notes-overview.png`, `repo-graftyard--github.png`.
- Console: `[error] {status: 404 ...}` × 4–5 per load.
- Suspected: `web/src/areas/code/slots.tsx:71-77`. The `files` and `README` Regions have no `hideNotFound` or empty branch. The mock answers 404 for a repo with no commits: `web/src/mocks/areas/code.ts:731-732` (tree-commits) and `:780` (readme). `codeRepo` in `mocks/areas/code-repos.ts:369-375` creates an empty code store with no `main` commit.

### SHELL-4: The forks menu links to forks that do not exist (medium)

- Repro: on http://localhost:4173/graftyard/web, click the "3 forks" count, then click `devi/web` (also `lin/web`, `tomas/web`; the same happens on edge and raft).
- Expected: the fork's repository page.
- Actual: `/devi/web` shows "Could not load repository / Not Found / Try again". The seeded forks are listed by `GET /repos/{owner}/{repo}/forks` but are never added to the repo store.
- Screenshots: `forks-menu.png`, `fork-link-devi-web.png`.
- Suspected: `web/src/mocks/areas/repo-admin-db.ts:825-840` (`seededForks` builds `repository(...)` records without `db.addRepo`), and the link at `web/src/areas/repo-admin/slots.tsx:92-95`.

### SHELL-5: With `?fail=user`, the user menu's error alert overflows the top bar (low)

- Repro: open http://localhost:4173/?fail=user.
- Expected: a compact error in the top-right slot (for example an error icon with a retry button) that fits the 48px header.
- Actual: the full destructive Alert (about 174×100 px) renders in the header. Its top is at y=-26, so the "Could not load user" title is cut off above the viewport, and its lower half covers the page under the header. The rest of the page works, and its Try again recovers the menu.
- Screenshot: `fault-user.png`.
- Suspected: `web/src/routes/__root.tsx:84`. `<Region name="user">` uses the default Alert fallback from `web/src/components/region.tsx:38-50`; the header slot needs a compact fallback.

### SHELL-6: No repo tab is active on Releases, Deployments, Stargazers and Watchers (low)

- Repro: open http://localhost:4173/graftyard/edge/releases (also `/deployments`, `/stargazers`, `/watchers`).
- Expected: one tab marked active, as on tree, commits, branches, tags (Code), labels and milestones (Issues), and compare (Pull requests).
- Actual: no tab in the strip is underlined.
- Screenshot: `tab-none-releases.png`.
- Suspected: `web/src/areas/core/nav.ts:11-19`. The `match` list for Code omits `/$owner/$repo/releases`, `/releases/tag/$tag`, `/deployments`, `/stargazers` and `/watchers`. The releases and activity areas add no `match` of their own.

### SHELL-7: At 390px the top-bar search box shrinks to a clipped stub (low)

- Repro: `set viewport 390 844 2`, then open http://localhost:4173/.
- Expected: a usable search control (the full box, or an icon button).
- Actual: the box is about 60px wide and shows only the search icon, one clipped glyph of the placeholder, and the `/` key hint. It still opens the palette when clicked. The rest of the narrow layouts are fine: no horizontal overflow (`scrollWidth` 390 on home, repo, org, repo settings, admin, user settings), and the repo and org tabs scroll sideways.
- Screenshots: `narrow-home.png`, `narrow-graftyard-edge.png`.
- Suspected: `web/src/areas/activity/topbar.tsx:47` (`w-full max-w-72 min-w-0` with the visible placeholder span and Kbd), inside `web/src/routes/__root.tsx:73-77`.

## Assumptions and notes

- My forks of graftyard/web and graftyard/raft (to test the fork write) changed only my tab's in-memory store, and a reload resets it.
- "Clear all faults" in the Mock panel does not clear regions already showing an error; each one needs its Try again. The brief describes this as expected ("Try again works after clearing the fault"), so I did not report it.
- Other slices test the tab pages themselves in depth. For those pages I only checked that they load without a crash or a not-found page.
