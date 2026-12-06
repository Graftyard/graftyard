//! The SQL of a repository member's stored feed ring (`crate::feed`; `design/AGENT-LAYER.md`, "Activity feed": a
//! member stores its ring; `decisions/DECISIONS.md`, "`feed-ring-stored`"). Kept apart from `crate::feed` so
//! `tests/entryrows` compiles these statements as the member runs them.
//!
//! - `feed_ring`: one row per entry the ring holds, its index, `at`, and the events the ring computed for it (more
//!   than one, numbered by `part`, when they pass `graftyard_git::feed::RING_PART`).
//! - `feed_live`: one row per lease in the ring's live set, which finds the next `Released` and `Expired`.
//! - `feed_owner`: the owner's `Authz` the ring judged its entries with, in parts of at most `OWNER_PART` bytes, since
//!   it decides an `Expired` for a holder that lost access.
//! - `feed_mark`: the ring's first index and the meaning of the rows (`RING_FORMAT`).
//!
//! A boot serves the stored ring only when its rows run unbroken to the member's applied index
//! (`graftyard_git::feed::Ring::restore`). Every write runs in the transaction of the input that fed the ring, so the
//! rows stand at `applied` exactly when no input since was left unstored.

use graftyard_git::feed::{RING_FORMAT, Ring, RingRows};
use graftyard_types::{Index, Timestamp};
use worker::SqlStorageValue;

use crate::family::Stmt;

pub const SCHEMA: [&str; 4] = [
    "CREATE TABLE IF NOT EXISTS feed_ring (idx INTEGER NOT NULL, part INTEGER NOT NULL, at INTEGER NOT NULL, events BLOB NOT NULL, PRIMARY KEY (idx, part)) WITHOUT ROWID",
    "CREATE TABLE IF NOT EXISTS feed_live (id BLOB PRIMARY KEY, lease BLOB NOT NULL) WITHOUT ROWID",
    "CREATE TABLE IF NOT EXISTS feed_owner (part INTEGER PRIMARY KEY, bytes BLOB NOT NULL)",
    "CREATE TABLE IF NOT EXISTS feed_mark (id INTEGER PRIMARY KEY CHECK (id = 1), format INTEGER NOT NULL, first INTEGER NOT NULL)",
];

/// Drops the stored ring, the mark first. An install's transaction runs it (`crate::load::install_stmts`): the
/// stored entries do not follow the installed tables.
pub const CLEAR: [&str; 4] =
    ["DELETE FROM feed_mark", "DELETE FROM feed_ring", "DELETE FROM feed_live", "DELETE FROM feed_owner"];

const MARK: &str = "SELECT format, first FROM feed_mark WHERE id = 1";
const ENTRIES: &str = "SELECT idx, part, at, events FROM feed_ring ORDER BY idx, part";
const LIVE: &str = "SELECT lease FROM feed_live";
const OWNER: &str = "SELECT bytes FROM feed_owner ORDER BY part";

/// The most bytes of the owner's `Authz` one `feed_owner` row holds, under the 2 MB row limit.
const OWNER_PART: usize = 1 << 20;

