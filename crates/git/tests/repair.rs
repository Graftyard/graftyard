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
    ReleaseRows { restores: [(ENTRY, r)].into(), ..Default::default() }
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

// ---- M7-WP17's second half: `ResetTo` (`decisions/DECISIONS.md`, "`reset-to`") ----

use graftyard_git::issue_ops::IssueOp;
use graftyard_git::issues::{CommentTarget, IssueNumber};
use graftyard_git::repair::{Prepared, REPO_FORMAT_RESET, ResetCmd, ResetEvent, reset_row, reset_targets};
use graftyard_release::RepoResetRow;

const RESET: u64 = 57;

fn reset_rows(at: Timestamp, repo: RepoId) -> ReleaseRows {
    let r = RepoResetRow { repo, at, reason: "undo a bad import".into(), committed: at };
    ReleaseRows { resets: [(RESET, r)].into(), ..Default::default() }
}

fn open_issue(w: &mut World, title: &str) -> IssueNumber {
    let o = w.commit(issue(
        user(OWNER),
        IssueOp::OpenIssue {
            title: title.into(),
            body: "b".into(),
            labels: Default::default(),
            assignees: Default::default(),
        },
    ));
    IssueNumber(number(&o))
}

fn comment(w: &mut World, n: IssueNumber, body: &str) {
    let o = w.commit(issue(
        user(OWNER),
        IssueOp::Comment { on: CommentTarget::Issue(n), body: body.into(), reply_to: None },
    ));
    o.unwrap();
}

/// Both tiers refolded to `to` from the leader's log, as a member's prepare job refolds them from a snapshot.
fn refold(w: &World, to: Index) -> RepoFold {
    let l = w.repo.leader();
    let mut f = graftyard_raft::GroupFold::new(RepoFold::new(REPO, AccountId(DbId(OWNER))));
    for e in w.repo.members[l.0 as usize].log().iter().take_while(|e| e.index <= to) {
        f.apply(e);
    }
    f.fold
}

/// Fills the prepared slot of `sites`' members, in the member and on its disk, with content refolded to `to`.
fn prepare(w: &mut World, sites: &[usize], entry: u64, to: Index) -> Prepared {
    let r = refold(w, to);
    let p = Prepared::new(entry, to, r.core.clone(), r.meta.clone());
    for &s in sites {
        *w.repo.members[s].group_fold().fold.prepared.borrow_mut() = Some(p.clone());
        *w.repo.disks[s].fold.fold.prepared.borrow_mut() = Some(p.clone());
    }
    p
}

/// GC on, an issue with a comment, t taken, then another issue, a comment on the first, and `main` force-pushed.
fn reset_history(w: &mut World) -> (Timestamp, Index, IssueNumber, IssueNumber) {
    w.record_in(REPO_FORMAT_GC, vec![RepoEvent::Gc(GcEvent::Start)]);
    let kept = open_issue(w, "kept");
    comment(w, kept, "before t");
    w.set("refs/heads/feature", oid(20));
    w.now = Timestamp(w.now.0 + DAY);
    let (t, to) = (w.now, applied(w));
    w.now = Timestamp(w.now.0 + DAY);
    let gone = open_issue(w, "undone");
    comment(w, kept, "after t");
    w.set("refs/heads/main", oid(2));
    w.set("refs/heads/other", oid(30));
    (t, to, kept, gone)
}

fn reset_go(w: &mut World, to: Index) -> RepoOutcome {
    let c = reset_cmd(w, to);
    w.commit(RepoCmd::Reset(c))
}

fn reset_cmd(w: &mut World, to: Index) -> ResetCmd {
    let f = w.fold();
    let targets = reset_targets(&*f.core, to).unwrap();
    ResetCmd { entry: RESET, to, targets, walked: applied(w), missing: Vec::new() }
}

fn to_event(w: &mut World, p: &Prepared) -> RepoEvent {
    let f = w.fold();
    RepoEvent::Reset(ResetEvent::To { entry: RESET, to: p.to, digests: p.digests, updates: p.updates(&f.core) })
}

