//! BF-85's identity half on real `graftyard_raft::Member`s (`build/BUILD-PLAN.md`, M7-WP13): a site admin deletes and
//! undeletes an org, a user and a repository on day 1 and on day 89, an undelete on day 91 is refused, the owner's own
//! admin and a stranger are refused, each event names the admin, and the finisher suspends and restores the account's
//! row. Every dependency is read through `fresh` on its own group, as the leader's host does once per entry.

mod common;

use common::world::{FreshLeader, OPS, World};
use common::{A, acct};
use graftyard_identity::audit::{self, AuditRead, Owed};
use graftyard_identity::finish::{RepoLife, RepoStep, Step};
use graftyard_identity::{
    AccountCapture, AccountKind, AuthzCmd, AuthzErr, AuthzEvent, AuthzFold, AuthzOp, AuthzOut, AuthzRead, IdBlock,
    IdentityCmd, IdentityErr, IdentityFold, IdentityOp, Login, NameKey, NamesCmd, NamesFold, NamesOp, NamesRead,
    OrgRole, RETAIN_DELETED_MS, RepoEntry, RepoName, UserId, account_shard, install_account, name_shard,
};
use graftyard_raft::{CommitError, EntryBody};
use graftyard_types::{AccountId, ChainId, CredentialShard, Timestamp};

const DAY: u64 = 86_400_000;

fn as_user(u: AccountId) -> CredentialShard {
    CredentialShard { account: Some(u), key: None }
}

