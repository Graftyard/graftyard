//! F406, the account purge (Authz 0x12.36, Identity 0x14.17, Names 0x10.8, Tokens 0x11.9; `crate::purge`), on real
//! `graftyard_raft::Member`s. Today's deletes and undeletes replay through the new rules; a site admin's early delete
//! and the operator's purge commit in the same minute; the scrubs take only the purged account's rows; and every chain
//! verifies entry by entry on a fresh follower.

mod common;

use common::world::{FreshLeader, OPS, World};
use common::{Group, acct, login};
use graftyard_identity::purge::{self, OWN_DELETE_KEEP_MS};
use graftyard_identity::{
    AccountCapture, AccountKind, AuthzCmd, AuthzErr, AuthzEvent, AuthzFold, AuthzOp, AuthzOut, AuthzRead,
    CredentialEvent, CredentialRef, Fingerprint, IdBlock, IdentityCmd, IdentityErr, IdentityEvent, IdentityFold,
    IdentityOp, LoginKey, LoginRow, NameKey, NamesCmd, NamesErr, NamesFold, NamesOp, NamesRead, OpaqueToken, OrgRole,
    RepoEntry, RepoName, RepoPermission, TeamId, TokenFields, TokenKind, TokensCmd, TokensErr, TokensFold, TokensOp,
    TokensRead, UserId, account_shard, draw_secret_on, fingerprint_shard, install_account, lifeboat_shard, name_shard,
    shard_of_hash,
};
use graftyard_raft::{Command, CommitError, Fold, Scratch, TierSet};
use graftyard_types::{AccountId, ChainId, CredentialShard, Digest, RepoId, Timestamp, TokenShard};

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

/// A site admin of the install, an org with its admin, and a user.
fn install() -> (World, AccountId, AccountId, AccountId, AccountId) {
    let mut w = World::default();
    let (site, org, org_admin, user) = (acct(0, 2, 1), acct(0, 19, 1), acct(0, 12, 1), acct(0, 12, 2));
    open(&mut w, install_account(), AccountKind::Org, site);
    open(&mut w, org, AccountKind::Org, org_admin);
    open(&mut w, user, AccountKind::User, user);
    (w, site, org, org_admin, user)
}

fn authz(w: &mut World, owner: AccountId, cred: CredentialShard, op: AuthzOp) -> Result<AuthzOut, AuthzErr> {
    w.authz_cmd(owner, AuthzCmd { cred, op }).map(|a| a.out).map_err(|e| match e {
        CommitError::Refused { err, .. } => err,
        other => panic!("{other:?}"),
    })
}

fn expedite(w: &mut World, who: AccountId, owner: AccountId) -> Result<AuthzOut, AuthzErr> {
    authz(w, owner, as_user(who), AuthzOp::ExpediteDelete { reason: "erasure request, INC-91".into() })
}

/// How many events the group committed: a command that decides to no events still commits an empty entry.
fn commit_len<C: Command>(g: &Group<C>) -> usize {
    g.committed_events(g.leader().unwrap()).len()
}

/// Each test group keeps its own clock; the `Identity` chain's is moved up to the `Authz` chain's, as members' clocks
/// agree, so its `Purge` reads a tombstone due at the time the `Authz` entry that expedited it wrote.
fn catch_up(w: &mut World, user: AccountId) {
    let t = w.authz(user).now.0;
    let g = w.identity(user);
    if g.now.0 < t {
        g.advance(t - g.now.0);
        g.deliver_all();
        if g.leader().is_none() {
            g.elect(common::A);
        }
    }
}

/// Every entry of the group's log verified on a fresh follower from `start`, in order, reaching the leader's fold:
/// committed history through today's `check`. The number verified.
fn replay<C: Command>(g: &mut Group<C>, start: C::Fold) -> usize
where
    C::Fold: PartialEq + std::fmt::Debug,
{
    let m = g.m(g.leader().unwrap());
    let reads = g.reads.clone();
    let mut fold = graftyard_raft::GroupFold::new(start);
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
        graftyard_raft::verify(e, &view).unwrap_or_else(|r| panic!("{:?} entry {:?}: {r:?}", g.chain, e.index));
        fold.apply(e);
    }
    let n = m.log().len();
    let leader = g.fresh_leader();
    assert_eq!(fold.fold, leader, "the replayed fold is the leader's");
    n
}

fn replay_authz(w: &mut World, owner: AccountId) -> usize {
    replay(w.authz(owner), AuthzFold::new(owner))
}

