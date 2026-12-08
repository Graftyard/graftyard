//! A metadata split (`graftyard_git::split`; `design/DESIGN.md`, Shape, `CHILD_GROUP_AT`) on in-memory members: the
//! parent's steps as `plan` names them, its `MetaSlim` pass, and a read that fills each slimmed field from a child
//! restored from the parent's own metadata snapshot.

use std::cell::RefCell;

#[path = "stream_eq/mod.rs"]
mod stream_eq;

use graftyard_fold::{
    MemStore, Read, Restore, SnapshotFrame, SnapshotJob, Val, fold_digest, refold_digest, undo_table,
};
use graftyard_git::issue_ops::{IssueCmd, IssueErr, IssueOp, IssueOut, RepoView};
use graftyard_git::issues::{CommentId, CommentTarget, IssueChange, IssueNumber};
use graftyard_git::key::R2Key;
use graftyard_git::pack::Archived;
use graftyard_git::repo::{RepoEvent, RepoFold};
use graftyard_git::split::{
    ChildView, Filled, HalfCount, SLIM_ROWS, SLIMMED, SplitEntry, SplitStep, check_page, plan, slimmed,
};
use graftyard_git::tiers::{CORE, CommentRow, IssueRow, METADATA, RepoTiers, get_rec, int, n_key, tier_of};
use graftyard_identity::{
    AccountKind, Actor, AuthzEvent, AuthzFold, Credential, IdentityDep, NamesEvent, NamesFold, Principal,
    RepoPermission, ScopeSet, TokenKind, TokensEvent, TokensFold, UserId,
};
use graftyard_raft::{EntryBody, Fold, Format, LogEntry, PREV_ZERO, Scratch, Term, TierSet, digest};
use graftyard_types::{
    AccountId, ChainId, DbId, Digest, IdBlock, Index, NameShard, ReleaseId, RepoId, RequestId, Tier, Timestamp,
    TokenShard, Ulid,
};
use smallvec::SmallVec;

const REPO: RepoId = RepoId(DbId(7));
const OWNER: i64 = 100;
const DAY: u64 = 86_400_000;

fn tiers() -> RepoTiers {
    RepoTiers { repo: REPO, owner: AccountId(DbId(OWNER)) }
}

fn who(account: i64) -> Principal {
    Principal {
        actor: Actor::User(UserId(AccountId(DbId(account)))),
        scopes: ScopeSet(1),
        credential: Credential::Stored([account as u8; 32]),
        sso_orgs: SmallVec::new(),
    }
}

fn deps() -> Vec<(ChainId, IdentityDep)> {
    let mut names = NamesFold::new(NameShard(0));
    let mut tokens = TokensFold::new(TokenShard(0));
    let mut authz = AuthzFold::new(AccountId(DbId(OWNER)));
    authz.apply(&AuthzEvent::Opened { kind: AccountKind::User, enterprise: None });
    let id = AccountId(DbId(OWNER));
    names.apply(&NamesEvent::Account { id, suspended: false, sessions_not_before: Timestamp(0) });
    tokens.apply(&TokensEvent::Stored {
        hash: [OWNER as u8; 32],
        kind: TokenKind::Pat,
        account: id,
        scopes: ScopeSet(1),
        expires: None,
    });
    let mut out = Vec::new();
    for c in graftyard_identity::credential_chains(&who(OWNER).credential_shard(), None) {
        out.push(match c {
            ChainId::Names(_) => (c, IdentityDep::Names(names.clone())),
            ChainId::Tokens(s) => {
                let mut t = tokens.clone();
                t.shard = Some(s);
                (c, IdentityDep::Tokens(t))
            }
            _ => unreachable!(),
        });
    }
    out.push((ChainId::Authz(id), IdentityDep::Authz(authz)));
    let install = graftyard_identity::install_account();
    out.push((ChainId::Authz(install), IdentityDep::Authz(AuthzFold::new(install))));
    let _ = RepoPermission::Read;
    out
}

/// One parent member, the log it applied, and its leader's clock.
struct Parent {
    fold: RepoFold,
    log: Vec<LogEntry<RepoEvent>>,
    now: Timestamp,
    deps: Vec<(ChainId, IdentityDep)>,
}

impl Parent {
    fn new() -> Parent {
        let mut p = Parent {
            fold: RepoFold::new(REPO, AccountId(DbId(OWNER))),
            log: Vec::new(),
            now: Timestamp(DAY),
            deps: deps(),
        };
        p.entry(EntryBody::IdBlock(IdBlock::whole(0, 1).unwrap()), TierSet::CORE, Format { family: 0x20, version: 3 });
        p
    }

    fn entry(&mut self, body: EntryBody<RepoEvent>, tiers: TierSet, format: Format) -> LogEntry<RepoEvent> {
        let e = LogEntry {
            term: Term(2),
            index: Index(self.log.len() as u64 + 1),
            prev: self.log.last().map_or(PREV_ZERO, digest),
            format,
            tiers,
            at: self.now,
            requests: SmallVec::new(),
            extend: None,
            body,
        };
        self.fold.apply_entry(&e);
        self.log.push(e.clone());
        e
    }

    /// A leader's own record, after the follower's `verify` replay on the fold as it stands.
    fn record(&mut self, ev: RepoEvent) -> Result<Index, Box<str>> {
        let tag = tier_of(&ev);
        self.fold.scratch_at(self.now, tag).check(&ev)?;
        Ok(self.entry(EntryBody::Events(vec![ev]), tag, graftyard_git::split::REPO_FORMAT_SPLIT).index)
    }

    fn commit(&mut self, op: IssueOp) -> Result<IssueOut, IssueErr> {
        let cmd = IssueCmd { op, actor: who(OWNER), request: RequestId(Ulid(self.log.len() as u128)) };
        let view = RepoView::new(tiers(), &self.fold.core, &self.fold.meta, self.now);
        let needed: Vec<ChainId> = cmd.deps(&view).into_iter().collect();
        let d: Vec<_> = needed.iter().map(|k| self.deps.iter().find(|(x, _)| x == k).unwrap().clone()).collect();
        let (evs, out) = cmd.decide(&view, &d)?;
        drop(view);
        let tag = evs.iter().fold(TierSet::NONE, |t, e| t.union(tier_of(e)));
        self.entry(EntryBody::Events(evs.into_vec()), tag, Format { family: 0x20, version: 5 });
        Ok(out)
    }

    fn open_issue(&mut self, body: &str) -> IssueNumber {
        let op = IssueOp::OpenIssue {
            title: "t".into(),
            body: body.into(),
            labels: SmallVec::new(),
            assignees: SmallVec::new(),
        };
        match self.commit(op).unwrap() {
            IssueOut::Number(n) => n,
            o => panic!("{o:?}"),
        }
    }

    fn comment(&mut self, n: IssueNumber, body: &str) -> CommentId {
        match self.commit(IssueOp::Comment { on: CommentTarget::Issue(n), body: body.into(), reply_to: None }).unwrap()
        {
            IssueOut::Id(id) => CommentId(id),
            o => panic!("{o:?}"),
        }
    }

    /// The metadata snapshot at the tier's `applied`, as the snapshot writer writes it, and its `Archived` committed.
    fn snapshot(&mut self) -> (R2Key, Vec<SnapshotFrame>) {
        let mut job = SnapshotJob::begin(
            &mut *self.fold.meta,
            METADATA,
            ChainId::Repo(REPO),
            ReleaseId([0; 32]),
            Format { family: 0x20, version: 1 },
        )
        .unwrap();
        let d = job.want(&self.fold.meta);
        let mut frames = Vec::new();
        while let Some(f) = job.next(&self.fold.meta, 3) {
            frames.push(f);
        }
        graftyard_fold::end_snapshot(&mut *self.fold.meta, &METADATA);
        let key = R2Key::Snapshot {
            chain: ChainId::Repo(REPO),
            tier: Tier::Metadata,
            from: Index(0),
            to: job.to(),
            digest: d,
        };
        let a = Archived {
            key: key.clone(),
            from: Index(0),
            to: job.to(),
            from_at: Timestamp(0),
            to_at: job.to_at(),
            digest: d,
        };
        self.entry(EntryBody::Events(vec![RepoEvent::Archived(a)]), TierSet::CORE, Format { family: 0x20, version: 1 });
        (key, frames)
    }

    fn step(&self, child: Option<&ChildView>) -> SplitStep {
        plan(&self.fold.core, &self.fold.meta, 8 << 30, 7 << 30, child)
    }

    fn row<T: serde::de::DeserializeOwned>(&self, table: &str, key: &[Val]) -> Option<T> {
        get_rec(&self.fold.meta, table, key)
    }
}

