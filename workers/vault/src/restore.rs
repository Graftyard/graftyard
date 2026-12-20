//! What a whole-install restore takes from a vault bucket (`design/DESIGN.md`, "Install operations", Whole-install
//! restore, steps 2 and 3; `decisions/DECISIONS.md`, "`restore-new-install`"). The planner reads the bucket as the vault
//! wrote it, `feed/` objects and `entries/` pages and their copies under `stripped/`, and for each chain the source
//! carried gives:
//! - the rows from the newest snapshot at or before the cutoff (or from index 1) to the last row whose `at` is at or
//!   before it, contiguous, or the first gap that stops it;
//! - the snapshot it starts from, when one is needed because the rows below it are not in the vault;
//! - every stored pack those rows name, under its network, with the checksum the copy must match.
//!
//! It decodes only each row's header (index and `at`) and repository rows' events. The `prev` chain is the importer's
//! check (`graftyard_raft::import`), which halts at the first row that does not follow, so a restore never opens a
//! chain whose rows were altered in the vault.
//!
//! A `stripped/` row (`crate::STRIPPED_ROW`) is an entry whose inline packs the install's GC deleted (F230): no restore
//! applies it, so its chain starts from a snapshot above its last one, as below a gap in entry 1.
//!
//! A chain starts only from a snapshot its voters can install (`decisions/DECISIONS.md`, "`restore-snapshot`"): a core
//! and a metadata tier object at the same `to`, below the chain's index at the cutoff so at least one row follows it. A newer `to` that lacks a tier is passed over for an
//! older one that has both, and a chain with none is stuck, saying why. When the vault holds every row from entry 1 to
//! that `to`, whole or stripped, the plan keeps them (`ChainPlan::below`): the restore's base, its record, config and
//! id block, comes from them.
//!
//! F406: a purged account is never restored (`purged`, `decisions/DECISIONS.md`, "`account-purge`"). An account whose
//! `Identity` or `Authz` chain holds `Purged` in any row the vault holds, before the cutoff or after it, or whose home
//! `Names` shard holds its `Scrubbed`, loses every chain of its own from the plan (`Identity`, `Authz`, `Actions`), as
//! if the vault had already erased them; `Plan::purged` names the accounts. The `Names` and `Tokens` shards restore as
//! they are, since the purge's own scrubs are rows on them.

use std::collections::{BTreeMap, BTreeSet};

use graftyard_git::R2Key;
use graftyard_git::export;
use graftyard_git::pack::PackId;
use graftyard_git::repo::{RepoEvent, stored_packs};
use graftyard_raft::{EntryBody, Format, LogEntry, Term, codec};
use graftyard_types::{AccountId, ChainId, Digest, Index, NetworkId, RepoId, Timestamp};

use crate::{REPO_FAMILY, STRIPPED, STRIPPED_ROW};

/// A stored pack a restored chain's rows name, with the first row that names it, which its `Committed` marker carries.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PackNeed {
    pub network: NetworkId,
    pub id: PackId,
    pub checksum: Digest,
    pub bytes: u64,
    pub index: Index,
}

/// One chain's restore: its rows from `first` up to `last`, and what they need.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChainPlan {
    /// The snapshot keys to install below `first` (core first), when `first` is past 1.
    pub snapshot: Vec<R2Key>,
    /// Rows 1 to the snapshot's `to`, whole or `STRIPPED_ROW`, when `first` is past 1 and the vault holds every one;
    /// empty otherwise. The restore takes the base its voters install from them, and replays none; `packs` names the
    /// stored packs they name too, which the snapshot's fold serves.
    pub below: Vec<Vec<u8>>,
    /// The first row's index: 1, or the snapshot's `to` plus one.
    pub first: Index,
    /// The rows, `first` on, each at or before the cutoff.
    pub rows: Vec<Vec<u8>>,
    pub packs: Vec<PackNeed>,
    /// The packs among `packs` that a roll in these rows consumed (`Compacted.consumed`): the roll's produced pack
    /// serves them, so a source without them (a lifeboat never pulls one, `graftyard_lifeboat::pass::rolled_off`) holds
    /// no chain for them.
    pub rolled: Vec<PackId>,
    /// Every row the vault holds past the cutoff, in index order, gaps and all: step 4 re-applies the revocation-class
    /// entries among them (`decisions/DECISIONS.md`, "`restore-reapply`").
    pub after: Vec<Vec<u8>>,
    /// Why the chain cannot be restored to the cutoff: a gap below it the vault does not fill, or a row that does not
    /// decode. A chain with a reason opens for no write; the restore lists it for the operator.
    pub stuck: Option<String>,
}

