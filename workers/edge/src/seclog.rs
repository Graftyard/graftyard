//! F62 group 2: the account's security log, `GET /_t/ui/settings/security-log?q=` (`decisions/DECISIONS.md`,
//! "`security-log`"). The page's `SecurityEvent[]`, newest first, under the account's own web session (a token gets
//! 403, as on the token page).
//!
//! - **Source.** The account's `Identity` chain is its audit log (`design/SHARED.md`, "Identity and tokens"): every
//!   sign-in, password, credential, factor, address, GPG key and site-admin action on the account is an event of a
//!   committed entry there. The edge reads the newest `WINDOW` entries the members still store, from a follower or
//!   learner (`graftyard_lookup::log_rows`, never the leader, so the page costs the leader nothing), and names each
//!   event with GHES 3.22's security-log action (`action`). No new event or format: history committed before this
//!   change shows too.
//! - **Not shown.** Entries older than `graftyard_fold::LOG_KEEP` (30 days), which members archive (F404,
//!   `workers/site/src/logkeep.rs`) and the page drops whether or not they still store them, and anything no event
//!   records: a wrong password commits nothing, so there is no `user.failed_login`, and no request's address or
//!   country is kept, so `ip` and `location` are empty.

use graftyard_identity::email::{CodeFor, EmailEvent};
use graftyard_identity::factors::{FactorEvent, FactorKind, Spend};
use graftyard_identity::gpg::GpgEvent;
use graftyard_identity::{CredentialEvent, CredentialRef, IdentityEvent, SessionEvent, TokenKind};
use graftyard_raft::{EntryBody, LogEntry};
use graftyard_types::{AccountId, ChainId};
use graftyard_wire::Reply;
use serde_json::{Value, json};
use worker::*;

use crate::Ctx;
use crate::api::unavailable;

/// The newest entries of the chain the page reads [guess: an account commits a few entries a sign-in, so a few
/// thousand cover weeks of use].
const WINDOW: u64 = 2_000;
/// The pages one request reads at most: a member's page is at most `LOG_PAGE_BYTES` (1 MiB).
const PAGES: usize = 4;
/// The events the page lists at most, as the fold's `AUDIT_KEEP`.
const SHOWN: usize = graftyard_identity::AUDIT_KEEP;

const DOC: &str = "authentication/keeping-your-account-and-data-secure/reviewing-your-security-log";

pub(crate) async fn serve(c: &Ctx<'_>, req: &Request) -> Result<Reply> {
    let Some(who) = crate::authenticate(c, req).await? else {
        return Ok(Reply::error(401, "Requires authentication", DOC));
    };
    let me = match (who.actor, &who.credential) {
        (graftyard_identity::Actor::User(me), graftyard_identity::Credential::Session(_)) => me.0,
        _ => return Ok(Reply::error(403, "The security log is shown only to a signed-in browser", DOC)),
    };
    let q = req.url()?.query_pairs().find(|(k, _)| k == "q").map(|(_, v)| v.into_owned()).unwrap_or_default();
    let login = crate::ident::login(c, me).await.unwrap_or_default();
    Ok(match Box::pin(entries(c, me)).await {
        Ok(es) => Reply::json(200, Value::Array(filter(log(&login, &recent(es, crate::now())), &q))),
        Err(r) => r,
    })
}

/// The chain's newest stored entries, oldest first.
async fn entries(c: &Ctx<'_>, me: AccountId) -> std::result::Result<Vec<LogEntry<IdentityEvent>>, Reply> {
    let record = match crate::placement(c, me).await {
        Ok(Some(r)) => r,
        Ok(None) => return Err(Reply::not_found()),
        Err(e) => return Err(unavailable(&e)),
    };
    let (b, chain) = (c.bindings(), ChainId::Identity(me));
    let page =
        async |from: u64, to: u64| match Box::pin(graftyard_lookup::log_rows(&b, chain, &record, from, to, 0)).await {
            graftyard_lookup::LogRows::Page(_, bytes) => {
                graftyard_git::export::decode_log_page(&bytes).map_err(|e| unavailable(&e))
            }
            _ => Err(unavailable("no follower of the account's Identity chain answered; retry")),
        };
    // A range above the commit holds no row: the page answers only the member's commit.
    let commit = page(u64::MAX / 2, u64::MAX / 2).await?.commit.0;
    let (mut from, mut out) = (commit.saturating_sub(WINDOW - 1).max(1), Vec::new());
    for _ in 0..PAGES {
        if from > commit {
            break;
        }
        let p = page(from, commit).await?;
        if p.rows.is_empty() {
            break;
        }
        from = p.first.0 + p.rows.len() as u64;
        for row in &p.rows {
            out.push(graftyard_raft::codec::from_bytes(row).map_err(|e| unavailable(&e.to_string()))?);
        }
    }
    Ok(out)
}

