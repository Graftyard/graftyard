# M8-WP9 step 0: what Ben creates

**Ben creates five things before step 1, in about an hour, plus a domain fee of about $10 to $15 a year. No secret
goes into the Amp thread as text.** Each item below says where to click and what to send back. A credential goes in
as an Amp secret through the masked dialog the thread opens, and a key never leaves Ben's machine: he sends back only
public keys and signed files.

This is `tests/m8/results/m8-wp9-plan.md`'s step 0, item by item. Steps 1 to 8 wait for it and for the plan's
approval. The thread holds only the account and vault tokens it already has (`CLOUDFLARE_API_TOKEN`,
`CLOUDFLARE_VAULT_API_TOKEN`).

| # | Item | Where | Sent back | How |
| --- | --- | --- | --- | --- |
| 1 | Validation account and domain | Cloudflare dashboard, a new account | Account name, domain, zone id | Plain text in the thread |
| 2 | DNS token for that zone only | The same account, My Profile, API Tokens | The token | Amp secret `GRAFT_PROD_LIFEBOAT_DNS_TOKEN` |
| 3 | Pager destination and heartbeat | PagerDuty, Slack or a webhook outside the test account; a heartbeat monitor | `dest.json` | Amp secret `GRAFT_PROD_PAGER_DEST` |
| 4 | Two lifeboat hosts | Any provider outside Cloudflare | Host names and SSH access | Plain text; the SSH key through the masked dialog |
| 5 | Key ceremony | Ben's own machine, offline | `customer.pub`, `release.pub` | Pasted as text; they are public |

## 1. The validation account and its domain

The lifeboat proves its certificate through ACME DNS-01: `git.graftyard.dev`'s zone delegates
`_acme-challenge.<lifeboat host>` by CNAME to a record in this zone. This zone sits in its own account, so the
lifeboat's DNS token can never touch the production zone (R50; `lifeboat/src/acme.rs`).

1. Sign in at <https://dash.cloudflare.com>. In the account list, select **Create Account**. Name it
   `graftyard-validation` and select **Create Account**. Cloudflare creates it on the Free plan. The user must be at
   least 7 days old and a Super Administrator on an existing account, which Ben is.
2. Switch to the new account. Go to **Domains**, then **Register domains**, search for a short unused name such as
   `gyacme.dev` or `graftyard-acme.com`, and select **Purchase**. Choose 1 year and keep **Auto-renew** on, fill in the
   contact details, and select **Complete purchase**. A `.dev` or `.com` name costs about $10 to $15 a year. Verify the
   registrant email when Cloudflare sends it, or ICANN parks the domain within 15 days.
3. Cloudflare Registrar adds the zone to the same account on the Free plan. Open it from **Domains**. On its
   **Overview** page, the **API** box on the right shows the **Zone ID**. Copy it.
4. Leave the zone empty. It needs no records: the lifeboat writes each `_acme-challenge` TXT record and deletes it
   after the order.

**Send back** in the thread: the account name, the domain, and the zone id. None of these is a secret.

## 2. The DNS token, for that zone only

1. Still signed in, go to **My Profile** (the profile icon, top right), then **API Tokens**, then **Create Token**. If
   the dashboard shows the new **Settings** view, the path is **User settings**, **API credentials**, **API tokens**.
2. Next to the **Edit zone DNS** template, select **Use template**.
3. Name the token `graft-prod-lifeboat-dns`.
4. Under **Permissions**, keep exactly one row: **Zone**, **DNS**, **Edit**.
5. Under **Zone Resources**, select **Include**, **Specific zone**, and the new domain. Do not choose **All zones**:
   with that, the token could edit `graftyard.dev`.
6. Leave client IP filtering empty, because the lifeboat hosts' addresses are not known yet. Set **TTL** to no end
   date, since the lifeboat renews every 60 days.
7. Select **Continue to summary**, check that the summary says "*domain* - DNS:Edit" and nothing else, and select
   **Create Token**.
8. Cloudflare shows the token once. **Do not paste it into the thread.** Tell the thread "token ready". The thread
   then opens a masked dialog that stores it as the Amp secret `GRAFT_PROD_LIFEBOAT_DNS_TOKEN`; paste it there.

The thread checks the token with `GET /user/tokens/verify`, then with one Let's Encrypt staging order (step 6 of the
plan). It never prints the token.

## 3. The pager destination and its heartbeat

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

## 4. Two lifeboat hosts

A lifeboat is a read-only copy of the install that keeps clones and fetches working while Cloudflare is down. Two
hosts outside Cloudflare, in two regions, any provider (Hetzner, OVH, DigitalOcean, a home server):

| Need | Minimum | Why |
| --- | --- | --- |
| OS and CPU | Linux, x86_64 | The bundle ships Linux x86_64 builds of workerd, `graft-blob` and `graft-git` |
| CPU and memory | 2 vCPU and 4 GB [guess: production is idle at first; raise it with the repositories] | workerd and `graft-git` |
| Disk | 40 GB SSD that honors cache flushes (no write-back cache that lies to `fsync`) | `docs/admin-guide.md`, "The lifeboat"; `start.sh` refuses less than 3× the repository bytes free for git |
| Open files | A hard limit of at least 65,536 (`LimitNOFILE=65536` under systemd) | `start.sh` refuses to start under it |
| Network | A public IPv4 address, inbound TCP 443 open, outbound HTTPS | Developers clone from it, and it pulls the export bucket |
| DNS name | One per host, such as `lifeboat-1.graftyard.dev` and `lifeboat-2.graftyard.dev`, as A records in `graftyard.dev`'s zone, **DNS only** (grey cloud) | A lifeboat must answer while Cloudflare's proxy does not |
| Access | An SSH login for the thread's operator, with `sudo` | `lifeboat init`, `bundle`, and the systemd unit |

At this size a host costs about $5 to $10 a month [guess].

The thread creates both A records and the two `_acme-challenge` CNAMEs in `graftyard.dev` in step 6, under the account
token it holds. Ben creates nothing in the production zone.

**Send back:** each host's public name and IP in the thread. For SSH, say "hosts ready". The thread opens a masked
dialog for an Amp secret `GRAFT_PROD_LIFEBOAT_SSH_KEY` holding a private key whose public half Ben adds to
`~/.ssh/authorized_keys` on both hosts; or Ben gives the thread's public key access, which needs no secret at all.

## 5. The key ceremony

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

- Item 1 and 2: step 6, one Let's Encrypt staging order through `acme::order`, then the real certificate (R50).
- Item 3: step 2's `alerts init`, then `graft-ops`' executor file with `pages`, `pager_dest`, `traffic` and
  `vault_status`.
- Item 4: step 6's `lifeboat init`, `bundle` and `start.sh`, and one enrolled clone.
- Item 5: `graftyard init --customer-key customer.pub` in step 2, and `genesis --release-key release.pub`.
