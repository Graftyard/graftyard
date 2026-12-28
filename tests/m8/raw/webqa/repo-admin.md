# QA report: REPOADMIN slice

Session `qa-repoadmin` against the built preview at http://localhost:4173 (MSW mocks, viewer `mira`). Read-only: nothing in the repo was edited. Screenshots are in this folder. Fault keys come from `gate("...")` in `web/src/mocks/areas/repo-admin*.ts`.

**Overall: ISSUES.** All 14 routes in the slice were covered, plus the fork flow. No uncaught JS errors or React warnings appeared. The only console errors are the expected logs of 404 and 503 `ApiError`s from faulted or missing reads.

## Coverage

| Route | URLs tested | Exercised | Result |
|---|---|---|---|
| `$owner.$repo.settings.general` | `/graftyard/edge/settings/general`, `/mira/dotfiles/settings/general`, `/graftyard/web/settings/general` | Sidebar nav. Rename: empty, >100, normalised name hint, duplicate (`raft`) 422 on the field, success with URL change and rename back. About: bad URL client error, `https://a b` server 422, save, persists across nav. Topics: invalid, add multiple, remove. Every feature and merge switch. Last merge method locked. Merge and squash message presets. Default branch update. Danger zone: visibility both ways, archive (fields disabled, notice) and unarchive, transfer (dup name 422, success redirects to `mira/edge`), delete (typed confirm, wrong phrase disables, Cancel, success goes to `/`). Faults: `admin-repo-features`, `-merge`, `-default-branch`, `-update`, `-topics-save`, `-delete` each roll back with a toast. Escape closes dialogs. Narrow viewport. | ISSUES (3, 5, 9) |
| `$owner.$repo.settings.access` | `/graftyard/edge/settings/access`, `/graftyard/raft/...`, `/mira/dotfiles/...` | Invite with no user, suggestion pick, unknown user 422, invite with role, pending invite role change and cancel, collaborator role change, remove, persists across nav. Teams list. "Manage teams" link. Faults: `admin-repo-collaborators`, `-invitations`, `-teams` (each region contained, "Try again"), `-collaborator-role`, `-collaborator-remove`, `-invite` (rollback and error). Narrow viewport. | ISSUES (6, 8) |
| `$owner.$repo.settings.branches.index` | `/graftyard/edge/settings/branches` | List, summaries, Edit links (`release%2F*` encodes correctly), Add rule. Fault `admin-repo-protection` contained. | ISSUES (4) |
| `$owner.$repo.settings.branches.$pattern` | `.../branches/new`, `.../branches/main`, `.../branches/release%2F*`, `.../branches/nope` | Empty pattern, duplicate pattern, live "Applies to" preview, required checks need at least one, check suggestions plus free text, push restriction user picker, approvals, every checkbox. Create `devi/**`, rename to `devi/*`, delete with typed confirm. Unknown pattern shows an empty state. Faults `admin-repo-protection-save` and `-delete` show an error and keep the dialog open. | ISSUES (1, 4) |
| `$owner.$repo.settings.rules.index` | `/graftyard/edge/settings/rules` | List, links to each ruleset, new tag and branch ruleset, Rule insights. Fault `admin-repo-rulesets`, then Try again after clearing it in the Mock panel. | ISSUES (10) |
| `$owner.$repo.settings.rules.$rulesetId` | `.../rules/8429`, `.../rules/8428`, `.../rules/new?target=tag`, `.../rules/99999`, `.../rules/abc` | Enforcement, bypass add, mode and remove, include and exclude patterns and presets, live branch count, every rule toggle with its parameters (PR approvals, status checks, name patterns, operators). Save persists (history v2). Create tag ruleset: empty name and target errors, duplicate name 422, empty pattern 422, success. Delete with typed confirm. Faults `admin-repo-ruleset`, `-ruleset-save`, `-ruleset-delete`. Unknown ids show "Not Found" plus Try again. | ISSUES (12) |
| `$owner.$repo.settings.rules.insights` | `.../rules/insights`, `?time_period=hour`, month plus fail, actor mira | Filters write to the URL; the empty window shows an empty message. Row opens the detail sheet, Escape closes it. Fault `admin-repo-rule-suites` contained and recovers. | ISSUES (11) |
| `$owner.$repo.settings.autolinks` | `/graftyard/edge/settings/autolinks` | Empty submit errors, duplicate prefix 422, add, delete. Faults `admin-repo-autolinks`, `-autolink-save`, `-autolink-delete` (optimistic remove rolls back). | ISSUES (8) |
| `$owner.$repo.settings.hooks.index` | `/graftyard/edge/settings/hooks`, `/graftyard/raft/settings/hooks` (empty) | List, Edit links, Add webhook, empty state. Fault `admin-repo-hooks`. | PASS |
| `$owner.$repo.settings.hooks.$hookId` | `.../hooks/1432`, `.../hooks/new`, `.../hooks/999` | URL required, scheme check, no spaces. Duplicate URL 422. "Choose at least one event". Create redirects to the new hook and the ping delivery appears. Update events, SSL and secret. Delivery detail Request and Response tabs. Ping, Test push, Redeliver add rows. Delete with typed confirm. Faults `admin-repo-hook`, `-deliveries`, `-delivery`, `-hook-save`, `-hook-delete`, `-hook-ping`, `-hook-test`, `-redeliver`. Narrow viewport. | ISSUES (7) |
| `$owner.$repo.settings.keys` | `/graftyard/edge/settings/keys`, `/graftyard/web/settings/keys` (empty) | Empty submit, bad prefix (client), `ssh-rsa abc!` (server 422 "OpenSSH public key format"), key in use 422, add read-only, delete with typed confirm. Faults `admin-repo-keys`, `-key-add`, `-key-delete`. | PASS |
| `$owner.$repo.settings.installations` | `/graftyard/edge/settings/installations`, `/graftyard/web/...`, `/mira/dotfiles/...` | List, permissions, Configure, the org settings link. Fault `admin-repo-installations`. | ISSUES (6) |
| `new.tsx` | `/new` (reached from the `/orgs/graftyard/repositories` "New repository" button) | Template list, which updates after `is_template` is switched on. Owner switch. Empty name. Live availability (dup `mira/dotfiles`, `graftyard/Edge`). Normalised name hint. Duplicate 422 on submit. README, gitignore and license. Create in the org, as the user, and from a template. Faults `admin-repo-create`, `-licenses`, `-gitignore`. | ISSUES (2, 9) |
| Fork flow (repo header `repo-actions` slot) | `/graftyard/edge`, `/graftyard/raft` | Dialog, dup name, empty name error, create redirects to the fork, parent count 3→4 and fork list updates. Fault `admin-repo-fork` shows an error in the dialog. Escape closes. | ISSUES (2, 13) |

