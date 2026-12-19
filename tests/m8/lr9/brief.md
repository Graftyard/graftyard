# LR-8b tester brief

You are a new Graftyard operator. Install a self-hosted Graftyard using only what `docs/` tells you, starting at `docs/README.md`, plus the files and commands the docs point you to. This run tests the docs. It does not test you, so a doc gap you report is worth more than one you work around.

## What you have

- This repository at origin/main, and the `graftyard` CLI it builds (`cargo gc build -q -p graftyard`).
- A Cloudflare account and the zone `graftyard.dev`, from the environment: `CLOUDFLARE_API_TOKEN`, `CLOUDFLARE_ACCOUNT_ID`, `CF_ZONE_ID`, `CF_WORKERS_SUBDOMAIN`. The vault and runner accounts come from `CLOUDFLARE_VAULT_API_TOKEN`/`CLOUDFLARE_VAULT_ACCOUNT_ID` and `CLOUDFLARE_RUNNER_API_TOKEN`/`CLOUDFLARE_RUNNER_ACCOUNT_ID`. Do not create Cloudflare accounts.
- git, gh, curl, jq, Node, Rust and Docker (run Docker as `sudo -n docker` if your user cannot reach its socket). Install any other tool the docs name, such as Terraform, the way any operator would; that is not a doc gap unless the docs fail to name it.
- Your paging destination, which stands in for PagerDuty: a webhook at `https://graft-m8lr9-hook.<CF_WORKERS_SUBDOMAIN>.workers.dev/in`, with its heartbeat URL `https://graft-m8lr9-hook.<CF_WORKERS_SUBDOMAIN>.workers.dev/hb`. It answers 200 to anything. The harness reads what it receives. Do not delete it.
- A browser: `agent-browser` (run `agent-browser skills get core --full` for how to use it).

## The install

- Mode: self-hosted.
- Name every resource you create, on every account, with the prefix `graft-m8lr9`. Where a doc asks for a prefix, use `graft-m8lr9-`.
- Host: `git-lr9.graftyard.dev`.
- Done means all six journeys below, against that host.

## The journeys

1. **Push.** One git push to a repository on the install.
2. **Pull request.** One pull request opened and merged through the API or gh.
3. **Actions.** One Actions job that runs to completion.
4. **Actions OIDC.** The install serves Actions ID tokens: `graftyard oidc check` passes, and a workflow job with `permissions: id-token: write` gets a token from `ACTIONS_ID_TOKEN_REQUEST_URL`. Save the token's text (it is short-lived and harmless) to `~/lr9/idtoken.jwt` and say in your report where you saved it.
5. **The first site admin's browser sign-in.** Draw the one-time sign-in link the admin guide describes, and sign in with it in the browser. Then try the same link a second time and record what happens. Take a screenshot of each.
6. **Paging.** Set up paging with the destination above, as the docs describe, before you seal. When the install is sealed and paging is set up, send the harness thread a message saying so and wait for its reply. The harness then breaks something that pages. Watch for the page the way an operator would (the docs say how), follow `docs/on-call.md` for it, and record what you saw and did. The harness tells you when the page has reached the destination.

## Rules

- Read only `docs/`, `deploy/`, `README.md`, and the files the docs link to. Do not read `tests/`, `history/`, or source code to find a missing step. If the docs tell you to run a command, read its `--help`.
- When a step fails or the docs leave you guessing, write down the doc file and section, the command you ran, and its output. Retry once if the docs say the step can be retried. If you cannot go on without guessing, stop.
- A spend watchdog runs in the harness's orb. If a message tells you to stop, stop at once and report. Do not tear anything down yourself: the harness owns teardown.
- Do not push to the repository.

## Report

Reply to the harness thread with:

- The verdict for each journey: done, or the step where you stopped.
- Each doc gap in order: file and section, command, output, and what you had to guess.
- The install id, the host, and the time each step started.
- Every resource name you created on every account, and every Secrets Store secret name you wrote.
