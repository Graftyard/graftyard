# M8-WP9 steps 1 and 2: every command Ben runs

**Ben runs eleven commands on his own machine, in the order below, each copy-paste.** Every one either signs a file
the thread sent or signs and sends in one step, so the customer and release keys never leave his machine
(`tests/m8/results/m8-wp9-ben-steps.md`, "What Ben signs later, and how"). The thread runs everything else in
`deploy/install/README.md`'s steps 0 to 10, and posts each file below to the thread before the command that reads it.

## R0's build

R0 is built from main at `f1959d6dbce123a8bd3c68e4cab1bdac1bb04ee4`, the commit that approved WP9, with the product's
own flags: no `test-faults`, `worker-build --release` for site, edge, front, ops and vault, and Workflows'
`entry.mjs` and `move.mjs`. The first build's SHA-256s, before any deploy:

| Module | SHA-256 |
| --- | --- |
| `site/index_bg.wasm` | `2a8f076fe19c8ae1b91ce3c831380191d25a4539281c73ac776a921bc24989e2` |
| `edge/index_bg.wasm` | `c890a4a6b577839f61d502dd8504009a976a2bad840f678a323b5e7de821ef44` |
| `front/index_bg.wasm` | `2b145ede4105d9917a9ae49a9d73ca9526d0b24d27156a7552046cd4e35833c0` |
| `ops/index_bg.wasm` | `80fa70da26cde792b11ecf4d0794421d2fa75b21bb102ecc8825f5c8d804084b` |
| `vault/index_bg.wasm` | `2d29942dc64cfa80aca429e21b83cb2722ccfbb2deaddd44f72d9d89e38e2094` |
| `workflows/entry.mjs` | `215bfa7fb7b551fa398610ceec84208a1bcdec9e3ef19dbb5a69386f8b2a9eaa` |
| `formats.txt` | `1f8fafb7ccf6f3343a6e4ad9495283a7bd3749b1e8219bc5b77de65f654bec4a` |

`install --release` compares each deployed module byte for byte, and every deploy tool builds again, so the folder
Ben signs is copied from the deploy tools' own outputs after step 2's deploys (README step 8), not from this build. A
module whose SHA-256 differs from the table is a deploy that built from other source; the thread stops and says so.

The thread runs `release build` with a throwaway key, because only `release.json` is signed and it names no key. Ben
then replaces `release.sig` with his own signature (command 2).

## Before the first command

Ben's CLI is built from the same commit: `git checkout f1959d6db && cargo build --release -p graftyard`, then
`graftyard` below is `target/release/graftyard`. Every command runs in `~/graftyard-prod-keys`, which holds
`customer.key`, `release.key`, and each file the thread posts. The thread posts `install.toml` first; every command
reads it.

```bash copy Copy Setup
cd ~/graftyard-prod-keys
EDGE=https://graft-prod-edge.graftyard-m0-be2a.workers.dev
```

Until step 4's host cutover nothing answers on `git.graftyard.dev`, so every `--edge` is the edge script's
`workers.dev` URL.

## The commands, in order

