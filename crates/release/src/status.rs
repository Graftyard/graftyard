//! The vault's and `graft-runners`' status as `graft-ops` reads it (`decisions/DECISIONS.md`, "`status-pull`"; the
//! lead's ruling (d) on M7-WP12's remainder). Each Worker lives in an account the install's pager cannot reach, so
//! each answers a token-gated `GET /status` with the JSON below, and the install's `graft-ops` reads both on its
//! minute cron and pages through its own pager (`pager-from-ae`). A status that cannot be read, or that is stale, pages
//! as a lag would, so a stopped Worker or a broken token is seen the way a heartbeat would show it. Pure: the Workers
//! hosts make the calls.

use serde::{Deserialize, Serialize};

/// The header a status read carries: `Authorization: Bearer <STATUS_TOKEN>`.
pub const AUTHORIZATION: &str = "authorization";
/// A vault that trails the feed this far, with feed pages left unread, pages [guess], as the vault's own log line
/// alarms (`graftyard_vault::LAG_ALARM_MS`).
pub const VAULT_LAG_ALARM_MS: u64 = 5 * 60_000;
/// A vault status older than this pages as stale: ten of its minute crons [guess].
pub const VAULT_STALE_MS: u64 = 10 * 60_000;
/// A `graft-runners` status older than this pages as stale: four of its 5-minute sweeps [guess].
pub const RUNNERS_STALE_MS: u64 = 20 * 60_000;
/// How often `graft-ops` repeats a page whose cause lasts (unread, stale, lag, a failed pass, a vCPU stop, an executor
/// page) [guess], as the account vCPU page repeats. The pager ledger holds the cause's key this long, for every
/// isolate (`crate::pager::causes`).
pub const REPEAT_MS: u64 = 60 * 60_000;

/// Whether a status request's `Authorization` header carries `want` as its bearer token, compared in constant time.
/// An empty `want` admits nothing.
pub fn token_ok(want: &str, header: Option<&str>) -> bool {
    let got = header.and_then(|h| h.strip_prefix("Bearer ")).unwrap_or("");
    !want.is_empty() && got.len() == want.len() && got.bytes().zip(want.bytes()).fold(0u8, |a, (x, y)| a | (x ^ y)) == 0
}

/// What the vault's last invocation saw (`workers/vault`, `status`), written to its unlocked `state/status` by each
/// feed invocation and to `state/status-copy` by each copy invocation, and answered merged (`merged`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultStatus {
    /// When the invocation ended, ms since the epoch.
    pub at: u64,
    /// How far the newest stored feed object trails `at`, by its minute; `None` before the first. Kept for the
    /// operator, never paged: an install that commits nothing writes no feed object, so this grows on an idle install.
    pub lag_ms: Option<u64>,
    /// How far the vault trailed the feed in this invocation: the largest `lag_ms` of a pass that stopped at its page
    /// bound with feed pages left unread; `None` when every pass read the feed to its end. This is what pages.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub behind_ms: Option<u64>,
    /// Copies the install could no longer serve, and repository rows that did not decode, since the vault began, as
    /// the invocation's last pass that ran read them: 0 when its first pass failed (the error says why), which pages
    /// nothing new, since a total pages once.
    pub missed: u64,
    pub undecoded: u64,
    /// The pass's error, when one stopped it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// When the last copy invocation ended, and its pass's error (`decisions/DECISIONS.md`, "`vault-copy-cron`"):
    /// `Some(0)` when no copy invocation has written a status, which pages as stale; `None` from a vault built before
    /// the copies had their own cron, which pages nothing for them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy_error: Option<String>,
    /// F406: the account purges the vault is erasing (`graftyard_vault::purge`); `None` from a vault built before them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purges: Option<VaultPurges>,
}

