# QA report: AGENTS slice (session `qa-agents`)

Build under test: static preview at http://localhost:4173 (MSW mocks). Viewer `mira`. Viewport 1280x800@2, plus 390x844@2 for each page type.

## Coverage

| Route | URLs tested | Exercised | Result |
| --- | --- | --- | --- |
| `$owner.$repo.agents.tsx` | `/graftyard/edge/agents`, `?state=completed`, `?app=1`, `?app=9101`, `?issue=10`, `?issue=16&app=9101`, `?requester=mira`, `?requester=nobody`, `?state=bogus&app=-1`, `?foo=1`, `/graftyard/raft/agents`, `/mira/dotfiles/agents`, `/graftyard/.github/agents`, `/graftyard/nope/agents`; faults `agents-tasks`, `agents-leases`, `agents-activity`, `agents-task-cancel`, `agents-task-create`, `agents-lease-acquire`, `agents-lease-renew`, `agents-lease-release` | Direct load and Agents tab click. All four filters and the debounced issue box, Clear, invalid search params. Cancel dialog (Escape, Keep running, confirm, optimistic row and rollback on 503, 409 when the task finished under an open dialog). New task: empty issue and empty prompt errors, issue autocomplete, prompt create, issue create, navigation to the session, policy refusal with agents off and its link to org settings, 503 toast. Lease acquire: empty, leading `/`, Exclusive without a literal segment or a task, TTL out of range, Shared with overlaps, Exclusive 409 conflict, Enter submits, Escape closes. Renew and Release, with rollback on 503. Lease expiry by the mock timer (lin's 1:06 lease dropped). Activity feed live updates, Pause and Resume, backoff and recovery. Overlaps compare (two picked, third replaces oldest). Empty states. Survives navigation away and back. 390px. | ISSUES |
| `$owner.$repo.[_]graftyard.sessions.$uuid.tsx` | `/graftyard/edge/_graftyard/sessions/` + `195d515c-73b9-40b8-ae62-f9d585260bc5` (finished, with log), `0c3b8c06-b342-493a-a8b8-def34a23491d` (failed, no log), `c06bffca-755b-4d92-a318-edd754f535ed` (in progress), `9101.learner-bench` (external), `94e854d4-55f8-443a-ac3d-1ae5aa46e0ad` (timed out), `00000000-0000-0000-0000-000000000000` (unknown), new tasks created in the session; faults `agents-task`, `agents-log` | Streaming task moving queued, in progress, completed, with the log appearing on its own; Raw JSON toggle; step collapsibles; trust view and hidden content; Cancel from the header; links for #issue, pushes, and PRs; contained faults with Try again; 390px. | ISSUES |
| `$owner.$repo.settings.agents.tsx` | `/graftyard/edge/settings/agents` (from the settings sidebar and direct); faults `agents-policy`, `agents-policy-save` | Both radio groups, labels, extra paths, approvals; Save, Discard, persistence after client navigation; invalid paths and approvals show field errors and block save; save fault rolls back with a toast and keeps the edit; 390px. | PASS |
| `orgs.$org.settings.agents.tsx` | `/orgs/graftyard/settings/agents` (sidebar and direct); faults `agents-org`, `agents-org-save` | Enable agents switch, Code Mode switch, Workspace fork (422 refusal alert) and in-repo; persistence after navigation; agents off makes New task refuse; save fault rolls back with a toast; read fault contained; 390px. | PASS |
| `settings.mcp.tsx` | `/settings/mcp` (user settings sidebar and direct); faults `agents-grants`, `agents-grant-revoke` | Revoke with confirm (Escape and Keep cancel), optimistic removal, persistence after navigation, rollback on 503, empty state after revoking all, read fault contained; 390px. There is no create control on this page (grants are created on the MCP consent page), so "create" was not testable here. | PASS |
| `stafftools.agents.apps.tsx` | `/stafftools/agents/apps` (site admin sidebar and direct); faults `agents-apps`, `agents-app-save`, `agents-app-delete`, `admin-install-apps` | Flag an App (422 on Graftyard-run for a non-owned App, client error on a bad confine, success), Edit, Unflag with confirm and Escape, save and delete faults keep the dialog and roll back, read faults contained; 390px. | ISSUES |
| Issue sidebar slot (`AssignToAgent`) | `/graftyard/edge/issues/6`; faults `agents-tasks`, `agents-task-create` | Assign to agent (pending state, task appears and moves), "1 finished task" link to `agents?issue=6`, faults contained. | PASS |
| PR sidebar slot (`PullAgentCard`) | `/graftyard/edge/pull/9`, `/pull/17`, `/pull/14`; fault `agents-trust` | Session card, insight checks, verdicts, author trust, View session log link, fault contained. | PASS |
| Home slot (`YourTasks`) | `/`; fault `agents-tasks` | List across repos, links to sessions, fault contained. | PASS |

The console showed only the expected logged API errors (404 and 503 objects from faulted or unknown reads). I saw no React warnings and no uncaught page errors.

## Issues

### AGENTS-1 (medium): Push links on the session page open a commit page that fails to load
- Repro: open http://localhost:4173/graftyard/edge/_graftyard/sessions/195d515c-73b9-40b8-ae62-f9d585260bc5 and click the first push, `efabe3b`, under Output. The second push, `2eba0b5`, works. Or create a task with New task, wait for it to complete, and click its push (for example `e30a7e8`).
- Expected: the commit page renders the pushed commit.
- Actual: "Could not load this commit: Validation Failed", "Could not load files: Validation Failed", "Could not load statuses: Not Found".
- Screenshot: `session-push-link.png`
- Suspected cause: the mock logs name shas that no repository store holds. `web/src/mocks/areas/agents-logs.ts:66` (`const fix = sha(...)`, listed in `pushes` at line 80) and `web/src/mocks/areas/agents-db.ts:480` (`const head = sha(`${t.id}:push1`)`) never add those commits to the code area's store. The links come from `web/src/routes/$owner.$repo.[_]graftyard.sessions.$uuid.tsx`, Output panel.

### AGENTS-2 (medium): An unknown session uuid shows "The log has not been pushed yet" under the not-found error
- Repro: open http://localhost:4173/graftyard/edge/_graftyard/sessions/00000000-0000-0000-0000-000000000000
- Expected: one clear "no such session" state.
- Actual: "Could not load task / Not Found / Try again" with a retry that cannot succeed, and under it the empty state "The log has not been pushed yet… Check back once the task finishes", which implies the session exists.
- Screenshot: `session-00000000.png`
- Suspected cause: `SessionLogView` treats every log 404 as "not pushed yet" without checking that the task exists (`$owner.$repo.[_]graftyard.sessions.$uuid.tsx:136`), and the task region renders a 404 as a retryable error.

### AGENTS-3 (low): Finished tasks without a log say "Check back once the task finishes"
- Repro: open `/graftyard/edge/_graftyard/sessions/0c3b8c06-b342-493a-a8b8-def34a23491d` (Failed) or `/94e854d4-55f8-443a-ac3d-1ae5aa46e0ad` (Timed out).
- Expected: copy that fits a finished task, such as "No session log was pushed for this task."
- Actual: "The log has not been pushed yet… Check back once the task finishes." on a task that has finished.
- Screenshot: `session-0c3b8c06.png`, `session-94e854d4.png`
- Suspected cause: `$owner.$repo.[_]graftyard.sessions.$uuid.tsx:136-146` ignores `FINAL_STATES`.

### AGENTS-4 (medium): At 390px the task grid and the agent Apps table clip their action buttons, which cannot be reached
- Repro: `set viewport 390 844 2`, then open `/graftyard/edge/agents` and `/stafftools/agents/apps`.
- Expected: the table scrolls horizontally or reflows, so Cancel and Edit/Unflag stay reachable.
- Actual: the Agents task grid is 612px wide inside a 356px `overflow-hidden` box. The App column is cut off and the Cancel buttons sit at x 550-621, off-screen, with no scroll. On stafftools the Apps table is 605px wide in an `overflow-hidden` panel, and the Edit and Unflag buttons sit at about x 578, unreachable. I measured both with DOM rects.
- Screenshot: `narrow-agents.png`, `narrow-stafftools-agent-apps.png`
- Suspected cause: `DataGridContainer` uses `overflow-hidden` (`web/src/components/reui/data-grid/data-grid.tsx:1269`) and `web/src/areas/agents/tasks.tsx:240` adds no scroll wrapper. The stafftools `<table>` (`web/src/routes/stafftools.agents.apps.tsx:122`) sits directly in `Panel` → `FramePanel`, which is `overflow-hidden` (`web/src/components/reui/frame.tsx:101`).

### AGENTS-5 (low): At 390px the session page overflows the viewport horizontally
- Repro: 390px viewport, open `/graftyard/edge/_graftyard/sessions/195d515c-73b9-40b8-ae62-f9d585260bc5`.
- Expected: panels fit the 390px width.
- Actual: `scrollWidth` is 453 against 390. The Plan, Steps, and Harness panels run past the right edge and their text is cut off (for example "the read-index…" and "commit inc…").
- Screenshot: `narrow-session.png`
- Suspected cause: in the one-column layout the grid item lacks `min-w-0` (`$owner.$repo.[_]graftyard.sessions.$uuid.tsx:176`, `grid … lg:grid-cols-[minmax(0,1fr)_20rem]`; below `lg` the implicit column is `auto`, so long inline code in the plan widens it).

### AGENTS-6 (low): The filter "Clear" button appears for unrelated query params and does nothing
- Repro: open http://localhost:4173/graftyard/edge/agents?foo=1, or any agents URL with `?fail=`, as the brief's fault workflow uses. "Clear" shows with no filter set, and clicking it leaves the URL and the button unchanged.
- Expected: Clear shows only when a task filter is set.
- Actual: Clear shows and stays.
- Screenshot: `clear-button-stuck.png`, `agents-faults.png`
- Suspected cause: `const any = Object.values(search).some(...)` (`web/src/routes/$owner.$repo.agents.tsx:102`) counts params retained outside the four filter keys. It should check only `state`, `app`, `requester`, and `issue`.

### AGENTS-7 (low): Lease dialogs name holders by raw id, and the task picker shows raw state keys
- Repro: on `/graftyard/edge/agents`, Acquire a Shared lease on `crates/wire/src/retry.rs`. The overlap list reads "user 1000", which is mira, the viewer. Acquire an Exclusive lease on `crates/raft/src/read.rs` with any task: the 409 list reads "App 9101" rather than `codex-connector`. The Task select lists "d733787b-b8eb-447e #2 waiting_for_user".
- Expected: the same names the lease list shows ("mira (you)", "codex-connector") and state labels ("Waiting for you").
- Actual: ids and enum keys.
- Screenshot: `lease-overlaps.png`, `lease-conflict-409.png`
- Suspected cause: `LeaseRows` in `web/src/areas/agents/leases.tsx:589` and the option text in `leases.tsx:497` (`{t.state}` rather than `TASK_STATE[t.state].label`).

### AGENTS-8 (low): The "Name at least one path glob" error stays after a path is typed
- Repro: on `/graftyard/edge/agents`, click Acquire, then Acquire lease with Paths empty. Type `/abs/path`.
- Expected: the submit-time "required" error clears once the field has a value.
- Actual: both "Name at least one path glob." and "/abs/path: globs are anchored at the root…" show until the next submit. Paths reads "1 given" under it.
- Screenshot: `lease-empty.png` (the stale state was observed in the DOM text, step 2 of the repro)
- Suspected cause: the submit-only validator at `web/src/areas/agents/leases.tsx:397` keeps its error map entry while the onChange validator runs. The same pattern is in `new-task.tsx` (`onSubmit` validators for issue and prompt).

## Not issues (checked)
- A cancel confirmed after the task finished shows the 409 toast "This task cannot be cancelled… completed", as the code comment intends.
- Leases expire on the mock timer and drop off the list without a reload.
- Every faulted read showed its own "Could not load …" with Try again. After I cleared faults in the Mock panel, Try again restored each region, and the activity feed recovered from backoff by itself within about 16 s.
- Focus is visible: a 3px gray ring on `:focus-visible` for buttons and selects.
