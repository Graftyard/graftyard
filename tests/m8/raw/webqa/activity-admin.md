# ACTADMIN QA report (session `qa-actadmin`)

Tested against the shared preview at http://localhost:4173 with agent-browser at 1280x800@2x. A 390x844@2x pass covered one page of each type. All screenshots are in this folder.

Two test-environment notes:

- Headless Chromium reports `(hover: none)`, so Tailwind `group-hover` never fires. I ran hover-only row actions through DOM `.click()`.
- A full reload resets the in-memory mock store, so I checked "survives navigation" with client-side navigation only.

## Coverage

| Route | URLs tested | Exercised | Result |
| --- | --- | --- | --- |
| `notifications.tsx` | `/notifications`, `?unread=true`, `?repo=graftyard%2Fedge`, `?reason=…`, `?view=done`, `?fail=notifications`, `?fail=notifications-update` | Sidebar filters and counts, All/Unread tabs, filter chips, select-all and bulk read/unread/done/unsubscribe, row actions (read, unread, done, unsubscribe, move to inbox), Undo toast, mark all read (global and per repo), opening a thread (marks it read; bell goes 6→5), bell count against inbox count, empty and filtered-empty states, read fault (both regions, Try again), write fault (optimistic removal, then rollback and error toast), narrow viewport | ISSUES (1, 9) |
| `search.tsx` | `/search`, every Tips example, `?q=zzzznothing`, `?q=language:rust&type=code` (422), a 300-char q (422), `?fail=search`, `?fail=search-issues`, `?fail=search-code`, sort `comments:desc`, `&p=2` | All 7 type tabs and counts, qualifier chips and their removal, sort, pager, empty, invalid query, per-type faults with recovery, every result link, command palette (`/`, Ctrl+K, typing, ArrowDown and Enter, Go to entries, Escape, `?fail=search` message, Enter goes to `/search`) | ISSUES (2, 3) |
| `$owner.$repo.stargazers.tsx` | `/graftyard/{edge,raft,web,.github}/stargazers`, `/mira/{dotfiles,raft-notes}/stargazers`, `?page=2`, `?fail=stars`, `?fail=star-toggle` | Star/unstar (count 214→215 at once, list gains mira, heading agrees), pager, star fault rollback with toast, read fault | ISSUES (4) |
| `$owner.$repo.watchers.tsx` | `/graftyard/{edge,raft,web,.github}/watchers`, `/mira/{dotfiles,raft-notes}/watchers`, `?fail=watch`, `?fail=watch-update` | Watch menu all/participating/ignore (count 5↔4, list updates, survives navigation), keyboard in the menu, Escape, write-fault rollback, read fault | ISSUES (4, 10) |
| `rate-limit.tsx` | `/rate-limit` (via user menu → API status), `?fail=rate-limit`, `?fail=meta` | Buckets, countdowns tick, buckets refill after reset (search went 26→30 after its window), per-region faults, narrow viewport | PASS |
| `stafftools.overview.tsx` | `/stafftools` (redirects to `/stafftools/overview`), user menu → Site admin, `?fail=meta` | Version line, fault region | ISSUES (8) |
| `stafftools.users.index.tsx` | `/stafftools/users`, `?filter=admins/suspended/active`, `?q=contractor`, `?q=zzz`, `?fail=admin-users` | Filter tabs, search (in the URL), empty state, row link, Open by login, Create user (required field, invalid login, native email check, 422 "login is already taken", success goes to the new user), fault, narrow viewport | PASS |
| `stafftools.users.$username.tsx` | `/stafftools/users/{tomas,lin,jun,qa-newbie,nobody-here}`, `?fail=admin-suspend,admin-site-admin,admin-user-rename,admin-impersonate`, `?fail=admin-account-delete`, `?fail=admin-user` | Suspend with reason, unsuspend, promote, demote, "cannot demote yourself", impersonation token create, repeat and revoke, rename (422 duplicate, success with redirect), delete (typed confirm and required reason), undelete, write faults roll back, 404 user | ISSUES (5, 11, 12) |
| `stafftools.organizations.tsx` | `/stafftools/organizations`, `?org=field-ops`, `?org=legacy-tools`, `?fail=admin-orgs`, `?fail=admin-org-rename`, `?fail=admin-users` | Grid, search, New organization (422 duplicate, success), rename, select row to open the danger zone, undelete of a deleted org, faults | ISSUES (7) |
| `stafftools.repositories.tsx` | `/stafftools/repositories`, `?audit=graftyard%2Fraft`, `?tab=deleted`, `?fail=admin-repos`, `?fail=admin-repo-audit…`, `?fail=admin-deleted-repos&tab=deleted`, `?fail=admin-orgs&tab=deleted`, `?fail=admin-repo-unlock` | Grid, repo links, audit panel, Unlock (minutes 1–120 check, success shows the badge and adds an audit row, fault rolls back inline), Deleted tab, owner picker, undelete (inline name-collision refusal for graftyard/raft, success for graftyard/old-site, which then shows in the grid) | PASS. The page has no lock or delete-repository actions, so I could not test them. |
| `stafftools.migrations.tsx` | `/stafftools/migrations`, `?org=@me`, `?org=field-ops`, `?fail=admin-migrations`, `?fail=admin-orgs`, `?fail=admin-user-migrations&org=@me`, `?fail=admin-migration-start`, `?fail=admin-migration-archive-delete` | Source picker, empty state, Start export (no repo picked shows an error; success goes pending → exporting → exported in about 15 s through mock timers with live polling), lock and unlock, download, delete archive, faults | ISSUES (6, 11). The page has no Cancel action (GHES has none), so I could not test it. |
| `stafftools.release.tsx` | `/stafftools/release`, `?entry=4`, `?entry=14`, `?fail=agents-release`, narrow viewport | 14 entries, expand an entry, the parent link (entry 7 → `?entry=4#entry-4` opens 4), opaque v2 entry, fault | PASS |