## Issues

### REPOADMIN-1: Saving a branch protection rule silently drops its team push restrictions (high)
- **Repro:** Open http://localhost:4173/graftyard/edge/settings/branches/release%2F*. The seeded rule restricts pushes to user `devi` and team `maintainers`. Change nothing and click **Save changes**.
- **Expected:** The restriction is unchanged.
- **Actual:** `GET /api/v3/repos/graftyard/edge/branches/release%2F*/protection` returned `restrictions: {users:["devi"], teams:["maintainers"]}` before the save and `{users:["devi"], teams:[]}` after. The editor never shows the teams, so the user can't see what was lost.
- **Suspected cause:** `web/src/areas/repo-admin/protection.tsx:152` sends `restrictions: { users: v.pushUsers, teams: [] }`. `valuesOf` (line 130) reads only `restrictions.users`, and the editor has no team picker.
- **Screenshot:** `branch-rule-release.png`

### REPOADMIN-2: Repositories created from /new, from a template, or by fork have no files (high)
- **Repro:** At http://localhost:4173/new, create `graftyard/qa-org-repo` with **Add a README file**, the Rust .gitignore and the MIT license. Separately, create from template `graftyard/web` (after switching on "Template repository" in its settings), or fork `graftyard/edge`.
- **Expected:** An initialised repo shows its README, files and `main` branch. A template copy or fork shows the source's files.
- **Actual:** Each new repo's Code page shows "Could not load files: Not Found" and "Could not load README: Not Found" with "0 branches · 0 tags". An uninitialised repo shows the same error cards instead of an empty-repository state.
- **Suspected cause:** `create`, `generate` and `fork` in `web/src/mocks/areas/repo-admin-repos.ts` (create at about lines 65–97) add the repo to `core-db` and set admin branches. They never create a code-area repo (`empty`/`makeCommit` in `web/src/mocks/areas/code-db.ts`, as `profileRepo` does in `code-repos.ts:304`), so tree, README and branches 404.
- **Screenshots:** `new-repo-readme-not-found.png`, `fork-result.png`