/// AGENTS.md, Conventions: the refusals 0x12.36 adds run on committed history. Today's ops (create, members, a site
/// admin's delete and a user's own, undeletes) verify unchanged on a fresh follower; then a user's own delete, a site
/// admin's early delete and the purge in the same minute, and the refusals around them, verify too.
#[test]
fn todays_history_then_an_early_purge_verify_on_a_fresh_follower() {
    let (mut w, site, org, org_admin, user) = install();
    // Today's history.
    for n in ["a", "b"] {
        authz(&mut w, org, as_user(org_admin), AuthzOp::CreateRepo { name: RepoName::parse(n).unwrap() }).unwrap();
    }
    authz(&mut w, org, as_user(org_admin), AuthzOp::SetMember { user: UserId(user), role: Some(OrgRole::Member) })
        .unwrap();
    let at = w.authz(org).now;
    let del = AuthzOp::DeleteAccount { retain_until: Timestamp(at.0 + 90 * DAY), suspended: false, reason: "x".into() };
    authz(&mut w, org, as_user(site), del).unwrap();
    authz(&mut w, org, as_user(site), AuthzOp::UndeleteAccount { reason: "appeal".into() }).unwrap();
    let own = |w: &mut World| AuthzOp::DeleteOwnAccount {
        retain_until: Timestamp(w.authz(user).now.0 + OWN_DELETE_KEEP_MS),
        suspended: false,
    };
    let op = own(&mut w);
    authz(&mut w, user, as_user(user), op).unwrap();
    authz(&mut w, user, as_user(site), AuthzOp::UndeleteAccount { reason: "changed its mind".into() }).unwrap();
    assert!(replay_authz(&mut w, org) > 5);
    assert!(replay_authz(&mut w, user) > 3);

    // The new ops. An account not deleted is neither expedited nor purged.
    assert_eq!(expedite(&mut w, site, org), Err(AuthzErr::NotDeleted), "an undeleted org");
    assert_eq!(authz(&mut w, org, OPS, AuthzOp::Purge), Err(AuthzErr::Forbidden), "an undeleted org's purge");
    let op = own(&mut w);
    authz(&mut w, user, as_user(user), op).unwrap();
    let f: AuthzFold = w.authz(user).fresh_leader();
    assert!(!purge::due(&f, w.authz(user).now), "a fortnight to change its mind");
    assert_eq!(authz(&mut w, user, OPS, AuthzOp::Purge), Err(AuthzErr::Forbidden), "before retain_until");
    assert_eq!(expedite(&mut w, org_admin, user), Err(AuthzErr::Forbidden), "an org admin is no site admin");
    assert_eq!(expedite(&mut w, user, user), Err(AuthzErr::Forbidden), "the user itself");
    let empty = AuthzOp::ExpediteDelete { reason: " ".into() };
    assert_eq!(authz(&mut w, user, as_user(site), empty), Err(AuthzErr::BadRecord));
    assert_eq!(authz(&mut w, user, as_user(site), AuthzOp::Purge), Err(AuthzErr::Forbidden), "a site admin's purge");
    expedite(&mut w, site, user).unwrap();
    let f: AuthzFold = w.authz(user).fresh_leader();
    assert!(purge::due(&f, w.authz(user).now), "due at once");
    // A tombstone already due is no event.
    let n = commit_len(w.authz(user));
    expedite(&mut w, site, user).unwrap();
    assert_eq!(commit_len(w.authz(user)), n, "nothing committed for a due tombstone");
    // The purge, in the same minute.
    authz(&mut w, user, OPS, AuthzOp::Purge).unwrap();
    let f: AuthzFold = w.authz(user).fresh_leader();
    assert!(f.purged());
    assert!(purge::due(&f, w.authz(user).now), "a purged chain stays due for its retire");
    let n = commit_len(w.authz(user));
    authz(&mut w, user, OPS, AuthzOp::Purge).unwrap();
    assert_eq!(commit_len(w.authz(user)), n, "a second purge is no event");
    // Every other op is refused, the operator's and the site admin's alike; the cursors still move.
    for (cred, op) in [
        (OPS, AuthzOp::CreateRepo { name: RepoName::parse("c").unwrap() }),
        (as_user(site), AuthzOp::UndeleteAccount { reason: "too late".into() }),
        (as_user(site), AuthzOp::ExpediteDelete { reason: "again".into() }),
        (OPS, AuthzOp::ScrubMember { user: UserId(org_admin) }),
        (OPS, AuthzOp::SetMembership { org, role: Some(OrgRole::Member) }),
    ] {
        assert_eq!(authz(&mut w, user, cred, op.clone()), Err(AuthzErr::Forbidden), "{op:?} after Purged");
    }
    authz(&mut w, user, OPS, AuthzOp::AuditCursor { through: graftyard_raft::Index(2) }).unwrap();
    authz(&mut w, user, OPS, AuthzOp::MembersCursor { through: graftyard_raft::Index(2) }).unwrap();
    assert!(replay_authz(&mut w, user) > 8);
    assert!(replay_authz(&mut w, org) > 5);
}

