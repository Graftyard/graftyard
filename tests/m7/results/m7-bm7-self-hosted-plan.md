# BM-7's self-hosted row, option (A): plan only, nothing spent (2026-12-08)

One row installs a self-hosted Graftyard from Terraform through `graftyard seal`. After the seal, `graft-ops` runs one
release roll, a `FormatsEnable` turns on a format the edge's variable never listed, and the edge sends it. Short
journeys follow. **Estimate $3 to $4, with an $8 stop on the row's prefix** [inference, figures below]. It needs the
lead's GO. No new Cloudflare account and no new id.

The operator chose option (A) for BM-7's "passes the gates of Milestones 1 to 6" (`FRAME.md`, "Operator decision,
2026-12-08, AM4 closed and BM-7's self-hosted row"). BM-1 to BM-6 stand as passed on test installs. This row covers
what those installs did not exercise (`tests/m7/results/m7-bm7-audit.md`, "1b"). "Into new accounts" means a new
install in the same account. F247's fix (`decisions/DECISIONS.md`, "`edge-enabled-view`") is the code this row proves
hosted.

## The install

| Item | Value |
| --- | --- |
| Prefix | `graft-m7h` (no earlier use in the repository) |
| Host | `git-m7h.graftyard.dev`, a new host in the existing Pro zone. Terraform imports the zone by its id, as the smoke did |
| Accounts | Install: the test account. Vault: the dedicated vault account (`CLOUDFLARE_VAULT_ACCOUNT_ID`, FRAME 2026-12-04). Runner: the runner account, recorded by `init` but given no script (see "Decisions") |
| Sites | `graft-m7h-site-{a,b,c}` in ENAM, WEUR and APAC, with buckets from Terraform |
| Code | main with F247's fix merged. Every script is built from that tree, the test-faults build (as BM-6's bundles were) so `/_bed/identity` can seed users (R14) |
| Keys | Customer, release and release-signing keys made in the orb (openssl), 0600 under `~/.graft-m7h`. The genesis names no vendor key. Genesis runs with `--offline-keys`, because the account already holds its one Secrets Store (OPEN-QUESTIONS C25). A customer-signed `Keys` then names this row's executor and drain keys, whose seeds go into that store under `graft-m7h-` names, as `tests/m7/hosted/bf64.sh` `ops` does |

## Steps

The script will be `tests/m7/hosted/bm7sh.sh`, one phase per call, logging through bf50.sh's `scrub`. It reuses
`tests/m6/hosted/bm6.sh`'s `bundles`, `ops`, `roll` and `enable` phases and `deploy/install/README.md`'s runbook.

1. **`start`.** Check that the tree matches origin/main and that nothing named `graft-m7h` exists in the install, vault
   or runner account. Record the start time for the spend stops.
2. **`terraform`.** Copy `deploy/install/example.tfvars`, then run `terraform apply`. It imports the zone and creates
   three site buckets, the export and release buckets, the `PrSync` queues and the two rate rules.
3. **`init`.** Run `graftyard init --mode self-hosted --vault-account <vault> --runner-account <runner>`. Then run
   `sites add` three times; each finds its Terraform bucket.
4. **`sites`.** Run `workers/site/deploy.mjs` with `--export-bucket` and `--ops graft-m7h-ops`.
5. **`genesis`.**
   - Run `genesis --offline-keys` with no `--vendor-key`, then `sign`.
   - Deploy the edge with `--anchor`, `BED_TOKEN`, and `FORMATS_ENABLED` set to the journeys' list (`tests/m7/wp7/formats.txt`) **minus 20.2**.
   - Run `install --genesis`, which precreates every `Tokens` and `Names` shard group (about 42 min).
   - Redeploy the edge with `--genesis-signed`.
6. **`ops`.**
   - Commit the customer-signed `Keys` with the row's executor and drain keys.
   - Mint the deploy token with Workers Scripts Write, Containers Write and Secrets Store Write (A54), and store it 0600 in the orb.
   - Deploy Workflows, then `graft-ops` with `--executor`, the release bucket, `GATE=pass` and 60 s dwells.
   - Deploy `graft-front`, then run `terraform apply` again with `front_script`, which creates the custom domain.
7. **`vault`.** Run `graftyard vault init` in the vault account with an install-scoped export token, so the feed has a
   puller.
