//! M7-WP14's container registry rows (`graftyard_identity::packages`, Authz 0x12.27) on real members of an owner's
//! `Authz` chain: who may push, the conditional tag, each refusal `decide` adds, a follower's check, the fold's bytes,
//! and the whole history verified again on a fresh follower.

mod common;

use common::acct;
use common::world::{FreshLeader, OPS, World};
use graftyard_identity::packages::{ManifestRow, PackageEvent, PackageName, Tag, parse_digest};
use graftyard_identity::{
    AccountKind, AuthzCmd, AuthzErr, AuthzEvent, AuthzFold, AuthzOp, AuthzRead, IdBlock, NamesCmd, NamesOp, OrgPolicy,
    OrgRole, RepoPermission, UserId, account_shard,
};
use graftyard_raft::{Command, CommitError, EntryBody};
use graftyard_types::{AccountId, ChainId, CredentialShard, Digest, Timestamp};

fn refused<O: std::fmt::Debug, E: std::fmt::Debug>(r: Result<graftyard_raft::Acked<O>, CommitError<E>>) -> E {
    match r {
        Err(CommitError::Refused { err, .. }) => err,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

fn as_user(u: AccountId) -> CredentialShard {
    CredentialShard { account: Some(u), key: None }
}

fn d(n: u8) -> Digest {
    Digest([n; 32])
}

fn name(s: &str) -> PackageName {
    PackageName::parse(s).unwrap()
}

fn row(blobs: &[u8], bytes: u64) -> ManifestRow {
    ManifestRow {
        media_type: "application/vnd.oci.image.manifest.v1+json".into(),
        bytes,
        blobs: blobs.iter().map(|b| d(*b)).collect(),
        at: Timestamp(0),
    }
}

fn put(who: AccountId, pkg: &str, digest: Digest, tag: Option<(&str, Option<Digest>)>) -> AuthzCmd {
    let tag = tag.map(|(t, e)| (Tag::parse(t).unwrap(), e));
    AuthzCmd {
        cred: as_user(who),
        op: AuthzOp::PutPackageManifest { name: name(pkg), digest, row: row(&[1, 2], 500), tag },
    }
}

/// The `Account` row a user's credential is checked against.
fn account(w: &mut World, u: AccountId) {
    let row = NamesOp::PutAccount { id: u, suspended: false, sessions_not_before: Timestamp(0) };
    w.names_cmd(ChainId::Names(account_shard(u)), NamesCmd { cred: OPS, op: row }).unwrap();
}

/// An org with `admin` and `member`, its base permission `base`.
fn org(w: &mut World, org: AccountId, admin: AccountId, member: AccountId, base: Option<RepoPermission>) {
    w.authz_cmd(org, AuthzCmd { cred: OPS, op: AuthzOp::Open { kind: AccountKind::Org, enterprise: None } }).unwrap();
    let g = w.authz(org);
    let l = g.leader().unwrap();
    g.id_block(l, IdBlock::whole(0, 40).unwrap()).unwrap();
    g.settle(&mut |c| panic!("{c}"));
    for (u, role) in [(admin, OrgRole::Admin), (member, OrgRole::Member)] {
        let op = AuthzOp::SetMember { user: UserId(u), role: Some(role) };
        w.authz_cmd(org, AuthzCmd { cred: OPS, op }).unwrap();
        account(w, u);
    }
    if base.is_some() {
        let policy = OrgPolicy { base_permission: base, ..OrgPolicy::default() };
        w.authz_cmd(org, AuthzCmd { cred: as_user(admin), op: AuthzOp::SetPolicy(policy) }).unwrap();
    }
}

fn user(w: &mut World, u: AccountId) {
    w.authz_cmd(u, AuthzCmd { cred: OPS, op: AuthzOp::Open { kind: AccountKind::User, enterprise: None } }).unwrap();
    account(w, u);
}

/// A user pushes its own packages and no one else's; an org's admin pushes, a member reads but pushes only once the
/// org's base permission is write, and an outsider does neither.
#[test]
fn who_may_push_and_pull_follows_the_owner() {
    let mut w = World::default();
    let (mona, hubot, acme, admin, member) =
        (acct(0, 2, 1), acct(0, 2, 2), acct(0, 2, 3), acct(0, 2, 4), acct(0, 2, 5));
    user(&mut w, mona);
    account(&mut w, hubot);
    assert_eq!(put(mona, "app", d(9), None).format(), graftyard_identity::AUTHZ_FORMAT_V27);
    w.authz_cmd(mona, put(mona, "app", d(9), Some(("latest", None)))).unwrap();
    assert_eq!(refused(w.authz_cmd(mona, put(hubot, "app", d(8), None))), AuthzErr::Forbidden);
    let f: AuthzFold = w.authz(mona).fresh_leader();
    assert!(f.may_pull_packages(UserId(mona)) && !f.may_pull_packages(UserId(hubot)));
    assert_eq!(f.packages().resolve(&name("app"), "latest").map(|(x, _)| x), Some(d(9)));

    org(&mut w, acme, admin, member, None);
    w.authz_cmd(acme, put(admin, "web/api", d(7), Some(("v1", None)))).unwrap();
    assert_eq!(refused(w.authz_cmd(acme, put(member, "web/api", d(6), None))), AuthzErr::Forbidden, "read base");
    assert_eq!(refused(w.authz_cmd(acme, put(mona, "web/api", d(6), None))), AuthzErr::Forbidden, "an outsider");
    let f: AuthzFold = w.authz(acme).fresh_leader();
    assert!(f.may_pull_packages(UserId(member)) && !f.may_push_packages(UserId(member)));
    assert!(!f.may_pull_packages(UserId(mona)));
    let policy = OrgPolicy { base_permission: Some(RepoPermission::Write), ..OrgPolicy::default() };
    w.authz_cmd(acme, AuthzCmd { cred: as_user(admin), op: AuthzOp::SetPolicy(policy) }).unwrap();
    w.authz_cmd(acme, put(member, "web/api", d(6), None)).unwrap();
}

/// SHARED's tags as conditional records: a tag moves only from the digest the pusher read, so of two pushes that both
/// read `v1` at d(1), the second is refused `TagMoved` naming the digest the first set. The same push again writes
/// nothing, a digest push leaves tags alone, and a delete drops the manifest and every tag naming it.
#[test]
fn a_tag_moves_only_from_the_digest_the_pusher_read() {
    let mut w = World::default();
    let mona = acct(0, 2, 1);
    user(&mut w, mona);
    w.authz_cmd(mona, put(mona, "app", d(1), Some(("v1", None)))).unwrap();
    w.authz_cmd(mona, put(mona, "app", d(2), Some(("v1", Some(d(1)))))).unwrap();
    assert_eq!(
        refused(w.authz_cmd(mona, put(mona, "app", d(3), Some(("v1", Some(d(1))))))),
        AuthzErr::TagMoved { now: Some(d(2)) }
    );
    // A new tag must say it read none.
    assert_eq!(
        refused(w.authz_cmd(mona, put(mona, "app", d(3), Some(("v2", Some(d(2))))))),
        AuthzErr::TagMoved { now: None }
    );
    // The same manifest and tag: committed, with no event.
    let again = w.authz_cmd(mona, put(mona, "app", d(2), Some(("v1", Some(d(1)))))).unwrap();
    assert_eq!(again.out, graftyard_identity::AuthzOut::Done);
    w.authz_cmd(mona, put(mona, "app", d(3), None)).unwrap();
    w.authz_cmd(mona, put(mona, "app", d(1), Some(("old", None)))).unwrap();
    let f: AuthzFold = w.authz(mona).fresh_leader();
    let p = f.packages().package(&name("app")).unwrap();
    assert_eq!(p.manifests.len(), 3);
    assert_eq!(p.tags.get(&Tag::parse("v1").unwrap()), Some(&d(2)));
    let del =
        |digest| AuthzCmd { cred: as_user(mona), op: AuthzOp::DeletePackageManifest { name: name("app"), digest } };
    w.authz_cmd(mona, del(d(1))).unwrap();
    assert_eq!(refused(w.authz_cmd(mona, del(d(1)))), AuthzErr::NoRecord);
    let f: AuthzFold = w.authz(mona).fresh_leader();
    let p = f.packages().package(&name("app")).unwrap();
    assert!(!p.tags.contains_key(&Tag::parse("old").unwrap()), "the deleted manifest's tag went with it");
    assert_eq!(f.packages().resolve(&name("app"), &format!("sha256:{}", d(1).hex())), None);
    assert_eq!(f.packages().resolve(&name("app"), "v1").map(|(x, _)| x), Some(d(2)));
}

/// A manifest over 4 MiB, or naming more than `BLOBS_MAX` blobs, is refused; one at each limit commits.
#[test]
fn a_manifest_over_its_limits_is_refused() {
    use graftyard_identity::packages::{BLOBS_MAX, MANIFEST_MAX};
    let mut w = World::default();
    let mona = acct(0, 2, 1);
    user(&mut w, mona);
    let cmd = |digest, r: ManifestRow| AuthzCmd {
        cred: as_user(mona),
        op: AuthzOp::PutPackageManifest { name: name("app"), digest, row: r, tag: None },
    };
    let blobs = |n: usize| ManifestRow { blobs: vec![d(1); n], ..row(&[], 100) };
    w.authz_cmd(mona, cmd(d(1), row(&[], MANIFEST_MAX))).unwrap();
    assert_eq!(refused(w.authz_cmd(mona, cmd(d(2), row(&[], MANIFEST_MAX + 1)))), AuthzErr::BadRecord);
    w.authz_cmd(mona, cmd(d(3), blobs(BLOBS_MAX))).unwrap();
    assert_eq!(refused(w.authz_cmd(mona, cmd(d(4), blobs(BLOBS_MAX + 1)))), AuthzErr::BadRecord);
}

/// A follower refuses what a leader that skipped `decide` would commit: a tag naming a digest with no manifest row,
/// and a manifest row over its limits.
#[test]
fn a_follower_refuses_a_tag_with_no_manifest() {
    use graftyard_raft::{Fold, Scratch};
    let mut f = AuthzFold::new(acct(0, 2, 1));
    f.apply(&AuthzEvent::Opened { kind: AccountKind::User, enterprise: None });
    let tag = AuthzEvent::Package(PackageEvent::Tag {
        name: name("app"),
        tag: Tag::parse("v1").unwrap(),
        digest: Some(d(1)),
    });
    assert!(f.scratch().check(&tag).is_err());
    let big =
        AuthzEvent::Package(PackageEvent::Manifest { name: name("app"), digest: d(1), row: Some(row(&[], 5 << 20)) });
    assert!(f.scratch().check(&big).is_err());
    let ok = AuthzEvent::Package(PackageEvent::Manifest { name: name("app"), digest: d(1), row: Some(row(&[2], 10)) });
    assert!(f.scratch().check(&ok).is_ok());
    f.apply(&ok);
    assert!(f.scratch().check(&tag).is_ok());
}

/// The fold's bytes: one that never held a package row keeps 0x12.26's bytes (a SCIM row's trailing part is unchanged
/// when there is none), and one that did reads back whole.
#[test]
fn a_fold_without_package_rows_keeps_its_bytes() {
    use graftyard_raft::Fold;
    let mut f = AuthzFold::new(acct(0, 2, 1));
    f.apply(&AuthzEvent::Opened { kind: AccountKind::User, enterprise: None });
    let plain = postcard::to_allocvec(&f).unwrap();
    let m = AuthzEvent::Package(PackageEvent::Manifest { name: name("app"), digest: d(1), row: Some(row(&[2], 10)) });
    f.apply(&m);
    let bytes = postcard::to_allocvec(&f).unwrap();
    assert_ne!(bytes, plain);
    let back: AuthzFold = postcard::from_bytes(&bytes).unwrap();
    assert_eq!(back, f);
    f.apply(&AuthzEvent::Package(PackageEvent::Manifest { name: name("app"), digest: d(1), row: None }));
    assert_eq!(postcard::to_allocvec(&f).unwrap(), plain, "the last manifest gone, the package is gone");
}

/// AGENTS.md, Conventions: the follower `check` this adds runs on committed history. A chain with every earlier op this
/// test uses and the registry's verifies on a fresh follower in order and reaches the leader's fold; the check binds
/// only `AuthzEvent::Package` (tag 33), which no entry before 0x12.27 holds, so it needs no activation point.
#[test]
fn committed_package_history_verifies_on_a_fresh_follower() {
    let mut w = World::default();
    let (acme, admin, member) = (acct(0, 2, 3), acct(0, 2, 4), acct(0, 2, 5));
    org(&mut w, acme, admin, member, Some(RepoPermission::Write));
    w.authz_cmd(acme, put(admin, "web", d(1), Some(("v1", None)))).unwrap();
    w.authz_cmd(acme, put(member, "web", d(2), Some(("v1", Some(d(1)))))).unwrap();
    let _ = w.authz_cmd(acme, put(member, "web", d(3), Some(("v1", Some(d(1))))));
    let del = AuthzOp::DeletePackageManifest { name: name("web"), digest: d(1) };
    w.authz_cmd(acme, AuthzCmd { cred: as_user(admin), op: del }).unwrap();
    let g = w.authz(acme);
    let m = g.m(g.leader().unwrap());
    let reads = g.reads.clone();
    let mut fold = graftyard_raft::GroupFold::new(AuthzFold::new(acme));
    assert_eq!(m.log_base().index.0, 0, "the whole log is in memory");
    let mut v27 = Vec::new();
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
        if e.format == graftyard_identity::AUTHZ_FORMAT_V27 {
            v27.push(matches!(&e.body, EntryBody::Events(evs) if !evs.is_empty()));
        }
    }
    // The push, the move, the refused move (no events), the delete.
    assert_eq!(v27, [true, true, false, true]);
    let leader: AuthzFold = w.authz(acme).fresh_leader();
    assert_eq!(fold.fold, leader);
    assert_eq!(leader.packages().resolve(&name("web"), "v1").map(|(x, _)| x), Some(d(2)));
}

// The registry's digest form, as the edge parses it from a route.
#[test]
fn the_edge_and_the_fold_agree_on_a_digest() {
    let hex = "ab".repeat(32);
    assert_eq!(parse_digest(&format!("sha256:{hex}")), Some(Digest([0xab; 32])));
}

/// AGENTS.md, Conventions, for Names 0x10.6's `v2`: committed `Names` history replays through the reservation. The
/// shard holding `v2` commits claims of other logins, and then the entry a release before 0x10.6 commits for a claim
/// of `v2` (format 1, one `LoginClaimed`, since its `decide` had no registry list), chained onto that log by digest. A
/// fresh follower of this release verifies every entry in order and holds the account. The reservation is `decide`'s
/// only, under its own format, which is the activation point: such a claim from before is never refused on replay,
/// and a new one is.
#[test]
fn committed_names_history_with_a_claim_of_v2_replays_through_the_reservation() {
    use common::login;
    use graftyard_identity::{LoginRow, NAMES_FORMAT, NameKey, NamesErr, NamesEvent, NamesFold, NamesRead, name_shard};
    use graftyard_raft::{EntryBody, LogEntry};
    use graftyard_types::NameShard;
    let shard = name_shard(&NameKey::Login(login("v2").key()));
    let chain = ChainId::Names(shard);
    let claim = |l: &str, a: AccountId| NamesCmd {
        cred: OPS,
        op: NamesOp::ClaimLogin { login: login(l), kind: AccountKind::User, account: Some(a) },
    };
    let mut w = World::default();
    // Every claim on this shard but `v2`'s: whatever lands here (the rest are other shards' and are refused).
    for (i, l) in (0..400).map(|i| format!("u{i}")).enumerate() {
        if name_shard(&NameKey::Login(login(&l).key())) == shard {
            w.names_cmd(chain, claim(&l, acct(0, 1, 100 + i as u16))).unwrap();
        }
    }
    let holder = acct(0, 1, 7);
    let g = w.names(chain);
    let m = g.m(g.leader().unwrap());
    assert_eq!(m.log_base().index.0, 0, "the whole log is in memory");
    let mut log: Vec<LogEntry<NamesEvent>> = m.log().to_vec();
    let last = log.last().unwrap().clone();
    let ev = NamesEvent::LoginClaimed { key: login("v2").key(), account: holder, kind: AccountKind::User };
    log.push(LogEntry {
        term: last.term,
        index: graftyard_raft::Index(last.index.0 + 1),
        prev: graftyard_raft::digest(&last),
        format: NAMES_FORMAT,
        tiers: last.tiers,
        at: last.at,
        requests: Default::default(),
        extend: None,
        body: EntryBody::Events(vec![ev]),
    });
    let (reads, release, boot) = (g.reads.clone(), g.config(common::B).release, graftyard_raft::digest(&log[0]));
    let mut fold = graftyard_raft::GroupFold::new(NamesFold::new(NameShard(shard.0)));
    let mut prev = graftyard_raft::PREV_ZERO;
    for e in &log {
        let view = graftyard_raft::FoldView {
            fold: &fold.fold,
            id_block: fold.id_block(),
            unapplied: &[],
            index: e.index,
            prev,
            boot,
            reads: &reads,
            release,
        };
        graftyard_raft::verify(e, &view).unwrap_or_else(|r| panic!("entry {:?}: {r:?}", e.index));
        fold.apply(e);
        prev = graftyard_raft::digest(e);
    }
    assert!(log.len() > 3, "the shard's history has more than the bootstrap and the claim");
    let key = login("v2").key();
    assert_eq!(fold.fold.login(&key), Some(LoginRow::Claimed { account: holder, kind: AccountKind::User }));
    // And from here on, a new claim of `v2` by anyone is `Reserved` on this release.
    let r = w.names_cmd(chain, claim("v2", acct(0, 1, 20)));
    assert!(matches!(r, Err(CommitError::Refused { err: NamesErr::Reserved, .. })), "{r:?}");
}