/// A child member's metadata tier, restored from the parent's snapshot frames.
fn restore(frames: &[SnapshotFrame], at: Index) -> MemStore {
    let mut s = MemStore::default();
    let mut r = Restore::begin(&s, METADATA, (ChainId::Repo(REPO), at)).unwrap();
    for f in frames {
        r.frame(&mut s, f).unwrap();
    }
    r.finish(&mut s).unwrap();
    s
}

/// The parent's tier read through `Filled` over the child's rows.
fn filled<T: serde::de::DeserializeOwned>(parent: &dyn Read, child: &MemStore, table: &str, key: &[Val]) -> Option<T> {
    let missed = RefCell::new(Vec::new());
    let ch = |t: &str, k: &[Val]| Some(child.get(t, k));
    let f = Filled { meta: parent, child: &ch, missed: &missed };
    let v = get_rec(&f, table, key);
    assert!(missed.borrow().is_empty());
    v
}

/// Runs a parent through every step to the end of its slim pass, with the child restored from the seed's snapshot.
/// Returns the child's tier and the index `MetaSeed` names.
fn split(p: &mut Parent) -> (MemStore, Index) {
    assert_eq!(p.step(None), SplitStep::Split);
    p.record(RepoEvent::Split(SplitEntry::MetaSplit { child: ChainId::RepoMeta(REPO) })).unwrap();
    assert_eq!(p.step(None), SplitStep::WaitSnapshot);
    let (key, frames) = p.snapshot();
    let SplitStep::Seed { at, key: k } = p.step(None) else { panic!("{:?}", p.step(None)) };
    assert_eq!(k, key);
    p.record(RepoEvent::Split(SplitEntry::MetaSeed { at, key: k.clone() })).unwrap();
    assert_eq!(p.step(None), SplitStep::Child { at, key: k });
    let child = restore(&frames, at);
    assert_eq!(p.step(Some(&ChildView { seeded: true, loaded: false, seed: None })), SplitStep::Idle);
    assert_eq!(p.step(Some(&ChildView { seeded: true, loaded: true, seed: None })), SplitStep::Drop { seed: at });
    p.record(RepoEvent::Split(SplitEntry::MetaDropped { seed: at })).unwrap();
    let mut slims = 0;
    while p.step(Some(&ChildView { seeded: true, loaded: true, seed: None })) == SplitStep::Slim {
        p.record(RepoEvent::Split(SplitEntry::MetaSlim)).unwrap();
        slims += 1;
        assert!(slims < 10_000);
    }
    (child, at)
}

/// The text fields a read sees are the same before and after the split, for rows written before, at, and after the
/// seed, edited after it, and deleted after it; the parent holds no text of a row the seed covered.
#[test]
fn a_read_after_the_split_sees_every_text_it_saw_before() {
    let mut p = Parent::new();
    let n = p.open_issue("issue body before");
    let mut before = Vec::new();
    for i in 0..(SLIM_ROWS as u32 * 2 + 7) {
        before.push(p.comment(n, &format!("comment {i}, written before the seed")));
    }
    let edited = before[3];
    let deleted = before[5];
    // A row the seed covers and an edit after the seed: the edit wins on every read.
    let (child, seed) = split_with(&mut p, |p| {
        p.commit(IssueOp::EditComment { id: edited, body: "edited after the seed".into() }).unwrap();
        p.commit(IssueOp::DeleteComment { id: deleted }).unwrap();
    });
    let after = p.comment(n, "written after the seed");
    let meta = &p.fold.meta;
    for (i, id) in before.iter().enumerate() {
        let k = [int(id.0.0)];
        if *id == deleted {
            assert!(filled::<CommentRow>(meta, &child, "comment", &k).is_none(), "a deleted row is never filled");
            assert!(child.get("comment", &k).is_some(), "the child still holds it");
            continue;
        }
        let want = if *id == edited {
            "edited after the seed".to_string()
        } else {
            format!("comment {i}, written before the seed")
        };
        assert_eq!(&*filled::<CommentRow>(meta, &child, "comment", &k).unwrap().body, want);
        // Every row the seed covers is slimmed; the edited one, last written after it, keeps its text.
        let raw: CommentRow = p.row("comment", &k).unwrap();
        assert_eq!(&*raw.body == SLIMMED, *id != edited, "row {i}, seed {seed:?}");
    }
    assert_eq!(
        &*filled::<CommentRow>(meta, &child, "comment", &[int(after.0.0)]).unwrap().body,
        "written after the seed"
    );
    assert!(!slimmed("comment", &p.fold.meta.get("comment", &[int(after.0.0)]).unwrap()));
    // The issue's body was written before the seed, its comment count after: the count is the parent's.
    let issue: IssueRow = filled(meta, &child, "issue", &[n_key(n)]).unwrap();
    assert_eq!((&*issue.body, issue.comments), ("issue body before", before.len() as u32));
}

/// `split`, with `between` run after `MetaSeed` and before `MetaDropped`.
fn split_with(p: &mut Parent, between: impl FnOnce(&mut Parent)) -> (MemStore, Index) {
    p.record(RepoEvent::Split(SplitEntry::MetaSplit { child: ChainId::RepoMeta(REPO) })).unwrap();
    let (key, frames) = p.snapshot();
    let SplitStep::Seed { at, key: k } = p.step(None) else { panic!() };
    assert_eq!(k, key);
    p.record(RepoEvent::Split(SplitEntry::MetaSeed { at, key: k })).unwrap();
    between(p);
    let child = restore(&frames, at);
    p.record(RepoEvent::Split(SplitEntry::MetaDropped { seed: at })).unwrap();
    while p.step(Some(&ChildView { seeded: true, loaded: true, seed: None })) == SplitStep::Slim {
        p.record(RepoEvent::Split(SplitEntry::MetaSlim)).unwrap();
    }
    (child, at)
}

/// Every command still decides on the parent after the split as it did before: an edit by the author, a delete, a
/// reply to a slimmed comment, a body change on a slimmed issue, and the issue's other fields.
#[test]
fn commands_decide_the_same_on_the_slimmed_parent() {
    let mut p = Parent::new();
    let n = p.open_issue("body");
    let c = p.comment(n, "first");
    let (child, _) = split(&mut p);
    assert_eq!(&*p.row::<CommentRow>("comment", &[int(c.0.0)]).unwrap().body, SLIMMED);
    p.commit(IssueOp::Comment { on: CommentTarget::Issue(n), body: "reply".into(), reply_to: Some(c) }).unwrap();
    p.commit(IssueOp::EditComment { id: c, body: "edited".into() }).unwrap();
    p.commit(IssueOp::Change { n, change: IssueChange::Title("new title".into()) }).unwrap();
    let issue: IssueRow = filled(&p.fold.meta, &child, "issue", &[n_key(n)]).unwrap();
    assert_eq!((&*issue.title, &*issue.body), ("new title", "body"));
    p.commit(IssueOp::Change { n, change: IssueChange::Body("new body".into()) }).unwrap();
    let issue: IssueRow = filled(&p.fold.meta, &child, "issue", &[n_key(n)]).unwrap();
    assert_eq!(&*issue.body, "new body");
    assert_eq!(&*filled::<CommentRow>(&p.fold.meta, &child, "comment", &[int(c.0.0)]).unwrap().body, "edited");
    p.commit(IssueOp::DeleteComment { id: c }).unwrap();
    assert!(p.row::<CommentRow>("comment", &[int(c.0.0)]).is_none());
}

/// Members that apply the same log keep the same digests through the split and its slim pass, and the kept sum stays
/// the rows' own; the slim pass ends and shrinks the tier.
#[test]
fn members_agree_through_the_slim_pass_and_it_ends() {
    let mut p = Parent::new();
    let n = p.open_issue(&"x".repeat(500));
    for i in 0..(SLIM_ROWS * 3) {
        p.comment(n, &format!("{i} {}", "y".repeat(400)));
    }
    let bytes = |s: &dyn Read| -> usize {
        METADATA.tables.iter().flat_map(|t| s.prefix(t.name, &[])).map(|(_, c)| format!("{c:?}").len()).sum()
    };
    let size0 = bytes(&p.fold.meta);
    split(&mut p);
    let slims = p
        .log
        .iter()
        .filter(|e| matches!(&e.body, EntryBody::Events(v) if v == &[RepoEvent::Split(SplitEntry::MetaSlim)]))
        .count();
    assert!(slims >= 3, "{slims} slim entries for {} rows", SLIM_ROWS * 3);
    assert!(bytes(&p.fold.meta) * 4 < size0, "the tier shrank from {size0} to {}", bytes(&p.fold.meta));
    let mut late = RepoFold::new(REPO, AccountId(DbId(OWNER)));
    for e in &p.log {
        late.apply_entry(e);
    }
    for (t, s) in [(Tier::Core, CORE), (Tier::Metadata, METADATA)] {
        let (a, b) = match t {
            Tier::Core => (&p.fold.core, &late.core),
            Tier::Metadata => (&p.fold.meta, &late.meta),
        };
        assert_eq!(fold_digest(&**a, t), fold_digest(&**b, t));
        assert_eq!(fold_digest(&**a, t), refold_digest(&**a, &s));
    }
    assert_eq!(p.step(Some(&ChildView { seeded: true, loaded: true, seed: None })), SplitStep::Idle, "one pass only");
}

