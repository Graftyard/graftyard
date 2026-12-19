//! Paging (`build/BUILD-PLAN.md`, M7-WP12; `decisions/DECISIONS.md`, "`pager-from-ae`"): every `PAGE` writer keeps its
//! `PAGE ...` line in Workers Logs and also writes one Analytics Engine point to the install's `pages` dataset
//! (`point`). `graft-ops`'s pager cron reads that dataset every minute through the Analytics Engine SQL API with the
//! read token (`query`, `parse`), sends each page it has not sent to the operator's destination (`Dest`, `send`), and
//! writes a `sent` marker point for it, so a later run skips it (`due`). A failed send writes no marker and is sent
//! again on the next run. Each run also calls the destination's heartbeat, so the operator's own tool alerts when
//! `graft-ops` stops running. Pure: the Workers hosts make the calls.
//!
//! No request path calls the Cloudflare API: the edge and the other writers only write points through their
//! `PAGES` binding, and only the cron reads them.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The binding every `PAGE` writer writes its point through. A script without it writes the log line alone.
pub const PAGES_BINDING: &str = "PAGES";
/// `index1` of a `sent` marker; a page's `index1` is its writer's name (`graft-ops`, `edge`, ...).
pub const SENT: &str = "sent";
/// How far back each pager run reads [guess: Analytics Engine points are queryable within seconds, and a run that
/// failed for this long has paged its own failure]. A page older than this that was never sent is not sent.
pub const LOOKBACK_S: u64 = 15 * 60;
/// Pages one run sends at most; the rest wait for the next run [guess].
pub const SEND_MAX: usize = 20;
/// A page line's characters kept in its point [guess: a blob holds far more, and the full line stays in Workers Logs].
pub const LINE_MAX: usize = 1_000;

/// One page as its point carries it: `index1` the writer, `blob1` the page's id, `blob2` the line, `double1` the
/// writer's clock in ms. A `sent` marker is the same shape with `index1` = `SENT` and its page's id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page {
    pub id: String,
    pub source: String,
    pub line: String,
    pub at: u64,
}

/// The point a writer sends for `line`: (`indexes`, `blobs`, `doubles`). `id` is the writer's random id for this page
/// (16 hex characters), which the destination's dedup key also carries.
pub fn point(source: &str, id: &str, line: &str, at: u64) -> ([String; 1], [String; 2], [f64; 1]) {
    let cut = line.char_indices().nth(LINE_MAX).map_or(line.len(), |(i, _)| i);
    ([source.into()], [id.into(), line[..cut].into()], [at as f64])
}

/// A dataset name the query may name: letters, digits and `_`, as Analytics Engine dataset names are, so no variable
/// can put SQL into the query.
pub fn dataset_ok(name: &str) -> bool {
    !name.is_empty() && name.len() <= 64 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// The pager's query over `dataset` from `now_s - LOOKBACK_S`: each page id with its writer, line and time, and
/// whether a `sent` marker for it exists. Grouped by id, so a page and its marker meet in one row.
pub fn query(dataset: &str, now_s: u64) -> Result<String, String> {
    if !dataset_ok(dataset) {
        return Err(format!("{dataset:?} is not a dataset name"));
    }
    let since = now_s.saturating_sub(LOOKBACK_S);
    Ok(format!(
        "SELECT blob1 AS id, argMax(index1, double1) AS source, argMax(blob2, double1) AS line, \
         min(double1) AS at, countIf(index1 = '{SENT}') AS sent \
         FROM {dataset} WHERE timestamp >= toDateTime({since}) GROUP BY id \
         HAVING countIf(index1 != '{SENT}') > 0 ORDER BY at LIMIT 200 FORMAT JSON"
    ))
}

/// The rows of `query`'s answer (`{"data": [...]}`): every page, with whether it was sent. A row whose id or time is
/// missing is dropped.
pub fn parse(v: &Value) -> Vec<(Page, bool)> {
    let num = |x: &Value| x.as_f64().or_else(|| x.as_str().and_then(|s| s.parse().ok()));
    v["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let id = r["id"].as_str().filter(|s| !s.is_empty())?.to_owned();
            let at = num(&r["at"])? as u64;
            let sent = num(&r["sent"]).unwrap_or(0.0) > 0.0;
            let source = r["source"].as_str().unwrap_or("").to_owned();
            let line = r["line"].as_str().unwrap_or("").to_owned();
            Some((Page { id, source, line, at }, sent))
        })
        .collect()
}

