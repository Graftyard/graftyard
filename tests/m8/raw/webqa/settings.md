# SETTINGS slice: QA report

Session `qa-settings`, build served at http://localhost:4173, desktop viewport 1280×800@2x plus narrow 390×844@2x. Every route was loaded directly by URL and also reached from the settings sidebar, or for the app routes from the Developer settings list. Faults were run with `?fail=<key>` and cleared by resetting `sessionStorage['graftyard.fail']` before clicking "Try again". The console showed only the expected 503 logs from fault runs; no React warnings and no page errors appeared.

**Overall: ISSUES.** All 13 of 13 routes were covered. There are no high-severity bugs. Every write showed at once, survived client navigation, and rolled back with a toast when faulted.

## Coverage

| Route | URLs tested | Exercised | Result |
| --- | --- | --- | --- |
| settings.profile | `/settings`, which redirects to `/settings/profile`; `?fail=account-emails`; `?fail=account-profile-save` | Edited every field; client URL validation; server 422 on `http://x` placed under URL; saved, then navigated away and back; public email select; `user` and `account-emails` read faults contained with working Try again; save fault rolled back with a toast | ISSUES (SETTINGS-3) |
| settings.account | `/settings/account`; `?fail=account-rename,account-delete`; `?fail=user` | Rename: client regex error, wrong-password 422, wrong-2FA 422 (`000000`), taken name (`tomas`), valid rename updates the top bar and user menu. Delete: dialog stays disabled until the login and phrase match, Escape closes it, wrong password 422, success state shown. Both write faults show toasts, and the dialog stays open | ISSUES (SETTINGS-1) |
| settings.appearance | `/settings/appearance` | Light, Dark, and System each apply the `dark` class and set `localStorage.theme`; the choice persists across a reload; the top-bar toggle stays in sync with the radio group | PASS |
| settings.emails | `/settings/emails`; `?fail=account-emails`; `?fail=account-email-add,account-email-delete,account-email-verify` | Empty, malformed, taken, and duplicate (case-insensitive) addresses give field errors; add shows Unverified and flips to Verified after about 8 s; resend; remove confirms first, Cancel keeps the row; rows persist across navigation; read fault contained; each write fault rolls back with a toast. No "make primary" control exists and the mock has no endpoint for it, so I did not test it | PASS |
| settings.keys | `/settings/keys`; `?fail=account-keys,account-gpg-keys`; `?fail=account-key-add,account-key-delete,account-gpg-add,account-gpg-delete` | SSH add, both authentication and signing (the key lands in the right list, and the fingerprint matches `ssh-keygen -l`); invalid base64; blank fields; duplicate key gives "key is already in use"; GPG add with a real exported ed25519 key (key ID matches gpg); invalid armor; delete with confirm and with Cancel; GPG empty state; read faults contained in three regions; write faults roll back | ISSUES (SETTINGS-5) |
| settings.tokens | `/settings/tokens`, `?tab=classic`, `?new=true`, `?tab=classic&new=true`; `?fail=account-tokens`; `?fail=account-token-create,account-token-delete,account-token-regenerate` | Classic: blank note error, scope tree (parent checks and locks children), duplicate note 422, No expiration, token shown once with Copy (shows "Copied") and Done. Fine-grained: blank name and no repos errors, resource owner, repo picker, permission matrix, custom date error and then a picked date. Regenerate dialog shows a new value and the new expiry; delete confirms; tabs; Escape closes dialogs; list persists across navigation; all faults contained or rolled back | PASS |
| settings.security | `/settings/security`, `?q=…`; `?fail=account-security,account-sessions,account-security-log`; `?fail=account-session-revoke,account-recovery-codes,account-2fa-setup` | Recovery codes through step-up (wrong code `000000` gives an error, then a good code works); codes shown once with Download, Copy, and Done; remove authenticator through a recovery code (count goes 16 → 15 → 14); set up authenticator again; session revoke confirms; log filter chips, text search, empty result, pagination; three read faults contained; write faults show toasts and roll back | ISSUES (SETTINGS-4, SETTINGS-6, SETTINGS-8) |
| settings.applications | `/settings/applications`; `?fail=account-grants,account-authorized-apps`; `?fail=account-grant-revoke,account-authorized-app-revoke` | Revoke OAuth grants and GitHub Apps after a confirm; both empty states; "Installed GitHub Apps" link; persistence across navigation; faults contained and rolled back | ISSUES (SETTINGS-7) |
| settings.developers | `/settings/developers`, `?tab=oauth-apps`, `&oauth=new`, `&oauth=<client_id>`, `&oauth=nope`; `?fail=account-apps`, `account-oauth-apps`, `account-oauth-app`, and the save, secret, secret-delete, delete, and create keys | Both tabs and their lists; register an OAuth app (blank, bad URL, and duplicate-name errors, then a valid app with device flow); generate a client secret shown once; delete the secret; edit; delete the app returns to the list; a bad client_id shows the region error; every fault contained | PASS |
| settings.apps.new | `/settings/apps/new`, `?manifest=<json>&state=abc`, `?manifest=%7Bbad`, `?fail=account-app-create` | Empty submit errors; bad callback, setup, and webhook URLs give field errors; server webhook 422 lands under its field; permissions gate the events; create → one-time code → credentials shown once → "Go to the App"; prefill from a manifest and its banner; invalid manifest warning; create fault shows a toast | ISSUES (SETTINGS-9) |
| settings.apps.$slug | `/settings/apps/release-notes-bot`, `?tab=keys`, `installations`, `advanced`, `&delivery=1105`; `/settings/apps/does-not-exist`; `?fail=account-app`, `account-app-installations`, `account-app-deliveries`, and the eight write keys | Edit and save persists; generate a private key (downloads, toast shows the fingerprint); delete a key; deleting the last key is refused and rolled back; installation token; suspend and unsuspend; uninstall confirms; delivery detail and redeliver; Install App link renders `/apps/$slug/installations/new`; delete the App returns to Developer settings with the empty state; unknown slug shows a contained Not Found; all faults contained or rolled back. The page has no "client secret" control: only `apps/new` credentials show one. The brief lists it, but the README does not promise it | PASS |
| settings.installations | `/settings/installations`, `?configure=1110`; `?fail=account-installations`; `?configure=1110&fail=account-installation-repos`; `?fail=account-installation-repo,account-uninstall,account-installation-save` | Configure toggle (URL param); remove and add repositories, then save, updates "Reaches now"; switch to all repositories updates the badge; uninstall confirms, and the last app removes its account group; read faults contained; write faults show toasts and roll back | PASS |
| settings.notifications | `/settings/notifications`; `?fail=account-delivery`; `?fail=account-delivery-save` | The page has a single control, the delivery radio (On Graftyard, Email, Both); every option saves with a toast and persists across navigation; read fault contained; save fault applies optimistically, then rolls back with a toast | PASS |

