# LR-8b plan: OIDC, the first site admin's sign-in link, and paging, run from the docs

**Proposal: one fresh docs-only install, graft-m8lr9 at `git-lr9.graftyard.dev`, about $2.30 by the meter with a $4
stop, torn down the same day.** It runs LR-8's harness again with three more journeys. Not run: plan only. One $0 fix
must land first: graft-m4a's sites bind the account's only `ACTIONS_OIDC_KEY_A` and `_B`, so no second install on this
account can write its own OIDC keys (below).

LR-8's tester skipped these three because the push, pull request and Actions journeys need none of them. Each is
documented (`deploy/install/README.md`, steps 4 and 7; `docs/admin-guide.md`, "The first site admin" and "Paging and
alerts"; `docs/on-call.md`) and has never been run from the docs.

## Reusing an install is not honest enough for two of the three

- **OIDC and paging are bindings the seal makes final.** The `ActionsOidcKey` slots, `PAGES`, `TRAFFIC`, `PAGER_DEST`
  and `vault_status` must be in place before `graftyard seal`, and LR-8's gaps G5 and G7 were exactly about that order:
  no step said how to write the OIDC keys before `--oidc`, and `vault init` came after `graft-ops`. An install that is
  already sealed cannot take them, and one sealed by a harness script proves nothing about the docs' order.
- **The sign-in link could run on an existing install**, since `admin bootstrap` is a request file sent after the
  seal. But LR-12 already ran it by hand against a local install (`tests/importbed/run.sh` with `KEEP=1`), so a hosted
  rerun on an old install adds only the real host's `/login/oauth/link` page. Run fresh, it costs nothing extra.
- **No docs install exists to reuse.** graft-m8lr8 is torn down. The standing installs (graft-m2b, graft-m3f,
  graft-m4a) are test-faults builds sealed by harness scripts.

The cost of fresh is the first `install`'s 4,096 Durable Object groups, about $1.30 once (`tests/m8/results/lr8.md`).
That is the design's precreate (R20, "`signup-groups`"), and every customer pays it, so it is part of what the row
measures.

## The precondition: OIDC key names an install can own ($0)

`deploy/actions-oidc/oidckey.mjs` writes `ACTIONS_OIDC_KEY_<slot>` with no prefix and refuses while any other
install's scripts bind that secret, and `workers/site/deploy.mjs --oidc <store id>` binds secrets of exactly those
names. graft-m4a-site-a, -b and -c bind both today [measured, 2026-12-19, the account's script settings]. So on this
account a new install's step 4 stops at "ACTIONS_OIDC_KEY_A is bound by another install's scripts". This is C25's
shared-store collision, recorded and not fixed.

The fix is to let the secret names carry the install's prefix while the binding names stay as the site reads them:
`--oidc <store id>/<secret prefix>` binds `ACTIONS_OIDC_KEY_A` to `<secret prefix>ACTIONS_OIDC_KEY_A`, and
`oidckey.mjs --prefix <secret prefix>` writes and guards that name. The site code reads binding names and is
unchanged. The admin guide's Rotation runbook and step 4 change with it. The fix touches only deploy tools: no edge
or site code, so no edgeboot run, and a node test of the binding plus the guard covers it.

Without the fix, the OIDC journey waits until graft-m4a is gone; the other two can run now.

## The run

LR-8's harness again (`tests/m8/lr8/`), with `PREFIX=graft-m8lr9`, host `git-lr9.graftyard.dev`, and a fresh-context
tester briefed from `docs/` only. The zone must be free: no other install's `http_ratelimit` rules (F370), so it does
not overlap the sealed row's attempt 20. Before the tester starts, the harness provides two things a customer brings
for themselves:

- **A paging destination.** A one-file Worker `graft-m8lr9-hook` on the install account that answers 200 and logs each
  request body, so `{"kind": "webhook", "url": "https://graft-m8lr9-hook.<subdomain>.workers.dev/in", "heartbeat":
  ".../hb"}` stands in for PagerDuty. The harness reads its Workers Logs; the teardown removes it with the prefix.
- **A fault that pages.** Once the install is sealed and the tester says paging is set up, the harness clears the vault
  Worker's crons on the vault account. That is the page `docs/on-call.md` lists as "no vault copy invocation has
  finished: is its copy cron set?", and its action is `graftyard vault upgrade`.

What the tester does, beyond LR-8's journeys:

| Journey | Docs | Passes when |
| --- | --- | --- |
| OIDC | Install step 4's `oidckey.mjs` and `--oidc`, step 7's `oidc bic-rule` and `oidc check`; the user guide's OIDC line | `oidc check` exits 0, and a workflow job with `permissions: id-token: write` gets a token from `ACTIONS_ID_TOKEN_REQUEST_URL` whose signature verifies against `https://<host>/_services/token/.well-known/jwks` with `iss` the host |
| The first site admin's link | Admin guide, "The first site admin" | `admin bootstrap` writes the link, `import send` commits it, and a browser (agent-browser) that pastes it at `/login/oauth/link` lands signed in; a second use is refused |
| Paging | Admin guide, "Paging and alerts"; `docs/on-call.md` | `alerts init` delivers its test page and heartbeat to the hook; after the harness's fault the hook receives that page; the tester follows the on-call row and the page stops repeating; the heartbeat keeps arriving |

## Cost

| Part | Estimate | Basis |
| --- | --- | --- |
| The install, push, pull request and Actions job | $1.86 | LR-8, measured (`tests/m8/raw/lr8/spend.log`) |
| `graft-ops` every minute with a pager, about 90 minutes instead of 65 | $0.15 | LR-8's $0.52 outside the precreate over 65 minutes [inference] |
| The vault running long enough to page (about 15 minutes past the fault) | $0.10 | [guess] |
| OIDC token, a second job, the hook Worker, the browser sign-in | under $0.10 | Requests only [inference] |
| **Total** | **about $2.30** | **Stop at $4** (the watchdog), same-day teardown by prefix and host |

The meter (`tests/fanout/acctcost.py`) counts Workers, Durable Objects and containers by prefix; the vault account's
spend is read separately and added. Plan fees (Pro, Workers Paid) are not counted, as for LR-8.

## What I need from the lead

1. GO or no-go on the precondition fix, at $0.
2. GO for the run once the zone is free, with prefix `graft-m8lr9` and host `git-lr9.graftyard.dev`.