/// A reset's `To` makes both tiers' content what a refold at `to` holds and keeps every bookkeeping row as it stood:
/// the refs and the issue opened after `to` go, the comment after `to` goes, and the issue and comment numbers go on
/// from where they were, so the next issue does not take the undone one's number. The moves send `push`, `create` and
/// `delete` webhooks and nothing for the issues.
#[test]
fn a_reset_swaps_both_tiers_content_to_a_refold_at_to_and_keeps_the_bookkeeping() {
    let mut w = World::new();
    let (t, to, kept, gone) = reset_history(&mut w);
    w.ident.release = Some(reset_rows(t, REPO));
    assert_eq!(reset_go(&mut w, to), Ok(RepoOut::Reset(Some(to))));
    let prepared_at = applied(&w);
    let before = w.fold();
    let counter_before: Option<Vec<graftyard_fold::Val>> = graftyard_fold::Read::get(&*before.core, "counter", &[]);
    let p = prepare(&mut w, &[0, 1, 2], RESET, to);
    let ev = to_event(&mut w, &p);
    let RepoEvent::Reset(ResetEvent::To { updates, .. }) = &ev else { unreachable!() };
    assert_eq!(
        updates.iter().map(|u| (u.name.display(), u.new)).collect::<Vec<_>>(),
        vec![("refs/heads/main".into(), Some(oid(1))), ("refs/heads/other".into(), None)]
    );
    assert!(!graftyard_git::repair::reset_snapshot_owed(&*w.fold().core), "no reset done yet");
    w.record_in(REPO_FORMAT_RESET, vec![ev]);
    let done = applied(&w);

    let f = w.fold();
    let at_to = refold(&w, to);
    for (tier, keep, live, then) in [
        (graftyard_types::Tier::Core, graftyard_git::repair::KEEP_CORE, &f.core, &at_to.core),
        (graftyard_types::Tier::Metadata, graftyard_git::repair::KEEP_META, &f.meta, &at_to.meta),
    ] {
        let schema = if tier == graftyard_types::Tier::Core { tiers::CORE } else { tiers::METADATA };
        for t in graftyard_fold::content_tables(&schema, keep) {
            assert_eq!(
                graftyard_fold::Read::prefix(&**live, t, &[]),
                graftyard_fold::Read::prefix(&**then, t, &[]),
                "{t}"
            );
        }
        // The tier's kept sum stays its rows' sum: a refold of the live rows gives the digest `apply` keeps.
        assert_eq!(graftyard_fold::refold_digest(&**live, &schema), graftyard_fold::fold_digest(&**live, tier));
        assert_eq!(graftyard_fold::digest_at(&**live, done), Some(graftyard_fold::fold_digest(&**live, tier)));
    }
    assert_eq!(w.get("refs/heads/main"), Some(oid(1)));
    assert_eq!(w.get("refs/heads/other"), None);
    assert_eq!(w.get("refs/heads/feature"), Some(oid(20)));
    assert!(graftyard_fold::Read::get(&*f.meta, "issue", &[tiers::n_key(gone)]).is_none(), "the undone issue goes");
    assert!(graftyard_fold::Read::get(&*f.meta, "issue", &[tiers::n_key(kept)]).is_some());
    assert_eq!(
        graftyard_fold::Read::get(&*f.core, "counter", &[]),
        counter_before,
        "the issue counter stays past the undone issue"
    );
    assert_eq!(reset_row(&*f.core, RESET).and_then(|r| r.done), Some(done));
    assert!(done > prepared_at);
    // The next issue takes a new number, not the undone one's.
    let next = open_issue(&mut w, "after the reset");
    assert!(next.0 > gone.0, "{next:?} after {gone:?}");
    // The `To` sends a push per moved branch, a delete for `other`, and nothing for its issues.
    let l = w.repo.leader();
    let e = w.repo.members[l.0 as usize].log().iter().find(|e| e.index == done).unwrap().clone();
    let hooks = graftyard_git::hooks::webhooks(&f.core, REPO, &e);
    let names: Vec<_> = hooks.iter().map(|h| (h.event, h.action)).collect();
    assert_eq!(names, vec![("push", None), ("push", None), ("delete", None)], "{hooks:?}");
    // Search rebuilds the repository's documents.
    let info = graftyard_git::search::RepoInfo::of(REPO, &*f.core).unwrap();
    assert!(matches!(
        graftyard_git::search::docs_for(info, &*f.meta, std::slice::from_ref(&e))[..],
        [graftyard_git::search::DocOp::Repo]
    ));
    // A second `Prepare` for the same entry is refused as done, and the chain verifies on a fresh follower.
    let o = reset_go(&mut w, to);
    assert_eq!(o, Err(RepoErr::Restore(RestoreErr::Done(done))));
    // The `To` owes a snapshot of each tier past it, which only a leader names a writer for (`Repo::needs_leader`);
    // a core snapshot alone leaves the metadata one owed.
    assert!(graftyard_git::repair::reset_snapshot_owed(&*w.fold().core));
    let snap = |w: &mut World, tier| {
        let (to, at) = (applied(w), w.now);
        let digest = Digest([tier as u8 + 1; 32]);
        let key = graftyard_git::R2Key::Snapshot { chain: ChainId::Repo(REPO), tier, from: Index(0), to, digest };
        let a = graftyard_git::Archived { key, from: Index(0), to, from_at: at, to_at: at, digest };
        w.record(vec![RepoEvent::Archived(a)]);
    };
    snap(&mut w, graftyard_types::Tier::Core);
    assert!(graftyard_git::repair::reset_snapshot_owed(&*w.fold().core), "the metadata tier's is still owed");
    snap(&mut w, graftyard_types::Tier::Metadata);
    assert!(!graftyard_git::repair::reset_snapshot_owed(&*w.fold().core));
}