/// The statements that store `rows`, and `owner` (the owner's `Authz` in the crate's codec) when the ring restarted or
/// it changed since it was stored.
pub fn stmts(rows: Option<RingRows>, owner: Option<&[u8]>, out: &mut Vec<Stmt>) {
    let int = |v: u64| SqlStorageValue::Integer(v as i64);
    let reset = rows.as_ref().and_then(|r| r.reset);
    if reset.is_some() {
        out.extend(CLEAR.iter().map(|q| (*q, vec![])));
    }
    if let Some(o) = owner {
        if reset.is_none() {
            out.push((CLEAR[3], vec![]));
        }
        for (n, b) in o.chunks(OWNER_PART).enumerate() {
            out.push(("INSERT INTO feed_owner (part, bytes) VALUES (?, ?)", vec![int(n as u64), b.to_vec().into()]));
        }
    }
    let Some(r) = rows else { return };
    for (i, part, at, evs) in r.put {
        out.push((
            "INSERT OR REPLACE INTO feed_ring (idx, part, at, events) VALUES (?, ?, ?, ?)",
            vec![int(i.0), int(u64::from(part)), int(at.0), evs.into()],
        ));
    }
    if reset.is_none() {
        out.push(("DELETE FROM feed_ring WHERE idx < ?", vec![int(r.below.0)]));
    }
    for (id, lease) in r.live {
        out.push(match lease {
            Some(l) => ("INSERT OR REPLACE INTO feed_live (id, lease) VALUES (?, ?)", vec![id.into(), l.into()]),
            None => ("DELETE FROM feed_live WHERE id = ?", vec![id.into()]),
        });
    }
    // The mark last, so a statement list cut short could never leave a mark over partial rows; a transaction runs
    // them all or none.
    if let Some(first) = reset {
        out.push((
            "INSERT INTO feed_mark (id, format, first) VALUES (1, ?, ?)",
            vec![SqlStorageValue::Integer(RING_FORMAT), int(first.0)],
        ));
    }
}

