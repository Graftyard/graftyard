//! M3-WP3's identity gates on real `graftyard_raft::Member`s (`build/BUILD-PLAN.md`, M3-WP3): org invitations and
//! teams (BF-34's `Authz` half), `InstanceAuth` (BF-36), and the account checks every write reads (BF-3). Every
//! dependency is read through `fresh` on its own group, as the leader's host does once per entry.

mod common;

use common::acct;
use common::world::{FreshLeader, OPS, World};
use graftyard_identity::{
    AccountKind, AuthzCmd, AuthzErr, AuthzFold, AuthzOp, AuthzOut, AuthzRead, IdBlock, InstanceAuth, InvitationId,
    Invitee, NameKey, NamesCmd, NamesOp, OidcConfig, OidcWithConfig, OrgRole, SignInMethod, Url, UserId, account_shard,
};
use graftyard_raft::CommitError;
use graftyard_types::{AccountId, ChainId, CredentialShard, DbId, Digest, Timestamp};
use smallvec::smallvec;

fn refused<O: std::fmt::Debug, E: std::fmt::Debug>(r: Result<graftyard_raft::Acked<O>, CommitError<E>>) -> E {
    match r {
        Err(CommitError::Refused { err, .. }) => err,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

/// A user acting with no token row: commands that name only the account read just its `Account` row.
fn as_user(u: AccountId) -> CredentialShard {
    CredentialShard { account: Some(u), key: None }
}

fn account(w: &mut World, u: AccountId) {
    let op = NamesOp::PutAccount { id: u, suspended: false, sessions_not_before: Timestamp(0) };
    w.names_cmd(ChainId::Names(account_shard(u)), NamesCmd { cred: OPS, op }).unwrap();
}

/// An opened org with an id block, an admin, and every account's row.
fn org(w: &mut World, owner: AccountId, admin: AccountId) {
    w.authz_cmd(owner, AuthzCmd { cred: OPS, op: AuthzOp::Open { kind: AccountKind::Org, enterprise: None } }).unwrap();
    let g = w.authz(owner);
    let l = g.leader().unwrap();
    g.id_block(l, IdBlock::whole(0, 40).unwrap()).unwrap();
    g.settle(&mut |c| panic!("{c}"));
    w.authz_cmd(
        owner,
        AuthzCmd { cred: OPS, op: AuthzOp::SetMember { user: UserId(admin), role: Some(OrgRole::Admin) } },
    )
    .unwrap();
    account(w, admin);
}

fn invite(
    w: &mut World,
    owner: AccountId,
    admin: AccountId,
    invitee: Invitee,
    teams: &[graftyard_identity::TeamId],
) -> InvitationId {
    let op = AuthzOp::Invite { invitee, role: OrgRole::Member, teams: teams.iter().copied().collect() };
    match w.authz_cmd(owner, AuthzCmd { cred: as_user(admin), op }).unwrap().out {
        AuthzOut::Invitation(id) => id,
        o => panic!("{o:?}"),
    }
}

/// BF-34, the org half: accepting grants membership and the invitation's teams in the same entry as `Accepted`;
/// declining grants nothing; a lapsed, answered, or someone else's invitation cannot be accepted; an email invitation
/// is accepted only by the account holding the email on `Names`.
#[test]
fn an_org_invitation_accepted_grants_in_one_entry_and_declined_grants_nothing() {
    let mut w = World::default();
    let (owner, admin, alice, bob, carol) = (acct(0, 9, 1), acct(0, 2, 1), acct(0, 2, 2), acct(0, 2, 3), acct(0, 2, 4));
    org(&mut w, owner, admin);
    for u in [alice, bob, carol] {
        account(&mut w, u);
    }
    let team = match w
        .authz_cmd(owner, AuthzCmd { cred: as_user(admin), op: AuthzOp::CreateTeam { name: "core".into() } })
        .unwrap()
        .out
    {
        AuthzOut::Team(t) => t,
        o => panic!("{o:?}"),
    };
    // A non-member cannot join a team directly.
    let join = AuthzOp::SetTeamMember { team, user: UserId(alice), on: true };
    assert_eq!(refused(w.authz_cmd(owner, AuthzCmd { cred: as_user(admin), op: join })), AuthzErr::NotAMember);
    let ia = invite(&mut w, owner, admin, Invitee::User(UserId(alice)), &[team]);
    let ib = invite(&mut w, owner, admin, Invitee::User(UserId(bob)), &[team]);
    // Only the invitee accepts; an admin cannot accept for them.
    assert_eq!(
        refused(w.authz_cmd(owner, AuthzCmd { cred: as_user(bob), op: AuthzOp::Accept { id: ia } })),
        AuthzErr::Forbidden
    );
    assert_eq!(
        refused(w.authz_cmd(owner, AuthzCmd { cred: as_user(admin), op: AuthzOp::Accept { id: ia } })),
        AuthzErr::Forbidden
    );
    let acked = w.authz_cmd(owner, AuthzCmd { cred: as_user(alice), op: AuthzOp::Accept { id: ia } }).unwrap();
    // The acceptance, the membership, and the team membership are one entry.
    let g = w.authz(owner);
    let l = g.leader().unwrap();
    let evs = g.committed_events(l);
    let tail: Vec<_> = evs[evs.len() - 3..].to_vec();
    assert!(
        matches!(
            tail[0],
            graftyard_identity::AuthzEvent::Invitation(graftyard_identity::InvitationEvent::Accepted { .. })
        ),
        "{tail:?}"
    );
    assert!(matches!(tail[1], graftyard_identity::AuthzEvent::Member { role: Some(OrgRole::Member), .. }));
    assert!(matches!(
        tail[2],
        graftyard_identity::AuthzEvent::Team(graftyard_identity::TeamEvent::Member { on: true, .. })
    ));
    let entry = g.m(l).entry_at(acked.index).unwrap();
    assert!(matches!(&entry.body, graftyard_raft::EntryBody::Events(e) if e.len() == 3), "one entry holds all three");
    w.authz_cmd(owner, AuthzCmd { cred: as_user(bob), op: AuthzOp::Decline { id: ib } }).unwrap();
    let a: AuthzFold = w.authz(owner).fresh_leader();
    assert_eq!(a.role(UserId(alice)), Some(OrgRole::Member));
    assert!(a.org().teams[&team].members.contains(&UserId(alice)));
    assert_eq!(a.role(UserId(bob)), None, "declining grants nothing");
    assert!(!a.org().teams[&team].members.contains(&UserId(bob)));
    // Answered invitations are gone.
    for (u, id) in [(alice, ia), (bob, ib)] {
        assert_eq!(
            refused(w.authz_cmd(owner, AuthzCmd { cred: as_user(u), op: AuthzOp::Accept { id } })),
            AuthzErr::NoInvitation
        );
    }
    // An invitation lapses at 7 days with no command.
    let ic = invite(&mut w, owner, admin, Invitee::User(UserId(carol)), &[]);
    w.authz(owner).advance(graftyard_identity::INVITATION_TTL.as_millis() as u64 + 1);
    assert_eq!(
        refused(w.authz_cmd(owner, AuthzCmd { cred: as_user(carol), op: AuthzOp::Accept { id: ic } })),
        AuthzErr::NoInvitation
    );
    // A member is not invited again.
    let again = AuthzOp::Invite { invitee: Invitee::User(UserId(alice)), role: OrgRole::Member, teams: smallvec![] };
    assert_eq!(refused(w.authz_cmd(owner, AuthzCmd { cred: as_user(admin), op: again })), AuthzErr::AlreadyMember);
    // An email invitation: only the holder of the email on `Names` accepts.
    let email = Digest([5; 32]);
    let claim = NamesOp::ClaimEmail { email, account: carol };
    w.names_on(NameKey::Email(email), claim).unwrap();
    let ie = invite(&mut w, owner, admin, Invitee::Email(email), &[]);
    assert_eq!(
        refused(w.authz_cmd(owner, AuthzCmd { cred: as_user(bob), op: AuthzOp::Accept { id: ie } })),
        AuthzErr::Forbidden
    );
    w.authz_cmd(owner, AuthzCmd { cred: as_user(carol), op: AuthzOp::Accept { id: ie } }).unwrap();
    assert_eq!(w.authz(owner).fresh_leader().role(UserId(carol)), Some(OrgRole::Member));
}

/// The install's own `Authz` chain: the install account is cell block 0's, as the CLI's `install_account`.
fn install_account() -> AccountId {
    AccountId(DbId::pack(0, 0, 1).unwrap())
}

/// BF-36: a site admin switches `InstanceAuth` from Builtin to OIDC, and the next sign-in method is OIDC; a non-admin,
/// the operator, and any other owner's chain are refused.
#[test]
fn only_a_site_admin_writes_instance_auth_and_the_next_sign_in_follows_it() {
    let mut w = World::default();
    let install = install_account();
    let (admin, user) = (acct(0, 2, 1), acct(0, 2, 2));
    org(&mut w, install, admin);
    account(&mut w, user);
    w.authz_cmd(
        install,
        AuthzCmd { cred: OPS, op: AuthzOp::SetMember { user: UserId(user), role: Some(OrgRole::Member) } },
    )
    .unwrap();
    let before: AuthzFold = w.authz(install).fresh_leader();
    assert_eq!(before.instance_auth(), InstanceAuth::Builtin);
    assert!(before.instance_auth().admits(SignInMethod::Password));
    let oidc = oidc_with("https://idp.example/", "graftyard");
    let set = |cred| AuthzCmd { cred, op: AuthzOp::SetInstanceAuth(oidc.clone()) };
    assert_eq!(refused(w.authz_cmd(install, set(as_user(user)))), AuthzErr::Forbidden, "a member, not an admin");
    assert_eq!(refused(w.authz_cmd(install, set(OPS))), AuthzErr::Forbidden, "the operator is not a site admin");
    w.authz_cmd(install, set(as_user(admin))).unwrap();
    let after: AuthzFold = w.authz(install).fresh_leader();
    assert_eq!(after.instance_auth().method(), SignInMethod::Oidc);
    assert!(!after.instance_auth().admits(SignInMethod::Password), "a password sign-in is refused");
    assert!(after.instance_auth().admits(SignInMethod::Link), "the bootstrap link still works");
    // Another owner's chain never holds it, even from its own admin.
    let other = acct(0, 9, 7);
    org(&mut w, other, admin);
    assert_eq!(refused(w.authz_cmd(other, set(as_user(admin)))), AuthzErr::NotInstall);
}

/// An OIDC config as the edge sends it from Authz 0x12.29: the client secret `Wrapped` by `graft-ops` (F57).
fn oidc_with(issuer: &str, client: &str) -> InstanceAuth {
    let secret = graftyard_identity::sealed::Wrapped { slot: 0, nonce: [7; 12], ciphertext: vec![9; 28].into() };
    InstanceAuth::OidcWith(OidcWithConfig { issuer: Url(issuer.into()), client: client.into(), secret })
}

/// F57: a site admin's OIDC config with its client secret in the clear (`Oidc`) is refused `BadRecord`, and the
/// wrapped one (`OidcWith`, 0x12.29) commits, so no new entry puts a plaintext secret on the install's chain. A bare
/// `Oidc` committed before the refusal still passes a follower's `check` and applies, and every entry of the chain,
/// that one replayed into its fold, verifies on a fresh follower: the refusal is `decide`'s only, its activation the
/// format (`AGENTS.md`, "Conventions").
#[test]
fn a_plaintext_oidc_secret_is_refused_and_one_committed_before_still_replays() {
    use graftyard_identity::{AUTHZ_FORMAT_V29, AuthzEvent};
    use graftyard_raft::{Command as _, Fold as _, Scratch as _};
    let mut w = World::default();
    let install = install_account();
    let admin = acct(0, 2, 1);
    org(&mut w, install, admin);
    let plain = InstanceAuth::Oidc(OidcConfig {
        issuer: Url("https://idp.example/".into()),
        client: "graftyard".into(),
        secret: b"the-client-secret".to_vec().into(),
    });
    let set = |a: &InstanceAuth| AuthzCmd { cred: as_user(admin), op: AuthzOp::SetInstanceAuth(a.clone()) };
    assert_eq!(set(&plain).format(), graftyard_identity::AUTHZ_FORMAT_V2, "a bare Oidc keeps its old format");
    assert_eq!(refused(w.authz_cmd(install, set(&plain))), AuthzErr::BadRecord);
    let wrapped = oidc_with("https://idp.example/", "graftyard");
    assert_eq!(set(&wrapped).format(), AUTHZ_FORMAT_V29);
    w.authz_cmd(install, set(&wrapped)).unwrap();
    let leader: AuthzFold = w.authz(install).fresh_leader();
    assert_eq!(leader.instance_auth(), wrapped);
    assert_eq!(leader.instance_auth().method(), SignInMethod::Oidc);
    let bytes = graftyard_raft::codec::to_bytes(&leader);
    assert!(!bytes.windows(17).any(|b| b == b"the-client-secret"), "no plaintext secret in the fold");

    // Every committed entry, the refusal's included, verifies on a fresh follower that replays the log from its start.
    let g = w.authz(install);
    let m = g.m(g.leader().unwrap());
    let reads = g.reads.clone();
    let mut fold = graftyard_raft::GroupFold::new(AuthzFold::new(install));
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
    assert_eq!(fold.fold, leader);

    // A bare `Oidc` an older leader committed: a follower of this release checks and applies it as before.
    let mut f = leader.clone();
    let ev = AuthzEvent::InstanceAuth(plain.clone());
    assert!(f.scratch().check(&ev).is_ok(), "a follower refuses a committed bare Oidc");
    f.apply(&ev);
    assert_eq!(f.instance_auth(), plain);
}

/// The `Account` row is read on every write: a web session issued before `sessions_not_before` is refused (sign out
/// everywhere), and a suspended account is refused whatever its credential, on the next entry after the change.
#[test]
fn every_write_reads_the_account_row_for_suspension_and_sign_out_everywhere() {
    use graftyard_identity::{Credential, CredentialRefusal, Principal, ScopeSet, WebSessionId};
    use graftyard_types::Ulid;
    let mut w = World::default();
    let (owner, admin) = (acct(0, 9, 1), acct(0, 2, 1));
    org(&mut w, owner, admin);
    let session = |at: u64| Principal {
        actor: graftyard_identity::Actor::User(UserId(admin)),
        scopes: ScopeSet(0),
        credential: Credential::Session(WebSessionId(Ulid::new(Timestamp(at), [3; 10]))),
        sso_orgs: Default::default(),
    };
    let team = |p: &Principal| AuthzCmd { cred: p.credential_shard(), op: AuthzOp::CreateTeam { name: "t".into() } };
    w.authz_cmd(owner, team(&session(5_000))).unwrap();
    // Sign out everywhere: every session issued before the new time is refused, a later one passes.
    let put = |suspended, nb| NamesOp::PutAccount { id: admin, suspended, sessions_not_before: Timestamp(nb) };
    w.names_cmd(ChainId::Names(account_shard(admin)), NamesCmd { cred: OPS, op: put(false, 6_000) }).unwrap();
    let r = refused(w.authz_cmd(owner, team(&session(5_000))));
    assert_eq!(r, AuthzErr::Unauthorized(CredentialRefusal::SignedOut));
    w.authz_cmd(owner, team(&session(6_000))).unwrap();
    // Suspension refuses the newer session too.
    w.names_cmd(ChainId::Names(account_shard(admin)), NamesCmd { cred: OPS, op: put(true, 6_000) }).unwrap();
    let r = refused(w.authz_cmd(owner, team(&session(7_000))));
    assert_eq!(r, AuthzErr::Unauthorized(CredentialRefusal::Suspended(admin)));
}

// ---- the `Identity` chain ----

use graftyard_identity::finish::{self, Step};
use graftyard_identity::{
    AccountCapture, CredentialRef, Fingerprint, IdentityCmd, IdentityErr, IdentityFold, IdentityOp, Login, ScopeSet,
    TokenKind, TokensCmd, TokensOp, WebSessionId, fingerprint_shard,
};

fn created(w: &mut World, u: AccountId, l: &str) {
    let c = AccountCapture { login: Login::parse(l).unwrap(), kind: AccountKind::User, created: Timestamp(1) };
    w.identity_cmd(u, IdentityCmd { cred: OPS, op: IdentityOp::Create(c) }).unwrap();
}

/// What the edge does for a new credential: commit it on `Tokens`, the commit point, then append the `Identity` side
/// right away. `kill` drops the edge after the first commit, as an edge that dies between them.
fn new_credential(w: &mut World, u: AccountId, c: CredentialRef, kill: bool) {
    let op = match c {
        CredentialRef::Token { hash, kind } => {
            TokensOp::Store { hash, kind, account: u, scopes: ScopeSet(1), expires: None }
        }
        CredentialRef::SshKey(fingerprint) => TokensOp::AddSshKey { fingerprint, account: u, repo: None },
    };
    w.tokens_cmd(TokensCmd { cred: as_user(u), op }).unwrap();
    if !kill {
        let add = IdentityOp::AddCredential { credential: c, title: "laptop".into() };
        w.identity_cmd(u, IdentityCmd { cred: as_user(u), op: add }).unwrap();
    }
}

fn listed(w: &mut World, u: AccountId) -> Vec<CredentialRef> {
    let f: IdentityFold = w.identity(u).fresh_leader();
    f.credentials.keys().copied().collect()
}

/// BF-35: a new SSH key and PAT are listed at once, with no `Audit` consumer, 100 of 100. The listing reads the
/// `Identity` fold through `fresh`, right after the edge's two commits.
#[test]
fn a_new_ssh_key_and_pat_are_listed_at_once_without_the_audit_consumer() {
    let mut w = World::default();
    let u = acct(0, 2, 1);
    account(&mut w, u);
    created(&mut w, u, "alice");
    let mut seen = 0;
    for i in 0..100u32 {
        let mut h = [0u8; 32];
        h[..4].copy_from_slice(&i.to_be_bytes());
        h[4] = 0xaa;
        let pat = CredentialRef::Token { hash: h, kind: TokenKind::Pat };
        let mut f = [0u8; 32];
        f[..4].copy_from_slice(&i.to_be_bytes());
        f[4] = 0xbb;
        let key = CredentialRef::SshKey(Fingerprint(f));
        new_credential(&mut w, u, key, false);
        new_credential(&mut w, u, pat, false);
        let l = listed(&mut w, u);
        if l.contains(&key) && l.contains(&pat) {
            seen += 1;
        }
    }
    assert_eq!(seen, 100, "listed at once");
}

/// The `Identity` side is refused for a credential that did not commit on `Tokens`, or belongs to someone else; an
/// edge that died between the commits leaves it to the `Audit` finisher, which lists it and later drops it once
/// revoked. A live credential is never dropped.
#[test]
fn audit_finishes_a_credential_nobody_listed_and_only_a_committed_one_is_listed() {
    let mut w = World::default();
    let (u, v) = (acct(0, 2, 1), acct(0, 2, 2));
    for (a, l) in [(u, "alice"), (v, "bob")] {
        account(&mut w, a);
        created(&mut w, a, l);
    }
    let ghost = CredentialRef::Token { hash: [9; 32], kind: TokenKind::Pat };
    let add = |c| IdentityCmd { cred: as_user(u), op: IdentityOp::AddCredential { credential: c, title: "x".into() } };
    assert_eq!(refused(w.identity_cmd(u, add(ghost))), IdentityErr::NotCommitted, "no Tokens row");
    let bobs = CredentialRef::SshKey(Fingerprint([4; 32]));
    new_credential(&mut w, v, bobs, false);
    assert_eq!(refused(w.identity_cmd(u, add(bobs))), IdentityErr::NotCommitted, "another account's key");
    // The edge dies after the Tokens commit: nothing lists the PAT until the finisher runs.
    let pat = CredentialRef::Token { hash: [7; 32], kind: TokenKind::Pat };
    new_credential(&mut w, u, pat, true);
    assert!(!listed(&mut w, u).contains(&pat));
    let finish = |w: &mut World| {
        let tokens = w.tokens(pat.shard()).fresh_leader();
        let id = w.identity(u).fresh_leader();
        finish::credential(u, pat, "Pat", &tokens, &id)
    };
    let step = finish(&mut w).expect("owed");
    assert!(matches!(step, Step::Identity(..)));
    w.step(step);
    assert!(listed(&mut w, u).contains(&pat));
    assert_eq!(finish(&mut w), None, "nothing owed twice");
    // A live credential is never dropped; once revoked, the finisher drops it.
    let drop = IdentityCmd { cred: OPS, op: IdentityOp::RemoveCredential { credential: pat } };
    assert_eq!(refused(w.identity_cmd(u, drop.clone())), IdentityErr::Forbidden);
    w.tokens_cmd(TokensCmd { cred: as_user(u), op: TokensOp::Revoke { hash: [7; 32] } }).unwrap();
    let step = finish(&mut w).expect("owed");
    w.step(step);
    assert!(!listed(&mut w, u).contains(&pat));
    assert_eq!(fingerprint_shard(&Fingerprint([4; 32])), bobs.shard());
}

/// BF-36's sign-in half: the next sign-in after the switch uses OIDC, a password sign-in is refused, the bootstrap
/// link still works, and a suspended account starts no session.
#[test]
fn a_sign_in_takes_only_the_method_instance_auth_names() {
    use graftyard_types::Ulid;
    let mut w = World::default();
    let install = install_account();
    let admin = acct(0, 2, 1);
    org(&mut w, install, admin);
    created(&mut w, admin, "admin");
    let sign_in = |n: u8, method| IdentityCmd {
        cred: OPS,
        op: IdentityOp::SignIn { id: WebSessionId(Ulid::new(Timestamp(9_000), [n; 10])), method, install },
    };
    w.identity_cmd(admin, sign_in(1, SignInMethod::Password)).unwrap();
    let oidc = oidc_with("https://idp/", "g");
    w.authz_cmd(install, AuthzCmd { cred: as_user(admin), op: AuthzOp::SetInstanceAuth(oidc) }).unwrap();
    assert_eq!(refused(w.identity_cmd(admin, sign_in(2, SignInMethod::Password))), IdentityErr::WrongMethod);
    w.identity_cmd(admin, sign_in(3, SignInMethod::Oidc)).unwrap();
    w.identity_cmd(admin, sign_in(4, SignInMethod::Link)).unwrap();
    let f: IdentityFold = w.identity(admin).fresh_leader();
    assert_eq!(f.sessions.len(), 3);
    // A sign-in naming another owner's chain as the install's is refused.
    let other = IdentityCmd {
        cred: OPS,
        op: IdentityOp::SignIn {
            id: WebSessionId(Ulid::new(Timestamp(9_000), [5; 10])),
            method: SignInMethod::Oidc,
            install: acct(0, 9, 1),
        },
    };
    assert_eq!(refused(w.identity_cmd(admin, other)), IdentityErr::NotInstall);
    let put = NamesOp::PutAccount { id: admin, suspended: true, sessions_not_before: Timestamp(0) };
    w.names_cmd(ChainId::Names(account_shard(admin)), NamesCmd { cred: OPS, op: put }).unwrap();
    assert_eq!(refused(w.identity_cmd(admin, sign_in(6, SignInMethod::Oidc))), IdentityErr::Suspended);
}

/// BF-3's key half: one SSH key added from two edges at once gets one owner, whether both commands land in one entry
/// or in two, 100 keys each way; a follower's check refuses a second owner's row.
#[test]
fn one_ssh_key_added_from_two_edges_at_once_gets_one_owner() {
    use graftyard_identity::{TokensErr, TokensEvent, TokensRead};
    use graftyard_raft::{Fold, Scratch};
    let mut w = World::default();
    let (u, v) = (acct(0, 2, 1), acct(0, 2, 2));
    account(&mut w, u);
    account(&mut w, v);
    let mut owners = 0;
    for i in 0..200u32 {
        let mut f = [0u8; 32];
        f[..4].copy_from_slice(&i.to_be_bytes());
        f[4] = 0xcc;
        let fp = Fingerprint(f);
        let add =
            |a| TokensCmd { cred: as_user(a), op: TokensOp::AddSshKey { fingerprint: fp, account: a, repo: None } };
        let shard = fingerprint_shard(&fp);
        w.tokens(shard);
        let mut g = w.tokens.remove(&shard.0).unwrap();
        let l = g.leader().unwrap();
        let (x, y) = (w.id(), w.id());
        let a = g.commit(l, x, add(u)).unwrap();
        // Odd keys: the first edge's command commits before the second arrives, so they land in two entries.
        if i % 2 == 1 {
            g.settle(&mut |c| w.read(c));
        }
        let b = g.commit(l, y, add(v)).unwrap();
        g.settle(&mut |c| w.read(c));
        let (ra, rb) = (g.result(a.ticket).unwrap().clone(), g.result(b.ticket).unwrap().clone());
        assert!(ra.is_ok(), "{ra:?}");
        assert_eq!(refused(rb), TokensErr::KeyTaken { by: u });
        let fold = g.fresh_leader();
        assert_eq!(fold.ssh_key(&fp).map(|r| r.account), Some(u));
        let second = TokensEvent::SshKey { fingerprint: fp, account: v, repo: None };
        assert!(fold.scratch().check(&second).is_err(), "a follower refuses a second owner");
        for s in common::SITES {
            let n = g
                .committed_events(s)
                .iter()
                .filter(|e| matches!(e, TokensEvent::SshKey { fingerprint, .. } if *fingerprint == fp))
                .count();
            assert_eq!(n, 1, "one row on {s:?}");
        }
        w.tokens.insert(shard.0, g);
        owners += 1;
    }
    assert_eq!(owners, 200);
}

// ---- BF-30: transfer and enterprise change ----

use graftyard_identity::finish::{Transfer, TransferStep, TransferView};
use graftyard_identity::{NamesRead, RepoName};
use graftyard_types::{PlacementName, PlacementRecord, SiteId};

fn placed(w: &mut World, owner: AccountId, sites: [u8; 3]) -> PlacementRecord {
    placed_as(w, owner, PlacementName::Tri, sites)
}

fn placed_as(w: &mut World, owner: AccountId, name: PlacementName, sites: [u8; 3]) -> PlacementRecord {
    let record = PlacementRecord {
        name,
        sites: sites.iter().map(|s| SiteId(*s)).collect(),
        home: SiteId(sites[0]),
        generation: 1,
        moving_from: None,
        at: Timestamp(1),
    };
    let op = NamesOp::InitPlacement { owner, record: record.clone() };
    w.names_cmd(ChainId::Names(account_shard(owner)), NamesCmd { cred: OPS, op }).unwrap();
    record
}

fn placement(w: &mut World, owner: AccountId) -> PlacementRecord {
    w.names(ChainId::Names(account_shard(owner))).fresh_leader().placement(owner).cloned().expect("a record")
}

/// BF-30: a repository moves from org `alpha` (enterprise E1) to org `beta` (enterprise E2), on another placement or
/// the same one, by the finisher's plan with every step submitted twice, as a racing edge and the finisher would.
/// After every step, every route that resolves (the old name, the new name, and `/repositories/{id}` through
/// `RepoOwner`) names a record the repository's group is in or was in, whose members answer with the group's config.
/// The repository chain's `Settings` is modelled here by its owner and enterprise; `crates/git/tests/issues.rs` checks
/// that its `deps` follow them.
#[test]
fn a_transfer_keeps_every_route_on_the_group_and_names_the_new_enterprise() {
    for other_place in [true, false] {
        let mut w = World::default();
        let (alpha, beta, admin) = (acct(0, 9, 1), acct(0, 9, 2), acct(0, 2, 1));
        let (e1, e2, e3) = (acct(0, 9, 5), acct(0, 9, 6), acct(0, 9, 7));
        org(&mut w, alpha, admin);
        org(&mut w, beta, admin);
        let p_alpha = placed(&mut w, alpha, [0, 1, 2]);
        let p_beta = placed(&mut w, beta, if other_place { [3, 4, 5] } else { [0, 1, 2] });
        for (o, e) in [(alpha, e1), (beta, e2)] {
            w.authz_cmd(o, AuthzCmd { cred: OPS, op: AuthzOp::SetEnterprise { enterprise: Some(e) } }).unwrap();
        }
        let name = RepoName::parse("tool").unwrap();
        let create = AuthzCmd { cred: as_user(admin), op: AuthzOp::CreateRepo { name: name.clone() } };
        let AuthzOut::Repo { repo, .. } = w.authz_cmd(alpha, create).unwrap().out else { panic!() };
        w.names_on(NameKey::Repo(repo), NamesOp::RepoOwner { repo, owner: alpha }).unwrap();
        // The repository chain: its `Settings` owner and enterprise, and the records its group has been in.
        let (mut owner, mut enterprise) = (alpha, Some(e1));
        let mut group = vec![p_alpha.clone()];
        // The commit point. A user who does not administer the source owner is refused.
        let outsider = acct(0, 2, 9);
        account(&mut w, outsider);
        w.authz_cmd(
            beta,
            AuthzCmd { cred: OPS, op: AuthzOp::SetMember { user: UserId(outsider), role: Some(OrgRole::Admin) } },
        )
        .unwrap();
        let reserve =
            |a| AuthzCmd { cred: as_user(a), op: AuthzOp::ReserveTransfer { name: name.clone(), repo, from: alpha } };
        assert_eq!(refused(w.authz_cmd(beta, reserve(outsider))), AuthzErr::Forbidden);
        w.authz_cmd(beta, reserve(admin)).unwrap();
        let t = Transfer { repo, from: alpha, from_key: name.key(), to: beta, to_key: name.key() };
        let routes = |w: &mut World, group: &[PlacementRecord]| -> usize {
            let (fa, fb): (AuthzFold, AuthzFold) = (w.authz(alpha).fresh_leader(), w.authz(beta).fresh_leader());
            let ro = w.names_fold(NameKey::Repo(repo)).repo_owner(repo);
            let mut n = 0;
            for (o, f, key) in [(alpha, &fa, &t.from_key), (beta, &fb, &t.to_key)] {
                if f.resolve(key).map(|(r, _)| r) == Some(repo) {
                    let rec = placement(w, o);
                    assert!(group.contains(&rec), "the name on {o:?} routes to {rec:?}, outside {group:?}");
                    n += 1;
                }
            }
            let rec = placement(w, ro.expect("a RepoOwner row"));
            assert!(group.contains(&rec), "/repositories/{{id}} routes to {rec:?}, outside {group:?}");
            n
        };
        let mut steps = Vec::new();
        for _ in 0..12 {
            assert!(routes(&mut w, &group) >= 1, "some name resolves throughout");
            let (fa, fb): (AuthzFold, AuthzFold) = (w.authz(alpha).fresh_leader(), w.authz(beta).fresh_leader());
            let ro = w.names_fold(NameKey::Repo(repo)).repo_owner(repo);
            let v = TransferView {
                from_authz: &fa,
                to_authz: &fb,
                from_placement: &p_alpha,
                to_placement: &p_beta,
                group: (&group.last().unwrap().sites, group.last().unwrap().home),
                settings_owner: owner,
                settings_enterprise: enterprise,
                repo_owner: ro,
            };
            let Some(step) = graftyard_identity::finish::transfer(&t, &v) else { break };
            steps.push(std::mem::discriminant(&step));
            match step {
                TransferStep::Move { to } => group.push(to),
                TransferStep::Settings { owner: o, enterprise: e } => (owner, enterprise) = (o, e),
                TransferStep::Step(s) => {
                    w.step(s.clone());
                    w.step(s);
                }
            }
        }
        assert_eq!(steps.len(), if other_place { 5 } else { 4 }, "move, Settings, Live, Alias, RepoOwner");
        assert_eq!(routes(&mut w, &group), 2, "both names resolve at the end");
        let (fa, fb): (AuthzFold, AuthzFold) = (w.authz(alpha).fresh_leader(), w.authz(beta).fresh_leader());
        assert_eq!(fa.resolve(&t.from_key), Some((repo, false)), "the old name redirects");
        assert_eq!(fb.resolve(&t.to_key), Some((repo, true)));
        assert_eq!((owner, enterprise), (beta, Some(e2)), "Settings names the new owner and its enterprise");
        // An org's enterprise change: only the operator submits it; its repositories then get `Settings`.
        let change = |cred| AuthzCmd { cred, op: AuthzOp::SetEnterprise { enterprise: Some(e3) } };
        assert_eq!(refused(w.authz_cmd(beta, change(as_user(admin)))), AuthzErr::Forbidden);
        w.authz_cmd(beta, change(OPS)).unwrap();
        let fb: AuthzFold = w.authz(beta).fresh_leader();
        assert_eq!(fb.enterprise(), Some(e3));
    }
}

// ---- the edge's writes: signup, sign-in, a new credential, and rename ----

/// What the edge sends, step by step, on real groups: a signup's claim then its `AccountLogin`, `Account`, and
/// `Created`; a sign-in; a new PAT's `Tokens` row then its `Identity` side; a rename's claim, release, and new
/// `AccountLogin`. The login the edge renders for the account id is read from `account_shard` alone, at every point
/// after the signup's steps, with no `LOGINS` table. Each step re-sent is a no-op, as a racing finisher's would be.
#[test]
fn the_edges_writes_keep_the_account_login_and_identity_in_step() {
    use graftyard_identity::{NamesOut, edge};
    use graftyard_types::Ulid;
    let mut w = World::default();
    let install = install_account();
    let admin = acct(0, 2, 1);
    org(&mut w, install, admin);
    let mona = Login::parse("Mona-Lisa").unwrap();
    let claim = NamesOp::ClaimLogin { login: mona.clone(), kind: AccountKind::User, account: None };
    let NamesOut::Account(a) = w.names_on(NameKey::Login(mona.key()), claim).unwrap().out else { panic!() };
    let rendered = |w: &mut World| w.names(ChainId::Names(account_shard(a))).fresh_leader().account_login(a).cloned();
    assert_eq!(rendered(&mut w), None, "before the edge's follow-ups only the finisher could render it");
    let default = common::record();
    for s in edge::after_signup(a, &mona, AccountKind::User, Timestamp(1), &default) {
        w.step(s.clone());
        // A re-sent `InitPlacement` is refused `RecordExists`, which is done; every other step is a no-op.
        if let graftyard_identity::finish::Step::Names(
            chain,
            cmd @ NamesCmd { op: NamesOp::InitPlacement { .. }, .. },
        ) = s
        {
            assert_eq!(refused(w.names_cmd(chain, cmd)), graftyard_identity::NamesErr::RecordExists);
            continue;
        }
        w.step(s);
    }
    assert_eq!(rendered(&mut w), Some(mona.clone()));
    // The new owner's chains have a record, the install account's, before anything writes to them.
    let placed = w.names(ChainId::Names(account_shard(a))).fresh_leader().placement(a).cloned();
    assert_eq!(placed, Some(default.clone()), "a new owner copies the install account's record");
    let session = WebSessionId(Ulid::new(Timestamp(9_000), [1; 10]));
    w.step(edge::sign_in(a, session, SignInMethod::Password, install));
    let f: IdentityFold = w.identity(a).fresh_leader();
    assert!(f.sessions.contains_key(&session));
    // A PAT: the `Tokens` row, then the `Identity` side right after it.
    let pat = CredentialRef::Token { hash: [0x51; 32], kind: TokenKind::Pat };
    let store =
        TokensOp::Store { hash: [0x51; 32], kind: TokenKind::Pat, account: a, scopes: ScopeSet(1), expires: None };
    w.tokens_cmd(TokensCmd { cred: as_user(a), op: store }).unwrap();
    w.step(edge::after_credential(a, as_user(a), pat, "laptop"));
    assert_eq!(listed(&mut w, a), [pat]);
    // Rename to "mona": every step, then the rendered login follows.
    let new = Login::parse("mona").unwrap();
    for s in edge::rename(a, AccountKind::User, as_user(a), &mona, &new) {
        w.step(s);
    }
    assert_eq!(rendered(&mut w), Some(new.clone()));
    // The rename's last step replayed late with the old login is refused: the old login is a former name.
    let late = NamesCmd { cred: as_user(a), op: NamesOp::SetAccountLogin { account: a, login: mona } };
    assert_eq!(refused(w.names_cmd(ChainId::Names(account_shard(a)), late)), graftyard_identity::NamesErr::NotHolder);
    assert_eq!(rendered(&mut w), Some(new));
}

/// An OpenSSH `ssh-ed25519` public key line for a 32-byte key.
fn ed25519_line(k: [u8; 32]) -> String {
    use base64::Engine as _;
    let mut blob = Vec::new();
    for part in [&b"ssh-ed25519"[..], &k[..]] {
        blob.extend_from_slice(&(part.len() as u32).to_be_bytes());
        blob.extend_from_slice(part);
    }
    format!("ssh-ed25519 {}", base64::engine::general_purpose::STANDARD.encode(blob))
}

/// BF-35's key text (format 0x14.2): `AddKey` lists a committed key with its text at once, refuses text whose blob
/// does not hash to the fingerprint and a key with no live `Tokens` row, and a fold with no key text keeps 0x14.1's
/// bytes.
#[test]
fn add_key_lists_the_key_text_only_for_its_own_committed_fingerprint() {
    use graftyard_raft::codec;
    let mut w = World::default();
    let u = acct(0, 2, 1);
    account(&mut w, u);
    created(&mut w, u, "alice");
    let before = codec::to_bytes(&w.identity(u).fresh_leader());
    let plain = IdentityFold { more: Default::default(), ..codec::from_bytes::<IdentityFold>(&before).unwrap() };
    assert_eq!(codec::to_bytes(&plain), before, "no key text: 0x14.1's bytes");
    let (line, other) = (ed25519_line([5; 32]), ed25519_line([6; 32]));
    let fp = graftyard_identity::key_fingerprint(&line).expect("an ed25519 key");
    let add = |key: &str| IdentityCmd {
        cred: as_user(u),
        op: IdentityOp::AddKey { fingerprint: fp, key: key.into(), title: "laptop".into() },
    };
    assert_eq!(refused(w.identity_cmd(u, add(&line))), IdentityErr::NotCommitted, "no Tokens row yet");
    let op = TokensOp::AddSshKey { fingerprint: fp, account: u, repo: None };
    w.tokens_cmd(TokensCmd { cred: as_user(u), op }).unwrap();
    assert_eq!(refused(w.identity_cmd(u, add(&other))), IdentityErr::KeyMismatch, "another key's text");
    assert_eq!(refused(w.identity_cmd(u, add("ssh-ed25519 !!"))), IdentityErr::KeyMismatch, "not a key");
    w.identity_cmd(u, add(&line)).unwrap();
    w.identity_cmd(u, add(&line)).unwrap();
    let f: IdentityFold = w.identity(u).fresh_leader();
    assert!(f.credentials.contains_key(&CredentialRef::SshKey(fp)));
    assert_eq!(f.more.key_text.get(&fp).map(AsRef::as_ref), Some(line.as_str()));
    assert_eq!(codec::from_bytes::<IdentityFold>(&codec::to_bytes(&f)).unwrap(), f);
    assert_eq!(graftyard_raft::Command::format(&add(&line)), graftyard_identity::IDENTITY_FORMAT_V2);
}

/// M4-WP2's `UserRecord` (format 0x14.3): only the account sets its own records, a repeat emits no record, a record
/// keeps its entry's time and index, `CountsCursor` is the operator's and moves only forward, and a fold with no
/// record keeps 0x14.2's bytes.
#[test]
fn user_records_are_the_accounts_own_kept_with_their_entry_and_the_counts_cursor_only_moves_forward() {
    use graftyard_identity::{IdentityOp, ThreadId, UserRecord};
    use graftyard_raft::codec;
    use graftyard_types::{Index, RepoId};
    let mut w = World::default();
    let (u, other) = (acct(0, 2, 1), acct(0, 2, 2));
    for a in [u, other] {
        account(&mut w, a);
    }
    created(&mut w, u, "alice");
    let before = codec::to_bytes(&w.identity(u).fresh_leader());

    let repo = RepoId(DbId(7));
    let set = |by: AccountId, r: UserRecord| IdentityCmd { cred: as_user(by), op: IdentityOp::SetRecord(r) };
    let star = UserRecord::Star { repo, on: true };
    assert_eq!(refused(w.identity_cmd(u, set(other, star))), IdentityErr::Forbidden, "another account's star");
    let ops = IdentityCmd { cred: CredentialShard::NONE, op: IdentityOp::SetRecord(star) };
    assert_eq!(refused(w.identity_cmd(u, ops)), IdentityErr::Forbidden, "the operator stars for nobody");
    let at = w.identity_cmd(u, set(u, star)).unwrap().index;
    let f: IdentityFold = w.identity(u).fresh_leader();
    let first = f.user().stars[&repo];
    assert_eq!(first.index, at, "the star keeps its entry's index, the watcher rows' src");
    w.identity_cmd(u, set(u, star)).unwrap();
    assert_eq!(w.identity(u).fresh_leader().user().stars[&repo], first, "a repeat emits no record: its src stays");
    let thread = ThreadId { repo, number: 3 };
    w.identity_cmd(u, set(u, UserRecord::Thread { thread, read: true, done: false })).unwrap();
    w.identity_cmd(u, set(u, UserRecord::Thread { thread, read: true, done: true })).unwrap();
    let marked = w.identity(u).fresh_leader().user().threads[&thread].set;
    w.identity_cmd(u, set(u, UserRecord::Thread { thread, read: true, done: true })).unwrap();
    assert_eq!(w.identity(u).fresh_leader().user().threads[&thread].set, marked, "a repeated mark keeps its time");
    w.identity_cmd(u, set(u, UserRecord::Watch { repo, subscribed: true, ignored: false })).unwrap();
    w.identity_cmd(u, set(u, UserRecord::Star { repo, on: false })).unwrap();
    let f: IdentityFold = w.identity(u).fresh_leader();
    let t = f.user().threads[&thread];
    assert_eq!((t.read, t.done), (true, true), "the last thread state wins");
    assert!(f.user().stars.is_empty() && f.user().watches[&repo].subscribed);
    assert_eq!(codec::from_bytes::<IdentityFold>(&codec::to_bytes(&f)).unwrap(), f, "the fold round-trips");
    let mut cleared = f.clone();
    cleared.more.more = Default::default();
    assert_eq!(codec::to_bytes(&cleared), before, "without its records the fold is 0x14.2's bytes");

    let cursor = |through: u64| IdentityCmd {
        cred: CredentialShard::NONE,
        op: IdentityOp::CountsCursor { through: Index(through) },
    };
    assert_eq!(
        refused(
            w.identity_cmd(u, IdentityCmd { cred: as_user(u), op: IdentityOp::CountsCursor { through: Index(9) } })
        ),
        IdentityErr::Forbidden
    );
    w.identity_cmd(u, cursor(9)).unwrap();
    w.identity_cmd(u, cursor(4)).unwrap();
    assert_eq!(w.identity(u).fresh_leader().user().counts_cursor, Index(9), "never back");
    assert_eq!(graftyard_raft::Command::format(&cursor(1)), graftyard_identity::IDENTITY_FORMAT_V3);
    assert_eq!(graftyard_raft::Command::format(&set(u, star)), graftyard_identity::IDENTITY_FORMAT_V3);
}

// ---- M7-WP14 residency: `ReserveTransferResident` (Authz 0x12.22) ----

use graftyard_identity::audit::{self, Owed};
use graftyard_identity::{CredentialRefusal, RepoEntry};
use graftyard_types::{NetworkId, RepoId};

/// Owners on named placements, each org administered by `admin`, who is also a `Tri` user owning its own chain.
struct Resident {
    w: World,
    admin: AccountId,
    user2: AccountId,
    tri: AccountId,
    na: AccountId,
    eu: AccountId,
    eu2: AccountId,
    /// An org with no placement record.
    bare: AccountId,
}

fn user_on(w: &mut World, u: AccountId, place: PlacementName) {
    account(w, u);
    w.authz_cmd(u, AuthzCmd { cred: OPS, op: AuthzOp::Open { kind: AccountKind::User, enterprise: None } }).unwrap();
    placed_as(w, u, place, [0, 1, 2]);
}

fn resident_world() -> Resident {
    let mut w = World::default();
    let (admin, user2) = (acct(0, 2, 1), acct(0, 2, 2));
    user_on(&mut w, admin, PlacementName::Tri);
    user_on(&mut w, user2, PlacementName::Tri);
    let (tri, na, eu, eu2, bare) = (acct(0, 9, 1), acct(0, 9, 2), acct(0, 9, 3), acct(0, 9, 4), acct(0, 9, 5));
    for (o, place) in [
        (tri, Some(PlacementName::Tri)),
        (na, Some(PlacementName::Na3)),
        (eu, Some(PlacementName::Eu2w)),
        (eu2, Some(PlacementName::Eu2w)),
        (bare, None),
    ] {
        org(&mut w, o, admin);
        if let Some(p) = place {
            placed_as(&mut w, o, p, [3, 4, 5]);
        }
    }
    Resident { w, admin, user2, tri, na, eu, eu2, bare }
}

/// A root repository's `RepoOwner` row, which places its network.
fn root_owned(w: &mut World, root: RepoId, owner: AccountId) {
    w.names_on(NameKey::Repo(root), NamesOp::RepoOwner { repo: root, owner }).unwrap();
}

fn resident(name: &str, repo: RepoId, from: AccountId, root: RepoId, network_owner: AccountId) -> AuthzOp {
    AuthzOp::ReserveTransferResident {
        name: RepoName::parse(name).unwrap(),
        repo,
        from,
        network: NetworkId::of_root(root),
        network_owner,
    }
}

type Want = Result<(), AuthzErr>;

/// M7-WP14 (`decisions/DECISIONS.md`, "`residency`"): a network's root moves only between owners of one residency or
/// of none, whichever side is resident; a resident destination takes only a repository whose network is its own
/// residency's; a fork leaving for a non-resident owner leaves its network where it is. The cases are picked so that
/// checking only the destination, dropping the root clause, or reading the source's residency for the network's
/// each commits a refused case or refuses a committed one. A refusal reserves nothing, a wrong network owner is
/// `BadRecord`, a destination with no placement record fails closed, and a re-sent reservation answers `Done`.
#[test]
fn a_transfer_across_a_residency_boundary_is_refused_at_its_commit_point() {
    let Resident { mut w, admin, user2, tri, na, eu, eu2, bare } = resident_world();
    let (r_tri, r_eu, r_x) = (RepoId(DbId(9_001)), RepoId(DbId(9_002)), RepoId(DbId(9_005)));
    root_owned(&mut w, r_tri, tri);
    root_owned(&mut w, r_eu, eu);
    root_owned(&mut w, r_x, tri);
    // Forks: of the `Eu2w` network, owned by the `Tri` user and by an `Eu2w` org; of the `Tri` network, by an `Eu2w`
    // org (as main let a resident org's fork join an outside network).
    let (f_user, f_eu, f_in_tri) = (RepoId(DbId(9_011)), RepoId(DbId(9_013)), RepoId(DbId(9_012)));
    let res = Err(AuthzErr::Residency);
    // (why, destination, credential, op, the outcome).
    let cases: Vec<(&str, AccountId, CredentialShard, AuthzOp, Want)> = vec![
        (
            "root of a Tri network to an Eu2w org",
            eu,
            as_user(admin),
            resident("a", r_tri, tri, r_tri, tri),
            res.clone(),
        ),
        (
            "root of an Eu2w network to a Tri user",
            admin,
            as_user(admin),
            resident("b", r_eu, eu, r_eu, eu),
            res.clone(),
        ),
        ("root Eu2w to Eu2w", eu2, as_user(admin), resident("c", r_eu, eu, r_eu, eu), Ok(())),
        ("root Tri to Na3, neither resident", na, as_user(admin), resident("d", r_tri, tri, r_tri, tri), Ok(())),
        (
            "a Tri user's fork of an Eu2w network to another Tri user",
            user2,
            OPS,
            resident("e", f_user, admin, r_eu, eu),
            Ok(()),
        ),
        (
            "an Eu2w org's fork of an Eu2w network to a Tri user",
            admin,
            as_user(admin),
            resident("f", f_eu, eu, r_eu, eu),
            Ok(()),
        ),
        (
            "an Eu2w org's fork of a Tri network to an Eu2w org",
            eu,
            as_user(admin),
            resident("g", f_in_tri, eu2, r_tri, tri),
            res.clone(),
        ),
        (
            "the network root's owner is not the one named",
            na,
            as_user(admin),
            resident("h", r_x, tri, r_x, na),
            Err(AuthzErr::BadRecord),
        ),
        (
            "a destination with no placement record",
            bare,
            as_user(admin),
            resident("i", r_x, tri, r_x, tri),
            Err(AuthzErr::Unauthorized(CredentialRefusal::NotRead(ChainId::Names(account_shard(bare))))),
        ),
    ];
    for (why, to, cred, op, want) in cases {
        let AuthzOp::ReserveTransferResident { name, repo, from, .. } = op.clone() else { unreachable!() };
        let cmd = AuthzCmd { cred, op };
        assert_eq!(graftyard_raft::Command::format(&cmd), graftyard_identity::AUTHZ_FORMAT_V22);
        let got = w.authz_cmd(to, cmd);
        let held = w.authz(to).fresh_leader().name(&name.key());
        match want {
            Ok(()) => {
                let acked = got.unwrap_or_else(|e| panic!("{why}: {e:?}"));
                assert_eq!(acked.out, AuthzOut::Done, "{why}");
                assert_eq!(held, Some(RepoEntry::Reserved { repo, from }), "{why}");
                // The finisher owes it as it owes `ReserveTransfer`'s.
                let g = w.authz(to);
                let entry = g.m(g.leader().unwrap()).entry_at(acked.index).unwrap().clone();
                assert_eq!(audit::authz_owed(to, &entry), vec![Owed::Transfer { repo, from, to, key: name.key() }]);
            }
            Err(e) => {
                assert_eq!(refused(got), e, "{why}");
                assert_eq!(held, None, "{why}: a refusal reserves nothing");
            }
        }
    }
    // Re-sent after its commit: `Done`, and nothing new is committed.
    let before = w.authz(eu2).committed_events(common::A).len();
    let again = w.authz_cmd(eu2, AuthzCmd { cred: as_user(admin), op: resident("c", r_eu, eu, r_eu, eu) }).unwrap();
    assert_eq!(again.out, AuthzOut::Done);
    assert_eq!(w.authz(eu2).committed_events(common::A).len(), before);
}

/// The refusals are only in 0x12.22's ops, so committed history holds none: `ReserveTransfer` across the boundary (as
/// main allowed it), then the new ops on the same chain, a refused one among them, all verify on a fresh follower in
/// order, and the follower's fold is the leader's.
#[test]
fn committed_residency_history_verifies_on_a_fresh_follower() {
    let Resident { mut w, admin, tri, eu, eu2, .. } = resident_world();
    let (r_tri, r_eu, r_tri2) = (RepoId(DbId(9_001)), RepoId(DbId(9_002)), RepoId(DbId(9_003)));
    root_owned(&mut w, r_tri, tri);
    root_owned(&mut w, r_eu, eu2);
    root_owned(&mut w, r_tri2, tri);
    let old = AuthzOp::ReserveTransfer { name: RepoName::parse("old").unwrap(), repo: r_tri, from: tri };
    w.authz_cmd(eu, AuthzCmd { cred: as_user(admin), op: old }).unwrap();
    w.authz_cmd(eu, AuthzCmd { cred: as_user(admin), op: resident("new", r_eu, eu2, r_eu, eu2) }).unwrap();
    let refusal = w.authz_cmd(eu, AuthzCmd { cred: as_user(admin), op: resident("no", r_tri2, tri, r_tri2, tri) });
    assert_eq!(refused(refusal), AuthzErr::Residency);
    let fork = AuthzOp::CreateDetachedFork { name: RepoName::parse("copy").unwrap(), init: "{}".into(), parent: r_tri };
    w.authz_cmd(eu, AuthzCmd { cred: as_user(admin), op: fork }).unwrap();
    let g = w.authz(eu);
    let m = g.m(g.leader().unwrap());
    let reads = g.reads.clone();
    let mut fold = graftyard_raft::GroupFold::new(AuthzFold::new(eu));
    assert_eq!(m.log_base().index.0, 0, "the whole log is in memory");
    let mut v22 = Vec::new();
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
        if e.format == graftyard_identity::AUTHZ_FORMAT_V22 {
            v22.push(matches!(&e.body, graftyard_raft::EntryBody::Events(evs) if !evs.is_empty()));
        }
    }
    // The refused op's entry carries no events: a refusal commits nothing but its entry.
    assert_eq!(v22, [true, false, true], "the resident reservation, the refusal, and the detached fork");
    let leader: AuthzFold = w.authz(eu).fresh_leader();
    assert_eq!(fold.fold, leader);
    assert!(matches!(leader.name(&RepoName::parse("old").unwrap().key()), Some(RepoEntry::Reserved { .. })));
    assert!(matches!(leader.name(&RepoName::parse("new").unwrap().key()), Some(RepoEntry::Reserved { .. })));
    assert!(matches!(leader.name(&RepoName::parse("copy").unwrap().key()), Some(RepoEntry::Live { .. })));
    assert_eq!(leader.name(&RepoName::parse("no").unwrap().key()), None);
}

// ---- F324: a fork's pending row (Authz 0x12.25) ----

#[test]
fn a_pending_fork_holds_its_row_from_its_commit_point_until_fork_done() {
    use graftyard_identity::{AuthzEvent, PendingFork};
    use graftyard_raft::{Command, EntryBody};

    let mut w = World::default();
    let (owner, admin) = (acct(0, 9, 8), acct(0, 2, 8));
    org(&mut w, owner, admin);
    let (parent, root) = (RepoId(DbId(9_100)), RepoId(DbId(9_000)));
    let network = NetworkId::of_root(root);
    let create = AuthzOp::CreateForkPending(Box::new(AuthzOp::CreateFork {
        name: RepoName::parse("pending").unwrap(),
        init: "{}".into(),
        parent,
        network,
    }));
    let cmd = AuthzCmd { cred: as_user(admin), op: create };
    assert_eq!(cmd.format(), graftyard_identity::AUTHZ_FORMAT_V25);
    let acked = w.authz_cmd(owner, cmd).unwrap();
    let AuthzOut::Repo { repo, .. } = acked.out else { panic!("fork returned {:?}", acked.out) };
    {
        let g = w.authz(owner);
        let entry = g.m(g.leader().unwrap()).entry_at(acked.index).unwrap();
        assert_eq!(entry.format, graftyard_identity::AUTHZ_FORMAT_V25);
        let EntryBody::Events(evs) = &entry.body else { panic!("fork committed no events") };
        assert!(
            matches!(evs[0], AuthzEvent::RepoName { entry: Some(RepoEntry::Live { repo: r, .. }), .. } if r == repo)
        );
        assert!(
            matches!(evs[1], AuthzEvent::ForkCreate { repo: r, parent: p, network: n, .. } if r == repo && p == parent && n == network)
        );
        assert_eq!(evs[2], AuthzEvent::ForkPending { repo, row: Some(PendingFork { parent, network }) });
        assert_eq!(evs.len(), 3);
    }
    let f: AuthzFold = w.authz(owner).fresh_leader();
    assert_eq!(f.pending_fork(repo), Some(&PendingFork { parent, network }));
    assert!(
        matches!(f.name(&RepoName::parse("pending").unwrap().key()), Some(RepoEntry::Live { repo: r, .. }) if r == repo)
    );

    let detached = AuthzCmd {
        cred: as_user(admin),
        op: AuthzOp::CreateForkPending(Box::new(AuthzOp::CreateDetachedFork {
            name: RepoName::parse("detached-pending").unwrap(),
            init: "{}".into(),
            parent,
        })),
    };
    let acked = w.authz_cmd(owner, detached).unwrap();
    let AuthzOut::Repo { repo: detached_repo, .. } = acked.out else { panic!("fork returned {:?}", acked.out) };
    let f: AuthzFold = w.authz(owner).fresh_leader();
    assert_eq!(
        f.pending_fork(detached_repo),
        Some(&PendingFork { parent, network: NetworkId::of_root(detached_repo) })
    );

    let bad =
        AuthzCmd { cred: as_user(admin), op: AuthzOp::CreateForkPending(Box::new(AuthzOp::SetCodeMode { on: true })) };
    assert_eq!(refused(w.authz_cmd(owner, bad)), AuthzErr::BadRecord);
    let done = AuthzCmd { cred: as_user(admin), op: AuthzOp::ForkDone { repo } };
    assert_eq!(refused(w.authz_cmd(owner, done)), AuthzErr::Forbidden, "only the finisher drops the row");
    let operator_done = AuthzCmd { cred: OPS, op: AuthzOp::ForkDone { repo } };
    assert_eq!(operator_done.format(), graftyard_identity::AUTHZ_FORMAT_V25);
    w.authz_cmd(owner, operator_done.clone()).unwrap();
    let f: AuthzFold = w.authz(owner).fresh_leader();
    assert_eq!(f.pending_fork(repo), None);
    assert!(f.pending_fork(detached_repo).is_some(), "one fork's finish leaves another's row");

    let before = w.authz(owner).committed_events(common::A).len();
    let again = w.authz_cmd(owner, operator_done).unwrap();
    assert_eq!(w.authz(owner).committed_events(common::A).len(), before, "a second finish writes no event");
    let g = w.authz(owner);
    let entry = g.m(g.leader().unwrap()).entry_at(again.index).unwrap();
    assert!(matches!(&entry.body, EntryBody::Events(evs) if evs.is_empty()));
}

#[test]
fn committed_pending_fork_history_verifies_on_a_fresh_follower() {
    let mut w = World::default();
    let (owner, admin) = (acct(0, 9, 8), acct(0, 2, 8));
    org(&mut w, owner, admin);
    let parent = RepoId(DbId(9_100));
    let old = AuthzOp::CreateFork {
        name: RepoName::parse("old-fork").unwrap(),
        init: "{}".into(),
        parent,
        network: NetworkId::of_root(parent),
    };
    w.authz_cmd(owner, AuthzCmd { cred: as_user(admin), op: old }).unwrap();
    let pending = |name: &str| AuthzCmd {
        cred: as_user(admin),
        op: AuthzOp::CreateForkPending(Box::new(AuthzOp::CreateFork {
            name: RepoName::parse(name).unwrap(),
            init: "{}".into(),
            parent,
            network: NetworkId::of_root(parent),
        })),
    };
    let finished = w.authz_cmd(owner, pending("finished-pending")).unwrap();
    let AuthzOut::Repo { repo: finished_repo, .. } = finished.out else { panic!("fork returned {:?}", finished.out) };
    w.authz_cmd(owner, AuthzCmd { cred: OPS, op: AuthzOp::ForkDone { repo: finished_repo } }).unwrap();
    w.authz_cmd(owner, AuthzCmd { cred: OPS, op: AuthzOp::ForkDone { repo: finished_repo } }).unwrap();
    let held = pending("held-pending");
    let held = w.authz_cmd(owner, held).unwrap();
    let AuthzOut::Repo { repo: held_repo, .. } = held.out else { panic!("fork returned {:?}", held.out) };

    let g = w.authz(owner);
    let m = g.m(g.leader().unwrap());
    let reads = g.reads.clone();
    let mut fold = graftyard_raft::GroupFold::new(AuthzFold::new(owner));
    assert_eq!(m.log_base().index.0, 0, "the whole log is in memory");
    let mut v25 = Vec::new();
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
        if e.format == graftyard_identity::AUTHZ_FORMAT_V25 {
            v25.push(matches!(&e.body, graftyard_raft::EntryBody::Events(evs) if !evs.is_empty()));
        }
    }
    assert_eq!(v25, [true, true, false, true], "the create, its finish, a repeat finish, and another create");
    let leader: AuthzFold = w.authz(owner).fresh_leader();
    assert_eq!(fold.fold, leader);
    assert_eq!(leader.pending_fork(finished_repo), None);
    assert_eq!(
        leader.pending_fork(held_repo),
        Some(&graftyard_identity::PendingFork { parent, network: NetworkId::of_root(parent) })
    );
}

