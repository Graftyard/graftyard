//! M7-WP14's SCIM rows (`graftyard_identity::scim`, Authz 0x12.26) on real members of the install's `Authz` chain:
//! who may write them, the setting's SAML prerequisite, each refusal `decide` adds, what a soft and a hard
//! deprovision leave in the fold, and the whole history verified again on a fresh follower.

mod common;

use common::acct;
use common::world::{FreshLeader, OPS, World};
use graftyard_identity::scim::{ScimEmail, ScimProfile};
use graftyard_identity::{
    AccountKind, AuthzCmd, AuthzErr, AuthzEvent, AuthzFold, AuthzOp, AuthzRead, IdBlock, InstanceAuth, NamesCmd,
    NamesOp, OrgRole, SamlConfig, ScopeSet, Url, UserId, account_shard, install_account,
};
use graftyard_raft::{Command, CommitError, EntryBody};
use graftyard_types::{AccountId, ChainId, CredentialShard, Timestamp};

fn refused<O: std::fmt::Debug, E: std::fmt::Debug>(r: Result<graftyard_raft::Acked<O>, CommitError<E>>) -> E {
    match r {
        Err(CommitError::Refused { err, .. }) => err,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

fn as_user(u: AccountId) -> CredentialShard {
    CredentialShard { account: Some(u), key: None }
}

/// The install's org with `admin` as its site admin and `member` as a plain member.
fn install(w: &mut World, admin: AccountId, member: AccountId) -> AccountId {
    let install = install_account();
    w.authz_cmd(install, AuthzCmd { cred: OPS, op: AuthzOp::Open { kind: AccountKind::Org, enterprise: None } })
        .unwrap();
    let g = w.authz(install);
    let l = g.leader().unwrap();
    g.id_block(l, IdBlock::whole(0, 40).unwrap()).unwrap();
    g.settle(&mut |c| panic!("{c}"));
    for (u, role) in [(admin, OrgRole::Admin), (member, OrgRole::Member)] {
        let op = AuthzOp::SetMember { user: UserId(u), role: Some(role) };
        w.authz_cmd(install, AuthzCmd { cred: OPS, op }).unwrap();
        let row = NamesOp::PutAccount { id: u, suspended: false, sessions_not_before: Timestamp(0) };
        w.names_cmd(ChainId::Names(account_shard(u)), NamesCmd { cred: OPS, op: row }).unwrap();
    }
    install
}

fn saml() -> InstanceAuth {
    let config = SamlConfig {
        sso_url: Url("https://idp.example/sso".into()),
        issuer: "idp".into(),
        certificate: vec![1].into(),
    };
    InstanceAuth::SamlWith { config, username_attribute: None }
}

fn profile(external: &str, user: &str, active: bool) -> ScimProfile {
    ScimProfile {
        external_id: external.into(),
        user_name: user.into(),
        display: Some("Mona Lisa".into()),
        given: Some("Mona".into()),
        family: Some("Lisa".into()),
        emails: vec![ScimEmail { value: format!("{user}@example.com").into(), primary: true }],
        active,
    }
}

fn put(admin: AccountId, account: AccountId, p: ScimProfile) -> AuthzCmd {
    AuthzCmd { cred: as_user(admin), op: AuthzOp::ScimPut { account, profile: p } }
}

/// Only a site admin turns SCIM on, only once the install signs in with SAML, and only on the install's own chain;
/// every row write is refused while it is off.
#[test]
fn scim_is_a_site_admins_setting_that_needs_saml_and_gates_every_write() {
    let mut w = World::default();
    let (admin, member, mona) = (acct(0, 2, 1), acct(0, 2, 2), acct(0, 2, 3));
    let install = install(&mut w, admin, member);
    let on = |cred| AuthzCmd { cred, op: AuthzOp::SetScim { on: true } };
    assert_eq!(on(as_user(admin)).format(), graftyard_identity::AUTHZ_FORMAT_V26);
    assert_eq!(refused(w.authz_cmd(install, on(as_user(admin)))), AuthzErr::ScimNeedsSaml, "Builtin sign-in");
    assert_eq!(refused(w.authz_cmd(install, put(admin, mona, profile("e1", "mona", true)))), AuthzErr::ScimOff);
    w.authz_cmd(install, AuthzCmd { cred: as_user(admin), op: AuthzOp::SetInstanceAuth(saml()) }).unwrap();
    assert_eq!(refused(w.authz_cmd(install, on(as_user(member)))), AuthzErr::Forbidden, "a member");
    assert_eq!(refused(w.authz_cmd(install, on(OPS))), AuthzErr::Forbidden, "the operator is no site admin");
    assert_eq!(refused(w.authz_cmd(install, put(member, mona, profile("e1", "mona", true)))), AuthzErr::Forbidden);
    w.authz_cmd(install, on(as_user(admin))).unwrap();
    assert!(w.authz(install).fresh_leader().scim().on);
    // Another owner's chain never holds SCIM, even from an admin of it.
    let other = acct(0, 9, 7);
    w.authz_cmd(other, AuthzCmd { cred: OPS, op: AuthzOp::Open { kind: AccountKind::Org, enterprise: None } }).unwrap();
    let op = AuthzOp::SetMember { user: UserId(admin), role: Some(OrgRole::Admin) };
    w.authz_cmd(other, AuthzCmd { cred: OPS, op }).unwrap();
    assert_eq!(refused(w.authz_cmd(other, on(as_user(admin)))), AuthzErr::NotInstall);
    // Off again: rows stay, writes stop.
    w.authz_cmd(install, put(admin, mona, profile("e1", "mona", true))).unwrap();
    w.authz_cmd(install, AuthzCmd { cred: as_user(admin), op: AuthzOp::SetScim { on: false } }).unwrap();
    let f: AuthzFold = w.authz(install).fresh_leader();
    assert!(!f.scim().on && f.scim().active(mona));
    assert!(!f.scim().manages(mona), "with SCIM off a site admin manages the user again");
    assert_eq!(refused(w.authz_cmd(install, put(admin, mona, profile("e1", "mona", false)))), AuthzErr::ScimOff);
}

/// A row is created, deactivated and reactivated in place; a second account cannot take its `externalId`; a hard
/// deprovision drops it for good, and a repeat writes nothing.
#[test]
fn provision_deactivate_reactivate_and_hard_delete_keep_one_row_per_account() {
    let mut w = World::default();
    let (admin, member, mona, hubot) = (acct(0, 2, 1), acct(0, 2, 2), acct(0, 2, 3), acct(0, 2, 4));
    let install = install(&mut w, admin, member);
    w.authz_cmd(install, AuthzCmd { cred: as_user(admin), op: AuthzOp::SetInstanceAuth(saml()) }).unwrap();
    w.authz_cmd(install, AuthzCmd { cred: as_user(admin), op: AuthzOp::SetScim { on: true } }).unwrap();

    w.authz_cmd(install, put(admin, mona, profile("e1", "mona", true))).unwrap();
    let created = w.authz(install).fresh_leader().scim().users[&mona].created;
    // The same profile again writes no event.
    let before = w.authz(install).committed_events(common::A).len();
    w.authz_cmd(install, put(admin, mona, profile("e1", "mona", true))).unwrap();
    assert_eq!(w.authz(install).committed_events(common::A).len(), before);
    // Another account cannot hold the same externalId; the holder can keep it while it changes the rest.
    assert_eq!(refused(w.authz_cmd(install, put(admin, hubot, profile("e1", "hubot", true)))), AuthzErr::ScimTaken);
    w.authz_cmd(install, put(admin, hubot, profile("e2", "hubot", true))).unwrap();

    // Soft deprovision and reactivation keep the row and its `created`.
    w.authz_cmd(install, put(admin, mona, profile("e1", "mona", false))).unwrap();
    let f: AuthzFold = w.authz(install).fresh_leader();
    assert!(!f.scim().active(mona) && f.scim().manages(mona));
    assert_eq!(f.scim().users[&mona].created, created);
    w.authz_cmd(install, put(admin, mona, profile("e1", "mona", true))).unwrap();
    assert!(w.authz(install).fresh_leader().scim().active(mona));

    // A row too long, or without an externalId, is refused.
    let mut long = profile("e3", "x", true);
    long.user_name = "x".repeat(graftyard_identity::scim::SCIM_FIELD_MAX + 1).into();
    assert_eq!(refused(w.authz_cmd(install, put(admin, acct(0, 2, 5), long))), AuthzErr::BadRecord);
    assert_eq!(refused(w.authz_cmd(install, put(admin, acct(0, 2, 5), profile(" ", "x", true)))), AuthzErr::BadRecord);

    // Hard deprovision: the row is gone, the account is never provisioned again, and a repeat writes nothing.
    let delete = AuthzCmd { cred: as_user(admin), op: AuthzOp::ScimHardDelete { account: mona } };
    let acked = w.authz_cmd(install, delete.clone()).unwrap();
    {
        let g = w.authz(install);
        let e = g.m(g.leader().unwrap()).entry_at(acked.index).unwrap();
        let EntryBody::Events(evs) = &e.body else { panic!("no events") };
        assert_eq!(
            evs.as_slice(),
            [AuthzEvent::ScimUser { account: mona, row: None }, AuthzEvent::ScimDeleted { account: mona }]
        );
    }
    let f: AuthzFold = w.authz(install).fresh_leader();
    assert!(!f.scim().users.contains_key(&mona) && f.scim().deleted.contains(&mona) && f.scim().manages(mona));
    assert_eq!(refused(w.authz_cmd(install, put(admin, mona, profile("e1", "mona", true)))), AuthzErr::ScimGone);
    let before = w.authz(install).committed_events(common::A).len();
    w.authz_cmd(install, delete).unwrap();
    assert_eq!(w.authz(install).committed_events(common::A).len(), before, "a second delete writes nothing");
    let none = AuthzCmd { cred: as_user(admin), op: AuthzOp::ScimHardDelete { account: acct(0, 2, 9) } };
    assert_eq!(refused(w.authz_cmd(install, none)), AuthzErr::NoRecord);
    // The freed externalId may go to another account.
    w.authz_cmd(install, put(admin, acct(0, 2, 6), profile("e1", "mona2", true))).unwrap();
}

/// Every SCIM entry, refusals included, verifies on a fresh follower that replays the log from its start, and the
/// follower's fold matches the leader's.
#[test]
fn committed_scim_history_verifies_on_a_fresh_follower() {
    let mut w = World::default();
    let (admin, member, mona, hubot) = (acct(0, 2, 1), acct(0, 2, 2), acct(0, 2, 3), acct(0, 2, 4));
    let install = install(&mut w, admin, member);
    w.authz_cmd(install, AuthzCmd { cred: as_user(admin), op: AuthzOp::SetInstanceAuth(saml()) }).unwrap();
    let _ = w.authz_cmd(install, put(admin, mona, profile("e1", "mona", true)));
    w.authz_cmd(install, AuthzCmd { cred: as_user(admin), op: AuthzOp::SetScim { on: true } }).unwrap();
    w.authz_cmd(install, put(admin, mona, profile("e1", "mona", true))).unwrap();
    let _ = w.authz_cmd(install, put(admin, hubot, profile("e1", "hubot", true)));
    w.authz_cmd(install, put(admin, mona, profile("e1", "mona", false))).unwrap();
    w.authz_cmd(install, AuthzCmd { cred: as_user(admin), op: AuthzOp::ScimHardDelete { account: mona } }).unwrap();
    let _ = w.authz_cmd(install, put(admin, mona, profile("e1", "mona", true)));
    w.authz_cmd(install, put(admin, hubot, profile("e1", "hubot", true))).unwrap();

    let g = w.authz(install);
    let m = g.m(g.leader().unwrap());
    let reads = g.reads.clone();
    let mut fold = graftyard_raft::GroupFold::new(AuthzFold::new(install));
    assert_eq!(m.log_base().index.0, 0, "the whole log is in memory");
    let mut v26 = Vec::new();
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
        if e.format == graftyard_identity::AUTHZ_FORMAT_V26 {
            v26.push(matches!(&e.body, EntryBody::Events(evs) if !evs.is_empty()));
        }
    }
    // Off-refusal, on, put, the taken refusal, deactivate, hard delete, the gone refusal, hubot's put.
    assert_eq!(v26, [false, true, true, false, true, true, false, true]);
    let leader: AuthzFold = w.authz(install).fresh_leader();
    assert_eq!(fold.fold, leader);
    assert!(leader.scim().deleted.contains(&mona) && leader.scim().active(hubot));
}

/// The fold's bytes: a fold that never held a SCIM row keeps 0x12.25's bytes, and one that did reads back whole.
#[test]
fn a_fold_without_scim_rows_keeps_its_bytes_and_one_with_them_round_trips() {
    use graftyard_raft::Fold;
    let mut f = AuthzFold::new(install_account());
    f.apply(&AuthzEvent::Opened { kind: AccountKind::Org, enterprise: None });
    let plain = postcard::to_allocvec(&f).unwrap();
    f.apply(&AuthzEvent::Scim { on: false });
    assert_eq!(postcard::to_allocvec(&f).unwrap(), plain, "a default row adds no trailing part");
    let mona = acct(0, 2, 3);
    let row = graftyard_identity::scim::ScimUser {
        profile: profile("e1", "mona", true),
        created: Timestamp(5),
        modified: Timestamp(6),
    };
    f.apply(&AuthzEvent::Scim { on: true });
    f.apply(&AuthzEvent::ScimUser { account: mona, row: Some(row) });
    let bytes = postcard::to_allocvec(&f).unwrap();
    assert_ne!(bytes, plain);
    let back: AuthzFold = postcard::from_bytes(&bytes).unwrap();
    assert_eq!(back, f);
    assert!(back.scim().on && back.scim().active(mona));
}

/// A follower refuses the SCIM events a leader that skipped `decide`'s rules would commit: a row for an account
/// hard-deprovisioned before, an `externalId` another row holds, and any SCIM event off the install's chain.
#[test]
fn a_follower_refuses_scim_rows_decide_would_have_refused() {
    use graftyard_raft::{Fold, Scratch};
    let (mona, hubot) = (acct(0, 2, 3), acct(0, 2, 4));
    let row = |external: &str, user: &str| graftyard_identity::scim::ScimUser {
        profile: profile(external, user, true),
        created: Timestamp(1),
        modified: Timestamp(1),
    };
    let mut f = AuthzFold::new(install_account());
    f.apply(&AuthzEvent::Opened { kind: AccountKind::Org, enterprise: None });
    f.apply(&AuthzEvent::Scim { on: true });
    f.apply(&AuthzEvent::ScimUser { account: hubot, row: Some(row("e2", "hubot")) });
    f.apply(&AuthzEvent::ScimDeleted { account: mona });
    let s = f.scratch();
    assert!(s.check(&AuthzEvent::ScimUser { account: mona, row: Some(row("e1", "mona")) }).is_err(), "hard-deleted");
    assert!(s.check(&AuthzEvent::ScimUser { account: acct(0, 2, 5), row: Some(row("e2", "x")) }).is_err(), "taken");
    assert!(s.check(&AuthzEvent::ScimUser { account: hubot, row: Some(row("e2", "hubot2")) }).is_ok(), "its own");
    assert!(s.check(&AuthzEvent::ScimUser { account: mona, row: None }).is_ok(), "a drop is never refused");
    let other = AuthzFold::new(acct(0, 9, 7));
    assert!(other.scratch().check(&AuthzEvent::Scim { on: true }).is_err(), "off the install's chain");
}

/// `scim:enterprise` is bit 39 below `NAMED`; it grants only itself, and `admin:enterprise` does not include it.
#[test]
fn scim_enterprise_is_bit_39_and_grants_only_itself() {
    assert_eq!(ScopeSet::NAMES[39], "scim:enterprise");
    let s = ScopeSet::parse(["scim:enterprise"]);
    assert_eq!(s.0 & !ScopeSet::NAMED, 1 << 39);
    assert!(s.allows(&["scim:enterprise"]) && !s.allows(&["admin:enterprise"]) && !s.allows(&["repo"]));
    assert!(!ScopeSet::parse(["admin:enterprise"]).allows(&["scim:enterprise"]));
    assert_eq!(s.header(), "scim:enterprise");
}