/// A follower's own rules for the new events: none before 0x12.36, an early delete only of a tombstone and never
/// later than it, and one purge, only once the tombstone is due.
#[test]
fn a_follower_refuses_a_purge_out_of_turn() {
    let owner = acct(0, 12, 2);
    let mut f = AuthzFold::new(owner);
    f.apply(&AuthzEvent::Opened { kind: AccountKind::User, enterprise: None });
    let check = |f: &AuthzFold, at: u64, format: graftyard_raft::Format, ev: &AuthzEvent| {
        let mut s = f.scratch_at(Timestamp(at), TierSet::CORE);
        s.set_format(format);
        s.check(ev)
    };
    let v36 = graftyard_identity::AUTHZ_FORMAT_V36;
    let early = AuthzEvent::Expedited { retain_until: Timestamp(50), actor: acct(0, 2, 1), reason: "r".into() };
    let purged = AuthzEvent::Purged { account: owner };
    assert!(check(&f, 50, v36, &early).is_err(), "no tombstone to expedite");
    assert!(check(&f, 50, v36, &purged).is_err(), "no tombstone to purge");
    f.apply(&AuthzEvent::Deleted { retain_until: Timestamp(100), actor: owner, suspended: false, reason: "r".into() });
    assert!(check(&f, 50, graftyard_identity::AUTHZ_FORMAT_V35, &early).is_err(), "before 0x12.36");
    assert!(check(&f, 50, graftyard_identity::AUTHZ_FORMAT_V35, &purged).is_err(), "before 0x12.36");
    let late = AuthzEvent::Expedited { retain_until: Timestamp(150), actor: owner, reason: "r".into() };
    assert!(check(&f, 150, v36, &late).is_err(), "later than the tombstone");
    assert!(check(&f, 50, v36, &purged).is_err(), "before retain_until");
    assert!(check(&f, 50, v36, &early).is_ok());
    f.apply(&early);
    assert_eq!(f.tombstone().unwrap().retain_until, Timestamp(50));
    assert!(check(&f, 50, v36, &purged).is_ok());
    f.apply(&purged);
    assert!(check(&f, 60, v36, &purged).is_err(), "purged twice");
}

/// A fold never purged keeps 0x12.37's and 0x14.15's bytes: the purge marker is a trailing part written only once set.
#[test]
fn a_fold_never_purged_keeps_its_bytes() {
    let owner = acct(0, 12, 2);
    let mut f = AuthzFold::new(owner);
    f.apply(&AuthzEvent::Opened { kind: AccountKind::User, enterprise: None });
    f.apply(&AuthzEvent::Membership { org: acct(0, 19, 1), role: Some(OrgRole::Member) });
    let rows = f.member_rows();
    let old = postcard::to_allocvec(&(&rows.orgs, &rows.cursor)).unwrap();
    assert_eq!(postcard::to_allocvec(rows).unwrap(), old, "MemberRows as 0x12.37 wrote it");
    f.apply(&AuthzEvent::Deleted { retain_until: Timestamp(1), actor: owner, suspended: false, reason: "r".into() });
    let deleted = postcard::to_allocvec(&f).unwrap();
    f.apply(&AuthzEvent::Purged { account: owner });
    let bytes = postcard::to_allocvec(&f).unwrap();
    assert_ne!(bytes, deleted, "the marker is written once set");
    let back: AuthzFold = postcard::from_bytes(&bytes).unwrap();
    assert_eq!(back, f);
    assert!(back.purged());

    let mut i = IdentityFold::new(owner);
    i.apply(&IdentityEvent::Created(AccountCapture {
        login: login("u1"),
        kind: AccountKind::User,
        created: Timestamp(1),
    }));
    let rows = &i.factors().more.more.more;
    let old = postcard::to_allocvec(&(&rows.tokens,)).unwrap();
    assert_eq!(postcard::to_allocvec(rows).unwrap(), old, "TokenRows as 0x14.15 wrote it");
    let plain = postcard::to_allocvec(&i).unwrap();
    i.apply(&IdentityEvent::Purged { account: owner });
    let bytes = postcard::to_allocvec(&i).unwrap();
    assert_ne!(bytes, plain);
    let back: IdentityFold = postcard::from_bytes(&bytes).unwrap();
    assert!(back.purged());
    assert_eq!(back, i);

    // A `Names` shard's fork networks keep 0x10.4's bytes until an account on it is purged.
    let mut rows = graftyard_identity::ForkRows::default();
    rows.networks.insert(RepoId(graftyard_types::DbId(9)), graftyard_types::NetworkId(graftyard_types::DbId(8)));
    let old = postcard::to_allocvec(&(&rows.networks,)).unwrap();
    assert_eq!(postcard::to_allocvec(&rows).unwrap(), old, "ForkRows as 0x10.4 wrote it");
    rows.more.purged.insert(owner);
    let back: graftyard_identity::ForkRows = postcard::from_bytes(&postcard::to_allocvec(&rows).unwrap()).unwrap();
    assert_eq!(back, rows);
}

