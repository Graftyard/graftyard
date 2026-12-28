# SIGNIN slice QA report

Tester session: `qa-signin`. Build under test: static preview at http://localhost:4173 (MSW mocks, viewer `mira`). Viewport 1280x800@2x, plus 390x844@2x for one page of each type. All screenshots referenced below are in this folder and were inspected.

Overall result: **ISSUES**. All 9 routes were covered; 8 issues were found.

## Coverage

| Route | URLs tested | What was exercised | Result |
| --- | --- | --- | --- |
| `login.index.tsx` | `/login`, `/login?return_to=/graftyard/edge`, `/login?return_to=%2F%5Cexample.com%2Fphish`, `/login?fail=login`, `/login?fail=login-2fa`, `/login?fail=signed-out` | Reached by direct load and from the Sign in links on signup, verify, and reset. Tested an empty submit, password `wrong`, an unknown user, `TOMAS` (case-insensitive, TOTP only), email login `mira@okafor.dev`, and the 2FA step (security key, authenticator 000000 then 123456, wrong recovery code, method switching, "Use a different account"). Also tested return_to redirects, the "Forgot password?", "Create an account", and "Enter a code" links, both fault keys, and the narrow viewport. There is no SSO/OIDC button (the README does not promise one). | ISSUES (SIGNIN-1, SIGNIN-5, SIGNIN-8) |
| `login.verify.tsx` | `/login/verify?account=7&code=verify-me`, `?code=nope`, no params, `?fail=account-verify-link` | Tested a valid code, a wrong or used code (410 card with "Send a new link" to `/settings/emails`), a missing code, and the fault (contained card; "Try again" works once the fault is cleared). There is no resend button on this page; the expired card links to the emails page instead. | PASS |
| `login.reset.tsx` | `/login/reset`, `?fail=account-reset-request`, `?account=7&code=reset-me`, `?account=7` only, `?fail=account-reset` | Tested the request form (empty error, sent card, "Back to sign in"), the new-password form (too short, a mismatch in each direction, success card), both faults (toast, form kept), and a page with only `account` set (falls back to the request form). | PASS |
| `login.device.tsx` | `/login/device`, `?user_code=wdjb-mjht`, `?user_code=WDJB-MJHT&fail=oauth-device`, `&fail=oauth-device-authorize`, `&fail=signed-out` | Tested invalid `ZZZZZZZZ`, expired `KQRT-8XPL`, used `HVNM-4ZCB`, valid `WDJB-MJHT` (lowercase prefill works), the confirm card with scopes and countdown, Cancel (denied card), and Authorize (done card; the grant shows on `/settings/applications`). Also tested both faults, the signed-out redirect with the round trip back after sign-in, and the narrow viewport. | ISSUES (SIGNIN-6) |
| `login.oauth.authorize.tsx` | `/login/oauth/authorize` plus all 4 example links, `client_id=nope123`, `scope=bogus`, `&fail=oauth-authorize`, `&fail=oauth-authorize-submit`, `&fail=signed-out` | Checked the example list; the GitHub CLI consent (localhost warning, already-authorized notice); Sprint Board approve (redirect URL with `code` and `state`; the grant persists in Applications) and deny (`error=access_denied`); the GitHub App permissions; a bad redirect_uri, an unknown client, and an unknown scope (refused card); the read fault (region error, "Try again" recovers); the submit fault (toast); the signed-out redirect; and the narrow viewport. | PASS |
| `signup.tsx` | `/signup`, `?fail=account-signup` | Tested every field empty; invalid usernames `bad name!` and `-x`; taken usernames `tomas`, `Admin` (reserved), and `mira`; email `a@b` (server says invalid); duplicate email `mira@okafor.dev`; a short password; success (email lowercased in the sent card); "Start again" (keeps the values); the fault (toast); and the Sign in link. | ISSUES (SIGNIN-5) |
| `apps.$slug.installations.new.tsx` | `/apps/renovate/installations/new`, `?account=mira`, `?account=bogus`, `/apps/release-notes-bot/installations/new?account=graftyard`, `/apps/no-such-app/installations/new`, `?fail=account-app`, `?fail=account-installations` | Reached from `/settings/apps/release-notes-bot` "Install App". Tested the account picker (Install versus Configure), all versus selected repositories (combobox, chip remove, Install disabled with no selection), the install fault (toast, state kept), success (alert; the new installation is on `/settings/installations`), an "already installed" install, a private app on an org, Cancel, both read faults, an unknown slug, and the narrow viewport. | ISSUES (SIGNIN-7) |
| `orgs_.$org.invitation.tsx` | `/orgs/tidepool/invitation`, `/orgs/graftyard/invitation`, `/orgs/nope-org/invitation`, `?fail=orgs-my-membership`, `?fail=orgs-accept`, `?fail=signed-out` | Tested a pending invite, Join, "Not now" (goes to `/`), the member state, the no-invitation state, the read fault plus "Try again", the accept fault plus "Try again", "Go to tidepool", navigating back after accepting, and signed-out. | ISSUES (SIGNIN-2, SIGNIN-3, SIGNIN-4) |
| `orgs.$org.settings.authentication-security.tsx` | `/orgs/graftyard/settings/authentication-security`, `?fail=org-two-factor`, `?fail=org-two-factor-save` | Reached from the org settings sidebar. Toggled off (confirm dialog, toast, "Would lose access: octo-intern") and on (confirm text, toast "1 outside collaborator removed"); Escape and Cancel close the dialog without change; Space on the focused switch opens the confirm. The save fault keeps the switch unchanged and shows a toast; the read fault is contained with a working "Try again". The state survives client navigation to Profile and back. Narrow viewport checked. The page has no SSO settings (none are promised). The warning for an owner without 2FA was not reached because the viewer has 2FA and turning it off belongs to the account-settings slice. | PASS |