/// The pages a run may send, oldest first, at most `SEND_MAX`: those with no `sent` marker. A page whose marker is not
/// queryable yet is still here; the ledger's `sending` hold keeps a second run from sending it (F296).
pub fn due(rows: Vec<(Page, bool)>) -> Vec<Page> {
    let mut out: Vec<Page> = rows.into_iter().filter(|(_, sent)| !sent).map(|(p, _)| p).collect();
    out.sort_by_key(|p| p.at);
    out.truncate(SEND_MAX);
    out
}

/// The registry object that holds an install's pager ledger (`decisions/DECISIONS.md`, "`pager-ledger`"): the object
/// `pager` on the first non-spare site that answers, in id order. Every `graft-ops` isolate reads and writes the same
/// rows, and a Durable Object reads its own write at once, which an Analytics Engine marker does not (F393, F296).
pub const LEDGER_OBJECT: &str = "pager";
/// How long a run holds a page id it is about to send, so a second run skips it [guess: a run sends at most `SEND_MAX`
/// pages of at most 10 s each]. A run that dies before it says sent or failed lets the page go again after this.
pub const SENDING_MS: u64 = 5 * 60_000;
/// How long the ledger keeps a sent page's id: twice `LOOKBACK_S`, so no run that can still read the page sends it again.
pub const SENT_KEEP_MS: u64 = 2 * LOOKBACK_S * 1000;
/// How long a page that goes once per key, such as a count's total, holds its key [guess: a total no one fixed in a
/// month pages again, and the ledger's rows stay bounded].
pub const ONCE_KEEP_MS: u64 = 30 * 24 * 3_600_000;

/// One ledger row: `key` is held until `until` (epoch ms). A key with no row, or a row past its `until`, is free.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hold {
    pub key: String,
    pub until: u64,
}

/// One call to the ledger (`apply`): free `drop`, write `set`, then grant each `claim` whose key is free and hold it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedgerCall {
    pub now: u64,
    #[serde(default)]
    pub claim: Vec<Hold>,
    #[serde(default)]
    pub set: Vec<Hold>,
    #[serde(default)]
    pub drop: Vec<String>,
}

/// Applies `call` to the ledger's `rows` (key to `until`) and answers, per claim, whether it was granted. Rows past
/// their `until` are removed first. The registry object runs it with nothing awaited between its read and its write,
/// so two runs' claims of one key never both win.
pub fn apply(rows: &mut std::collections::BTreeMap<String, u64>, call: &LedgerCall) -> Vec<bool> {
    rows.retain(|_, until| *until > call.now);
    for k in &call.drop {
        rows.remove(k);
    }
    for h in &call.set {
        rows.insert(h.key.clone(), h.until);
    }
    call.claim
        .iter()
        .map(|h| {
            let free = !rows.contains_key(&h.key);
            if free {
                rows.insert(h.key.clone(), h.until);
            }
            free
        })
        .collect()
}

fn sent_key(id: &str) -> String {
    format!("sent {id}")
}

/// The claims a pager run makes on the pages `due` answered before it sends them: each held `SENDING_MS`. The run
/// sends only the pages its claim was granted.
pub fn sending(due: &[Page], now: u64) -> LedgerCall {
    let claim = due.iter().map(|p| Hold { key: sent_key(&p.id), until: now + SENDING_MS }).collect();
    LedgerCall { now, claim, ..LedgerCall::default() }
}

/// What a pager run writes once its sends are done: each page `sent` kept `SENT_KEEP_MS`, and each that `failed` freed,
/// so the next run sends it again.
pub fn sent(sent: &[&str], failed: &[&str], now: u64) -> LedgerCall {
    LedgerCall {
        now,
        set: sent.iter().map(|id| Hold { key: sent_key(id), until: now + SENT_KEEP_MS }).collect(),
        drop: failed.iter().map(|id| sent_key(id)).collect(),
        ..LedgerCall::default()
    }
}