/// The followers' `verify` refuses each step out of order, twice, on the wrong group, or naming the wrong snapshot.
#[test]
fn verify_refuses_steps_out_of_order() {
    let mut p = Parent::new();
    p.open_issue("b");
    let drop0 = RepoEvent::Split(SplitEntry::MetaDropped { seed: Index(1) });
    assert!(p.record(drop0).is_err(), "no drop before the seed");
    assert!(p.record(RepoEvent::Split(SplitEntry::MetaSlim)).is_err(), "no slim before the drop");
    let wrong = RepoEvent::Split(SplitEntry::MetaSplit { child: ChainId::RepoMeta(RepoId(DbId(8))) });
    assert!(p.record(wrong).is_err(), "another repository's child");
    p.record(RepoEvent::Split(SplitEntry::MetaSplit { child: ChainId::RepoMeta(REPO) })).unwrap();
    assert!(p.record(RepoEvent::Split(SplitEntry::MetaSplit { child: ChainId::RepoMeta(REPO) })).is_err());
    let (key, _) = p.snapshot();
    let R2Key::Snapshot { to, digest: d, .. } = key.clone() else { panic!() };
    let other = R2Key::Snapshot {
        chain: ChainId::Repo(REPO),
        tier: Tier::Metadata,
        from: Index(0),
        to,
        digest: Digest([9; 32]),
    };
    assert!(p.record(RepoEvent::Split(SplitEntry::MetaSeed { at: to, key: other })).is_err(), "an uncommitted key");
    let core = R2Key::Snapshot { chain: ChainId::Repo(REPO), tier: Tier::Core, from: Index(0), to, digest: d };
    assert!(p.record(RepoEvent::Split(SplitEntry::MetaSeed { at: to, key: core })).is_err(), "a core snapshot");
    assert!(p.record(RepoEvent::Split(SplitEntry::MetaSeed { at: Index(to.0 - 1), key: key.clone() })).is_err());
    p.record(RepoEvent::Split(SplitEntry::MetaSeed { at: to, key: key.clone() })).unwrap();
    assert!(p.record(RepoEvent::Split(SplitEntry::MetaSeed { at: to, key })).is_err(), "one seed");
    assert!(p.record(RepoEvent::Split(SplitEntry::MetaDropped { seed: Index(to.0 + 1) })).is_err(), "the seed's index");
    p.record(RepoEvent::Split(SplitEntry::MetaDropped { seed: to })).unwrap();
    assert!(p.record(RepoEvent::Split(SplitEntry::MetaDropped { seed: to })).is_err(), "one drop");
    p.record(RepoEvent::Split(SplitEntry::MetaSlim)).unwrap();
}

/// The child takes only its own seed: a `MetaSeed` on a fold marked as the child needs no split before it, and the
/// child refuses `MetaSplit` and `MetaDropped`.
#[test]
fn the_child_takes_only_its_seed() {
    let mut p = Parent::new();
    p.open_issue("b");
    let (key, _) = p.snapshot();
    let R2Key::Snapshot { to, .. } = key else { panic!() };
    let mut c = Parent::new();
    c.fold.child = true;
    assert!(c.record(RepoEvent::Split(SplitEntry::MetaSplit { child: ChainId::RepoMeta(REPO) })).is_err());
    c.record(RepoEvent::Split(SplitEntry::MetaSeed { at: to, key: key.clone() })).unwrap();
    assert!(c.record(RepoEvent::Split(SplitEntry::MetaDropped { seed: to })).is_err());
    let mut parent = Parent::new();
    assert!(
        parent.record(RepoEvent::Split(SplitEntry::MetaSeed { at: to, key })).is_err(),
        "a parent seeds after its split"
    );
}

/// A read whose child row is not held yet counts the miss, and the field reads empty rather than `SLIMMED`.
#[test]
fn a_missing_child_row_is_counted() {
    let mut p = Parent::new();
    let n = p.open_issue("b");
    let c = p.comment(n, "hello");
    split(&mut p);
    let missed = RefCell::new(Vec::new());
    let none = |_: &str, _: &[Val]| None;
    let f = Filled { meta: &p.fold.meta, child: &none, missed: &missed };
    let row: CommentRow = get_rec(&f, "comment", &[int(c.0.0)]).unwrap();
    assert_eq!(&*row.body, "");
    assert_eq!(missed.borrow().as_slice(), &[("comment".to_string(), vec![int(c.0.0)])]);
    assert!(slimmed("comment", &p.fold.meta.get("comment", &[int(c.0.0)]).unwrap()));
    let _ = undo_table("comment");
}

/// A child member's restored tier is the parent's snapshot and nothing after it: the child's own entries (its
/// `MetaSeed`, and any event a test records there) leave its metadata digest unchanged, while its core tier follows.
#[test]
fn a_child_tier_takes_no_entry_after_its_restore() {
    let mut p = Parent::new();
    let n = p.open_issue("seeded");
    p.comment(n, "seeded comment");
    let (key, frames) = p.snapshot();
    let R2Key::Snapshot { to, .. } = key.clone() else { panic!() };
    let mut c = Parent::new();
    c.fold.child = true;
    c.fold.meta = Box::new(restore(&frames, to));
    let before = fold_digest(&*c.fold.meta, Tier::Metadata);
    let core0 = graftyard_fold::meta(&*c.fold.core).applied;
    c.record(RepoEvent::Split(SplitEntry::MetaSeed { at: to, key })).unwrap();
    // A metadata event in the child's log, as a buggy leader could record: the restored tier ignores it.
    c.entry(
        EntryBody::Events(vec![RepoEvent::Split(SplitEntry::MetaSlim)]),
        TierSet::CORE.union(TierSet::METADATA),
        graftyard_git::split::REPO_FORMAT_SPLIT,
    );
    assert_eq!(fold_digest(&*c.fold.meta, Tier::Metadata), before);
    assert_eq!(graftyard_fold::meta(&*c.fold.meta).applied, to, "the tier stays at the seed's index");
    assert_eq!(
        graftyard_fold::meta(&*c.fold.core).applied,
        Index(core0.0 + 2),
        "the core tier follows the child's log"
    );
}

/// The slim pass touches each row once across batch boundaries: with rows in exact multiples of `SLIM_ROWS`, the
/// pass takes the number of `MetaSlim` entries its rows need, every covered row is slimmed, and the rows on either
/// side of each boundary are slimmed too.
#[test]
fn the_slim_pass_takes_each_row_once_across_batches() {
    let mut p = Parent::new();
    let n = p.open_issue("b");
    let ids: Vec<_> = (0..SLIM_ROWS * 2).map(|i| p.comment(n, &format!("c{i}"))).collect();
    split(&mut p);
    let slims = p
        .log
        .iter()
        .filter(|e| matches!(&e.body, EntryBody::Events(v) if v == &[RepoEvent::Split(SplitEntry::MetaSlim)]))
        .count();
    // 1 issue row and 2 * SLIM_ROWS comments in batches of SLIM_ROWS: three entries.
    assert_eq!(slims, 3, "{slims} slim entries");
    for (i, id) in ids.iter().enumerate() {
        let r: CommentRow = p.row("comment", &[int(id.0.0)]).unwrap();
        assert_eq!(&*r.body, SLIMMED, "comment {i}");
    }
}