/// The lead's condition: a voter whose prepared content is missing, or prepared for another entry, refuses the `To`
/// and swaps nothing, while the leader and the third voter commit it. Once its own prepare is ready, the leader's
/// retry applies it, and every member then holds the same tiers.
#[test]
fn a_voter_without_this_reset_s_content_refuses_the_to_and_catches_up_once_prepared() {
    for other_entry in [false, true] {
        let mut w = World::new();
        let (t, to, _, _) = reset_history(&mut w);
        w.ident.release = Some(reset_rows(t, REPO));
        reset_go(&mut w, to).unwrap();
        let l = w.repo.leader().0 as usize;
        let (ready, behind) = ((l + 1) % 3, (l + 2) % 3);
        let p = prepare(&mut w, &[l, ready], RESET, to);
        if other_entry {
            prepare(&mut w, &[behind], RESET + 1, to);
        }
        let ev = to_event(&mut w, &p);
        w.record_in(REPO_FORMAT_RESET, vec![ev]);
        let done = w.repo.members[l].state().commit;
        let refused: Vec<_> = w
            .repo
            .behind
            .iter()
            .filter_map(|a| match a {
                graftyard_raft::Alarm::Refused { site, .. } => Some(site.0 as usize),
                _ => None,
            })
            .collect();
        assert!(refused.contains(&behind) && !refused.contains(&ready), "{:?}", w.repo.behind);
        assert!(w.repo.members[behind].state().applied < done, "the behind voter swapped nothing");
        let core = |w: &World, i: usize| {
            graftyard_fold::fold_digest(&*w.repo.members[i].group_fold().fold.core, graftyard_types::Tier::Core)
        };
        assert_eq!(core(&w, l), core(&w, ready));
        // Its prepare finishes; the leader's next try (cannot_follow's retry) carries the `To` to it.
        prepare(&mut w, &[behind], RESET, to);
        for _ in 0..5 {
            w.now = Timestamp(w.now.0 + 6_000);
            let now = w.now;
            for s in SITES {
                w.repo.on(s, now, |m, t| m.tick(t));
            }
            w.repo.deliver(w.now);
        }
        assert!(w.repo.members[behind].state().applied >= done, "other_entry {other_entry}");
        assert_eq!(core(&w, l), core(&w, behind));
        let meta = |w: &World, i: usize| {
            graftyard_fold::fold_digest(&*w.repo.members[i].group_fold().fold.meta, graftyard_types::Tier::Metadata)
        };
        assert_eq!(meta(&w, l), meta(&w, behind));
    }
}