/// The vault's account purges, as its last feed pass saw them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultPurges {
    /// Purges whose chain the install answers 404 for, or whose marker is recent, before their erasure.
    pub pending: u64,
    /// `feed/` objects compaction held back because they hold a pending purge's rows.
    pub held: u64,
    /// Purges whose erasure a delete has refused for a day: the vault keeps their bytes past 35 days.
    pub stuck: u64,
    /// Purge markers the vault could not trust (another account's, or on a chain whose rows did not follow), since it
    /// began.
    pub unverified: u64,
    /// The brake, with the purges that engaged it: no chain is erased until the customer releases it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brake: Option<u64>,
    /// How far compaction trails the `feed/` objects past their lock.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compact_behind_ms: Option<u64>,
}

/// Compaction this far behind pages (`graftyard_vault::purge::COMPACT_BEHIND_ALARM_MS`).
pub const VAULT_COMPACT_ALARM_MS: u64 = 2 * 86_400_000;

/// The feed invocation's status with the copy invocation's, if it wrote one, as `GET /status` answers them: the copy
/// side's time and error. Its missed copies are the feed side's to count, once it removes them from what is owed.
pub fn merged(feed: VaultStatus, copy: Option<VaultStatus>) -> VaultStatus {
    let (copy_at, copy_error) = copy.map_or((0, None), |c| (c.at, c.error));
    VaultStatus { copy_at: Some(copy_at), copy_error, ..feed }
}

/// What `graft-runners`' passes saw (`workers/runners`, the `RunnerBox` named `status`): the last pass, and the newest
/// pass that skipped starts at `RUNNER_VCPU_STOP_PCT`, which the object keeps when a later pass skipped none, so a
/// webhook pass's stop is not hidden by the sweep after it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunnersStatus {
    /// When the last pass ended, ms since the epoch.
    pub at: u64,
    /// The last pass's errors (a failed demand read, register, start, delete or destroy).
    pub errors: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop: Option<VcpuStop>,
}

/// A pass that skipped starts: when, how many, and the runner account's hosted vCPU against its limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VcpuStop {
    pub at: u64,
    pub skipped: u32,
    pub used_vcpu: u32,
    pub account_vcpu: u32,
}

/// One page a status read raises: its key, its line, and whether it repeats every `REPEAT_MS` while its cause lasts
/// (`false`: once, for a count that only grows).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alarm {
    pub key: String,
    pub line: String,
    pub repeat: bool,
}

impl Alarm {
    /// How long the pager ledger holds this alarm's key once it pages: `REPEAT_MS` for a lasting cause, `None` (the
    /// ledger's `ONCE_KEEP_MS`) for a count that only grows.
    pub fn repeat_ms(&self) -> Option<u64> {
        self.repeat.then_some(REPEAT_MS)
    }
}

fn alarm(key: impl Into<String>, line: String, repeat: bool) -> Alarm {
    Alarm { key: key.into(), line, repeat }
}