| # | Thread posts first | Ben runs | Ben sends back |
| --- | --- | --- | --- |
| 1 | `genesis.unsigned` | `graftyard sign genesis.unsigned --out genesis.signed --key customer.key` | `genesis.signed` |
| 2 | `r0.tar` (unpack with `tar xf r0.tar`) | `openssl pkeyutl -sign -rawin -inkey release.key -in r0/release.json -out r0/release.sig` | `r0/release.sig` |
| 3 | `mint-key.request.json` | `graftyard import send mint-key.request.json --key customer.key --edge "$EDGE"` | `mint-key.request.sent.json` |
| 4 | `name-install.json` | `graftyard import send name-install.json --key customer.key --edge "$EDGE"` | `name-install.sent.json` |
| 5 | `placement-default.request.json` | `graftyard import send placement-default.request.json --key customer.key --edge "$EDGE"` | `placement-default.request.sent.json` |
| 6 | `claim.json` | `graftyard import send claim.json --key customer.key --edge "$EDGE"` | `claim.sent.json` |
| 7 | `account.json` (made from 6's id) | `graftyard import send account.json --key customer.key --edge "$EDGE"` | `account.sent.json`; `admin.pat` through the masked dialog |
| 8 | `bootstrap.request.json` | `graftyard import send bootstrap.request.json --key customer.key --edge "$EDGE"` | `bootstrap.request.sent.json` |
| 9 | `executor.json`, `r0/` re-copied if a deploy ran since 2 | see below | the output |
| 10 | — | see below | the output |
| 11 | — | see below | the output |

Commands 1 and 2 sign only. Commands 3 to 8 sign and send in one step and are refused 24 hours after signing
(`IMPORT_FRESH_MS`), so each runs the day the thread posts its file. Command 7's `account.json` carries `--site-admin`
and `--token-out admin.pat`, so the send also writes `admin.pat` on Ben's machine (mode 0600).

### 9. The vault

`vault init` deploys the vault Worker in the vault account from R0's `vault/` modules and writes its export token.
It reads `CLOUDFLARE_VAULT_API_TOKEN` and the vault account from Ben's shell. `vault-status.token` is the token
`graft-ops` reads the vault's `/status` with; Ben draws it here and gives the thread the same text through the masked
dialog, so it reaches the store as `graft-prod-vault-status-token`.

```bash copy Copy Vault Init
umask 077; openssl rand -hex 32 >vault-status.token
graftyard vault init --account "$CLOUDFLARE_VAULT_ACCOUNT_ID" --key customer.key --release r0 \
  --release-key release.pub --bucket graft-prod-vault --script graft-prod-vault --region enam \
  --edge "$EDGE" --status-token-file vault-status.token
```

It prints the vault's status URL. The thread puts it in `executor.json`'s `vault_status` and deploys `graft-ops`
again; when that deploy's `ops/` modules differ from R0's, the thread posts a new `r0.tar` and command 2 runs again.

### 10. R0 recorded

`install --release` reads every script's deployed modules back under `CLOUDFLARE_API_TOKEN` and the install
account, refuses unless each is R0's byte for byte, then records R0 and every site's `SiteRelease`.

```bash copy Copy Install Release
graftyard install --genesis genesis.signed --edge "$EDGE" --release r0 --executor executor.json --key customer.key
```

The thread then runs `graftyard seal --executor executor.json` (it signs nothing).

### 11. Formats

```bash copy Copy Enable Formats
graftyard vault token --key customer.key --holder operator --days 1 --out operator.token
graftyard release enable-formats --formats r0/formats.txt --token-file operator.token \
  --release-key release.key --key customer.key --edge "$EDGE"
```

It is rerun-safe and skips what is on. A write that needs a format just enabled can answer 503 for about 20 seconds.

Commands 9 and 10 need the account API on Ben's machine for that run: a short-lived token for each account, made in
the dashboard and deleted after, or the thread holds the customer key for those minutes. **That choice is Ben's**
(`m8-wp9-ben-steps.md`).

## Masked-dialog secrets

The thread opens one masked dialog per name, and never prints a value.

| Amp secret | From | Ends up |
| --- | --- | --- |
| `GRAFT_PROD_LIFEBOAT_DNS_TOKEN` | Step 0, item 2 | The lifeboats' `dns.json` (step 6) |
| `GRAFT_PROD_PAGER_DEST` | Step 0, item 3 | `graftyard alerts init --dest @<file> --store <store>`, which writes the store's `PAGER_DEST` |
| `GRAFT_PROD_LIFEBOAT_SSH_KEY` | Step 0, item 4, unless Ben adds the thread's public key instead | SSH to the lifeboat hosts |
| `GRAFT_PROD_VAULT_STATUS_TOKEN` | Command 9's `vault-status.token` | Store secret `graft-prod-vault-status-token` |
| `GRAFT_PROD_ADMIN_PAT` | Command 7's `admin.pat` | Step 2's smoke push, clone and PR |

The thread draws and stores the rest itself, each in the account's one Secrets Store from a 0600 file on stdin:
`graft-prod-run-service-key`, `graft-prod-deploy-token`, `graft-prod-read-token`, `graft-prod-wrap-key-a` and
`graft-prod-mint-key`. `genesis` writes `graftyard-<install>-drain-0` and `graftyard-<install>-executor-0`.

## Names

| Resource | Name |
| --- | --- |
| Sites | `graft-prod-site-a` (enam), `graft-prod-site-b` (weur), `graft-prod-site-c` (apac); spares `graft-prod-spare-<region>` |
| Edge, front, ops, Workflows | `graft-prod-edge`, `graft-prod-front`, `graft-prod-ops`, `graft-prod-workflows` |
| Vault | bucket and script `graft-prod-vault`, in the vault account |
| Images | `graft-prod-gitshard`, `graft-prod-sshfront` |
| Analytics Engine datasets | `graft_prod_pages`, `graft_prod_traffic` |