/// A `MetaSlim` entry stops at the row that reaches `SLIM_BYTES`, however few rows that is, and the next entry starts at
/// the row after it: with 60 KB bodies the first entry slims some but not all of nine comments, the pass takes at least
/// three entries, and every comment ends slimmed.
#[test]
fn a_slim_entry_stops_at_its_bytes_and_the_next_takes_the_rest() {
    use graftyard_git::split::SLIM_BYTES;
    let mut p = Parent::new();
    let n = p.open_issue("b");
    let big = "x".repeat(60_000);
    assert!(SLIM_BYTES < 9 * big.len() / 3, "nine bodies need at least three entries");
    let ids: Vec<_> = (0..9).map(|_| p.comment(n, &big)).collect();
    let body = |p: &Parent, id: &CommentId| p.row::<CommentRow>("comment", &[int(id.0.0)]).unwrap().body;
    p.record(RepoEvent::Split(SplitEntry::MetaSplit { child: ChainId::RepoMeta(REPO) })).unwrap();
    let _ = p.snapshot();
    let SplitStep::Seed { at, key } = p.step(None) else { panic!() };
    p.record(RepoEvent::Split(SplitEntry::MetaSeed { at, key })).unwrap();
    p.record(RepoEvent::Split(SplitEntry::MetaDropped { seed: at })).unwrap();
    p.record(RepoEvent::Split(SplitEntry::MetaSlim)).unwrap();
    let first = ids.iter().filter(|id| &*body(&p, id) == SLIMMED).count();
    assert!(first > 0 && first < ids.len(), "the first entry slimmed {first} of {}", ids.len());
    let mut slims = 1;
    while p.step(Some(&ChildView { seeded: true, loaded: true, seed: None })) == SplitStep::Slim {
        p.record(RepoEvent::Split(SplitEntry::MetaSlim)).unwrap();
        slims += 1;
        assert!(slims < 100);
    }
    assert!(slims >= 3, "{slims} slim entries");
    for (i, id) in ids.iter().enumerate() {
        assert_eq!(&*body(&p, id), SLIMMED, "comment {i}");
    }
}

/// A fill takes only the slimmed field: a task whose prompt was slimmed and whose summary the parent set after the
/// seed reads the child's prompt and the parent's summary; a release body slimmed reads the child's.
#[test]
fn a_fill_takes_only_the_slimmed_fields() {
    use graftyard_git::split::fill;
    use graftyard_git::task::TaskMeta;
    let enc = |t: &TaskMeta| vec![Val::Blob(postcard::to_allocvec(t).unwrap().into())];
    let base = TaskMeta {
        creator: graftyard_git::task::TaskActor::User(UserId(AccountId(DbId(OWNER)))),
        issue: None,
        snapshot: Index(1),
        prompt: Some("the prompt".into()),
        pr: None,
        summary: "old summary".into(),
        created: Timestamp(1),
    };
    let parent = TaskMeta { prompt: Some(SLIMMED.into()), summary: "new summary".into(), ..base.clone() };
    let got: TaskMeta = postcard::from_bytes(match &fill("agent_task_meta", &enc(&parent), Some(&enc(&base)))[0] {
        Val::Blob(b) => b,
        v => panic!("{v:?}"),
    })
    .unwrap();
    assert_eq!((got.prompt.as_deref(), &*got.summary), (Some("the prompt"), "new summary"));
    // The other way round: the parent's own prompt stays, its slimmed summary is the child's.
    let parent = TaskMeta { prompt: Some("mine".into()), summary: SLIMMED.into(), ..base.clone() };
    let got: TaskMeta = postcard::from_bytes(match &fill("agent_task_meta", &enc(&parent), Some(&enc(&base)))[0] {
        Val::Blob(b) => b,
        v => panic!("{v:?}"),
    })
    .unwrap();
    assert_eq!((got.prompt.as_deref(), &*got.summary), (Some("mine"), "old summary"));
}

/// With two committed metadata snapshots, the seed is the newer one: the child then holds every row written up to
/// it, and the parent slims them all.
#[test]
fn the_seed_is_the_newest_snapshot() {
    let mut p = Parent::new();
    let n = p.open_issue("b");
    p.record(RepoEvent::Split(SplitEntry::MetaSplit { child: ChainId::RepoMeta(REPO) })).unwrap();
    let (old, _) = p.snapshot();
    let late = p.comment(n, "after the first snapshot");
    let (new, _) = p.snapshot();
    let SplitStep::Seed { key, .. } = p.step(None) else { panic!("{:?}", p.step(None)) };
    assert_ne!(key, old);
    assert_eq!(key, new);
    let _ = late;
}

/// (i-1): the slimmed tier is snapshotted once its pass ends, so a later install names it and not the whole tier from
/// before `MetaDropped`. Not due before the split, mid-pass, or once a snapshot at or after the pass's end committed;
/// due when the newest snapshot predates the end, even one taken after `MetaDropped`.
#[test]
fn the_slimmed_tier_is_snapshotted_once_its_pass_ends() {
    use graftyard_git::split::slim_snapshot_due;
    let mut p = Parent::new();
    let n = p.open_issue("body");
    for i in 0..(SLIM_ROWS * 2) {
        p.comment(n, &format!("comment {i} {}", "z".repeat(300)));
    }
    let due = |p: &Parent| slim_snapshot_due(&p.fold.core, &*p.fold.meta);
    assert!(!due(&p), "no split yet");
    p.record(RepoEvent::Split(SplitEntry::MetaSplit { child: ChainId::RepoMeta(REPO) })).unwrap();
    let (whole, _) = p.snapshot();
    let SplitStep::Seed { at, key } = p.step(None) else { panic!() };
    p.record(RepoEvent::Split(SplitEntry::MetaSeed { at, key })).unwrap();
    p.record(RepoEvent::Split(SplitEntry::MetaDropped { seed: at })).unwrap();
    p.record(RepoEvent::Split(SplitEntry::MetaSlim)).unwrap();
    assert_eq!(
        p.step(Some(&ChildView { seeded: true, loaded: true, seed: None })),
        SplitStep::Slim,
        "the pass runs on"
    );
    assert!(!due(&p), "mid-pass: the tier is still being slimmed");
    while p.step(Some(&ChildView { seeded: true, loaded: true, seed: None })) == SplitStep::Slim {
        p.record(RepoEvent::Split(SplitEntry::MetaSlim)).unwrap();
    }
    assert!(due(&p), "the pass ended after the newest snapshot ({whole})");
    // A write after the end does not make it any less due.
    p.comment(n, "after the pass");
    assert!(due(&p));
    let (slim, frames) = p.snapshot();
    assert!(!due(&p), "a snapshot after the end holds the slimmed tier");
    // The new snapshot is what an install names (the newest at or below `through`), and it holds no seeded text.
    let newest = graftyard_git::tiers::snapshots(&p.fold.core, Tier::Metadata).pop().unwrap().2.key;
    assert_eq!(newest, slim);
    let restored = restore(&frames, Index(p.log.len() as u64 - 1));
    let texts = restored.prefix("comment", &[]).into_iter().filter(|(_, c)| !slimmed("comment", c)).count();
    assert_eq!(texts, 1, "only the comment written after the pass keeps its text in the slim snapshot");
}

/// (i-1)'s boundary: a snapshot taken at exactly the entry that ended the pass holds the slimmed tier, so nothing is due
/// after it, or the writer would snapshot the same tier again and again.
#[test]
fn a_snapshot_at_the_pass_end_satisfies_it() {
    use graftyard_git::split::slim_snapshot_due;
    let mut p = Parent::new();
    let n = p.open_issue("body");
    p.comment(n, "c");
    split(&mut p);
    assert!(slim_snapshot_due(&p.fold.core, &*p.fold.meta));
    p.snapshot();
    assert!(!slim_snapshot_due(&p.fold.core, &*p.fold.meta));
}

