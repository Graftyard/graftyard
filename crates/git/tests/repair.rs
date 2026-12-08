//! M7-WP17's `RestoredTo` (`graftyard_git::repair`; `decisions/DECISIONS.md`, "`restored-to`"), its command half on the
//! real members of `common`: a committed `RepoRestore` returns only the named refs to their values at `to`, once,
//! sends the push webhooks a push of the same moves would, refuses every case `decide` must, and every committed entry
//! verifies on a fresh follower.

mod common;
use common::*;

use graftyard_git::gc::{Collect, GcEvent, REPO_FORMAT_GC, REPO_FORMAT_GC_GUARD};
use graftyard_git::repair::{REPO_FORMAT_RESTORE, RestoreCmd, RestoreErr, RestoredTo, targets_at};
use graftyard_git::repo::gc_packs;
use graftyard_git::{PackId, Promoted};
use graftyard_raft::Scratch as _;
use graftyard_release::{ReleaseRows, RestoreRow};
use graftyard_types::Index;

const DAY: u64 = 86_400_000;
const ENTRY: u64 = 41;

fn applied(w: &World) -> Index {
    let l = w.repo.leader();
    w.repo.members[l.0 as usize].state().applied
}

fn row(at: Timestamp, refs: &[&str], repos: &[RepoId]) -> ReleaseRows {
    let r = RestoreRow {
        repos: repos.to_vec(),
        refs: refs.iter().map(|r| Box::from(*r)).collect(),
        at,
        reason: "undo a bad force-push".into(),
        committed: at,
    };
    ReleaseRows { restores: [(ENTRY, r)].into() }
}

/// The leader's command, read as the site's leader reads it: `to` from the time, the targets from the fold.
fn cmd(w: &mut World, to: Index, refs: &[&str]) -> RestoreCmd {
    let names: Vec<RefName> =
        graftyard_git::repair::names(&refs.iter().map(|r| Box::from(*r)).collect::<Vec<_>>()).unwrap();
    let f = w.fold();
    let targets = targets_at(&*f.core, &names, to).unwrap();
    RestoreCmd { entry: ENTRY, to, targets, walked: applied(w), missing: Vec::new() }
}

/// GC on, `main` and `feature` written, `t` taken, then `main` force-pushed, `feature` deleted and `other` moved.
fn history(w: &mut World) -> (Timestamp, Index) {
    w.record_in(REPO_FORMAT_GC, vec![RepoEvent::Gc(GcEvent::Start)]);
    w.set("refs/heads/feature", oid(20));
    w.set("refs/heads/other", oid(30));
    w.now = Timestamp(w.now.0 + DAY);
    let (t, to) = (w.now, applied(w));
    w.now = Timestamp(w.now.0 + DAY);
    w.set("refs/heads/main", oid(2));
    w.set("refs/heads/main", oid(3));
    let (expect, push) = (w.get("refs/heads/feature"), w.rid());
    w.record(vec![RepoEvent::Refs {
        push,
        actor: None,
        updates: vec![up("refs/heads/feature", expect, None)],
        pack: None,
    }]);
    w.set("refs/heads/other", oid(31));
    (t, to)
}

fn restore(w: &mut World, c: RestoreCmd) -> RepoOutcome {
    w.commit(RepoCmd::Restore(c))
}

/// Every committed entry, verified on a fresh follower in its own format and then applied; the `RestoredTo` events
/// among them.
fn replays(w: &World) -> usize {
    let l = w.repo.leader();
    let m = &w.repo.members[l.0 as usize];
    let mut fold = graftyard_raft::GroupFold::new(RepoFold::new(REPO, AccountId(DbId(OWNER))));
    let mut restored = 0;
    for (i, e) in m.log().iter().enumerate() {
        let view = graftyard_raft::FoldView {
            fold: &fold.fold,
            id_block: fold.id_block(),
            unapplied: &[],
            index: e.index,
            prev: if i == 0 { graftyard_raft::PREV_ZERO } else { m.digests()[i - 1] },
            boot: m.digests()[0],
            reads: &repo_reads(),
            release: config(ChainId::Repo(REPO), SITES[1], repo_reads()).release,
        };
        graftyard_raft::verify(e, &view).unwrap_or_else(|r| panic!("entry {:?}: {r:?}", e.index));
        if let graftyard_raft::EntryBody::Events(evs) = &e.body {
            restored += evs.iter().filter(|v| matches!(v, RepoEvent::RestoredTo(_))).count();
        }
        fold.apply(e);
    }
    restored
}

