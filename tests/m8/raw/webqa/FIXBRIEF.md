# Graftyard web QA: fix brief

A 12-tester QA pass over the web app (`web/`) found about 114 issues. Each tester's report is `tests/m8/raw/webqa/<slice>.md`, with repro steps, expected vs actual, screenshots and a suspected file:line. You are one of eleven fixers working **at the same time in the same checkout**, each with a fixed set of issues and a fixed set of files.

## Rules

- **Edit only the files your prompt says you own.** Other fixers are editing the rest right now. If a fix needs a change in a file you don't own, don't make it: put it in your final message as "needs: <file>: <change>".
- Read `web/README.md` (area rules: typed GHES records, `gate()` per handler, optimistic writes with visible rollback, TanStack Form with 422 field errors, square corners, no new npm dependency, link only to routes that exist) and the AGENTS.md files that apply.
- Fix the root cause, not the symptom. Before each fix, reproduce the issue yourself. Model mock behavior on real GHES 3.22 behavior (e.g. an empty repo's contents API answers 404 "This repository is empty."; GHES refuses to delete only an *active* deployment). `design/SHARED.md` records features deliberately dropped (F62: Traffic, auto-merge, viewed files, org runner groups); don't build those back.
- Keep changes small and in the code's existing style. No new files unless they're needed. No comments that narrate the change.
- Don't commit, don't push, don't run `npm run build` or `npm run format` on the whole tree. Format only your own files: `cd web && npx oxfmt --write <your files>`.
- Typecheck with `cd web && npx tsrs --noEmit --pretty false 2>&1 | grep -E '<your paths>'`. Other fixers' half-done edits may break other files; only your files must be clean.

## Patterns that recur across slices

- **Repos outside edge/raft/web.** `findRepo` in `web/src/mocks/world.ts` knows only edge, raft and web, while the canonical repo store is `db` in `web/src/mocks/areas/core-db.ts` (`db.repo`, `db.state`, `db.addRepo`), which also holds mira/dotfiles, mira/raft-notes, graftyard/.github, forks and new repos. Mocks that look a repo up elsewhere 404 for those. Fixer REPOSTORE owns that root fix; other fixers should not work around it in UI code.
- **Stale form errors.** Several forms keep a submit-time "required" error after the field is filled (REL-7, SETTINGS-5, AGENTS-8, CODE-10, ACTIONS-8), while login/signup lose it on blur (SIGNIN-5). The rule: a field shows one current error; editing the field clears its submit-time and server errors; leaving an empty required field doesn't silently disable the next submit. Fix it in your area's own field wrapper or form setup.
- **Not found.** A record that doesn't exist (unknown repo, org, team, hook, ruleset, ref, sha, session, App) gets a single not-found state, not a "Could not load / Not Found / Try again" box whose retry can never work. `web/src/routes/$owner.index.tsx` `beforeLoad` shows the existing pattern.

## Verify

A Vite dev server with hot reload runs at **the dev server on port 3111** (mock API on). Don't start, stop or restart it. Use `agent-browser` directly with your own session (`agent-browser --session <SESSION> ...`, then `set viewport 1280 800 2`); `agent-browser skills get core --full` gives the commands. For each issue: reproduce it first, fix it, then show the fix in the browser (screenshot or DOM/console check, and look at the screenshot with view_media). Check the console for new errors. For layout issues, check 390 px (`set viewport 390 844 2`) and 1280 px both. Hot reload may reload your page when another fixer saves a file; just repeat the step.

## Final message

A table of your issue IDs with `FIXED` (one line: root cause and fix), `NOT A BUG` (why, with evidence), or `NEEDS` (the change needed in a file you don't own). Then the list of files you changed and anything you couldn't verify. Save the screenshots that prove fixes in an output folder outside the repository. Close your browser session.