/// The org's `ScrubMember` removes the purged member, its grants and its team rows, and leaves every other member's;
/// only the operator sends it, and a repeat is no event.
#[test]
fn scrub_member_takes_a_purged_members_rows_from_an_org() {
    let (mut w, _site, org, org_admin, user) = install();
    let other = acct(0, 12, 3);
    account(&mut w, other);
    let admin = as_user(org_admin);
    for u in [user, other] {
        authz(&mut w, org, admin, AuthzOp::SetMember { user: UserId(u), role: Some(OrgRole::Member) }).unwrap();
    }
    let repo = |o| match o {
        AuthzOut::Repo { repo, .. } => repo,
        o => panic!("{o:?}"),
    };
    let r1 = repo(authz(&mut w, org, admin, AuthzOp::CreateRepo { name: RepoName::parse("r1").unwrap() }).unwrap());
    let r2 = repo(authz(&mut w, org, admin, AuthzOp::CreateRepo { name: RepoName::parse("r2").unwrap() }).unwrap());
    for (r, u) in [(r1, user), (r2, user), (r1, other)] {
        let op = AuthzOp::SetGrant { repo: r, user: UserId(u), permission: Some(RepoPermission::Write) };
        authz(&mut w, org, admin, op).unwrap();
    }
    let AuthzOut::Team(team) = authz(&mut w, org, admin, AuthzOp::CreateTeam { name: "core".into() }).unwrap() else {
        panic!("a team")
    };
    for u in [user, other] {
        authz(&mut w, org, admin, AuthzOp::SetTeamMember { team, user: UserId(u), on: true }).unwrap();
    }
    let scrub = AuthzOp::ScrubMember { user: UserId(user) };
    assert_eq!(authz(&mut w, org, admin, scrub.clone()), Err(AuthzErr::Forbidden), "an org admin");
    authz(&mut w, org, OPS, scrub.clone()).unwrap();
    let f: AuthzFold = w.authz(org).fresh_leader();
    let team_members = |f: &AuthzFold, t: TeamId| f.org().teams[&t].members.clone();
    assert_eq!(f.role(UserId(user)), None);
    assert_eq!((f.grant(r1, UserId(user)), f.grant(r2, UserId(user))), (None, None));
    assert!(!team_members(&f, team).contains(&UserId(user)));
    assert_eq!(f.role(UserId(other)), Some(OrgRole::Member), "another member stays");
    assert_eq!(f.grant(r1, UserId(other)), Some(RepoPermission::Write));
    assert!(team_members(&f, team).contains(&UserId(other)));
    let n = commit_len(w.authz(org));
    authz(&mut w, org, OPS, scrub).unwrap();
    assert_eq!(commit_len(w.authz(org)), n, "nothing left to scrub is no event");
    assert!(replay_authz(&mut w, org) > 10);
}

/// Identity 0x14.17: `Purge` waits for the account's `Authz` tombstone to be due, is the operator's only, commits
/// once, and leaves the chain refusing every other op. The chain verifies on a fresh follower.
#[test]
fn identity_purge_waits_for_the_tombstone_and_closes_the_chain() {
    let (mut w, site, _org, _org_admin, user) = install();
    let c = AccountCapture { login: login("u1"), kind: AccountKind::User, created: Timestamp(1) };
    w.identity_cmd(user, IdentityCmd { cred: OPS, op: IdentityOp::Create(c) }).unwrap();
    let ident = |w: &mut World, cred, op| match w.identity_cmd(user, IdentityCmd { cred, op }) {
        Ok(_) => Ok(()),
        r => Err(refused(r)),
    };
    assert_eq!(ident(&mut w, OPS, IdentityOp::Purge), Err(IdentityErr::Forbidden), "not deleted");
    let op = AuthzOp::DeleteOwnAccount {
        retain_until: Timestamp(w.authz(user).now.0 + OWN_DELETE_KEEP_MS),
        suspended: false,
    };
    authz(&mut w, user, as_user(user), op).unwrap();
    assert_eq!(ident(&mut w, OPS, IdentityOp::Purge), Err(IdentityErr::Forbidden), "the tombstone is not due");
    expedite(&mut w, site, user).unwrap();
    catch_up(&mut w, user);
    assert_eq!(ident(&mut w, as_user(user), IdentityOp::Purge), Err(IdentityErr::Forbidden), "the user itself");
    ident(&mut w, OPS, IdentityOp::Purge).unwrap();
    let f: IdentityFold = w.identity(user).fresh_leader();
    assert!(f.purged());
    let n = commit_len(w.identity(user));
    ident(&mut w, OPS, IdentityOp::Purge).unwrap();
    assert_eq!(commit_len(w.identity(user)), n, "a second purge is no event");
    let pw = IdentityOp::SetPassword { hash: graftyard_identity::email::Secret("$argon2id$x".into()) };
    assert_eq!(ident(&mut w, OPS, pw), Err(IdentityErr::Forbidden), "after Purged");
    assert!(replay(w.identity(user), IdentityFold::new(user)) >= 3);
    // A follower refuses a second `Purged` and one before 0x14.17.
    let mut s = f.scratch_at(Timestamp(1), TierSet::CORE);
    s.set_format(graftyard_identity::IDENTITY_FORMAT_V17);
    assert!(s.check(&IdentityEvent::Purged { account: user }).is_err(), "purged twice");
    let fresh = IdentityFold::new(user);
    let mut s = fresh.scratch_at(Timestamp(1), TierSet::CORE);
    s.set_format(graftyard_identity::IDENTITY_FORMAT_V16);
    assert!(s.check(&IdentityEvent::Purged { account: user }).is_err(), "before 0x14.17");
}

