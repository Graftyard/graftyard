//! `graftyard admin bootstrap` and `graftyard mint-key rotate | step` (`design/DESIGN.md`, "Install operations",
//! First admin and the rotation table's `MintWrapKey` row; `design/SHARED.md`, "Instance sign-in in installs").
//!
//! Each writes the command its leader decides as a request file, a JSON array that `graftyard import send` signs with
//! the customer key and commits through the import route (`decisions/OPEN-QUESTIONS.md`, R14), and the secret it drew
//! to a new file of mode 0600. No secret reaches stdout or argv.
//!
//! - `admin bootstrap` draws a sign-in link and plans `PutCode { kind: SignInLink }` on the link's code shard, as the
//!   operator. The edge's `POST /login/oauth/link` spends it once (`UseCode`) and starts a `SignInMethod::Link`
//!   session on the account's `Identity` chain. The leader sets its expiry, `SIGN_IN_LINK_TTL` after the entry.
//! - `mint-key rotate` draws a new signing key and a wrap key, writes the `MintWrapKey` secret's text, and plans the
//!   new key's `PutVerifyingKey` on `TokenShard(0)`.
//! - `admin undelete` is not a request file: SHARED calls undelete "an audited site-admin API call, not an intent", so it
//!   posts to the edge's `/api/graftyard/v1/admin/.../undelete` under the site admin's own token, read from a file, and
//!   the leader checks the admin and records them with the reason (M7-WP13).
//! - `mint-key step` says what the rotation does next (`rotation_step`): wait, switch the secret with the customer's
//!   Wrangler login, or retire the old `kid`, whose `PutVerifyingKey { retired }` it plans.
//! - `admin account` creates a user account with no signup page, email, or directory, in two runs, because the login
//!   claim assigns the id: the claim, then the signup's follow-ups (`edge::after_signup`), `Open`, and with
//!   `--site-admin` the user's admin row on the install account's org, which is what a site admin is
//!   (`workers/edge/src/enterprise_admin.rs`, `site_admins`). With `--token-out` it also draws a classic PAT and writes
//!   its `Store` and `AddCredential`; the token's text goes only to that file. `--scopes` stores the token with named
//!   classic scopes, which needs Tokens 0x11.6 enabled; without it the token is stored as tokens were before 0x11.6.
//! - `admin name-install` names the install account (F335 (6)): SCIM's `{enterprise}` is its login, and neither the
//!   genesis nor the install day claims one. It writes the login's `ClaimLogin` as an org for the install account,
//!   then `SetAccountLogin`, as one request file that `graftyard import send` signs and commits through the import
//!   route, in order, so the second reads the committed claim.
//! - `admin repo-reset` and `admin repo-restore` (M7-WP17) build a customer-signed `RepoReset` or `RepoRestore` from
//!   `install.toml` as `release entry` does, sign it with `--key` as `graftyard sign` does, and post it as `release post`
//!   does, in one step (`decisions/DECISIONS.md`, "`restored-to`" and "`reset-to`"). Without `--prev` the first post is
//!   bound to no `prev`, which the group refuses with a 409 naming its last digest, so the tool learns the digest from
//!   that answer; with `--prev` or without, a 409 rebinds the entry to the digest it names, signs it again and posts it
//!   once more. `graft-ops` then carries the entry out on each repository it names.

use std::io::Write as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::Path;

use graftyard_identity::finish::Step;
use graftyard_identity::stateless::{KeyEpoch, RotationStep, SigningSecret, rotation_step};
use graftyard_identity::{
    AccountKind, AuthzCmd, AuthzOp, CodeKind, CredentialRef, Ed25519Public, Family, Kid, Login, NamesOp, OpaqueToken,
    OrgRole, SIGN_IN_LINK_TTL, ScopeSet, TokenKind, TokensCmd, TokensOp, UserId, code_hash, install_account,
    shard_of_hash,
};
use graftyard_types::{AccountId, ChainId, CredentialShard, DbId, Timestamp, TokenShard};
use serde_json::{Value, json};

use crate::apps::Planned;
use crate::config::{InstallToml, Res, now, random, read_private_key};
use crate::genesis::{Answer, post_entry};

/// The link's text: 32 characters of Crockford base32 from 160 random bits.
fn link_secret() -> String {
    const A: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let b: [u8; 20] = random();
    let mut v = 0u64;
    let mut bits = 0;
    let mut out = String::with_capacity(32);
    for x in b {
        v = (v << 8) | u64::from(x);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(A[((v >> bits) & 31) as usize] as char);
        }
    }
    out
}

/// Writes `text` to a file that must not exist yet, readable by its owner only.
pub(crate) fn write_secret(path: &Path, text: &str) -> Res<()> {
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| format!("{}: {e} (a secret file is never overwritten)", path.display()))?;
    f.write_all(text.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))
}

/// The undelete route for `target`: `owner/name` is a repository, a bare login an account.
pub fn undelete_path(target: &str) -> Res<String> {
    let ok = |s: &str| {
        !s.is_empty() && !s.starts_with('.') && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    };
    match target.split_once('/') {
        Some((o, r)) if ok(o) && ok(r) => Ok(format!("/api/graftyard/v1/admin/repos/{o}/{r}/undelete")),
        None if ok(target) => Ok(format!("/api/graftyard/v1/admin/accounts/{target}/undelete")),
        _ => Err(format!("{target}: give owner/name for a repository or a login for an account")),
    }
}

