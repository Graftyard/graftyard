# ACTIONS slice QA report

Session `qa-actions`, against the static preview at http://localhost:4173 (seed viewer `mira`). All screenshots are in this folder. Overall: **ISSUES**.

Scope note: re-run all/failed, workflow enable/disable, cache delete, runner writes and org runner groups are **not in the app on purpose**. Commit 43cbd7af7 ("M8-WP4 F415") removed them with their controls, and `decisions/DECISIONS.md` "`actions-lists`" records why: no edge op backs them. I did not report those controls as missing. The README still lists org runner groups, which is ACTIONS-9.

## Coverage

| Route | URLs tested | Exercised | Result |
| --- | --- | --- | --- |
| `$owner.$repo.actions.index` | `/graftyard/edge/actions`, `?branch=main`, `?actor=tomas&status=failure`, `?page=2`, `?page=3`, `?page=9`, `?fail=actions-runs,actions-workflows`, `/graftyard/raft/actions`, `/graftyard/.github/actions`, `/mira/dotfiles/actions`, 390px | Loaded by URL and from the repo Actions tab. Tested the branch, event, status and actor filters (debounced, URL-synced), Clear filters, the empty filter result, Previous/Next pagination and its disabled state, run links, and the workflow sidebar. Both regions faulted, then recovered with Try again after Mock → Clear all faults. A dispatched run's row moved queued → in_progress with no reload. Console clean. | ISSUES (3, 4) |
| `$owner.$repo.actions.workflows.$workflowId` | `/graftyard/edge/actions/workflows/7839271` (Deploy), `7806471` (Chaos), `7385393` (Bench, no dispatch), `7218785` (Stale, deleted), `123` (unknown), `?fail=actions-dispatch`, `?fail=actions-workflow-source`, 390px | Opened from the sidebar. Tested View workflow file (collapsible YAML), the Run workflow popover with every input type, client required-field errors, server 422 field errors (`version is not valid`, `environment is not valid`), a dispatch fault ("Not started" plus toast, popover stays open), a source fault (inputs region and workflow-file region), the no-dispatch message, the deleted-workflow note with Run hidden, and "No such workflow". Successful dispatches navigated to the new run. Escape closes the popover. | ISSUES (5, 8) |
| `$owner.$repo.actions.runs.$runId` | `/graftyard/edge/actions/runs/11820436` (waiting on production), `11820437` (PR #1, live byte-diff), `11820438` (queued GPU bench), dispatched runs, `999`, `abc`, `?fail=actions-graph,actions-artifacts,actions-pending,actions-annotations`, `?fail=actions-cancel`, `?fail=actions-review`, `?fail=actions-artifact-delete`, 390px | Checked the header, status, duration ticking, the job graph and its job links, and annotations. Review deployments: approve with a comment, reject with an empty comment (422 "comment is required"), reject with a comment, review fault (toast, dialog stays), Escape. Review history updates. Cancel: optimistic Cancelled, rollback on fault. Artifact download (zip toast), delete (optimistic), and delete rollback on fault. All four regions faulted independently and recovered. Status and graph advanced live after approve. | ISSUES (1, 2, 7) |
| `$owner.$repo.actions.runs_.$runId.job.$jobId` | `/graftyard/edge/actions/runs/11820437/job/31002207` (live), `/job/31002204` (rustfmt failure), `#step:2:9`, `#step:2:8`, `#step:2:13`, `?q=diff`, `/job/999`, a dispatched Chaos job with `?fail=actions-log-relay`, `?fail=actions-logs`, `?fail=actions-jobs`, 390px | The live relay streamed: Live badge, lines growing, a "streaming" cursor, then a switch to the saved log on end. With the relay faulted, the page showed "Live stream unavailable, showing saved logs (refreshing)" and then the full saved log. Step expand/collapse and `##[group]` fold toggles work. A failed step auto-opens. Search highlights matches, shows per-step and total counts, syncs `?q=`, and clears. Line-number links set the hash and highlight the line, and a deep link opens the folded group and scrolls to it. Logs and jobs faults are contained, with a working Try again. | PASS |
| `$owner.$repo.settings.actions.general` | `/graftyard/edge/settings/actions/general`, `?fail=actions-permissions` | Opened from the settings sidebar. The form is read-only by design and every control is disabled. The fault is contained and the sidebar still works. | PASS |
| `$owner.$repo.settings.actions.runners` | `/graftyard/edge/settings/actions/runners`, `?fail=actions-runners` | Lists both runners with labels. The Active/Idle state matched mock `busy` (edge-runner-01 was running the PR #9 CI job). The fault is contained. Read-only by design. | PASS |
| `$owner.$repo.settings.actions.caches` | `/graftyard/edge/settings/actions/caches`, `?ref=refs/heads/main`, `?ref=refs/heads/release/0.4&sort=size_in_bytes&direction=asc`, `?fail=actions-caches,actions-cache-usage`, 390px | Checked the usage bar (5.9 GB of 10 GB, 18 caches), the branch filter (18 → 3 rows), and the sort select (URL-synced). Both regions faulted independently. Cache delete is removed by design. | PASS |
| `$owner.$repo.settings.secrets.actions` | `/graftyard/edge/settings/secrets/actions`, `?tab=variables`, `?fail=actions-secrets-write`, `?fail=actions-variables-write`, `?fail=actions-secrets,actions-repo-org-secrets`, `?tab=variables&fail=actions-variables,actions-repo-org-variables`, `/graftyard/raft/settings/secrets/actions`, 390px | Secrets: name validation (empty, leading digit, `GITHUB_` prefix), create (uppercased, sealed), update with the name read-only, delete with confirm (Cancel and Escape keep the row), delete rollback on fault. Variables: create, duplicate-name 422 shown as a field error, rename plus value edit, optimistic create rolled back on fault. Writes survived a tab switch. The org secrets and variables lists, the "the organization's settings" link, and the environment secrets panel all render. | ISSUES (6) |
| `orgs.$org.settings.secrets.actions` | `/orgs/graftyard/settings/secrets/actions`, `?fail=actions-org-secrets`, `/orgs/mira/settings/secrets/actions` | Opened from the org settings sidebar. Tested create with All repositories and with Selected repositories ("Choose at least one repository" when none is ticked; a repo picked through its label is saved). The new secret showed up in graftyard/raft's inherited list. Edit and the read fault work. A non-org shows "Could not load organization". | PASS |
| `orgs.$org.settings.variables.actions` | `/orgs/graftyard/settings/variables/actions`, `?fail=actions-org-variables`, `?fail=actions-org-variables-write` | Tested value edit, delete rollback on fault, and the read fault. Editing a Selected variable starts with an empty picker and asks again. That is documented in `secrets.tsx` (the edge serves no repository list), so I did not report it. | PASS |
| Org runner groups | none | No route exists. The feature was removed in 43cbd7af7 (see the scope note). | n/a (see 9) |

Every route's console was checked on a clean load: no warnings and no page errors. The only console errors are the logged 404/503 `ApiError`s that injected faults and unknown ids produce on purpose.

## Issues

### ACTIONS-1 (high): the deployment review banner never appears on a run that reaches "waiting" while you watch it
- Repro:
  1. Open `/graftyard/edge/actions/workflows/7839271`.
  2. Click Run workflow, set "Where to deploy" to `production`, leave version as `main`, and submit.
  3. Stay on the run page it opens.
- Expected: when the `production` job reaches Waiting, the "Waiting for review … Review deployments" banner appears.
- Actual: the status changes to "Waiting" and the graph shows production waiting, but the banner never appears (I waited about 30 s). The API already returns the pending deployment: `GET …/runs/11820447/pending_deployments` → `["production"]`. The banner only appears after navigating away and back. On this page the reviewer has no way to approve.
- Screenshot: `run-waiting-no-review-banner.png`
- Cause: `pendingDeploymentsQuery` has no `refetchInterval`, and nothing invalidates it when the polled run or jobs change status (`web/src/areas/actions/queries.ts:134-144`; the page renders it at `web/src/routes/$owner.$repo.actions.runs.$runId.tsx:76-78`).

### ACTIONS-2 (medium): the artifacts panel stays stale after a live run finishes
- Repro:
  1. Dispatch Deploy (defaults) from `/graftyard/edge/actions/workflows/7839271`.
  2. Watch the run page until the status reads Success.
- Expected: `Artifacts (1)` with `edge-worker`.
- Actual: the panel still says `Artifacts (0)` / "This run produced no artifacts." 10+ s after Success, while `GET …/runs/11820447/artifacts` returns `total_count: 1`.
- Screenshots: `run-live-deploy.png`, `run-artifacts-stale.png`
- Cause: `artifactsQuery` (`web/src/areas/actions/queries.ts:122-132`) does not poll and is not invalidated when the run completes. The same staleness affects annotations: `annotationsQuery` keys off the jobs stamp, so it does follow.

### ACTIONS-3 (medium): an out-of-range page shows "Page 9 of 3" with no rows and no message
- Repro: open `/graftyard/edge/actions?page=9`.
- Expected: clamp to the last page, or show an empty state.
- Actual: the header says "39 workflow runs", the list is empty, and the pager reads "Page 9 of 3".
- Screenshot: `runs-page-9.png`
- Cause: `RunList` handles only `total_count === 0` and never compares `page` with `pages` (`web/src/areas/actions/runs.tsx:248-296`). `validateRunSearch` accepts any integer above 1 (`runs.tsx:46-55`).

### ACTIONS-4 (medium): repositories without Actions data show "Not Found" errors instead of an empty state
- Repro: open `/mira/dotfiles/actions` or `/graftyard/.github/actions`. Both are real repos (`GET /repos/mira/dotfiles` → 200).
- Expected: an empty workflow list and "This workflow has no runs yet." (GHES answers 200 with `total_count: 0`).
- Actual: "Could not load workflows / Not Found / Try again" and "Could not load workflow runs / Not Found / Try again". Try again can never succeed.
- Screenshot: `runs-no-actions-repo.png`
- Cause: the mock's `known()` checks the repo against `branches` from `world.ts`, which lists only edge, raft and web (`web/src/mocks/areas/actions.ts:25`, used at lines 132, 208 and 337). The settings mocks use the same `known` (`actions-settings.ts`).

### ACTIONS-5 (medium): the dispatch form offers an environment the server rejects
- Repro:
  1. On `/graftyard/edge/actions/workflows/7839271`, click Run workflow.
  2. Set "Where to deploy" to `preview` and submit.
- Expected: every listed environment can be dispatched to.
- Actual: 422, shown as "environment is not valid".
- Screenshot: `dispatch-preview-env.png`
- Cause: the select lists the releases area's environments (preview, production, staging) through `environmentsQuery` (`web/src/areas/actions/dispatch.tsx:205`). The Actions mock validates against its own list, which has only staging and production (`web/src/mocks/areas/actions-db.ts:64-68`, checked at `web/src/mocks/areas/actions.ts:186`).

### ACTIONS-6 (medium): "Manage environment" does a full page load and wipes every mock write
- Repro: on `/graftyard/edge/settings/secrets/actions`, click "Manage environment" on any environment.
- Expected: client navigation to `/graftyard/edge/settings/environments/<name>`.
- Actual: a hard navigation. A `window` marker set before the click was `undefined` afterwards, so every unsaved in-tab mock write is lost (secrets just added, dispatched runs).
- Cause: a raw `<a href>` with a stale comment saying the environments route is not in the tree (`web/src/routes/$owner.$repo.settings.secrets.actions.tsx:109-115`). The route now exists: `web/src/routes/$owner.$repo.settings.environments.$name.tsx`.

### ACTIONS-7 (low): deleting an artifact has no confirmation
- Repro: on `/graftyard/edge/actions/runs/11820436`, click the trash icon on `edge-worker`.
- Expected: a confirm step. Secrets and variables both confirm before deleting.
- Actual: the artifact is deleted at once.
- Cause: `onClick={() => remove.mutate(a.id)}` in `web/src/routes/$owner.$repo.actions.runs.$runId.tsx:340-346`.

### ACTIONS-8 (low): a fixed dispatch field keeps showing its old server error
- Repro:
  1. In the Deploy dispatch form, pick `preview` and submit (422 "environment is not valid").
  2. Switch to `production`, clear the version, and submit.
- Expected: the environment error goes away once a valid value is chosen.
- Actual: "environment is not valid" stays next to `production` beside the new "version is required" error, because the client validation stops the submit and `dispatch.error` still holds the old 422.
- Screenshot: `dispatch-stuck.png`
- Cause: `serverError` reads `dispatch.error` without resetting it on change (`web/src/areas/actions/dispatch.tsx:113,178`).

### ACTIONS-9 (low, docs): the README still promises org runner groups
- `web/README.md:65` lists "org runner groups" under `actions`, but commit 43cbd7af7 deleted the route, nav entry, queries and mocks on purpose (`decisions/DECISIONS.md`, "`actions-lists`"). The README line is stale. This is not a missing feature.

## Not covered or assumed
- Keyboard: Enter submits the dispatch, secret and review forms, and Escape closes the popover and dialogs. I did not audit tab order or focus rings in detail.
- In the 390px check, the only overflow was the shared repo tab bar, which scrolls horizontally and belongs to the shell slice. The job graph scrolls inside its own container on purpose.
- Some early misses were tool artifacts, re-verified by keyboard or a corrected selector: `fill ""` not clearing a React input, and `find label` on Base UI checkboxes.