/// The first login of the form `<prefix><n>` on `shard`.
fn login_on(prefix: &str, shard: graftyard_types::NameShard) -> String {
    (0..100_000)
        .map(|n| format!("{prefix}{n}"))
        .find(|l| name_shard(&NameKey::Login(login(l).key())) == shard)
        .expect("a login on the shard")
}

/// Names 0x10.8: the scrub frees the purged account's login, as GHES frees a deleted user's username, and drops its
/// email claim and its account rows, while another account's login, email and rows on the same shards stay. Only the
/// operator sends it, keys of other shards are skipped, and a repeat is no event.
#[test]
fn scrub_account_frees_the_login_and_leaves_its_neighbours() {
    let mut w = World::default();
    let (gone, kept) = (
        acct(0, 2, 7),
        (0..20_000u16)
            .map(|i| acct(0, 3, i))
            .find(|b| account_shard(*b) == account_shard(acct(0, 2, 7)))
            .expect("a neighbour"),
    );
    let home = ChainId::Names(account_shard(gone));
    let ali = login("alice");
    let shard = name_shard(&NameKey::Login(ali.key()));
    let bob = login(&login_on("bob", shard));
    let lchain = ChainId::Names(shard);
    for (l, a) in [(&ali, gone), (&bob, kept)] {
        let op = NamesOp::ClaimLogin { login: l.clone(), kind: AccountKind::User, account: Some(a) };
        w.names_cmd(lchain, NamesCmd { cred: OPS, op }).unwrap();
        account(&mut w, a);
        let op = NamesOp::SetAccountLogin { account: a, login: l.clone() };
        w.names_cmd(home, NamesCmd { cred: OPS, op }).unwrap();
    }
    // Two addresses on one shard, one each.
    let d = |n: u8| Digest([n; 32]);
    let e1 = d(1);
    let e2 = (2..=255u8).map(d).find(|x| name_shard(&NameKey::Email(*x)) == name_shard(&NameKey::Email(e1)));
    let echain = ChainId::Names(name_shard(&NameKey::Email(e1)));
    w.names_cmd(echain, NamesCmd { cred: OPS, op: NamesOp::ClaimEmail { email: e1, account: gone } }).unwrap();
    if let Some(e2) = e2 {
        w.names_cmd(echain, NamesCmd { cred: OPS, op: NamesOp::ClaimEmail { email: e2, account: kept } }).unwrap();
    }

    let scrub = |logins: Vec<LoginKey>, emails: Vec<Digest>| NamesOp::ScrubAccount { account: gone, logins, emails };
    let all = || scrub(vec![ali.key(), bob.key()], [Some(e1), e2].into_iter().flatten().collect());
    let r = refused(w.names_cmd(lchain, NamesCmd { cred: as_user(gone), op: all() }));
    assert_eq!(r, NamesErr::Forbidden, "the account's own credential");
    for chain in [lchain, echain, home] {
        w.names_cmd(chain, NamesCmd { cred: OPS, op: all() }).unwrap();
    }
    let f: NamesFold = w.names(lchain).fresh_leader();
    assert_eq!(f.login(&ali.key()), None, "the login is free");
    assert_eq!(f.login(&bob.key()), Some(LoginRow::Claimed { account: kept, kind: AccountKind::User }));
    let f: NamesFold = w.names(echain).fresh_leader();
    assert_eq!(f.email(&e1), None);
    if let Some(e2) = e2 {
        assert_eq!(f.email(&e2), Some(kept));
    }
    let f: NamesFold = w.names(home).fresh_leader();
    assert_eq!((f.account(gone), f.account_login(gone)), (None, None));
    assert!(f.account(kept).is_some() && f.account_login(kept) == Some(&bob));
    // The ghost mark: on the account's home shard only, and only for the purged account.
    assert!(f.purged(gone) && !f.purged(kept), "home marks the purged account");
    for chain in [lchain, echain].into_iter().filter(|c| *c != home) {
        let f: NamesFold = w.names(chain).fresh_leader();
        assert!(!f.purged(gone), "{chain}: a shard with only a key of the account holds no mark");
    }
    // Re-sent, every shard decides to no events.
    for chain in [lchain, echain, home] {
        let n = commit_len(w.names(chain));
        w.names_cmd(chain, NamesCmd { cred: OPS, op: all() }).unwrap();
        assert_eq!(commit_len(w.names(chain)), n, "{chain}: a repeat is no event");
    }
    // Another account claims the freed login.
    let next = acct(0, 4, 1);
    let op = NamesOp::ClaimLogin { login: ali.clone(), kind: AccountKind::User, account: Some(next) };
    w.names_cmd(lchain, NamesCmd { cred: OPS, op }).unwrap();
    assert_eq!(
        w.names(lchain).fresh_leader().login(&ali.key()),
        Some(LoginRow::Claimed { account: next, kind: AccountKind::User })
    );
    // The new holder of the login is no ghost; the purged account still is.
    let f: NamesFold = w.names(home).fresh_leader();
    assert!(f.purged(gone) && !f.purged(next));
    for chain in [lchain, echain, home] {
        let shard = match chain {
            ChainId::Names(s) => s,
            _ => unreachable!(),
        };
        assert!(replay(w.names(chain), NamesFold::new(shard)) > 2);
    }
}

