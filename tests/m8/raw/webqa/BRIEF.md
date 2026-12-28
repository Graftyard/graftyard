# Graftyard web app QA brief

You are one tester in a parallel QA pass over the Graftyard web app (`web/`). The operator wants every screen tested thoroughly and every function bug free. Your job is to find and prove bugs on your slice of routes. You do not fix them; a later phase does.

## The app

- TanStack Start SPA in `web/`, read `web/README.md` first (areas, mocks, fault injection, rules for an area).
- It runs entirely against MSW mocks in the browser. Writes change an in-memory store held by the tab, so a reload resets it. Mock timers move workflow runs, deployments, migrations, agent tasks and leases along.
- A built copy is served at **the preview server on port 4173** (static preview of `web/dist/client`; unknown paths get the SPA shell). Do not start, stop or rebuild servers and do not run `npm run build`; other testers share it.
- Seed data: viewer `mira` (site admin). Org `graftyard` with teams `maintainers`, `edge`, `storage`. Repos `graftyard/edge`, `graftyard/raft`, `graftyard/web`, `graftyard/.github`, `mira/dotfiles`. Other users `tomas`, `lin`, `devi`. Read `web/src/mocks/world.ts` and `web/src/mocks/areas/<area>*.ts` to find real issue numbers, PR numbers, run ids, tags, hook ids, ruleset ids, environment names, app slugs, session uuids and so on.
- Fault injection: append `?fail=<key>[,<key>]` to a URL, or use the Mock button in the top bar. Fault keys are the strings passed to `gate("...")` in the mock handlers. A faulted region must show its own error with "Try again" while the rest of the page works; a faulted write must roll back visibly with an error.

## How to test

Use `agent-browser` directly (never `npx`). Run `agent-browser skills get core --full` once to learn the commands. Always pass your own session: `agent-browser --session <SESSION> ...`. After opening, run `agent-browser --session <SESSION> set viewport 1280 800 2`.

For **every route in your slice**, with real params:

1. Load it directly by URL and by clicking to it from the app's own navigation. Check the console (`agent-browser --session <S> console` and `errors`) for errors and React warnings.
2. Exercise every control: tabs, filters, sorting, pagination, search boxes, menus, dialogs, dropdowns, toggles, copy buttons, links. Every link must go to a route that renders (no blank page, no "Not found" for something the app links to).
3. Every form and write: submit valid input and confirm the result shows at once and survives client navigation away and back. Submit invalid or empty input and confirm field errors. Cancel paths. Destructive actions confirm first.
4. Fault states: for each read region and each write on the page, run it with its `?fail=` key and confirm the error is contained and recoverable ("Try again" works after clearing the fault with `?fail=`).
5. Empty states and edge data where the mocks have them (a repo with no issues, a user with no keys, long names).
6. Keyboard: Enter submits forms, Escape closes dialogs, focus is visible. Check one narrow viewport (`set viewport 390 844 2`) for each page type and note broken layouts (overflow, overlapping text, unreachable controls).
7. Visual sanity: misaligned or clipped text, wrong icons, placeholder or lorem text, wrong counts (a tab badge that disagrees with the list), stale data after a write, dates that read wrong.

Look at your screenshots with the view_media tool; a screenshot you did not look at proves nothing.

## What counts as an issue

Report a functional bug, a crash or console error, a broken link or route, a write that does not show, persist, or roll back, a fault that is not contained, a missing error or empty state, an accessibility blocker (unlabeled control you cannot reach, focus trap), and a clear visual defect. Do not report taste preferences, missing features the README does not promise, or the fact that data is mocked. For each issue, read the code enough to point at the likely file and line (do not edit anything in the repo).

## Output

Write only inside your output directory `<OUT>` (given in your prompt): screenshots as `<OUT>/<short-name>.png`, and a report `<OUT>/report.md`.

`report.md` has:

1. A coverage table: one row per route in your slice with the exact URL(s) you tested, what you exercised, and `PASS` or `ISSUES` or `BLOCKED`.
2. Issues, numbered `<SLICE>-1`, `<SLICE>-2`, ... Each has severity (high: broken function, crash, data wrong; medium: error/empty state wrong, fault not contained, link broken; low: visual or a11y), exact repro steps with URL, expected vs actual, the screenshot path, console output if any, and the suspected file:line.

Your final message: the overall result (`PASS`, `ISSUES`, or `BLOCKED`), the route count covered out of your slice, and the issue one-liners with severity. Close your session at the end (`agent-browser --session <S> close`).
