# M8: the web app's full QA pass (2026-12-26)

**Every route of the web app was tested in a browser, and 110 of the 114 findings are fixed on main in `b1f270437`.** The other four describe features F62 dropped on purpose (auto-merge, Insights Traffic, org runner groups, viewed files), and `web/README.md` no longer promises them. The pass ran at $0: the mock app, locally, with no Cloudflare resource. Ben asked for it on 2026-12-26: "I need every single screen thoroughly tested. All functionality needs to be bug free."

## How it ran

1. **Test.** Twelve testers ran in parallel, one per area of `web/src/areas/`, each driving its own `agent-browser` session against the production build (`npx vite build`, served by `web/scripts/preview.mjs`). Each followed one brief, [`tests/m8/raw/webqa/BRIEF.md`](../raw/webqa/BRIEF.md): every route in its slice loaded directly and through the app's links, every control and write, every read and write fault through `?fail=<key>`, empty states, keyboard use, and a 390 px width. Each wrote a report with repro steps, expected and actual results, a screenshot and a suspected file and line.
2. **Fix.** Eleven fixers ran in parallel against one Vite dev server, each owning a fixed set of files ([`FIXBRIEF.md`](../raw/webqa/FIXBRIEF.md)), so no two edited the same file. A change one needed in another's file came back to the lead. Each reproduced its issues first and showed each fix in the browser.
3. **Check.** The lead applied the cross-file changes, ran `npm run check` (format, typecheck, emails, build), and swept 77 routes on the production build for console errors and stray "Could not load" boxes. Both were clean.

## What it found

| Slice | Routes | Issues | High | Report |
| --- | --- | --- | --- | --- |
| Shell and core | 13 | 7 | 1 | [`shell.md`](../raw/webqa/shell.md) |
| Code | 9 | 13 | 0 | [`code.md`](../raw/webqa/code.md) |
| Issues | 8 | 6 | 1 | [`issues.md`](../raw/webqa/issues.md) |
| Pull requests | 3 | 11 | 1 | [`pulls.md`](../raw/webqa/pulls.md) |
| Actions | 10 | 9 | 1 | [`actions.md`](../raw/webqa/actions.md) |
| Releases | 7 | 8 | 1 | [`releases.md`](../raw/webqa/releases.md) |
| Repository admin | 14 | 13 | 2 | [`repo-admin.md`](../raw/webqa/repo-admin.md) |
| Organizations | 13 | 11 | 0 | [`orgs.md`](../raw/webqa/orgs.md) |
| Sign-in | 9 | 8 | 1 | [`signin.md`](../raw/webqa/signin.md) |
| Account settings | 13 | 8 | 0 | [`settings.md`](../raw/webqa/settings.md) |
| Activity and site admin | 12 | 12 | 1 | [`activity-admin.md`](../raw/webqa/activity-admin.md) |
| Agents | 9 | 8 | 0 | [`agents-slice.md`](../raw/webqa/agents-slice.md) |

The high findings: an open redirect through `return_to` after sign-in; saving a branch protection rule dropped its team restrictions; repositories created at `/new`, from a template or by fork had no files; unchecking "Latest" on a release did nothing; "Delete branch" on a merged pull request never took; a deleted user could be promoted to site admin or impersonated; and agent pull request #17 shared its number with issue #17.

Three causes produced most of the medium findings, and each is fixed once:

- **The mocks knew only three repositories.** `findRepo` in `web/src/mocks/world.ts` held edge, raft and web, while `db` in `web/src/mocks/areas/core-db.ts` holds every repository. Stars, watches, Actions, releases and environments 404'd on `mira/dotfiles`, `graftyard/.github`, forks and new repositories. Every mock now looks a repository up in `db`, and `findRepo` is gone.
- **Three copies of the git data.** The pull request, agent and search mocks kept their own branches and commits beside the code area's store, so their commit links opened commits the commit page did not hold. They now read and write the code store.
- **No not-found state.** An unknown repository, organization, team, hook, ruleset, ref, sha, session or App showed "Could not load / Not Found / Try again", a retry that can never work. Each now shows one not-found state, from `beforeLoad` as `web/src/routes/$owner.index.tsx` already did.

## Not covered

- **The real backend.** The pass ran against the browser mocks, which are typed by the GHES 3.22 schema but are not the product. A build with `VITE_MOCK_API=false` against a local bed was not run; `tests/m4/bf38/` and `tests/m7/wp10/bf82.spec.mjs` cover some pages against a hosted install.
- **Not driven in the browser:** rebase and merge-commit merges (a squash merge was checked end to end), 17 of the 18 site-admin failure toasts (the suspend toast was shown failing), and a template or fork created through the forms (both were checked through the API).

## Rerun it

Build and serve the app, then give each tester the brief with its slice, a session name and an output folder:

```
cd web && npx vite build && PORT=4173 npm run preview
```

The slices are the areas in `web/README.md`, with the layouts in a slice of their own; the route files of each are the files in `web/src/routes/` that import from that area.