Narrow viewport (390 px): profile, tokens, keys, installations, and the app page lay out correctly. The security log overflows (SETTINGS-8). Keyboard: Enter submits each form, Escape closes every dialog I tried, and Tab focus shows a visible ring.

## Issues

### SETTINGS-1: After a rename, "Your profile" links to a Not found page (medium)
- Repro: open http://localhost:4173/settings/account. Set Username to `mira-renamed`, Current password to any value, and Two-factor code to `123456`. Press Enter. Open the user menu and choose **Your profile**.
- Expected: the profile at `/mira-renamed` renders.
- Actual: `/mira-renamed` shows "Not found. No page lives at this address." The top bar already says `mira-renamed`.
- Screenshot: `account-rename-profile.png`
- Suspected cause: the rename handler changes only `me.login` (`web/src/mocks/areas/account-ui.ts:372`). `GET /users/{username}` looks the login up in the orgs store's `people` map, which is keyed by the old login (`web/src/mocks/areas/orgs-db.ts:94` and `:188`). Repositories owned by `mira` keep the old owner login as well.

### SETTINGS-2: (withdrawn)
I suspected that clearing the security log search left a stale `?q=`. That turned out to be agent-browser's `fill ""` not firing an input event. Typing Backspace or Ctrl+A then Delete clears the filter correctly.

### SETTINGS-3: The Emails page shows a stale "Public" badge after the public email changes on Profile (low)
- Repro: on http://localhost:4173/settings/profile, set Public email to `mira@okafor.dev` and click **Update profile**. Click **Emails** in the sidebar.
- Expected: the Public badge is on `mira@okafor.dev`.
- Actual: the badge stays on `mira@graftyard.test` until the 30 s `staleTime` passes. After that, a revisit shows it moved.
- Screenshot: `emails-stale-public.png`
- Suspected cause: the profile save's `onSuccess` sets only the user query and does not invalidate `emailsQuery` (`web/src/routes/settings.profile.tsx:63`). The mock rewrites email visibility on that PATCH (`web/src/mocks/areas/account.ts:113-116`).