/// The entries of the last `LOG_KEEP` at `now`: what the privacy policy says the page shows.
pub fn recent(mut es: Vec<LogEntry<IdentityEvent>>, now: graftyard_types::Timestamp) -> Vec<LogEntry<IdentityEvent>> {
    let keep = graftyard_fold::LOG_KEEP.as_millis() as u64;
    es.retain(|e| e.at.0.saturating_add(keep) >= now.0);
    es
}

/// The page's rows for `entries` (oldest first), newest first: each event GHES 3.22's security log names, at its
/// entry's time. `id` is the entry's index times 100 plus the row's place in the entry, so it is stable.
pub fn log(login: &str, entries: &[LogEntry<IdentityEvent>]) -> Vec<Value> {
    let mut out = Vec::new();
    for e in entries.iter().rev() {
        let EntryBody::Events(evs) = &e.body else { continue };
        let at = graftyard_wire::time::iso(e.at);
        for (n, (action, actor, detail)) in actions(evs).into_iter().enumerate() {
            out.push(json!({
                "id": e.index.0 * 100 + n.min(99) as u64,
                "action": action,
                "actor": actor.unwrap_or_else(|| login.to_owned()),
                "created_at": at,
                "ip": "",
                "location": "",
                "detail": detail,
            }));
            if out.len() == SHOWN {
                return out;
            }
        }
    }
    out
}