#[test]
fn a_fold_with_no_pending_fork_keeps_its_bytes() {
    use graftyard_identity::{AppKey, PendingFork, PendingForks, RsaPublic};
    use graftyard_raft::{Fold, codec};

    let owner = acct(0, 9, 8);
    let app = graftyard_identity::AppId(DbId(70));
    let key = AppKey { id: DbId(1), public: RsaPublic(vec![1, 2, 3].into()), created: Timestamp(7) };
    let mut fold = AuthzFold::new(owner);
    fold.apply(&graftyard_identity::AuthzEvent::TenantAppKey { app, key: Some(key) });
    let without = codec::to_bytes(&fold);
    assert_eq!(codec::from_bytes::<AuthzFold>(&without).unwrap(), fold);
    // The old derived TenantKeys { keys } form is exactly its map; no marker or empty PendingForks follows it.
    let old_tenant_keys = codec::to_bytes(&fold.legacy().more.keys);
    assert!(without.ends_with(&old_tenant_keys), "the key-only fold ends at 0x12.23's last byte");

    let (repo, parent) = (RepoId(DbId(71)), RepoId(DbId(72)));
    let network = NetworkId::of_root(parent);
    let row = PendingFork { parent, network };
    fold.apply(&graftyard_identity::AuthzEvent::ForkPending { repo, row: Some(row) });
    assert_eq!(fold.pending_fork(repo), Some(&row));
    let with = codec::to_bytes(&fold);
    assert_eq!(codec::from_bytes::<AuthzFold>(&with).unwrap(), fold);
    assert_eq!(&with[..without.len()], without, "the pending tail follows 0x12.23's bytes");
    let tails = PendingForks { forks: [(repo, row)].into_iter().collect(), more: Default::default() };
    assert_eq!(with.len(), without.len() + codec::to_bytes(&tails).len(), "one marker and the row's codec payload");

    let mut old_only = AuthzFold::new(owner);
    old_only.apply(&graftyard_identity::AuthzEvent::TenantAppKey { app, key: fold.tenant_key(app).cloned() });
    let before = codec::to_bytes(&old_only);
    old_only.apply(&graftyard_identity::AuthzEvent::ForkCreate {
        key: RepoName::parse("old-fork").unwrap().key(),
        name: RepoName::parse("old-fork").unwrap(),
        repo,
        init: "{}".into(),
        parent,
        network,
    });
    assert_eq!(old_only.pending_fork(repo), None);
    assert_eq!(codec::to_bytes(&old_only), before, "ForkCreate alone never writes the F324 tail");
}

