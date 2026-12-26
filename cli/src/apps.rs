//! `graftyard apps init` (`design/AGENT-LAYER.md`, Shape, "First-party Apps"; "Deployment modes", "Enable agents",
//! step 1; `build/BUILD-PLAN.md`, AM2-WP1): registers `Graftyard MCP` and `graftyard-insights` in the install account
//! and stores their keys, the MCP client secret, and `graft-mcp`'s sealing key in the install's Secrets Store.
//!
//! As `admin bootstrap` does, the command writes the commands each leader decides as request files, which
//! `graftyard import send` commits (`decisions/OPEN-QUESTIONS.md`, R14). The App ids are the slug claims' answers, so
//! it runs in two steps, as `tests/am1/rest/apps.mjs` sends them:
//!
//! - `--host <host>` draws an RSA-2048 key per App, the MCP client secret, and the sealing key, writes all four to
//!   Secrets Store and nowhere else, then writes `apps.json` (public halves and hashes only) and the two `ClaimSlug`
//!   requests. It refuses when `apps.json` exists, so a rerun never replaces a registered App's key.
//!   - `--store <id>` writes to that store instead of finding or creating `graft-ops-<install>`. Secrets Store allows
//!     one store and 100 secrets per account (`research/cloudflare.md`), so installs that share an account share it.
//!   - `--secret-prefix <p>` puts `<p>` before each of the four names, so two installs in one store do not collide.
//!   - `--mcp-origin <url>` registers `<url>/callback` instead of `https://mcp.<host>/callback`, for a `graft-mcp`
//!     served somewhere other than `mcp.<host>` (a test install's workers.dev name, before AM2-WP3's routing).
//!
//!   Without them it behaves as before. `apps.json` records the prefix and origin when they are set.
//! - `--app-ids <mcp>,<insights>` reads `apps.json` and writes, per App, `PutApp`, `RegisterApp`, `RegisterClient`,
//!   and for `Graftyard MCP` the `Mcp` `AgentApp` row (`PutAgentApp`). It needs no network.
//!
//! The install account's `Authz` chain is opened by `install --genesis` (`workers/edge/src/release.rs`), so no `Open`
//! is planned here.

use std::io::Write as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::Path;

use graftyard_identity::appauth::secret_hash;
use graftyard_identity::{
    Access, AgentApp, AgentKind, AppId, AppKey, AppRecord, AuthzCmd, AuthzOp, ClientId, NamesCmd, NamesOp,
    PermissionSet, RsaPublic, SecretHash, Slug, Url, install_account,
};
use graftyard_types::{ChainId, CredentialShard, DbId, Timestamp};
use rsa::RsaPrivateKey;
use rsa::pkcs8::{EncodePrivateKey as _, EncodePublicKey as _, LineEnding};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use smallvec::smallvec;

use crate::cf::Cf;
use crate::config::{InstallToml, Res, hex, now, random, unhex};

/// Slot A of each rotatable secret. "Install operations", Rotation runbook, binds two slots of each secret at
/// install; these names and the `_A`/`_B` spelling are this command's [inference: the design names neither].
pub const MCP_APP_KEY: &str = "MCP_APP_KEY_A";
pub const INSIGHTS_APP_KEY: &str = "INSIGHTS_APP_KEY_A";
pub const MCP_CLIENT_SECRET: &str = "MCP_CLIENT_SECRET_A";
/// `graft-mcp`'s AES-256-GCM sealing key for `McpToken` and `McpRefresh`, 32 bytes as 64 hex characters
/// (`build/BUILD-PLAN.md`, AM2-WP1, "The sealing key in Secrets Store").
pub const MCP_SEAL_KEY: &str = "MCP_SEAL_KEY_A";

const STATE: &str = "apps.json";
const CLAIMS: &str = "apps-claims.request.json";
const REGISTER: &str = "apps-register.request.json";

/// One row of AGENT-LAYER's "First-party Apps" table, plus the implied `metadata: read`.
struct AppSpec {
    slug: &'static str,
    name: &'static str,
    permissions: &'static [(&'static str, Access)],
    /// `Graftyard MCP`: an `Mcp` `AgentApp`, with a client secret and the `https://mcp.<host>/callback` callback.
    mcp: bool,
    key_secret: &'static str,
}

const APPS: [AppSpec; 2] = [
    AppSpec {
        slug: "graftyard-mcp",
        name: "Graftyard MCP",
        permissions: &[
            ("contents", Access::Write),
            ("issues", Access::Write),
            ("pull_requests", Access::Write),
            ("checks", Access::Read),
            ("statuses", Access::Read),
            ("actions", Access::Read),
            ("metadata", Access::Read),
        ],
        mcp: true,
        key_secret: MCP_APP_KEY,
    },
    AppSpec {
        slug: "graftyard-insights",
        name: "graftyard-insights",
        permissions: &[
            ("checks", Access::Write),
            ("issues", Access::Write),
            ("pull_requests", Access::Read),
            ("metadata", Access::Read),
        ],
        mcp: false,
        key_secret: INSIGHTS_APP_KEY,
    },
];

/// `apps.json`: what step 2 needs, and nothing secret.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    pub host: String,
    /// `--mcp-origin`: where `graft-mcp` is served when not at `https://mcp.<host>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mcp_origin: Option<String>,
    /// `--secret-prefix`: what each Secrets Store name starts with, for the deploy that binds them.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub secret_prefix: String,
    pub apps: Vec<SavedApp>,
}

/// Step 1's choices beyond the host; the default is the command as it was before the flags.
#[derive(Clone, Debug, Default)]
pub struct InitOpts {
    pub store: Option<String>,
    pub secret_prefix: String,
    pub mcp_origin: Option<String>,
}

/// The fields before `key_b` are slot A's (`_A`, `Rotate` slot 0), as `apps init` drew them; `apps rotate` adds slot
/// B's (`_B`, slot 1) and marks a value it took off the record retired, so `record` lists what the App holds now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedApp {
    pub slug: String,
    /// DER `SubjectPublicKeyInfo`, hex.
    pub public_key: String,
    /// The key's `AppKey.created`, ms since the epoch.
    pub key_created: u64,
    /// SHA-256 of the client secret, hex; `Graftyard MCP` only.
    pub client_secret_sha256: Option<String>,
    /// Slot A's `AppKey.id`: 1 from `apps init`, a new id once `apps rotate` draws slot A again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_a_id: Option<i64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub key_a_retired: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub client_secret_a_retired: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_b: Option<SavedKey>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_secret_b_sha256: Option<String>,
}

/// A key `apps rotate` drew: its `AppKey.id`, DER `SubjectPublicKeyInfo` in hex, and `AppKey.created`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedKey {
    pub id: i64,
    pub public_key: String,
    pub created: u64,
}