impl ChainPlan {
    /// The chain's index at the cutoff: the last row taken, or the snapshot's top when no row is.
    pub fn index(&self) -> Index {
        Index(self.first.0 + self.rows.len() as u64 - 1)
    }
}

/// The restore plan: every chain the vault carried, and the newest time any row it takes was written (the restore's
/// point, which the report states against the cutoff).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    pub chains: BTreeMap<ChainId, ChainPlan>,
    pub newest: Option<Timestamp>,
    /// The purged accounts whose chains the plan left out (F406).
    pub purged: BTreeSet<AccountId>,
}

/// The accounts the vault's rows show purged (F406): a `Purged` on an account's own `Identity` or `Authz` chain, or a
/// `Scrubbed` of it on its home `Names` shard, in any row held. A row that does not decode says nothing here.
fn purged(held: &BTreeMap<ChainId, BTreeMap<u64, Vec<u8>>>) -> BTreeSet<AccountId> {
    use graftyard_identity::{AuthzEvent, IdentityEvent, NamesEvent, account_shard};
    fn events<'a, E: serde::de::DeserializeOwned + 'a>(
        rows: &'a BTreeMap<u64, Vec<u8>>,
    ) -> impl Iterator<Item = E> + 'a {
        rows.values().filter_map(|r| codec::from_bytes::<LogEntry<E>>(r).ok()).flat_map(|e| match e.body {
            EntryBody::Events(evs) => evs,
            _ => Vec::new(),
        })
    }
    let mut out = BTreeSet::new();
    for (chain, rows) in held {
        match *chain {
            ChainId::Identity(a) => {
                if events::<IdentityEvent>(rows).any(|e| matches!(e, IdentityEvent::Purged { account } if account == a))
                {
                    out.insert(a);
                }
            }
            ChainId::Authz(a) => {
                if events::<AuthzEvent>(rows).any(|e| matches!(e, AuthzEvent::Purged { account } if account == a)) {
                    out.insert(a);
                }
            }
            ChainId::Names(shard) => out.extend(events::<NamesEvent>(rows).filter_map(|e| match e {
                NamesEvent::Scrubbed { account, .. } if account_shard(account) == shard => Some(account),
                _ => None,
            })),
            _ => {}
        }
    }
    out
}

/// A row's index and `at`, from its header alone.
fn header(row: &[u8]) -> Option<(Index, Timestamp, Format)> {
    let (&v, rest) = row.split_first()?;
    (v == codec::CODEC_VERSION).then_some(())?;
    let ((_, index, _, format, _, at), _) =
        postcard::take_from_bytes::<(Term, Index, Digest, Format, u8, Timestamp)>(rest).ok()?;
    Some((index, at, format))
}

/// The snapshot a chain whose rows start past entry 1 installs: of `chain`'s snapshot keys with a `to` at or past the
/// last stripped entry `cut` and below `top`, the newest `to` with both a core and a metadata object, core first, which
/// the install's loader needs both of at `to` (`workers/site/src/load.rs`, `finish_install`). Or why there is none.
fn installable(keys: &[R2Key], chain: ChainId, top: Index, cut: Option<u64>) -> Result<Vec<R2Key>, String> {
    use graftyard_types::Tier;
    let mut by_to: BTreeMap<Index, Vec<R2Key>> = BTreeMap::new();
    let mut at_top = false;
    for k in keys {
        if let R2Key::Snapshot { chain: c, to, .. } = k
            && *c == chain
        {
            at_top |= *to == top;
            if *to < top && cut.is_none_or(|c| to.0 >= c) {
                by_to.entry(*to).or_default().push(k.clone());
            }
        }
    }
    let has = |ks: &[R2Key], t: Tier| ks.iter().any(|k| matches!(k, R2Key::Snapshot { tier, .. } if *tier == t));
    let newest = by_to.keys().next_back().copied();
    for (_, mut ks) in by_to.into_iter().rev() {
        if has(&ks, Tier::Core) && has(&ks, Tier::Metadata) {
            ks.sort_by_key(|k| !matches!(k, R2Key::Snapshot { tier: Tier::Core, .. }));
            return Ok(ks);
        }
    }
    Err(match (newest, cut) {
        (Some(to), _) => format!(
            "no snapshot below the cutoff{} has both tiers at one index (the newest, at {}, lacks one)",
            cut.map(|c| format!(" past entry {c}")).unwrap_or_default(),
            to.0
        ),
        // A restored chain's rows end at a row the manifest signs, so a snapshot at the chain's own index is no start.
        (None, _) if at_top => format!(
            "the only snapshot past the stripped entries is at the chain's index {}, with no row after it to post",
            top.0
        ),
        (None, Some(c)) => {
            format!("entry {c} lost its inline packs to GC and no snapshot below the cutoff is past it")
        }
        (None, None) => "no entry 1 and no snapshot below the cutoff".into(),
    })
}

