//! `graftyard`, the operator CLI (`design/DESIGN.md`, "Usage (caller's view)", the operator block; "Install
//! operations"). Milestone 1 builds `init`, `sites add`, `sites add-spare`, `placement set`, `genesis`, `sign`, and
//! `install --genesis`; Milestone 3 `admin bootstrap` and `mint-key rotate | step`; AM2 `apps init`; AM3 `agents init`;
//! AM3-WP6 `agents rotate` and `agents template`; M8-WP12 `apps rotate`. The deploy token comes from `CLOUDFLARE_API_TOKEN`.

mod access;
mod admin;
mod agents;
mod alerts;
mod apps;
mod cf;
mod config;
mod evaluation;
mod genesis;
mod import;
mod leave;
mod lifeboat;
mod oidc;
mod orphans;
mod placement;
mod register;
mod release;
mod restore;
mod ruleset;
mod runners;
mod sites;
mod ssh;
mod vault;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use graftyard_types::{Jurisdiction, Region};

use crate::config::{InstallMode, InstallToml, Mode, Res, Side, check_side_account, mint_install, read_public_key};

#[derive(Parser)]
#[command(name = "graftyard", about = "Graftyard operator CLI")]
struct Cli {
    /// The install file every command reads and `init` writes.
    #[arg(long, global = true, default_value = "install.toml")]
    config: PathBuf,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Mints the install id and writes install.toml. Creates nothing in Cloudflare.
    Init {
        #[arg(long)]
        account: String,
        #[arg(long)]
        zone: String,
        /// The customer's Ed25519 public key: 64 hex characters or a PEM PUBLIC KEY.
        #[arg(long)]
        customer_key: PathBuf,
        /// The signed evaluation flag: lets `Solo` placements through, with no region-loss guarantee and no SLO.
        #[arg(long)]
        evaluation: bool,
        /// A customer install: `byoc` (the genesis names the vendor's intent key) or `self-hosted` (it names none).
        /// Without it, a test install.
        #[arg(long, requires = "vault_account")]
        mode: Option<String>,
        /// The vault account, separate from the install's (required with --mode).
        #[arg(long, requires = "mode")]
        vault_account: Option<String>,
        /// The runner account for hosted runners, separate from both (with --mode; leave it out for customer runners).
        #[arg(long, requires = "mode")]
        runner_account: Option<String>,
    },
    /// Records that Wrangler has created every script of a mode install and the edge carries its committed genesis.
    /// From then the deploy tools refuse the install, and only `graft-ops` creates versions.
    Seal {
        /// `graft-ops`' executor file (`workers/ops/deploy.mjs --executor`), whose `scripts` name every script.
        #[arg(long)]
        executor: PathBuf,
        /// Seal an install that will never run Actions. Without it, seal also refuses unless every site carries
        /// `RUN_SERVICE_KEY` and the edge `RUN_SERVICE_PUBLIC`, since no intent adds a binding after the seal (F337).
        /// The host check runs either way.
        #[arg(long)]
        no_actions: bool,
    },
    Sites {
        #[command(subcommand)]
        cmd: SitesCmd,
    },
    Placement {
        #[command(subcommand)]
        cmd: PlacementCmd,
    },
    /// Builds the unsigned genesis and makes the drain and executor keys.
    Genesis {
        #[arg(long)]
        out: PathBuf,
        /// The vendor's release-signing public key.
        #[arg(long)]
        release_key: PathBuf,
        /// The vendor intent public key; leave it out for self-hosted (`vendor: None`).
        #[arg(long)]
        vendor_key: Option<PathBuf>,
        /// Sites for the system chains, by letter, id, or script (default: the first three active sites).
        #[arg(long, value_delimiter = ',')]
        sites: Option<Vec<String>>,
        /// Do not write the drain and executor private keys anywhere (tests only: the keys are then lost).
        #[arg(long)]
        offline_keys: bool,
        /// A restore genesis: the source the restored chains come from, `vault:<account>` or `lifeboat:<host>`. The
        /// install is the new one `init` minted, never the source's (`decisions/DECISIONS.md`, "restore-new-install").
        #[arg(long, requires = "cutoff")]
        restore_from: Option<String>,
        /// The restore's cutoff: ms since the epoch, or an RFC 3339 UTC time such as 2026-12-03T09:00:00Z.
        #[arg(long, requires = "restore_from")]
        cutoff: Option<String>,
    },
    /// A network's packs against its chains' logs (`cli/src/orphans.rs`, F329).
    Packs {
        #[command(subcommand)]
        cmd: PacksCmd,
    },
    /// A whole-install restore from the vault (`cli/src/restore.rs`).
    Restore {
        #[command(subcommand)]
        cmd: RestoreCmd,
    },
    /// Imports from another forge (M7-WP6).
    Import {
        #[command(subcommand)]
        cmd: ImportCmd,
    },
    /// Signs a genesis or any other `Release` entry offline. Needs no network and no install.toml.
    Sign {
        input: PathBuf,
        #[arg(long)]
        out: PathBuf,
        /// The signer's Ed25519 private key: a 64-hex-character seed or a PEM PRIVATE KEY.
        #[arg(long)]
        key: PathBuf,
        /// Rebind the entry to this digest first (the `prev` a 409 named), dropping its earlier signatures.
        #[arg(long)]
        prev: Option<String>,
    },
    Admin {
        #[command(subcommand)]
        cmd: AdminCmd,
    },
    /// The install's first-party Apps, `Graftyard MCP` and `graftyard-insights` (`cli/src/apps.rs`).
    Apps {
        #[command(subcommand)]
        cmd: AppsCmd,
    },
    /// The agents account's first-party Apps, `graftyard-agent` and `graftyard-workspace` (`cli/src/agents.rs`).
    Agents {
        #[command(subcommand)]
        cmd: AgentsCmd,
    },
    /// The installation-token signing key in `MintWrapKey`.
    MintKey {
        #[command(subcommand)]
        cmd: MintKeyCmd,
    },
    /// Builds, posts, and reads `Release` entries.
    Release {
        #[command(subcommand)]
        cmd: ReleaseCmd,
    },
    /// Signs the customer's `LeaveEvaluation`, which moves a `Solo` install to the sites `sites add` created
    /// (`cli/src/leave.rs`), and posts it.
    LeaveEvaluation {
        /// The group's entries: a member's `/view` answers from position 0.
        #[arg(long)]
        entries: PathBuf,
        /// The customer's private key; the vendor key is refused.
        #[arg(long)]
        key: PathBuf,
        /// The system chains' sites, by letter, id, or script (default: the first three active sites).
        #[arg(long, value_delimiter = ',')]
        sites: Option<Vec<String>>,
        #[arg(long, default_value_t = 86_400)]
        ttl_s: u64,
        /// Write the signed intent here instead of posting it.
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long)]
        edge: Option<String>,
    },
    /// `graft-runners` in the runner account, with `CLOUDFLARE_RUNNER_API_TOKEN` (`cli/src/runners.rs`).
    Runners {
        #[command(subcommand)]
        cmd: RunnersCmd,
    },
    /// The Actions OIDC issuer as relying parties reach it (`cli/src/oidc.rs`).
    Oidc {
        #[command(subcommand)]
        cmd: OidcCmd,
    },
    /// Native git over SSH (`cli/src/ssh.rs`).
    Ssh {
        #[command(subcommand)]
        cmd: SshCmd,
    },
    /// The vault Worker and export tokens for the lifeboat feed (`cli/src/vault.rs`).
    Vault {
        #[command(subcommand)]
        cmd: VaultCmd,
    },
    /// An evaluation install on workerd on the customer's own host (`cli/src/evaluation.rs`).
    Evaluation {
        #[command(subcommand)]
        cmd: EvaluationCmd,
    },
    /// The lifeboat: a read-only copy of the install off Cloudflare (`cli/src/lifeboat.rs`).
    Lifeboat {
        #[command(subcommand)]
        cmd: LifeboatCmd,
    },
    /// The install's paging destination, which `graft-ops`'s pager sends every `PAGE` to (`cli/src/alerts.rs`).
    Alerts {
        #[command(subcommand)]
        cmd: AlertsCmd,
    },
    /// SLO history in Basin SQL, from the edge's `SLO_STREAM` table (`cli/src/alerts.rs`).
    Slo {
        #[command(subcommand)]
        cmd: SloCmd,
    },
    /// Sends the signed genesis to the edge, which writes it to the empty Release group.
    Install {
        #[arg(long)]
        genesis: PathBuf,
        /// The edge's base URL (default: https://<zone>).
        #[arg(long)]
        edge: Option<String>,
        /// R0's release folder: the one the deploy tools deployed. Install reads every script's deployed modules back
        /// under CLOUDFLARE_API_TOKEN, refuses unless each is the folder's byte for byte, and records R0's
        /// `ReleaseUploaded` and each site's `SiteRelease` under the customer key (`--key`).
        #[arg(long, requires_all = ["executor", "key"])]
        release: Option<PathBuf>,
        /// `graft-ops`' executor file, whose `scripts` names the edge, front, ops and workflows scripts.
        #[arg(long)]
        executor: Option<PathBuf>,
        /// The customer private key, which signed the genesis.
        #[arg(long)]
        key: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum PacksCmd {
    /// Lists each network's unmarked packs that no committed entry of its chains names and that are past
    /// LOOKUP_SETTLED, with counts and bytes per bucket. Reads each chain's whole log through the export entries route
    /// and lists every site bucket through the Cloudflare API (CLOUDFLARE_API_TOKEN). Refuses a network whose logs it
    /// cannot read whole. Writes nothing unless --delete, which deletes them over R2's S3 API (SITE_S3_URL,
    /// SITE_S3_KEY_ID, SITE_S3_SECRET).
    Orphans {
        /// Network ids, such as 131394.
        #[arg(required = true)]
        networks: Vec<i64>,
        /// The install's edge, such as https://git.example.com.
        #[arg(long)]
        edge: String,
        /// A file holding an install-scoped export token (`graftyard vault token --scope install`).
        #[arg(long)]
        token: PathBuf,
        /// Delete what the plan names. Without it, a dry run.
        #[arg(long)]
        delete: bool,
        #[arg(long, default_value = "orphans.json")]
        out: PathBuf,
        /// An earlier report (--out) of these networks, such as the dry run's: a network whose plan now would delete
        /// more in any bucket, or sees fewer marked packs, stops the command before it deletes anything there.
        #[arg(long)]
        expect: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum RestoreCmd {
    /// Reads the vault bucket and writes each chain's index at the cutoff, its rows' start, the packs they need, and
    /// the chains that cannot reach the cutoff. Reads with VAULT_S3_URL, VAULT_S3_KEY_ID and VAULT_S3_SECRET, a read
    /// token for the vault bucket, or from a local copy of the bucket (--dir).
    Plan {
        /// The cutoff: ms since the epoch, or an RFC 3339 UTC time such as 2026-12-03T09:00:00Z.
        #[arg(long)]
        cutoff: String,
        #[arg(long, default_value = "graft-vault")]
        bucket: String,
        /// A local copy of the vault bucket instead of R2.
        #[arg(long)]
        dir: Option<PathBuf>,
        #[arg(long, default_value = "restore-plan.json")]
        out: PathBuf,
    },
    /// Restores every chain the vault holds to the cutoff the committed restore genesis names: signs the restore
    /// manifest with the customer key and posts each chain's rows to the edge, which feeds them to the chain's new
    /// members and elects. Rerun after a failure; a restored chain answers again from what it holds.
    Apply {
        /// The signed restore genesis the install committed.
        #[arg(long)]
        genesis: PathBuf,
        /// The customer's Ed25519 private key: a 64-hex-character seed or a PEM PRIVATE KEY.
        #[arg(long)]
        key: PathBuf,
        #[arg(long, default_value = "graft-vault")]
        bucket: String,
        /// A local copy of the vault bucket instead of R2.
        #[arg(long)]
        dir: Option<PathBuf>,
        /// The edge's base URL (default: https://<zone>).
        #[arg(long)]
        edge: Option<String>,
        #[arg(long, default_value = "restore-apply.json")]
        out: PathBuf,
        /// Leave the `Tokens` and `Names` shards the source lacked uncreated (beds and drills); a later run without
        /// it creates them.
        #[arg(long)]
        no_tokens: bool,
        /// Where the new installation-token signing key's `MintWrapKey` text goes (mode 0600), or is read from on a
        /// rerun: step 4 rotates the key whenever `tokens:0` is restored.
        #[arg(long)]
        mint_key: Option<PathBuf>,
        /// Leave every restored chain's writes closed once it reached its index (beds and drills); a later run without
        /// it signs the open statement and opens them.
        #[arg(long)]
        no_open: bool,
        /// The most row bytes in one call to the edge; a chain with more is posted in pages.
        #[arg(long, default_value_t = restore::PAGE_BYTES)]
        page_bytes: usize,
        /// Post every chain again. By default a rerun posts only the chains --out does not show at their index under the
        /// same signed manifest, and opens only the chains it does not show opened.
        #[arg(long)]
        all: bool,
    },
}

#[derive(Subcommand)]
enum ImportCmd {
    /// Maps one repository of a `ghe-migrator` archive, its users, orgs, teams and keys into request files, in stages:
    /// login claims, then the accounts and the repository's create, then (with --repo) the owner's teams and
    /// `legacy_id` rows and the repository's import steps. Creates nothing in Cloudflare.
    Ghes {
        /// The archive: the tar.gz `ghe-migrator export` writes.
        archive: PathBuf,
        /// The repository in the archive, `owner/name`.
        #[arg(long)]
        source: String,
        /// The repository's id on this install, once the accounts stage's create committed (or an empty repository
        /// created beforehand); without it the run writes the claims or the accounts stage.
        #[arg(long)]
        repo: Option<i64>,
        /// JSON `{"login": account id}` for the archive's users and orgs that already have accounts here, which the
        /// import maps to instead of creating.
        #[arg(long)]
        accounts: Option<PathBuf>,
        /// JSON `{"login": account id}` of the answers to the claims stage's login claims.
        #[arg(long)]
        claimed: Option<PathBuf>,
        /// This install's web host: an attachment link in an imported body is rewritten to its address here,
        /// `https://<host>/<owner>/<repo>/files/<sha256>/<name>`. Without it, bodies keep the source's links.
        #[arg(long)]
        host: Option<String>,
        /// Refuse the repository's import when the archive lacks a file an attachment names. Without it, each such
        /// attachment is left out and listed with the record that named it.
        #[arg(long)]
        strict: bool,
        #[arg(long, default_value = "import")]
        out: PathBuf,
    },
    /// Signs one of `import ghes`'s request files with the customer key and sends it to the edge's import route: the
    /// files and packs its steps name first, uploaded in pieces, then its requests in order. Rerun after a failure;
    /// requests already committed join, and an upload goes on from where the edge's ends.
    Send {
        /// The request file, such as import/requests.json.
        file: PathBuf,
        /// The customer's Ed25519 private key: a 64-hex-character seed or a PEM PRIVATE KEY.
        #[arg(long)]
        key: PathBuf,
        /// The edge's base URL (default: https://<zone>).
        #[arg(long)]
        edge: Option<String>,
        /// Send only the requests before this position.
        #[arg(long)]
        to: Option<usize>,
        /// Where each request's answer goes (default: beside it, `.json` replaced by `.sent.json`, as `claims.sent.json`).
        #[arg(long)]
        out: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum AlertsCmd {
    /// Sends a test page and the heartbeat to the destination, then writes it as `PAGER_DEST` in Secrets Store.
    /// The destination is JSON: `{"kind": "pagerduty", "routing_key": ...}`, `{"kind": "slack", "url": ...}` or
    /// `{"kind": "webhook", "url": ...}`, each with an optional `"heartbeat": <https URL>`.
    Init {
        /// The destination's JSON, or `@<file>`.
        #[arg(long)]
        dest: String,
        /// The Secrets Store id `graft-ops` binds its secrets from.
        #[arg(long)]
        store: String,
    },
}

#[derive(Subcommand)]
enum SloCmd {
    /// Each journey's bad minutes since a day, or `--sql`, with the Basin SQL token in `GRAFTYARD_BASIN_SQL_TOKEN`.
    Query {
        /// The R2 bucket that holds the SLO table's Basin Catalog warehouse.
        #[arg(long)]
        bucket: String,
        /// The table, `namespace.table`.
        #[arg(long, default_value = "graftyard.slo")]
        table: String,
        /// The first day counted, `YYYY-MM-DD`.
        #[arg(long)]
        since: Option<String>,
        /// A query of your own instead.
        #[arg(long)]
        sql: Option<String>,
    },
    /// Prints the bad-minutes query `query --since` sends, to run with `wrangler basin sql query` or check offline.
    Sql {
        #[arg(long, default_value = "graftyard.slo")]
        table: String,
        #[arg(long)]
        since: String,
    },
}

#[derive(Subcommand)]
enum VaultCmd {
    /// Deploys the vault Worker, its bucket and lock rules, under CLOUDFLARE_VAULT_API_TOKEN.
    Init {
        #[arg(long)]
        account: String,
        /// The customer's Ed25519 private key: a 64-hex-character seed or a PEM PRIVATE KEY.
        #[arg(long)]
        key: PathBuf,
        /// The release folder: release.json, release.sig, and the vault/ modules release.json lists.
        #[arg(long)]
        release: PathBuf,
        /// The vendor's release public key (the genesis's Keys.release): 64 hex characters or a PEM PUBLIC KEY.
        #[arg(long)]
        release_key: PathBuf,
        #[arg(long, default_value = "graft-vault")]
        bucket: String,
        /// The R2 location hint used only when the bucket is created.
        #[arg(long, default_value = "enam")]
        region: String,
        #[arg(long, default_value = "graft-vault")]
        script: String,
        /// The edge's base URL (default: https://<zone>).
        #[arg(long)]
        edge: Option<String>,
        /// The export token's life in days, at most 400.
        #[arg(long, default_value_t = 365)]
        days: u64,
        /// A file holding the token the install's graft-ops reads the vault's GET /status with (its
        /// VAULT_STATUS_TOKEN); written only as the Worker's STATUS_TOKEN secret. Without it, no status route.
        #[arg(long)]
        status_token_file: Option<PathBuf>,
    },
    /// Deploys a later release's vault Worker at 100%, keeping its bindings, under CLOUDFLARE_VAULT_API_TOKEN.
    Upgrade {
        #[arg(long)]
        account: String,
        /// The release folder: release.json, release.sig, and the vault/ modules release.json lists.
        #[arg(long)]
        release: PathBuf,
        /// The vendor's release public key (the genesis's Keys.release): 64 hex characters or a PEM PUBLIC KEY.
        #[arg(long)]
        release_key: PathBuf,
        #[arg(long, default_value = "graft-vault")]
        script: String,
    },
    /// Releases the vault's purge brake (F406), under CLOUDFLARE_VAULT_API_TOKEN: only the customer can. Each paused
    /// account purge then erases its chains 35 days after the vault's next pass.
    Purge {
        #[arg(long)]
        account: String,
        #[arg(long, default_value = "graft-vault")]
        bucket: String,
        /// Lift the brake the vault engaged after a burst of purges, once they are known to be real.
        #[arg(long)]
        release_brake: bool,
    },
    /// Signs an export token offline and writes it to --out (mode 0600). Never prints the token or the key.
    Token {
        /// The customer's Ed25519 private key: a 64-hex-character seed or a PEM PRIVATE KEY.
        #[arg(long)]
        key: PathBuf,
        /// install, owner:<id>, or repo:<id>.
        #[arg(long, default_value = "install")]
        scope: String,
        #[arg(long, default_value = "vault")]
        holder: String,
        /// The token's life in days, at most 400.
        #[arg(long, default_value_t = 365)]
        days: u64,
        #[arg(long)]
        out: PathBuf,
    },
}

#[derive(Subcommand)]
enum EvaluationCmd {
    /// Writes the workerd config and start.sh of an evaluation install on this host: site 0 alone, `Solo`, under the
    /// signed evaluation flag. Refuses any other genesis.
    Bundle {
        /// The signed genesis (`graftyard init --evaluation`, one site, `genesis`, `sign`).
        #[arg(long)]
        genesis: PathBuf,
        /// The release's site/ and edge/ builds and evaluation/ (pump.mjs, egress.mjs).
        #[arg(long)]
        builds: PathBuf,
        /// The edge's listen address.
        #[arg(long, default_value = "*:8080")]
        listen: String,
        /// The pump's loopback socket.
        #[arg(long, default_value = "127.0.0.1:8781")]
        pump: String,
        /// graft-blob's loopback address and root directory.
        #[arg(long, default_value = "127.0.0.1:8790")]
        blob: String,
        #[arg(long)]
        blob_root: PathBuf,
        /// The release's shard-server, its loopback address and its repositories.
        #[arg(long)]
        shard: PathBuf,
        #[arg(long, default_value = "127.0.0.1:8840")]
        shard_listen: String,
        #[arg(long)]
        shard_data: PathBuf,
        /// The release's pinned workerd binary.
        #[arg(long, default_value = "workerd")]
        workerd: String,
        /// The Durable Objects' directory, fresh for each workerd version.
        #[arg(long)]
        state: PathBuf,
        /// The formats the edge sends (`FORMATS_ENABLED`): the release's own list.
        #[arg(long, default_value = "32.1")]
        formats: String,
        #[arg(long)]
        out: PathBuf,
    },
}

#[derive(Subcommand)]
enum LifeboatCmd {
    /// Makes the host's own key, registers it with a `LifeboatAdd` the customer key signs, and writes the bundle's
    /// lifeboat.json (the install's trust anchor) and lifeboat.key (0600) into --dir.
    Init {
        #[arg(long)]
        host: String,
        /// The customer's Ed25519 private key: a 64-hex-character seed or a PEM PRIVATE KEY.
        #[arg(long)]
        key: PathBuf,
        #[arg(long)]
        dir: PathBuf,
        /// The edge's base URL (default: https://<zone>).
        #[arg(long)]
        edge: Option<String>,
        /// The signed genesis the install committed (install.toml's `genesis` digest).
        #[arg(long)]
        genesis: PathBuf,
    },
    /// Mints the caller's `lifeboat:read` token from the main host with their own token, and writes it for gh and git.
    Enroll {
        #[arg(long)]
        host: String,
        /// The main host's base URL.
        #[arg(long)]
        edge: String,
        /// A file holding the developer's own token; never passed on the command line.
        #[arg(long)]
        token_file: PathBuf,
        /// gh's config directory (its hosts.yml gets the lifeboat host).
        #[arg(long)]
        gh_config: PathBuf,
        /// Where the lifeboat token is written (0600), for a git credential helper.
        #[arg(long)]
        out: PathBuf,
    },
    /// Writes the bundle's workerd config (0600) from --dir's lifeboat.json, lifeboat.key, and feed.json.
    Bundle {
        #[arg(long)]
        dir: PathBuf,
        /// The release's site/, edge/, and lifeboat/ builds.
        #[arg(long)]
        builds: PathBuf,
        /// The release the decoder reports: the SHA-256 of its release.json, hex.
        #[arg(long)]
        release: String,
        #[arg(long, default_value = "*:443")]
        listen: String,
        /// The front's TLS private key and certificate chain (PEM); without them it serves plain HTTP.
        #[arg(long, requires = "tls_chain")]
        tls_key: Option<PathBuf>,
        #[arg(long)]
        tls_chain: Option<PathBuf>,
        /// graft-blob's base URL.
        #[arg(long, default_value = "http://127.0.0.1:8790")]
        blob: String,
        /// A localhost socket for the puller's /status and /pass, such as 127.0.0.1:8791.
        #[arg(long)]
        admin: Option<String>,
        /// The copy's directory, fresh for each workerd version.
        #[arg(long)]
        state: PathBuf,
        /// The release's pinned workerd binary: the bundle records its version in --state, and start.sh runs only it.
        #[arg(long, default_value = "workerd")]
        workerd: String,
        #[arg(long)]
        out: PathBuf,
        #[command(flatten)]
        git: Box<BundleGit>,
    },
    /// Writes the lifeboat's copy as a vault bucket on disk, for `restore plan --dir` and `restore apply --dir` after a
    /// Cloudflare-wide loss: every chain's rows from the puller's admin socket and every pack from graft-blob.
    Export {
        /// The bundle's admin socket (`bundle --admin`), such as 127.0.0.1:8791.
        #[arg(long)]
        admin: String,
        /// graft-blob's base URL.
        #[arg(long, default_value = "http://127.0.0.1:8790")]
        blob: String,
        #[arg(long)]
        out: PathBuf,
    },
    /// Drops a dead or retired lifeboat with a `LifeboatRemove` the customer key signs.
    Remove {
        #[arg(long)]
        host: String,
        #[arg(long)]
        key: PathBuf,
        #[arg(long)]
        edge: Option<String>,
    },
}

/// `lifeboat bundle`'s git flags: with `--git`, the bundle serves clones and fetches from graft-git.
#[derive(clap::Args)]
struct BundleGit {
    /// The release's lifeboat-git build (usr/local and shard-server): the bundle then serves clones and fetches
    /// from graft-git, which start.sh runs beside workerd.
    #[arg(long, requires_all = ["git_data", "blob_root"])]
    git: Option<PathBuf>,
    /// graft-git's repositories, fresh for each git version.
    #[arg(long)]
    git_data: Option<PathBuf>,
    /// graft-git's address: loopback only.
    #[arg(long, default_value = "127.0.0.1:8792")]
    git_listen: String,
    /// graft-blob's --root, whose packs the git directory's free-disk floor counts.
    #[arg(long)]
    blob_root: Option<PathBuf>,
}

#[derive(Subcommand)]
enum OidcCmd {
    /// Puts (or keeps) the zone's configuration rule that turns Browser Integrity Check off for the issuer's path
    /// `/_services/token/*` on the install's host only, and reads it back. Needs a token with zone Config Rules edit.
    BicRule {
        #[arg(long)]
        zone: String,
        /// The install's host, such as git.example.com.
        #[arg(long)]
        host: String,
    },
    /// Fetches the issuer's JWKS as a stock Python client (`Python-urllib`); fails on anything but 200.
    Check {
        /// The edge's base URL, such as https://git.example.com.
        #[arg(long)]
        edge: String,
    },
}

#[derive(Subcommand)]
enum SshCmd {
    /// Creates (or rewrites, or with --delete removes) the zone's Spectrum TCP app on port 22 (or --port) whose
    /// Worker origin is the edge. Needs a token with zone Spectrum edit and account Workers Scripts read.
    Spectrum {
        #[arg(long)]
        account: String,
        #[arg(long)]
        zone: String,
        /// The SSH hostname clients use, such as ssh.example.com.
        #[arg(long)]
        hostname: String,
        /// The edge script.
        #[arg(long)]
        edge: String,
        /// The app's TCP port. A Pro zone holds one SSH app and one Worker-origin app on any one port.
        #[arg(long, default_value_t = 22)]
        port: u16,
        #[arg(long)]
        delete: bool,
    },
}

#[derive(Subcommand)]
enum ReleaseCmd {
    /// Builds one unsigned entry from a JSON spec (`cli/src/release.rs`).
    Entry {
        spec: PathBuf,
        #[arg(long)]
        out: PathBuf,
        /// The digest of the group's last signed entry (a 409 names it).
        #[arg(long)]
        prev: Option<String>,
        /// For a `Keys` spec: the latest committed signed genesis or `Keys` entry.
        #[arg(long)]
        keys: Option<PathBuf>,
        /// For a `FormatsEnable` of 16.3 or 17.3: the group's entries (a member's `/view` answers from position 0), to
        /// check that the edge's release reads the format first.
        #[arg(long)]
        entries: Option<PathBuf>,
    },
    /// Builds and signs a release folder: each `--build <folder>=<dir>` copied under its folder (site, edge, front, ops,
    /// workflows, vault, mcp, agents-front, controller), `formats.txt`, `release.json` listing every file's SHA-256,
    /// and `release.sig` under the release key. Prints R, the release id.
    Build {
        /// `<folder>=<dir>`, such as `site=workers/site/build`; repeat for each script.
        #[arg(long = "build", value_parser = parse_build)]
        builds: Vec<(String, PathBuf)>,
        /// The formats the release reads, one `family.version` per line in order (`workers/site/formats.txt`).
        #[arg(long)]
        formats: PathBuf,
        #[arg(long)]
        label: String,
        /// The release's phase, written into `release.json`: `enable` or `retire` (a retire-phase release is kept
        /// forever, `release retain`). None when absent.
        #[arg(long)]
        phase: Option<String>,
        /// The release-signing private key: a 64-hex-character seed or a PEM PRIVATE KEY.
        #[arg(long)]
        key: PathBuf,
        /// A new folder.
        #[arg(long)]
        out: PathBuf,
    },
    /// F376: tags every release that must never expire `retention=customer`, an R2 `Indefinite` lock rule on its
    /// folder's prefix in the registry bucket: each retire-phase release there, each release a BYOC install's
    /// `--entries` show it running, and each `--release`. Keeps other lock rules; a rerun writes nothing. Under
    /// `CLOUDFLARE_API_TOKEN` and `--account`, the vendor account that holds the bucket.
    Retain {
        /// The registry bucket, one `<label>/` folder per release.
        #[arg(long)]
        bucket: String,
        /// The account that holds the bucket.
        #[arg(long)]
        account: String,
        /// A release id (the SHA-256 of its `release.json`) to keep; repeat for more.
        #[arg(long = "release")]
        releases: Vec<String>,
        /// A BYOC install's `release entries` file, replayed against `--config`'s anchor.
        #[arg(long)]
        entries: Option<PathBuf>,
        /// List the releases that must be kept but are not, and fail if any are; write nothing.
        #[arg(long)]
        check: bool,
    },
    /// Reads every committed `Release` entry under an install-scoped export token (`graftyard vault token`) and
    /// writes the file `release roll --entries`, `release entry --entries` and `leave-evaluation` take.
    Entries {
        /// A file holding the token.
        #[arg(long)]
        token_file: PathBuf,
        #[arg(long)]
        edge: Option<String>,
        #[arg(long, default_value = "entries.json")]
        out: PathBuf,
    },
    /// Enables every format a `formats.txt` lists that the group has not: one `FormatsEnable` each, signed with the
    /// release key's half and the customer key, posted in order. The group refuses a format until every site, spare
    /// and lifeboat reports a release that reads it, and this checks that first. Rerun-safe.
    EnableFormats {
        /// The formats to enable, one `family.version` per line, such as the release's `formats.txt`.
        #[arg(long)]
        formats: PathBuf,
        /// An install-scoped export token (`graftyard vault token`), to read the group's entries.
        #[arg(long)]
        token_file: PathBuf,
        /// The release-signing private key.
        #[arg(long)]
        release_key: PathBuf,
        /// The customer private key.
        #[arg(long)]
        key: PathBuf,
        #[arg(long)]
        edge: Option<String>,
    },
    /// Posts one signed entry and prints the answer.
    Post {
        input: PathBuf,
        #[arg(long)]
        edge: Option<String>,
    },
    /// Signs and submits release R's next intent in the roll order (`cli/src/release.rs`, `roll`).
    Roll {
        /// R: the release id, the SHA-256 of its `release.json`.
        release: String,
        /// The group's entries: a member's `/view` answers from position 0.
        #[arg(long)]
        entries: PathBuf,
        /// The intent key (vendor or customer), which also pre-signs the undos.
        #[arg(long)]
        key: PathBuf,
        /// How long the intent stays valid (`not_after`).
        #[arg(long, default_value_t = 86_400 * 7)]
        ttl_s: u64,
        /// The signed dwell at each gated step, in seconds (R47; needs format 0x30.3 enabled and at least 600).
        #[arg(long, requires = "first_day_s")]
        step_dwell_s: Option<u64>,
        /// The signed dwell at a first-day step, in seconds (at least 3600).
        #[arg(long, requires = "step_dwell_s")]
        first_day_s: Option<u64>,
        /// Write the signed intent here instead of posting it.
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long)]
        edge: Option<String>,
        /// The vault account: once the code intents are done, upgrade its vault Worker to R under
        /// CLOUDFLARE_VAULT_API_TOKEN (never an install token). Without it the step is printed as owed.
        #[arg(long, requires_all = ["vault_release", "release_key"])]
        vault_account: Option<String>,
        /// R's release folder (release.json, release.sig, vault/).
        #[arg(long)]
        vault_release: Option<PathBuf>,
        /// The vendor's release public key (the genesis's Keys.release).
        #[arg(long)]
        release_key: Option<PathBuf>,
        #[arg(long, default_value = "graft-vault")]
        vault_script: String,
    },
}

#[derive(Subcommand)]
enum RunnersCmd {
    /// Writes `HostedRunnersAppKey`, deploys `graft-runners` with its sweep, and creates `RunnerBox`'s application. On
    /// an account at `v1` or `v2` it is release M3, which deletes the Sandbox classes and their applications.
    Init {
        #[arg(long)]
        account: String,
        /// `workers/runners/deploy.mjs`'s `runners.json`.
        #[arg(long)]
        spec: PathBuf,
        /// The folder `wrangler deploy --dry-run --outdir` wrote.
        #[arg(long)]
        bundle: PathBuf,
        /// The runner image in the runner account's registry, pinned by digest.
        #[arg(long)]
        image: String,
        /// The `graftyard-hosted-runners` App's private key (PEM), written to `HostedRunnersAppKey` only once the
        /// App accepts a JWT signed with it. Without it, the stored key is kept, and an account with none refuses.
        #[arg(long)]
        app_key: Option<PathBuf>,
        /// A file holding the App's webhook secret.
        #[arg(long)]
        webhook_secret: PathBuf,
        /// A file holding the token the install's graft-ops reads graft-runners' GET /status with (its
        /// RUNNERS_STATUS_TOKEN); written only as the Worker's STATUS_TOKEN secret. Without it, every read is a 404.
        #[arg(long)]
        status_token_file: Option<PathBuf>,
    },
    /// Registers a self-hosted, ephemeral `actions/runner` for one repository (or its owner, with --owner-scope) as a
    /// repository admin, and writes the `--jitconfig` value `./run.sh --jitconfig "$(cat <file>)"` takes to a new 0600
    /// file. It takes one job.
    Register {
        /// The install's URL, such as https://git.example.com.
        #[arg(long)]
        edge: String,
        /// A file holding a repository admin's token.
        #[arg(long)]
        token_file: PathBuf,
        /// `owner/name`.
        #[arg(long)]
        repo: String,
        #[arg(long, value_delimiter = ',', default_value = "self-hosted,linux,x64")]
        labels: Vec<String>,
        #[arg(long, default_value = "graftyard-runner")]
        name: String,
        /// Take jobs from every repository of the owner (needs an admin of the owner).
        #[arg(long)]
        owner_scope: bool,
        #[arg(long, default_value = "runner.jitconfig")]
        out: PathBuf,
    },
    /// Deploys a signed release: 10% first, then 100% and the new image on a run a day later.
    Upgrade {
        #[arg(long)]
        account: String,
        #[arg(long)]
        spec: PathBuf,
        #[arg(long)]
        bundle: PathBuf,
        #[arg(long)]
        image: String,
        /// The release's `release.json`, which lists every bundle file's SHA-256 and the image digest.
        #[arg(long)]
        record: PathBuf,
        /// Its Ed25519 signature: 64 bytes, or 128 hex characters.
        #[arg(long)]
        sig: PathBuf,
        /// The vendor's release-signing public key.
        #[arg(long)]
        release_key: PathBuf,
    },
}

#[derive(Subcommand)]
enum SitesCmd {
    /// Creates a site script, its bucket, and its bindings to every site, and checks its latency.
    Add {
        #[arg(long)]
        script: String,
        #[arg(long)]
        region: String,
        #[arg(long)]
        jurisdiction: Option<String>,
        /// `binding` (default) or `https`: the account-separated option, or a managed cell's link to the front's
        /// sites, whose members reach each other through each site's Worker with Ed25519-signed calls.
        #[arg(long, default_value = "binding")]
        link: String,
        /// The site's own account, with `--link https`.
        #[arg(long)]
        account: Option<String>,
        /// With `--link https`: the hostname routed to the site's Worker.
        #[arg(long)]
        ring_host: Option<String>,
        /// With `--link https`: the site's ring public key (64 hex digits or an Ed25519 PEM), whose seed is the site's
        /// `RING_KEY` secret.
        #[arg(long)]
        ring_key: Option<PathBuf>,
        /// The site bundle `worker-build --release` wrote.
        #[arg(long, default_value = "workers/site/build")]
        bundle: PathBuf,
        /// The git cache shard's container image in the account's registry, pinned by digest.
        #[arg(long)]
        image: String,
    },
    /// Refuses a site table whose `Https` sites name a ring key the latest signed genesis or `Keys` entry does not list
    /// for them (`decisions/DECISIONS.md`, "`ring-key-switch`"). `workers/site/deploy.mjs` runs it before a deploy.
    RingCheck {
        /// The site table to deploy, as `GRAFTYARD_SITES` holds it.
        #[arg(long)]
        sites: PathBuf,
        /// The latest signed genesis or `Keys` entry.
        #[arg(long)]
        keys: PathBuf,
    },
    /// Creates one spare site per region, with no members and no warm containers.
    AddSpare {
        #[arg(long, value_delimiter = ',')]
        regions: Vec<String>,
        /// The spare scripts' names are `<prefix>-<region>`.
        #[arg(long, default_value = "graft-spare")]
        prefix: String,
        #[arg(long, default_value = "workers/site/build")]
        bundle: PathBuf,
        #[arg(long)]
        image: String,
    },
}

#[derive(Subcommand)]
enum AdminCmd {
    /// Creates (or keeps, rewrites, or with --delete removes) the Cloudflare Access application in front of the
    /// site-admin console and API on the install's host only: `/api/graftyard/v1/admin/*` and `/stafftools`, one allow
    /// policy for the given emails. Reads it back. Needs a token with account Access: Apps and Policies edit.
    Access {
        #[arg(long)]
        account: String,
        /// The install's host, such as git.example.com.
        #[arg(long)]
        host: String,
        /// An address the policy lets through; repeat for more.
        #[arg(long = "email")]
        emails: Vec<String>,
        #[arg(long)]
        delete: bool,
    },
    /// Draws a one-time sign-in link for the first site admin and writes its `PutCode` request.
    Bootstrap {
        /// The admin's account id.
        #[arg(long)]
        account: i64,
        /// A new file (mode 0600) for the link's secret.
        #[arg(long)]
        link_out: PathBuf,
        #[arg(long, default_value = "bootstrap.request.json")]
        out: PathBuf,
    },
    /// Creates a user account through the import route, in two runs: without --id, the login's claim, whose answer
    /// is the account id; with --id, the signup's follow-ups and `Open`, and with --site-admin the admin grant on the
    /// install account's org, and with --token-out a classic PAT whose text goes to that file. Send each file with
    /// `graftyard import send`.
    Account {
        #[arg(long)]
        login: String,
        /// The account id the claim's answer named.
        #[arg(long)]
        id: Option<i64>,
        /// Make the user an admin of the install account's org: a site admin.
        #[arg(long)]
        site_admin: bool,
        /// Store the token with these classic scopes, such as `repo,workflow,admin:org,site_admin`; needs Tokens 17.6
        /// enabled. Without it the token acts as `repo` and no classic scope limits it, as tokens before 17.6 do.
        #[arg(long, requires = "token_out")]
        scopes: Option<String>,
        /// A new file (mode 0600) for a personal access token's text.
        #[arg(long)]
        token_out: Option<PathBuf>,
        #[arg(long, default_value = "account.json")]
        out: PathBuf,
    },
    /// Writes the install account's login claim (as an org) and its `SetAccountLogin`, which SCIM's `{enterprise}`
    /// names; send the file with `graftyard import send`.
    NameInstall {
        /// The install account's login, such as `ghe`.
        #[arg(long)]
        login: String,
        #[arg(long, default_value = "name-install.json")]
        out: PathBuf,
    },
    /// Restores a deleted repository (`owner/name`) or account (`login`) before its `retain_until`, as the site admin
    /// whose token is in `--token-file`: an audited API call that names the admin and the reason (M7-WP13).
    Undelete {
        /// `owner/name` for a repository, or a login for a user or an org.
        target: String,
        /// Why; recorded on the chain with the admin's login.
        #[arg(long)]
        reason: String,
        /// The edge's origin, such as `https://git.example.com`.
        #[arg(long)]
        edge: String,
        /// A file holding the site admin's own token.
        #[arg(long)]
        token_file: PathBuf,
    },
    /// Resets a repository's content to its state at `--to` (M7-WP17, `decisions/DECISIONS.md`, "`reset-to`"): builds a
    /// customer-signed `RepoReset`, signs it with `--key` and posts it; `graft-ops` carries it out. Without `--prev`, or
    /// on a 409, it rebinds to the digest the 409 names and posts once more.
    RepoReset {
        /// A repository id, or `owner/name` read through the edge's `GET /api/v3/repos/{owner}/{name}`.
        repo: String,
        /// The time to reset to: ms since the epoch, or an RFC 3339 UTC time such as 2026-12-08T13:00:00Z.
        #[arg(long)]
        to: String,
        #[arg(long)]
        reason: String,
        /// The customer's Ed25519 private key: a 64-hex-character seed or a PEM PRIVATE KEY.
        #[arg(long)]
        key: PathBuf,
        /// The digest of the `Release` group's last entry; a 409 names it when absent.
        #[arg(long)]
        prev: Option<String>,
        /// The edge's origin; `https://<zone>` from install.toml when absent.
        #[arg(long)]
        edge: Option<String>,
        /// A file holding a token that may read the repository, for an `owner/name` lookup.
        #[arg(long)]
        token_file: Option<PathBuf>,
    },
    /// Restores refs of one or more repositories to their values at `--to` (M7-WP17, `decisions/DECISIONS.md`,
    /// "`restored-to`"): builds a customer-signed `RepoRestore`, signs it with `--key` and posts it, as `repo-reset`.
    RepoRestore {
        /// Repository ids, or `owner/name`s read through the edge's `GET /api/v3/repos/{owner}/{name}`.
        #[arg(required = true)]
        repos: Vec<String>,
        /// A ref to restore, such as refs/heads/main; repeat for more.
        #[arg(long = "refs", num_args = 1.., required = true)]
        refs: Vec<String>,
        /// The time to restore to: ms since the epoch, or an RFC 3339 UTC time such as 2026-12-08T13:00:00Z.
        #[arg(long)]
        to: String,
        #[arg(long)]
        reason: String,
        /// The customer's Ed25519 private key: a 64-hex-character seed or a PEM PRIVATE KEY.
        #[arg(long)]
        key: PathBuf,
        /// The digest of the `Release` group's last entry; a 409 names it when absent.
        #[arg(long)]
        prev: Option<String>,
        /// The edge's origin; `https://<zone>` from install.toml when absent.
        #[arg(long)]
        edge: Option<String>,
        /// A file holding a token that may read the repositories, for `owner/name` lookups.
        #[arg(long)]
        token_file: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum AppsCmd {
    /// Without --app-ids: draws the Apps' keys, the MCP client secret, and graft-mcp's sealing key into the install's
    /// Secrets Store, and writes apps.json and the slug claims. With --app-ids: writes the registration requests.
    Init {
        /// The install's host; `Graftyard MCP`'s callback is https://mcp.<host>/callback.
        #[arg(long, required_unless_present = "app_ids", conflicts_with = "app_ids")]
        host: Option<String>,
        /// The slug claims' answers: graftyard-mcp's App id, then graftyard-insights'.
        #[arg(long, value_delimiter = ',')]
        app_ids: Option<Vec<i64>>,
        /// The Secrets Store id to write to, instead of finding or creating graft-ops-<install>. The account has one
        /// store, which installs in it share.
        #[arg(long, conflicts_with = "app_ids")]
        store: Option<String>,
        /// Put this before each secret's name, so installs sharing a store do not collide.
        #[arg(long, default_value = "", conflicts_with = "app_ids")]
        secret_prefix: String,
        /// Where graft-mcp is served, when not at https://mcp.<host>; the callback is <origin>/callback.
        #[arg(long, conflicts_with = "app_ids")]
        mcp_origin: Option<String>,
        /// The folder for apps.json and the request files.
        #[arg(long, default_value = ".")]
        out: PathBuf,
    },
    /// Rotates McpAppKey, McpClientSecret or InsightsAppKey (the Rotation runbook). Without --retire: draws the new
    /// value for --slot into the install's Secrets Store as <prefix><NAME>_A or _B, records its public half or hash in
    /// apps.json, and writes the PutApp that lists both slots' values; send it with `import send`, then sign the
    /// `Rotate` to --slot. With --retire, 24 hours after that switch: writes the PutApp that takes the other slot's
    /// value off the App. Either way the request is apps-rotate.request.json under --out.
    Rotate {
        /// McpAppKey, McpClientSecret, or InsightsAppKey.
        #[arg(long)]
        secret: String,
        /// The slot the new value goes in, and the `Rotate` switches to: 1 (B) after `apps init`, then 0 (A).
        #[arg(long)]
        slot: u8,
        /// The App's id: graftyard-mcp's for McpAppKey and McpClientSecret, graftyard-insights' for InsightsAppKey.
        #[arg(long)]
        app_id: i64,
        /// Take the other slot's value off the App instead of drawing one: --slot is the slot the `Rotate` switched to.
        #[arg(long)]
        retire: bool,
        /// The Secrets Store id `apps init --store` named; the install's graft-ops-<install> when absent.
        #[arg(long, conflicts_with = "retire")]
        store: Option<String>,
        /// The folder holding apps.json; the request file goes there too.
        #[arg(long, default_value = ".")]
        out: PathBuf,
    },
}

#[derive(Subcommand)]
enum AgentsCmd {
    /// Without --app-ids: draws the Apps' keys, graftyard-agent's webhook secret, and the agents executor key into the
    /// agents account's Secrets Store, writes agents.json and the slug claims, and prints the executor public key for
    /// `Keys.agents_executor`. With --app-ids: writes the registration requests. Their `PutApp` writes each App's whole
    /// record with no webhook secret (and no webhook URL without --webhook-url), so committing them again on a live
    /// install clears graftyard-agent's webhook until `PATCH /app/hook/config` (`SetAppHook`) sets it again.
    Init {
        /// The install's host.
        #[arg(long, required_unless_present = "app_ids", conflicts_with = "app_ids")]
        host: Option<String>,
        /// The slug claims' answers: graftyard-agent's App id, then graftyard-workspace's.
        #[arg(long, value_delimiter = ',')]
        app_ids: Option<Vec<i64>>,
        /// The agents account, whose token CLOUDFLARE_API_TOKEN must be (default: install.toml's account).
        #[arg(long, conflicts_with = "app_ids")]
        account: Option<String>,
        /// The Secrets Store id to write to, instead of finding or creating graft-agents-<install>.
        #[arg(long, conflicts_with = "app_ids")]
        store: Option<String>,
        /// Put this before each secret's name, so installs sharing a store do not collide.
        #[arg(long, default_value = "", conflicts_with = "app_ids")]
        secret_prefix: String,
        /// graftyard-agent's webhook URL, the controller's hostname; without it the App has no webhook.
        #[arg(long, conflicts_with = "app_ids")]
        webhook_url: Option<String>,
        /// The folder for agents.json and the request files.
        #[arg(long, default_value = ".")]
        out: PathBuf,
    },
    /// Applies the agent ruleset template to one branch (`cli/src/ruleset.rs`): its branch protection, kept, with
    /// `require_last_push_approval` and at least --approvals approvals. Needs a repository admin's token.
    Template {
        /// The edge's base URL, such as https://git.example.com.
        #[arg(long)]
        edge: String,
        /// A file holding the admin's token.
        #[arg(long)]
        token_file: PathBuf,
        /// owner/name.
        #[arg(long)]
        repo: String,
        #[arg(long, default_value = "main")]
        branch: String,
        #[arg(long, default_value_t = 1)]
        approvals: u8,
    },
    /// Managed mode's per-tenant App keys (M7-WP3): asks a controller running with TENANT_KEYS=on for the org's keys'
    /// public halves, which its OrgSlots draws and keeps, and writes the operator's SetTenantAppKey requests for both
    /// Apps on the org's chain and its workspace org's.
    Tenant {
        /// The controller's base URL (graft-agents-front's hostname).
        #[arg(long)]
        controller: String,
        /// A file holding the controller's STATUS_TOKEN.
        #[arg(long)]
        token_file: PathBuf,
        /// The org's login.
        #[arg(long)]
        org: String,
        /// The org's account id, then its <org>-agents workspace org's, if it has one.
        #[arg(long, value_delimiter = ',', required = true)]
        owner_ids: Vec<i64>,
        /// graftyard-agent's App id, then graftyard-workspace's.
        #[arg(long, value_delimiter = ',', required = true)]
        app_ids: Vec<i64>,
        /// The folder for the request file.
        #[arg(long, default_value = ".")]
        out: PathBuf,
    },
    /// Step one of an `AgentsAppKey` or `WorkspaceAppKey` rotation (AM3-WP6): draws the App's slot B key into the
    /// agents account's Secrets Store (`<prefix>AGENTS_APP_KEY_B` or `<prefix>WORKSPACE_APP_KEY_B`) and writes the
    /// `PutApp` whose record lists both keys, which the operator commits on the install account's chain, since the
    /// agents account cannot. Then bind both slots, and sign the `Rotate` to slot 1.
    Rotate {
        /// graftyard-agent or graftyard-workspace.
        #[arg(long)]
        app: String,
        /// The App's id (its slug claim's answer).
        #[arg(long)]
        app_id: i64,
        /// The agents account, whose token CLOUDFLARE_API_TOKEN must be (default: install.toml's account).
        #[arg(long)]
        account: Option<String>,
        /// The folder holding agents.json; the request file goes there too.
        #[arg(long, default_value = ".")]
        out: PathBuf,
    },
}

#[derive(Subcommand)]
enum MintKeyCmd {
    /// Draws the next signing key: writes its `MintWrapKey` text and its `PutVerifyingKey` request.
    Rotate {
        /// The new key's `kid`, one above the current key's.
        #[arg(long)]
        kid: u32,
        /// A new file (mode 0600) for the `MintWrapKey` secret's text.
        #[arg(long)]
        secret_out: PathBuf,
        #[arg(long, default_value = "mint-key.request.json")]
        out: PathBuf,
    },
    /// Says what the rotation does next, and writes the old key's retire request when it is due.
    Step {
        #[arg(long)]
        old_kid: u32,
        /// The old key's public half: 64 hex characters or a PEM PUBLIC KEY.
        #[arg(long)]
        old_public: String,
        #[arg(long)]
        new_kid: u32,
        /// When the new key's `PutVerifyingKey` committed, in ms since the epoch.
        #[arg(long)]
        new_published: u64,
        /// When the secret switched to the new key, in ms since the epoch.
        #[arg(long)]
        switched: Option<u64>,
        #[arg(long, default_value = "mint-key-retire.request.json")]
        out: PathBuf,
    },
}

#[derive(Subcommand)]
enum PlacementCmd {
    /// Checks a record with `Placement::new`'s rules. `default` records it in install.toml as the record new accounts
    /// get; an account id writes that owner's `InitPlacement` request for `graftyard import send`, or with --move its
    /// `MovePlacement`.
    Set {
        /// `default` for the install account's record, or an account id.
        owner: String,
        /// tri, na3, us2w, eu2w, apac2w, or solo.
        name: String,
        #[arg(long, alias = "site", value_delimiter = ',', required = true)]
        sites: Vec<String>,
        #[arg(long)]
        home: Option<String>,
        /// Move an owner that has a record: writes `MovePlacement`, and the Audit consumer moves the owner's groups.
        /// Only a move that keeps every site of the current record with its member kind, and keeps the home, such as
        /// solo to tri on the same home; any other is refused NeedsCopy (decisions/OPEN-QUESTIONS.md, F423).
        #[arg(long = "move")]
        mv: bool,
        #[arg(long)]
        out: Option<PathBuf>,
    },
}

fn parse_build(s: &str) -> Res<(String, PathBuf)> {
    let (folder, dir) =
        s.split_once('=').ok_or_else(|| format!("{s:?}: <folder>=<dir>, such as site=workers/site/build"))?;
    Ok((folder.to_owned(), PathBuf::from(dir)))
}

fn parse_region(s: &str) -> Res<Region> {
    serde_json::from_value(serde_json::Value::String(s.to_ascii_lowercase()))
        .map_err(|_| format!("{s:?} is not a region: enam, wnam, weur, eeur, apac, or oc"))
}

fn parse_jurisdiction(s: &str) -> Res<Jurisdiction> {
    serde_json::from_value(serde_json::Value::String(s.to_ascii_lowercase()))
        .map_err(|_| format!("{s:?} is not a jurisdiction: eu or us"))
}

fn init(
    config: &Path,
    account: String,
    zone: String,
    key: &Path,
    evaluation: bool,
    mode: Option<InstallMode>,
) -> Res<()> {
    if config.exists() {
        return Err(format!(
            "{} exists: the install id is minted once, and the anchor never changes",
            config.display()
        ));
    }
    if let Some(m) = &mode {
        m.check(&account)?;
    }
    let customer = read_public_key(key)?;
    let id = mint_install();
    let t = InstallToml {
        install: id.to_string(),
        account,
        zone,
        customer_key: customer.hex(),
        evaluation,
        mode,
        genesis: None,
        sites: Vec::new(),
        rtt: Vec::new(),
        default_placement: None,
    };
    t.anchor()?;
    t.save(config)?;
    println!("install {id}: wrote {} (customer key {}); created nothing", config.display(), customer.hex());
    Ok(())
}

fn run(cli: Cli) -> Res<()> {
    let config = &cli.config;
    match cli.cmd {
        Cmd::Init { account, zone, customer_key, evaluation, mode, vault_account, runner_account } => {
            let mode = match (mode, vault_account) {
                (Some(m), Some(vault_account)) => {
                    Some(InstallMode { kind: Mode::parse(&m)?, vault_account, runner_account, sealed: false })
                }
                _ => None,
            };
            init(config, account, zone, &customer_key, evaluation, mode)
        }
        Cmd::Seal { executor, no_actions } => {
            let cf = cf::Cf::from_env(&config::InstallToml::load(config)?.account)?;
            genesis::seal(config, &executor, Some(&cf), !no_actions)
        }
        Cmd::Alerts { cmd: AlertsCmd::Init { dest, store } } => {
            let t = config::InstallToml::load(config)?;
            let text = match dest.strip_prefix('@') {
                Some(f) => std::fs::read_to_string(f).map_err(|e| format!("{f}: {e}"))?,
                None => dest,
            };
            alerts::init(&cf::Cf::from_env(&t.account)?, &t.install, &store, &text, config::now().0)
        }
        Cmd::Slo { cmd: SloCmd::Sql { table, since } } => {
            println!("{}", alerts::bad_minutes(&table, &since)?);
            Ok(())
        }
        Cmd::Slo { cmd: SloCmd::Query { bucket, table, since, sql } } => {
            let t = config::InstallToml::load(config)?;
            let token = std::env::var("GRAFTYARD_BASIN_SQL_TOKEN")
                .map_err(|_| "GRAFTYARD_BASIN_SQL_TOKEN is not set: a token with Basin SQL Read on the bucket")?;
            let sql = match (sql, since) {
                (Some(q), _) => q,
                (None, Some(d)) => alerts::bad_minutes(&table, &d)?,
                (None, None) => return Err("slo query takes --since or --sql".into()),
            };
            let v = alerts::query(&t.account, &token, &bucket, &sql)?;
            println!("{}", serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?);
            if sql.contains("bad_minutes") {
                for (j, b) in alerts::BUDGETS {
                    println!("  {j}: budget {b} bad minutes a month");
                }
            }
            Ok(())
        }
        Cmd::Sites {
            cmd: SitesCmd::Add { script, region, jurisdiction, link, account, ring_host, ring_key, bundle, image },
        } => {
            let spec = sites::SiteSpec {
                script,
                region: parse_region(&region)?,
                jurisdiction: jurisdiction.as_deref().map(parse_jurisdiction).transpose()?,
                spare: false,
            };
            match link.as_str() {
                "binding" if account.is_none() && ring_host.is_none() && ring_key.is_none() => {
                    sites::add(config, &bundle, &image, vec![spec])
                }
                "binding" => Err("--account, --ring-host and --ring-key go with --link https".into()),
                "https" => {
                    let need = |o: Option<String>, f: &str| o.ok_or_else(|| format!("--link https needs --{f}"));
                    let key = read_public_key(&ring_key.ok_or("--link https needs --ring-key")?)?;
                    let ring =
                        sites::Ring { account: need(account, "account")?, host: need(ring_host, "ring-host")?, key };
                    sites::add_https(config, spec, ring)
                }
                l => Err(format!("--link {l:?}: binding or https")),
            }
        }
        Cmd::Sites { cmd: SitesCmd::RingCheck { sites, keys } } => {
            sites::ring_check(&sites, &release::latest_keys(&keys)?)
        }
        Cmd::Sites { cmd: SitesCmd::AddSpare { regions, prefix, bundle, image } } => {
            let specs = regions
                .iter()
                .map(|r| {
                    let region = parse_region(r)?;
                    Ok(sites::SiteSpec {
                        script: format!("{prefix}-{}", region.hint()),
                        region,
                        jurisdiction: None,
                        spare: true,
                    })
                })
                .collect::<Res<Vec<_>>>()?;
            sites::add(config, &bundle, &image, specs)
        }
        Cmd::Placement { cmd: PlacementCmd::Set { owner, name, sites, home, mv, out } } => {
            let out = out.unwrap_or_else(|| PathBuf::from(format!("placement-{owner}.request.json")));
            let home = home.as_deref();
            placement::set(
                config,
                placement::SetArgs { owner: &owner, name: &name, sites: &sites, home, mv, out: &out },
            )
        }
        Cmd::Genesis { out, release_key, vendor_key, sites, offline_keys, restore_from, cutoff } => {
            let t = InstallToml::load(config)?;
            let sites =
                sites.map(|s| s.iter().map(|x| placement::parse_site(&t, x)).collect::<Res<Vec<_>>>()).transpose()?;
            let restore = match (restore_from, cutoff) {
                (Some(from), Some(cutoff)) => Some(graftyard_release::RestoreFrom {
                    source: genesis::parse_restore_source(&from)?,
                    cutoff: restore::parse_cutoff(&cutoff)?,
                }),
                _ => None,
            };
            genesis::genesis(
                config,
                genesis::GenesisArgs {
                    out: &out,
                    release_key: &release_key,
                    vendor_key: vendor_key.as_deref(),
                    sites,
                    offline_keys,
                    restore,
                },
            )
        }
        Cmd::Packs { cmd: PacksCmd::Orphans { networks, edge, token, delete, out, expect } } => orphans::run(
            config,
            orphans::Args {
                networks: &networks,
                edge: &edge,
                token: &token,
                delete,
                out: &out,
                expect: expect.as_deref(),
            },
        ),
        Cmd::Restore { cmd: RestoreCmd::Plan { cutoff, bucket, dir, out } } => {
            let src = match dir {
                Some(d) => restore::Source::Dir(d),
                None => restore::Source::s3_from_env(&bucket)?,
            };
            restore::plan_cmd(&src, restore::parse_cutoff(&cutoff)?, &out)
        }
        Cmd::Restore {
            cmd:
                RestoreCmd::Apply { genesis, key, bucket, dir, edge, out, no_tokens, mint_key, no_open, page_bytes, all },
        } => {
            let src = match dir {
                Some(d) => restore::Source::Dir(d),
                None => restore::Source::s3_from_env(&bucket)?,
            };
            restore::apply(
                config,
                &src,
                &restore::ApplyOpts {
                    genesis: &genesis,
                    key: &key,
                    edge: edge.as_deref(),
                    out: &out,
                    tokens: !no_tokens,
                    mint_key: mint_key.as_deref(),
                    open: !no_open,
                    page_bytes,
                    all,
                },
            )
        }
        Cmd::Import { cmd: ImportCmd::Ghes { archive, source, repo, accounts, claimed, host, strict, out } } => {
            import::ghes(&import::Opts {
                archive: &archive,
                source: &source,
                repo: repo.map(|r| graftyard_types::RepoId(graftyard_types::DbId(r))),
                accounts: accounts.as_deref(),
                claimed: claimed.as_deref(),
                host: host.as_deref(),
                strict,
                config,
                out: &out,
            })
        }
        Cmd::Import { cmd: ImportCmd::Send { file, key, edge, to, out } } => import::send::send(
            config,
            &import::send::SendOpts { file: &file, key: &key, edge: edge.as_deref(), to, out: out.as_deref() },
        ),
        Cmd::Sign { input, out, key, prev } => genesis::sign(&input, &out, &key, prev.as_deref()),
        Cmd::Release { cmd: ReleaseCmd::Entry { spec, out, prev, keys, entries } } => {
            release::entry(config, &spec, &out, prev.as_deref(), keys.as_deref(), entries.as_deref())
        }
        Cmd::Release { cmd: ReleaseCmd::Post { input, edge } } => release::post(config, &input, edge.as_deref()),
        Cmd::Release { cmd: ReleaseCmd::EnableFormats { formats, token_file, release_key, key, edge } } => {
            release::enable_formats(config, &formats, &token_file, &release_key, &key, edge.as_deref())
        }
        Cmd::Release { cmd: ReleaseCmd::Build { builds, formats, label, phase, key, out } } => {
            release::build(&builds, &formats, &label, phase.as_deref(), &key, &out)
        }
        Cmd::Release { cmd: ReleaseCmd::Retain { bucket, account, releases, entries, check } } => {
            let cf = cf::Cf::from_env(&account)?;
            let a = release::Retain { bucket: &bucket, releases: &releases, entries: entries.as_deref(), check };
            release::retain(config, &cf, &a)
        }
        Cmd::Release { cmd: ReleaseCmd::Entries { token_file, edge, out } } => {
            release::entries(config, &token_file, edge.as_deref(), &out)
        }
        Cmd::Release {
            cmd:
                ReleaseCmd::Roll {
                    release,
                    entries,
                    key,
                    ttl_s,
                    step_dwell_s,
                    first_day_s,
                    out,
                    edge,
                    vault_account,
                    vault_release,
                    release_key,
                    vault_script,
                },
        } => {
            let vault = match (&vault_account, &vault_release, &release_key) {
                (Some(account), Some(dir), Some(key)) => {
                    check_side_account(config, account, Side::Vault)?;
                    Some(release::VaultStep { account, script: &vault_script, release: dir, release_key: key })
                }
                _ => None,
            };
            let dwell = step_dwell_s
                .zip(first_day_s)
                .map(|(s, f)| graftyard_release::IntentDwell { step: s * 1000, first_day: f * 1000 });
            release::roll(
                config,
                &release,
                &entries,
                &key,
                ttl_s,
                dwell,
                out.as_deref(),
                edge.as_deref(),
                vault.as_ref(),
            )
        }
        Cmd::Install { genesis, edge, release, executor, key } => match (release, executor, key) {
            (Some(dir), Some(executor), Some(key)) => {
                let cf = cf::Cf::from_env(&config::InstallToml::load(config)?.account)?;
                let r0 = genesis::R0 { dir: &dir, executor: &executor, key: &key, cf: &cf };
                genesis::install(config, &genesis, edge.as_deref(), Some(r0))
            }
            _ => genesis::install(config, &genesis, edge.as_deref(), None),
        },
        Cmd::LeaveEvaluation { entries, key, sites, ttl_s, out, edge } => {
            let t = InstallToml::load(config)?;
            let sites =
                sites.map(|s| s.iter().map(|x| placement::parse_site(&t, x)).collect::<Res<Vec<_>>>()).transpose()?;
            leave::leave_evaluation(
                config,
                leave::Args {
                    entries: &entries,
                    key: &key,
                    sites: sites.as_deref(),
                    ttl_s,
                    out: out.as_deref(),
                    edge: edge.as_deref(),
                },
            )
        }
        Cmd::Vault {
            cmd:
                VaultCmd::Init { account, key, release, release_key, bucket, region, script, edge, days, status_token_file },
        } => check_side_account(config, &account, Side::Vault).and_then(|()| {
            vault::init(
                config,
                &vault::InitArgs {
                    account: &account,
                    key: &key,
                    release: vault::Release { dir: &release, release_key: &release_key },
                    bucket: &bucket,
                    region: &region,
                    script: &script,
                    edge: edge.as_deref(),
                    days,
                    status_token: status_token_file.as_deref(),
                },
            )
        }),
        Cmd::Vault { cmd: VaultCmd::Upgrade { account, release, release_key, script } } => {
            check_side_account(config, &account, Side::Vault)?;
            vault::upgrade(&vault::UpgradeArgs {
                account: &account,
                script: &script,
                release: vault::Release { dir: &release, release_key: &release_key },
            })
        }
        Cmd::Evaluation {
            cmd:
                EvaluationCmd::Bundle {
                    genesis,
                    builds,
                    listen,
                    pump,
                    blob,
                    blob_root,
                    shard,
                    shard_listen,
                    shard_data,
                    workerd,
                    state,
                    formats,
                    out,
                },
        } => evaluation::bundle(
            config,
            evaluation::BundleArgs {
                genesis: &genesis,
                builds: &builds,
                listen: &listen,
                pump: &pump,
                blob: &blob,
                blob_root: &blob_root,
                shard: &shard,
                shard_listen: &shard_listen,
                shard_data: &shard_data,
                workerd: &workerd,
                state: &state,
                formats: &formats,
                out: &out,
            },
        ),
        Cmd::Lifeboat { cmd: LifeboatCmd::Init { host, key, dir, edge, genesis } } => lifeboat::init(
            config,
            lifeboat::InitArgs { host: &host, key: &key, dir: &dir, edge: edge.as_deref(), genesis: &genesis },
        ),
        Cmd::Lifeboat { cmd: LifeboatCmd::Enroll { host, edge, token_file, gh_config, out } } => {
            lifeboat::enroll(lifeboat::EnrollArgs {
                host: &host,
                edge: &edge,
                token_file: &token_file,
                gh_config: &gh_config,
                out: &out,
            })
        }
        Cmd::Lifeboat {
            cmd:
                LifeboatCmd::Bundle {
                    dir,
                    builds,
                    release,
                    listen,
                    tls_key,
                    tls_chain,
                    blob,
                    admin,
                    state,
                    workerd,
                    out,
                    git,
                },
        } => lifeboat::bundle(lifeboat::BundleArgs {
            dir: &dir,
            builds: &builds,
            release: &release,
            listen: &listen,
            tls: tls_key.as_deref().zip(tls_chain.as_deref()),
            blob: &blob,
            admin: admin.as_deref(),
            state: &state,
            workerd: &workerd,
            out: &out,
            git: git.git.as_deref().zip(git.git_data.as_deref()).zip(git.blob_root.as_deref()).map(
                |((build, data), blob_root)| lifeboat::GitArgs { build, data, listen: &git.git_listen, blob_root },
            ),
        }),
        Cmd::Lifeboat { cmd: LifeboatCmd::Export { admin, blob, out } } => {
            lifeboat::export(&admin, &blob, &out).map(|_| ())
        }
        Cmd::Lifeboat { cmd: LifeboatCmd::Remove { host, key, edge } } => {
            lifeboat::remove(config, &host, &key, edge.as_deref())
        }
        Cmd::Vault { cmd: VaultCmd::Purge { account, bucket, release_brake } } => {
            if !release_brake {
                return Err("graftyard vault purge: say --release-brake".into());
            }
            check_side_account(config, &account, Side::Vault)?;
            vault::release_brake(&account, &bucket)
        }
        Cmd::Vault { cmd: VaultCmd::Token { key, scope, holder, days, out } } => {
            vault::token(config, &vault::TokenArgs { key: &key, scope: &scope, holder: &holder, days, out: &out })
        }
        Cmd::Oidc { cmd: OidcCmd::BicRule { zone, host } } => {
            let done = oidc::bic_rule(&cf::Cf::from_env("")?, &zone, &host)?;
            println!("{done:?}");
            Ok(())
        }
        Cmd::Oidc { cmd: OidcCmd::Check { edge } } => {
            let keys = oidc::check(&edge)?;
            println!("JWKS as {}: 200, {keys} keys", oidc::CHECK_AGENT);
            Ok(())
        }
        Cmd::Ssh { cmd: SshCmd::Spectrum { account, zone, hostname, edge, port, delete } } => {
            let done = ssh::spectrum(&cf::Cf::from_env(&account)?, &zone, &hostname, &edge, port, delete)?;
            println!("{done:?}");
            Ok(())
        }
        Cmd::Runners {
            cmd: RunnersCmd::Init { account, spec, bundle, image, app_key, webhook_secret, status_token_file },
        } => {
            check_side_account(config, &account, Side::Runner)?;
            runners::init(runners::InitArgs {
                account: &account,
                spec: &spec,
                bundle: &bundle,
                image: &image,
                app_key: app_key.as_deref(),
                webhook_secret: &webhook_secret,
                status_token: status_token_file.as_deref(),
            })
        }
        Cmd::Runners { cmd: RunnersCmd::Register { edge, token_file, repo, labels, name, owner_scope, out } } => {
            register::register(&register::RegisterArgs {
                edge: &edge,
                token_file: &token_file,
                repo: &repo,
                labels: &labels,
                name: &name,
                owner_scope,
                out: &out,
            })
        }
        Cmd::Runners { cmd: RunnersCmd::Upgrade { account, spec, bundle, image, record, sig, release_key } } => {
            check_side_account(config, &account, Side::Runner)?;
            runners::upgrade(runners::UpgradeArgs {
                account: &account,
                spec: &spec,
                bundle: &bundle,
                image: &image,
                record: &record,
                sig: &sig,
                release_key: &release_key,
            })
        }
        Cmd::Admin { cmd: AdminCmd::Access { account, host, emails, delete } } => {
            let done = access::access(&cf::Cf::from_env(&account)?, &host, &emails, delete)?;
            println!("{done:?}");
            Ok(())
        }
        Cmd::Admin { cmd: AdminCmd::Bootstrap { account, link_out, out } } => {
            admin::bootstrap(account, &link_out, &out)
        }
        Cmd::Admin { cmd: AdminCmd::Account { login, id, site_admin, scopes, token_out, out } } => admin::account(
            config,
            &admin::AccountArgs {
                login: &login,
                id,
                site_admin,
                scopes: scopes.as_deref(),
                token_out: token_out.as_deref(),
                out: &out,
            },
        ),
        Cmd::Admin { cmd: AdminCmd::NameInstall { login, out } } => admin::name_install(&login, &out),
        Cmd::Admin { cmd: AdminCmd::Undelete { target, reason, edge, token_file } } => {
            admin::undelete(&target, &reason, &edge, &token_file)
        }
        Cmd::Admin { cmd: AdminCmd::RepoReset { repo, to, reason, key, prev, edge, token_file } } => {
            let ask = admin::RepoAsk::Reset { repo: &repo };
            admin::repo_ask(
                config,
                &admin::RepoAskArgs {
                    ask,
                    to: &to,
                    reason: &reason,
                    key: &key,
                    prev: prev.as_deref(),
                    edge: edge.as_deref(),
                    token_file: token_file.as_deref(),
                },
            )
        }
        Cmd::Admin { cmd: AdminCmd::RepoRestore { repos, refs, to, reason, key, prev, edge, token_file } } => {
            let ask = admin::RepoAsk::Restore { repos: &repos, refs: &refs };
            admin::repo_ask(
                config,
                &admin::RepoAskArgs {
                    ask,
                    to: &to,
                    reason: &reason,
                    key: &key,
                    prev: prev.as_deref(),
                    edge: edge.as_deref(),
                    token_file: token_file.as_deref(),
                },
            )
        }
        Cmd::Apps { cmd: AppsCmd::Init { host, app_ids, store, secret_prefix, mcp_origin, out } } => {
            match (host, app_ids) {
                (_, Some(ids)) => apps::register(&out, &ids),
                (Some(host), None) => {
                    apps::init(config, &host, &apps::InitOpts { store, secret_prefix, mcp_origin }, &out)
                }
                (None, None) => Err("apps init takes --host or --app-ids".into()),
            }
        }
        Cmd::Apps { cmd: AppsCmd::Rotate { secret, slot, app_id, retire, store, out } } => {
            let secret = apps::Rotated::parse(&secret)?;
            apps::rotate(config, &apps::RotateArgs { out: &out, secret, slot, retire, app_id, store: store.as_deref() })
        }
        Cmd::Agents { cmd: AgentsCmd::Init { host, app_ids, account, store, secret_prefix, webhook_url, out } } => {
            match (host, app_ids) {
                (_, Some(ids)) => agents::register(&out, &ids),
                (Some(host), None) => {
                    let opts = agents::InitOpts { store, secret_prefix, webhook_url };
                    agents::init(config, account.as_deref(), &host, &opts, &out)
                }
                (None, None) => Err("agents init takes --host or --app-ids".into()),
            }
        }
        Cmd::Agents { cmd: AgentsCmd::Template { edge, token_file, repo, branch, approvals } } => {
            ruleset::apply(&edge, &token_file, &repo, &branch, approvals)
        }
        Cmd::Agents { cmd: AgentsCmd::Tenant { controller, token_file, org, owner_ids, app_ids, out } } => {
            agents::tenant(&controller, &token_file, &org, &owner_ids, &app_ids, &out)
        }
        Cmd::Agents { cmd: AgentsCmd::Rotate { app, app_id, account, out } } => {
            agents::rotate(config, account.as_deref(), &out, &app, app_id)
        }
        Cmd::MintKey { cmd: MintKeyCmd::Rotate { kid, secret_out, out } } => admin::rotate(kid, &secret_out, &out),
        Cmd::MintKey { cmd: MintKeyCmd::Step { old_kid, old_public, new_kid, new_published, switched, out } } => {
            admin::step(&admin::StepArgs {
                old_kid,
                old_public: &old_public,
                new_kid,
                new_published,
                switched,
                out: &out,
            })
        }
    }
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("graftyard: {e}");
            ExitCode::FAILURE
        }
    }
}
