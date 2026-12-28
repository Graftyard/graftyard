# RELEASES slice: QA report

Session `qa-releases`, served build at http://localhost:4173, viewport 1280x800@2x (narrow checks at 390x844@2x). Viewer `mira`. Every screenshot below was opened and inspected. Writes live in the tab's in-memory store, so a state built in one step can carry into the next one (for example, after I deleted `v0.2.0` I republished it).

Overall: **ISSUES** (7 of 7 routes covered, 8 issues: 1 high, 3 medium, 4 low).

## Coverage

| Route | URLs tested | Exercised | Result |
|---|---|---|---|
| `$owner.$repo.releases.index.tsx` | `/graftyard/edge/releases`, `?page=2`, `?fail=releases-list`, `?fail=releases-latest`, `?fail=releases-reactions`, `?fail=releases-react`, `/graftyard/web/releases` (empty), `/graftyard/raft/releases`, 390px | Reached from the repo sidebar "Releases" link. Checked the count line (published and drafts) and the draft, prerelease and Latest badges. Pagination at 4 per page (Next, Previous, disabled ends). Asset download (count goes 212 to 213, toast), zip source download, reaction toggle shown at once, reaction fault rolls back with a toast. Links to the tag page, the edit page (draft) and Tags. Empty state with its CTA. Each read fault stays inside its own region and recovers with Try again. | ISSUES (REL-1, REL-5) |
| `$owner.$repo.releases.new.tsx` | `/graftyard/edge/releases/new`, `?fail=releases-create,releases-notes`, `?fail=releases-upload`, 390px | Reached from "Draft a new release". Empty submit shows a field error. A tag with a space and an `a..b` tag show field errors. A tag already used by a release is rejected (`v0.3.0`). An existing tag without a release (`v0.2.0` after deleting it) shows "Existing tag" and locks the target. A new tag unlocks the target select (`release/0.4` chosen). Generate notes with a previous tag of "auto", Write and Preview tabs. Pre-release forces Latest off and disables it. Publish with an upload (create as draft, upload, then publish) works, and Remove takes a queued file out. Save draft lands on the list with a draft badge. Enter submits. Create and generate-notes faults show an Alert plus a toast. Upload fault lands on the edit page. | ISSUES (REL-1, REL-3, REL-7) |
| `$owner.$repo.releases.tag.$tag.tsx` | `/graftyard/edge/releases/tag/v0.3.0`, `/tag/v0.2.0`, `/tag/v9.9.9`, `/tag/v0.4.0` (draft), `?fail=releases-get`, `?fail=releases-delete`, 390px | Back link, Edit, asset and source downloads, reactions. The Delete confirm dialog closes with Escape and with Cancel. A delete fault keeps the dialog open and toasts. A real delete removes the release from the list and the count (5 to 4). An unknown tag or a draft tag shows a contained "Could not load release / Not Found" with Try again. | ISSUES (REL-5) |
| `$owner.$repo.releases.edit.$tag.tsx` | `/graftyard/edge/releases/edit/v0.7.0` (new draft), `/edit/v0.4.0` (seed draft), `/edit/v0.3.0`, `/edit/v9.9.9`, `?fail=releases-update`, `?fail=releases-asset-delete` | Prefilled fields. Uploading on a saved release works at once. Asset delete is shown at once and rolls back on a fault; a real delete persists to the tag page ("Assets 6"). Renaming the tag `v0.3.0` to `v0.3.1` plus a new title lands on the new tag page. "Convert to draft" works. Publishing a draft works. An update fault keeps the input and shows an Alert. A missing tag shows "No release uses the tag". | ISSUES (REL-1, REL-3) |
| `$owner.$repo.deployments.tsx` | `/graftyard/edge/deployments`, `?environment=staging`, `?environment=nope`, `?fail=deployments-list`, `environments`, `deployments-pending`, `deployments-statuses`, `deployments-create`, `deployments-review,deployments-delete`, `actions-review`, `/graftyard/web/deployments` (empty), 390px | Reached from the repo sidebar "Environments" widget and from the per-environment links. Environment filter and the History trail. A new deployment to staging moves through "Waiting 1 min", in progress and Active, and supersedes the old one, which becomes Inactive (mock timers). The branch-policy 422 shows as a field error. An empty environment name shows a field error. A new environment name creates the environment. Review dialog: Escape closes it; a fault rolls back and toasts; Approve with a comment moves to in progress and then success. Mark inactive and delete are shown at once and roll back on a fault. Each read fault is contained, and Try again recovers after clearing it in the Mock panel. | ISSUES (REL-2, REL-4, REL-6) |
| `$owner.$repo.settings.environments.index.tsx` | `/graftyard/edge/settings/environments`, `?fail=environments-delete`, `/graftyard/web/settings/environments` (empty), 390px | Reached from the settings sidebar. Rule summaries (reviewers, wait timer, branch policy) update after a save. Create: empty name, bad characters and a case-insensitive duplicate each show a field error; Escape closes; Enter creates and opens the detail page. Delete: confirm dialog, Cancel; a fault rolls back (2 back to 3) with a toast; a real delete works. Empty state. | PASS |
| `$owner.$repo.settings.environments.$name.tsx` | `/graftyard/edge/settings/environments/production`, `/staging`, `/canary` (new), `/nope`, `?fail=environments-update`, `environments-get`, `environments-policies`, `environments-secrets`, `environments-variables`, the write keys `environments-secret-put`, `-secret-delete`, `-variable-create`, `-variable-delete`, `-policy-create`, `-policy-delete`, `-policy-update`, 390px | Reviewers: add (combobox), remove, save; the change persists on the server and across navigation. Prevent self-review. Wait timer clamps 99999 to 43,200, and a saved value of 2 min shows on the index. Branch mode radios hide and show the policy panel. A save fault rolls back and shows an Alert plus a toast. Branch policies: empty pattern error, add, duplicate 422 as a field error, rename, delete. Secrets: name validation (empty, leading digit, `GITHUB_` prefix), add, update, delete. Variables: add, case-insensitive duplicate 422, edit, delete. Every write fault rolls back with a toast. Each read fault is contained, and an unknown name gives contained 404s. | ISSUES (REL-8) |

