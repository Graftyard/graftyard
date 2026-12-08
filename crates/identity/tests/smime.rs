//! F227's S/MIME roots (`graftyard_identity::smime`, Authz 0x12.28) on real members of the install's `Authz` chain:
//! who may write them, each refusal `decide` adds, a follower's check, the fold's bytes, and the whole history verified
//! again on a fresh follower. The certificates are openssl's (`tests/fixtures/smime`): 33 EC CA roots valid to 2126, a
//! leaf (`CA:FALSE`), a CA root valid only to 20 s after the epoch, and a CA root of 8,612 DER bytes.

mod common;

use common::acct;
use common::world::{FreshLeader, OPS, World};
use graftyard_identity::smime::{Root, SmimeEvent, SmimeRoot, der_of, pem};
use graftyard_identity::{
    AccountKind, AuthzCmd, AuthzErr, AuthzEvent, AuthzFold, AuthzOp, AuthzRead, IdBlock, NamesCmd, NamesOp, OrgRole,
    UserId, account_shard, install_account,
};
use graftyard_raft::{Command, CommitError, EntryBody};
use graftyard_types::{AccountId, ChainId, CredentialShard, Digest, Timestamp};

const ROOTS: &str = include_str!("fixtures/smime/roots.pem");

fn refused<O: std::fmt::Debug, E: std::fmt::Debug>(r: Result<graftyard_raft::Acked<O>, CommitError<E>>) -> E {
    match r {
        Err(CommitError::Refused { err, .. }) => err,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

fn as_user(u: AccountId) -> CredentialShard {
    CredentialShard { account: Some(u), key: None }
}

/// The `i`th root of `roots.pem`, from 0, as DER.
fn root(i: usize) -> Vec<u8> {
    let one = ROOTS.split_inclusive("-----END CERTIFICATE-----\n").nth(i).unwrap();
    der_of(one).unwrap()
}

fn fixture(name: &str) -> Vec<u8> {
    let path = format!("{}/tests/fixtures/smime/{name}", env!("CARGO_MANIFEST_DIR"));
    der_of(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn add(admin: AccountId, der: Vec<u8>) -> AuthzCmd {
    AuthzCmd { cred: as_user(admin), op: AuthzOp::AddSmimeRoot { der } }
}

fn remove(admin: AccountId, sha256: Digest) -> AuthzCmd {
    AuthzCmd { cred: as_user(admin), op: AuthzOp::RemoveSmimeRoot { sha256 } }
}

/// An org opened on `org`'s chain with `admin` as its admin and `member` as a plain member.
fn org(w: &mut World, org: AccountId, admin: AccountId, member: AccountId) -> AccountId {
    w.authz_cmd(org, AuthzCmd { cred: OPS, op: AuthzOp::Open { kind: AccountKind::Org, enterprise: None } }).unwrap();
    let g = w.authz(org);
    let l = g.leader().unwrap();
    g.id_block(l, IdBlock::whole(0, 40).unwrap()).unwrap();
    g.settle(&mut |c| panic!("{c}"));
    for (u, role) in [(admin, OrgRole::Admin), (member, OrgRole::Member)] {
        let op = AuthzOp::SetMember { user: UserId(u), role: Some(role) };
        w.authz_cmd(org, AuthzCmd { cred: OPS, op }).unwrap();
        let row = NamesOp::PutAccount { id: u, suspended: false, sessions_not_before: Timestamp(0) };
        w.names_cmd(ChainId::Names(account_shard(u)), NamesCmd { cred: OPS, op: row }).unwrap();
    }
    org
}

/// The parser reads what openssl wrote: the digest `sha256sum` gives for the DER, the CN, and `-days 36500`'s year;
/// a leaf, a second certificate in the same PEM, and anything over `ROOT_MAX` bytes are not roots.
#[test]
fn a_root_parses_to_its_digest_name_and_expiry() {
    let r = Root::parse(&root(0)).unwrap();
    let hex: String = r.sha256.0.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(hex, "255cf2422a0b904204546580d819717a49265775ef18d3aae3520af6ecbcff73");
    assert_eq!(&*r.name, "Test Root 1");
    // `openssl x509 -enddate`: Nov 14 11:34:17 2126 GMT, which `date -u -d @4950329657` prints back.
    assert_eq!(r.not_after, Timestamp(4_950_329_657_000));
    assert_eq!(Root::parse(&fixture("brief.pem")).unwrap().not_after, Timestamp(20_000));
    assert_eq!(Root::parse(&fixture("leaf.pem")), None, "CA:FALSE");
    assert!(fixture("big.pem").len() > graftyard_identity::smime::ROOT_MAX);
    assert_eq!(Root::parse(&fixture("big.pem")), None);
    assert_eq!(der_of(ROOTS), None, "one certificate per call");
    assert_eq!(der_of(&pem(&root(3))), Some(root(3)));
}

/// Only a site admin writes roots, only on the install's own chain; the same root again writes nothing, and removing
/// one not held is `NoRecord`.
#[test]
fn a_site_admin_adds_and_removes_roots_on_the_install_chain_only() {
    let mut w = World::default();
    let (admin, member, acme) = (acct(0, 2, 1), acct(0, 2, 2), acct(0, 2, 3));
    let install = org(&mut w, install_account(), admin, member);
    assert_eq!(add(admin, root(0)).format(), graftyard_identity::AUTHZ_FORMAT_V28);
    assert_eq!(refused(w.authz_cmd(install, add(member, root(0)))), AuthzErr::Forbidden);
    w.authz_cmd(install, add(admin, root(0))).unwrap();
    let before = w.authz(install).fresh_leader();
    w.authz_cmd(install, add(admin, root(0))).unwrap();
    let f: AuthzFold = w.authz(install).fresh_leader();
    assert_eq!(f, before, "the same root again writes nothing");
    let sha = Root::parse(&root(0)).unwrap().sha256;
    let held = &f.smime().roots[&sha];
    assert_eq!((&*held.name, held.der.as_slice(), held.added.0 >= 10_000), ("Test Root 1", root(0).as_slice(), true));
    assert_eq!(f.smime().pems(), [pem(&root(0))]);

    org(&mut w, acme, admin, member);
    assert_eq!(refused(w.authz_cmd(acme, add(admin, root(1)))), AuthzErr::NotInstall);
    assert_eq!(refused(w.authz_cmd(install, remove(admin, Digest([7; 32])))), AuthzErr::NoRecord);
    assert_eq!(refused(w.authz_cmd(install, remove(member, sha))), AuthzErr::Forbidden);
    w.authz_cmd(install, remove(admin, sha)).unwrap();
    let f: AuthzFold = w.authz(install).fresh_leader();
    assert!(f.smime().roots.is_empty());
}

/// `decide`'s refusals: not a CA, not a certificate, too big, expired at the entry's time (on both sides of the
/// boundary), and a 33rd root.
#[test]
fn decide_refuses_a_leaf_an_expired_root_a_big_one_and_a_33rd() {
    let mut w = World::default();
    let (admin, member) = (acct(0, 2, 1), acct(0, 2, 2));
    let install = org(&mut w, install_account(), admin, member);
    for bad in [fixture("leaf.pem"), fixture("big.pem"), vec![0x30, 0x03, 1, 2, 3]] {
        assert_eq!(refused(w.authz_cmd(install, add(admin, bad))), AuthzErr::BadRecord);
    }
    // The brief root's notAfter is 20 s; the group's clock starts at 10 s.
    let brief = fixture("brief.pem");
    w.authz_cmd(install, add(admin, brief.clone())).unwrap();
    w.authz_cmd(install, remove(admin, Root::parse(&brief).unwrap().sha256)).unwrap();
    w.authz(install).now = Timestamp(20_000);
    assert_eq!(refused(w.authz_cmd(install, add(admin, brief))), AuthzErr::BadRecord, "expired at its notAfter");

    for i in 0..32 {
        w.authz_cmd(install, add(admin, root(i))).unwrap();
    }
    assert_eq!(refused(w.authz_cmd(install, add(admin, root(32)))), AuthzErr::BadRecord, "a 33rd root");
    w.authz_cmd(install, add(admin, root(31))).unwrap();
    let f: AuthzFold = w.authz(install).fresh_leader();
    assert_eq!(f.smime().roots.len(), 32);
}

/// A follower refuses what a leader that skipped `decide` would commit: a leaf, a root under another digest, a 33rd
/// root, and any root off the install's chain.
#[test]
fn a_follower_refuses_a_leaf_a_wrong_digest_a_33rd_root_and_another_chain() {
    use graftyard_raft::{Fold, Scratch};
    let ev = |der: Vec<u8>, sha256: Option<Digest>| {
        let r = Root::parse(&der);
        let sha256 = sha256.or(r.as_ref().map(|r| r.sha256)).unwrap_or(Digest([0; 32]));
        let root = SmimeRoot { der, name: "x".into(), not_after: Timestamp(u64::MAX), added: Timestamp(0) };
        AuthzEvent::SmimeRoot(SmimeEvent::Added { sha256, root })
    };
    let mut f = AuthzFold::new(install_account());
    f.apply(&AuthzEvent::Opened { kind: AccountKind::Org, enterprise: None });
    assert!(f.scratch().check(&ev(fixture("leaf.pem"), None)).is_err());
    assert!(f.scratch().check(&ev(root(0), Some(Digest([1; 32])))).is_err());
    for i in 0..32 {
        assert!(f.scratch().check(&ev(root(i), None)).is_ok());
        f.apply(&ev(root(i), None));
    }
    assert!(f.scratch().check(&ev(root(32), None)).is_err());
    assert!(f.scratch().check(&ev(root(0), None)).is_ok(), "one already held");

    let mut user = AuthzFold::new(acct(0, 2, 1));
    user.apply(&AuthzEvent::Opened { kind: AccountKind::User, enterprise: None });
    assert!(user.scratch().check(&ev(root(0), None)).is_err());
}

/// The fold's bytes: one that never held a root keeps 0x12.27's bytes, and one that did reads back whole.
#[test]
fn a_fold_without_roots_keeps_its_bytes() {
    use graftyard_raft::Fold;
    let mut f = AuthzFold::new(install_account());
    f.apply(&AuthzEvent::Opened { kind: AccountKind::Org, enterprise: None });
    let plain = postcard::to_allocvec(&f).unwrap();
    let r = Root::parse(&root(0)).unwrap();
    let row = SmimeRoot { der: root(0), name: r.name, not_after: r.not_after, added: Timestamp(1) };
    f.apply(&AuthzEvent::SmimeRoot(SmimeEvent::Added { sha256: r.sha256, root: row }));
    let bytes = postcard::to_allocvec(&f).unwrap();
    assert_ne!(bytes, plain);
    let back: AuthzFold = postcard::from_bytes(&bytes).unwrap();
    assert_eq!(back, f);
    f.apply(&AuthzEvent::SmimeRoot(SmimeEvent::Removed { sha256: r.sha256 }));
    assert_eq!(postcard::to_allocvec(&f).unwrap(), plain, "the last root gone");
}

/// AGENTS.md, Conventions: the refusals this adds run on committed history. The install's chain with every earlier op
/// this test uses and the roots' verifies on a fresh follower in order and reaches the leader's fold, the refused
/// writes committing no events. The follower check binds only `AuthzEvent::SmimeRoot` (tag 34), which no entry before
/// 0x12.28 holds, and the expiry check is `decide`'s alone (an entry's time never moves), so neither needs an
/// activation point.
#[test]
fn committed_root_history_verifies_on_a_fresh_follower() {
    let mut w = World::default();
    let (admin, member) = (acct(0, 2, 1), acct(0, 2, 2));
    let install = org(&mut w, install_account(), admin, member);
    w.authz_cmd(install, add(admin, root(0))).unwrap();
    w.authz_cmd(install, add(admin, fixture("brief.pem"))).unwrap();
    let _ = w.authz_cmd(install, add(admin, fixture("leaf.pem")));
    w.authz_cmd(install, add(admin, root(1))).unwrap();
    w.authz_cmd(install, remove(admin, Root::parse(&root(0)).unwrap().sha256)).unwrap();
    w.authz(install).now = Timestamp(30_000);
    w.authz_cmd(install, add(admin, root(0))).unwrap();
    let g = w.authz(install);
    let m = g.m(g.leader().unwrap());
    let reads = g.reads.clone();
    let mut fold = graftyard_raft::GroupFold::new(AuthzFold::new(install));
    assert_eq!(m.log_base().index.0, 0, "the whole log is in memory");
    let mut v28 = Vec::new();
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
        if e.format == graftyard_identity::AUTHZ_FORMAT_V28 {
            v28.push(matches!(&e.body, EntryBody::Events(evs) if !evs.is_empty()));
        }
    }
    // Two adds, the brief root (still valid at 10 s), the refused leaf, the remove, and the re-add at 30 s.
    assert_eq!(v28, [true, true, false, true, true, true]);
    let leader: AuthzFold = w.authz(install).fresh_leader();
    assert_eq!(fold.fold, leader);
    assert_eq!(leader.smime().roots.len(), 3, "root 1, root 2, and the brief root, expired but held");
}