/// The claims causes make before they page, one per `(key, repeat_ms)`: each held `repeat_ms`, so a lasting cause pages
/// again once that has passed, or `ONCE_KEEP_MS` for a cause that pages once (`status::Alarm::repeat` false).
pub fn causes<'a>(keys: impl IntoIterator<Item = (&'a str, Option<u64>)>, now: u64) -> LedgerCall {
    let claim = keys
        .into_iter()
        .map(|(key, repeat_ms)| Hold {
            key: format!("cause {key}"),
            until: now.saturating_add(repeat_ms.unwrap_or(ONCE_KEEP_MS)),
        })
        .collect();
    LedgerCall { now, claim, ..LedgerCall::default() }
}

/// The operator's paging destination, the JSON text `graftyard alerts init` stores in the `PAGER_DEST` secret.
/// `heartbeat`, when set, is called with a `GET` each run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dest {
    #[serde(flatten)]
    pub to: To,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heartbeat: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum To {
    /// PagerDuty's Events API v2, with the page id as `dedup_key`, so a page sent twice opens one incident.
    Pagerduty { routing_key: String },
    /// A Slack incoming webhook.
    Slack { url: String },
    /// Any HTTPS endpoint, sent the page as JSON.
    Webhook { url: String },
}

pub const PAGERDUTY_EVENTS: &str = "https://events.pagerduty.com/v2/enqueue";

impl Dest {
    /// Parses and checks a destination: every URL is `https://`.
    pub fn parse(text: &str) -> Result<Dest, String> {
        let d: Dest = serde_json::from_str(text).map_err(|e| format!("not a pager destination: {e}"))?;
        let https = |u: &str| u.starts_with("https://") && u.len() > "https://".len();
        match &d.to {
            To::Pagerduty { routing_key } if routing_key.is_empty() => return Err("an empty routing_key".into()),
            To::Slack { url } | To::Webhook { url } if !https(url) => return Err(format!("{url:?} is not https")),
            _ => {}
        }
        if let Some(h) = &d.heartbeat
            && !https(h)
        {
            return Err(format!("heartbeat {h:?} is not https"));
        }
        Ok(d)
    }

    /// The `POST` that sends `page` for `install`: its URL and JSON body.
    pub fn send(&self, install: &str, page: &Page) -> (String, Value) {
        let summary = format!("graftyard {install}: {}", page.line);
        match &self.to {
            To::Pagerduty { routing_key } => (
                PAGERDUTY_EVENTS.into(),
                json!({
                    "routing_key": routing_key,
                    "event_action": "trigger",
                    "dedup_key": format!("graftyard-{install}-{}", page.id),
                    "payload": {
                        "summary": summary.chars().take(1_024).collect::<String>(),
                        "source": page.source,
                        "severity": "critical",
                        "custom_details": { "line": page.line, "at_ms": page.at, "id": page.id },
                    },
                }),
            ),
            To::Slack { url } => (url.clone(), json!({ "text": summary })),
            To::Webhook { url } => (url.clone(), json!({ "install": install, "page": page })),
        }
    }
}

/// Distinct alarm keys one isolate remembers as paged (`Once`) [guess: far more than the alarms a healthy install
/// raises in an isolate's life]. At the cap it forgets them all, so a key may page again rather than memory grow.
pub const ONCE_MAX: usize = 1_024;

/// The alarm keys an isolate has paged (`decisions/DECISIONS.md`, "`alarm-pages`"): a design alarm that fires on
/// every run or every refused append, such as a fold audit mismatch or a follower in `cannot_follow`, pages once per
/// isolate per key, and its line still goes to Workers Logs each time.
#[derive(Debug, Default)]
pub struct Once(std::collections::BTreeSet<String>);

impl Once {
    /// Pages each `(key, line)` whose key this isolate has not paged yet, through `page`, and returns how many it paged.
    pub fn send(&mut self, alarms: impl IntoIterator<Item = (String, String)>, mut page: impl FnMut(&str)) -> usize {
        let mut sent = 0;
        for (key, line) in alarms {
            if self.0.contains(&key) {
                continue;
            }
            if self.0.len() >= ONCE_MAX {
                self.0.clear();
            }
            self.0.insert(key);
            page(&line);
            sent += 1;
        }
        sent
    }
}