No console errors or React warnings came from the app. The only console `[error]` lines are the deliberate 503 and 404 responses logged by the query client while I tested faults. Keyboard focus rings are visible (`focus-visible.png`).

## Issues

### REL-1 (high): Unchecking "Set as the latest release" has no effect; the new release is still marked Latest

- Repro: open http://localhost:4173/graftyard/edge/releases/new, enter tag `v0.8.0`, uncheck "Set as the latest release", and click Publish release. The same happens when you publish the seed draft at `/graftyard/edge/releases/edit/v0.4.0`: its Latest checkbox starts unchecked because a draft is never latest, and you click Publish release.
- Expected: the new release has no Latest badge and the previous latest (`v0.3.0`) keeps it.
- Actual: the new release shows "Latest", and `GET /repos/graftyard/edge/releases/latest` returns it.
- Screenshots: `new-latest-unchecked.png` (box unchecked), `new-latest-unchecked-result.png` (v0.8.0 marked Latest), `latest-after-publish-unchecked.png`.
- Suspected cause: `web/src/mocks/areas/releases-db.ts:297-300`. `latest()` falls back to the newest full release whenever `latestId` is null, and `create` (line 352) only sets `latestId` when `make_latest !== "false"`. A `"false"` therefore leaves the fallback in charge, which picks the newest release. Pin the old latest when `make_latest` is `"false"`. Related: `web/src/areas/releases/release-form.tsx:87` defaults `makeLatest` to `false` for every saved release, so publishing a draft never asks to become latest.

### REL-2 (medium): The deployments list offers Delete on failed and error deployments, and every such delete fails

- Repro: open http://localhost:4173/graftyard/edge/deployments and click the trash icon on the preview "Error" deployment (`Delete deployment 1257`) or the staging "Failed" one.
- Expected: either the deployment is deleted, or no Delete control is shown for it.
- Actual: the row disappears and comes back, with the toast "Deployment not deleted: We cannot delete an active deployment unless it is the only deployment in a given environment." Deleting an Inactive deployment works.
- Screenshot: `delete-failed-deployment-422.png`.
- Suspected cause: the UI shows Delete for any final state other than success (`web/src/routes/$owner.$repo.deployments.tsx:302`), but the mock refuses any state that is not `inactive` (`web/src/mocks/areas/deployments.ts:90`). The two rules need to match. GHES refuses only an active deployment, so the mock's rule is the likelier one to fix.

### REL-3 (medium): After an upload fails on create, the failed files disappear and cannot be retried

- Repro: open http://localhost:4173/graftyard/edge/releases/new?fail=releases-upload, enter tag `v0.9.1`, attach a file, and click Publish release.
- Expected: the edit page lists the failed file with its error and a Retry button, as the toast promises ("Fix the files and publish").
- Actual: the app moves to `/releases/edit/v0.9.1`, but the Assets panel shows only an empty drop zone. The failed file and its error are gone, and the user has to find and attach the file again.
- Screenshot: `new-upload-fault.png`.
- Suspected cause: `web/src/areas/releases/release-form.tsx:117-128` navigates to the edit route, which mounts a new `ReleaseForm` with a new `useAssetUploads` state (`web/src/areas/releases/uploads.tsx:26`), so the failed `Upload` rows are thrown away.