Console: after `console --clear`, a direct load of every route in the slice logged 0 console warnings or errors and 0 page errors. The only `[error]` entries seen came from requests faulted on purpose (503) and from `signed-out` (401).

Narrow viewport (390 px): `scrollWidth` was 390 on login, device, oauth, install, and authentication-security, so nothing overflows. On the org settings page the sidebar stacks above the content, so the control sits below the fold (`narrow-authsec.png`). That is the shared layout's choice and is not reported.

## Signed-in top bar on these pages

Every page in the slice renders the full signed-in top bar from `web/src/routes/__root.tsx` (`AppShell`, lines 66-96): search, "Notifications, 6 unread", Mock, theme, and mira's user menu.

- That is correct for `login/device`, `login/oauth/authorize`, `orgs/$org/invitation`, `apps/$slug/installations/new`, and `orgs/$org/settings/authentication-security`. These all need a signed-in viewer, and each one sends a signed-out person to sign in first.
- It is wrong for `login`, `signup`, `login/reset`, and (arguably) `login/verify`, which are pages for signed-out people. See SIGNIN-8.

## Issues

### SIGNIN-1: Open redirect through `return_to=/\host` after sign-in (high)

- Repro: open `http://localhost:4173/login?return_to=%2F%5Cexample.com%2Fphish`, sign in as `mira` / `pw12345`, then click "Use security key" (or enter any 6 digits).
- Expected: `return_to` accepts only same-origin paths, so the browser stays on this host.
- Actual: the browser goes to `https://example.com/phish`. Browsers treat `/\example.com` as the protocol-relative `//example.com`. The guard rejects only a leading `//`.
- Control: `return_to=%2Fgraftyard%2Fedge` correctly lands on `/graftyard/edge`.
- Evidence: `agent-browser get url` printed `https://example.com/phish` after the 2FA step.
- Suspected code: `web/src/routes/login.index.tsx:27-33` (`validateSearch`). The value then reaches `window.location.assign(return_to)` at lines 48 and 89. A fix should parse it with `new URL(return_to, location.origin)` and require the same origin.

### SIGNIN-2: The invitation accept fault cannot be retried; "Try again" never leaves the error card (medium)

- Repro: open `http://localhost:4173/orgs/tidepool/invitation?fail=orgs-accept` and click "Join tidepool". The page shows "Could not open the invitation / Service Unavailable" with "Try again". Clear the fault (remove `?fail=` and clear sessionStorage), then click "Try again" twice.
- Expected: "Try again" retries the accept, or brings back the Join card.
- Actual: the page stays on the error card. "Try again" calls `membership.refetch()`, but `accept.isError` stays true, so the page can only recover through a reload. The error card also replaces the invitation, so a failed write does not roll back visibly to the Join button.
- Screenshots: `invite-accept-fault.png`, `invite-after-tryagain.png`.
- Suspected code: `web/src/routes/orgs_.$org.invitation.tsx:53-70`. Here `accept.isError` shares the read-error branch, and the button refetches only the read. A fix should call `accept.reset()` on retry, or show the accept error inline under the Join button.

### SIGNIN-3: "Go to tidepool" after accepting opens an org page where every region is "Not Found" (medium)

- Repro: open `http://localhost:4173/orgs/tidepool/invitation`, click "Join tidepool", then click "Go to tidepool".
- Expected: the organization page of the org just joined renders.
- Actual: `/orgs/tidepool` shows "Could not load organization / Not Found" and the same error in every region (popular repositories, repositories, people, top languages).
- Screenshot: `invite-goto-org.png`.
- Suspected code: the mock invites the viewer to `tidepool` (`web/src/mocks/areas/orgs.ts:87-103`, `invitedBy`/`accepted`), but `findOrg` and the org reads only know the seed org. The link itself is `web/src/routes/orgs_.$org.invitation.tsx:48`. The likely fix is to give `tidepool` an org record, or to make an accepted invite add one.

### SIGNIN-4: After accepting, going away and back shows the invitation as pending again, and Join then says "No invitation" (medium)

