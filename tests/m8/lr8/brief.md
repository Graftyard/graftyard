# LR-8 tester brief

You are a new Graftyard operator. Install a self-hosted Graftyard using only what `docs/` tells you, starting at `docs/README.md`, plus the files and commands the docs point you to. This run tests the docs. It does not test you, so a doc gap you report is worth more than one you work around.

## What you have

- This repository at origin/main, and the `graftyard` CLI it builds (`cargo gc build -q -p graftyard`).
- A Cloudflare account and the zone `graftyard.dev`, from the environment: `CLOUDFLARE_API_TOKEN`, `CLOUDFLARE_ACCOUNT_ID`, `CF_ZONE_ID`, `CF_WORKERS_SUBDOMAIN`. The vault and runner accounts come from `CLOUDFLARE_VAULT_API_TOKEN`/`CLOUDFLARE_VAULT_ACCOUNT_ID` and `CLOUDFLARE_RUNNER_API_TOKEN`/`CLOUDFLARE_RUNNER_ACCOUNT_ID`. Do not create Cloudflare accounts.
- git, gh, curl, jq, Node, Rust and Docker (run Docker as `sudo -n docker` if your user cannot reach its socket).
  Install any other tool the docs name, such as Terraform, the way any operator would; that is not a doc gap unless
  the docs fail to name it.

## The install

- Mode: self-hosted.
- Name every resource you create, on every account, with the prefix `graft-m8lr8`.
- Host: `git-lr8.graftyard.dev`.
- Done means one git push, one pull request opened and merged through the API or gh, and one Actions job that runs to completion, all against that host.

## Rules

- Read only `docs/`, `deploy/`, `README.md`, and the files the docs link to. Do not read `tests/`, `history/`, or source code to find a missing step. If the docs tell you to run a command, read its `--help`.
- When a step fails or the docs leave you guessing, write down the doc file and section, the command you ran, and its output. Retry once if the docs say the step can be retried. If you cannot go on without guessing, stop.
- A spend watchdog runs in the harness's orb. If a message tells you to stop, stop at once and report. Do not tear anything down yourself: the harness owns teardown.
- Do not push to the repository.

## Report

Reply to the harness thread with:

- The verdict: done, or the step where you stopped.
- Each doc gap in order: file and section, command, output, and what you had to guess.
- The install id, the host, and the time each step started.