/// Plans a restore to `cutoff` from a vault bucket: `objects` is every key under `feed/`, `entries/`, `stripped/`,
/// and `snapshot/` with its bytes (snapshot objects only need their keys), and `networks` the vault state's forks.
pub fn plan(
    objects: &BTreeMap<String, Vec<u8>>,
    networks: &BTreeMap<RepoId, NetworkId>,
    cutoff: Timestamp,
) -> Result<Plan, String> {
    // Every row the vault holds, by chain and index. A row held twice must be the same bytes, or the same entry once
    // whole and once stripped (an original the vault has not deleted yet), which keeps the whole one.
    let mut held: BTreeMap<ChainId, BTreeMap<u64, Vec<u8>>> = BTreeMap::new();
    let mut put = |c: ChainId, i: u64, row: Vec<u8>| -> Result<(), String> {
        let rows = held.entry(c).or_default();
        let Some(old) = rows.get(&i) else {
            rows.insert(i, row);
            return Ok(());
        };
        let stripped = |r: &[u8]| r.first() == Some(&STRIPPED_ROW);
        let same = match (stripped(old), stripped(&row)) {
            (false, false) | (true, true) => *old == row,
            (s_old, _) => {
                let (whole, cut) = if s_old { (&row, old) } else { (old, &row) };
                graftyard_git::inline::strip(whole).is_ok_and(|(s, _)| s.encode() == cut[1..])
            }
        };
        if !same {
            return Err(format!("{c} entry {i}: two different rows in the vault"));
        }
        if stripped(old) {
            rows.insert(i, row);
        }
        Ok(())
    };
    let mut snapshots: Vec<R2Key> = Vec::new();
    for (k, body) in objects {
        let k = k.strip_prefix(STRIPPED).unwrap_or(k);
        if k.starts_with("feed/") {
            let o = export::decode_object(body).map_err(|e| format!("{k}: {e}"))?;
            for (c, first, rows) in o.entries {
                for (n, r) in rows.into_iter().enumerate() {
                    put(c, first.0 + n as u64, r)?;
                }
            }
        } else if let Some(rest) = k.strip_prefix("entries/") {
            let (c, range) = rest.split_once('/').ok_or_else(|| format!("{k}: not an entries key"))?;
            let c: ChainId = c.parse().map_err(|_| format!("{k}: not a chain"))?;
            let from: u64 = range.split_once('-').and_then(|(f, _)| f.parse().ok()).ok_or(format!("{k}: no range"))?;
            for (n, r) in export::unframe(body)?.into_iter().enumerate() {
                put(c, from + n as u64, r)?;
            }
        } else if k.starts_with("snapshot/") {
            snapshots.push(k.parse().map_err(|_| format!("{k}: not a snapshot key"))?);
        }
    }

    let mut out = Plan { purged: purged(&held), ..Plan::default() };
    let own = |c: &ChainId| match c {
        ChainId::Identity(a) | ChainId::Authz(a) | ChainId::Actions(a, _) => Some(*a),
        _ => None,
    };
    // The source's `Release` group is never restored: the restore genesis starts the new install's own. Nor is a
    // purged account's chain (F406).
    let skip = |c: &ChainId| *c == ChainId::Release || own(c).is_some_and(|a| out.purged.contains(&a));
    let held: Vec<_> = held.into_iter().filter(|(c, _)| !skip(c)).collect();
    for (chain, rows) in held {
        let mut p = ChainPlan {
            snapshot: Vec::new(),
            below: Vec::new(),
            first: Index(1),
            rows: Vec::new(),
            packs: Vec::new(),
            rolled: Vec::new(),
            after: Vec::new(),
            stuck: None,
        };
        // The chain's index at the cutoff: the last index whose `at` is at or before it (DESIGN's `RestoredTo`
        // rule, "the last index with `at <= t`").
        let mut top = Index(0);
        // The last entry at or before the cutoff whose inline packs are gone: the rows start past it.
        let mut cut: Option<u64> = None;
        for (i, row) in &rows {
            if row.first() == Some(&STRIPPED_ROW) {
                let at = graftyard_git::inline::StrippedRow::decode(&row[1..])
                    .and_then(|s| s.entry())
                    .map(|(e, _)| (e.index, e.at));
                match at {
                    Ok((idx, at)) if idx.0 == *i && at <= cutoff => (top, cut) = (idx, Some(*i)),
                    Ok((idx, _)) if idx.0 == *i => {}
                    _ => p.stuck = p.stuck.or(Some(format!("entry {i} does not decode"))),
                }
                continue;
            }
            match header(row) {
                Some((idx, at, _)) if idx.0 == *i => {
                    if at <= cutoff {
                        top = idx;
                    } else {
                        p.after.push(row.clone());
                    }
                }
                _ => p.stuck = p.stuck.or(Some(format!("entry {i} does not decode"))),
            }
        }
        // A chain whose entry 1 is past the cutoff did not exist then.
        if top == Index(0) && rows.contains_key(&1) {
            continue;
        }
        // Where the rows start: 1 if the vault holds it, else the newest snapshot the voters can install below the
        // cutoff's index, which must be at or past the last stripped entry.
        if !rows.contains_key(&1) || cut.is_some() {
            match installable(&snapshots, chain, top, cut) {
                Ok(keys) => {
                    let R2Key::Snapshot { to, .. } = keys[0] else { unreachable!("installable returns snapshots") };
                    p.first = Index(to.0 + 1);
                    p.snapshot = keys;
                    if (1..=to.0).all(|i| rows.contains_key(&i)) {
                        p.below = (1..=to.0).map(|i| rows[&i].clone()).collect();
                    }
                }
                Err(why) => p.stuck = p.stuck.or(Some(why)),
            }
        }
        for i in p.first.0..=top.0 {
            match rows.get(&i) {
                Some(r) => p.rows.push(r.clone()),
                None => {
                    p.stuck = p.stuck.or(Some(format!("entry {i} is not in the vault")));
                    break;
                }
            }
        }
        if let Some(at) = p.rows.last().and_then(|r| header(r)).map(|h| h.1) {
            out.newest = out.newest.max(Some(at));
        }
        if let ChainId::Repo(r) | ChainId::RepoMeta(r) = chain {
            let network = networks.get(&r).copied().unwrap_or(NetworkId::of_root(r));
            // A chain from a snapshot needs the packs its rows below name too: the snapshot's fold serves the refs
            // they pushed. A stripped row names its stored packs as the whole one did.
            for row in p.below.iter().chain(&p.rows) {
                let e = if row.first() == Some(&STRIPPED_ROW) {
                    graftyard_git::inline::StrippedRow::decode(&row[1..]).and_then(|s| s.entry()).map(|(e, _)| e)
                } else if header(row).is_none_or(|h| h.2.family != REPO_FAMILY) {
                    continue;
                } else {
                    codec::from_bytes::<LogEntry<RepoEvent>>(row).map_err(|e| e.to_string())
                };
                let Ok(e) = e else {
                    p.stuck = p.stuck.or(Some(format!("a repository row of {chain} does not decode")));
                    continue;
                };
                if e.format.family != REPO_FAMILY {
                    continue;
                }
                let EntryBody::Events(evs) = &e.body else { continue };
                for (id, checksum, bytes) in stored_packs(evs) {
                    p.packs.push(PackNeed { network, id, checksum, bytes, index: e.index });
                }
                for ev in evs {
                    if let RepoEvent::Compacted(c) = ev {
                        p.rolled.extend(c.consumed.iter().copied());
                    }
                }
            }
            // One need per pack, at the first row that names it.
            p.packs.sort();
            p.packs.dedup_by_key(|n| (n.network, n.id));
            p.rolled.sort();
            p.rolled.dedup();
        }
        out.chains.insert(chain, p);
    }
    Ok(out)
}