/// One entry's rows: `(action, actor when not the account, detail)`. A second factor's enabling, disabling and new
/// recovery codes are told apart by the entry's other factor events, as `decide`'s `AddFactor` and `RemoveFactor`
/// write them; a reset password by the reset code spent beside it.
fn actions(evs: &[IdentityEvent]) -> Vec<(String, Option<String>, String)> {
    let row = |a: &str, d: String| (a.to_owned(), None, d);
    let factor_adds = evs.iter().filter(|e| {
        matches!(e, IdentityEvent::Factor(FactorEvent::Added { kind, .. })
        if !matches!(kind, FactorKind::Recovery { .. }))
    });
    let (adds, removes) = (
        factor_adds.count(),
        evs.iter().filter(|e| matches!(e, IdentityEvent::Factor(FactorEvent::Removed { .. }))).count(),
    );
    let reset = evs.iter().any(|e| matches!(e, IdentityEvent::Email(EmailEvent::CodeUsed { .. })));
    let mut out = Vec::new();
    for ev in evs {
        match ev {
            IdentityEvent::Created(c) => {
                out.push(row("user.create", format!("Account created as {}", c.login.as_str())))
            }
            IdentityEvent::Credential(CredentialEvent::Added { credential, title }) => {
                out.extend(credential_action(credential, true).map(|a| row(a, format!("{title}"))));
            }
            IdentityEvent::Credential(CredentialEvent::Removed { credential }) => {
                out.extend(credential_action(credential, false).map(|a| row(a, String::new())));
            }
            IdentityEvent::Credential(CredentialEvent::Password { .. }) if reset => {
                out.push(row("user.reset_password", "Password reset with an emailed code".into()));
            }
            IdentityEvent::Credential(CredentialEvent::Password { .. }) => {
                out.push(row("user.change_password", "Password changed".into()));
            }
            IdentityEvent::Credential(CredentialEvent::SecondFactor { verifier, .. }) => out.push(match verifier {
                Some(_) => row("two_factor_authentication.add_factor", String::new()),
                None => row("two_factor_authentication.remove_factor", String::new()),
            }),
            IdentityEvent::Session(SessionEvent::Started { method, .. }) => {
                out.push(row("user.login", format!("Signed in with {method:?}").to_lowercase()));
            }
            IdentityEvent::Session(SessionEvent::Ended { .. }) => out.push(row("user.logout", "Session ended".into())),
            IdentityEvent::Audit(a) => out.push(staff(&a.action)),
            IdentityEvent::McpGrant { grant, revoked } => {
                let host = grant.client.0.to_string();
                if *revoked {
                    out.push(row("oauth_authorization.destroy", host));
                } else if grant.generation == 0 {
                    out.push(row("oauth_authorization.create", host));
                }
            }
            IdentityEvent::Email(EmailEvent::Added(a)) => out.push(row("user.add_email", a.as_str().to_owned())),
            IdentityEvent::Email(EmailEvent::Removed(a)) => out.push(row("user.remove_email", a.as_str().to_owned())),
            IdentityEvent::Email(EmailEvent::CodeIssued { code, .. }) if code.code == CodeFor::Reset => {
                out.push(row("user.forgot_password", "Password reset code sent".into()));
            }
            IdentityEvent::Gpg(GpgEvent::Added { key_id, name, .. }) => {
                out.push(row("gpg_key.create", format!("{name} ({key_id:016X})")));
            }
            IdentityEvent::Gpg(GpgEvent::Removed { key_id }) => {
                out.push(row("gpg_key.destroy", format!("{key_id:016X}")))
            }
            IdentityEvent::Factor(FactorEvent::Added { kind: FactorKind::Recovery { .. }, .. }) => {
                out.push(if adds > 0 && removes == 0 {
                    row("two_factor_authentication.enabled", String::new())
                } else {
                    row("two_factor_authentication.recovery_codes_regenerated", String::new())
                });
            }
            IdentityEvent::Factor(FactorEvent::Added { kind, .. }) => {
                let what = match kind {
                    FactorKind::WebAuthn { name, .. } => format!("Security key {name}"),
                    _ => "Authenticator app".into(),
                };
                out.push(row("two_factor_authentication.add_factor", what));
            }
            // A removal beside a new recovery set is the old set it replaces, which the regenerate row tells.
            IdentityEvent::Factor(FactorEvent::Removed { .. })
                if out.iter().any(|r| r.0.ends_with("remove_factor")) =>
            {
                out.push(row("two_factor_authentication.disabled", String::new()));
            }
            IdentityEvent::Factor(FactorEvent::Removed { .. }) if adds == 0 && !recovery_added(evs) => {
                out.push(row("two_factor_authentication.remove_factor", String::new()));
            }
            IdentityEvent::Factor(FactorEvent::Spent { spend: Spend::Recovery(_), .. }) => {
                out.push(row("user.two_factor_recover", String::new()));
            }
            IdentityEvent::Factor(FactorEvent::Spent { .. }) => {
                out.push(row("user.two_factor_challenge_success", String::new()));
            }
            IdentityEvent::Factor(FactorEvent::AttemptFailed { .. }) => {
                out.push(row("user.two_factor_challenge_failure", String::new()));
            }
            _ => {}
        }
    }
    out
}

fn recovery_added(evs: &[IdentityEvent]) -> bool {
    evs.iter().any(|e| matches!(e, IdentityEvent::Factor(FactorEvent::Added { kind: FactorKind::Recovery { .. }, .. })))
}

/// A token or key's create or destroy action: a classic or OAuth token is `oauth_access`, a fine-grained one
/// `personal_access_token`, an SSH key `public_key`. An installation token or refresh token is no user's credential.
fn credential_action(c: &CredentialRef, added: bool) -> Option<&'static str> {
    Some(match (c, added) {
        (CredentialRef::SshKey(_), true) => "public_key.create",
        (CredentialRef::SshKey(_), false) => "public_key.delete",
        (CredentialRef::Token { kind: TokenKind::FineGrained, .. }, true) => "personal_access_token.create",
        (CredentialRef::Token { kind: TokenKind::FineGrained, .. }, false) => "personal_access_token.destroy",
        (CredentialRef::Token { kind: TokenKind::Pat | TokenKind::OAuth | TokenKind::UserToServer, .. }, true) => {
            "oauth_access.create"
        }
        (CredentialRef::Token { kind: TokenKind::Pat | TokenKind::OAuth | TokenKind::UserToServer, .. }, false) => {
            "oauth_access.destroy"
        }
        _ => return None,
    })
}