/// A fold audit of a split parent (`decisions/OPEN-QUESTIONS.md`, F88, graft-m1's metadata alarms) restores the
/// parent's metadata tier from a committed snapshot and replays the log after it (`refold_segment`, as
/// `workers/site/src/load.rs` does), and must reach the digest the live members kept. Snapshots taken before the split,
/// at the seed, mid-pass (begun before slim entries and read after them, so the slim's rewrites go through
/// `snap_undo`), and after the pass all refold through the split, the slim pass and later writes to the live digest.
#[test]
fn a_refold_of_a_split_parent_s_metadata_tier_matches_its_members() {
    use graftyard_fold::{SnapshotFrame, refold_segment};
    let mut p = Parent::new();
    let n = p.open_issue("body");
    for i in 0..(SLIM_ROWS * 3 + 5) {
        p.comment(n, &format!("comment {i} {}", "w".repeat(200)));
    }
    let mut snaps: Vec<(&str, Index, Vec<SnapshotFrame>)> = Vec::new();
    let at = |p: &Parent| Index(p.log.len() as u64);
    let (_, f) = p.snapshot();
    snaps.push(("before the split", Index(at(&p).0 - 1), f));
    p.record(RepoEvent::Split(SplitEntry::MetaSplit { child: ChainId::RepoMeta(REPO) })).unwrap();
    let (_, f) = p.snapshot();
    let SplitStep::Seed { at: seed, key } = p.step(None) else { panic!("{:?}", p.step(None)) };
    snaps.push(("the seed", seed, f));
    p.record(RepoEvent::Split(SplitEntry::MetaSeed { at: seed, key })).unwrap();
    // A row the seed covers, edited before the drop: the slim keeps its text.
    p.comment(n, "between the seed and the drop");
    p.record(RepoEvent::Split(SplitEntry::MetaDropped { seed })).unwrap();
    p.record(RepoEvent::Split(SplitEntry::MetaSlim)).unwrap();
    // A snapshot begun mid-pass and read after more slim entries and a write.
    let mut job = SnapshotJob::begin(
        &mut *p.fold.meta,
        METADATA,
        ChainId::Repo(REPO),
        ReleaseId([0; 32]),
        Format { family: 0x20, version: 1 },
    )
    .unwrap();
    let mid = job.to();
    p.record(RepoEvent::Split(SplitEntry::MetaSlim)).unwrap();
    p.comment(n, "while the mid-pass snapshot is read");
    let mut f = Vec::new();
    while let Some(x) = job.next(&p.fold.meta, 3) {
        f.push(x);
    }
    graftyard_fold::end_snapshot(&mut *p.fold.meta, &METADATA);
    snaps.push(("mid-pass", mid, f));
    while p.step(Some(&ChildView { seeded: true, loaded: true, seed: None })) == SplitStep::Slim {
        p.record(RepoEvent::Split(SplitEntry::MetaSlim)).unwrap();
    }
    let (_, f) = p.snapshot();
    snaps.push(("after the pass", Index(at(&p).0 - 1), f));
    p.comment(n, "after the pass");
    p.commit(IssueOp::Change { n, change: IssueChange::Title("later".into()) }).unwrap();
    let live = fold_digest(&*p.fold.meta, Tier::Metadata);
    for (name, from, frames) in snaps {
        let entries = p.log[from.0 as usize..].iter().cloned();
        let got = refold_segment(&tiers(), METADATA, (ChainId::Repo(REPO), from), frames.clone(), entries).unwrap();
        assert_eq!(got, live, "a refold from the snapshot {name} at {from:?}");
        // `refold-stream`: the staged refold equals a restore into a store at every index, pages of a few rows.
        let tail = &p.log[from.0 as usize..];
        stream_eq::equal_at_every_index(&tiers(), METADATA, ChainId::Repo(REPO), from, &frames, tail, 600);
    }
}

/// A `MetaSlim` entry folds the same on every release (`decisions/DECISIONS.md`, "A 32.20 `MetaSlim` keeps
/// `SLIM_BYTES`"). `a0e4d7bc` bounded each entry
/// by `SLIM_BYTES` in place, at the same format 32.20, so `repo:1048587`'s 512-row slim entries from B0-30's smoke 2
/// refolded on a later release to a metadata digest its members never held, and the fold audit alarmed on every run
/// from 2026-11-14 18:33Z. Pinned to what this slim pass folds to since `a0e4d7bc`, over rows large enough that
/// `SLIM_BYTES`, not `SLIM_ROWS`, ends each entry. A change here needs a new format and SHARED's dual-read release.
#[test]
fn a_slim_pass_folds_to_the_digest_its_release_gave() {
    let mut p = Parent::new();
    let n = p.open_issue("body");
    for i in 0..(SLIM_ROWS + 40) {
        p.comment(n, &format!("comment {i} {}", "s".repeat(1_800)));
    }
    split(&mut p);
    let slims = p
        .log
        .iter()
        .filter(|e| matches!(&e.body, EntryBody::Events(v) if v == &[RepoEvent::Split(SplitEntry::MetaSlim)]))
        .count();
    assert_eq!(slims, 8, "SLIM_BYTES ends each entry before SLIM_ROWS");
    assert_eq!(
        fold_digest(&*p.fold.meta, Tier::Metadata).hex(),
        "dd06e4b5ab5a9c0fca91a8fc693cc61b250de93657504fcb86d5fc30a9902bc7"
    );
}

/// `refold-stream` on the slimmed chain above: from a snapshot of the 552 comments taken before the split, through the
/// split, the seed, the drop and every `MetaSlim` entry, the staged refold equals a restore into a store at every
/// index, with pages of a few rows read through a cache of one page.
#[test]
fn a_staged_refold_through_a_slim_pass_equals_a_restore_at_every_index() {
    let mut p = Parent::new();
    let n = p.open_issue("body");
    for i in 0..(SLIM_ROWS + 40) {
        p.comment(n, &format!("comment {i} {}", "s".repeat(1_800)));
    }
    // Frames read as a snapshot writer reads them, with no `Archived` committed, so the split's own seed is the
    // tier's first snapshot.
    let from = Index(p.log.len() as u64);
    let mut job = SnapshotJob::begin(
        &mut *p.fold.meta,
        METADATA,
        ChainId::Repo(REPO),
        ReleaseId([0; 32]),
        Format { family: 0x20, version: 1 },
    )
    .unwrap();
    let mut frames = Vec::new();
    while let Some(f) = job.next(&p.fold.meta, 50) {
        frames.push(f);
    }
    graftyard_fold::end_snapshot(&mut *p.fold.meta, &METADATA);
    split(&mut p);
    p.comment(n, "after the pass");
    let tail = &p.log[from.0 as usize..];
    let most = stream_eq::equal_at_every_index(&tiers(), METADATA, ChainId::Repo(REPO), from, &frames, tail, 20_000);
    println!("most pages one entry read: {most}");
}

/// BF-63's fold half (`decisions/OPEN-QUESTIONS.md`, F269): `RepoReset` to t sets both tiers to a refold of the log
/// through t. On a split repository, for every t from before `MetaSplit` through the seed, the drop, the slim pass and
/// writes after it, a refold from a snapshot taken before the split equals both tiers a member held at t, and so does
/// one from the seed's snapshot for every t from the seed on. A t before `MetaSplit` refolds to the whole tier with its
/// text, as the member held it then; the child it leaves seeded is the repair package's to retire (F269).
#[test]
fn bf63_a_refold_at_any_t_across_a_split_equals_both_tiers_at_t() {
    use graftyard_fold::refold_segment;
    let mut p = Parent::new();
    let n = p.open_issue("body before");
    // Rows enough that the pass takes several `MetaSlim` entries.
    for i in 0..(SLIM_ROWS * 2 + 3) {
        p.comment(n, &format!("comment {i}"));
    }
    let core_frames = |p: &mut Parent| {
        let mut job = SnapshotJob::begin(
            &mut *p.fold.core,
            CORE,
            ChainId::Repo(REPO),
            ReleaseId([0; 32]),
            Format { family: 0x20, version: 1 },
        )
        .unwrap();
        let mut frames = Vec::new();
        while let Some(f) = job.next(&p.fold.core, 3) {
            frames.push(f);
        }
        graftyard_fold::end_snapshot(&mut *p.fold.core, &CORE);
        frames
    };
    // Each tier's digest after every entry, as a member held it.
    let held = |p: &Parent| (fold_digest(&*p.fold.core, Tier::Core), fold_digest(&*p.fold.meta, Tier::Metadata));
    let mut at: Vec<(Digest, Digest)> = p.log.iter().map(|_| (Digest([0; 32]), Digest([0; 32]))).collect();
    let pre = Index(p.log.len() as u64);
    *at.last_mut().unwrap() = held(&p);
    let pre_core = core_frames(&mut p);
    let mut job = SnapshotJob::begin(
        &mut *p.fold.meta,
        METADATA,
        ChainId::Repo(REPO),
        ReleaseId([0; 32]),
        Format { family: 0x20, version: 1 },
    )
    .unwrap();
    let mut pre_meta = Vec::new();
    while let Some(f) = job.next(&p.fold.meta, 3) {
        pre_meta.push(f);
    }
    graftyard_fold::end_snapshot(&mut *p.fold.meta, &METADATA);

    // Each step appends one entry, whose tiers a member then holds.
    let step = |p: &mut Parent, at: &mut Vec<(Digest, Digest)>, f: &mut dyn FnMut(&mut Parent)| {
        let n0 = p.log.len();
        f(p);
        assert_eq!(p.log.len(), n0 + 1);
        at.push(held(p));
    };
    step(&mut p, &mut at, &mut |p| {
        p.record(RepoEvent::Split(SplitEntry::MetaSplit { child: ChainId::RepoMeta(REPO) })).unwrap();
    });
    // The seed's snapshots of both tiers, at `MetaSplit`'s index, then the metadata one's `Archived` committed.
    let seed = Index(p.log.len() as u64);
    let seed_core = core_frames(&mut p);
    let mut key_frames = None;
    step(&mut p, &mut at, &mut |p| key_frames = Some(p.snapshot()));
    let (key, seed_meta) = key_frames.unwrap();
    let SplitStep::Seed { at: s, key: k } = p.step(None) else { panic!("{:?}", p.step(None)) };
    assert_eq!((s, &k), (seed, &key));
    step(&mut p, &mut at, &mut |p| {
        p.record(RepoEvent::Split(SplitEntry::MetaSeed { at: s, key: k.clone() })).unwrap();
    });
    step(&mut p, &mut at, &mut |p| {
        p.comment(n, "between the seed and the drop");
    });
    step(&mut p, &mut at, &mut |p| {
        p.record(RepoEvent::Split(SplitEntry::MetaDropped { seed: s })).unwrap();
    });
    while p.step(Some(&ChildView { seeded: true, loaded: true, seed: None })) == SplitStep::Slim {
        step(&mut p, &mut at, &mut |p| {
            p.record(RepoEvent::Split(SplitEntry::MetaSlim)).unwrap();
        });
    }
    step(&mut p, &mut at, &mut |p| {
        p.comment(n, "after the pass");
    });
    step(&mut p, &mut at, &mut |p| {
        p.commit(IssueOp::Change { n, change: IssueChange::Title("later".into()) }).unwrap();
    });
    assert_eq!(at.len(), p.log.len());
    assert!(
        p.log.iter().any(|e| matches!(&e.body, EntryBody::Events(v) if v == &[RepoEvent::Split(SplitEntry::MetaSlim)]))
    );

    let mut checked = 0;
    for (name, from, core, meta) in
        [("before the split", pre, &pre_core, &pre_meta), ("the seed", seed, &seed_core, &seed_meta)]
    {
        for t in from.0..=p.log.len() as u64 {
            let tail = || p.log[from.0 as usize..t as usize].iter().cloned();
            let c = refold_segment(&tiers(), CORE, (ChainId::Repo(REPO), from), core.clone(), tail()).unwrap();
            let m = refold_segment(&tiers(), METADATA, (ChainId::Repo(REPO), from), meta.clone(), tail()).unwrap();
            assert_eq!((c, m), at[t as usize - 1], "a refold from {name} at t = {t}");
            checked += 1;
        }
    }
    // Before the split the tier held the text; after the pass, the parent holds none of it.
    let (pre_m, end_m) = (at[pre.0 as usize - 1].1, at.last().unwrap().1);
    assert_ne!(pre_m, end_m);
    let slims = p
        .log
        .iter()
        .filter(|e| matches!(&e.body, EntryBody::Events(v) if v == &[RepoEvent::Split(SplitEntry::MetaSlim)]))
        .count();
    assert!(slims >= 3, "{slims}");
    assert!(checked > 2 * slims, "{checked}");
}