/// M7-WP14 (`design/SHARED.md`, "Instance SAML"): an imported login signs in by SAML. Its first sign-in binds the
/// account to the assertion's subject; the same subject signs in again with no new binding, and another subject (a
/// second identity that normalizes to the same login) is refused `OtherSubject`. Under `Builtin` it is `WrongMethod`,
/// a suspended account starts no session, only the operator (the edge) may send it, and a session the IdP bounded by
/// `SessionNotOnOrAfter` keeps that end time until it ends.
#[test]
fn an_imported_login_signs_in_by_saml_and_a_second_subject_is_refused() {
    use graftyard_identity::{IdentityEvent, OrgId, SamlConfig, SsoEvent};
    use graftyard_raft::{Command, EntryBody};
    use graftyard_types::Ulid;
    let mut w = World::default();
    let install = install_account();
    let admin = acct(0, 2, 1);
    let m7ya = acct(0, 2, 7);
    org(&mut w, install, admin);
    account(&mut w, m7ya);
    created(&mut w, m7ya, "m7ya");
    let sid = |n: u8| WebSessionId(Ulid::new(Timestamp(9_000), [n; 10]));
    let saml = |n: u8, subject: Digest, until: Option<Timestamp>| IdentityCmd {
        cred: OPS,
        op: IdentityOp::SamlSignIn { id: sid(n), install, subject, until },
    };
    let (ours, theirs) = (Digest([0x51; 32]), Digest([0x52; 32]));
    assert_eq!(saml(0, ours, None).format(), graftyard_identity::IDENTITY_FORMAT_V10);
    assert_eq!(refused(w.identity_cmd(m7ya, saml(1, ours, None))), IdentityErr::WrongMethod, "Builtin takes no SAML");
    let cfg = SamlConfig {
        sso_url: Url("https://idp.example/sso".into()),
        issuer: "idp".into(),
        certificate: vec![1].into(),
    };
    let with = InstanceAuth::SamlWith { config: cfg, username_attribute: Some("uid".into()) };
    let set = AuthzCmd { cred: as_user(admin), op: AuthzOp::SetInstanceAuth(with) };
    assert_eq!(set.format(), graftyard_identity::AUTHZ_FORMAT_V24);
    w.authz_cmd(install, set).unwrap();
    let mine = IdentityCmd { cred: as_user(m7ya), op: saml(2, ours, None).op };
    assert_eq!(refused(w.identity_cmd(m7ya, mine)), IdentityErr::Forbidden, "only the edge signs in by SAML");

    let first = w.identity_cmd(m7ya, saml(3, ours, Some(Timestamp(50_000)))).unwrap();
    let g = w.identity(m7ya);
    let e = g.m(g.leader().unwrap()).entry_at(first.index).unwrap();
    let EntryBody::Events(evs) = &e.body else { panic!("no events") };
    assert_eq!(
        evs.as_slice(),
        [
            IdentityEvent::Sso(SsoEvent::Linked { org: OrgId(install), subject: ours }),
            IdentityEvent::Session(graftyard_identity::SessionEvent::Started {
                id: sid(3),
                method: SignInMethod::Saml
            }),
            IdentityEvent::SessionUntil { id: sid(3), until: Timestamp(50_000) },
        ]
    );
    let again = w.identity_cmd(m7ya, saml(4, ours, None)).unwrap();
    let g = w.identity(m7ya);
    let e = g.m(g.leader().unwrap()).entry_at(again.index).unwrap();
    let EntryBody::Events(evs) = &e.body else { panic!("no events") };
    assert_eq!(evs.len(), 1, "the same subject binds nothing new: {evs:?}");
    assert_eq!(refused(w.identity_cmd(m7ya, saml(5, theirs, None))), IdentityErr::OtherSubject);
    let f: IdentityFold = w.identity(m7ya).fresh_leader();
    assert_eq!(f.sso.get(&OrgId(install)), Some(&ours));
    assert_eq!((f.session_until(sid(3)), f.session_until(sid(4))), (Some(Timestamp(50_000)), None));
    assert_eq!(f.sessions.get(&sid(4)), Some(&SignInMethod::Saml));
    // Sign-out drops the end time with the session.
    w.identity_cmd(m7ya, IdentityCmd { cred: OPS, op: IdentityOp::SignOut { id: sid(3) } }).unwrap();
    let f: IdentityFold = w.identity(m7ya).fresh_leader();
    assert_eq!(f.session_until(sid(3)), None);

    let put = NamesOp::PutAccount { id: m7ya, suspended: true, sessions_not_before: Timestamp(0) };
    w.names_cmd(ChainId::Names(account_shard(m7ya)), NamesCmd { cred: OPS, op: put }).unwrap();
    assert_eq!(refused(w.identity_cmd(m7ya, saml(6, ours, None))), IdentityErr::Suspended);
}