/// A site admin's `AdminAudit` line (`admin_audit_line`: `"<action> by <login> (<id>): <reason>"`), as GHES names the
/// action, with the admin as actor. An action GHES 3.22's list has no name for keeps its own under `staff.`.
fn staff(line: &str) -> (String, Option<String>, String) {
    let (action, rest) = line.split_once(" by ").unwrap_or((line, ""));
    let admin = rest.split_once(" (").map(|(l, _)| l.to_owned()).filter(|l| !l.is_empty());
    let name = match action {
        "suspend" => "user.suspend".to_owned(),
        "unsuspend" => "user.unsuspend".to_owned(),
        "rename_user" => "user.rename".to_owned(),
        "delete_user" => "user.destroy".to_owned(),
        "create_user" => "user.create".to_owned(),
        "rename_org" => "org.rename".to_owned(),
        "create_org" => "org.create".to_owned(),
        a => format!("staff.{a}"),
    };
    (name, admin, line.to_owned())
}

/// The page's filter, as its mock applies it: `action:<prefix>` on the action, and any other text, case-blind, in the
/// action, detail or location.
pub fn filter(rows: Vec<Value>, q: &str) -> Vec<Value> {
    let q = q.trim().to_lowercase();
    let mut prefix = None;
    let mut text = Vec::new();
    for w in q.split_whitespace() {
        match w.strip_prefix("action:") {
            Some(p) if prefix.is_none() => prefix = Some(p.to_owned()),
            _ => text.push(w),
        }
    }
    let text = text.join(" ");
    rows.into_iter()
        .filter(|r| {
            let s = |k: &str| r[k].as_str().unwrap_or_default().to_owned();
            prefix.as_ref().is_none_or(|p| s("action").starts_with(p.as_str()))
                && (text.is_empty()
                    || format!("{} {} {}", s("action"), s("detail"), s("location")).to_lowercase().contains(&text))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use graftyard_identity::factors::FactorKind;
    use graftyard_identity::{AuditEvent, Fingerprint, SignInMethod, WebSessionId, admin_audit_line};
    use graftyard_raft::{Format, Term, TierSet};
    use graftyard_types::{Digest, Index, Timestamp, Ulid};

    fn entry(index: u64, at: u64, evs: Vec<IdentityEvent>) -> LogEntry<IdentityEvent> {
        LogEntry {
            term: Term(1),
            index: Index(index),
            prev: Digest([0; 32]),
            format: Format { family: 0x14, version: 7 },
            tiers: TierSet::CORE,
            at: Timestamp(at),
            requests: Default::default(),
            extend: None,
            body: EntryBody::Events(evs),
        }
    }

    fn f(e: FactorEvent) -> IdentityEvent {
        IdentityEvent::Factor(e)
    }

    fn totp() -> FactorKind {
        FactorKind::Totp { seed: graftyard_identity::email::Secret(vec![1u8; 20].into()) }
    }

    fn recovery() -> FactorKind {
        FactorKind::Recovery { codes: vec![[0u8; 32]; 16].into() }
    }

    /// Each entry as `decide` writes it names the action GHES 3.22 logs for it, newest first; the factor entries
    /// share event kinds and differ only in what else the entry holds.
    #[test]
    fn each_committed_entry_names_its_ghes_action() {
        let session = WebSessionId(Ulid(7));
        let pat = CredentialRef::Token { hash: [1; 32], kind: TokenKind::Pat };
        let fine = CredentialRef::Token { hash: [2; 32], kind: TokenKind::FineGrained };
        let audit = admin_audit_line(AccountId(graftyard_types::DbId(9)), "boss", "suspend", "spam");
        let es = vec![
            entry(
                1,
                1_000,
                vec![IdentityEvent::Session(SessionEvent::Started { id: session, method: SignInMethod::Password })],
            ),
            // AddFactor, the first: the seed and its recovery set.
            entry(
                2,
                2_000,
                vec![f(FactorEvent::Added { id: 1, kind: totp() }), f(FactorEvent::Added { id: 2, kind: recovery() })],
            ),
            // AddFactor of a new recovery set: the old one goes.
            entry(3, 3_000, vec![f(FactorEvent::Removed { id: 2 }), f(FactorEvent::Added { id: 3, kind: recovery() })]),
            // A sign-in's UseFactor with a recovery code, then a wrong code.
            entry(4, 4_000, vec![f(FactorEvent::Spent { id: 3, spend: Spend::Recovery([5; 32]) })]),
            entry(5, 5_000, vec![f(FactorEvent::AttemptFailed { hash: [6; 32] })]),
            entry(
                6,
                6_000,
                vec![
                    IdentityEvent::Credential(CredentialEvent::Added { credential: pat, title: "ci".into() }),
                    IdentityEvent::Credential(CredentialEvent::Added { credential: fine, title: "deploy".into() }),
                    IdentityEvent::Credential(CredentialEvent::Added {
                        credential: CredentialRef::SshKey(Fingerprint([3; 32])),
                        title: "laptop".into(),
                    }),
                ],
            ),
            entry(7, 7_000, vec![IdentityEvent::Credential(CredentialEvent::Removed { credential: fine })]),
            entry(
                8,
                8_000,
                vec![IdentityEvent::Credential(CredentialEvent::Password {
                    hash: graftyard_identity::email::Secret("h".into()),
                })],
            ),
            // RemoveFactor of the last factor: it and its recovery set.
            entry(9, 9_000, vec![f(FactorEvent::Removed { id: 1 }), f(FactorEvent::Removed { id: 3 })]),
            entry(10, 10_000, vec![IdentityEvent::Audit(AuditEvent { action: audit.clone(), at: Timestamp(10_000) })]),
            entry(11, 11_000, vec![IdentityEvent::Session(SessionEvent::Ended { id: session })]),
            // Entries that log nothing: the counts consumer's cursor.
            entry(12, 12_000, vec![IdentityEvent::CountsCursor(Index(3))]),
        ];
        let rows = log("ana", &es);
        let got: Vec<(&str, &str, u64)> = rows
            .iter()
            .map(|r| (r["action"].as_str().unwrap(), r["actor"].as_str().unwrap(), r["id"].as_u64().unwrap()))
            .collect();
        assert_eq!(
            got,
            [
                ("user.logout", "ana", 1100),
                ("user.suspend", "boss", 1000),
                ("two_factor_authentication.remove_factor", "ana", 900),
                ("two_factor_authentication.disabled", "ana", 901),
                ("user.change_password", "ana", 800),
                ("personal_access_token.destroy", "ana", 700),
                ("oauth_access.create", "ana", 600),
                ("personal_access_token.create", "ana", 601),
                ("public_key.create", "ana", 602),
                ("user.two_factor_challenge_failure", "ana", 500),
                ("user.two_factor_recover", "ana", 400),
                ("two_factor_authentication.recovery_codes_regenerated", "ana", 300),
                ("two_factor_authentication.add_factor", "ana", 200),
                ("two_factor_authentication.enabled", "ana", 201),
                ("user.login", "ana", 100),
            ]
        );
        assert_eq!(rows[0]["created_at"], "1970-01-01T00:00:11Z");
        assert_eq!(rows[1]["detail"], audit.as_ref());
        assert_eq!(rows[6]["detail"], "ci");
    }

    /// The page's filter: an `action:` prefix and free text, case-blind, together.
    #[test]
    fn the_filter_takes_an_action_prefix_and_text() {
        let row = |a: &str, d: &str| json!({ "action": a, "detail": d, "location": "" });
        let rows = vec![
            row("user.login", "signed in with password"),
            row("oauth_access.create", "CI"),
            row("user.logout", ""),
        ];
        let actions = |q: &str| {
            filter(rows.clone(), q).iter().map(|r| r["action"].as_str().unwrap().to_owned()).collect::<Vec<_>>()
        };
        assert_eq!(actions("action:user.log"), ["user.login", "user.logout"]);
        assert_eq!(actions("action:user. PASSWORD"), ["user.login"]);
        assert_eq!(actions("ci"), ["oauth_access.create"]);
        assert_eq!(actions(""), ["user.login", "oauth_access.create", "user.logout"]);
    }

    /// F404: the page shows the last `LOG_KEEP`, both sides of the boundary, whatever the members still store.
    #[test]
    fn the_page_keeps_the_last_thirty_days() {
        const DAY: u64 = 86_400_000;
        let now = Timestamp(100 * DAY);
        let es = vec![entry(1, 70 * DAY - 1, vec![]), entry(2, 70 * DAY, vec![]), entry(3, 99 * DAY, vec![])];
        let kept: Vec<u64> = recent(es, now).iter().map(|e| e.index.0).collect();
        assert_eq!(kept, [2, 3]);
    }
}