No route logged a console error or React warning. The only console errors were the expected 404/503 logs that the faults produce.

## Issues

### ACTADMIN-1 (low, a11y): notification row actions only appear on hover, so keyboard and touch users cannot reach them
- Repro: open `/notifications` and Tab through a row, or use a touch device.
- Expected: per-row Mark as read/unread, Done, and Unsubscribe can be reached without a mouse.
- Actual: the action group is `hidden … group-hover:flex`, so it stays `display:none` for keyboard focus and on touch. In headless Chromium (hover: none) the buttons never appear and `snapshot -i` does not list them. Bulk select still works as a fallback.
- Screenshot: `notif-row-hover.png` shows the row with the cursor over it and no actions.
- Suspected: `web/src/routes/notifications.tsx:439-442`. Add `group-focus-within:flex` (and the matching hide for the time), or show the actions always on small screens.

### ACTADMIN-2 (medium, broken link): code search result path links to a blob URL with no ref, which 404s
- Repro: `/search?q=should_retry+language%3Arust&type=code`, then click `crates/wire/src/retry.rs`.
- Expected: the file opens.
- Actual: the link goes to `/graftyard/edge/blob/crates/wire/src/retry.rs` and shows "Could not load this file / Not Found". The same path with the ref (`/graftyard/edge/blob/main/crates/wire/src/retry.rs`) renders.
- Screenshot: `search-code-link-blob.png`.
- Suspected: `web/src/routes/search.tsx:578-580` passes `_splat: c.path` with no ref. Prefix the ref, e.g. from `c.url`'s `?ref=` or the repo's default branch.

### ACTADMIN-3 (medium, data wrong): a commit search result opens a different commit
- Repro: `/search?q=rate+limit&type=commits`. The result reads "Send rate limit headers on every error response". Click it.
- Expected: the commit page for that message.
- Actual: it goes to `/graftyard/edge/commit/ce90182739574afa10de1b4865be1b49788320df`, which shows "docs: note rate limit headers in the changelog", a different commit.
- Suspected: `web/src/mocks/areas/activity-search.ts:351` makes the sha `sha(\`${repo.full_name}:${branch}\`)`, which does not match the code area's commit for that message and branch. Search should return the real commit records from the store.

### ACTADMIN-4 (medium): stargazers and watchers 404 for mira/dotfiles, mira/raft-notes, and graftyard/.github, and those repos have no Star or Watch buttons
- Repro: `/mira/dotfiles/stargazers` or `/mira/dotfiles/watchers`, and the same for `/mira/raft-notes/…` and `/graftyard/.github/…`.
- Expected: the people list or the empty state, and Watch and Star buttons in the repo header.
- Actual: "Could not load stargazers / watchers — Not Found". The header shows only Fork and Code because the slot widgets use `hideNotFound`. The header still shows "7 stargazers" for dotfiles.
- Screenshots: `dotfiles-stargazers-404.png`, `dotfiles-watchers-error.png`.
- Suspected: the activity handlers check `findRepo` from `web/src/mocks/world.ts:264`, which lists only `[edge, raft, web]` (`web/src/mocks/areas/activity.ts:403-419` and `:115,:123,:377`). Repos that the orgs or core stores add (dotfiles, raft-notes, .github) are missing. Use the core store's repo lookup instead.

### ACTADMIN-5 (high, data wrong): a deleted (tombstoned) user can be promoted to site admin and given an impersonation token
- Repro: `/stafftools/users/tomas`, then Delete account (reason, then type the login), then Promote to site admin, then Create impersonation token.
- Expected: these are refused (UI disabled and server 403/422), as they already are for a suspended user.
- Actual: both succeed. The header reads "tomas-qa · Site Admin · Deleted" and the token is shown. The toasts are "is now a site administrator" and "Impersonation token created". Suspend is also still offered.
- Screenshots: `staff-user-deleted.png` (actions still enabled) and `staff-deleted-user-promoted.png`.
- Suspected: the UI disables these only for `u.suspended_at` (`web/src/routes/stafftools.users.$username.tsx:170`, `:428`, and the Suspend button at `:254`). The mock does not check for deletion either (`web/src/mocks/areas/admin.ts:93` `PUT site_admin`, `:146` `POST authorizations`, and the suspend handler).