/// LR-3's review (Identity 0x14.14): an OIDC sign-in binds the account to the ID token's issuer and subject. An IdP
/// user who sets `preferred_username` to the admin's login gets a token whose username maps to the admin's account,
/// as the edge reads it, but another subject, so it is refused `OtherSubject` and starts no session; the first subject
/// signs in again. Only the edge sends it, under `OidcWith` only, and the whole history verifies on a fresh follower.
#[test]
fn an_oidc_sign_in_binds_its_subject_and_another_with_the_same_username_is_refused() {
    use graftyard_identity::oidc::subject_digest;
    use graftyard_identity::{IdentityEvent, OrgId, SsoEvent};
    use graftyard_raft::{Command, EntryBody};
    use graftyard_types::Ulid;
    let mut w = World::default();
    let install = install_account();
    let admin = acct(0, 2, 1);
    org(&mut w, install, admin);
    created(&mut w, admin, "admin");
    let sid = |n: u8| WebSessionId(Ulid::new(Timestamp(9_000), [n; 10]));
    let oidc = |n: u8, subject: [u8; 32]| IdentityCmd {
        cred: OPS,
        op: IdentityOp::OidcSignIn { id: sid(n), install, subject: Digest(subject) },
    };
    let issuer = "https://idp.example";
    let (ours, theirs) = (subject_digest(issuer, "admin-77"), subject_digest(issuer, "attacker-77"));
    assert_ne!(subject_digest(issuer, "a\0b"), subject_digest("https://idp.example\0a", "b"), "the parts stay apart");
    assert_eq!(oidc(0, ours).format(), graftyard_identity::IDENTITY_FORMAT_V14);
    assert_eq!(refused(w.identity_cmd(admin, oidc(1, ours))), IdentityErr::WrongMethod, "Builtin takes no OIDC");
    w.authz_cmd(install, AuthzCmd { cred: as_user(admin), op: AuthzOp::SetInstanceAuth(oidc_with(issuer, "g")) })
        .unwrap();
    let mine = IdentityCmd { cred: as_user(admin), op: oidc(2, ours).op };
    assert_eq!(refused(w.identity_cmd(admin, mine)), IdentityErr::Forbidden, "only the edge signs in by OIDC");

    let first = w.identity_cmd(admin, oidc(3, ours)).unwrap();
    let g = w.identity(admin);
    let e = g.m(g.leader().unwrap()).entry_at(first.index).unwrap();
    let EntryBody::Events(evs) = &e.body else { panic!("no events") };
    assert_eq!(
        evs.as_slice(),
        [
            IdentityEvent::Sso(SsoEvent::Linked { org: OrgId(install), subject: Digest(ours) }),
            IdentityEvent::Session(graftyard_identity::SessionEvent::Started {
                id: sid(3),
                method: SignInMethod::Oidc
            }),
        ]
    );
    // The review's attack: `sub=attacker-77`, `preferred_username=admin`.
    assert_eq!(refused(w.identity_cmd(admin, oidc(4, theirs))), IdentityErr::OtherSubject);
    // And through `SessionHashed`, as the edge sends it once 0x14.13 is on.
    let hashed = |n: u8, subject| IdentityCmd {
        cred: OPS,
        op: IdentityOp::SessionHashed { hash: [n; 32], op: Box::new(oidc(n, subject).op) },
    };
    assert_eq!(refused(w.identity_cmd(admin, hashed(5, theirs))), IdentityErr::OtherSubject);
    w.identity_cmd(admin, hashed(6, ours)).unwrap();
    let f: IdentityFold = w.identity(admin).fresh_leader();
    assert_eq!(f.sso.get(&OrgId(install)), Some(&Digest(ours)));
    assert!(f.sessions.contains_key(&sid(3)) && f.sessions.contains_key(&sid(6)));
    assert!(!f.sessions.contains_key(&sid(4)) && !f.sessions.contains_key(&sid(5)), "no session for the other subject");

    let put = NamesOp::PutAccount { id: admin, suspended: true, sessions_not_before: Timestamp(0) };
    w.names_cmd(ChainId::Names(account_shard(admin)), NamesCmd { cred: OPS, op: put }).unwrap();
    assert_eq!(refused(w.identity_cmd(admin, oidc(7, ours))), IdentityErr::Suspended);

    // Every committed entry verifies on a fresh follower that replays the log from its start.
    let g = w.identity(admin);
    let m = g.m(g.leader().unwrap());
    let reads = g.reads.clone();
    let mut fold = graftyard_raft::GroupFold::new(IdentityFold::new(admin));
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
    assert_eq!(fold.fold, w.identity(admin).fresh_leader());
}