- Repro: open `/orgs/tidepool/invitation`, click "Join tidepool" (the "You are a member of tidepool" card appears), click the Graftyard logo, then press browser Back. This is all client navigation; `window.__marker` survived, so the page did not reload.
- Expected: the page still shows "You are a member of tidepool".
- Actual: it shows "Join tidepool" again (`invite-stale-after-back.png`). Clicking Join then shows "No invitation for you here" (`invite-rejoin-after-back.png`), because the PATCH answers 404 for a membership that is already active.
- Suspected code: `web/src/routes/orgs_.$org.invitation.tsx:29-36`. The `accept` mutation neither writes its result into the `["user","memberships",org]` query nor invalidates it, so the cached `pending` membership (staleTime 30 s) is served again. A fix is `onSuccess: (m) => queryClient.setQueryData(["user","memberships",org], m)`.

### SIGNIN-5: A required-field error vanishes when focus leaves the field, and the next submit does nothing and shows no error (medium)

- Repro (login): open `http://localhost:4173/login`, type a password, click into the empty username field, and press Enter. "Enter your username or email" appears. Now click the "Sign in" button.
- Expected: the form does not submit and the username error stays.
- Actual: the username error disappears and `aria-invalid` is removed (null). Nothing is submitted and nothing explains why. This reproduced 3 out of 3 times: the error was present after Enter and gone after the click.
- Signup shows the same thing: reach `/signup` from the login page's "Create an account" link, press Enter in the focused empty Username field, then click "Create account". The Email and Password errors show but "Choose a username" does not (`signup-client-nav-missing-username-error.png`; compare a fresh load in `signup-empty.png`).
- Screenshot: `login-required-error-lost.png` (empty username, no error, still on the form).
- Suspected code: the validators are `onSubmit`-only (`web/src/routes/login.index.tsx:135-150`, `web/src/routes/signup.tsx:88-110`), and `TextField` wires `onBlur={field.handleBlur}` (`web/src/areas/account/kit.tsx:97,109`). In TanStack Form 1.33.5 the blur validation pass clears the field's `onSubmit` error. The form then counts as invalid without showing an error, so `handleSubmit` stops. A likely fix is to validate on `onChange` + `onSubmit` (or `onBlur` as well), or to use `onDynamic` with `revalidateLogic()`.

### SIGNIN-6: Device-code errors are cut to one line ("Start again…") (low)

- Repro: open `http://localhost:4173/login/device`, type `HVNM4ZCB` (or `KQRT8XPL`), and press Enter.
- Expected: the full message is readable, for example "That code has already been used. Start again on your device for a new one."
- Actual: the alert reads "That code has already been used. Start again…". The rest is clipped.
- Screenshot: `device-used.png` (the expired-code case is in `device-expired.png`).
- Suspected code: `AlertTitle` has `line-clamp-1` (`web/src/components/reui/alert.tsx:53`), and server messages go into it at `web/src/routes/login.device.tsx:167,238`. The same pattern can clip messages at `web/src/routes/login.index.tsx:121` and `web/src/routes/apps.$slug.installations.new.tsx:184`. A fix should put long text in `AlertDescription`, or override the clamp.

### SIGNIN-7: An unknown App slug shows a retryable "Could not load GitHub app / Not Found" instead of a not-found state (medium)

- Repro: open `http://localhost:4173/apps/no-such-app/installations/new`.
- Expected: a plain "No such app" (or not-found) state, with no retry. A 404 does not get better on retry.
- Actual: the generic region error "Could not load GitHub app / Not Found" with "Try again". The component's own `if (!app) return "No such app."` branch can never run, because the suspense query throws on the 404.
- Screenshot: `install-unknown.png`.
- Suspected code: `web/src/routes/apps.$slug.installations.new.tsx:48` (`useSuspenseQuery(appQuery(slug))`) and line 96 (the dead branch). `appQuery` is in `web/src/areas/account/queries.ts:150-155`.

### SIGNIN-8: The sign-in, signup, and reset pages render the full signed-in top bar (low)

- Repro: open `http://localhost:4173/login` (also `/signup`, `/login/reset`, `/login/verify?...`).
- Expected: an unauthenticated page shows a minimal header with no notifications, search, or user menu, or at least handles an already signed-in viewer.
- Actual: the header shows the search box, "Notifications, 6 unread", and mira's avatar menu above a "Sign in to Graftyard" form (`login.png`). Under `?fail=signed-out` the menu correctly becomes a "Sign in" link, but the notifications bell (a link to the inbox) and search still show for a signed-out visitor (`login-signed-out.png`).
- Suspected code: `web/src/routes/__root.tsx:66-96`. `AppShell` draws the same chrome on every route, and the `topbar` slot and `UserMenu` cannot tell auth pages apart.

## Observations (not reported as bugs)

- The login page has no SSO/OIDC button, and authentication-security has no SSO settings. The README does not promise either. The mock sessions mention an "OpenID Connect sign-in" device label only.
- Device Cancel leaves the code usable. This matches the comment in `account-ui.ts` ("the edge has no deny op").
- `/login/reset?account=7&code=reset-me` works again after a reload because the in-memory store resets, as the brief says it does.
- `agent-browser fill <sel> ''` does not fire React's onChange. One signup run therefore submitted a stale username. That is a tool artifact, not an app bug: typing and then deleting a character correctly shows "Choose a username".