/// `seed-after-split`: a seed covers every row written before `MetaSplit`. BF-62's runs 6 and 7 seeded from the
/// tier's first snapshot (index 4), committed long before the split, so the child held none of the rows written since
/// and the slim emptied none of them. With only that old snapshot `plan` waits, the writer is due a snapshot at once
/// (`seed_snapshot_due`), and the next `plan` seeds from it: the child holds every row and the parent slims them.
#[test]
fn a_seed_covers_every_row_written_before_the_split() {
    use graftyard_git::split::seed_snapshot_due;
    let mut p = Parent::new();
    let n = p.open_issue("early");
    let (old, _) = p.snapshot();
    let late: Vec<_> = (0..20).map(|i| p.comment(n, &format!("written after the old snapshot {i}"))).collect();
    assert!(!seed_snapshot_due(&*p.fold.core), "no split yet");
    p.record(RepoEvent::Split(SplitEntry::MetaSplit { child: ChainId::RepoMeta(REPO) })).unwrap();
    assert_eq!(p.step(None), SplitStep::WaitSnapshot, "the old snapshot {old} predates the split");
    assert!(seed_snapshot_due(&*p.fold.core), "the writer snapshots at once");
    let (key, frames) = p.snapshot();
    assert!(!seed_snapshot_due(&*p.fold.core));
    let SplitStep::Seed { at, key: k } = p.step(None) else { panic!("{:?}", p.step(None)) };
    assert_eq!(k, key);
    p.record(RepoEvent::Split(SplitEntry::MetaSeed { at, key: k })).unwrap();
    let child = restore(&frames, at);
    p.record(RepoEvent::Split(SplitEntry::MetaDropped { seed: at })).unwrap();
    while p.step(Some(&ChildView { seeded: true, loaded: true, seed: None })) == SplitStep::Slim {
        p.record(RepoEvent::Split(SplitEntry::MetaSlim)).unwrap();
    }
    for (i, id) in late.iter().enumerate() {
        let k = [int(id.0.0)];
        assert!(child.get("comment", &k).is_some(), "the child holds row {i}");
        assert!(slimmed("comment", &p.fold.meta.get("comment", &k).unwrap()), "the parent slimmed row {i}");
        let want = format!("written after the old snapshot {i}");
        assert_eq!(&*filled::<CommentRow>(&p.fold.meta, &child, "comment", &k).unwrap().body, want);
    }
}

/// A seed that waits is seen, and never falls back to the old snapshot: every `SEED_WAIT_PASSES` passes on
/// `WaitSnapshot` give the line a row greps for, the step stays `WaitSnapshot`, and the line stops once a covering
/// snapshot commits.
#[test]
fn a_seed_that_waits_logs_and_keeps_waiting() {
    use graftyard_git::split::{SEED_WAIT_PASSES, seed_wait_note};
    let mut p = Parent::new();
    p.open_issue("early");
    p.snapshot();
    p.comment(IssueNumber(1), "after it");
    p.record(RepoEvent::Split(SplitEntry::MetaSplit { child: ChainId::RepoMeta(REPO) })).unwrap();
    for pass in 1..=SEED_WAIT_PASSES * 3 {
        assert_eq!(p.step(None), SplitStep::WaitSnapshot, "pass {pass}");
        let line = seed_wait_note(&*p.fold.core, pass);
        assert_eq!(line.is_some(), pass.is_multiple_of(SEED_WAIT_PASSES), "pass {pass}: {line:?}");
        if let Some(l) = line {
            assert!(l.starts_with("split seed waits: "), "{l}");
        }
    }
    p.snapshot();
    assert!(matches!(p.step(None), SplitStep::Seed { .. }));
    assert_eq!(seed_wait_note(&*p.fold.core, SEED_WAIT_PASSES), None);
}

/// A `MetaSeed` already committed with a seed older than its `MetaSplit`, as BF-62's runs 6 and 7 committed them, still
/// verifies and replays unchanged: `seed-after-split` changes only what a leader proposes, not `check`, so a
/// follower's verify takes it and a member folding the log from the start reaches the same digests.
#[test]
fn a_committed_seed_older_than_its_split_still_verifies_and_replays() {
    let mut p = Parent::new();
    let n = p.open_issue("early");
    let (old, _) = p.snapshot();
    let R2Key::Snapshot { to, .. } = old.clone() else { panic!() };
    let late: Vec<_> = (0..(SLIM_ROWS + 3)).map(|i| p.comment(n, &format!("after the old snapshot {i}"))).collect();
    p.record(RepoEvent::Split(SplitEntry::MetaSplit { child: ChainId::RepoMeta(REPO) })).unwrap();
    p.record(RepoEvent::Split(SplitEntry::MetaSeed { at: to, key: old })).expect("an old seed still verifies");
    p.record(RepoEvent::Split(SplitEntry::MetaDropped { seed: to })).unwrap();
    while p.step(Some(&ChildView { seeded: true, loaded: true, seed: None })) == SplitStep::Slim {
        p.record(RepoEvent::Split(SplitEntry::MetaSlim)).unwrap();
    }
    let mut replay = RepoFold::new(REPO, AccountId(DbId(OWNER)));
    for e in &p.log {
        replay.apply_entry(e);
    }
    assert_eq!(fold_digest(&*replay.core, Tier::Core), fold_digest(&*p.fold.core, Tier::Core));
    assert_eq!(fold_digest(&*replay.meta, Tier::Metadata), fold_digest(&*p.fold.meta, Tier::Metadata));
    for id in &late {
        let c = p.fold.meta.get("comment", &[int(id.0.0)]).unwrap();
        assert!(!slimmed("comment", &c), "a row after the old seed keeps its text, as before");
    }
}

/// Every row of `table` on the parent with its written index, and the child's answer for each slimmed key, as a host's
/// `/bench_seed {"halfcheck"}` pages them (`workers/site/src/split.rs`, `halfcheck`), checked in pages of `page`.
/// The child's answers for one key: `(key, row)`, possibly repeated.
type Answers = Vec<(Vec<Val>, Option<Vec<Val>>)>;