/// `graftyard admin undelete`: one POST, whose answer it prints.
pub fn undelete(target: &str, reason: &str, edge: &str, token_file: &Path) -> Res<()> {
    let url = format!("{}{}", edge.trim_end_matches('/'), undelete_path(target)?);
    let token = std::fs::read_to_string(token_file).map_err(|e| format!("{}: {e}", token_file.display()))?;
    let r = crate::config::edge()
        .post(&url)
        .set("authorization", &format!("token {}", token.trim()))
        .set("user-agent", "graftyard-cli")
        .send_json(json!({ "reason": reason }));
    match r {
        Ok(r) => {
            let v: Value = r.into_json().unwrap_or(Value::Null);
            println!("{target}: restored {v}");
            Ok(())
        }
        Err(ureq::Error::Status(s, r)) => {
            let v: Value = r.into_json().unwrap_or(Value::Null);
            Err(format!("{s}: {}", v["message"].as_str().unwrap_or("refused")))
        }
        Err(e) => Err(format!("POST {url}: {e}")),
    }
}

/// What `admin repo-reset` and `admin repo-restore` post: the entry's kind and repositories as given, before
/// `resolve_repo` turns each `owner/name` into an id.
pub enum RepoAsk<'a> {
    Reset { repo: &'a str },
    Restore { repos: &'a [String], refs: &'a [String] },
}

/// The arguments `admin repo-reset` and `admin repo-restore` share.
pub struct RepoAskArgs<'a> {
    pub ask: RepoAsk<'a>,
    /// Epoch ms or an RFC 3339 UTC time (`restore::parse_cutoff`).
    pub to: &'a str,
    pub reason: &'a str,
    /// The customer's private key.
    pub key: &'a Path,
    pub prev: Option<&'a str>,
    /// The edge's origin; `https://{zone}` from `install.toml` when absent, as `release post`.
    pub edge: Option<&'a str>,
    /// A file holding a token that may read the named repositories, for `owner/name` lookups.
    pub token_file: Option<&'a Path>,
}

/// A repository named by its numeric id, or `owner/name` through the edge's `GET /api/v3/repos/{owner}/{name}`,
/// whose `id` it reads. The token goes in the `Authorization` header only and is never printed.
pub fn resolve_repo(edge: &str, token: Option<&str>, repo: &str) -> Res<graftyard_types::RepoId> {
    if let Ok(id) = repo.parse::<i64>() {
        return Ok(graftyard_types::RepoId(DbId(id)));
    }
    let Some((owner, name)) = repo.split_once('/').filter(|(o, n)| !o.is_empty() && !n.is_empty()) else {
        return Err(format!("{repo}: give a repository id or owner/name"));
    };
    let url = format!("{}/api/v3/repos/{owner}/{name}", edge.trim_end_matches('/'));
    let mut req = crate::config::edge().get(&url).set("accept", "application/json").set("user-agent", "graftyard-cli");
    if let Some(t) = token {
        req = req.set("authorization", &format!("token {t}"));
    }
    let v: Value = match req.call() {
        Ok(r) => r.into_json().map_err(|e| format!("GET {url}: {e}"))?,
        Err(ureq::Error::Status(s, _)) => return Err(format!("GET {url}: {s}")),
        Err(e) => return Err(format!("GET {url}: {e}")),
    };
    v["id"].as_i64().map(|i| graftyard_types::RepoId(DbId(i))).ok_or_else(|| format!("GET {url}: no id in {v}"))
}

/// The body `admin repo-reset` or `admin repo-restore` posts, from its arguments: `resolve` turns each repository
/// argument into an id (`resolve_repo` on the CLI, a stub in tests), and `to` is epoch ms or an RFC 3339 UTC time.
pub fn repo_entry(
    ask: &RepoAsk<'_>,
    to: &str,
    reason: &str,
    resolve: impl Fn(&str) -> Res<graftyard_types::RepoId>,
) -> Res<graftyard_release::ReleaseEntry> {
    use graftyard_release::ReleaseEntry;
    let at = crate::restore::parse_cutoff(to)?;
    let reason: Box<str> = reason.into();
    Ok(match ask {
        RepoAsk::Reset { repo } => ReleaseEntry::RepoReset { repo: resolve(repo)?, at, reason },
        RepoAsk::Restore { repos, refs } => ReleaseEntry::RepoRestore {
            repos: repos.iter().map(|r| resolve(r)).collect::<Res<_>>()?,
            refs: refs.iter().map(|r| Box::from(r.as_str())).collect(),
            at,
            reason,
        },
    })
}

/// `body` bound to `prev` on `install`'s `Release` group and signed by the customer key's `seed` alone, as `graftyard
/// sign` signs: a rebind after a 409 is the same call with the digest the 409 named.
pub fn signed_repo_entry(
    install: graftyard_release::InstallId,
    prev: Option<graftyard_types::Digest>,
    body: graftyard_release::ReleaseEntry,
    seed: &[u8; 32],
) -> graftyard_release::SignedEntry {
    let bound = graftyard_release::Bound { install, group: ChainId::Release, prev, parent: None };
    let mut e = graftyard_release::SignedEntry::unsigned(bound, body);
    e.sign(seed);
    e
}

/// `graftyard admin repo-reset` and `admin repo-restore`: resolve, build, sign, post, and on a 409 rebind to the
/// digest it names, sign and post once more. Prints the last answer as `release post` does.
pub fn repo_ask(config: &Path, a: &RepoAskArgs<'_>) -> Res<()> {
    let t = InstallToml::load(config)?;
    let install = t.anchor()?.install;
    let seed = read_private_key(a.key)?;
    let edge = a.edge.map(String::from).unwrap_or_else(|| format!("https://{}", t.zone));
    let token = a
        .token_file
        .map(|f| std::fs::read_to_string(f).map(|s| s.trim().to_string()).map_err(|e| format!("{}: {e}", f.display())))
        .transpose()?;
    let body = repo_entry(&a.ask, a.to, a.reason, |r| resolve_repo(&edge, token.as_deref(), r))?;
    let prev = a
        .prev
        .map(|p| graftyard_types::Digest::parse_hex(p).ok_or_else(|| format!("--prev {p:?} is not 64 hex digits")))
        .transpose()?;
    let mut answer = post_entry(&edge, &signed_repo_entry(install, prev, body.clone(), &seed).encode())?;
    if let Answer::Stale { prev, .. } = &answer {
        let d = graftyard_types::Digest::parse_hex(prev).ok_or_else(|| format!("the 409 named prev {prev:?}"))?;
        answer = post_entry(&edge, &signed_repo_entry(install, Some(d), body, &seed).encode())?;
    }
    println!("{}", crate::release::answer_line(&answer));
    Ok(())
}