/// One planned command and the chain whose leader decides it.
#[derive(Clone, Debug, PartialEq)]
pub enum Planned {
    Authz(ChainId, AuthzCmd),
    Names(ChainId, NamesCmd),
}

impl Planned {
    pub(crate) fn names(op: NamesOp) -> Planned {
        let cmd = NamesCmd { cred: CredentialShard::NONE, op };
        Planned::Names(ChainId::Names(cmd.shard().expect("an App op names its shard")), cmd)
    }

    pub(crate) fn authz(op: AuthzOp) -> Planned {
        Planned::Authz(ChainId::Authz(install_account()), AuthzCmd { cred: CredentialShard::NONE, op })
    }

    pub(crate) fn request(&self, op: &str, note: &str) -> Value {
        match self {
            Planned::Authz(chain, cmd) => {
                json!({ "kind": "graftyard.authz.command", "chain": chain, "op": op, "cmd": cmd, "note": note })
            }
            Planned::Names(chain, cmd) => {
                json!({ "kind": "graftyard.names.command", "chain": chain, "op": op, "cmd": cmd, "note": note })
            }
        }
    }
}

pub(crate) fn check_host(host: &str) -> Res<()> {
    let ok = !host.is_empty() && host.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'.');
    if ok { Ok(()) } else { Err(format!("--host {host:?}: a bare hostname such as git.example.com")) }
}

pub(crate) fn check_prefix(p: &str) -> Res<()> {
    let ok = p.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_');
    if ok { Ok(()) } else { Err(format!("--secret-prefix {p:?}: letters, digits, '-' and '_' only")) }
}

/// An `https` origin with nothing after the host: `<origin>/callback` is the callback.
fn check_origin(o: &str) -> Res<()> {
    let ok = o.strip_prefix("https://").is_some_and(|h| check_host(h).is_ok());
    if ok { Ok(()) } else { Err(format!("--mcp-origin {o:?}: an https origin such as https://mcp.git.example.com")) }
}

/// `Graftyard MCP`'s callback: `graft-mcp`'s `/callback`, at `https://mcp.<host>` unless `--mcp-origin` moved it.
fn callback(saved: &Saved) -> String {
    match &saved.mcp_origin {
        Some(o) => format!("{o}/callback"),
        None => format!("https://mcp.{}/callback", saved.host),
    }
}

pub(crate) fn slug(s: &str) -> Slug {
    Slug::parse(s).expect("the table's slugs parse")
}

/// The two `ClaimSlug` commands, as the install account. Each answers `NamesOut::App(id)`.
pub fn claims() -> Vec<Planned> {
    APPS.iter().map(|a| Planned::names(NamesOp::ClaimSlug { slug: slug(a.slug), owner: install_account() })).collect()
}

/// The `AppRecord` of one App, from its claimed id and `apps.json`: every key and client secret hash it holds in a
/// slot `apps rotate` has not retired, slot A's first.
fn record(spec: &AppSpec, id: AppId, callback: &str, saved: &SavedApp) -> Res<AppRecord> {
    let bad = |f: &str| format!("{STATE}: {}'s {f} is not hex", spec.slug);
    let hash = |h: &str| -> Res<SecretHash> {
        unhex(h).and_then(|b| b.try_into().ok()).map(SecretHash).ok_or_else(|| bad("client secret hash"))
    };
    if saved.client_secret_sha256.is_some() != spec.mcp || (!spec.mcp && saved.client_secret_b_sha256.is_some()) {
        return Err(format!("{STATE}: {} has a client secret hash only if it is Graftyard MCP", spec.slug));
    }
    let mut client_secrets = smallvec![];
    if let Some(h) = saved.client_secret_sha256.as_deref().filter(|_| !saved.client_secret_a_retired) {
        client_secrets.push(hash(h)?);
    }
    if let Some(h) = &saved.client_secret_b_sha256 {
        client_secrets.push(hash(h)?);
    }
    let mut keys = smallvec![];
    if !saved.key_a_retired {
        let public = unhex(&saved.public_key).ok_or_else(|| bad("public_key"))?;
        // Key id 1 from `apps init`, as `tests/am1/rest/apps.mjs` writes it [inference].
        let id = DbId(saved.key_a_id.unwrap_or(1));
        keys.push(AppKey { id, public: RsaPublic(public.into()), created: Timestamp(saved.key_created) });
    }
    if let Some(k) = &saved.key_b {
        let public = unhex(&k.public_key).ok_or_else(|| bad("key_b"))?;
        keys.push(AppKey { id: DbId(k.id), public: RsaPublic(public.into()), created: Timestamp(k.created) });
    }
    Ok(AppRecord {
        id,
        slug: slug(spec.slug),
        name: spec.name.into(),
        client: ClientId::for_app(id),
        keys,
        permissions: PermissionSet(spec.permissions.iter().map(|(k, a)| ((*k).into(), *a)).collect()),
        events: smallvec![],
        webhook: None,
        webhook_secret: None,
        client_secrets,
        callbacks: if spec.mcp { smallvec![Url(callback.into())] } else { smallvec![] },
        public: true,
    })
}

/// Pure: every command after the slug claims, per App in the table's order. `ids` are the claims' answers in the
/// same order: `Graftyard MCP`, then `graftyard-insights`.
pub fn register_commands(saved: &Saved, ids: [AppId; 2]) -> Res<Vec<(String, Planned)>> {
    check_host(&saved.host)?;
    if let Some(o) = &saved.mcp_origin {
        check_origin(o)?;
    }
    let owner = install_account();
    let mut out = Vec::new();
    for (spec, id) in APPS.iter().zip(ids) {
        let s = saved.apps.iter().find(|a| a.slug == spec.slug).ok_or_else(|| format!("{STATE}: no {}", spec.slug))?;
        let rec = record(spec, id, &callback(saved), s)?;
        let client = rec.client;
        let tag = |op: &str| format!("{op} ({})", spec.slug);
        out.push((tag("PutApp"), Planned::authz(AuthzOp::PutApp { record: Box::new(rec) })));
        out.push((tag("RegisterApp"), Planned::names(NamesOp::RegisterApp { app: id, owner })));
        out.push((tag("RegisterClient"), Planned::names(NamesOp::RegisterClient { client, owner, app: Some(id) })));
        if spec.mcp {
            let row = AgentApp { app: id, kind: AgentKind::Mcp, confine: None };
            out.push((tag("PutAgentApp"), Planned::authz(AuthzOp::PutAgentApp(row))));
        }
    }
    Ok(out)
}

pub(crate) fn write_new(path: &Path, text: &str, mode: u32) -> Res<()> {
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    f.write_all(text.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))
}

pub(crate) fn write_requests(path: &Path, v: &[Value]) -> Res<()> {
    std::fs::write(path, serde_json::to_string_pretty(v).expect("json") + "\n")
        .map_err(|e| format!("{}: {e}", path.display()))
}