fn half(p: &Parent, child: &dyn Fn(&[Val]) -> Answers, table: &str, seed: Index, page: usize) -> HalfCount {
    let mut total = HalfCount::default();
    let mut from: Vec<Val> = Vec::new();
    loop {
        let rows: Vec<_> = graftyard_fold::Store::scan(&*p.fold.meta, table, &from, page + 1)
            .into_iter()
            .filter(|(k, _)| from.is_empty() || *k != from)
            .take(page)
            .map(|(k, s)| (k, s.written, s.cols))
            .collect();
        if rows.is_empty() {
            return total;
        }
        let answers: Vec<_> =
            rows.iter().filter(|(_, _, c)| slimmed(table, c)).flat_map(|(k, _, _)| child(k)).collect();
        total.add(&check_page(table, &rows, &answers, seed, true));
        from = rows.last().unwrap().0.clone();
    }
}

/// `MetaHalf`'s whole-table check (`tests/m7/results/m7-wp4-bf62.md`, "BF-62 after the verdict", plan 4) on a split
/// parent with rows committed before the seed, some edited and some deleted after it, and rows written after it: every
/// committed row the seed covers is slimmed and fills from the child as it was, an edited row keeps its new text and
/// is not slimmed, a deleted row is not looked at, and a row written after the seed keeps its text. Then each fault
/// the check exists to find is planted, and it counts exactly that one: a child row gone (`missing`), a child that
/// answers a key twice (`twice`), a child row of another author (`differ`), a row written after the seed and slimmed
/// (`missing` too: the child lacks it), and a row the slim skipped (`kept`).
#[test]
fn the_whole_table_check_counts_every_moved_row_and_each_planted_fault() {
    let mut p = Parent::new();
    let n = p.open_issue("issue body before the seed");
    let m = p.open_issue("");
    let before: Vec<_> =
        (0..(SLIM_ROWS + 40)).map(|i| p.comment(n, &format!("committed before the seed {i}"))).collect();
    let (edited, deleted) = (before[7], before[9]);
    let (child, seed) = split_with(&mut p, |p| {
        p.commit(IssueOp::EditComment { id: edited, body: "edited after the seed".into() }).unwrap();
        p.commit(IssueOp::DeleteComment { id: deleted }).unwrap();
    });
    let after = p.comment(m, "written after the seed");
    let child = &child;
    let ask = |table: &'static str| move |k: &[Val]| vec![(k.to_vec(), child.get(table, k))];
    let comments = half(&p, &ask("comment"), "comment", seed, 100);
    // Every comment but the deleted one; all but the edited one slimmed; each filled from the child.
    let moved = before.len() as u64 - 2;
    assert_eq!(
        comments,
        HalfCount { rows: before.len() as u64, slimmed: moved, filled: moved, ..HalfCount::default() },
        "rows {} + 1 after the seed - 1 deleted",
        before.len()
    );
    assert!(comments.pass());
    // Issue n's row was rewritten between the seed and the drop (the delete moved its count), so the slim left its
    // text. Issue m (empty body) was slimmed, which rewrote it, and its comment rewrote it again: it keeps `SLIMMED`,
    // and the child's row fills it.
    let issues = half(&p, &ask("issue"), "issue", seed, 1);
    assert_eq!((issues.rows, issues.slimmed, issues.filled), (2, 1, 1), "{issues:?}");
    assert!(issues.pass(), "{issues:?}");
    let issue = |k: IssueNumber| graftyard_fold::Store::get(&*p.fold.meta, "issue", &[n_key(k)]).unwrap();
    assert!(!slimmed("issue", &issue(n).cols) && issue(n).written > seed);
    assert!(slimmed("issue", &issue(m).cols) && issue(m).written > seed);
    let raw = |id: CommentId| p.fold.meta.get("comment", &[int(id.0.0)]).unwrap();
    assert!(!slimmed("comment", &raw(edited)) && !slimmed("comment", &raw(after)));

    // Planted faults, one at a time, each against the same parent.
    let gone = before[3];
    let missing = half(
        &p,
        &|k: &[Val]| vec![(k.to_vec(), if *k == [int(gone.0.0)] { None } else { child.get("comment", k) })],
        "comment",
        seed,
        100,
    );
    assert_eq!((missing.missing, missing.filled, missing.twice, missing.differ, missing.kept), (1, moved - 1, 0, 0, 0));
    let twice = half(
        &p,
        &|k: &[Val]| {
            let r = child.get("comment", k);
            if *k == [int(before[4].0.0)] {
                vec![(k.to_vec(), r.clone()), (k.to_vec(), r)]
            } else {
                vec![(k.to_vec(), r)]
            }
        },
        "comment",
        seed,
        100,
    );
    assert_eq!((twice.twice, twice.filled, twice.missing, twice.differ), (1, moved, 0, 0));
    let other: CommentRow = get_rec(child, "comment", &[int(before[5].0.0)]).unwrap();
    let wrong = vec![Val::Blob(
        postcard::to_allocvec(&CommentRow { author: Some(AccountId(DbId(OWNER + 1))), ..other }).unwrap().into(),
    )];
    let differ = half(
        &p,
        &|k: &[Val]| {
            vec![(k.to_vec(), if *k == [int(before[5].0.0)] { Some(wrong.clone()) } else { child.get("comment", k) })]
        },
        "comment",
        seed,
        100,
    );
    assert_eq!((differ.differ, differ.filled, differ.missing), (1, moved - 1, 0));
    // A slimmed row the seed does not cover: the row written after the seed, marked slimmed by hand. The child holds
    // no row of it.
    let mut q = Parent { fold: p.fold.clone(), log: Vec::new(), now: p.now, deps: Vec::new() };
    let _ = (&q.log, q.now, &q.deps);
    let mut r: CommentRow = get_rec(&*q.fold.meta, "comment", &[int(after.0.0)]).unwrap();
    r.body = SLIMMED.into();
    let at = Index(p.log.len() as u64 + 1);
    graftyard_fold::Store::put(
        &mut *q.fold.meta,
        "comment",
        vec![int(after.0.0)],
        graftyard_fold::Stored { written: at, cols: vec![Val::Blob(postcard::to_allocvec(&r).unwrap().into())] },
    );
    let late = half(&q, &ask("comment"), "comment", seed, 100);
    assert_eq!((late.missing, late.filled, late.kept), (1, moved, 0));
    // A row the slim skipped: one of the seed's rows as it was, with its text and an index at or before the seed (the
    // slim rewrites each row it slims, so a slimmed row's index is its `MetaSlim`'s).
    let skipped = before[11];
    graftyard_fold::Store::put(
        &mut *q.fold.meta,
        "comment",
        vec![int(skipped.0.0)],
        graftyard_fold::Stored { written: seed, cols: child.get("comment", &[int(skipped.0.0)]).unwrap() },
    );
    let kept = half(&q, &ask("comment"), "comment", seed, 100);
    assert_eq!((kept.kept, kept.filled, kept.missing), (1, moved - 1, 1));
    assert!(!kept.pass() && !late.pass() && !differ.pass() && !twice.pass() && !missing.pass());
}

/// A member's `verify` of every event of `log` on a fresh fold, each entry checked in its own format and then applied,
/// as a follower verifies entry k+1 after it applied k. `child` marks the fold as the metadata child.
fn verify_log(log: &[LogEntry<RepoEvent>], child: bool) -> Result<(), Box<str>> {
    let mut f = RepoFold::new(REPO, AccountId(DbId(OWNER)));
    f.child = child;
    for e in log {
        if let EntryBody::Events(evs) = &e.body {
            let mut s = f.scratch_at(e.at, e.tiers);
            s.set_format(e.format);
            for ev in evs {
                s.check(ev).map_err(|w| format!("entry {}: {w}", e.index.0))?;
                s.apply(ev);
            }
        }
        f.apply_entry(e);
    }
    Ok(())
}

impl Parent {
    /// `record` in `format`, as a leader that checks with the format it records in (`Scratch::set_format`).
    fn record_in(&mut self, format: Format, ev: RepoEvent) -> Result<Index, Box<str>> {
        let tag = tier_of(&ev);
        let mut s = self.fold.scratch_at(self.now, tag);
        s.set_format(format);
        s.check(&ev)?;
        drop(s);
        Ok(self.entry(EntryBody::Events(vec![ev]), tag, format).index)
    }
}