fn tokens_request(chain: ChainId, op: &str, cmd: &TokensCmd, note: &str) -> Value {
    json!({ "kind": "graftyard.tokens.command", "chain": chain, "op": op, "cmd": cmd, "note": note })
}

/// The sign-in link's command, on the code shard of its hash, as the operator: only the operator may put a
/// `SignInLink` (`TokensOp::PutCode`).
pub fn bootstrap_request(account: AccountId, link: &str) -> (ChainId, TokensCmd) {
    let hash = code_hash(link.as_bytes());
    let cmd = TokensCmd {
        cred: CredentialShard::NONE,
        op: TokensOp::PutCode {
            hash,
            kind: CodeKind::SignInLink,
            client: None,
            scopes: ScopeSet(0),
            account: Some(account),
        },
    };
    (ChainId::Tokens(shard_of_hash(&hash)), cmd)
}

pub fn bootstrap(account: i64, link_out: &Path, out: &Path) -> Res<()> {
    let account = AccountId(DbId(account));
    let link = link_secret();
    let (chain, cmd) = bootstrap_request(account, &link);
    write_secret(link_out, &link)?;
    let note = format!(
        "Commit as the operator on `chain`. The link lives {} s from its entry and signs in once, by POST \
         /login/oauth/link with `link` in the body.",
        SIGN_IN_LINK_TTL.as_secs()
    );
    crate::apps::write_requests(out, &[tokens_request(chain, "PutCode (SignInLink)", &cmd, &note)])?;
    println!("sign-in link for account {}: secret in {} (mode 0600)", account.0.0, link_out.display());
    println!(
        "wrote the PutCode request for {chain} to {}; send it with `graftyard import send {} --key <customer key>`, \
         then open https://<host>/login/oauth/link and paste the link",
        out.display(),
        out.display()
    );
    Ok(())
}

/// The install account's login claim, as an org, then its `SetAccountLogin`, each on the shard its leader checks.
pub fn name_install_requests(login: &str) -> Res<Vec<Value>> {
    let login = Login::parse(login).map_err(|e| format!("{login}: {e}"))?;
    if login.key().is_reserved() {
        return Err(format!("{}: a reserved login, which the leader refuses", login.as_str()));
    }
    let account = install_account();
    let claim = NamesOp::ClaimLogin { login: login.clone(), kind: AccountKind::Org, account: Some(account) };
    let set = NamesOp::SetAccountLogin { account, login: login.clone() };
    let note = "Send in order with `graftyard import send`: SetAccountLogin reads the committed claim. A claim the \
                install account already holds answers Taken by account 1, and the record then changes nothing.";
    Ok(vec![
        Planned::names(claim).request(&format!("ClaimLogin ({}, the install account)", login.as_str()), note),
        Planned::names(set).request("SetAccountLogin (the install account)", note),
    ])
}

pub fn name_install(login: &str, out: &Path) -> Res<()> {
    crate::apps::write_requests(out, &name_install_requests(login)?)?;
    println!(
        "wrote the install account's ClaimLogin and SetAccountLogin for {login} to {}; send it with `graftyard import \
         send {} --key <customer key>`",
        out.display(),
        out.display()
    );
    Ok(())
}

/// `admin account` stage 1: the login's `ClaimLogin` with no account, the signup's commit point, which takes the
/// shard's next id and answers it (`NamesOut::Account`).
pub fn account_claim_request(login: &Login) -> Res<Value> {
    if login.key().is_reserved() {
        return Err(format!("{}: a reserved login, which the leader refuses", login.as_str()));
    }
    let op = NamesOp::ClaimLogin { login: login.clone(), kind: AccountKind::User, account: None };
    let note =
        "Send with `graftyard import send`; its answer, {\"Account\": id}, is the --id of `admin account`'s next run.";
    Ok(Planned::names(op).request(&format!("ClaimLogin ({})", login.as_str()), note))
}

/// What `admin account` stage 2 adds to the signup's follow-ups.
pub struct AccountExtras {
    /// `SetMember { role: Admin }` on the install account's org, which makes the user a site admin.
    pub site_admin: bool,
    /// A classic `ghp_` with these scopes, as `(hash, shard)`; its text goes to a 0600 file, never into the requests.
    pub token: Option<([u8; 32], ScopeSet, TokenShard)>,
}

/// `admin account` stage 2, for the account `ClaimLogin` assigned: the signup's follow-ups as the edge's signup sends
/// them (`edge::after_signup`, under the install's `default_placement`), the `Authz` chain's `Open`, then the extras.
/// Each is the operator's, in an order where each command's reads are committed before it.
pub fn account_requests(
    id: AccountId,
    login: &Login,
    default: &graftyard_types::PlacementRecord,
    x: &AccountExtras,
) -> Vec<Value> {
    let note = "Send in order with `graftyard import send`. A resend joins what committed; RecordExists, \
                AlreadyCreated and AlreadyOpened mean the row is already there.";
    let l = login.as_str();
    let mut out: Vec<Value> = graftyard_identity::edge::after_signup(id, login, AccountKind::User, now(), default)
        .into_iter()
        .map(|st| match st {
            Step::Names(chain, cmd) => {
                let op = format!("{} ({l})", step_name(&cmd.op));
                json!({ "kind": "graftyard.names.command", "chain": chain, "op": op, "cmd": cmd, "note": note })
            }
            Step::Identity(chain, cmd) => json!({ "kind": "graftyard.identity.command", "chain": chain,
                "op": format!("Create ({l})"), "cmd": cmd, "note": note }),
            _ => unreachable!("a signup's follow-ups are Names and Identity steps"),
        })
        .collect();
    let open =
        AuthzCmd { cred: CredentialShard::NONE, op: AuthzOp::Open { kind: AccountKind::User, enterprise: None } };
    out.push(json!({ "kind": "graftyard.authz.command", "chain": ChainId::Authz(id), "op": format!("Open ({l})"),
        "cmd": open, "note": note }));
    if x.site_admin {
        let op = AuthzOp::SetMember { user: UserId(id), role: Some(OrgRole::Admin) };
        out.push(Planned::authz(op).request(&format!("SetMember (site admin {l})"), note));
    }
    if let Some((hash, scopes, shard)) = x.token {
        let kind = TokenKind::Pat;
        let store = TokensCmd {
            cred: CredentialShard::NONE,
            op: TokensOp::Store { hash, kind, account: id, scopes, expires: None },
        };
        out.push(tokens_request(ChainId::Tokens(shard), &format!("Store (PAT for {l})"), &store, note));
        let Step::Identity(chain, cmd) = graftyard_identity::edge::after_credential(
            id,
            CredentialShard::NONE,
            CredentialRef::Token { hash, kind },
            "graftyard admin account",
        ) else {
            unreachable!("an Identity step")
        };
        out.push(json!({ "kind": "graftyard.identity.command", "chain": chain,
            "op": format!("AddCredential ({l})"), "cmd": cmd, "note": note }));
    }
    out
}