pub fn init(config: &Path, host: &str, opts: &InitOpts, out: &Path) -> Res<()> {
    let t = InstallToml::load(config)?;
    init_with(&Cf::from_env(&t.account)?, &t, host, opts, out)
}

fn init_with(cf: &Cf, t: &InstallToml, host: &str, opts: &InitOpts, out: &Path) -> Res<()> {
    check_host(host)?;
    check_prefix(&opts.secret_prefix)?;
    if let Some(o) = &opts.mcp_origin {
        check_origin(o)?;
    }
    let state = out.join(STATE);
    if state.exists() {
        return Err(format!(
            "{} exists: the Apps' keys are drawn once; run with --app-ids to write the registration",
            state.display()
        ));
    }
    std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    // The install's store, as `graftyard genesis` names it (`cli/src/genesis.rs`), unless `--store` names one.
    let (store_name, store) = match &opts.store {
        Some(id) => (format!("store {id}"), id.clone()),
        None => {
            let name = format!("graft-ops-{}", t.install.to_ascii_lowercase());
            let id = cf.store(&name)?;
            (name, id)
        }
    };
    let name = |n: &str| format!("{}{n}", opts.secret_prefix);
    let created = now().0;
    let mut apps = Vec::new();
    for spec in &APPS {
        let key = RsaPrivateKey::new(&mut rsa::rand_core::OsRng, 2048).map_err(|e| format!("RSA keygen: {e}"))?;
        let pem = key.to_pkcs8_pem(LineEnding::LF).map_err(|e| format!("PKCS#8: {e}"))?;
        let der = key.to_public_key().to_public_key_der().map_err(|e| format!("SPKI: {e}"))?;
        let comment = format!("graftyard apps init: the {} App's RS256 key, PKCS#8 PEM", spec.slug);
        cf.put_secret(&store, &name(spec.key_secret), &pem, &comment)?;
        println!("  {}: written to Secrets Store {store_name} ({store}); no copy kept", name(spec.key_secret));
        let client_secret_sha256 = if spec.mcp {
            // 40 hex characters, as GitHub's client secrets are [inference].
            let secret = hex(&random::<20>());
            let n = name(MCP_CLIENT_SECRET);
            cf.put_secret(&store, &n, &secret, "graftyard apps init: Graftyard MCP's client secret")?;
            println!("  {n}: written to Secrets Store {store_name}");
            Some(hex(&secret_hash(&secret).0))
        } else {
            None
        };
        apps.push(SavedApp {
            slug: spec.slug.into(),
            public_key: hex(der.as_bytes()),
            key_created: created,
            client_secret_sha256,
            key_a_id: None,
            key_a_retired: false,
            client_secret_a_retired: false,
            key_b: None,
            client_secret_b_sha256: None,
        });
    }
    let seal = hex(&random::<32>());
    let n = name(MCP_SEAL_KEY);
    cf.put_secret(&store, &n, &seal, "graftyard apps init: graft-mcp's AES-256-GCM sealing key, hex")?;
    println!("  {n}: written to Secrets Store {store_name}");
    let saved = Saved {
        host: host.into(),
        mcp_origin: opts.mcp_origin.clone(),
        secret_prefix: opts.secret_prefix.clone(),
        apps,
    };
    write_new(&state, &(serde_json::to_string_pretty(&saved).expect("json") + "\n"), 0o644)?;
    let note = "Commit as the operator on `chain`. The answer, `NamesOut::App(id)`, is the App's id.";
    let reqs: Vec<Value> =
        claims().iter().zip(&APPS).map(|(p, a)| p.request(&format!("ClaimSlug ({})", a.slug), note)).collect();
    let claims_path = out.join(CLAIMS);
    write_requests(&claims_path, &reqs)?;
    println!("wrote {} (public keys and the client secret's hash only)", state.display());
    println!(
        "send the two ClaimSlug requests in {} with `graftyard import send`, then run `graftyard apps init \
         --app-ids <graftyard-mcp id>,<graftyard-insights id> --out {}`",
        claims_path.display(),
        out.display()
    );
    Ok(())
}

pub fn register(out: &Path, ids: &[i64]) -> Res<()> {
    let [mcp, insights] = ids else {
        return Err("--app-ids takes two ids: graftyard-mcp's, then graftyard-insights'".into());
    };
    let state = out.join(STATE);
    let text = std::fs::read_to_string(&state)
        .map_err(|e| format!("{}: {e} (run `graftyard apps init --host <host>` first)", state.display()))?;
    let saved: Saved = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", state.display()))?;
    let cmds = register_commands(&saved, [AppId(DbId(*mcp)), AppId(DbId(*insights))])?;
    let note = "Commit as the operator on `chain`, in this file's order: each step reads the one before it.";
    let reqs: Vec<Value> = cmds.iter().map(|(op, p)| p.request(op, note)).collect();
    let path = out.join(REGISTER);
    write_requests(&path, &reqs)?;
    println!(
        "wrote {} commands to {}: graftyard-mcp is App {mcp}, graftyard-insights App {insights}",
        reqs.len(),
        path.display()
    );
    Ok(())
}

/// What `apps rotate` rotates: DESIGN's Rotation runbook rows `McpAppKey`, `McpClientSecret` and `InsightsAppKey`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rotated {
    McpAppKey,
    McpClientSecret,
    InsightsAppKey,
}

impl Rotated {
    pub fn parse(s: &str) -> Res<Rotated> {
        match s {
            "McpAppKey" => Ok(Rotated::McpAppKey),
            "McpClientSecret" => Ok(Rotated::McpClientSecret),
            "InsightsAppKey" => Ok(Rotated::InsightsAppKey),
            _ => Err(format!("--secret {s:?}: McpAppKey, McpClientSecret, or InsightsAppKey")),
        }
    }

    fn slug(self) -> &'static str {
        if self == Rotated::InsightsAppKey { "graftyard-insights" } else { "graftyard-mcp" }
    }

    /// Slot A's Secrets Store name before the prefix; slot B's ends `_B`.
    fn slot_a(self) -> &'static str {
        match self {
            Rotated::McpAppKey => MCP_APP_KEY,
            Rotated::McpClientSecret => MCP_CLIENT_SECRET,
            Rotated::InsightsAppKey => INSIGHTS_APP_KEY,
        }
    }

    /// `graft-ops`' `slots` key for it (`workers/ops/deploy.mjs`).
    fn slots_key(self) -> &'static str {
        self.slot_a().strip_suffix("_A").expect("slot A names end in _A")
    }
}

const ROTATE: &str = "apps-rotate.request.json";