/// B0-28's shape on the command: a branch force-pushed and a branch deleted after t return to their values at t, a ref
/// the entry does not name keeps its new value, and the entry's `restored` row makes a second command a no-op. The
/// moves send `push` webhooks, a `create` for the deleted branch, with `before` the value at the restore.
#[test]
fn a_restore_returns_only_the_named_refs_once_and_sends_their_pushes() {
    let mut w = World::new();
    let (t, to) = history(&mut w);
    w.ident.release = Some(row(t, &["refs/heads/main", "refs/heads/feature"], &[REPO]));
    let c = cmd(&mut w, to, &["refs/heads/main", "refs/heads/feature"]);
    assert_eq!(c.targets, vec![(name("refs/heads/feature"), Some(oid(20))), (name("refs/heads/main"), Some(oid(1)))]);
    let o = restore(&mut w, c.clone());
    assert_eq!(o, Ok(RepoOut::Restore(Some(to))));
    assert_eq!(w.get("refs/heads/main"), Some(oid(1)));
    assert_eq!(w.get("refs/heads/feature"), Some(oid(20)));
    assert_eq!(w.get("refs/heads/other"), Some(oid(31)), "a ref the entry does not name stays");

    let l = w.repo.leader();
    let log = w.repo.members[l.0 as usize].log().to_vec();
    let e = log
        .iter()
        .rev()
        .find(
            |e| matches!(&e.body, graftyard_raft::EntryBody::Events(v) if matches!(v[..], [RepoEvent::RestoredTo(_)])),
        )
        .expect("the restore's entry");
    let f = w.fold();
    let hooks = graftyard_git::hooks::webhooks(f.scratch().core(), REPO, e);
    let pushes: Vec<_> = hooks
        .iter()
        .filter_map(|h| match &h.subject {
            graftyard_git::hooks::Subject::Push { r#ref, before, after, pusher } if h.event == "push" => {
                Some((r#ref.display(), *before, *after, *pusher))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        pushes,
        vec![
            ("refs/heads/feature".to_string(), ObjectId::ZERO, oid(20), None),
            ("refs/heads/main".to_string(), oid(3), oid(1), None),
        ]
    );
    assert_eq!(hooks.iter().filter(|h| h.event == "create").count(), 1);

    // Again, past `REQUEST_RETENTION` under another request id: the `restored` row refuses it, and nothing moves.
    w.set("refs/heads/main", oid(4));
    let again = restore(&mut w, c);
    assert!(matches!(again, Err(RepoErr::Restore(RestoreErr::Done(_)))), "{again:?}");
    assert_eq!(w.get("refs/heads/main"), Some(oid(4)));
    assert_eq!(replays(&w), 1);
}

/// Each refusal, on one history, with nothing committed by any.
#[test]
fn decide_refuses_every_restore_it_cannot_prove() {
    let mut w = World::new();
    let (t, to) = history(&mut w);
    let refs = ["refs/heads/main"];
    let main = w.get("refs/heads/main");
    let no = |w: &mut World, c: RestoreCmd| {
        let o = restore(w, c);
        assert_eq!(w.get("refs/heads/main"), main, "a refusal moves nothing: {o:?}");
        match o {
            Err(RepoErr::Restore(e)) => e,
            other => panic!("not refused: {other:?}"),
        }
    };
    let good = cmd(&mut w, to, &refs);

    // The `Release` group answers nothing for the entry, names another repository, or other refs.
    w.ident.release = None;
    assert_eq!(no(&mut w, good.clone()), RestoreErr::NoEntry(ENTRY));
    w.ident.release = Some(row(t, &refs, &[RepoId(DbId(8))]));
    assert_eq!(no(&mut w, good.clone()), RestoreErr::NotNamed);
    w.ident.release = Some(row(t, &["refs/heads/main", "refs/heads/other"], &[REPO]));
    assert_eq!(no(&mut w, good.clone()), RestoreErr::Refs);
    w.ident.release = Some(row(t, &["refs/heads/../x"], &[REPO]));
    assert_eq!(no(&mut w, good.clone()), RestoreErr::Refs);

    w.ident.release = Some(row(t, &refs, &[REPO]));
    // Targets the fold's `ref_log` does not give at `to`.
    let mut forged = good.clone();
    forged.targets[0].1 = Some(oid(99));
    assert_eq!(no(&mut w, forged), RestoreErr::Targets);
    // A `to` the chain has not applied.
    let mut ahead = good.clone();
    ahead.to = Index(applied(&w).0 + 5);
    assert_eq!(no(&mut w, ahead), RestoreErr::Index);
    // The walk found an object missing.
    let mut holed = good.clone();
    holed.missing = vec![oid(1)];
    assert_eq!(no(&mut w, holed), RestoreErr::Missing(1));
    // A t after the restore's own entry.
    w.ident.release = Some(row(Timestamp(w.now.0 + DAY), &refs, &[REPO]));
    assert_eq!(no(&mut w, good.clone()), RestoreErr::Window);

    // Nothing was committed: the good command still restores.
    w.ident.release = Some(row(t, &refs, &[REPO]));
    assert_eq!(restore(&mut w, good), Ok(RepoOut::Restore(Some(to))));
    assert_eq!(w.get("refs/heads/main"), Some(oid(1)));
    assert_eq!(replays(&w), 1);

    // A t past the `ref_log` window, on a history whose clock has run past it with no move since `to`.
    let mut w = World::new();
    let (t, to) = history(&mut w);
    w.now = Timestamp(t.0 + 35 * DAY);
    w.ident.release = Some(row(t, &refs, &[REPO]));
    let c = cmd(&mut w, to, &refs);
    assert_eq!(restore(&mut w, c), Err(RepoErr::Restore(RestoreErr::Window)));
}

/// The fold's reads `decide` and the leader share: a `to` before GC's `Start` has no log of the moves after it, and a
/// pruned move after `to` cannot be read back, so both refuse rather than answer the ref's value now.
#[test]
fn targets_refuse_below_gc_start_and_below_a_pruned_move() {
    let mut w = World::new();
    let before = applied(&w);
    w.set("refs/heads/main", oid(2));
    w.record_in(REPO_FORMAT_GC, vec![RepoEvent::Gc(GcEvent::Start)]);
    let start = applied(&w);
    let main = [name("refs/heads/main")];
    let f = w.fold();
    assert_eq!(targets_at(&*f.core, &main, before), Err(RestoreErr::NoLog));
    assert_eq!(targets_at(&*f.core, &main, start), Ok(vec![(main[0].clone(), Some(oid(2)))]));
    let at_start = applied(&w);
    w.set("refs/heads/main", oid(3));
    let moved = applied(&w);
    w.set("refs/heads/main", oid(4));
    // Past the window, the next entry prunes both moves.
    w.now = Timestamp(w.now.0 + 36 * DAY);
    w.set("refs/heads/other", oid(5));
    let f = w.fold();
    assert_eq!(graftyard_git::gc::ref_log_pruned(&*f.core, &main[0]), Index(moved.0 + 1));
    assert_eq!(targets_at(&*f.core, &main, at_start), Err(RestoreErr::Pruned(main[0].clone())));
    assert_eq!(targets_at(&*f.core, &main, moved), Err(RestoreErr::Pruned(main[0].clone())));
    // At the last pruned move's own index, its value is the ref's now, which no later move replaced.
    assert_eq!(targets_at(&*f.core, &main, Index(moved.0 + 1)), Ok(vec![(main[0].clone(), Some(oid(4)))]));
}

fn stored(n: u128) -> PackRef {
    PackRef::Stored {
        id: PackId(Ulid(n)),
        checksum: graftyard_types::Digest([n as u8; 32]),
        bytes: 100,
        sites: graftyard_types::SiteSet(7),
    }
}

/// GC's guard: a walk on a disk behind the chain's newest expiring `Collect` may have read an object that run expired,
/// so the restore is refused until the shard caught up, and then commits.
#[test]
fn a_restore_walked_behind_an_expiring_collect_is_refused_until_the_disk_caught_up() {
    let mut w = World::new();
    let (t, to) = history(&mut w);
    let promoted = applied(&w);
    w.record_in(REPO_FORMAT_GC, vec![RepoEvent::Promoted(Promoted { from: Index(1), to: promoted, pack: stored(1) })]);
    let collect = |w: &mut World, live: u128, cruft: Option<u128>, expire: Vec<Index>| {
        let f = w.fold();
        let ev = Collect {
            read_at: applied(w),
            moves: graftyard_git::gc::moves(&*f.core),
            consumed: gc_packs(&*f.core),
            live: stored(live),
            cruft: cruft.map(stored),
            expire,
        };
        w.record_in(REPO_FORMAT_GC_GUARD, vec![RepoEvent::Gc(GcEvent::Collect(Box::new(ev)))]);
        applied(w)
    };
    let first = collect(&mut w, 10, Some(11), Vec::new());
    // GC's `Start` was a day before t: an expiring run needs it `RESTORE_WINDOW` old, and t stays inside the window.
    w.now = Timestamp(t.0 - DAY + 35 * DAY + 3_600_000);
    let expired = collect(&mut w, 12, None, vec![first]);
    assert_eq!(graftyard_git::gc::expired_at(&*w.fold().core), Some(expired));
    w.ident.release = Some(row(t, &["refs/heads/main"], &[REPO]));
    let mut c = cmd(&mut w, to, &["refs/heads/main"]);
    c.walked = Index(expired.0 - 1);
    let o = restore(&mut w, c.clone());
    assert_eq!(o, Err(RepoErr::Restore(RestoreErr::GcBehind { walked: Index(expired.0 - 1), expired })));
    c.walked = expired;
    assert_eq!(restore(&mut w, c), Ok(RepoOut::Restore(Some(to))));
    assert_eq!(w.get("refs/heads/main"), Some(oid(1)));
    assert_eq!(replays(&w), 1);
}

/// `verify` refuses a `RestoredTo` in an entry below 32.65, and a second one for the same `Release` entry.
#[test]
fn verify_takes_a_restore_only_in_its_format_and_once() {
    let mut w = World::new();
    let (t, to) = history(&mut w);
    w.ident.release = Some(row(t, &["refs/heads/main"], &[REPO]));
    let main = w.get("refs/heads/main");
    let ev =
        RestoredTo { entry: ENTRY, to, updates: vec![up("refs/heads/main", main, Some(oid(1)))], reason: "r".into() };
    let f = w.fold();
    let check = |format| {
        let mut s = f.scratch_at(w.now, graftyard_raft::TierSet::CORE);
        s.set_format(format);
        s.check(&RepoEvent::RestoredTo(ev.clone()))
    };
    assert!(check(graftyard_git::split::REPO_FORMAT_RESEED).is_err());
    assert!(check(REPO_FORMAT_RESTORE).is_ok());
    let gate = graftyard_release::ops::RESTORE_FORMAT;
    assert_eq!(
        (gate.family, gate.version),
        (REPO_FORMAT_RESTORE.family, REPO_FORMAT_RESTORE.version),
        "graft-ops' gate"
    );
    let c = cmd(&mut w, to, &["refs/heads/main"]);
    restore(&mut w, c).unwrap();
    let f = w.fold();
    let mut s = f.scratch_at(w.now, graftyard_raft::TierSet::CORE);
    s.set_format(REPO_FORMAT_RESTORE);
    let again = RestoredTo { updates: vec![up("refs/heads/main", Some(oid(1)), Some(oid(3)))], ..ev };
    let r = s.check(&RepoEvent::RestoredTo(again));
    assert!(r.is_err_and(|e| e.contains("was restored")), "a second restore of one entry");
}