fn step_name(op: &NamesOp) -> &'static str {
    match op {
        NamesOp::SetAccountLogin { .. } => "SetAccountLogin",
        NamesOp::PutAccount { .. } => "PutAccount",
        NamesOp::InitPlacement { .. } => "InitPlacement",
        _ => "Names",
    }
}

pub struct AccountArgs<'a> {
    pub login: &'a str,
    /// The id stage 1's `ClaimLogin` answered; without it, stage 1.
    pub id: Option<i64>,
    pub site_admin: bool,
    /// Classic scopes for a PAT, comma-separated; with `token_out`.
    pub scopes: Option<&'a str>,
    /// A new file (0600) for a PAT's text: with `scopes`, a token stored with named scopes (Tokens 0x11.6, which the
    /// install must have enabled); without, one stored as every token was before 0x11.6, which acts as `repo` and is
    /// limited by no classic scope.
    pub token_out: Option<&'a Path>,
    pub out: &'a Path,
}

/// `graftyard admin account`: an account and, with `--site-admin`, a site admin, through the import route, with no
/// signup page, email, or directory (`build/BUILD-PLAN.md`, M8-WP12).
pub fn account(config: &Path, a: &AccountArgs<'_>) -> Res<()> {
    let login = Login::parse(a.login).map_err(|e| format!("{}: {e}", a.login))?;
    let Some(id) = a.id else {
        crate::apps::write_requests(a.out, &[account_claim_request(&login)?])?;
        println!(
            "wrote {}'s login claim to {}: send it with `graftyard import send {} --key <customer key>`, then run this \
             again with --id <the Account its answer names>",
            login.as_str(),
            a.out.display(),
            a.out.display()
        );
        return Ok(());
    };
    let t = InstallToml::load(config)?;
    let default = t.default_placement.as_ref().ok_or(
        "install.toml has no default_placement: run `graftyard placement set default <name> --sites ...` first",
    )?;
    let token = match (a.scopes, a.token_out) {
        (None, None) => None,
        (scopes, Some(path)) => {
            let (secret, _) = graftyard_identity::draw_secret(|| u64::from_le_bytes(random()), Family::Na)
                .map_err(|e| e.to_string())?;
            let tok = OpaqueToken::new(TokenKind::Pat, secret).expect("a drawn secret is base62");
            write_secret(path, &tok.text())?;
            Some((tok.hash(), scopes.map_or(ScopeSet(1), |s| ScopeSet::parse([s])), tok.shard()))
        }
        (Some(_), None) => return Err("--scopes needs --token-out".into()),
    };
    let x = AccountExtras { site_admin: a.site_admin, token };
    let reqs = account_requests(AccountId(DbId(id)), &login, default, &x);
    crate::apps::write_requests(a.out, &reqs)?;
    println!(
        "wrote {} requests for account {id} ({}) to {}{}: send them with `graftyard import send {} --key <customer \
         key>`",
        reqs.len(),
        login.as_str(),
        a.out.display(),
        if a.site_admin { ", a site admin" } else { "" },
        a.out.display()
    );
    if let Some(p) = a.token_out {
        println!("its PAT is in {} (mode 0600); it works once the requests commit", p.display());
    }
    Ok(())
}

pub fn rotate(kid: u32, secret_out: &Path, out: &Path) -> Res<()> {
    let kid = Kid(kid);
    let seed = SigningSecret(random::<32>());
    let secret = graftyard_ops::wrap(random::<32>(), kid, random::<12>(), &seed);
    write_secret(secret_out, &serde_json::to_string(&secret).expect("json"))?;
    let key = seed.public();
    let cmd = TokensCmd { cred: CredentialShard::NONE, op: TokensOp::PutVerifyingKey { kid, key, retired: None } };
    let note = "Commit as the operator, then run `mint-key step` to learn when the secret may switch.";
    crate::apps::write_requests(out, &[tokens_request(ChainId::Tokens(TokenShard(0)), "PutVerifyingKey", &cmd, note)])?;
    println!(
        "kid {}: public {}; MintWrapKey text in {} (mode 0600)",
        kid.0,
        crate::config::hex(&key.0),
        secret_out.display()
    );
    println!(
        "wrote the PutVerifyingKey request for tokens:0 to {}; send it with `graftyard import send`",
        out.display()
    );
    Ok(())
}

pub struct StepArgs<'a> {
    pub old_kid: u32,
    pub old_public: &'a str,
    pub new_kid: u32,
    pub new_published: u64,
    pub switched: Option<u64>,
    pub out: &'a Path,
}