fn refused<O: std::fmt::Debug, E: std::fmt::Debug>(r: Result<graftyard_raft::Acked<O>, CommitError<E>>) -> E {
    match r {
        Err(CommitError::Refused { err, .. }) => err,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

fn account(w: &mut World, u: AccountId) {
    let op = NamesOp::PutAccount { id: u, suspended: false, sessions_not_before: Timestamp(0) };
    w.names_cmd(ChainId::Names(account_shard(u)), NamesCmd { cred: OPS, op }).unwrap();
}

fn open(w: &mut World, owner: AccountId, kind: AccountKind, admin: AccountId) {
    w.authz_cmd(owner, AuthzCmd { cred: OPS, op: AuthzOp::Open { kind, enterprise: None } }).unwrap();
    let g = w.authz(owner);
    let l = g.leader().unwrap();
    g.id_block(l, IdBlock::whole(0, 40 + owner.0.0 as u32 % 50).unwrap()).unwrap();
    g.settle(&mut |c| panic!("{c}"));
    if kind == AccountKind::Org {
        let op = AuthzOp::SetMember { user: UserId(admin), role: Some(OrgRole::Admin) };
        w.authz_cmd(owner, AuthzCmd { cred: OPS, op }).unwrap();
    }
    account(w, admin);
}

/// Every group's clock moves `ms`, and each re-elects if its leader's lease lapsed.
fn advance(w: &mut World, ms: u64) {
    fn tick<C: graftyard_raft::Command>(g: &mut common::Group<C>, ms: u64) {
        g.advance(ms);
        g.deliver_all();
        if g.leader().is_none() {
            g.elect(A);
        }
    }
    w.names.values_mut().for_each(|g| tick(g, ms));
    w.tokens.values_mut().for_each(|g| tick(g, ms));
    w.authz.values_mut().for_each(|g| tick(g, ms));
}

struct Install {
    w: World,
    /// An admin of the install's own org: a site admin.
    site: AccountId,
    /// An org, its own admin, and a user account.
    org: AccountId,
    org_admin: AccountId,
    user: AccountId,
}

fn install() -> Install {
    let mut w = World::default();
    let (site, org, org_admin, user) = (acct(0, 2, 1), acct(0, 19, 1), acct(0, 12, 1), acct(0, 12, 2));
    open(&mut w, install_account(), AccountKind::Org, site);
    open(&mut w, org, AccountKind::Org, org_admin);
    open(&mut w, user, AccountKind::User, user);
    Install { w, site, org, org_admin, user }
}

fn delete(w: &mut World, who: AccountId, owner: AccountId, days: u64) -> Result<(), AuthzErr> {
    let retain_until = Timestamp(w.authz(owner).now.0 + days * DAY);
    let op = AuthzOp::DeleteAccount { retain_until, suspended: false, reason: "spam account, INC-77".into() };
    w.authz_cmd(owner, AuthzCmd { cred: as_user(who), op }).map(|_| ()).map_err(|e| match e {
        CommitError::Refused { err, .. } => err,
        other => panic!("{other:?}"),
    })
}

fn undelete(w: &mut World, who: AccountId, owner: AccountId) -> Result<(), AuthzErr> {
    let op = AuthzOp::UndeleteAccount { reason: "appeal granted".into() };
    w.authz_cmd(owner, AuthzCmd { cred: as_user(who), op }).map(|_| ()).map_err(|e| match e {
        CommitError::Refused { err, .. } => err,
        other => panic!("{other:?}"),
    })
}

/// The events of `owner`'s committed log, in order.
fn events(w: &mut World, owner: AccountId) -> Vec<AuthzEvent> {
    let g = w.authz(owner);
    let m = g.m(g.leader().unwrap());
    let commit = m.state().commit.0 as usize;
    m.log()[..commit]
        .iter()
        .flat_map(|e| match &e.body {
            EntryBody::Events(evs) => evs.clone(),
            _ => Vec::new(),
        })
        .collect()
}

/// BF-85: an org and a user, each deleted and undeleted on day 1 and on day 89 by a site admin; on day 91 the undelete
/// is refused. Only a site admin deletes or undeletes; the org's own admin, a stranger and the operator are refused,
/// and the install's own account is never deleted. Each event names the admin and the reason.
#[test]
fn a_site_admin_deletes_and_undeletes_an_account_within_ninety_days_and_no_one_else_does() {
    let Install { mut w, site, org, org_admin, user } = install();
    let stranger = acct(0, 12, 9);
    account(&mut w, stranger);
    // Only a site admin.
    assert_eq!(delete(&mut w, org_admin, org, 90), Err(AuthzErr::Forbidden), "the org's own admin");
    assert_eq!(delete(&mut w, stranger, org, 90), Err(AuthzErr::Forbidden), "a stranger");
    let ops = AuthzOp::DeleteAccount { retain_until: Timestamp(1), suspended: false, reason: "x".into() };
    assert_eq!(refused(w.authz_cmd(org, AuthzCmd { cred: OPS, op: ops })), AuthzErr::Forbidden, "the operator");
    assert_eq!(delete(&mut w, site, install_account(), 90), Err(AuthzErr::Forbidden), "the install itself");
    assert_eq!(delete(&mut w, site, org, 91), Err(AuthzErr::BadRecord), "past 90 days");
    let empty = AuthzOp::DeleteAccount {
        retain_until: Timestamp(w.authz(org).now.0 + DAY),
        suspended: false,
        reason: "  ".into(),
    };
    assert_eq!(refused(w.authz_cmd(org, AuthzCmd { cred: as_user(site), op: empty })), AuthzErr::BadRecord);
    assert_eq!(undelete(&mut w, site, org), Err(AuthzErr::NotDeleted));

    for owner in [org, user] {
        // Day 1.
        delete(&mut w, site, owner, 90).unwrap();
        assert_eq!(delete(&mut w, site, owner, 90), Err(AuthzErr::AlreadyDeleted));
        advance(&mut w, DAY);
        undelete(&mut w, site, owner).unwrap();
        // Day 89.
        delete(&mut w, site, owner, 90).unwrap();
        advance(&mut w, 89 * DAY);
        assert_eq!(undelete(&mut w, org_admin, owner), Err(AuthzErr::Forbidden), "only a site admin undeletes");
        undelete(&mut w, site, owner).unwrap();
        let f: AuthzFold = w.authz(owner).fresh_leader();
        assert!(f.tombstone().is_none(), "undeleted on day 89");
        // Day 91.
        delete(&mut w, site, owner, 90).unwrap();
        advance(&mut w, 91 * DAY);
        let retain_until = w.authz(owner).fresh_leader().tombstone().unwrap().retain_until;
        assert_eq!(undelete(&mut w, site, owner), Err(AuthzErr::RetentionEnded { retain_until }), "day 91");
        let evs = events(&mut w, owner);
        let named = |ev: &AuthzEvent| match ev {
            AuthzEvent::Deleted { actor, reason, .. } | AuthzEvent::Undeleted { actor, reason, .. } => {
                assert!(!reason.is_empty());
                Some(*actor)
            }
            _ => None,
        };
        let admins: Vec<AccountId> = evs.iter().filter_map(named).collect();
        assert_eq!(admins, vec![site; 5], "three deletes and two undeletes, each naming the site admin");
    }
}

/// A deleted org takes no command from its own admins and resolves no repository until a site admin undeletes it;
/// then both come back as they were.
#[test]
fn a_deleted_account_hides_its_repositories_and_refuses_its_own_admins() {
    let Install { mut w, site, org, org_admin, .. } = install();
    let name = RepoName::parse("kept").unwrap();
    let create = AuthzOp::CreateRepo { name: name.clone() };
    let AuthzOut::Repo { repo, .. } = w.authz_cmd(org, AuthzCmd { cred: as_user(org_admin), op: create }).unwrap().out
    else {
        panic!("a repository")
    };
    delete(&mut w, site, org, 90).unwrap();
    let f: AuthzFold = w.authz(org).fresh_leader();
    assert_eq!(f.resolve(&name.key()), None, "hidden while deleted");
    let member = AuthzOp::SetMember { user: UserId(acct(0, 12, 5)), role: Some(OrgRole::Member) };
    assert_eq!(
        refused(w.authz_cmd(org, AuthzCmd { cred: as_user(org_admin), op: member.clone() })),
        AuthzErr::Forbidden
    );
    undelete(&mut w, site, org).unwrap();
    let f: AuthzFold = w.authz(org).fresh_leader();
    assert_eq!(f.resolve(&name.key()), Some((repo, true)), "back with its repository");
    w.authz_cmd(org, AuthzCmd { cred: as_user(org_admin), op: member }).unwrap();
}

/// BF-85's repository half on the owner's chain: the owner's admin deletes a repository; a site admin undeletes it on
/// day 89, its name `Live` again at a new epoch, with `Undeleted { repo }` naming the admin; the owner's admin cannot
/// undelete, and a second delete's undelete on day 91 is refused.
#[test]
fn a_site_admin_undeletes_a_repository_before_its_retain_until() {
    let Install { mut w, site, org, org_admin, .. } = install();
    let name = RepoName::parse("gone").unwrap();
    let create = AuthzOp::CreateRepo { name: name.clone() };
    let AuthzOut::Repo { repo, epoch } =
        w.authz_cmd(org, AuthzCmd { cred: as_user(org_admin), op: create }).unwrap().out
    else {
        panic!("a repository")
    };
    let del = |w: &mut World| {
        let retain_until = Timestamp(w.authz(org).now.0 + RETAIN_DELETED_MS);
        let op = AuthzOp::DeleteRepo { key: name.key(), retain_until };
        w.authz_cmd(org, AuthzCmd { cred: as_user(org_admin), op }).unwrap();
    };
    let undel = |who| AuthzCmd {
        cred: as_user(who),
        op: AuthzOp::UndeleteRepo { key: name.key(), repo, reason: "deleted by mistake".into() },
    };
    assert_eq!(refused(w.authz_cmd(org, undel(site))), AuthzErr::NotDeleted, "not deleted yet");
    del(&mut w);
    advance(&mut w, 89 * DAY);
    assert_eq!(refused(w.authz_cmd(org, undel(org_admin))), AuthzErr::Forbidden, "the owner's admin");
    let out = w.authz_cmd(org, undel(site)).unwrap().out;
    let AuthzOut::Repo { repo: back, epoch: again } = out else { panic!("{out:?}") };
    assert_eq!(back, repo);
    assert!(again > epoch, "a new epoch, so a stale token for the old name never matches");
    let f: AuthzFold = w.authz(org).fresh_leader();
    assert_eq!(f.resolve(&name.key()), Some((repo, true)));
    assert!(
        events(&mut w, org)
            .iter()
            .any(|e| matches!(e, AuthzEvent::Undeleted { actor, repo: Some(r), .. } if *actor == site && *r == repo))
    );
    // The finisher owes the chain's own undelete, naming the admin.
    let owed = Owed::Undelete { owner: org, repo, admin: site, reason: "deleted by mistake".into() };
    w.names_cmd(
        ChainId::Names(name_shard(&NameKey::Repo(repo))),
        NamesCmd { cred: OPS, op: NamesOp::RepoOwner { repo, owner: org } },
    )
    .unwrap();
    let authz = AuditRead::Authz(f);
    let names = AuditRead::Names(w.names_fold(NameKey::Repo(repo)));
    let chain = AuditRead::Repo(audit::RepoRead {
        owner: org,
        enterprise: None,
        voters: Vec::new(),
        home: A,
        life: RepoLife::Deleted,
        actions_held: false,
    });
    let read = |c: ChainId| match c {
        ChainId::Authz(_) => Some(&authz),
        ChainId::Names(_) => Some(&names),
        ChainId::Repo(_) => Some(&chain),
        _ => None,
    };
    let step = audit::plan(&owed, w.authz(org).now, read).unwrap();
    assert_eq!(step, Some(Step::Repo(repo, RepoStep::Undelete { admin: site, reason: "deleted by mistake".into() })));
    // Day 91 after a second delete.
    del(&mut w);
    advance(&mut w, 91 * DAY);
    assert!(matches!(refused(w.authz_cmd(org, undel(site))), AuthzErr::RetentionEnded { .. }));
}

/// The finisher suspends a deleted account's `Account` row and puts back the value it had once it is undeleted.
#[test]
fn the_finisher_suspends_a_deleted_account_and_restores_it() {
    let Install { mut w, site, user, .. } = install();
    let suspended = |w: &mut World| {
        let f: NamesFold = w.names(ChainId::Names(account_shard(user))).fresh_leader();
        f.account(user).unwrap().suspended
    };
    let run = |w: &mut World, owed: Owed| {
        let authz = AuditRead::Authz(w.authz(user).fresh_leader());
        let home = AuditRead::Names(w.names(ChainId::Names(account_shard(user))).fresh_leader());
        let read = |c: ChainId| match c {
            ChainId::Authz(_) => Some(&authz),
            ChainId::Names(_) => Some(&home),
            _ => None,
        };
        audit::plan(&owed, Timestamp(0), read).unwrap()
    };
    delete(&mut w, site, user, 90).unwrap();
    let on = Owed::Account { account: user, suspended: true, deleted: true };
    let step = run(&mut w, on.clone()).expect("the row is owed");
    w.step(step);
    assert!(suspended(&mut w));
    assert_eq!(run(&mut w, on.clone()), None, "done once");
    undelete(&mut w, site, user).unwrap();
    assert_eq!(run(&mut w, on), None, "a stale delete no longer owes a suspension");
    let off = Owed::Account { account: user, suspended: false, deleted: false };
    let step = run(&mut w, off).expect("the row is owed back");
    w.step(step);
    assert!(!suspended(&mut w));
}

/// F237, both directions: while a user is deleted its own token is no caller on reads either, and its login shows no
/// profile; its undelete brings both back. The edge commits `put_account` in band after the delete and the undelete
/// (`workers/edge/src/admin.rs`, `put_suspended`), and `authenticate` reads the row with the token (`account_acts`),
/// as `GET /users/{login}` reads the fold (`account_shown`). A suspension the user had before its delete stays.
#[test]
fn a_deleted_users_token_and_profile_go_and_come_back_with_it() {
    use graftyard_identity::edge::{account_acts, account_shown};
    use graftyard_identity::finish::put_account;
    let Install { mut w, site, user, .. } = install();
    let home = ChainId::Names(account_shard(user));
    let row = |w: &mut World| w.names(home).fresh_leader().account(user);
    let shown = |w: &mut World| account_shown(&w.authz(user).fresh_leader());
    assert!(account_acts(row(&mut w).as_ref()) && shown(&mut w), "a live user reads and shows");

    delete(&mut w, site, user, 90).unwrap();
    assert!(!shown(&mut w), "a deleted login resolves to nothing at once");
    let step = put_account(user, row(&mut w), true).expect("the delete suspends the row");
    w.step(step);
    assert!(!account_acts(row(&mut w).as_ref()), "a deleted user's token reads nothing");
    assert_eq!(put_account(user, row(&mut w), true), None, "and once is enough");

    undelete(&mut w, site, user).unwrap();
    assert!(shown(&mut w), "the undelete shows the profile again");
    let step = put_account(user, row(&mut w), false).expect("the undelete restores the row");
    w.step(step);
    assert!(account_acts(row(&mut w).as_ref()), "its token reads again");

    // A user an operator had suspended before the delete is suspended again after its undelete: the tombstone kept it.
    let op = NamesOp::PutAccount { id: user, suspended: true, sessions_not_before: Timestamp(0) };
    w.names_cmd(home, NamesCmd { cred: OPS, op }).unwrap();
    let retain_until = Timestamp(w.authz(user).now.0 + 90 * DAY);
    let op = AuthzOp::DeleteAccount { retain_until, suspended: true, reason: "INC-78".into() };
    w.authz_cmd(user, AuthzCmd { cred: as_user(site), op }).unwrap();
    let kept = AuthzRead::tombstone(&w.authz(user).fresh_leader()).map(|t| t.suspended);
    undelete(&mut w, site, user).unwrap();
    assert_eq!(kept, Some(true));
    assert_eq!(put_account(user, row(&mut w), kept.unwrap()), None, "still suspended: nothing to restore");
    assert!(!account_acts(row(&mut w).as_ref()));
}

/// AGENTS.md, Conventions: the rules 0x12.18 adds to a follower's `check` run on committed history. Every entry each
/// group committed, a history with every earlier kind of org command and the deletes and undeletes above, passes a
/// fresh follower's `verify` in order. The refusals bind only `Deleted` and `Undeleted` (tags 11 and 12, which no entry
/// before 0x12.18 holds) and a tombstoned account's commands in `decide`, so no committed entry can break them and they
/// need no activation point.
#[test]
fn committed_history_verifies_on_a_fresh_follower() {
    let Install { mut w, site, org, org_admin, .. } = install();
    for n in ["a", "b"] {
        let op = AuthzOp::CreateRepo { name: RepoName::parse(n).unwrap() };
        w.authz_cmd(org, AuthzCmd { cred: as_user(org_admin), op }).unwrap();
    }
    let retain_until = Timestamp(w.authz(org).now.0 + RETAIN_DELETED_MS);
    let op = AuthzOp::DeleteRepo { key: RepoName::parse("a").unwrap().key(), retain_until };
    w.authz_cmd(org, AuthzCmd { cred: as_user(org_admin), op }).unwrap();
    let AuthzOut::Repo { repo, .. } = w
        .authz_cmd(
            org,
            AuthzCmd { cred: as_user(org_admin), op: AuthzOp::CreateRepo { name: RepoName::parse("c").unwrap() } },
        )
        .unwrap()
        .out
    else {
        panic!()
    };
    let op = AuthzOp::DeleteRepo { key: RepoName::parse("c").unwrap().key(), retain_until };
    w.authz_cmd(org, AuthzCmd { cred: as_user(org_admin), op }).unwrap();
    let op = AuthzOp::UndeleteRepo { key: RepoName::parse("c").unwrap().key(), repo, reason: "r".into() };
    w.authz_cmd(org, AuthzCmd { cred: as_user(site), op }).unwrap();
    delete(&mut w, site, org, 90).unwrap();
    undelete(&mut w, site, org).unwrap();
    delete(&mut w, site, org, 30).unwrap();
    let mut checked = 0;
    for owner in [install_account(), org] {
        checked += replay(&mut w, owner);
        // And the fold a fresh follower reaches is the leader's.
        let leader: AuthzFold = w.authz(owner).fresh_leader();
        assert_eq!(leader.tombstone().is_some(), owner == org);
        assert_eq!(leader.name(&RepoName::parse("a").unwrap().key()).is_some(), owner == org);
    }
    assert!(checked > 10);
    let f: AuthzFold = w.authz(org).fresh_leader();
    assert!(matches!(f.name(&RepoName::parse("c").unwrap().key()), Some(RepoEntry::Live { .. })));
}

/// Every entry of `owner`'s log verified on a fresh follower, as committed history replays through the current
/// `decide` and `check`: the number verified.
fn replay(w: &mut World, owner: AccountId) -> usize {
    let g = w.authz(owner);
    let m = g.m(g.leader().unwrap());
    let reads = g.reads.clone();
    let mut fold = graftyard_raft::GroupFold::new(AuthzFold::new(owner));
    assert_eq!(m.log_base().index.0, 0, "the whole log is in memory");
    for (i, e) in m.log().iter().enumerate() {
        let view = graftyard_raft::FoldView {
            fold: &fold.fold,
            id_block: fold.id_block(),
            unapplied: &[],
            index: e.index,
            prev: if i == 0 { graftyard_raft::PREV_ZERO } else { m.digests()[i - 1] },
            boot: m.digests()[0],
            reads: &reads,
            release: g.config(common::B).release,
        };
        graftyard_raft::verify(e, &view).unwrap_or_else(|r| panic!("{owner:?} entry {:?}: {r:?}", e.index));
        fold.apply(e);
    }
    let n = m.log().len();
    let leader: AuthzFold = w.authz(owner).fresh_leader();
    assert_eq!(fold.fold, leader, "the replayed fold is the leader's");
    n
}

/// F391 (Authz 0x12.30, DECISIONS "`free-deleted-names`"): a deleted repository's name is free to a create, fork,
/// rename or transfer sent as `FreeingDeleted`, as GHES frees it at delete; the bare ops, as committed before 0x12.30,
/// still refuse it `Taken`. The tombstone moves to a by-id row, so the delete finisher and the purge still find its
/// `retain_until`. An undelete is refused `NameTaken` while the name is held, and restores once it is free. The whole
/// log, old-rule refusals around it, then verifies on a fresh follower.
#[test]
fn a_deleted_repositorys_name_is_free_to_a_freeing_create_and_its_undelete_waits_for_the_name() {
    let Install { mut w, site, org, org_admin, .. } = install();
    let x = RepoName::parse("x").unwrap();
    let cmd = |op| AuthzCmd { cred: as_user(org_admin), op };
    let repo_of = |o: AuthzOut| match o {
        AuthzOut::Repo { repo, .. } => repo,
        o => panic!("{o:?}"),
    };
    let first = repo_of(w.authz_cmd(org, cmd(AuthzOp::CreateRepo { name: x.clone() })).unwrap().out);
    let other =
        repo_of(w.authz_cmd(org, cmd(AuthzOp::CreateRepo { name: RepoName::parse("other").unwrap() })).unwrap().out);
    let retain_until = Timestamp(w.authz(org).now.0 + RETAIN_DELETED_MS);
    w.authz_cmd(org, cmd(AuthzOp::DeleteRepo { key: x.key(), retain_until })).unwrap();
    // The bare ops keep 0x12.11's refusal, so a committed `Taken` replays unchanged.
    assert_eq!(refused(w.authz_cmd(org, cmd(AuthzOp::CreateRepo { name: x.clone() }))), AuthzErr::Taken);
    let rename = AuthzOp::RenameRepo { from: RepoName::parse("other").unwrap().key(), to: x.clone() };
    assert_eq!(refused(w.authz_cmd(org, cmd(rename.clone()))), AuthzErr::Taken);
    // Only a create, fork, rename or transfer reservation may be wrapped.
    let bad = AuthzOp::FreeingDeleted(Box::new(AuthzOp::DeleteRepo { key: x.key(), retain_until }));
    assert_eq!(refused(w.authz_cmd(org, cmd(bad))), AuthzErr::BadRecord);

    let free = |op| AuthzOp::FreeingDeleted(Box::new(op));
    let acked = w.authz_cmd(org, cmd(free(AuthzOp::CreateRepo { name: x.clone() }))).unwrap();
    let second = repo_of(acked.out);
    assert_ne!(second, first);
    let f: AuthzFold = w.authz(org).fresh_leader();
    assert_eq!(f.resolve(&x.key()), Some((second, true)), "the new repository holds the name");
    assert_eq!(f.deleted(first), Some(retain_until), "the delete finisher and the purge still read its deadline");
    assert_eq!(f.deleted_rows().newest_under(&x.key()), Some(first));
    assert!(
        events(&mut w, org)
            .iter()
            .any(|e| matches!(e, AuthzEvent::DeletedRepo { repo, row: Some(r) } if *repo == first && r.key == x.key())),
        "the tombstone moved to the by-id row in the create's entry"
    );
    // A second freeing create of the same live name is still `Taken`: only `Deleted` is freed.
    assert_eq!(refused(w.authz_cmd(org, cmd(free(AuthzOp::CreateRepo { name: x.clone() })))), AuthzErr::Taken);

    // GHES restores a deleted repository only under a free name.
    let undel = AuthzCmd {
        cred: as_user(site),
        op: AuthzOp::UndeleteRepo { key: x.key(), repo: first, reason: "deleted by mistake".into() },
    };
    assert_eq!(refused(w.authz_cmd(org, undel.clone())), AuthzErr::NameTaken);
    // The new one renames away; `x` is its `Alias`, which an undelete may overwrite.
    let away = AuthzOp::RenameRepo { from: x.key(), to: RepoName::parse("y").unwrap() };
    w.authz_cmd(org, cmd(away)).unwrap();
    let AuthzOut::Repo { repo: back, .. } = w.authz_cmd(org, undel).unwrap().out else { panic!() };
    assert_eq!(back, first);
    let f: AuthzFold = w.authz(org).fresh_leader();
    assert_eq!(f.resolve(&x.key()), Some((first, true)));
    assert_eq!(f.deleted(first), None);
    assert!(f.deleted_rows().repos.is_empty(), "the by-id row dropped with the restore");
    // A rename into a deleted name, as `FreeingDeleted`.
    w.authz_cmd(org, cmd(AuthzOp::DeleteRepo { key: RepoName::parse("y").unwrap().key(), retain_until })).unwrap();
    let into = AuthzOp::RenameRepo { from: RepoName::parse("other").unwrap().key(), to: RepoName::parse("y").unwrap() };
    assert_eq!(refused(w.authz_cmd(org, cmd(into.clone()))), AuthzErr::Taken);
    w.authz_cmd(org, cmd(free(into))).unwrap();
    let f: AuthzFold = w.authz(org).fresh_leader();
    assert_eq!(f.resolve(&RepoName::parse("y").unwrap().key()), Some((other, true)));
    assert_eq!(f.deleted(second), Some(retain_until));
    assert!(replay(&mut w, org) > 10);
}

/// F62 group 4 (Authz 0x12.31, DECISIONS "`oauth-app-page`"): the OAuth Apps page's `PutOAuthAppPage` writes the
/// record and its page facts in one entry: `created` stays and `updated` moves on an edit, each new secret keeps its
/// last eight and creation time, a secret dropped from the record leaves the page, and the delete drops the page. A
/// second app's name in another case is `Taken`, a member who is not an admin is `Forbidden`, two new secrets at once
/// are `BadRecord`, and a secret `PutOAuthApp` stored before the format stays listed without a page row. The whole log
/// then verifies on a fresh follower.
#[test]
fn an_oauth_apps_page_facts_follow_its_record_and_the_chain_replays() {
    use graftyard_identity::{ClientId, NamesErr, OAuthAppRecord, SecretHash, Url};
    let Install { mut w, org, org_admin, user, .. } = install();
    let client = ClientId::parse("0a1b2c3d4e5f60718293").unwrap();
    let other = ClientId::parse("0a1b2c3d4e5f60718294").unwrap();
    let route = |w: &mut World, c: ClientId, by: AccountId| {
        let op = NamesOp::RegisterClient { client: c, owner: org, app: None };
        w.names_cmd(ChainId::Names(name_shard(&NameKey::Client(c))), NamesCmd { cred: as_user(by), op })
    };
    assert_eq!(refused(route(&mut w, client, user)), NamesErr::Forbidden, "only an admin of the owner registers");
    route(&mut w, client, org_admin).unwrap();
    route(&mut w, other, org_admin).unwrap();
    let rec = |c: ClientId, name: &str, secrets: &[u8]| OAuthAppRecord {
        client: c,
        name: name.into(),
        callbacks: smallvec::smallvec![Url("https://ci.example/cb".into())],
        client_secrets: secrets.iter().map(|n| SecretHash([*n; 32])).collect(),
        device_flow: false,
    };
    let page = |r: OAuthAppRecord, last: Option<&str>| AuthzOp::PutOAuthAppPage {
        record: r,
        description: "Builds".into(),
        homepage: "https://ci.example".into(),
        last_eight: last.map(Into::into),
    };
    let cmd = |by: AccountId, op| AuthzCmd { cred: as_user(by), op };
    assert_eq!(refused(w.authz_cmd(org, cmd(user, page(rec(client, "CI", &[]), None)))), AuthzErr::Forbidden);
    w.authz_cmd(org, cmd(org_admin, page(rec(client, "CI", &[]), None))).unwrap();
    let pages = |w: &mut World| {
        let f: AuthzFold = w.authz(org).fresh_leader();
        f.oauth_pages().apps.clone()
    };
    let created = pages(&mut w)[&client].created;
    assert_eq!(
        refused(w.authz_cmd(org, cmd(org_admin, page(rec(other, " ci ", &[]), None)))),
        AuthzErr::Taken,
        "a name differing only in case and spaces"
    );
    assert_eq!(
        refused(w.authz_cmd(org, cmd(org_admin, page(rec(client, "CI", &[1, 2]), Some("abcd1234"))))),
        AuthzErr::BadRecord,
        "two new secrets at once"
    );
    w.authz(org).advance(5_000);
    w.authz_cmd(org, cmd(org_admin, page(rec(client, "CI", &[1]), Some("abcd1234")))).unwrap();
    let first = pages(&mut w)[&client].secrets[&SecretHash([1; 32])].created;
    assert!(first > created);
    w.authz(org).advance(5_000);
    w.authz_cmd(org, cmd(org_admin, page(rec(client, "CI", &[1, 2]), Some("ffff0000")))).unwrap();
    let f: AuthzFold = w.authz(org).fresh_leader();
    let p = &f.oauth_pages().apps[&client];
    assert_eq!((p.created, &*p.description, &*p.homepage), (created, "Builds", "https://ci.example"));
    assert!(p.updated > first, "an edit moves updated");
    assert_eq!(p.secrets[&SecretHash([1; 32])].created, first, "the first secret keeps its time");
    assert_eq!(&*p.secrets[&SecretHash([2; 32])].last_eight, "ffff0000");
    // Dropping a secret drops its page row.
    w.authz_cmd(org, cmd(org_admin, page(rec(client, "CI", &[2]), None))).unwrap();
    let f: AuthzFold = w.authz(org).fresh_leader();
    assert_eq!(f.oauth_pages().apps[&client].secrets.keys().copied().collect::<Vec<_>>(), [SecretHash([2; 32])]);
    // A secret stored by `PutOAuthApp`, as before 0x12.31, is kept with no page row; a later page write keeps it.
    w.authz_cmd(org, cmd(org_admin, AuthzOp::PutOAuthApp { record: rec(other, "Deploy", &[7]) })).unwrap();
    w.authz_cmd(org, cmd(org_admin, page(rec(other, "Deploy", &[7]), None))).unwrap();
    let f: AuthzFold = w.authz(org).fresh_leader();
    assert_eq!(f.oauth_app(&other).unwrap().client_secrets.len(), 1);
    assert!(f.oauth_pages().apps[&other].secrets.is_empty());
    w.authz_cmd(org, cmd(org_admin, AuthzOp::DeleteOAuthApp { client })).unwrap();
    let f: AuthzFold = w.authz(org).fresh_leader();
    assert!(f.oauth_app(&client).is_none() && !f.oauth_pages().apps.contains_key(&client), "the delete drops both");
    assert!(replay(&mut w, org) > 8);
}

/// F62 group 5 (Authz 0x12.32, DECISIONS "`own-account`"): a user deletes its own account with the site admin's
/// tombstone, naming itself, and a site admin undeletes it as any other. Another account's credential, an org's own
/// admin on the org, a site admin on its own account, a second delete, and a retention past 90 days are refused; the
/// whole log then verifies on a fresh follower.
#[test]
fn a_user_deletes_its_own_account_with_the_site_admins_tombstone_and_the_chain_replays() {
    let Install { mut w, site, org, org_admin, user } = install();
    let own = |by: AccountId, days: u64, w: &mut World| AuthzCmd {
        cred: as_user(by),
        op: AuthzOp::DeleteOwnAccount { retain_until: Timestamp(w.authz(user).now.0 + days * DAY), suspended: false },
    };
    let c = own(org_admin, 90, &mut w);
    assert_eq!(refused(w.authz_cmd(user, c)), AuthzErr::Forbidden, "another account");
    let op = AuthzOp::DeleteOwnAccount { retain_until: Timestamp(w.authz(org).now.0 + DAY), suspended: false };
    assert_eq!(refused(w.authz_cmd(org, AuthzCmd { cred: as_user(org_admin), op })), AuthzErr::Forbidden, "an org");
    let c = own(user, 91, &mut w);
    assert_eq!(refused(w.authz_cmd(user, c)), AuthzErr::BadRecord, "past RETAIN_DELETED_MS");
    // A site admin deletes no account of its own here: the install would lose an admin with no one to undelete it.
    open(&mut w, site, AccountKind::User, site);
    let op = AuthzOp::DeleteOwnAccount { retain_until: Timestamp(w.authz(site).now.0 + DAY), suspended: false };
    assert_eq!(refused(w.authz_cmd(site, AuthzCmd { cred: as_user(site), op })), AuthzErr::Forbidden, "a site admin");
    let c = own(user, 90, &mut w);
    w.authz_cmd(user, c).unwrap();
    let f: AuthzFold = w.authz(user).fresh_leader();
    let t = f.tombstone().expect("the tombstone").clone();
    assert_eq!((t.actor, t.suspended), (user, false), "the user is the actor");
    assert!(events(&mut w, user).iter().any(|e| matches!(e, AuthzEvent::Deleted { actor, .. } if *actor == user)));
    let c = own(user, 90, &mut w);
    assert_eq!(refused(w.authz_cmd(user, c)), AuthzErr::AlreadyDeleted);
    // The site admin's undelete takes it back, as for its own delete.
    undelete(&mut w, site, user).unwrap();
    assert!(w.authz(user).fresh_leader().tombstone().is_none());
    assert!(replay(&mut w, user) > 3);
}

fn audit(w: &mut World, who: AccountId, admin: AccountId, on: AccountId, action: &str) -> Result<(), IdentityErr> {
    let op =
        IdentityOp::AdminAudit { admin, admin_login: "root".into(), action: action.into(), reason: "INC-77".into() };
    match w.identity_cmd(on, IdentityCmd { cred: as_user(who), op }) {
        Ok(_) => Ok(()),
        r => Err(refused(r)),
    }
}

/// M7-WP13's `AdminAudit` (format 0x14.9, DECISIONS "`admin-audit`"): a site admin's line lands on another account's
/// audit log under the admin's own credential and names the admin; an org's own admin, a plain member of the install's
/// org, a credential that is not the named admin's, and an empty action are refused. Every entry of the chain then verifies on a fresh follower, the
/// refusals included in the replay as nothing: they never committed, and no entry before 0x14.9 holds the op.
#[test]
fn a_site_admin_audits_another_account_and_the_chain_replays() {
    let Install { mut w, site, org_admin, user, .. } = install();
    let c = AccountCapture { login: Login::parse("u1").unwrap(), kind: AccountKind::User, created: Timestamp(1) };
    w.identity_cmd(user, IdentityCmd { cred: OPS, op: IdentityOp::Create(c) }).unwrap();
    audit(&mut w, site, site, user, "suspend").unwrap();
    assert_eq!(audit(&mut w, org_admin, org_admin, user, "suspend"), Err(IdentityErr::Forbidden));
    // A plain member of the install's own org is no site admin either.
    let op = AuthzOp::SetMember { user: UserId(org_admin), role: Some(OrgRole::Member) };
    w.authz_cmd(install_account(), AuthzCmd { cred: OPS, op }).unwrap();
    assert_eq!(audit(&mut w, org_admin, org_admin, user, "suspend"), Err(IdentityErr::Forbidden), "a member");
    assert_eq!(audit(&mut w, org_admin, site, user, "suspend"), Err(IdentityErr::Forbidden), "not the admin's cred");
    assert_eq!(audit(&mut w, site, site, user, ""), Err(IdentityErr::Forbidden));
    audit(&mut w, site, site, user, "unsuspend").unwrap();
    let f: IdentityFold = w.identity(user).fresh_leader();
    let lines: Vec<&str> = f.audit.iter().map(|a| &*a.action).collect();
    let id = site.0.0;
    assert_eq!(lines, [format!("suspend by root ({id}): INC-77"), format!("unsuspend by root ({id}): INC-77")]);
    let g = w.identity(user);
    let m = g.m(g.leader().unwrap());
    let reads = g.reads.clone();
    let mut fold = graftyard_raft::GroupFold::new(IdentityFold::new(user));
    assert_eq!(m.log_base().index.0, 0, "the whole log is in memory");
    for (i, e) in m.log().iter().enumerate() {
        let view = graftyard_raft::FoldView {
            fold: &fold.fold,
            id_block: fold.id_block(),
            unapplied: &[],
            index: e.index,
            prev: if i == 0 { graftyard_raft::PREV_ZERO } else { m.digests()[i - 1] },
            boot: m.digests()[0],
            reads: &reads,
            release: g.config(common::B).release,
        };
        graftyard_raft::verify(e, &view).unwrap_or_else(|r| panic!("entry {:?}: {r:?}", e.index));
        fold.apply(e);
    }
    assert_eq!(fold.fold.audit, f.audit);
}