/// M7-WP14: a SAML assertion's replay row (Tokens 0x11.7). The edge puts it before the sign-in; the same assertion again
/// is `Exists`, the row cannot be spent as a code, and it lapses after `SAML_ASSERTION_TTL`.
#[test]
fn a_saml_assertion_is_taken_once() {
    use graftyard_identity::{CodeKind, TokensErr, TokensRead, code_hash};
    use graftyard_raft::Command;
    let mut w = World::default();
    let u = acct(0, 2, 7);
    account(&mut w, u);
    let hash = code_hash(b"graftyard/saml/idp\0_assertion-1");
    let put = || TokensCmd {
        cred: OPS,
        op: TokensOp::PutCode {
            hash,
            kind: CodeKind::SamlAssertion,
            client: None,
            scopes: ScopeSet(0),
            account: Some(u),
        },
    };
    assert_eq!(put().format(), graftyard_identity::TOKENS_FORMAT_V7);
    w.tokens_cmd(put()).unwrap();
    assert_eq!(refused(w.tokens_cmd(put())), TokensErr::Exists, "a replayed assertion");
    let as_user_put = TokensCmd { cred: as_user(u), op: put().op };
    let other = code_hash(b"other");
    let as_user_put = TokensCmd {
        op: match as_user_put.op {
            TokensOp::PutCode { kind, client, scopes, account, .. } => {
                TokensOp::PutCode { hash: other, kind, client, scopes, account }
            }
            o => o,
        },
        ..as_user_put
    };
    assert_eq!(refused(w.tokens_cmd(as_user_put)), TokensErr::Forbidden, "only the edge puts one");
    let spend = TokensCmd { cred: OPS, op: TokensOp::UseCode { hash, client: None } };
    assert_eq!(refused(w.tokens_cmd(spend)), TokensErr::WrongCode, "an assertion row is no sign-in code");
    let shard = graftyard_identity::shard_of_hash(&hash);
    let f: graftyard_identity::TokensFold = w.tokens(shard).fresh_leader();
    let ttl = graftyard_identity::SAML_ASSERTION_TTL.as_millis() as u64;
    assert_eq!(ttl, (3_600 + 2 * 60) * 1_000, "the 1 h window plus the skew either side");
    let row = f.code(&hash, Timestamp(0)).expect("the row");
    // The row's entry is the shard's first with events: its time plus the TTL is when the row lapses.
    let g = w.tokens(shard);
    let m = g.m(g.leader().unwrap());
    let at = (1..=m.last_index().0)
        .filter_map(|i| m.entry_at(graftyard_types::Index(i)))
        .find(|e| matches!(&e.body, graftyard_raft::EntryBody::Events(v) if !v.is_empty()))
        .map(|e| e.at)
        .expect("the put's entry");
    assert_eq!(row.expires.0, at.0 + ttl);
    assert!(f.code(&hash, Timestamp(row.expires.0 - 1)).is_some());
    assert!(f.code(&hash, Timestamp(row.expires.0)).is_none(), "it lapses at its time");
}