/// What the rotation does next at `at`, and the retire request when it is time for one.
pub fn step_at(a: &StepArgs<'_>, at: Timestamp) -> Res<(RotationStep, Option<TokensCmd>)> {
    let key = crate::config::parse_public_key(a.old_public).map(|k| Ed25519Public(k.0))?;
    let old = KeyEpoch { kid: Kid(a.old_kid), published: Timestamp(0), switched: a.switched.map(Timestamp) };
    let new = KeyEpoch { kid: Kid(a.new_kid), published: Timestamp(a.new_published), switched: None };
    let step = rotation_step(&old, &new, at);
    let cmd = match step {
        RotationStep::Retire { kid, at } => Some(TokensCmd {
            cred: CredentialShard::NONE,
            op: TokensOp::PutVerifyingKey { kid, key, retired: Some(at) },
        }),
        _ => None,
    };
    Ok((step, cmd))
}

pub fn step(a: &StepArgs<'_>) -> Res<()> {
    match step_at(a, now())? {
        (RotationStep::Wait, _) => {
            let at = a.new_published + graftyard_identity::stateless::INSTALLATION_TOKEN_TTL.as_millis() as u64;
            println!("wait: kid {} signs from {at} ms, one token lifetime after its row committed", a.new_kid);
        }
        (RotationStep::SignWithNew, _) => println!(
            "switch now: write kid {}'s MintWrapKey text with the customer's Wrangler login (`wrangler \
             secrets-store secret update <store> --secret-id <id> --remote`, the value at its prompt), then rerun \
             with --switched <ms>",
            a.new_kid
        ),
        (RotationStep::Retire { kid, at }, Some(cmd)) => {
            let note = "Commit as the operator; the key verifies until `retired`.";
            crate::apps::write_requests(
                a.out,
                &[tokens_request(ChainId::Tokens(TokenShard(0)), "PutVerifyingKey (retire)", &cmd, note)],
            )?;
            println!(
                "retire kid {} at {} ms: wrote the request for tokens:0 to {}; send it with `graftyard import send`",
                kid.0,
                at.0,
                a.out.display()
            );
        }
        (RotationStep::Retire { .. }, None) => unreachable!("a retire step plans its command"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use graftyard_identity::stateless::{INSTALLATION_TOKEN_TTL, SIGNING_KEY_CACHE};
    use graftyard_identity::{IdentityDep, NamesEvent, NamesFold, TokensErr, TokensEvent, TokensFold, account_shard};
    use graftyard_raft::{Command, Fold, Record};

    use super::*;

    fn decide(fold: &mut TokensFold, cmd: &TokensCmd) -> Result<Vec<TokensEvent>, TokensErr> {
        // A user's command reads its `Account` row; give it one that is live, so only the op's own rule refuses.
        let deps: Vec<(ChainId, IdentityDep)> = cmd
            .cred
            .account
            .map(|a| {
                let mut n = NamesFold::default();
                n.apply(&NamesEvent::Account { id: a, suspended: false, sessions_not_before: Timestamp(0) });
                (ChainId::Names(account_shard(a)), IdentityDep::Names(n))
            })
            .into_iter()
            .collect();
        let s = fold.scratch();
        let (evs, ()) = cmd.decide(&s, &deps)?;
        drop(s);
        for e in &evs {
            fold.apply(e);
        }
        Ok(evs.into_vec())
    }

    /// Commits each `Names` request in order on its own shard's fold, the claim's shard read as the leader reads a dep.
    fn commit_names(
        folds: &mut std::collections::BTreeMap<graftyard_types::NameShard, NamesFold>,
        reqs: &[Value],
    ) -> Vec<Result<graftyard_identity::NamesOut, graftyard_identity::NamesErr>> {
        let mut outs = Vec::new();
        for r in reqs {
            let cmd: graftyard_identity::NamesCmd = serde_json::from_value(r["cmd"].clone()).unwrap();
            let shard = cmd.shard().unwrap();
            assert_eq!(r["chain"], json!(ChainId::Names(shard)), "on the shard its leader checks");
            assert!(cmd.cred.is_operator());
            folds.entry(shard).or_insert_with(|| NamesFold::new(shard));
            let deps: Vec<(ChainId, IdentityDep)> = cmd
                .deps(&folds[&shard])
                .into_iter()
                .map(|c| {
                    let ChainId::Names(s) = c else { panic!("{c}") };
                    (c, IdentityDep::Names(folds.entry(s).or_insert_with(|| NamesFold::new(s)).clone()))
                })
                .collect();
            let fold = folds.get_mut(&shard).unwrap();
            let s = fold.scratch();
            let done = cmd.decide(&s, &deps);
            drop(s);
            outs.push(done.map(|(evs, out)| {
                evs.iter().for_each(|e| fold.apply(e));
                out
            }));
        }
        outs
    }

    /// `admin account`: the claim takes no account, so the leader assigns one; stage 2's `Names` steps commit on
    /// their own shards; `Open` and the admin grant decide on their `Authz` folds (the grant only once the install
    /// account's org is open); and the PAT's row is the hash of the text written to the 0600 file.
    #[test]
    fn admin_account_plans_a_signup_a_site_admin_grant_and_a_pat_the_leaders_take() {
        use graftyard_identity::{AuthzErr, AuthzEvent, AuthzFold, AuthzRead as _, NamesOut};
        let login = Login::parse("root-admin").unwrap();
        let claim = account_claim_request(&login).unwrap();
        let cmd: graftyard_identity::NamesCmd = serde_json::from_value(claim["cmd"].clone()).unwrap();
        assert!(matches!(cmd.op, NamesOp::ClaimLogin { account: None, kind: AccountKind::User, .. }));
        assert!(account_claim_request(&Login::parse("api").unwrap()).unwrap_err().contains("reserved"));

        let id = AccountId(DbId(7_100_021));
        let default = graftyard_types::PlacementRecord {
            name: graftyard_types::PlacementName::Tri,
            sites: [graftyard_types::SiteId(0), graftyard_types::SiteId(1), graftyard_types::SiteId(2)]
                .into_iter()
                .collect(),
            home: graftyard_types::SiteId(0),
            generation: 1,
            moving_from: None,
            at: Timestamp(1),
        };
        let text = "ghp_000000000000000000000000000000000000";
        let tok = OpaqueToken::parse(text).ok();
        let hash = tok.as_ref().map_or([9; 32], |t| t.hash());
        let x = AccountExtras { site_admin: true, token: Some((hash, ScopeSet::parse(["repo"]), TokenShard(5))) };
        let reqs = account_requests(id, &login, &default, &x);
        let ops: Vec<&str> = reqs.iter().map(|r| r["op"].as_str().unwrap()).collect();
        assert_eq!(
            ops,
            [
                "SetAccountLogin (root-admin)",
                "PutAccount (root-admin)",
                "InitPlacement (root-admin)",
                "Create (root-admin)",
                "Open (root-admin)",
                "SetMember (site admin root-admin)",
                "Store (PAT for root-admin)",
                "AddCredential (root-admin)",
            ]
        );
        // The claim commits first (its shard's leader assigns the id; this fold's id is set as that leader's), then the
        // follow-ups, the first of which reads the committed claim.
        let mut folds = std::collections::BTreeMap::new();
        let held = NamesOp::ClaimLogin { login: login.clone(), kind: AccountKind::User, account: Some(id) };
        commit_names(&mut folds, &[Planned::names(held).request("ClaimLogin", "")]);
        let outs = commit_names(&mut folds, &reqs[..3]);
        assert!(matches!(&outs[..], [Ok(NamesOut::Done), Ok(NamesOut::Done), Ok(NamesOut::Placement(_))]), "{outs:?}");
        assert_eq!(reqs[3]["chain"], json!(ChainId::Identity(id)));
        let authz = |r: &Value, fold: &mut AuthzFold| -> Result<Vec<AuthzEvent>, AuthzErr> {
            let cmd: AuthzCmd = serde_json::from_value(r["cmd"].clone()).unwrap();
            assert!(cmd.cred.is_operator());
            let s = fold.scratch();
            let (evs, _) = cmd.decide(&s, &[])?;
            drop(s);
            evs.iter().for_each(|e| fold.apply(e));
            Ok(evs.into_vec())
        };
        assert_eq!(reqs[4]["chain"], json!(ChainId::Authz(id)));
        authz(&reqs[4], &mut AuthzFold::new(id)).unwrap();
        // The grant is on the install account's org: refused until genesis opened that chain, then an admin row.
        assert_eq!(reqs[5]["chain"], json!(ChainId::Authz(install_account())));
        let mut install = AuthzFold::new(install_account());
        assert_eq!(authz(&reqs[5], &mut install), Err(AuthzErr::NotOpened));
        let open =
            AuthzCmd { cred: CredentialShard::NONE, op: AuthzOp::Open { kind: AccountKind::Org, enterprise: None } };
        authz(&json!({ "cmd": open }), &mut install).unwrap();
        authz(&reqs[5], &mut install).unwrap();
        assert!(install.is_admin(UserId(id)), "a site admin: an admin of the install account's org");
        let store: TokensCmd = serde_json::from_value(reqs[6]["cmd"].clone()).unwrap();
        assert_eq!(reqs[6]["chain"], json!(ChainId::Tokens(TokenShard(5))));
        assert!(
            matches!(store.op, TokensOp::Store { hash: h, account, kind: TokenKind::Pat, .. } if h == hash && account == id)
        );

        // The CLI's own run: the token file holds a token whose row the request stores, and nothing else does.
        let dir = std::env::temp_dir().join(format!("graftyard-account-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let config = dir.join("install.toml");
        let mut t = crate::apps::tests::install();
        t.default_placement = Some(default);
        t.save(&config).unwrap();
        let (out, tok_out) = (dir.join("account.json"), dir.join("pat"));
        let a = AccountArgs {
            login: "root-admin",
            id: Some(7_100_021),
            site_admin: false,
            scopes: Some("repo,site_admin"),
            token_out: Some(&tok_out),
            out: &out,
        };
        account(&config, &a).unwrap();
        let text = std::fs::read_to_string(&tok_out).unwrap();
        let tok = OpaqueToken::parse(&text).unwrap();
        let written = std::fs::read_to_string(&out).unwrap();
        assert!(!written.contains(&text), "the token's text is not in the requests");
        let reqs: Vec<Value> = serde_json::from_str(&written).unwrap();
        assert_eq!(reqs.len(), 7, "no SetMember without --site-admin");
        let store: TokensCmd = serde_json::from_value(reqs[5]["cmd"].clone()).unwrap();
        assert_eq!(reqs[5]["chain"], json!(ChainId::Tokens(tok.shard())));
        let TokensOp::Store { hash, scopes, .. } = store.op else { panic!("{:?}", store.op) };
        assert_eq!(hash, tok.hash());
        assert_eq!(scopes, ScopeSet::parse(["repo", "site_admin"]));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// F335 (6): the file names the install account under the login, once; a rerun changes nothing, and a login
    /// another account holds is refused at both steps.
    #[test]
    fn name_install_claims_the_login_for_the_install_account_then_records_it() {
        use graftyard_identity::{NamesErr, NamesOut, NamesRead as _};
        let install = install_account();
        let reqs = name_install_requests("ghe").unwrap();
        let ops: Vec<&str> = reqs.iter().map(|r| r["op"].as_str().unwrap()).collect();
        assert_eq!(ops, ["ClaimLogin (ghe, the install account)", "SetAccountLogin (the install account)"]);
        let mut folds = std::collections::BTreeMap::new();
        let outs = commit_names(&mut folds, &reqs);
        assert_eq!(outs, [Ok(NamesOut::Account(install)), Ok(NamesOut::Done)]);
        let login = |folds: &std::collections::BTreeMap<_, NamesFold>| {
            folds[&account_shard(install)].account_login(install).map(|l| l.as_str().to_owned())
        };
        assert_eq!(login(&folds).as_deref(), Some("ghe"));
        let key = Login::parse("GHE").unwrap().key();
        let claimed =
            folds[&graftyard_identity::name_shard(&graftyard_identity::NameKey::Login(key.clone()))].login(&key);
        assert_eq!(claimed, Some(graftyard_identity::LoginRow::Claimed { account: install, kind: AccountKind::Org }));

        // A rerun: the claim answers Taken by the install account itself, and the record commits no event.
        let before = folds.clone();
        let again = commit_names(&mut folds, &reqs);
        assert_eq!(again, [Err(NamesErr::Taken { by: install }), Ok(NamesOut::Done)]);
        assert_eq!(folds, before);

        // A login another account holds: Taken by it, and the record is NotHolder, so the install keeps no login.
        let mut folds = std::collections::BTreeMap::new();
        let other = AccountId(DbId(7_100_009));
        let held =
            NamesOp::ClaimLogin { login: Login::parse("acme").unwrap(), kind: AccountKind::Org, account: Some(other) };
        commit_names(&mut folds, &[Planned::names(held).request("ClaimLogin (acme)", "")]);
        let outs = commit_names(&mut folds, &name_install_requests("acme").unwrap());
        assert_eq!(outs, [Err(NamesErr::Taken { by: other }), Err(NamesErr::NotHolder)]);
        assert_eq!(login(&folds), None);

        assert!(name_install_requests("api").unwrap_err().contains("reserved"));
        assert!(name_install_requests("-ghe").is_err());
    }

    #[test]
    fn undelete_names_a_repository_or_an_account() {
        assert_eq!(undelete_path("acme/raft").unwrap(), "/api/graftyard/v1/admin/repos/acme/raft/undelete");
        assert_eq!(undelete_path("acme").unwrap(), "/api/graftyard/v1/admin/accounts/acme/undelete");
        assert!(undelete_path("acme/raft/x").is_err());
        assert!(undelete_path("../x").is_err());
    }

    #[test]
    fn a_bootstrap_link_is_an_operator_sign_in_link_on_its_own_code_shard() {
        let link = link_secret();
        assert_eq!(link.len(), 32);
        assert_ne!(link, link_secret(), "each link is drawn afresh");
        let account = AccountId(DbId(7_100_003));
        let (chain, cmd) = bootstrap_request(account, &link);
        let ChainId::Tokens(shard) = chain else { panic!("a Tokens chain") };
        assert_eq!(shard, cmd.shard(), "the request names the shard its leader checks");
        assert!(cmd.cred.is_operator());
        let mut bytes = Vec::new();
        cmd.encode(&mut bytes);
        assert!(!bytes.is_empty());
        // The leader accepts it once, and the link names the account with no client.
        let mut f = TokensFold::new(shard);
        let evs = decide(&mut f, &cmd).unwrap();
        assert!(
            matches!(&evs[..], [TokensEvent::Code { kind: CodeKind::SignInLink, account: Some(a), client: None, .. }] if *a == account)
        );
        assert_eq!(decide(&mut f, &cmd), Err(TokensErr::Exists));
        // Under a user's credential it is refused: only the operator puts a sign-in link.
        let as_user = TokensCmd { cred: CredentialShard { account: Some(account), key: None }, ..cmd };
        assert_eq!(decide(&mut TokensFold::new(shard), &as_user), Err(TokensErr::Forbidden));
        // The file is a request array `graftyard import send` takes, its one request on the link's own shard.
        let dir = std::env::temp_dir().join(format!("graftyard-bootstrap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (secret, req) = (dir.join("link.secret"), dir.join("bootstrap.json"));
        bootstrap(7_100_003, &secret, &req).unwrap();
        let reqs: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(&req).unwrap()).unwrap();
        let link = std::fs::read_to_string(&secret).unwrap();
        let (want_chain, want) = bootstrap_request(account, link.trim());
        assert_eq!(reqs.len(), 1);
        assert_eq!(serde_json::from_value::<ChainId>(reqs[0]["chain"].clone()).unwrap(), want_chain);
        assert_eq!(serde_json::from_value::<TokensCmd>(reqs[0]["cmd"].clone()).unwrap(), want);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn mint_key_step_waits_one_lifetime_then_retires_after_the_cache_and_a_lifetime() {
        let dir = std::env::temp_dir().join(format!("graftyard-mintkey-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (secret, req) = (dir.join("kid2.json"), dir.join("kid2.request.json"));
        rotate(2, &secret, &req).unwrap();
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(std::fs::metadata(&secret).unwrap().permissions().mode() & 0o777, 0o600);
        let (kid, seed) = graftyard_ops::unwrap(&std::fs::read_to_string(&secret).unwrap()).unwrap();
        assert_eq!(kid, Kid(2));
        // An array, as `graftyard import send` takes a request file.
        let r: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(&req).unwrap()).unwrap();
        let r = &r[0];
        let cmd: TokensCmd = serde_json::from_value(r["cmd"].clone()).unwrap();
        assert_eq!(cmd.op, TokensOp::PutVerifyingKey { kid: Kid(2), key: seed.public(), retired: None });
        assert_eq!(r["chain"], json!("tokens:0"));
        assert!(rotate(2, &secret, &req).is_err(), "a secret file is never overwritten");

        let old_public = crate::config::hex(&SigningSecret([1; 32]).public().0);
        let h = INSTALLATION_TOKEN_TTL.as_millis() as u64;
        let mut a = StepArgs {
            old_kid: 1,
            old_public: &old_public,
            new_kid: 2,
            new_published: 1_000,
            switched: None,
            out: &req,
        };
        assert_eq!(step_at(&a, Timestamp(1_000 + h - 1)).unwrap().0, RotationStep::Wait);
        assert_eq!(step_at(&a, Timestamp(1_000 + h)).unwrap().0, RotationStep::SignWithNew);
        a.switched = Some(1_000 + h);
        let (step, cmd) = step_at(&a, Timestamp(1_000 + h)).unwrap();
        let RotationStep::Retire { kid, at } = step else { panic!("{step:?}") };
        assert_eq!(kid, Kid(1));
        assert!(at.0 >= 1_000 + h + SIGNING_KEY_CACHE.as_millis() as u64 + h, "after the cache and a lifetime");
        // The retire keeps the key's bytes, so the leader takes it as the same key gaining `retired`.
        let mut f = TokensFold::new(TokenShard(0));
        let publish1 = TokensCmd {
            cred: CredentialShard::NONE,
            op: TokensOp::PutVerifyingKey { kid: Kid(1), key: SigningSecret([1; 32]).public(), retired: None },
        };
        decide(&mut f, &publish1).unwrap();
        decide(&mut f, &cmd.unwrap()).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }
    /// M7-WP17: `admin repo-reset` and `admin repo-restore` build their entry from the arguments, an RFC 3339 `--to`
    /// read as epoch ms, and sign it with the customer key alone: the signed bytes decode to the same body, bound to
    /// `prev`, and the customer key's signature verifies over them.
    #[test]
    fn repo_reset_and_repo_restore_entries_carry_their_arguments_and_the_customer_signature() {
        use graftyard_release::{ReleaseEntry, SignedEntry, public_key};
        use graftyard_types::RepoId;
        const CUSTOMER: [u8; 32] = [7; 32];
        let install = graftyard_release::InstallId(graftyard_types::Ulid::new(Timestamp(1), [1; 10]));
        let prev = graftyard_types::Digest([4; 32]);
        let resolve = |r: &str| match r {
            "acme/app" => Ok(RepoId(DbId(42))),
            r => r.parse().map(|i| RepoId(DbId(i))).map_err(|_| r.to_string()),
        };
        let at = Timestamp(1_796_734_800_000);
        assert_eq!(crate::restore::parse_cutoff("2026-12-08T13:00:00Z").unwrap(), at);
        let reset =
            repo_entry(&RepoAsk::Reset { repo: "acme/app" }, "2026-12-08T13:00:00Z", "bad push", resolve).unwrap();
        assert_eq!(reset, ReleaseEntry::RepoReset { repo: RepoId(DbId(42)), at, reason: "bad push".into() });
        let repos = ["7".to_string(), "acme/app".to_string()];
        let refs = ["refs/heads/main".to_string(), "refs/tags/v1".to_string()];
        let restore =
            repo_entry(&RepoAsk::Restore { repos: &repos, refs: &refs }, "1796734800000", "r", resolve).unwrap();
        assert_eq!(
            restore,
            ReleaseEntry::RepoRestore {
                repos: vec![RepoId(DbId(7)), RepoId(DbId(42))],
                refs: vec!["refs/heads/main".into(), "refs/tags/v1".into()],
                at,
                reason: "r".into(),
            }
        );
        assert!(repo_entry(&RepoAsk::Reset { repo: "x" }, "yesterday", "r", resolve).is_err());
        for body in [reset, restore] {
            let bytes = signed_repo_entry(install, Some(prev), body.clone(), &CUSTOMER).encode();
            let e = SignedEntry::decode(&bytes).unwrap();
            assert_eq!(e.body, body);
            assert_eq!(
                (e.bound.install, e.bound.group, e.bound.prev, e.bound.parent),
                (install, ChainId::Release, Some(prev), None)
            );
            assert_eq!(e.sigs.len(), 1);
            assert_eq!(e.sigs[0].0, public_key(&CUSTOMER), "the customer key signs it");
            e.verify(&public_key(&CUSTOMER)).unwrap();
        }
    }

    /// `admin repo-reset` with no `--prev`: it reads `owner/name`'s id under the token, posts bound to no `prev`, takes
    /// the digest the 409 names, and posts once more bound to it.
    #[test]
    fn repo_reset_without_prev_rebinds_to_the_409_s_digest_and_posts_once_more() {
        use crate::genesis::tests::{install_toml, key_file, scratch, serve};
        use graftyard_release::{ReleaseEntry, SignedEntry};
        let dir = scratch();
        let customer = [7u8; 32];
        let config = install_toml(&dir, &customer);
        let key = key_file(&dir, "customer.key", &customer, false);
        let token = dir.join("token");
        std::fs::write(&token, "gyt_secret\n").unwrap();
        let last = graftyard_types::Digest([9; 32]);
        let (url, seen) = serve(3, move |s| {
            if s.line.starts_with("GET ") {
                return (200, json!({ "id": 42 }).to_string());
            }
            let e = SignedEntry::decode(&s.body).unwrap();
            match e.bound.prev {
                Some(p) if p == last => (201, json!({ "index": 12, "digest": e.digest().hex() }).to_string()),
                _ => (409, json!({ "message": "stale prev", "prev": last.hex(), "index": 11 }).to_string()),
            }
        });
        let a = RepoAskArgs {
            ask: RepoAsk::Reset { repo: "acme/app" },
            to: "1796734800000",
            reason: "bad push",
            key: &key,
            prev: None,
            edge: Some(&url),
            token_file: Some(&token),
        };
        repo_ask(&config, &a).unwrap();
        let get = seen.recv().unwrap();
        assert_eq!(get.line, "GET /api/v3/repos/acme/app HTTP/1.1");
        assert!(get.headers.contains(&("authorization".into(), "token gyt_secret".into())));
        let first = SignedEntry::decode(&seen.recv().unwrap().body).unwrap();
        assert_eq!(first.bound.prev, None);
        let second = SignedEntry::decode(&seen.recv().unwrap().body).unwrap();
        assert_eq!(second.bound.prev, Some(last));
        assert_eq!(
            second.body,
            ReleaseEntry::RepoReset {
                repo: graftyard_types::RepoId(DbId(42)),
                at: Timestamp(1_796_734_800_000),
                reason: "bad push".into()
            }
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