/// Pure: stages `value` (the new key's DER `SubjectPublicKeyInfo` in hex, or the new client secret's SHA-256 in hex) in
/// `slot` of `secret`'s App, or with `retire` takes the other slot's value off. Errors when the slot already holds a
/// staged value, or `retire` would leave the App with none.
pub fn rotate_saved(saved: &mut Saved, secret: Rotated, slot: u8, value: Option<&str>, created: u64) -> Res<()> {
    let app =
        saved.apps.iter_mut().find(|a| a.slug == secret.slug()).ok_or(format!("{STATE}: no {}", secret.slug()))?;
    let next_id = 1 + app_key_ids(app).into_iter().max().unwrap_or(1);
    match (secret, slot, value) {
        (Rotated::McpClientSecret, 0, Some(h)) => {
            if !app.client_secret_a_retired {
                return Err("slot A's client secret is still listed: retire it first (--retire --slot 1)".into());
            }
            app.client_secret_sha256 = Some(h.into());
            app.client_secret_a_retired = false;
        }
        (Rotated::McpClientSecret, 1, Some(h)) => {
            if app.client_secret_b_sha256.is_some() {
                return Err("slot B's client secret is already staged: retire it first (--retire --slot 0)".into());
            }
            app.client_secret_b_sha256 = Some(h.into());
        }
        (Rotated::McpClientSecret, 1, None) => {
            if app.client_secret_b_sha256.is_none() {
                return Err("slot B holds no client secret: stage it first".into());
            }
            app.client_secret_a_retired = true;
        }
        (Rotated::McpClientSecret, 0, None) => {
            if app.client_secret_a_retired {
                return Err("slot A holds no client secret".into());
            }
            app.client_secret_b_sha256 = None;
        }
        (_, 0, Some(k)) => {
            if !app.key_a_retired {
                return Err("slot A's key is still listed: retire it first (--retire --slot 1)".into());
            }
            let id = next_id;
            app.public_key = k.into();
            app.key_created = created;
            app.key_a_id = Some(id);
            app.key_a_retired = false;
        }
        (_, 1, Some(k)) => {
            if app.key_b.is_some() {
                return Err("slot B's key is already staged: retire it first (--retire --slot 0)".into());
            }
            let id = next_id;
            app.key_b = Some(SavedKey { id, public_key: k.into(), created });
        }
        (_, 1, None) => {
            if app.key_b.is_none() {
                return Err("slot B holds no key: stage it first".into());
            }
            app.key_a_retired = true;
        }
        (_, 0, None) => {
            if app.key_a_retired {
                return Err("slot A holds no key".into());
            }
            app.key_b = None;
        }
        (_, s, _) => return Err(format!("--slot {s}: 0 (A) or 1 (B)")),
    }
    Ok(())
}

/// Every `AppKey.id` the App's keys have held, so a new one never reuses an id.
fn app_key_ids(app: &SavedApp) -> Vec<i64> {
    let mut ids = vec![app.key_a_id.unwrap_or(1)];
    ids.extend(app.key_b.as_ref().map(|k| k.id));
    ids
}

/// `graftyard apps rotate` (DESIGN's Rotation runbook rows `McpAppKey`, `McpClientSecret`, `InsightsAppKey`):
/// - Without `--retire`: draws a new RSA-2048 key (or a client secret) for `slot`, writes it to the install's store as
///   `<prefix><NAME>_A` or `_B` and nowhere else, records its public half (or hash) in `apps.json`, and writes the
///   `PutApp` whose record lists both slots' values. Commit it with `import send`, then sign `Rotate { secret, slot }`.
/// - With `--retire`: once the `Rotate` switched to `slot`, writes the `PutApp` that takes the other slot's value off
///   the App; DESIGN waits 24 h after the switch first. The other slot's secret stays in the store until the next
///   rotation overwrites it.
///
/// `app_id` is the App's id from `apps init --app-ids`; `store` the Secrets Store `apps init --store` named, if it did.
#[derive(Clone, Copy)]
pub struct RotateArgs<'a> {
    pub out: &'a Path,
    pub secret: Rotated,
    pub slot: u8,
    pub retire: bool,
    pub app_id: i64,
    pub store: Option<&'a str>,
}

pub fn rotate(config: &Path, a: &RotateArgs<'_>) -> Res<()> {
    let RotateArgs { out, secret, slot, retire, app_id, .. } = *a;
    let state = out.join(STATE);
    let text = std::fs::read_to_string(&state)
        .map_err(|e| format!("{}: {e} (the folder `apps init` wrote it to)", state.display()))?;
    let mut saved: Saved = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", state.display()))?;
    if retire {
        rotate_saved(&mut saved, secret, slot, None, 0)?;
        return rotate_write(&saved, out, secret, app_id, "retired the other slot's value");
    }
    let t = InstallToml::load(config)?;
    let cf = Cf::from_env(&t.account)?;
    rotate_with(&cf, &t, &mut saved, a)
}

/// `rotate`'s draw, into the store `apps init` used: `--store`, else the install's `graft-ops-<install>`, under the
/// prefix `apps.json` records.
fn rotate_with(cf: &Cf, t: &InstallToml, saved: &mut Saved, a: &RotateArgs<'_>) -> Res<()> {
    let RotateArgs { out, secret, slot, app_id, .. } = *a;
    let letter = match slot {
        0 => 'A',
        1 => 'B',
        s => return Err(format!("--slot {s}: 0 (A) or 1 (B)")),
    };
    let name = format!("{}{}_{letter}", saved.secret_prefix, secret.slots_key());
    let store = match a.store {
        Some(s) => s.to_owned(),
        None => cf.store(&format!("graft-ops-{}", t.install.to_ascii_lowercase()))?,
    };
    // Checked before the draw, so a refused slot writes nothing to the store.
    rotate_saved(&mut saved.clone(), secret, slot, Some(""), 0)?;
    let created = now().0;
    let (value, listed) = match secret {
        Rotated::McpClientSecret => {
            let v = hex(&random::<20>());
            let h = hex(&secret_hash(&v).0);
            (v, h)
        }
        _ => {
            let key = RsaPrivateKey::new(&mut rsa::rand_core::OsRng, 2048).map_err(|e| format!("RSA keygen: {e}"))?;
            let pem = key.to_pkcs8_pem(LineEnding::LF).map_err(|e| format!("PKCS#8: {e}"))?;
            let der = key.to_public_key().to_public_key_der().map_err(|e| format!("SPKI: {e}"))?;
            (pem.to_string(), hex(der.as_bytes()))
        }
    };
    rotate_saved(saved, secret, slot, Some(&listed), created)?;
    let comment = format!("graftyard apps rotate: {}'s {secret:?}, slot {letter}", secret.slug());
    cf.put_secret(&store, &name, &value, &comment)?;
    println!("  {name}: written to Secrets Store {store}; no copy kept");
    rotate_write(saved, out, secret, app_id, &format!("staged slot {letter}"))?;
    println!(
        "bind both slots before the Rotate: \"slots\": {{\"{}\": [\"{}{}\", \"{}{}_B\"]}} in graft-ops' executor file{}",
        secret.slots_key(),
        saved.secret_prefix,
        secret.slot_a(),
        saved.secret_prefix,
        secret.slots_key(),
        if secret == Rotated::McpClientSecret { ", and graft-mcp's --client-secret-b" } else { "" }
    );
    Ok(())
}