/// F374 (Identity 0x14.13): a session started through `SessionHashed` signs in only with the secret whose hash its
/// entry stored, so its id alone, which any copy of the log holds, does not; nothing in the fold or its bytes is the
/// secret. A session from before 0x14.13 signs in from its id only while the edge has not enabled 0x14.13, and every
/// committed entry, the old sign-in's included, verifies on a fresh follower. The op wraps sign-ins only.
#[test]
fn a_hashed_session_needs_its_secret_and_one_committed_before_still_replays() {
    use graftyard_identity::{IDENTITY_FORMAT_V13, IdentityEvent, session_hash};
    use graftyard_raft::{Command as _, Fold as _, Scratch as _};
    use graftyard_types::Ulid;
    let mut w = World::default();
    let install = install_account();
    let admin = acct(0, 2, 1);
    org(&mut w, install, admin);
    created(&mut w, admin, "admin");
    let sid = |n: u8| WebSessionId(Ulid::new(Timestamp(9_000), [n; 10]));
    let sign_in = |n: u8| IdentityOp::SignIn { id: sid(n), method: SignInMethod::Password, install };
    // A session an older edge started: no hash.
    w.identity_cmd(admin, IdentityCmd { cred: OPS, op: sign_in(1) }).unwrap();
    let secret = [0x5a_u8; 32];
    let hashed = IdentityCmd {
        cred: OPS,
        op: IdentityOp::SessionHashed { hash: session_hash(&secret), op: Box::new(sign_in(2)) },
    };
    assert_eq!(hashed.format(), IDENTITY_FORMAT_V13);
    w.identity_cmd(admin, hashed.clone()).unwrap();
    // A repeat starts nothing and stores no second hash.
    w.identity_cmd(admin, hashed).unwrap();
    // Only sign-ins are wrapped.
    let wrap = |op| IdentityCmd { cred: OPS, op: IdentityOp::SessionHashed { hash: [1; 32], op: Box::new(op) } };
    assert_eq!(refused(w.identity_cmd(admin, wrap(IdentityOp::SignOut { id: sid(1) }))), IdentityErr::Forbidden);
    // The wrapped sign-in keeps the sign-in's own refusals.
    let other = IdentityOp::SignIn { id: sid(3), method: SignInMethod::Password, install: acct(0, 9, 1) };
    assert_eq!(refused(w.identity_cmd(admin, wrap(other))), IdentityErr::NotInstall);

    let f: IdentityFold = w.identity(admin).fresh_leader();
    assert!(f.session_signs_in(sid(2), Some(&secret), false), "the cookie's secret signs in");
    assert!(!f.session_signs_in(sid(2), None, true), "the id alone never does, even before 0x14.13 is enabled");
    assert!(!f.session_signs_in(sid(2), Some(&[0x5b; 32]), false), "nor another secret");
    assert!(f.session_signs_in(sid(1), None, true), "an old session counts until the edge enables 0x14.13");
    assert!(!f.session_signs_in(sid(1), None, false), "and not after");
    assert!(!f.session_signs_in(sid(3), Some(&secret), true), "a refused sign-in started nothing");
    let bytes = graftyard_raft::codec::to_bytes(&f);
    assert!(!bytes.windows(32).any(|b| b == secret), "no secret in the fold");

    // Signing out drops the hash with the session.
    w.identity_cmd(admin, IdentityCmd { cred: as_user(admin), op: IdentityOp::SignOut { id: sid(2) } }).unwrap();
    let f: IdentityFold = w.identity(admin).fresh_leader();
    assert!(!f.session_signs_in(sid(2), Some(&secret), false));
    assert_eq!(f.factors().more.more, Default::default(), "no hash left behind");

    // Every committed entry verifies on a fresh follower that replays the log from its start.
    let g = w.identity(admin);
    let m = g.m(g.leader().unwrap());
    let reads = g.reads.clone();
    let mut fold = graftyard_raft::GroupFold::new(IdentityFold::new(admin));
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
    assert_eq!(fold.fold, w.identity(admin).fresh_leader());

    // A follower refuses a hash for a session the chain does not list, and a second hash for one it does.
    let mut f = IdentityFold::new(admin);
    assert!(f.scratch().check(&IdentityEvent::SessionHash { id: sid(7), hash: [2; 32] }).is_err());
    f.apply(&IdentityEvent::Session(graftyard_identity::SessionEvent::Started {
        id: sid(7),
        method: SignInMethod::Password,
    }));
    assert!(f.scratch().check(&IdentityEvent::SessionHash { id: sid(7), hash: [2; 32] }).is_ok());
    f.apply(&IdentityEvent::SessionHash { id: sid(7), hash: [2; 32] });
    assert!(f.scratch().check(&IdentityEvent::SessionHash { id: sid(7), hash: [3; 32] }).is_err());
}