/// The stored ring at a member's applied index `applied`, and the owner's `Authz` bytes it was judged with, read with
/// `rows` (each query's rows); `None` when no stored ring stands there (`Ring::restore`) or it is stored under another
/// `RING_FORMAT`.
pub fn read(
    rows: impl Fn(&'static str) -> Result<Vec<Vec<SqlStorageValue>>, String>,
    applied: Index,
) -> Result<Option<(Ring, Vec<u8>)>, String> {
    let int = |v: &SqlStorageValue| match v {
        SqlStorageValue::Integer(i) => Ok(*i),
        other => Err(format!("feed rows: expected an integer, got {other:?}")),
    };
    let blob = |v: &SqlStorageValue| match v {
        SqlStorageValue::Blob(b) => Ok(b.clone()),
        other => Err(format!("feed rows: expected a blob, got {other:?}")),
    };
    let Some(m) = rows(MARK)?.into_iter().next() else { return Ok(None) };
    if int(&m[0])? != RING_FORMAT {
        return Ok(None);
    }
    let first = Index(int(&m[1])? as u64);
    let mut parts = Vec::new();
    for r in rows(ENTRIES)? {
        parts.push((Index(int(&r[0])? as u64), int(&r[1])? as u16, Timestamp(int(&r[2])? as u64), blob(&r[3])?));
    }
    let live: Vec<Vec<u8>> = rows(LIVE)?.iter().map(|r| blob(&r[0])).collect::<Result<_, _>>()?;
    let owner: Vec<u8> = rows(OWNER)?.iter().map(|r| blob(&r[0])).collect::<Result<Vec<_>, _>>()?.concat();
    let parts = parts.iter().map(|(i, n, at, b)| (*i, *n, *at, b.as_slice()));
    Ok(Ring::restore(first, applied, parts, live.iter().map(Vec::as_slice)).map(|r| (r, owner)))
}

#[cfg(test)]
mod tests {
    use super::{CLEAR, SCHEMA, read, stmts};
    use crate::family::Stmt;
    use graftyard_git::feed::{RingRows, encode_events};
    use graftyard_types::{Index, Timestamp};
    use worker::SqlStorageValue;

    /// The member's feed tables in rusqlite, from their own DDL, and the member's statements run against them.
    struct Disk(rusqlite::Connection);

    impl Disk {
        fn new() -> Disk {
            let db = rusqlite::Connection::open_in_memory().unwrap();
            for q in SCHEMA {
                db.execute(q, []).unwrap();
            }
            Disk(db)
        }
        fn run(&self, stmts: Vec<Stmt>) {
            let tx = self.0.unchecked_transaction().unwrap();
            for (q, a) in stmts {
                let a: Vec<rusqlite::types::Value> = a
                    .into_iter()
                    .map(|v| match v {
                        SqlStorageValue::Integer(i) => rusqlite::types::Value::Integer(i),
                        SqlStorageValue::Blob(b) => rusqlite::types::Value::Blob(b),
                        other => panic!("{other:?}"),
                    })
                    .collect();
                tx.execute(q, rusqlite::params_from_iter(a)).unwrap();
            }
            tx.commit().unwrap();
        }
        fn rows(&self, q: &str) -> Result<Vec<Vec<SqlStorageValue>>, String> {
            let mut st = self.0.prepare(q).unwrap();
            let n = st.column_count();
            let rows = st
                .query_map([], |r| {
                    (0..n)
                        .map(|i| {
                            Ok(match r.get::<_, rusqlite::types::Value>(i)? {
                                rusqlite::types::Value::Integer(i) => SqlStorageValue::Integer(i),
                                rusqlite::types::Value::Blob(b) => SqlStorageValue::Blob(b),
                                other => panic!("{other:?}"),
                            })
                        })
                        .collect()
                })
                .unwrap();
            Ok(rows.collect::<Result<_, _>>().unwrap())
        }
        fn count(&self, t: &str) -> i64 {
            self.0.query_row(&format!("SELECT count(*) FROM {t}"), [], |r| r.get(0)).unwrap()
        }
    }

    fn entry(i: u64) -> (Index, u16, Timestamp, Vec<u8>) {
        (Index(i), 0, Timestamp(1_000 * i), encode_events(&[]).remove(0))
    }

    /// The statements a member runs store a ring that `read` gives back only at its applied index: a restart replaces
    /// every row and the owner, an entry adds its row and trims below the floor, an owner read replaces the owner in
    /// parts, and an install's `CLEAR` leaves nothing a boot serves.
    #[test]
    fn the_stored_rings_sql_reads_back_only_at_the_applied_index() {
        let d = Disk::new();
        let owner = vec![7u8; (1 << 20) + 5];
        let mut s = Vec::new();
        let rows = |reset, put, below| RingRows { reset, put, below, live: Vec::new() };
        stmts(Some(rows(Some(Index(11)), Vec::new(), Index(11))), Some(&owner), &mut s);
        d.run(std::mem::take(&mut s));
        assert_eq!(d.count("feed_owner"), 2, "the owner in two parts under the row limit");
        let (ring, got) = read(|q| d.rows(q), Index(10)).unwrap().expect("a started ring at its start");
        assert_eq!((ring.first, ring.through, got.len()), (Some(Index(11)), Index(10), owner.len()));
        for i in 11..=13 {
            let live = vec![(vec![i as u8], Some(vec![1u8])), (vec![1], (i == 13).then(|| vec![2u8]))];
            stmts(Some(RingRows { reset: None, put: vec![entry(i)], below: Index(12), live }), None, &mut s);
            d.run(std::mem::take(&mut s));
        }
        assert_eq!(d.count("feed_ring"), 2, "trimmed below 12");
        assert!(read(|q| d.rows(q), Index(13)).is_ok_and(|r| r.is_none()), "first 11 is no longer held");
        stmts(Some(rows(Some(Index(12)), vec![entry(12), entry(13)], Index(12))), Some(&[3u8]), &mut s);
        d.run(std::mem::take(&mut s));
        let (ring, got) = read(|q| d.rows(q), Index(13)).unwrap().expect("restarted at 12");
        assert_eq!((ring.held.len(), got), (2, vec![3u8]));
        assert!(read(|q| d.rows(q), Index(14)).unwrap().is_none(), "an entry applied and not stored");
        stmts(None, Some(&[4u8]), &mut s);
        d.run(std::mem::take(&mut s));
        assert_eq!(read(|q| d.rows(q), Index(13)).unwrap().unwrap().1, vec![4u8], "an owner read alone");
        d.run(CLEAR.iter().map(|q| (*q, vec![])).collect());
        assert!(read(|q| d.rows(q), Index(13)).unwrap().is_none(), "nothing after an install");
        d.run(vec![("INSERT INTO feed_mark (id, format, first) VALUES (1, 99, 1)", vec![])]);
        assert!(read(|q| d.rows(q), Index(0)).unwrap().is_none(), "another format is never read");
    }
}