fn rand() -> impl FnMut() -> u64 {
    let mut x = 0x2545_f491_4f6c_dd1du64;
    move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    }
}

fn token_on(r: &mut impl FnMut() -> u64, shard: TokenShard) -> [u8; 32] {
    let (s, _) = draw_secret_on(r, shard, 200_000).expect("lands");
    OpaqueToken::new(TokenKind::Pat, s).unwrap().hash()
}

fn fp_on(shard: TokenShard, skip: usize) -> Fingerprint {
    (0..200_000u32)
        .map(|i| {
            let mut b = [7u8; 32];
            b[..4].copy_from_slice(&i.to_be_bytes());
            Fingerprint(b)
        })
        .filter(|f| fingerprint_shard(f) == shard)
        .nth(skip)
        .expect("a fingerprint on the shard")
}

/// Tokens 0x11.9: two accounts with tokens and keys on one shard; the scrub of one deletes its token rows (the paired
/// `ghr_` with its `ghu_`), its lifeboat row and its key, which stays removed, and leaves the other's. Only the
/// operator sends it, and a repeat is no event.
#[test]
fn scrub_account_takes_only_the_named_accounts_token_rows() {
    let mut w = World::default();
    let mut r = rand();
    let (gone, kept) = (acct(0, 2, 7), acct(0, 2, 8));
    account(&mut w, gone);
    account(&mut w, kept);
    let shard = lifeboat_shard(gone);
    let (pat, other, ghu, ghr, life) = (
        token_on(&mut r, shard),
        token_on(&mut r, shard),
        token_on(&mut r, shard),
        token_on(&mut r, shard),
        token_on(&mut r, shard),
    );
    let tok = |w: &mut World, op| w.tokens_cmd(TokensCmd { cred: OPS, op }).unwrap();
    let scopes = graftyard_identity::ScopeSet(1);
    tok(&mut w, TokensOp::Store { hash: pat, kind: TokenKind::Pat, account: gone, scopes, expires: None });
    tok(&mut w, TokensOp::Store { hash: other, kind: TokenKind::Pat, account: kept, scopes, expires: None });
    tok(
        &mut w,
        TokensOp::StorePair {
            user: ghu,
            refresh: ghr,
            account: gone,
            scopes,
            user_expires: None,
            refresh_expires: None,
            fields: TokenFields::default(),
        },
    );
    tok(&mut w, TokensOp::StoreLifeboat { hash: life, account: gone });
    let (k1, k2) = (fp_on(shard, 0), fp_on(shard, 1));
    tok(&mut w, TokensOp::AddSshKey { fingerprint: k1, account: gone, repo: None });
    tok(&mut w, TokensOp::AddSshKey { fingerprint: k2, account: kept, repo: None });

    // The purge names the `ghu_` only; its `ghr_` partner goes with it. `kept`'s hash and key are named too, and stay.
    let op = TokensOp::ScrubAccount {
        shard,
        account: gone,
        hashes: vec![pat, other, ghu, life],
        fingerprints: vec![k1, k2],
    };
    let r = refused(w.tokens_cmd(TokensCmd { cred: as_user(gone), op: op.clone() }));
    assert_eq!(r, TokensErr::Forbidden, "the account's own credential");
    w.tokens_cmd(TokensCmd { cred: OPS, op: op.clone() }).unwrap();
    let f: TokensFold = w.tokens(shard).fresh_leader();
    for h in [pat, ghu, ghr] {
        assert_eq!((f.token(&h), f.fields(&h)), (None, None), "the purged account's rows go");
    }
    assert_eq!(f.lifeboat(&life), None);
    assert_eq!(f.ssh_key(&k1), None);
    assert!(f.ssh_removed(&k1), "a fingerprint stays unique forever");
    assert_eq!(f.token(&other).map(|t| t.account), Some(kept), "another account's token stays");
    assert_eq!(f.ssh_key(&k2).map(|k| k.account), Some(kept));
    let n = commit_len(w.tokens(shard));
    w.tokens_cmd(TokensCmd { cred: OPS, op }).unwrap();
    assert_eq!(commit_len(w.tokens(shard)), n, "a repeat is no event");
    assert!(replay(w.tokens(shard), TokensFold::new(shard)) > 6);
}