/// The vault's pages from one read at `now`: unread, stale, a copy invocation stale or never seen, a failed copy pass,
/// trailing the feed past `VAULT_LAG_ALARM_MS` with pages left unread, a failed pass, and each new total of missed
/// copies or undecodable rows. A healthy or idle vault pages nothing; a vault whose feed or copy cron stops pages as
/// stale.
pub fn vault_alarms(read: Result<VaultStatus, String>, now: u64) -> Vec<Alarm> {
    let s = match read {
        Ok(s) => s,
        Err(e) => return vec![alarm("vault unread", format!("PAGE graft-ops: vault status unread: {e}"), true)],
    };
    let age = now.saturating_sub(s.at);
    if age > VAULT_STALE_MS {
        return vec![alarm(
            "vault stale",
            format!("PAGE graft-ops: vault status is {} s old: no vault invocation finished since", age / 1000),
            true,
        )];
    }
    let mut out = Vec::new();
    if let Some(at) = s.copy_at.filter(|at| now.saturating_sub(*at) > VAULT_STALE_MS) {
        let line = match at {
            0 => "PAGE graft-ops: no vault copy invocation has finished: is its copy cron set?".to_string(),
            at => format!(
                "PAGE graft-ops: vault copy status is {} s old: no copy invocation finished since",
                now.saturating_sub(at) / 1000
            ),
        };
        out.push(alarm("vault copy stale", line, true));
    }
    if let Some(e) = &s.copy_error {
        out.push(alarm("vault copy error", format!("PAGE graft-ops: the vault's last copy pass failed: {e}"), true));
    }
    if let Some(l) = s.behind_ms.filter(|l| *l > VAULT_LAG_ALARM_MS) {
        let line = format!("PAGE graft-ops: the vault trails the feed by {} s with feed pages left unread", l / 1000);
        out.push(alarm("vault lag", line, true));
    }
    if let Some(e) = &s.error {
        out.push(alarm("vault error", format!("PAGE graft-ops: the vault's last pass failed: {e}"), true));
    }
    if s.missed > 0 {
        out.push(alarm(
            format!("vault missed {}", s.missed),
            format!("PAGE graft-ops: the vault missed {} copies", s.missed),
            false,
        ));
    }
    if s.undecoded > 0 {
        let line = format!("PAGE graft-ops: the vault could not decode {} repository rows", s.undecoded);
        out.push(alarm(format!("vault undecoded {}", s.undecoded), line, false));
    }
    if let Some(p) = &s.purges {
        if let Some(n) = p.brake {
            let line = format!(
                "PAGE graft-ops: vault purge brake: {n} account purges in a week paused every erasure; if they are \
                 real, the customer runs graftyard vault purge --release-brake"
            );
            out.push(alarm("vault purge brake", line, true));
        }
        if p.stuck > 0 {
            let line =
                format!("PAGE graft-ops: the vault could not delete {} purged chains' objects for a day", p.stuck);
            out.push(alarm("vault purge stuck", line, true));
        }
        if p.unverified > 0 {
            let line = format!("PAGE graft-ops: the vault could not trust {} purge markers", p.unverified);
            out.push(alarm(format!("vault purge unverified {}", p.unverified), line, false));
        }
        if let Some(b) = p.compact_behind_ms.filter(|b| *b > VAULT_COMPACT_ALARM_MS) {
            let line = format!("PAGE graft-ops: vault compaction trails the feed's lock by {} h", b / 3_600_000);
            out.push(alarm("vault compaction behind", line, true));
        }
    }
    out
}