/// `decide`'s refusals for a reset, and `verify`'s format rule.
#[test]
fn a_reset_is_refused_for_each_case_decide_must() {
    let mut w = World::new();
    let (t, to, _, _) = reset_history(&mut w);
    let c = reset_cmd(&mut w, to);
    let go = |w: &mut World, c: &ResetCmd| w.commit(RepoCmd::Reset(c.clone()));
    w.ident.release = Some(ReleaseRows::default());
    assert_eq!(go(&mut w, &c), Err(RepoErr::Restore(RestoreErr::NoEntry(RESET))));
    w.ident.release = Some(reset_rows(t, RepoId(DbId(99))));
    assert_eq!(go(&mut w, &c), Err(RepoErr::Restore(RestoreErr::NotNamed)));
    w.ident.release = Some(reset_rows(Timestamp(w.now.0 + DAY), REPO));
    assert_eq!(go(&mut w, &c), Err(RepoErr::Restore(RestoreErr::Window)));
    w.ident.release = Some(reset_rows(t, REPO));
    let mut forged = c.clone();
    forged.targets[0].1 = Some(oid(77));
    assert_eq!(go(&mut w, &forged), Err(RepoErr::Restore(RestoreErr::Targets)));
    let mut lost = c.clone();
    lost.missing = vec![oid(5)];
    assert_eq!(go(&mut w, &lost), Err(RepoErr::Restore(RestoreErr::Missing(1))));
    let mut ahead = c.clone();
    ahead.to = Index(applied(&w).0 + 5);
    assert_eq!(go(&mut w, &ahead), Err(RepoErr::Restore(RestoreErr::Index)));
    assert_eq!(go(&mut w, &c), Ok(RepoOut::Reset(Some(to))));
    // Another entry's reset waits while this one is prepared and has not lapsed.
    let mut rows = reset_rows(t, REPO);
    let r = rows.resets[&RESET].clone();
    rows.resets.insert(RESET + 1, r);
    w.ident.release = Some(rows);
    let second = ResetCmd { entry: RESET + 1, ..reset_cmd(&mut w, to) };
    assert_eq!(go(&mut w, &second), Err(RepoErr::Restore(RestoreErr::Pending(RESET))));
    // `RESET_TRY` after its `Prepare`, the first lapsed, and the other entry's reset goes ahead.
    w.now = Timestamp(w.now.0 + graftyard_git::repair::RESET_TRY);
    assert_eq!(go(&mut w, &second), Ok(RepoOut::Reset(Some(to))));
    // `verify` takes a reset only in 32.66.
    let f = w.fold();
    let ev = RepoEvent::Reset(ResetEvent::Prepare { entry: RESET + 2, to, reason: "r".into() });
    let check = |format| {
        let mut s = f.scratch_at(w.now, graftyard_raft::TierSet::CORE);
        s.set_format(format);
        s.check(&ev)
    };
    assert!(check(REPO_FORMAT_RESTORE).is_err());
    assert!(check(REPO_FORMAT_RESET).is_ok());
    let gate = graftyard_release::ops::RESET_FORMAT;
    assert_eq!((gate.family, gate.version), (REPO_FORMAT_RESET.family, REPO_FORMAT_RESET.version), "graft-ops' gate");
}

/// A `To` whose prepared content differs (another `to`, or other digests) is refused on every member, so the leader's
/// own `record` refuses it and nothing commits.
#[test]
fn a_to_with_other_content_or_another_to_is_refused_by_the_leader() {
    let mut w = World::new();
    let (t, to, _, _) = reset_history(&mut w);
    w.ident.release = Some(reset_rows(t, REPO));
    reset_go(&mut w, to).unwrap();
    let p = prepare(&mut w, &[0, 1, 2], RESET, to);
    let f = w.fold();
    let mut s = f.scratch_at(w.now, graftyard_raft::TierSet::CORE);
    s.set_format(REPO_FORMAT_RESET);
    let base = ResetEvent::To { entry: RESET, to, digests: p.digests, updates: p.updates(&f.core) };
    assert!(s.check(&RepoEvent::Reset(base.clone())).is_ok());
    let ResetEvent::To { updates, .. } = &base else { unreachable!() };
    let other_to = ResetEvent::To { entry: RESET, to: Index(to.0 - 1), digests: p.digests, updates: updates.clone() };
    assert!(s.check(&RepoEvent::Reset(other_to)).is_err());
    let other_digests =
        ResetEvent::To { entry: RESET, to, digests: [p.digests[1], p.digests[0]], updates: updates.clone() };
    assert!(s.check(&RepoEvent::Reset(other_digests)).unwrap_err().contains(graftyard_git::repair::PREPARE_MISSING));
    let fewer = ResetEvent::To { entry: RESET, to, digests: p.digests, updates: updates[1..].to_vec() };
    assert!(s.check(&RepoEvent::Reset(fewer)).is_err());
    // Content this member prepared for the entry at another `to`, sent with its digests under the row's `to`.
    let q = prepare(&mut w, &[0, 1, 2], RESET, Index(to.0 - 1));
    let f = w.fold();
    let mut s = f.scratch_at(w.now, graftyard_raft::TierSet::CORE);
    s.set_format(REPO_FORMAT_RESET);
    let elsewhere = ResetEvent::To { entry: RESET, to, digests: q.digests, updates: q.updates(&f.core) };
    assert!(s.check(&RepoEvent::Reset(elsewhere)).unwrap_err().contains(graftyard_git::repair::PREPARE_MISSING));
}