/// `plan` names one `ScrubAccount` per shard: two token hashes on one shard are one command, as are the account's own
/// rows and an address that share a shard. Its repositories and orgs come from the account's own `Authz` fold.
#[test]
fn plan_groups_keys_by_shard() {
    let user = acct(0, 12, 2);
    let mut a = AuthzFold::new(user);
    a.apply(&AuthzEvent::Opened { kind: AccountKind::User, enterprise: None });
    let (live, dead) = (RepoId(graftyard_types::DbId(41)), RepoId(graftyard_types::DbId(42)));
    let key = |n: &str| RepoName::parse(n).unwrap().key();
    let epoch = graftyard_identity::NameEpoch(1);
    a.apply(&AuthzEvent::RepoName { key: key("x"), entry: Some(RepoEntry::Live { repo: live, epoch }) });
    let gone = RepoEntry::Deleted { repo: dead, retain_until: Timestamp(9) };
    a.apply(&AuthzEvent::RepoName { key: key("y"), entry: Some(gone) });
    let org = acct(0, 19, 1);
    a.apply(&AuthzEvent::Membership { org, role: Some(OrgRole::Member) });

    let mut i = IdentityFold::new(user);
    let (mut h1, mut h2, mut h3) = ([1u8; 32], [1u8; 32], [9u8; 32]);
    h1[31] = 1;
    h2[31] = 2;
    h3[31] = 3;
    assert_eq!(shard_of_hash(&h1), shard_of_hash(&h2));
    let fp = Fingerprint([5; 32]);
    for c in [
        CredentialRef::Token { hash: h1, kind: TokenKind::Pat },
        CredentialRef::Token { hash: h2, kind: TokenKind::Pat },
        CredentialRef::Token { hash: h3, kind: TokenKind::OAuth },
        CredentialRef::SshKey(fp),
    ] {
        i.apply(&IdentityEvent::Credential(CredentialEvent::Added { credential: c, title: "t".into() }));
    }
    let addrs = ["a@example.test", "b@example.test"].map(|s| graftyard_identity::email::Address::parse(s).unwrap());
    for ad in &addrs {
        i.apply(&IdentityEvent::Email(graftyard_identity::email::EmailEvent::Added(ad.clone())));
    }
    let l = login("u1").key();
    let p = purge::plan(user, &a, &i, Some(&l));

    assert_eq!(p.live_repos, vec![(key("x"), live)]);
    assert_eq!(p.deleted_repos, vec![dead]);
    assert_eq!(p.orgs, vec![org]);
    assert_eq!(p.identity.op, IdentityOp::Purge);
    assert_eq!(p.authz.op, AuthzOp::Purge);

    let token_shards: std::collections::BTreeSet<TokenShard> =
        [shard_of_hash(&h1), shard_of_hash(&h3), fingerprint_shard(&fp)].into_iter().collect();
    assert_eq!(p.tokens.len(), token_shards.len(), "one command per shard");
    let (_, first) = p.tokens.iter().find(|(c, _)| *c == ChainId::Tokens(shard_of_hash(&h1))).unwrap();
    let TokensOp::ScrubAccount { hashes, shard, account, .. } = &first.op else { panic!("{:?}", first.op) };
    assert_eq!((*shard, *account), (shard_of_hash(&h1), user));
    assert!(hashes.contains(&h1) && hashes.contains(&h2), "two hashes on one shard, one command");
    assert!(p.tokens.iter().all(|(c, cmd)| *c == ChainId::Tokens(cmd.shard()) && cmd.cred == OPS));

    let digests = addrs.map(|ad| graftyard_identity::email::email_digest(&ad));
    let name_shards: std::collections::BTreeSet<_> = [account_shard(user), name_shard(&NameKey::Login(l.clone()))]
        .into_iter()
        .chain(digests.iter().map(|d| name_shard(&NameKey::Email(*d))))
        .collect();
    assert_eq!(p.names.len(), name_shards.len(), "one command per shard");
    let keys: Vec<(Vec<LoginKey>, Vec<Digest>)> = p
        .names
        .iter()
        .map(|(_, c)| match &c.op {
            NamesOp::ScrubAccount { account, logins, emails } if *account == user => (logins.clone(), emails.clone()),
            op => panic!("{op:?}"),
        })
        .collect();
    assert_eq!(keys.iter().map(|(l, _)| l.len()).sum::<usize>(), 1);
    assert_eq!(keys.iter().map(|(_, e)| e.len()).sum::<usize>(), 2);
    assert!(p.names.iter().any(|(c, _)| *c == ChainId::Names(account_shard(user))));
}