### REPOADMIN-3: Visibility dialog keeps a stale choice after a change (medium)
- **Repro:** On http://localhost:4173/graftyard/edge/settings/general, click **Change visibility**, keep "Private", type `graftyard/edge` and confirm. The repo becomes Private. Click **Change visibility** again.
- **Expected:** A new option (Public or Internal) is preselected and the button names it.
- **Actual:** Neither radio is selected, but the button still reads "Make this repository private". Typing the phrase and confirming PATCHes `visibility: private` again and toasts "The repository is now private", a no-op shown as success.
- **Suspected cause:** `web/src/areas/repo-admin/general.tsx:680`. `useState<Visibility>(current === "public" ? "private" : "public")` is computed once. The dialog stays mounted in `DangerZone`, so `choice` is not reset when `current` changes.
- **Screenshot:** `visibility-reopen-stale.png`

### REPOADMIN-4: Branches from the code area are missing from admin branch lists, so a listed default branch is refused (medium)
- **Repro:** On http://localhost:4173/graftyard/edge/settings/general, the Default branch select lists `devi/graphql-batching`. Choose it and click **Update**.
- **Expected:** The default branch changes.
- **Actual:** A toast says "Default branch not changed: Branch devi/graphql-batching does not exist". The same gap shows in branch protection: the editor preview for `devi/**` says "Applies to 2 branches", but the saved rule's list says "Applies to 1 branch".
- **Suspected cause:** The admin store seeds `branches` from `world.ts`'s `branches` map (`web/src/mocks/areas/repo-admin-db.ts:507`, `empty(branches[repo.full_name])`). The UI lists the code area's live branches (`branchesQuery`), which include `devi/graphql-batching` from `web/src/mocks/areas/code-repos.ts:188`. The PATCH check at `web/src/mocks/areas/repo-admin.ts:89` and `admin.rules` at `repo-admin-db.ts:872` use the stale list.
- **Screenshot:** `default-branch-422.png`

### REPOADMIN-5: Unarchive dialog opens with the confirm phrase already typed (low)
- **Repro:** On http://localhost:4173/graftyard/edge/settings/general, click **Archive this repository**, type `graftyard/edge`, press Enter. Then click **Unarchive**.
- **Expected:** An empty confirmation box, as for every other typed confirm.
- **Actual:** The box already contains `graftyard/edge`, so one click unarchives with no typing.
- **Suspected cause:** `TypedConfirm` (`web/src/areas/repo-admin/kit.tsx:165`) clears `typed` only in `onOpenChange(false)`. A successful confirm closes it through the parent's `p.onOpenChange(false)` (`general.tsx` ArchiveDialog), which skips that path. The same instance is reused for unarchive.
- **Screenshot:** `unarchive-prefilled.png`

### REPOADMIN-6: Links to org settings land on a dead end or the wrong page (medium)
- **Repro:**
  - On http://localhost:4173/mira/dotfiles/settings/access, click **Manage teams in the organization**. It goes to `/orgs/mira/settings/profile` and shows "Could not load organization: Not Found". `mira` is a user, not an org.
  - On the same repo's `/settings/installations`, the description link "organization's settings" goes to `/orgs/mira/settings` too.
  - On `/graftyard/edge/settings/access`, the same link opens the org **Profile** settings, not teams. The installation **Configure** buttons also open org Profile; no installations page exists there.
- **Expected:** No org link on a user-owned repo. The teams link goes to `/orgs/$org/teams`, which exists as `orgs.$org.teams.index.tsx`.
- **Suspected cause:** `web/src/routes/$owner.$repo.settings.access.tsx:54` and `web/src/routes/$owner.$repo.settings.installations.tsx:23` link to `/orgs/$org/settings` without checking `repo.owner.type`. Only the Configure button checks it (`web/src/areas/repo-admin/integrations.tsx:441`).
- **Screenshot:** `user-repo-manage-teams-link.png`

### REPOADMIN-7: Webhook deliveries overlap at narrow width (low)
- **Repro:** Set the viewport to 390×844 and open http://localhost:4173/graftyard/edge/settings/hooks/1432. Scroll to **Recent deliveries**.
- **Expected:** Each row wraps or truncates; the status and **Redeliver** stay readable and tappable.
- **Actual:** On rows with long event names, the status text (`200 · 0.08s · 2 months ago`) runs under the **Redeliver** button and the two overlap. The status icon and GUID shrink to nothing.
- **Suspected cause:** `web/src/areas/repo-admin/hooks.tsx:511`. The status `span` is `ml-auto shrink-0` inside a flex row with a non-shrinking badge, so the content overflows the row (row 2 measures `scrollWidth 372 > clientWidth 356`).
- **Screenshot:** `narrow-deliveries.png`