### SETTINGS-4: Adding an authenticator app while 2FA is on closes the setup panel before the step-up finishes (low)
- Repro: on http://localhost:4173/settings/security, remove the authenticator app, so the security key keeps 2FA on. Click **Set up** and enter `000000`, which stands for a wrong code. Click **Verify and add**. In the step-up dialog, use a valid recovery code.
- Expected: the TOTP code error shows next to the setup form, so the user can correct the code.
- Actual: the setup panel and the code are cleared as soon as the step-up dialog opens. The TOTP error ("Two-factor code verification failed") then shows inside the step-up dialog, where only the recovery code can be changed. The user has to close the dialog and start setup again. The bad TOTP code is also only checked after the step-up, so a recovery code can be consumed for an attempt that fails.
- Screenshot: `security-setup-closed-during-stepup.png`
- Suspected cause: `guarded()` returns `Promise.resolve()` as soon as it opens the step-up (`web/src/routes/settings.security.tsx:129-130`), so `enable()` runs `.then(() => { setSetup(undefined); setCode("") })` right away (`:159-163`).

### SETTINGS-5: The SSH and GPG key forms keep "Key can't be blank" after the key is filled in (low)
- Repro: on http://localhost:4173/settings/keys, click **New SSH key**, then click **Add SSH key** with both fields empty. Type `ssh-ed25519 notbase64!!` in Key.
- Expected: only "Key is invalid. The key data is not base64."
- Actual: "Key can't be blank" and the base64 error both show under a field that is not blank.
- Screenshot: `keys-invalid.png`
- Suspected cause: the `onSubmit` validator error is never cleared by a change; only `onServer` is cleared (`web/src/areas/account/kit.tsx`, `change()`). The validators are at `web/src/routes/settings.keys.tsx:270` (SSH) and `:445` (GPG).

### SETTINGS-6: The security log says "last 90 days" but lists events up to 119 days old (low)
- Repro: on http://localhost:4173/settings/security, click the **user.failed_login** chip.
- Expected: no row older than 90 days.
- Actual: rows read "4 months ago", and the full log has 42 rows that run to 119 days.
- Suspected cause: the seed loop `for (let day = 61; day < 120; …)` (`web/src/mocks/areas/account-db.ts:118`), set against the copy at `web/src/routes/settings.security.tsx:547`.

### SETTINGS-7: Revoke buttons on Applications all have the same accessible name, "Revoke" (low, a11y)
- Repro: on http://localhost:4173/settings/applications, inspect the accessibility tree.
- Expected: each button names its app, as Keys, Tokens, and Emails do (for example `aria-label="Delete qa key"`).
- Actual: five buttons are all named "Revoke", so a screen-reader user cannot tell which app a button revokes.
- Suspected location: the trigger buttons at `web/src/routes/settings.applications.tsx:117` and `:170` have no `aria-label`.

### SETTINGS-8: The security log table overflows the page at 390 px (low, layout)
- Repro: at a 390×844 viewport, open http://localhost:4173/settings/security.
- Expected: the table scrolls inside its box, or it reflows.
- Actual: `document.scrollWidth` is 897 against 390, so the whole page scrolls sideways. The Detail, Where, and When columns are clipped past the right edge.
- Screenshot: `narrow-security-log.png`
- Suspected cause: the table's wrapper `<div className="border">` in `LogGrid` (`web/src/routes/settings.security.tsx`, around line 636) has no `overflow-x-auto`, and every ancestor is `overflow: visible`.

### SETTINGS-9: The webhook URL 422 says "required" for a URL that was filled in (low)
- Repro: on http://localhost:4173/settings/apps/new, fill in the name and homepage. Set Webhook URL to `https://hook` and submit.
- Expected: an error saying the URL is invalid. The client check accepts `https://hook`, but the server rejects it.
- Actual: the field shows "Webhook URL is required while the webhook is active" under a filled-in field.
- Suspected location: `checkManifest` uses one message for both a missing URL and an invalid one (`web/src/mocks/areas/account-ui.ts:211-217`). The client `url()` check is laxer than `URL_RE` (`web/src/areas/account/app-form.tsx:78-85`, against `account-ui.ts:56`).

## Notes and assumptions
- The brief mentions "primary" email, "every toggle" on Notifications, and a "client secret" on `apps.$slug`. None of these exists in the UI or the mock, and the README does not promise them, so I do not report them as bugs.
- `account-keys` gates both the SSH authentication-key and signing-key lists, and `account-app-deliveries` gates both the delivery list and its detail. That looks intentional, so I do not report it.
- Writes change an in-memory store, so I reloaded between destructive runs to reset the seed.