/// `graft-runners`' pages from one read at `now`: unread, stale, and starts stopped at the account's vCPU by a pass
/// within the last `RUNNERS_STALE_MS`.
pub fn runners_alarms(read: Result<RunnersStatus, String>, now: u64) -> Vec<Alarm> {
    let s = match read {
        Ok(s) => s,
        Err(e) => return vec![alarm("runners unread", format!("PAGE graft-ops: runners status unread: {e}"), true)],
    };
    let age = now.saturating_sub(s.at);
    if age > RUNNERS_STALE_MS {
        let line = format!("PAGE graft-ops: graft-runners status is {} s old: no pass finished since", age / 1000);
        return vec![alarm("runners stale", line, true)];
    }
    match s.stop.filter(|x| now.saturating_sub(x.at) <= RUNNERS_STALE_MS) {
        Some(x) => {
            let line = format!(
                "PAGE graft-ops: graft-runners skipped {} starts at {} of {} runner-account vCPU",
                x.skipped, x.used_vcpu, x.account_vcpu
            );
            vec![alarm("runners vcpu", line, true)]
        }
        None => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_000_000_000;

    fn vault(at: u64) -> VaultStatus {
        VaultStatus { at, lag_ms: Some(30_000), ..VaultStatus::default() }
    }

    fn keys(a: &[Alarm]) -> Vec<&str> {
        a.iter().map(|a| a.key.as_str()).collect()
    }

    #[test]
    fn only_the_status_token_as_a_bearer_reads() {
        assert!(token_ok("s3cret", Some("Bearer s3cret")));
        for bad in [None, Some("s3cret"), Some("Bearer s3cre"), Some("Bearer s3cret "), Some("bearer s3cret")] {
            assert!(!token_ok("s3cret", bad), "{bad:?}");
        }
        assert!(!token_ok("", Some("Bearer ")), "an unset token admits nothing");
    }

    #[test]
    fn a_healthy_vault_pages_nothing_and_each_fault_its_own_key() {
        assert!(vault_alarms(Ok(vault(NOW - 60_000)), NOW).is_empty());
        let unread = vault_alarms(Err("HTTP 401".into()), NOW);
        assert_eq!(unread[0].line, "PAGE graft-ops: vault status unread: HTTP 401");
        assert_eq!(keys(&vault_alarms(Ok(vault(NOW - VAULT_STALE_MS - 1)), NOW)), ["vault stale"]);
        assert!(vault_alarms(Ok(vault(NOW - VAULT_STALE_MS)), NOW).is_empty(), "at the bound is not stale");
        let behind = VaultStatus { lag_ms: Some(40_000), behind_ms: Some(VAULT_LAG_ALARM_MS + 1), ..vault(NOW) };
        assert_eq!(keys(&vault_alarms(Ok(behind), NOW)), ["vault lag"], "trailing the feed pages, however it ended");
        let at_bound = VaultStatus { behind_ms: Some(VAULT_LAG_ALARM_MS), ..vault(NOW) };
        assert!(vault_alarms(Ok(at_bound), NOW).is_empty());
        let counts = VaultStatus { missed: 6, undecoded: 1, error: Some("401".into()), ..vault(NOW) };
        assert_eq!(keys(&vault_alarms(Ok(counts), NOW)), ["vault error", "vault missed 6", "vault undecoded 1"]);
        // F406: pending purges and held objects alone page nothing; the brake, a stuck erasure, untrusted markers and
        // compaction past its bound each page.
        let quiet =
            VaultPurges { pending: 3, held: 40, compact_behind_ms: Some(VAULT_COMPACT_ALARM_MS), ..Default::default() };
        assert!(vault_alarms(Ok(VaultStatus { purges: Some(quiet), ..vault(NOW) }), NOW).is_empty());
        let loud = VaultPurges {
            stuck: 1,
            unverified: 2,
            brake: Some(31),
            compact_behind_ms: Some(VAULT_COMPACT_ALARM_MS + 1),
            ..Default::default()
        };
        let a = vault_alarms(Ok(VaultStatus { purges: Some(loud), ..vault(NOW) }), NOW);
        assert_eq!(
            keys(&a),
            ["vault purge brake", "vault purge stuck", "vault purge unverified 2", "vault compaction behind"]
        );
        assert!(a[0].line.contains("graftyard vault purge --release-brake"));
    }

    /// `vault-copy-cron`: the copy invocation pages on its own. A vault whose copy cron never fired (no copy status)
    /// pages stale, as one whose copy status is older than `VAULT_STALE_MS`; a failed copy pass pages its error; a
    /// fresh copy status pages nothing; a vault from before the split, which has no copy side, pages nothing for it.
    #[test]
    fn a_copy_invocation_that_stops_or_fails_pages_on_its_own() {
        let feed = vault(NOW - 60_000);
        assert!(vault_alarms(Ok(feed.clone()), NOW).is_empty(), "no copy side: nothing pages for it");
        let none = merged(feed.clone(), None);
        assert_eq!(keys(&vault_alarms(Ok(none.clone()), NOW)), ["vault copy stale"]);
        assert!(vault_alarms(Ok(none), NOW)[0].line.contains("copy cron"));
        let fresh = merged(feed.clone(), Some(vault(NOW - 30_000)));
        assert!(vault_alarms(Ok(fresh), NOW).is_empty());
        let old = merged(feed.clone(), Some(vault(NOW - VAULT_STALE_MS - 1)));
        assert_eq!(keys(&vault_alarms(Ok(old), NOW)), ["vault copy stale"]);
        let failed = merged(feed.clone(), Some(VaultStatus { error: Some("401".into()), ..vault(NOW) }));
        assert_eq!(keys(&vault_alarms(Ok(failed), NOW)), ["vault copy error"]);
        // The feed side's own fields stand: a copy side's missed count is not the total.
        let m = merged(VaultStatus { missed: 3, ..feed }, Some(VaultStatus { missed: 9, ..vault(NOW) }));
        assert_eq!((m.missed, m.copy_at), (3, Some(NOW)));
        // A status JSON from before the split decodes, with no copy side.
        let old: VaultStatus = serde_json::from_str(r#"{"at":1,"lag_ms":null,"missed":0,"undecoded":0}"#).unwrap();
        assert_eq!(old.copy_at, None);
    }

    /// An install that committed nothing for 30 minutes: its newest feed object is 30 minutes old, and the vault's
    /// passes read the feed to its end every minute. Nothing pages, on any read, however long it stays idle.
    #[test]
    fn an_idle_install_pages_nothing() {
        for minute in 0..120 {
            let now = NOW + minute * 60_000;
            let idle = VaultStatus { lag_ms: Some(30 * 60_000 + minute * 60_000), ..vault(now - 20_000) };
            let paged: Vec<String> = vault_alarms(Ok(idle), now).into_iter().map(|a| a.line).collect();
            assert!(paged.is_empty(), "minute {minute} paged {paged:?}");
        }
    }

    #[test]
    fn runners_page_on_a_recent_vcpu_stop_unread_or_stale() {
        let s = RunnersStatus { at: NOW - 60_000, errors: 2, stop: None };
        assert!(runners_alarms(Ok(s.clone()), NOW).is_empty(), "errors alone do not page");
        let stop = VcpuStop { at: NOW - 3 * 60_000, skipped: 5, used_vcpu: 28, account_vcpu: 40 };
        let later = RunnersStatus { stop: Some(stop), ..s.clone() };
        assert_eq!(
            runners_alarms(Ok(later.clone()), NOW)[0].line,
            "PAGE graft-ops: graft-runners skipped 5 starts at 28 of 40 runner-account vCPU"
        );
        let old = RunnersStatus { stop: Some(VcpuStop { at: NOW - RUNNERS_STALE_MS - 1, ..stop }), ..later };
        assert!(runners_alarms(Ok(old), NOW).is_empty(), "a stop past the window has cleared");
        assert_eq!(
            keys(&runners_alarms(Ok(RunnersStatus { at: NOW - RUNNERS_STALE_MS - 1, ..s }), NOW)),
            ["runners stale"]
        );
        assert_eq!(keys(&runners_alarms(Err("no answer".into()), NOW)), ["runners unread"]);
    }

    /// Through the pager ledger every isolate shares (F393): each call below could be a fresh isolate.
    #[test]
    fn a_lasting_cause_repeats_hourly_and_a_count_pages_once_per_total() {
        let mut ledger = std::collections::BTreeMap::new();
        let mut due = |a: &Alarm, now: u64| {
            crate::pager::apply(&mut ledger, &crate::pager::causes([(a.key.as_str(), a.repeat_ms())], now)) == [true]
        };
        let unread = &vault_alarms(Err("x".into()), NOW)[0];
        assert!(due(unread, NOW));
        assert!(!due(unread, NOW + REPEAT_MS - 1));
        assert!(due(unread, NOW + REPEAT_MS));
        let six = &vault_alarms(Ok(VaultStatus { missed: 6, ..vault(NOW) }), NOW)[0];
        assert!(due(six, NOW));
        assert!(!due(six, NOW + 10 * REPEAT_MS), "the same total never pages again");
        let seven = &vault_alarms(Ok(VaultStatus { missed: 7, ..vault(NOW) }), NOW)[0];
        assert!(due(seven, NOW), "a new total pages");
    }
}