### REPOADMIN-8: Removing a collaborator or deleting an autolink has no confirmation (low)
- **Repro:** On http://localhost:4173/graftyard/edge/settings/access, click the trash icon **Remove tomas**: tomas's access is revoked at once. On `/graftyard/edge/settings/autolinks`, the delete icon removes the autolink at once.
- **Expected:** The brief says destructive actions confirm first. Deploy keys, webhooks, rules and the repo all use `TypedConfirm`.
- **Suspected cause:** `web/src/areas/repo-admin/access.tsx:227` (`onClick={() => remove.mutate(c.login)}`) and `web/src/areas/repo-admin/integrations.tsx:184` (`onClick={() => del.mutate(a.id)}`).
- **Screenshot:** `collaborator-removed-no-confirm.png`

### REPOADMIN-9: Public is always disabled for org-owned repos (low)
- **Repro:** On http://localhost:4173/new, pick owner `graftyard`.
- **Actual:** **Public** is disabled with "The organization does not allow members to create public repositories." `mira` is a site admin and an owner of `graftyard`; GHES lets org owners create public repos even when members can't. The visibility dialog on an org repo's General page does offer Public, so the two screens disagree.
- **Suspected cause:** `web/src/areas/repo-admin/create.tsx:309` (and line 215) hard-codes `v === "public" && isOrg(owner)`. It never reads the org's `members_can_create_public_repositories` or the viewer's org role (`web/src/mocks/world.ts:305`).
- **Screenshot:** `new-repo.png`

### REPOADMIN-10: Ruleset list subtitle is title-cased (low)
- **Repro:** http://localhost:4173/graftyard/edge/settings/rules
- **Actual:** "Tag Ruleset · Updated 3 Months Ago" and "Updated 1 Second Ago". Every word is capitalised, unlike the rest of the app ("updated 3 months ago").
- **Suspected cause:** `web/src/areas/repo-admin/rulesets.tsx:101`. `capitalize` sits on the whole `<p>`, not just the target word.
- **Screenshot:** `rules.png`

### REPOADMIN-11: Rule insights rows are mouse-only (low, a11y)
- **Repro:** On http://localhost:4173/graftyard/edge/settings/rules/insights, Tab through the table.
- **Actual:** Rows have `tabindex=-1` and no role or button. The detail sheet opens only with a mouse click on a row, so keyboard users can't reach the per-rule verdicts.
- **Suspected cause:** `web/src/areas/repo-admin/rulesets.tsx:915`, `onRowClick` on the `DataGrid` with no focusable control in the row.
- **Screenshot:** `rule-insights.png`, `rule-suite-sheet.png`

### REPOADMIN-12: Regex patterns in ruleset rules are not validated (low)
- **Repro:** Open http://localhost:4173/graftyard/edge/settings/rules/new?target=tag (or an existing ruleset). Enable **Tag name pattern**, set operator **Matches regex**, enter `([`, and save.
- **Expected:** A field error for an invalid regex.
- **Actual:** It saves with "Saved …". Only an empty pattern is refused (422 "The tag_name_pattern rule needs a pattern").
- **Suspected cause:** No check in `RuleParams` (`web/src/areas/repo-admin/rulesets.tsx` pattern case) or in the mock (`web/src/mocks/areas/repo-admin-rules.ts:34-40`).

### REPOADMIN-13: Fork dialog's Description field is ignored (low)
- **Repro:** On http://localhost:4173/graftyard/edge, click **Fork**, change **Description** to "my fork desc", and create the fork.
- **Expected:** The fork has the new description, or the field isn't offered.
- **Actual:** The fork shows the parent's description. The value is never sent; GHES's fork API has no description parameter.
- **Suspected cause:** `web/src/areas/repo-admin/slots.tsx`. `onSubmit` (about line 128) omits `value.description`, but the field renders at about line 211.
- **Screenshot:** `fork-dialog.png`

## Checks that passed

- **Write rollback:** every write fault tried rolls back visibly with a toast or an inline error.
- **Contained read faults:** every read fault (`admin-repo-*`) shows its own "Could not load …" with "Try again". "Try again" recovers once the key is switched off in the Mock panel.
- **Server errors:** 422 field errors land on the right field: rename, homepage, ruleset name, autolink prefix, webhook URL, deploy key, transfer name and new-repo name.
- **Dialogs:** Escape closes dialogs and sheets, and focus returns to the trigger. Focus does leave a dialog after its last control, but only onto Base UI's focus-guard span (seen in the fork dialog and alert dialogs). I didn't confirm that focus escapes the trap, so it isn't reported.

## Notes

- Several "deleted" items came back after a full reload. That is expected: the store resets on reload. Every persistence check used client navigation.
- `?fail=` doesn't always switch off a key that was already turned on (sessionStorage plus mock memory). The Mock panel switch does.
- The repo tab bar clips at 390 px ("Ac…"). The repo header layout is shell-owned, so it isn't reported here.