### REL-4 (low): A deleted environment keeps a deployments group but loses its filter entry

- Repro: delete `preview` at http://localhost:4173/graftyard/edge/settings/environments, then open http://localhost:4173/graftyard/edge/deployments.
- Expected: the filter and the groups agree. Either the preview deployments go away with the environment, or the filter still lists preview.
- Actual: the filter shows All, production and staging, while the list still has a "preview 1" panel that the filter cannot select.
- Screenshot: `deployments-after-env-delete.png`.
- Suspected cause: `deploymentsDb.deleteEnvironment` (`web/src/mocks/areas/deployments-db.ts:458-463`) removes the environment and its pending reviews but keeps its deployments. `EnvironmentFilter` builds entries from environments while `History` groups every row (`web/src/routes/$owner.$repo.deployments.tsx:121`, `:166`).

### REL-5 (low): The releases list and the release page scroll sideways at 390px

- Repro: set the viewport to 390x844 and open http://localhost:4173/graftyard/edge/releases or `/graftyard/edge/releases/tag/v0.3.0`.
- Expected: no horizontal overflow; long asset names truncate.
- Actual: `document.documentElement.scrollWidth` is 626 on the list and 604 on the release page. The cards with long asset names run off the right edge, cutting off sizes and download counts.
- Screenshot: `narrow-releases.png`.
- Suspected cause: `web/src/areas/releases/release-card.tsx:26`. The grid defines columns only at `md:`, so below `md` its single implicit track sizes to min-content, and the `truncate` asset names cannot shrink. Add `grid-cols-[minmax(0,1fr)]`.

### REL-6 (low): The Deployments page header squeezes its description to one word per line on narrow screens

- Repro: set the viewport to 390x844 and open http://localhost:4173/graftyard/edge/deployments.
- Expected: the actions wrap under the title, or the description keeps a usable width.
- Actual: the "Deployme…" title is clipped and the description wraps to one word per line ("Every / deployment / of this / repository, / by / environment.") beside the two buttons.
- Screenshot: `narrow-graftyard-edge-deployments.png`.
- Suspected cause: the shared `PageHeader` (`web/src/components/panel.tsx:47-52`) gives the title block `min-w-0 flex-1` but lets the actions block keep its full width. This is a shell file and also affects other pages with two actions.

### REL-7 (low): A stale "required" error stays joined to the next validation message

- Repro: on http://localhost:4173/graftyard/edge/releases/new, click Publish with the tag empty, then type `bad tag`. The same happens on `/graftyard/edge/settings/environments/production`: click "Add secret" with both fields empty, then type `1bad` as the name.
- Expected: one current message ("A tag cannot contain spaces.").
- Actual: "Choose or create a tag. A tag cannot contain spaces." and "Name it. Use letters, digits, and underscores, …". The submit-time error stays until the next submit, even though the field is no longer empty.
- Screenshots: `new-stale-tag-error.png`, `secret-stale-name-error.png`.
- Suspected cause: the fields show every entry in `meta.errors`, combining the `onSubmit` and `onChange` validators: `web/src/areas/releases/release-form.tsx:206-213`, `web/src/areas/releases/environment-config.tsx:372-375` (secrets) and `:560-562` (variables). Show only the first error, or clear `onSubmit` when the field changes.

### REL-8 (low): The "Previous tag" select is clipped in the Release notes header on narrow screens

- Repro: set the viewport to 390x844 and open http://localhost:4173/graftyard/edge/releases/new, then scroll to the "Release notes" panel.
- Expected: the select's label reads in full ("Previous tag: auto", or the chosen tag).
- Actual: the page does not overflow (scrollWidth 390), but the select is squeezed beside "Generate release notes" and its label is cut to "Previous tag: aut". Longer choices such as "Previous tag: v0.4.0-rc.1" lose more.
- Screenshot: `narrow-new-release.png`.
- Suspected cause: `web/src/areas/releases/release-form.tsx:310-345` puts the select and the button in one `flex items-center gap-2` row in the `Panel` actions slot, with no wrapping and no minimum width for the select.

## Checked and not a bug

- I first saw the reviewer `devi` dropped after saving protection rules. A clean repro showed it came from my own click on a stale element reference, which hit "Remove devi". Adding `tomas` and `lin` and saving keeps every reviewer, on the server and after navigation.
- "Assets N" counts the two source archives, as GHES does.
- The page header counts drafts ("5 releases, 1 draft"), while the repo sidebar counts published releases only (4). Both are labeled.