/// The test page `graftyard alerts init` sends, which says where it came from.
pub fn test_page(id: &str, at: u64) -> Page {
    Page {
        id: id.into(),
        source: "graftyard alerts init".into(),
        line: "PAGE test: graftyard alerts init reached this destination; no action needed".into(),
        at,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(id: &str, at: u64) -> Page {
        Page { id: id.into(), source: "graft-ops".into(), line: format!("PAGE graft-ops: {id}"), at }
    }

    #[test]
    fn a_page_is_due_until_its_marker_says_it_went() {
        let rows = vec![(page("c", 30), false), (page("a", 10), true), (page("b", 20), false)];
        let got: Vec<String> = due(rows).into_iter().map(|p| p.id).collect();
        assert_eq!(got, ["b", "c"], "a marked page is skipped, oldest first");
        let many: Vec<(Page, bool)> =
            (0..SEND_MAX as u64 + 5).rev().map(|i| (page(&format!("p{i}"), i), false)).collect();
        let sent = due(many);
        assert_eq!(sent.len(), SEND_MAX);
        assert_eq!(sent[0].at, 0, "the oldest go first when a run is capped");
    }

    /// F393 and F296: every `graft-ops` cron run below is a fresh isolate that remembers nothing, as LR-8b's and BF-84's
    /// runs often were; only the ledger carries over, as the registry object `pager` keeps it. A lasting cause pages
    /// once an hour, and a page whose `sent` marker is not queryable yet goes once, not again 60 s later (LR-5's
    /// `b29d553d…` went twice to a webhook).
    #[test]
    fn fresh_isolates_sharing_the_ledger_page_a_cause_hourly_and_send_a_page_once() {
        use crate::status::REPEAT_MS;
        type Ledger = std::collections::BTreeMap<String, u64>;
        // One run: the status cron claims the cause, then the pager claims each unmarked page, sends those it was
        // granted, and records them sent. `sends` is the destination's log; `paged` counts the cause's pages.
        fn run(ledger: &mut Ledger, sends: &mut Vec<String>, paged: &mut usize, now: u64, rows: Vec<(Page, bool)>) {
            *paged += usize::from(apply(ledger, &causes([("vault copy stale", Some(REPEAT_MS))], now)) == [true]);
            let due = due(rows);
            let granted = apply(ledger, &sending(&due, now));
            let went: Vec<&str> = due.iter().zip(granted).filter(|(_, g)| *g).map(|(p, _)| p.id.as_str()).collect();
            sends.extend(went.iter().map(|s| s.to_string()));
            apply(ledger, &sent(&went, &[], now));
        }
        let (mut ledger, mut sends, mut paged) = (Ledger::new(), Vec::new(), 0);
        let t0 = 1_000_000_000;
        let p = page("b29d553d", t0);
        for (m, marked) in [(0, false), (1, false), (2, false), (3, true)] {
            run(&mut ledger, &mut sends, &mut paged, t0 + m * 60_000, vec![(p.clone(), marked)]);
        }
        assert_eq!(sends, ["b29d553d"], "one send, though two later runs read no marker");
        for m in 4..60 {
            run(&mut ledger, &mut sends, &mut paged, t0 + m * 60_000, Vec::new());
        }
        assert_eq!(paged, 1, "an hour of fresh isolates pages the lasting cause once");
        run(&mut ledger, &mut sends, &mut paged, t0 + REPEAT_MS, Vec::new());
        assert_eq!(paged, 2, "and again at the hour");
        // A failed send is freed, so the next run sends it; a run that died holding a page frees it at `SENDING_MS`.
        let (q, t1) = (vec![page("q", t0)], t0 + 2 * REPEAT_MS);
        assert_eq!(apply(&mut ledger, &sending(&q, t1)), [true]);
        apply(&mut ledger, &sent(&[], &["q"], t1));
        assert_eq!(apply(&mut ledger, &sending(&q, t1 + 60_000)), [true], "a failed send goes again next run");
        assert_eq!(apply(&mut ledger, &sending(&q, t1 + 60_000 + SENDING_MS - 1)), [false]);
        assert_eq!(apply(&mut ledger, &sending(&q, t1 + 60_000 + SENDING_MS)), [true], "a dead run's hold lapses");
        // A count's page goes once, and its key is kept `ONCE_KEEP_MS`.
        assert_eq!(apply(&mut ledger, &causes([("vault missed 6", None)], t1)), [true]);
        assert_eq!(apply(&mut ledger, &causes([("vault missed 6", None)], t1 + ONCE_KEEP_MS - 1)), [false]);
    }

    #[test]
    fn the_query_names_only_a_dataset_and_reads_a_page_with_its_marker() {
        let q = query("graft_pages", 10_000).unwrap();
        assert!(q.contains("FROM graft_pages WHERE timestamp >= toDateTime(9100)"), "{q}");
        assert!(q.contains("HAVING countIf(index1 != 'sent') > 0"), "a marker alone is no page: {q}");
        for bad in ["", "pages; DROP", "a b", "x'"] {
            assert!(query(bad, 1).is_err(), "{bad:?}");
        }
        // The SQL API's JSON answer carries numbers as numbers or strings.
        let v = json!({ "data": [
            { "id": "a1", "source": "edge", "line": "PAGE release X", "at": 5.0, "sent": "1" },
            { "id": "b2", "source": "graft-ops", "line": "PAGE graft-ops: y", "at": "7", "sent": 0 },
            { "id": "", "at": 1 },
        ]});
        let rows = parse(&v);
        assert_eq!(rows.len(), 2);
        assert!(rows[0].1 && !rows[1].1);
        assert_eq!(
            rows[1].0,
            Page { id: "b2".into(), source: "graft-ops".into(), line: "PAGE graft-ops: y".into(), at: 7 }
        );
    }

    #[test]
    fn an_isolate_pages_each_alarm_key_once_and_forgets_all_at_the_cap() {
        let mut once = Once::default();
        let mut paged = Vec::new();
        let a = |k: &str| (k.to_string(), format!("PAGE x: {k}"));
        assert_eq!(once.send([a("k1"), a("k2"), a("k1")], |l| paged.push(l.to_string())), 2);
        assert_eq!(once.send([a("k2")], |l| paged.push(l.to_string())), 0, "a key paged before stays quiet");
        assert_eq!(paged, ["PAGE x: k1", "PAGE x: k2"]);
        for i in 0..ONCE_MAX {
            once.send([a(&format!("f{i}"))], |_| {});
        }
        assert_eq!(once.send([a("k1")], |_| {}), 1, "past the cap every key was forgotten");
    }

    #[test]
    fn a_point_cuts_its_line_on_a_char_boundary() {
        let long = "é".repeat(LINE_MAX + 10);
        let (i, b, d) = point("edge", "00ff", &long, 9);
        assert_eq!((i[0].as_str(), b[0].as_str(), d[0]), ("edge", "00ff", 9.0));
        assert_eq!(b[1].chars().count(), LINE_MAX);
    }

    #[test]
    fn each_destination_sends_the_page_its_own_way_and_only_https() {
        let p = page("ab12", 3);
        let pd = Dest::parse(r#"{"kind":"pagerduty","routing_key":"rk","heartbeat":"https://hb.example/x"}"#).unwrap();
        let (url, body) = pd.send("i1", &p);
        assert_eq!(url, PAGERDUTY_EVENTS);
        assert_eq!(body["dedup_key"], "graftyard-i1-ab12", "the same page twice is one incident");
        assert_eq!(body["routing_key"], "rk");
        assert_eq!(body["payload"]["severity"], "critical");
        assert_eq!(pd.heartbeat.as_deref(), Some("https://hb.example/x"));
        let slack = Dest::parse(r#"{"kind":"slack","url":"https://hooks.example/s"}"#).unwrap();
        assert_eq!(slack.send("i1", &p).1, json!({ "text": "graftyard i1: PAGE graft-ops: ab12" }));
        let hook = Dest::parse(r#"{"kind":"webhook","url":"https://ops.example/in"}"#).unwrap();
        assert_eq!(hook.send("i1", &p).1["page"]["id"], "ab12");
        for bad in [
            r#"{"kind":"slack","url":"http://hooks.example/s"}"#,
            r#"{"kind":"webhook","url":"https://"}"#,
            r#"{"kind":"pagerduty","routing_key":""}"#,
            r#"{"kind":"pagerduty","routing_key":"k","heartbeat":"http://x"}"#,
            r#"{"kind":"email","to":"a@b"}"#,
        ] {
            assert!(Dest::parse(bad).is_err(), "{bad}");
        }
    }
}