/// The whole purge in order, from `plan`, on a world: the user's chains end purged, its login is free, and every
/// command re-sent decides to no events.
#[test]
fn the_planned_purge_runs_and_reruns_as_a_no_op() {
    let (mut w, site, org, org_admin, user) = install();
    let l = login("leaving");
    let lchain = ChainId::Names(name_shard(&NameKey::Login(l.key())));
    let op = NamesOp::ClaimLogin { login: l.clone(), kind: AccountKind::User, account: Some(user) };
    w.names_cmd(lchain, NamesCmd { cred: OPS, op }).unwrap();
    let op = NamesOp::SetAccountLogin { account: user, login: l.clone() };
    w.names_cmd(ChainId::Names(account_shard(user)), NamesCmd { cred: OPS, op }).unwrap();
    let c = AccountCapture { login: l.clone(), kind: AccountKind::User, created: Timestamp(1) };
    w.identity_cmd(user, IdentityCmd { cred: OPS, op: IdentityOp::Create(c) }).unwrap();
    authz(&mut w, org, as_user(org_admin), AuthzOp::SetMember { user: UserId(user), role: Some(OrgRole::Member) })
        .unwrap();
    authz(&mut w, user, OPS, AuthzOp::SetMembership { org, role: Some(OrgRole::Member) }).unwrap();
    let op = AuthzOp::DeleteOwnAccount { retain_until: Timestamp(w.authz(user).now.0 + DAY), suspended: false };
    authz(&mut w, user, as_user(user), op).unwrap();
    expedite(&mut w, site, user).unwrap();

    let run = |w: &mut World| {
        let a: AuthzFold = w.authz(user).fresh_leader();
        let i: IdentityFold = w.identity(user).fresh_leader();
        assert!(purge::due(&a, w.authz(user).now));
        let p = purge::plan(user, &a, &i, Some(&l.key()));
        for o in &p.orgs {
            authz(w, *o, OPS, AuthzOp::ScrubMember { user: UserId(user) }).unwrap();
        }
        for (chain, cmd) in p.names {
            w.names_cmd(chain, cmd).unwrap();
        }
        for (_, cmd) in p.tokens {
            w.tokens_cmd(cmd).unwrap();
        }
        catch_up(w, user);
        w.identity_cmd(user, p.identity).unwrap();
        w.authz_cmd(user, p.authz).unwrap();
    };
    run(&mut w);
    let a: AuthzFold = w.authz(user).fresh_leader();
    assert!(a.purged() && w.identity(user).fresh_leader().purged());
    assert_eq!(w.authz(org).fresh_leader().role(UserId(user)), None);
    assert_eq!(w.names(lchain).fresh_leader().login(&l.key()), None, "the login is free");
    let lens = |w: &mut World| {
        let mut v = vec![commit_len(w.authz(user)), commit_len(w.authz(org)), commit_len(w.identity(user))];
        v.extend(w.names.values().map(commit_len));
        v
    };
    let before = lens(&mut w);
    // The plan of a purged chain is the same commands; each is no event now. `orgs` still names the org: the user's
    // own row is kept, and `ScrubMember` there finds nothing.
    let a: AuthzFold = w.authz(user).fresh_leader();
    let i: IdentityFold = w.identity(user).fresh_leader();
    let p = purge::plan(user, &a, &i, Some(&l.key()));
    for o in &p.orgs {
        authz(&mut w, *o, OPS, AuthzOp::ScrubMember { user: UserId(user) }).unwrap();
    }
    for (chain, cmd) in p.names {
        w.names_cmd(chain, cmd).unwrap();
    }
    w.identity_cmd(user, p.identity).unwrap();
    w.authz_cmd(user, p.authz).unwrap();
    assert_eq!(lens(&mut w), before, "every command re-sent is no event");
    assert!(replay_authz(&mut w, user) > 5);
    assert!(replay_authz(&mut w, org) > 3);
}