/// F62: the token settings page's `ListToken` lists a personal access token with its last eight and description, and
/// the listing entry's time as its creation; it needs a committed live row, as `AddCredential` does, and refuses an SSH
/// key or a last eight that is not eight letters and digits. A token listed before 0x14.15 gets its facts later, a
/// repeat changes nothing, unlisting drops the facts, and every committed entry, the `AddCredential` before it
/// included, verifies on a fresh follower.
#[test]
fn a_page_token_is_listed_with_its_last_eight_and_its_history_replays() {
    use graftyard_identity::{IDENTITY_FORMAT_V15, IdentityEvent, TokenMeta};
    use graftyard_raft::{Command as _, Fold as _, Scratch as _};
    let mut w = World::default();
    let u = acct(0, 2, 1);
    account(&mut w, u);
    created(&mut w, u, "alice");
    let meta = |l: &str| TokenMeta { last_eight: l.into(), description: "deploys".into() };
    let list = |c: CredentialRef, m: TokenMeta| IdentityCmd {
        cred: as_user(u),
        op: IdentityOp::ListToken { credential: c, title: "ci".into(), meta: m },
    };
    let old = CredentialRef::Token { hash: [0x31; 32], kind: TokenKind::Pat };
    let new = CredentialRef::Token { hash: [0x32; 32], kind: TokenKind::FineGrained };
    // A token listed by an edge before 0x14.15: no facts yet.
    new_credential(&mut w, u, old, false);
    assert_eq!(list(new, meta("abcdEF12")).format(), IDENTITY_FORMAT_V15);
    assert_eq!(refused(w.identity_cmd(u, list(new, meta("abcdEF12")))), IdentityErr::NotCommitted, "no Tokens row");
    let store = TokensOp::Store {
        hash: [0x32; 32],
        kind: TokenKind::FineGrained,
        account: u,
        scopes: ScopeSet(0),
        expires: None,
    };
    w.tokens_cmd(TokensCmd { cred: as_user(u), op: store }).unwrap();
    assert_eq!(refused(w.identity_cmd(u, list(new, meta("abcd-F12")))), IdentityErr::BadListing, "not base62");
    assert_eq!(refused(w.identity_cmd(u, list(new, meta("abcdEF1")))), IdentityErr::BadListing, "seven");
    let key = CredentialRef::SshKey(Fingerprint([0x33; 32]));
    assert_eq!(refused(w.identity_cmd(u, list(key, meta("abcdEF12")))), IdentityErr::BadListing, "an SSH key");
    w.identity_cmd(u, list(new, meta("abcdEF12"))).unwrap();
    w.identity_cmd(u, list(old, meta("zzzzZZ99"))).unwrap();
    // A repeat with other facts keeps the first.
    w.identity_cmd(u, list(new, meta("99999999"))).unwrap();
    let f: IdentityFold = w.identity(u).fresh_leader();
    assert_eq!(f.credentials.get(&new).map(AsRef::as_ref), Some("ci"));
    assert_eq!(f.credentials.get(&old).map(AsRef::as_ref), Some("laptop"), "the older title stays");
    assert_eq!(f.token_listing(&[0x32; 32]).map(|l| &*l.meta.last_eight), Some("abcdEF12"));
    assert_eq!(f.token_listing(&[0x31; 32]).map(|l| &*l.meta.last_eight), Some("zzzzZZ99"));
    assert!(f.token_listing(&[0x32; 32]).is_some_and(|l| l.created.0 > 0), "the entry's time");
    // Revoked and unlisted: the facts go with the listing.
    w.tokens_cmd(TokensCmd { cred: as_user(u), op: TokensOp::Revoke { hash: [0x32; 32] } }).unwrap();
    w.identity_cmd(u, IdentityCmd { cred: as_user(u), op: IdentityOp::RemoveCredential { credential: new } }).unwrap();
    let f: IdentityFold = w.identity(u).fresh_leader();
    assert!(f.token_listing(&[0x32; 32]).is_none() && !f.credentials.contains_key(&new));

    // Every committed entry verifies on a fresh follower that replays the log from its start.
    let g = w.identity(u);
    let m = g.m(g.leader().unwrap());
    let reads = g.reads.clone();
    let mut fold = graftyard_raft::GroupFold::new(IdentityFold::new(u));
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
    assert_eq!(fold.fold, w.identity(u).fresh_leader());

    // A follower refuses facts for a token the chain does not list, and a second listing of one it does.
    let mut f = IdentityFold::new(u);
    let ev = IdentityEvent::TokenListed { hash: [0x34; 32], meta: meta("abcdEF12") };
    assert!(f.scratch().check(&ev).is_err());
    let t = CredentialRef::Token { hash: [0x34; 32], kind: TokenKind::Pat };
    f.apply(&IdentityEvent::Credential(graftyard_identity::CredentialEvent::Added {
        credential: t,
        title: "x".into(),
    }));
    assert!(f.scratch().check(&ev).is_ok());
    f.apply(&ev);
    assert!(f.scratch().check(&ev).is_err());
    // The listing rides the fold's trailing part, which round-trips.
    let mut listed = IdentityFold::new(u);
    let unlisted_bytes = graftyard_raft::codec::to_bytes(&listed);
    listed.apply(&ev);
    assert_ne!(graftyard_raft::codec::to_bytes(&listed), unlisted_bytes);
    let back: IdentityFold = graftyard_raft::codec::from_bytes(&graftyard_raft::codec::to_bytes(&listed)).unwrap();
    assert_eq!(back, listed, "the trailing part round-trips");
}
