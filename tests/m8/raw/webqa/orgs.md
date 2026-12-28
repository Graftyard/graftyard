# ORGS slice: QA report

- **Session:** `qa-orgs`
- **Build under test:** http://localhost:4173, the static preview of `web/dist/client`
- **Viewer:** mira
- **Viewports:** 1280×800 @2x, plus 390×844 @2x for each page type, and 768 px for one check

**Overall result: ISSUES.** All 13 route files were covered and none were blocked. I found 11 issues: 0 high, 5 medium, 6 low.

Method: I loaded every route both by URL and through the app's own navigation, exercised each control, sent every write with valid and invalid input, and ran each read and write with its `?fail=` key or a sessionStorage fault set mid-session. I used the Mock panel switches to check that "Try again" recovers, checked Escape and Enter, and checked console errors. The only console errors were the expected 503/404 `ApiError` logs from injected faults and unknown ids. I saw no React warnings and no uncaught page errors.

## Coverage

| Route file | URLs tested | Exercised | Result |
| --- | --- | --- | --- |
| `$owner.index.tsx` | `/graftyard` (redirects to `/orgs/graftyard`), `/mira`, `/tomas`, `/lin`, `/devi`, `/nosuchuser`; `?tab=repositories\|stars\|followers\|following`; `?owned=member\|all`, `?sort=full_name`, `?language=Rust`, `?q=` | Org redirect, 404 page for an unknown login, every tab, follow and unfollow (optimistic count, and rollback with a toast under `users-follow`/`users-unfollow`), the following list updating after an unfollow, repo type, language, sort and search filters, empty filter result, faults `users-profile`, `users-orgs`, `users-repos`, `users-followers`, `stars` (each contained; Try again recovers after the fault is cleared), user-menu "Your profile" navigation, 390 px layout | ISSUES (ORGS-4, ORGS-8) |
| `orgs.$org.index.tsx` | `/orgs/graftyard`, `/orgs/nope` | README, popular repos, recent repos, "View all 4" link, people avatars and "View all people", top languages, every link target, faults `org`, `code-contents`, `orgs-repos`, `orgs-public-members`, `code-languages` (each contained), 390 px | ISSUES (ORGS-2, ORGS-9) |
| `orgs.$org.repositories.tsx` | `/orgs/graftyard/repositories` with every `kind`, every `sort`, `language=Rust`, `q=raf\|raft\|zzz` | Type, language and sort selects, search (matches name, description and topics), count line, both empty states (filter miss; "Forks" with none), New repository link to `/new`, fault `orgs-repos` (languages and list regions both error; Try again recovers), 390 px | ISSUES (ORGS-4, ORGS-8) |
| `orgs.$org.people.tsx` | `/orgs/graftyard/people`, `?tab=invitations`, `?tab=outside`, `?invite=true`, `?role=`, `?tfa=disabled`, `?q=` | Tab counts, role, 2FA and text filters, empty match, role change (optimistic, persists across navigation, rollback under `orgs-member-role`), last-owner guard (select and menu disabled), remove with confirm (Escape cancels, optimistic, persists, count updates, rollback under `orgs-member-remove`), make membership private (overview People updates), convert to outside collaborator, remove outside collaborator with confirm, invite dialog (empty, bad email, already-member errors, autocomplete, by login with role and team, by email as Owner, Cancel, Escape, Enter submits, fault `orgs-invite` keeps the dialog open with an error, `orgs-teams` errors the dialog region), cancel invitation (rollback under `orgs-invite-cancel`), faults `orgs-members`, `orgs-invitations`, `orgs-outside`, focus ring, 390 px | ISSUES (ORGS-5, ORGS-7) |
| `orgs.$org.teams.index.tsx` | `/orgs/graftyard/teams`, `?q=wire`, `?q=zzz`, `?new=true` | Tree with expand and collapse, filter that keeps ancestors, empty match, every team link, create form (empty, symbols-only and 422 "Already taken" field errors; the 422 error clears on edit; parent select; create redirects to the new team; parent's child count updates), fault `orgs-team-create` (inline and toast), fault `orgs-teams` | PASS |
| `orgs.$org.teams.$team.tsx` | `/orgs/graftyard/teams/edge`, `/qa-crew` (created), `/temp-team` (created), `/nope`; `?tab=teams\|repositories`, `?edit=true` | Tab counts, add member (empty and invalid errors, autocomplete, maintainer role, rollback and inline error under `orgs-team-member-add`), change member role, remove member (rollback under `orgs-team-member-remove`), inherited member badge, child teams, add repo (empty error, permission), change repo permission (persists; rollback under `orgs-team-repo-save`), remove repo (rollback under `orgs-team-repo-remove`), edit and rename (URL follows the new slug; old slug 404s), edit validation and Escape, delete with typed-slug confirm (fault `orgs-team-delete` keeps the dialog open with a toast; a real delete returns to the list), faults `orgs-team`, `orgs-team-children`, `orgs-team-repos`, 390 px | ISSUES (ORGS-2, ORGS-3) |
| `orgs.$org.settings.profile.tsx` | `/orgs/graftyard/settings` (redirects to `/profile`), `/orgs/graftyard/settings/profile` | Field errors for email, URL, billing (required) and length; save updates the org header at once and persists across navigation; the Update button is disabled when the form is clean; fault `orgs-profile-save` rolls the header back with inline and toast errors; rename dialog (name and typed-confirm errors, server 422 shown, queued state, Cancel rename); delete dialog (typed confirm gates the button; fault `orgs-delete` keeps the dialog open with a toast); 390 px | PASS |
| `orgs.$org.settings.member-privileges.tsx` | `/orgs/graftyard/settings/member-privileges` | Base permission select, every switch; turning off "Members can create" disables the three sub-switches; persists across navigation; fault `orgs-profile-save` rolls back the switch and the select with a toast; fault `org` contained | PASS |
| `orgs.$org.settings.audit-log.tsx` | `/orgs/graftyard/settings/audit-log`, `?actor=devi\|lin`, `?action=team\|git`, `?since=…&until=…`, an inverted date range, `?q=repo:edge`, `?include=` | Virtual scroll pagination to the end (365 events), actor, action, source and date filters, phrase line, search debounce, Clear filters, empty state, fault `orgs-audit` on the first page (contained; Try again recovers), fault `orgs-members` (actor select falls back), fault on the next page | ISSUES (ORGS-1, ORGS-10) |
| `orgs.$org.settings.hooks.index.tsx` | `/orgs/graftyard/settings/hooks` | List, last-delivery badges, Add and Edit links, list updates after create, edit and delete, fault `orgs-hooks` | PASS |
| `orgs.$org.settings.hooks.$hookId.tsx` | `/hooks/new`, `/510`, `/511`, `/512`, `/513` (created), `/999`, `/abc` | Create (URL required, URL scheme and "at least one event" errors; created hook redirects and pings), edit content type (persists), fault `orgs-hook-save` (inline and toast), delete with confirm (fault `orgs-hook-delete` keeps it open; real delete returns to the list), Ping (pending → 200 poll), Redeliver, delivery filter (success and failure), delivery detail with request and response tabs, faults `orgs-hook`, `orgs-hook-deliveries`, `orgs-hook-ping`, `orgs-hook-redeliver`, `orgs-hook-delivery` | ISSUES (ORGS-2, ORGS-6) |
| `orgs.$org.settings.rules.index.tsx` | `/orgs/graftyard/settings/rules` | List, enforcement badges, New tag and New branch links, list updates after create, edit and delete, fault `orgs-rulesets` | ISSUES (ORGS-11) |
| `orgs.$org.settings.rules.$rulesetId.tsx` | `/rules/3100`, `/3101`, `/3102` (created), `/9999`, `/new?target=branch\|tag` | Edit enforcement and add a bypass team (saved; history gains v2 by mira), new ruleset (name, repo-pattern and target errors; pattern add and remove; "Applies to N" preview; rule toggles; create), delete with typed confirm (fault `orgs-ruleset-delete` keeps it open; real delete), faults `orgs-ruleset`, `orgs-ruleset-history`, `orgs-ruleset-save` | ISSUES (ORGS-2) |

Routes covered: 13 of 13 route files in the slice.

## Issues

### ORGS-1 (medium): A failed audit-log next page retries forever and never shows an error

- **Repro:**
  1. Open `/orgs/graftyard/settings/audit-log?fail=` so the first page of 100 loads.
  2. Turn on fault `orgs-audit` from the Mock panel, or set it in sessionStorage.
  3. Scroll the log to the bottom.
- **Expected:** The next-page load fails visibly, for example with "Could not load more events" and a Try again button, and stops.
- **Actual:**
  - The footer stays on "100 events loaded, loading more…" indefinitely and no error ever appears.
  - The page keeps re-requesting `page=2` in a tight loop: 55 requests in 20 s, measured with `performance.getEntriesByType('resource')`.
  - When the fault is cleared, the loop picks up the next request and recovers on its own. While the fault is on, the user sees only a spinner and the mock gets hammered.
- **Screenshot:** `audit-nextpage-fault.png`
- **Console:** repeated `{status: 503 … message: "Service Unavailable"}`.
- **Suspected cause:** `web/src/areas/orgs/audit.tsx:68-70`.
  - The effect calls `fetchNextPage()` whenever `!isFetchingNextPage && last >= rows.length - 20`. After a failed page, `isFetchingNextPage` goes false, so the effect fires again right away.
  - `useSuspenseInfiniteQuery` does not throw for a next-page error when data already exists, so the `Region` never catches it.
  - Fix direction: check `isFetchNextPageError` (or `error`), stop auto-fetching, and render an inline retry.

### ORGS-2 (medium): An unknown org, team, webhook or ruleset shows a wall of "Not Found / Try again" boxes instead of a not-found page

- **Repro:** Open `/orgs/nope`, `/orgs/graftyard/teams/nope` (also an old slug after a rename, such as `/teams/qa-crew` after renaming it to QA Squad), `/orgs/graftyard/settings/hooks/999`, `/hooks/abc`, or `/orgs/graftyard/settings/rules/9999`.
- **Expected:** One not-found state, as `/nosuchuser` gets: "Not found. No page lives at this address."
- **Actual:**
  - Every region shows "Could not load … / Not Found / Try again": 5 boxes on the org page, 5 on the team page, 2 on the hook page and 2 on the ruleset page.
  - Each Try again just fails again. The org page also still shows the full tab bar for a nonexistent org.
- **Screenshots:** `org-unknown.png`, `team-unknown.png`, `hook-invalid-id.png`
- **Console:** `{status: 404 …}` for each region.
- **Suspected cause:**
  - `web/src/routes/orgs.$org.tsx:13-16` only prefetches `orgQuery`. Compare `$owner.index.tsx:63-71`, whose `beforeLoad` turns a 404 into `notFound()`.
  - The same is missing in the loaders of `orgs.$org.teams.$team.tsx:21-25`, `orgs.$org.settings.hooks.$hookId.tsx:9-14` (it skips a non-integer id instead of 404ing) and `orgs.$org.settings.rules.$rulesetId.tsx:13-19`.

### ORGS-3 (medium): A team's tab counts render full error alerts inside the tab links, which breaks the tab bar, and their Try again button navigates

- **Repro:**
  1. Open `/orgs/graftyard/teams/edge?fail=orgs-team`. The same happens with `orgs-team-children`, and on any unknown team.
  2. Click the Try again button inside the "Repositories" tab.
- **Expected:** A failed count shows nothing, or a small marker, and the tab bar keeps its height.
- **Actual:**
  - Each count is a full `Region` whose fallback is a large destructive `Alert`. The alerts sit inside the `<a>` tab links, so the tab bar grows to about 180 px and "Child teams" wraps onto two lines.
  - Clicking that Try again button navigated to `?tab=repositories`. The button is nested inside the link, which puts an interactive element inside another and is not valid HTML.
- **Screenshot:** `team-fault-team.png`
- **Suspected cause:** `web/src/routes/orgs.$org.teams.$team.tsx:76-78`: `<Region name={`${t} count`} …>` inside `<Link>`. The People page handles this correctly with `useQuery` and renders nothing on error (`orgs.$org.people.tsx:168-179`).

### ORGS-4 (medium): The language filter goes out of sync when the type changes; the select shows "All languages" while the list is still filtered

- **Repro:**
  1. Open `/orgs/graftyard/repositories`.
  2. Set Language to Rust, then set Type to Internal.
  3. Or open `/orgs/graftyard/repositories?kind=internal&language=Rust` directly.
- **Expected:** Either the language filter resets when it no longer applies, or the select still shows "Rust" so the user can clear it.
- **Actual:**
  - The URL keeps `language=Rust` and the list says "0 of 1 repositories / No repositories match these filters."
  - The Language select displays "All languages", because the only internal repo is TypeScript and there is no Rust option. The user cannot see why the list is empty, and choosing "All languages" again fires no change event.
  - The profile page has the same bug: `/mira?tab=repositories&owned=all&language=Rust`, then Type Owned.
- **Screenshot:** `org-repos-language-mismatch.png`
- **Suspected cause:**
  - `web/src/routes/orgs.$org.repositories.tsx:126-150`: `LanguageSelect` builds its options only from the current result set, but its value is the URL param.
  - `web/src/routes/$owner.index.tsx:166-218` has the same pattern.

### ORGS-5 (medium): The invite dialog promises search "by username or name", but name search does not work

- **Repro:**
  1. Open `/orgs/graftyard/people?invite=true`.
  2. Type `Tanaka` (Yuki Tanaka is not a member), then type `Yuki` and press Send invitation.
- **Expected:** Typing `Tanaka` suggests yuki, and `Yuki` resolves to the user.
- **Actual:**
  - `Tanaka` shows "Nobody matches. Press Invite to send to an email."
  - Submitting `Yuki` gives "No user has that name. Type a full email address." Only a typed login prefix such as `yu` works.
- **Screenshot:** `people-invite-name-search.png`
- **Suspected cause:**
  - `web/src/areas/orgs/people.tsx:393`: `items={candidates.map((c) => c.login)}`, so autocomplete filters on the login only.
  - The validator at about `people.tsx:378-386` and the `mutationFn` at about `people.tsx:331` also compare `p.login === v` only.
  - The text that makes the promise is at `people.tsx:371`.

### ORGS-6 (low): A delivery-detail fault shows inline text with no Try again

- **Repro:**
  1. Open `/orgs/graftyard/settings/hooks/510?fail=orgs-hook-delivery`.
  2. Click a delivery row.
- **Expected:** A contained error with Try again, as the brief requires.
- **Actual:** "Could not load the delivery: Service Unavailable" in red text with no retry control. The only way to retry is to collapse and expand the row.
- **Screenshot:** `hook-delivery-fault.png`
- **Suspected cause:** `web/src/areas/orgs/hooks.tsx:564-569`. Hand-rolled `useQuery` error branch; use a `Region` or add a retry button that calls `refetch`.

### ORGS-7 (low): At 390 px, the 2FA badge overlaps member names on the People page

- **Repro:**
  1. Set the viewport to 390×844.
  2. Open `/orgs/graftyard/people`.
- **Expected:** Name and login stay readable, and the badges wrap below the name.
- **Actual:**
  - The name column shrinks to about 46 px, so "Devi Raman", "Kenji Watanabe" and "Olu Adeyemi" wrap and the 2FA badge draws over the second line.
  - Measured on the devi row: the name link spans x 77–123.5 and the badge starts at x 111.8.
- **Screenshots:** `narrow-people-overlap.png`, full page `narrow-people.png`
- **Suspected cause:** `web/src/areas/orgs/people.tsx:215-217`. The row is `flex flex-wrap` with a `min-w-0 flex-1` name block, so the name shrinks before anything wraps. Give the name block a minimum width (for example `basis-40`) or wrap the controls onto their own line.

### ORGS-8 (low): At narrow widths, the repository search box collapses to an icon-only box

- **Repro:**
  1. Set the viewport to 390 px.
  2. Open `/orgs/graftyard/repositories` or `/mira?tab=repositories`.
- **Expected:** A usable search input.
- **Actual:**
  - At 390 px the input is 16 px wide, so only the magnifier shows and typed text is invisible.
  - At 768 px it is 81–98 px wide.
  - The People and Teams search boxes, which have fewer siblings, stay 180–227 px wide.
- **Screenshot:** `narrow-repos-search-collapsed.png`, from full page `narrow-repos.png`
- **Suspected cause:** The `InputGroup className="max-w-sm flex-1"` at `web/src/routes/orgs.$org.repositories.tsx:58` and `web/src/routes/$owner.index.tsx:184` has no minimum width. Add `min-w-48` or `basis-full sm:basis-auto`.

### ORGS-9 (low): The links in the org README go to an outside host and fail to load

- **Repro:**
  1. Open `/orgs/graftyard`.
  2. Click `edge`, `raft` or `web` in the README table.
- **Expected:** An in-app repository page, as the "Popular repositories" cards give.
- **Actual:** The browser navigates to `https://ghes.graftyard.test/graftyard/edge` and shows `chrome-error://chromewebdata/`.
- **Screenshot:** `readme-link-external.png` (the browser error page)
- **Suspected cause:**
  - The fixture `web/src/mocks/areas/code-repos.ts:351-353` writes `[edge](${HOST}/graftyard/edge)`.
  - `web/src/components/markdown.tsx` renders absolute links as is.
  - Fix either side: use relative links in the fixture, or have `MarkdownBody` rewrite same-host (`HOST`) links to in-app routes. I rated this low because only seed data links this way. The brief's "link broken" class would make it medium.

### ORGS-10 (low): The audit-log Source select cannot be set to "Web events" while Action is "Git"

- **Repro:**
  1. Open `/orgs/graftyard/settings/audit-log`.
  2. Set Action to "Git: clone, fetch, push". Source jumps to "All events".
  3. Set Source to "Web events".
- **Expected:** Either the choice applies, with an empty result and a hint, or the "Web events" option is disabled with an explanation.
- **Actual:** The select snaps back to "All events" with no feedback, and the phrase line stays at `include: all`.
- **Suspected cause:** `web/src/routes/orgs.$org.settings.audit-log.tsx:55` derives `include` from `action === "git"` when the param is unset. The onChange at about lines 84-88 maps "web" to `undefined`, which derives "all" again. This may be intended (git events only exist in the git and all sources), but the control gives no feedback.

### ORGS-11 (low): The rulesets list reads "1 repository patterns"

- **Repro:**
  1. Create an org ruleset that includes one repository pattern, such as `ed*`.
  2. Open `/orgs/graftyard/settings/rules`.
- **Expected:** "1 repository pattern"
- **Actual:** "Branch ruleset · 3 rules · 1 repository patterns". "1 rules" would also read wrong.
- **Suspected cause:** `web/src/areas/orgs/rulesets.tsx:105-109`.

## Assumptions and notes

- Writes live in the tab's memory and a reload resets them. For write faults on records created during the session, I set `sessionStorage['graftyard.fail']` in place instead of reloading with `?fail=`. A URL that still carries an empty `?fail=` overrides sessionStorage, so those checks used URLs without `fail`.
- Some clicks on the member-privilege switches at the bottom edge of the viewport did not register until I scrolled. That came from agent-browser's hit-testing, not from the app: a scrolled click and a DOM click both toggled and saved.
- Making mira's membership private removes her from the org overview's People list and leaves the org on her own profile. Both match GHES, so I did not report them.
- I did not test billing-manager invitations past the role badge, or deleting a team that has child teams. The seed delete flow only ran on leaf teams.