### ACTADMIN-6 (medium): Delete archive on a migration runs with no confirmation
- Repro: `/stafftools/migrations`, then click Delete archive on Export #1284.
- Expected: destructive actions confirm first (brief rule 3).
- Actual: the archive is deleted at once ("Archive deleted. The migration record stays."). Suspend on the user page also has no confirmation.
- Suspected: `web/src/routes/stafftools.migrations.tsx:325` calls `remove.mutate` directly. The Suspend button is at `web/src/routes/stafftools.users.$username.tsx:254`.

### ACTADMIN-7 (medium, fault not contained): a users-read failure breaks the Organizations page's "New organization"
- Repro: `/stafftools/organizations?fail=admin-users`, then click New organization.
- Expected: the orgs page works, and the create dialog either opens with its own error or is unaffected.
- Actual: a "Could not load users — Try again" box appears under the orgs grid with no context, and the New organization button does nothing because the dialog is in that failed region.
- Screenshot: `staff-orgs-users-fault.png`.
- Suspected: `web/src/routes/stafftools.organizations.tsx:80-82` wraps `CreateOrg` (which suspends on `staffUsersQuery` for the admin picker) in `<Region name="users" fallback={null}>`. Move that read inside the dialog, or render the error inside the dialog.

### ACTADMIN-8 (low): the Overview error region is nested in a `<p>`, which is invalid markup and dims the alert
- Repro: `/stafftools/overview?fail=meta`.
- Actual: the "Could not load instance version" alert and its button sit inside PageHeader's `<p class="text-muted-foreground">`, so a `<div>` and `<button>` end up in a `<p>`, and the alert title is muted grey.
- Screenshot: `stafftools-overview-fault.png`.
- Suspected: `web/src/routes/stafftools.overview.tsx:19-23` passes a `Region` as `description`, and `web/src/components/panel.tsx:50` wraps the description in `<p>`.

### ACTADMIN-9 (low, layout): the notifications page overflows sideways at 390px
- Repro: `/notifications` at a 390x844 viewport.
- Expected: no horizontal scroll.
- Actual: `scrollWidth` is 671 against a 390 viewport. The filter sidebar and the inbox list run off the right edge, the sidebar counts are cut off, and the row titles are clipped.
- Screenshot: `notif-narrow.png`.
- Suspected: `web/src/routes/notifications.tsx:75`. The grid has no column template below `md` (needs `grid-cols-[minmax(0,1fr)]`), so the sidebar `nav` grows to its truncating content's width. `search.tsx:96` has the same template but did not overflow with its content.

### ACTADMIN-10 (low): the Watch menu stays open after a choice
- Repro: `/graftyard/edge`, then Unwatch ▾, then Ignore.
- Expected: the menu closes, like other single-choice menus.
- Actual: the menu stays open over the page after the toast. It needs Escape or a click outside, and while open it blocks clicks on the repo tabs.
- Screenshot: `watchers-ignore.png`.
- Suspected: `web/src/areas/activity/repo-actions.tsx:200`. The `DropdownMenuRadioGroup`'s `onValueChange` does not close the menu (control `open` or use `closeOnClick`).

### ACTADMIN-11 (low): failed site-admin writes toast only "Service Unavailable"
- Repro: `/stafftools/users/lin?fail=admin-suspend`, then Suspend. The same happens for promote, impersonate, revoke, rename, migration start, and archive delete.
- Expected: the error names the action, as the notifications and star toasts do ("Could not mark 1 notification as done", "Could not star graftyard/edge").
- Actual: the toast says only "Service Unavailable". With several writes on one page, the user cannot tell which one failed. Rollback itself works.
- Screenshot: `staff-user-write-faults.png`.
- Suspected: `useWrite` in `web/src/areas/admin/ui.tsx:133` shows `toast.error(message(error))` with no action label.

### ACTADMIN-12 (low): Create user's email check is native browser validation, not a field error
- Repro: `/stafftools/users`, then Create user, set Email to `nope`, then submit.
- Expected: the form's own field error ("That is not an email address.") under the field, as the code defines.
- Actual: Chrome's native "Please include an '@'…" bubble blocks the submit, and the field-error path never runs. The look is inconsistent with the other forms.
- Screenshot: `staff-create-user-errors.png`.
- Suspected: `TextField type="email"` in `web/src/routes/stafftools.users.index.tsx` (the Email field) and no `noValidate` on the `<form id="create-user">`.