/// Writes the `PutApp` for `secret`'s App from `saved`, then `apps.json`, so a lost request file is written again by
/// `apps init --app-ids` from the same state.
fn rotate_write(saved: &Saved, out: &Path, secret: Rotated, app_id: i64, did: &str) -> Res<()> {
    let spec = APPS.iter().find(|a| a.slug == secret.slug()).expect("both Apps are in the table");
    let s = saved.apps.iter().find(|a| a.slug == spec.slug).ok_or_else(|| format!("{STATE}: no {}", spec.slug))?;
    let rec = record(spec, AppId(DbId(app_id)), &callback(saved), s)?;
    let (keys, secrets) = (rec.keys.len(), rec.client_secrets.len());
    let note = "Commit as the operator with `graftyard import send`: the record lists every value the App holds now.";
    let req =
        Planned::authz(AuthzOp::PutApp { record: Box::new(rec) }).request(&format!("PutApp ({})", spec.slug), note);
    let path = out.join(ROTATE);
    write_requests(&path, &[req])?;
    std::fs::write(out.join(STATE), serde_json::to_string_pretty(saved).expect("json") + "\n")
        .map_err(|e| format!("{STATE}: {e}"))?;
    println!(
        "{did}: wrote {} ({} lists {keys} keys and {secrets} client secrets); send it with `graftyard import send`",
        path.display(),
        spec.slug
    );
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};

    use graftyard_identity::{AccountKind, AuthzFold, IdBlock, IdentityDep, NameKey, NamesFold, NamesOut, name_shard};
    use graftyard_raft::{Command, Fold};
    use graftyard_types::NameShard;
    use rsa::RsaPublicKey;
    use rsa::pkcs8::{DecodePrivateKey as _, DecodePublicKey as _};

    use super::*;
    use crate::config::mint_install;
    use crate::genesis::tests::serve;

    pub(crate) fn install() -> InstallToml {
        InstallToml {
            install: mint_install().to_string(),
            account: "be2a".into(),
            zone: "git.acme.example".into(),
            customer_key: graftyard_release::public_key(&[9; 32]).hex(),
            evaluation: false,
            mode: None,
            genesis: None,
            sites: Vec::new(),
            rtt: Vec::new(),
            default_placement: None,
        }
    }

    /// Runs step 1 against a Secrets Store stub whose stores are `st0` (`other`) and `st1` (the install's). Returns
    /// the output folder and every secret POSTed, by name, with the path it went to.
    fn step_one(opts: &InitOpts) -> (std::path::PathBuf, BTreeMap<String, (String, String)>) {
        let out = std::env::temp_dir().join(format!("graftyard-apps-{}", hex(&random::<6>())));
        let t = install();
        let store = format!("graft-ops-{}", t.install.to_ascii_lowercase());
        let posted = Arc::new(Mutex::new(BTreeMap::new()));
        let log = posted.clone();
        // One store lookup unless --store named it, then a search and a create for each of the four secrets.
        let (url, _rx) = serve(if opts.store.is_some() { 8 } else { 9 }, move |s| {
            let (m, path) = (s.line.split(' ').next().unwrap(), s.line.split(' ').nth(1).unwrap());
            let path = path.strip_prefix("/accounts/be2a").unwrap().to_string();
            let ok = |r: Value| (200, json!({ "success": true, "result": r }).to_string());
            match (m, path.as_str()) {
                ("GET", "/secrets_store/stores") => {
                    // `step_one` serves 8 requests with `--store`, so a lookup there would starve a secret's.
                    ok(json!([{ "id": "st0", "name": "other" }, { "id": "st1", "name": store }]))
                }
                ("GET", p) if p.contains("/secrets?search=") => ok(json!([])),
                ("POST", p) if p.ends_with("/secrets") => {
                    let v: Value = serde_json::from_slice(&s.body).unwrap();
                    let name = v[0]["name"].as_str().unwrap().to_string();
                    log.lock().unwrap().insert(name, (path.clone(), v[0]["value"].as_str().unwrap().to_string()));
                    ok(json!([{ "id": "x" }]))
                }
                _ => (404, json!({ "success": false, "errors": [{ "code": 1, "message": path }] }).to_string()),
            }
        });
        init_with(&Cf::with(&url, "be2a", "t"), &t, "git.acme.example", opts, &out).unwrap();
        let posted = posted.lock().unwrap().clone();
        (out, posted)
    }

    pub(crate) fn files(dir: &Path) -> Vec<(std::path::PathBuf, String)> {
        std::fs::read_dir(dir)
            .unwrap()
            .map(|e| {
                let p = e.unwrap().path();
                let text = std::fs::read_to_string(&p).unwrap();
                (p, text)
            })
            .collect()
    }

    #[test]
    fn init_stores_four_secrets_in_the_install_store_and_writes_none_of_them_to_disk() {
        let (out, posted) = step_one(&InitOpts::default());
        let names: Vec<&str> = posted.keys().map(String::as_str).collect();
        assert_eq!(names, ["INSIGHTS_APP_KEY_A", "MCP_APP_KEY_A", "MCP_CLIENT_SECRET_A", "MCP_SEAL_KEY_A"]);
        for (name, (path, _)) in &posted {
            assert_eq!(path, "/secrets_store/stores/st1/secrets", "{name} went to the install's store");
        }
        let v = |n: &str| posted[n].1.as_str();
        for k in [MCP_APP_KEY, INSIGHTS_APP_KEY] {
            assert!(v(k).starts_with("-----BEGIN PRIVATE KEY-----"), "{k} is PKCS#8 PEM");
            RsaPrivateKey::from_pkcs8_pem(v(k)).unwrap();
        }
        assert_ne!(v(MCP_APP_KEY), v(INSIGHTS_APP_KEY), "each App has its own key");
        assert!(v(MCP_CLIENT_SECRET).len() == 40 && unhex(v(MCP_CLIENT_SECRET)).is_some());
        assert!(v(MCP_SEAL_KEY).len() == 64 && unhex(v(MCP_SEAL_KEY)).is_some());
        // No secret, nor any line of a key's PEM body, in anything written under --out.
        let written = files(&out);
        let mut names: Vec<String> =
            written.iter().map(|(p, _)| p.file_name().unwrap().to_string_lossy().into()).collect();
        names.sort();
        assert_eq!(names, [CLAIMS, STATE]);
        for (p, text) in &written {
            for (name, (_, value)) in &posted {
                assert!(!text.contains(value.as_str()), "{name} in {}", p.display());
                for line in value.lines().filter(|l| !l.starts_with("-----")) {
                    assert!(!text.contains(line), "a line of {name} in {}", p.display());
                }
            }
        }
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(std::fs::metadata(out.join(STATE)).unwrap().permissions().mode() & 0o777, 0o644);
        // The claims: one per App, as the install account, each on its slug's shard.
        let reqs: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(out.join(CLAIMS)).unwrap()).unwrap();
        assert_eq!(reqs.len(), 2);
        for (r, a) in reqs.iter().zip(&APPS) {
            let cmd: NamesCmd = serde_json::from_value(r["cmd"].clone()).unwrap();
            assert_eq!(cmd.op, NamesOp::ClaimSlug { slug: slug(a.slug), owner: install_account() });
            assert!(cmd.cred.is_operator());
            let chain = ChainId::Names(name_shard(&NameKey::AppSlug(slug(a.slug))));
            assert_eq!((r["kind"].as_str(), &r["chain"]), (Some("graftyard.names.command"), &json!(chain)));
        }
        // A rerun refuses before it draws or writes anything: the stub served its nine requests and is gone.
        let cf = Cf::with("http://127.0.0.1:9", "be2a", "t");
        let again = init_with(&cf, &install(), "git.acme.example", &InitOpts::default(), &out);
        assert!(again.unwrap_err().contains("apps.json exists"));
        std::fs::remove_dir_all(&out).unwrap();
    }

    /// Decides `cmd` as its leader does and applies its events.
    fn decide<C: Command<Dep = IdentityDep>>(fold: &mut C::Fold, cmd: &C, deps: &[(ChainId, IdentityDep)]) -> C::Out {
        let s = fold.scratch();
        let (evs, out) = cmd.decide(&s, deps).unwrap_or_else(|e| panic!("{e:?}"));
        drop(s);
        for e in &evs {
            fold.apply(e);
        }
        out
    }

    /// The install account's `Authz` leader and every `Names` shard leader, each given exactly the folds its
    /// command's `deps` name, as a leader reads them through `fresh`.
    pub(crate) struct Leaders {
        pub(crate) names: BTreeMap<NameShard, NamesFold>,
        pub(crate) authz: AuthzFold,
    }

    impl Leaders {
        fn shard(&mut self, s: NameShard) -> &mut NamesFold {
            self.names.entry(s).or_insert_with(|| {
                let mut f = NamesFold::new(s);
                // A distinct id block per shard, as `Ids` leases them.
                f.apply_id_block(IdBlock::whole(0, 10 + u32::from(s.0)).unwrap());
                f
            })
        }

        fn deps(&mut self, chains: &[ChainId]) -> Vec<(ChainId, IdentityDep)> {
            let deps = chains.iter().map(|c| match *c {
                ChainId::Names(s) => (*c, IdentityDep::Names(self.shard(s).clone())),
                ChainId::Authz(a) if a == install_account() => (*c, IdentityDep::Authz(self.authz.clone())),
                other => panic!("an unexpected dep {other}"),
            });
            deps.collect()
        }

        pub(crate) fn names(&mut self, cmd: &NamesCmd) -> NamesOut {
            let s = cmd.shard().expect("a keyed op");
            let chains = cmd.deps(self.shard(s));
            let d = self.deps(&chains);
            decide(self.shard(s), cmd, &d)
        }

        pub(crate) fn authz(&mut self, cmd: &AuthzCmd) {
            let chains = cmd.deps(&self.authz);
            let d = self.deps(&chains);
            decide(&mut self.authz, cmd, &d);
        }
    }

    /// Step 1, the claims committed for their answers, then step 2, whose every command commits in file order on the
    /// chain the request names and leaves records that match what Secrets Store holds.
    #[test]
    fn app_ids_write_a_registration_that_commits_and_matches_the_stored_secrets() {
        let (out, posted) = step_one(&InitOpts::default());
        let mut l = Leaders { names: BTreeMap::new(), authz: AuthzFold::new(install_account()) };
        // `install --genesis` opens the install account's chain.
        l.authz(&AuthzCmd {
            cred: CredentialShard::NONE,
            op: AuthzOp::Open { kind: AccountKind::Org, enterprise: None },
        });
        let chain = |r: &Value| -> ChainId { serde_json::from_value(r["chain"].clone()).unwrap() };
        let claims: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(out.join(CLAIMS)).unwrap()).unwrap();
        let mut ids = Vec::new();
        for r in &claims {
            let cmd: NamesCmd = serde_json::from_value(r["cmd"].clone()).unwrap();
            let NamesOut::App(id) = l.names(&cmd) else { panic!("an App id") };
            ids.push(id);
        }
        let (mcp, insights) = (ids[0], ids[1]);
        assert_ne!(mcp, insights);
        register(&out, &[mcp.0.0, insights.0.0]).unwrap();
        assert!(register(&out, &[mcp.0.0]).is_err(), "two ids");

        let reqs: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(out.join(REGISTER)).unwrap()).unwrap();
        let ops: Vec<&str> = reqs.iter().map(|r| r["op"].as_str().unwrap()).collect();
        assert_eq!(
            ops,
            [
                "PutApp (graftyard-mcp)",
                "RegisterApp (graftyard-mcp)",
                "RegisterClient (graftyard-mcp)",
                "PutAgentApp (graftyard-mcp)",
                "PutApp (graftyard-insights)",
                "RegisterApp (graftyard-insights)",
                "RegisterClient (graftyard-insights)",
            ]
        );
        let mut records = BTreeMap::new();
        let mut agent_rows = Vec::new();
        for r in &reqs {
            match r["kind"].as_str().unwrap() {
                "graftyard.authz.command" => {
                    assert_eq!(chain(r), ChainId::Authz(install_account()));
                    let cmd: AuthzCmd = serde_json::from_value(r["cmd"].clone()).unwrap();
                    match &cmd.op {
                        AuthzOp::PutApp { record } => {
                            records.insert(record.id, (**record).clone());
                        }
                        AuthzOp::PutAgentApp(row) => agent_rows.push(row.clone()),
                        op => panic!("{op:?}"),
                    }
                    l.authz(&cmd);
                }
                "graftyard.names.command" => {
                    let cmd: NamesCmd = serde_json::from_value(r["cmd"].clone()).unwrap();
                    assert_eq!(chain(r), ChainId::Names(cmd.shard().unwrap()), "on its key's shard");
                    if let NamesOp::RegisterClient { client, app, .. } = &cmd.op {
                        assert_eq!(Some(*client), app.map(ClientId::for_app));
                    }
                    l.names(&cmd);
                }
                k => panic!("{k}"),
            }
        }
        // The rows the leaders hold.
        use graftyard_identity::{AuthzRead as _, NamesRead as _};
        let (names, authz) = (&l.names, &l.authz);
        assert_eq!(authz.agent_app(mcp).map(|a| a.kind), Some(AgentKind::Mcp));
        assert_eq!(authz.agent_app(insights), None, "graftyard-insights is not an AgentApp");
        assert_eq!(agent_rows, [AgentApp { app: mcp, kind: AgentKind::Mcp, confine: None }]);
        for id in [mcp, insights] {
            let f = &names[&name_shard(&NameKey::Client(ClientId::for_app(id)))];
            assert!(f.client(&ClientId::for_app(id)).is_some());
            assert_eq!(names[&name_shard(&NameKey::App(id))].app_owner(id), Some(install_account()));
        }
        // The records: MCP's secret hash and keys are what Secrets Store holds.
        let m = &records[&mcp];
        assert_eq!(&*m.name, "Graftyard MCP");
        assert_eq!(m.client_secrets.as_slice(), [secret_hash(&posted[MCP_CLIENT_SECRET].1)]);
        assert_eq!(m.callbacks.as_slice(), [Url("https://mcp.git.acme.example/callback".into())]);
        assert_eq!(m.permissions.0.get("contents"), Some(&Access::Write));
        let i = &records[&insights];
        assert!(i.client_secrets.is_empty() && i.callbacks.is_empty());
        assert_eq!(i.permissions.0.get("checks"), Some(&Access::Write));
        assert_eq!(i.permissions.0.get("contents"), None);
        for (rec, secret) in [(m, MCP_APP_KEY), (i, INSIGHTS_APP_KEY)] {
            assert_eq!((rec.client, rec.public, rec.keys.len()), (ClientId::for_app(rec.id), true, 1));
            let public = RsaPublicKey::from_public_key_der(&rec.keys[0].public.0).unwrap();
            let private = RsaPrivateKey::from_pkcs8_pem(&posted[secret].1).unwrap();
            assert_eq!(public, private.to_public_key(), "{} signs with the key {secret} holds", rec.slug.as_str());
        }
        // LF-11: the insights consumer reads `INSIGHTS_APP_KEY_A` as the site scripts do (`workers/site/src/insights.rs`,
        // `app_jwt`) and its App JWT passes the edge's check against the record, so insights need no agents account.
        let key = graftyard_actions::oidc::parse_key(&posted[INSIGHTS_APP_KEY].1).unwrap();
        let now = graftyard_types::Timestamp(1_800_000_000_000);
        let jwt = graftyard_identity::appauth::sign_app_jwt(&key, insights, now);
        assert_eq!(graftyard_identity::appauth::verify_app_jwt(&jwt, i, now), Ok(insights));
        assert!(graftyard_identity::appauth::verify_app_jwt(&jwt, m, now).is_err(), "not MCP's key");
        std::fs::remove_dir_all(&out).unwrap();
    }
    /// M8-WP12, `apps rotate`: two full rotations of each secret through the leaders' own `decide`. Each staging writes
    /// one secret, to the slot's name and nowhere else, and a `PutApp` that commits and lists the old value and the new;
    /// each retire's `PutApp` lists only the new one. The probe `graft-ops` runs before its switch (`app_lists`'s rule: a
    /// key whose public half, or a secret whose hash, the record lists) holds for the new value, and the old one stops
    /// verifying once retired. A second staging before the retire refuses before it draws anything.
    #[test]
    fn rotate_stages_each_slot_in_turn_and_retire_takes_the_old_value_off() {
        use graftyard_identity::AuthzRead as _;
        use graftyard_identity::appauth::{client_secret_ok, sign_app_jwt, verify_app_jwt};
        let opts = InitOpts { secret_prefix: "p-".into(), ..InitOpts::default() };
        let (out, posted) = step_one(&opts);
        let mut l = Leaders { names: BTreeMap::new(), authz: AuthzFold::new(install_account()) };
        l.authz(&AuthzCmd {
            cred: CredentialShard::NONE,
            op: AuthzOp::Open { kind: AccountKind::Org, enterprise: None },
        });
        let claims: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(out.join(CLAIMS)).unwrap()).unwrap();
        let ids: Vec<AppId> = claims
            .iter()
            .map(|r| match l.names(&serde_json::from_value(r["cmd"].clone()).unwrap()) {
                NamesOut::App(id) => id,
                o => panic!("{o:?}"),
            })
            .collect();
        register(&out, &[ids[0].0.0, ids[1].0.0]).unwrap();
        let reqs: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(out.join(REGISTER)).unwrap()).unwrap();
        for r in &reqs {
            match r["kind"].as_str().unwrap() {
                "graftyard.authz.command" => l.authz(&serde_json::from_value(r["cmd"].clone()).unwrap()),
                _ => {
                    l.names(&serde_json::from_value(r["cmd"].clone()).unwrap());
                }
            }
        }
        let t = install();
        let at = graftyard_types::Timestamp(now().0);
        // Commits the request file's one PutApp, as `import send` does, and returns the App's record after it.
        let commit = |l: &mut Leaders, app: AppId| {
            let reqs: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(out.join(ROTATE)).unwrap()).unwrap();
            assert_eq!(reqs.len(), 1);
            let cmd: AuthzCmd = serde_json::from_value(reqs[0]["cmd"].clone()).unwrap();
            assert!(matches!(cmd.op, AuthzOp::PutApp { .. }));
            l.authz(&cmd);
            l.authz.app(app).unwrap().clone()
        };
        // One staging against a Secrets Store stub that serves the slot's search and its POST: the value written.
        let stage = |secret: Rotated, slot: u8, app: AppId| -> (String, String) {
            let stored = Arc::new(Mutex::new(Vec::new()));
            let log = stored.clone();
            let (url, _rx) = serve(2, move |s| {
                let ok = |r: Value| (200, json!({ "success": true, "result": r }).to_string());
                if s.line.starts_with("GET") {
                    return ok(json!([]));
                }
                let v: Value = serde_json::from_slice(&s.body).unwrap();
                log.lock().unwrap().push((s.line.split(' ').nth(1).unwrap().to_string(), v[0].clone()));
                ok(json!([{ "id": "x" }]))
            });
            let text = std::fs::read_to_string(out.join(STATE)).unwrap();
            let mut saved: Saved = serde_json::from_str(&text).unwrap();
            let a = RotateArgs { out: &out, secret, slot, retire: false, app_id: app.0.0, store: Some("st1") };
            rotate_with(&Cf::with(&url, "be2a", "t"), &t, &mut saved, &a).unwrap();
            let stored = stored.lock().unwrap().clone();
            assert_eq!(stored.len(), 1, "one secret written");
            (stored[0].1["name"].as_str().unwrap().into(), stored[0].1["value"].as_str().unwrap().into())
        };
        let retire = |secret: Rotated, slot: u8, app: AppId| {
            let a = RotateArgs { out: &out, secret, slot, retire: true, app_id: app.0.0, store: None };
            rotate(Path::new("/nonexistent/install.toml"), &a).unwrap();
        };
        let (mcp, insights) = (ids[0], ids[1]);
        for (secret, app, a_name) in
            [(Rotated::McpAppKey, mcp, "p-MCP_APP_KEY_A"), (Rotated::InsightsAppKey, insights, "p-INSIGHTS_APP_KEY_A")]
        {
            let jwt_ok = |rec: &AppRecord, pem: &str| {
                verify_app_jwt(&sign_app_jwt(&RsaPrivateKey::from_pkcs8_pem(pem).unwrap(), app, at), rec, at).is_ok()
            };
            let mut old = posted[a_name].1.clone();
            for (slot, name) in [(1, format!("{}_B", a_name.strip_suffix("_A").unwrap())), (0, a_name.to_string())] {
                let (n, new) = stage(secret, slot, app);
                assert_eq!(n, name);
                let rec = commit(&mut l, app);
                assert_eq!(rec.keys.len(), 2, "{secret:?} slot {slot}: both keys before the switch");
                assert!(jwt_ok(&rec, &old) && jwt_ok(&rec, &new), "{secret:?} slot {slot}: either key verifies");
                let file = std::fs::read_to_string(out.join(ROTATE)).unwrap();
                for line in new.lines().filter(|l| !l.starts_with("-----")) {
                    assert!(!file.contains(line), "a line of the new key in the request file");
                }
                // A second staging of the same slot refuses before any call (the stub is gone).
                let text = std::fs::read_to_string(out.join(STATE)).unwrap();
                let mut saved: Saved = serde_json::from_str(&text).unwrap();
                let a = RotateArgs { out: &out, secret, slot, retire: false, app_id: app.0.0, store: Some("st1") };
                assert!(rotate_with(&Cf::with("http://127.0.0.1:9", "be2a", "t"), &t, &mut saved, &a).is_err());
                retire(secret, slot, app);
                let rec = commit(&mut l, app);
                assert_eq!(rec.keys.len(), 1, "{secret:?} slot {slot}: one key after the retire");
                assert!(jwt_ok(&rec, &new) && !jwt_ok(&rec, &old), "{secret:?} slot {slot}: only the new key verifies");
                let ids: Vec<i64> = l.authz.app(app).unwrap().keys.iter().map(|k| k.id.0).collect();
                assert_eq!(ids, [if slot == 1 { 2 } else { 3 }], "a new key never reuses an id");
                old = new;
            }
        }
        // The client secret: the MCP record keeps its key through it, and the other App is untouched.
        let mut old = posted["p-MCP_CLIENT_SECRET_A"].1.clone();
        for (slot, name) in [(1, "p-MCP_CLIENT_SECRET_B"), (0, "p-MCP_CLIENT_SECRET_A")] {
            let (n, new) = stage(Rotated::McpClientSecret, slot, mcp);
            assert_eq!(n, name);
            let rec = commit(&mut l, mcp);
            assert!(client_secret_ok(&rec.client_secrets, &old) && client_secret_ok(&rec.client_secrets, &new));
            retire(Rotated::McpClientSecret, slot, mcp);
            let rec = commit(&mut l, mcp);
            assert!(client_secret_ok(&rec.client_secrets, &new) && !client_secret_ok(&rec.client_secrets, &old));
            assert_eq!((rec.client_secrets.len(), rec.keys.len()), (1, 1));
            old = new;
        }
        assert!(l.authz.app(insights).unwrap().client_secrets.is_empty());
        // A retire that would leave no value refuses, as does a client secret for graftyard-insights.
        let text = std::fs::read_to_string(out.join(STATE)).unwrap();
        let mut saved: Saved = serde_json::from_str(&text).unwrap();
        assert!(rotate_saved(&mut saved.clone(), Rotated::McpAppKey, 1, None, 0).is_err());
        assert!(rotate_saved(&mut saved, Rotated::McpAppKey, 2, Some("00"), 0).is_err());
        assert!(Rotated::parse("SecretsWrapKey").is_err());
        std::fs::remove_dir_all(&out).unwrap();
    }

    /// `--store`, `--secret-prefix` and `--mcp-origin`: the secrets go to the named store under the prefix, with no
    /// store lookup or create, and the registration's callback is the given origin's, not `mcp.<host>`'s.
    #[test]
    fn store_prefix_and_origin_move_the_secrets_and_the_callback() {
        let opts = InitOpts {
            store: Some("st0".into()),
            secret_prefix: "graft-m3f-".into(),
            mcp_origin: Some("https://graft-m3f-mcp.sub.workers.dev".into()),
        };
        let (out, posted) = step_one(&opts);
        let names: Vec<&str> = posted.keys().map(String::as_str).collect();
        assert_eq!(
            names,
            [
                "graft-m3f-INSIGHTS_APP_KEY_A",
                "graft-m3f-MCP_APP_KEY_A",
                "graft-m3f-MCP_CLIENT_SECRET_A",
                "graft-m3f-MCP_SEAL_KEY_A"
            ]
        );
        assert!(posted.values().all(|(path, _)| path == "/secrets_store/stores/st0/secrets"), "the named store");
        register(&out, &[327680, 393216]).unwrap();
        let reqs: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(out.join(REGISTER)).unwrap()).unwrap();
        let cmd: AuthzCmd = serde_json::from_value(reqs[0]["cmd"].clone()).unwrap();
        let AuthzOp::PutApp { record } = cmd.op else { panic!("PutApp first") };
        assert_eq!(record.id, AppId(DbId(327680)));
        assert_eq!(record.callbacks.as_slice(), [Url("https://graft-m3f-mcp.sub.workers.dev/callback".into())]);
        assert_eq!(record.client_secrets.as_slice(), [secret_hash(&posted["graft-m3f-MCP_CLIENT_SECRET_A"].1)]);
        let saved: Saved = serde_json::from_str(&std::fs::read_to_string(out.join(STATE)).unwrap()).unwrap();
        assert_eq!(saved.secret_prefix, "graft-m3f-");
        std::fs::remove_dir_all(&out).unwrap();
        // A bad prefix or origin refuses before anything is drawn.
        let cf = Cf::with("http://127.0.0.1:9", "be2a", "t");
        let bad = |o: InitOpts| init_with(&cf, &install(), "git.acme.example", &o, &out).unwrap_err();
        assert!(bad(InitOpts { secret_prefix: "a/b".into(), ..InitOpts::default() }).contains("--secret-prefix"));
        for o in ["http://x.example", "https://x.example/path", "https://"] {
            assert!(
                bad(InitOpts { mcp_origin: Some(o.into()), ..InitOpts::default() }).contains("--mcp-origin"),
                "{o}"
            );
        }
    }
}