/// BF-63 (`decisions/OPEN-QUESTIONS.md`, F269; `decisions/DECISIONS.md`, "`child-reseed`"): a reset to a t below
/// `MetaSplit` leaves the parent with no split rows while `repo-meta:<id>` holds the earlier seed. The next split's
/// parent waits on that child rather than drop against rows of a timeline the reset undid, the child takes the later
/// seed as a reseed, and once it restored that seed the split completes and every read fills the reset's text.
///
/// The reset is modelled as `ResetTo` states it (`design/SHARED.md`, "Repair from the chain"): both tiers become a
/// refold of the log through t, at the reset's own index, with the entries between kept as history (here `Noop`s).
#[test]
fn bf63_a_split_after_a_reset_below_the_split_reseeds_the_child_and_completes() {
    let mut p = Parent::new();
    let n = p.open_issue("body before");
    let kept = p.comment(n, "written before t");
    let t = p.log.len();
    // After t and before the first split: an edit and a comment the reset undoes, both inside the first seed.
    p.commit(IssueOp::EditComment { id: kept, body: "edited after t".into() }).unwrap();
    let undone = p.comment(n, "written after t");
    let (old_child, seed1) = split(&mut p);
    let child_seed = |p: &Parent| {
        let st = graftyard_git::split::SplitState::of(&*p.fold.core);
        st.seed.expect("seeded")
    };
    let (_, key1) = child_seed(&p);
    // The child group as it stands after the first split: its tier the first seed's, its log one `MetaSeed`.
    let mut c = Parent::new();
    c.fold.child = true;
    c.fold.meta = Box::new(old_child);
    c.record(RepoEvent::Split(SplitEntry::MetaSeed { at: seed1, key: key1.clone() })).unwrap();

    // The reset below `MetaSplit`: both tiers a refold through t, at the next index.
    let mut r = Parent::new();
    r.log.clear();
    r.fold = RepoFold::new(REPO, AccountId(DbId(OWNER)));
    for e in &p.log[..t] {
        r.fold.apply_entry(e);
        r.log.push(e.clone());
    }
    let at_t = (fold_digest(&*r.fold.core, Tier::Core), fold_digest(&*r.fold.meta, Tier::Metadata));
    while r.log.len() < p.log.len() {
        r.entry(EntryBody::Noop, TierSet::CORE.union(TierSet::METADATA), Format { family: 0x20, version: 1 });
    }
    let mut refold = RepoFold::new(REPO, AccountId(DbId(OWNER)));
    for e in &p.log[..t] {
        refold.apply_entry(e);
    }
    assert_eq!(
        at_t,
        (fold_digest(&*refold.core, Tier::Core), fold_digest(&*refold.meta, Tier::Metadata)),
        "both tiers at t"
    );
    assert_eq!(graftyard_git::split::SplitState::of(&*r.fold.core), Default::default(), "no split rows below it");
    assert_eq!(&*r.row::<CommentRow>("comment", &[int(kept.0.0)]).unwrap().body, "written before t");
    assert!(r.row::<CommentRow>("comment", &[int(undone.0.0)]).is_none());

    // The second split.
    let after = r.comment(n, "written after the reset");
    assert_eq!(r.step(None), SplitStep::Split);
    r.record(RepoEvent::Split(SplitEntry::MetaSplit { child: ChainId::RepoMeta(REPO) })).unwrap();
    let (key2, frames2) = r.snapshot();
    let SplitStep::Seed { at: seed2, key: k } = r.step(None) else { panic!("{:?}", r.step(None)) };
    assert_eq!(k, key2);
    assert!(seed2 > seed1, "a later split's seed is later: {seed2:?} after {seed1:?}");
    r.record(RepoEvent::Split(SplitEntry::MetaSeed { at: seed2, key: key2.clone() })).unwrap();
    // The child still answers seeded and loaded, for the earlier seed: the parent seeds it again and drops nothing.
    let stale = ChildView { seeded: true, loaded: true, seed: Some(seed1) };
    assert_eq!(r.step(Some(&stale)), SplitStep::Child { at: seed2, key: key2.clone() }, "no drop against the old seed");

    // The child takes the later seed only as a reseed, in its format, and never an earlier or the same one.
    let reseed = RepoEvent::Split(SplitEntry::MetaSeed { at: seed2, key: key2.clone() });
    let resplit = graftyard_git::split::REPO_FORMAT_RESEED;
    assert!(c.record(reseed.clone()).is_err(), "a 32.20 child takes one seed, as committed children did");
    assert!(c.record_in(resplit, RepoEvent::Split(SplitEntry::MetaSeed { at: seed1, key: key1.clone() })).is_err());
    c.record_in(resplit, reseed.clone()).unwrap();
    assert!(c.record_in(resplit, reseed).is_err(), "one reseed for a seed");
    assert_eq!(child_seed(&c), (seed2, key2.clone()));
    // A parent never takes it, in any format.
    assert!(r.record_in(resplit, RepoEvent::Split(SplitEntry::MetaSeed { at: seed2, key: key2 })).is_err());
    // Every member of the child verifies its log: the first seed in 32.20, the reseed in 32.64.
    verify_log(&c.log, true).unwrap();
    verify_log(&p.log, false).unwrap();
    verify_log(&r.log, false).unwrap();

    // Each child member drops the earlier seed's tier and restores the later one; until then it is not loaded.
    let reseeded = ChildView { seeded: true, loaded: false, seed: Some(seed2) };
    assert_eq!(r.step(Some(&reseeded)), SplitStep::Idle);
    let child = restore(&frames2, seed2);
    let loaded = ChildView { seeded: true, loaded: true, seed: Some(seed2) };
    assert_eq!(r.step(Some(&loaded)), SplitStep::Drop { seed: seed2 });
    r.record(RepoEvent::Split(SplitEntry::MetaDropped { seed: seed2 })).unwrap();
    while r.step(Some(&loaded)) == SplitStep::Slim {
        r.record(RepoEvent::Split(SplitEntry::MetaSlim)).unwrap();
    }
    assert_eq!(r.step(Some(&loaded)), SplitStep::Idle, "the split completed");
    // A parent never takes a second seed, in any format, even at a later committed snapshot.
    let (key3, _) = r.snapshot();
    let R2Key::Snapshot { to: at3, .. } = key3.clone() else { panic!() };
    assert!(r.record_in(resplit, RepoEvent::Split(SplitEntry::MetaSeed { at: at3, key: key3 })).is_err());
    assert_eq!(&*r.row::<CommentRow>("comment", &[int(kept.0.0)]).unwrap().body, SLIMMED);
    // Every read fills the reset's text, which the old child does not hold.
    let meta = &r.fold.meta;
    assert_eq!(&*filled::<CommentRow>(meta, &child, "comment", &[int(kept.0.0)]).unwrap().body, "written before t");
    assert_eq!(
        &*filled::<CommentRow>(meta, &child, "comment", &[int(after.0.0)]).unwrap().body,
        "written after the reset"
    );
    // The reset gave the undone comment's id out again: the earlier seed's child holds other text under that key, which a
    // drop against it would have served.
    assert_eq!(after, undone);
    let stale_row: CommentRow = get_rec(&*c.fold.meta, "comment", &[int(undone.0.0)]).unwrap();
    assert_eq!(&*stale_row.body, "written after t");
    let issue: IssueRow = filled(meta, &child, "issue", &[n_key(n)]).unwrap();
    assert_eq!((&*issue.body, issue.comments), ("body before", 2));
    verify_log(&r.log, false).unwrap();
}

/// BF-63, above the split (`design/DESIGN.md`, Shape, validation row 7): a reset to a t at or after `MetaSeed` keeps
/// the parent's seed, which is the child's, so the parent goes on against the child it has and reseeds nothing; both
/// tiers equal a refold at t (`bf63_a_refold_at_any_t_across_a_split_equals_both_tiers_at_t` checks every t).
#[test]
fn bf63_a_reset_above_the_seed_keeps_the_child() {
    let mut p = Parent::new();
    let n = p.open_issue("b");
    p.comment(n, "before");
    let (_, seed) = split(&mut p);
    p.comment(n, "after");
    let mut r = RepoFold::new(REPO, AccountId(DbId(OWNER)));
    for (i, e) in p.log.iter().enumerate() {
        r.apply_entry(e);
        let st = graftyard_git::split::SplitState::of(&*r.core);
        let Some((at, _)) = st.seed else { continue };
        assert_eq!(at, seed, "entry {i}");
        let view = ChildView { seeded: true, loaded: true, seed: Some(seed) };
        let step = plan(&*r.core, &r.meta, 8 << 30, 7 << 30, Some(&view));
        assert!(!matches!(step, SplitStep::Child { .. } | SplitStep::Seed { .. }), "entry {i}: {step:?}");
    }
}