8. **`seal`.** Run `graftyard seal --executor executor.json`. Since F337 (`decisions/DECISIONS.md`,
   "`seal-actions-bindings`"), it refuses unless every site binds `RUN_SERVICE_KEY` (`deploy.mjs --run-key`) and the
   edge `RUN_SERVICE_PUBLIC`, or `--no-actions` is passed. The first row (graft-m7h) predates the check, so it sealed
   without the key and its Actions job could not run; the second row deploys both. Then check that every `deploy.mjs`, `deploy-edge.mjs` and
   `sites add` refuses the install, and that no script has a new version.
9. **`bundles` and `roll`.**
   - Build R1 from the same tree: site, edge, ops and workflows, with `formats.txt` set to the edge's list plus 20.2, signed by the release key.
   - Put R1 in the release bucket, then run `graftyard release roll` until `done`.
   - Read back every script's `workers/tag` and every site's `SiteRelease`.
10. **`format`.** This is the F247 line.
    - Before: `POST /api/v3/user/keys` answers 503 "SSH keys need record format 20.2".
    - Commit `FormatsEnable 20.2`, signed by the customer key and the release key. `check_reported` accepts it only once every site reports R1.
    - After: the same request answers 201 within `POINTER_TTL`, and `GET /user/keys` lists the key.
    - The edge's live `FORMATS_ENABLED` is read back unchanged, without 20.2.
11. **`journeys`.**
    - Seed through `/_bed/identity`: an owner, a second user, an org, and PATs.
    - A stock `git clone` and `git push` over HTTPS through the custom domain.
    - Journey 2 with `gh`: `gh pr create`, a review, a required check, `gh pr merge`, then `gh pr view` and `gh pr list --state merged`.
    - Journey 4: remove the member, revoke the PAT, and check that the next HTTPS push answers 401. SSH is F309's line and does not run here.
    - One Actions job: a one-step `workflow_dispatch` run that ends `success`.
12. **`revoke` and `teardown`.**
    - Delete the deploy token; it answers 401.
    - Tear down in the runbook's order (`deploy/install/README.md`, Teardown): queue consumers, scripts, container applications, the export bucket emptied, `terraform destroy`, then the vault account's lock rules, bucket and script, and the `graft-m7h-` store secrets.
    - Read back that nothing named `graft-m7h` is left in any of the three accounts, and that the zone has no `http_ratelimit` entrypoint.

## Cost

| Part | Figure | Source |
| --- | --- | --- |
| Install through the seal, with the precreate | $1.2 to $1.7 | the smoke's $1.21 (`m7-wp1-smoke.md`); F306's $1.48 precreate |
| One release roll | about $0.05 | graft-m6a's two rolls cost $0.07 |
| Journeys and the job | $0.2 to $0.5 | shard containers for the pushes and the merge; one BM-4-sized job is $0.14 to $0.34 |
| Idle Durable Objects, about 4 hours | $0.5 to $1 | [guess] |
| **Row** | **$3 to $4** | stop at $8 |

The work takes about 4 to 5 hours: about 45 minutes of precreate, about an hour for the roll, and the rest in journeys
and teardown.

## Stops

- Spend on the `graft-m7h` prefix is read with `tests/fanout/acctcost.py` before each phase and every 5 minutes in the
  roll loop. At $8 the row stops, `graft-ops`' cron goes off, and teardown starts. The account's day stays under the
  $40 install limit.
- A roll step held 30 minutes stops the row for analysis, as in `bm6.sh roll`.
- A journey that answers 5xx is recorded once and not retried in a loop. The row stops if a step needs code changes.
- Every phase runs at most once without a reason written in its log.

## Decisions for the lead

1. **Where the Actions job runs.** Recommended: an unmodified `actions/runner` in the orb, registered through the
   repository's admin route, as BF-54's were. It costs $0 in Cloudflare and exercises the install's Actions path. A
   hosted runner in the runner account would need a second `graft-runners` deploy beside graft-m4a's, sharing its one
   Secrets Store and App key, and the hosted-runners App registered on the new install. That is more steps and
   cost than one job warrants, and I have not checked that `runners init` accepts a second script there.
2. **The pre-seal format list.** The edge's variable lists the journeys' formats, as every test install's does (F124),
   and only 20.2 goes through `FormatsEnable`. The alternative enables each of about 75 formats through its own
   `FormatsEnable` after the seal, which is closer to a customer's first day but is 75 signed entries.
3. **Test-faults bundles.** Seeding needs `/_bed/identity` (R14), so the bundles are test-faults builds, as BM-6's
   were. The seal and `graft-ops` treat them like any other signed release.
