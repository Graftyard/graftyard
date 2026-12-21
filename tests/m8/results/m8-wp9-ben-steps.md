# M8-WP9 step 0: what Ben creates

**Ben creates two things before step 1, in about half an hour. No secret goes into the Amp thread as text.** Each item below says where to click and what to send back. A credential goes in
as an Amp secret through the masked dialog the thread opens, and a key never leaves Ben's machine: he sends back only
public keys and signed files.

This is `tests/m8/results/m8-wp9-plan.md`'s step 0, item by item. Steps 1 to 8 wait for it and for the plan's
approval. `graft-prod` runs with no lifeboat (`FRAME.md`, "Operator decision, 2026-12-21, scale run shape F; production with no lifeboats"), so Ben creates no validation
account, DNS token or hosts. The thread holds only the account and vault tokens it already has (`CLOUDFLARE_API_TOKEN`,
`CLOUDFLARE_VAULT_API_TOKEN`).

| # | Item | Where | Sent back | How |
| --- | --- | --- | --- | --- |
| 1 | Pager destination and heartbeat | PagerDuty, Slack or a webhook outside the test account; a heartbeat monitor | `dest.json` | Amp secret `GRAFT_PROD_PAGER_DEST` |
| 2 | Key ceremony | Ben's own machine, offline | `customer.pub`, `release.pub` | Pasted as text; they are public |

## 1. The pager destination and its heartbeat

`graft-ops` sends each page to one destination and calls a heartbeat URL after every run that read and sent
everything. Your monitor alerts when the heartbeat goes silent. Both must be **outside the "Graftyard" account**: a
`workers.dev` URL in the install's own account answers `graft-ops` with 404 (F394).

Pick one destination:

- **PagerDuty** (recommended if you already use it): go to **Services**, **New Service**, name it `graftyard-prod`, and
  under **Integrations** add **Events API V2**. Copy its **Integration Key**, which is the `routing_key`.
- **Slack**: at <https://api.slack.com/apps>, select **Create New App**, then **From scratch**. Turn on **Incoming
  Webhooks**, select **Add New Webhook to Workspace**, and pick the on-call channel. Copy the webhook URL.
- **Any HTTPS webhook** you run outside Cloudflare: it receives each page as JSON.

And a heartbeat monitor, for example Healthchecks.io (free): **Add Check**, name it `graftyard-prod pager`, set
**Period** to 5 minutes and **Grace** to 10 minutes, and add your phone or email under **Integrations**. Copy its ping
URL, `https://hc-ping.com/<uuid>`. Any monitor that alerts on a missed HTTPS `GET` works the same way.

Write `dest.json` on your machine, in one of these shapes:

```json
{"kind": "pagerduty", "routing_key": "<integration key>", "heartbeat": "https://hc-ping.com/<uuid>"}
{"kind": "slack", "url": "https://hooks.slack.com/services/...", "heartbeat": "https://hc-ping.com/<uuid>"}
{"kind": "webhook", "url": "https://...", "heartbeat": "https://hc-ping.com/<uuid>"}
```

**Send back:** say "pager ready" in the thread. The thread opens a masked dialog for the Amp secret
`GRAFT_PROD_PAGER_DEST`; paste the whole JSON there. In step 2, `graftyard alerts init --dest @<file> --store <store>`
sends one test page and one heartbeat, then writes it to the account's Secrets Store as `PAGER_DEST`. Expect that test
page and acknowledge it.

## 2. The key ceremony

The install's trust anchor is Ben's **customer key**. Self-hosted mode also signs releases with a **release key**
Ben holds. Both are Ed25519. Both private halves stay on Ben's machine; the thread never sees them.

On a machine Ben trusts, ideally offline, with OpenSSL 3 and the CLI built from the release commit
(`cargo build --release -p graftyard`, which needs no network once built):

```bash copy Copy Key Ceremony
umask 077
mkdir -p ~/graftyard-prod-keys && cd ~/graftyard-prod-keys
openssl genpkey -algorithm ed25519 -out customer.key
openssl pkey -in customer.key -pubout -out customer.pub
openssl genpkey -algorithm ed25519 -out release.key
openssl pkey -in release.key -pubout -out release.pub
chmod 400 customer.key release.key
cat customer.pub release.pub
```

Keep two copies of `customer.key` and `release.key` offline, for example on two encrypted USB drives in two places.
Losing `customer.key` loses the install: no new genesis, restore or `Keys` rotation can be signed without it.

**Send back:** paste the output of `cat customer.pub release.pub` into the thread. Public keys are not secrets.

### What Ben signs later, and how

The thread prepares each file unsigned and attaches it to the thread or uploads it as a thread file. Ben downloads it
into `~/graftyard-prod-keys`, signs with the matching command, and uploads only the signed file. Each command prints
what it signs, so read the output before you send the file back.

| When | File | Command on Ben's machine | Send back |
| --- | --- | --- | --- |
| Step 2, after `init` | `genesis.unsigned` | `graftyard sign genesis.unsigned --out genesis.signed --key customer.key` (it prints the install, the keys and the sites; check the customer and release keys are the two above) | `genesis.signed` |
| Step 1 and every later release | `r0/` without `release.sig` | `openssl pkeyutl -sign -rawin -inkey release.key -in r0/release.json -out r0/release.sig` | `r0/release.sig` |
| Steps 2 and 7: each import file (`mint-key.request.json`, `name-install.json`, `claim.json`, `account.json`, `bootstrap.request.json`, `place.json`) | the file | `graftyard import send <file> --key customer.key --edge https://graft-prod-edge.<subdomain>.workers.dev --config install.toml` from Ben's machine, with the `install.toml` the thread sends | `<file>.sent.json` (answers only; an `account.json` run also writes `admin.pat`, which goes back through the masked dialog as `GRAFT_PROD_ADMIN_PAT`) |
| Step 2: R0 record, vault, formats | `install --release`, `vault init`, `release enable-formats` | Run by Ben from his machine with the thread's command lines, because each signs and sends in one step | the command's output |
| Step 5: the roll | each intent | `graftyard release roll <R1> --entries entries.json --key customer.key --out intent.signed` | `intent.signed` |
| Step 7: the drill | restore genesis, manifest | `graftyard sign`, then `graftyard restore apply --key customer.key` as the thread gives it | the signed genesis and the apply's output |

Four of these are not sign-and-return: `import send`, `install --release`, `vault init` and `release enable-formats`
sign and send in one command, so Ben runs them himself, from his machine, against the install's `workers.dev` URL
(an import file is refused 24 hours after it is signed, `IMPORT_FRESH_MS`). The thread writes each command line in
full, with every path, so a run is copy-paste. `vault init` and `install --release` also read the account API, so they
need `CLOUDFLARE_VAULT_API_TOKEN` or `CLOUDFLARE_API_TOKEN` on Ben's machine for that run; Ben can make a short-lived
token for it or let the thread hold the customer key for those minutes. **That choice is Ben's**, and the plan's
recommendation (keys offline) means about ten short sessions across the four days.

## What the thread does with these

- Item 1: step 2's `alerts init`, then `graft-ops`' executor file with `pages`, `pager_dest`, `traffic` and
  `vault_status`.
- Item 2: `graftyard init --customer-key customer.pub` in step 2, and `genesis --release-key release.pub`.
