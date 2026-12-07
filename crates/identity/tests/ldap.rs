//! M7-WP14's LDAP client (`graftyard_identity::ldap`): the messages it writes against RFC 4511's BER byte for byte,
//! the replies a directory sends (ldap3's own encodings, `tests/ldapbed/capture.py`) parsed back, the sign-in's
//! refusals, an injection-shaped login carried as one value, and arbitrary bytes that never panic. `LdapSignIn` on
//! real members: the first sign-in binds the DN, another DN is `OtherSubject`, only the edge sends it, and only under
//! `LdapWith`. `tests/ldapbed` runs the same client against GLAuth through the edge's own wasm.

mod common;

use common::acct;
use common::world::{FreshLeader, OPS, World};
use graftyard_identity::factors::{FactorKind, RECOVERY_CODES, recovery_hash, recovery_text};
use graftyard_identity::ldap::{
    LdapFail, LdapSettings, LdapUser, Response, SignIn, Step, bind_request, search_request, starttls_request,
    subject_digest, take_message, unbind_request,
};
use graftyard_identity::{
    AccountCapture, AccountKind, AuthzCmd, AuthzErr, AuthzOp, IdBlock, IdentityCmd, IdentityErr, IdentityEvent,
    IdentityFold, IdentityOp, InstanceAuth, LdapEncryption, LdapWithConfig, Login, NamesCmd, NamesOp, OrgId, OrgRole,
    SamlConfig, SessionEvent, SignInMethod, SsoEvent, Url, UserId, WebSessionId, account_shard, install_account,
};
use graftyard_raft::{Command, CommitError, EntryBody};
use graftyard_types::{AccountId, ChainId, CredentialShard, Digest, Timestamp, Ulid};

fn hex(s: &str) -> Vec<u8> {
    let s: String = s.split_whitespace().collect();
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

fn settings(enc: LdapEncryption, bases: &[&str]) -> LdapSettings {
    LdapSettings {
        encryption: enc,
        bind_dn: "cn=search,dc=example,dc=com".into(),
        bind_password: "search pass".into(),
        bases: bases.iter().map(|b| (*b).into()).collect(),
        uid_attr: "uid".into(),
    }
}

// ---- server replies, built by hand from RFC 4511 ----

fn tlv(tag: u8, body: &[u8]) -> Vec<u8> {
    assert!(body.len() < 128);
    [&[tag, body.len() as u8][..], body].concat()
}

fn msg(id: u8, op: Vec<u8>) -> Vec<u8> {
    tlv(0x30, &[tlv(0x02, &[id]), op].concat())
}

fn result(app: u8, id: u8, code: u8) -> Vec<u8> {
    msg(id, tlv(app, &[tlv(0x0a, &[code]), tlv(0x04, b""), tlv(0x04, b"")].concat()))
}

fn entry(id: u8, dn: &str, uid: &str) -> Vec<u8> {
    let attr = tlv(0x30, &[tlv(0x04, b"uid"), tlv(0x31, &tlv(0x04, uid.as_bytes()))].concat());
    msg(id, tlv(0x64, &[tlv(0x04, dn.as_bytes()), tlv(0x30, &attr)].concat()))
}

/// Runs a sign-in against scripted replies, one reply per request the client sends.
fn run(
    s: LdapSettings,
    login: &str,
    password: &str,
    replies: &[Vec<u8>],
) -> (Result<LdapUser, LdapFail>, Vec<Vec<u8>>) {
    let (mut si, mut step) = match SignIn::start(s, login, password) {
        Ok(x) => x,
        Err(e) => return (Err(e), vec![]),
    };
    let mut sent = Vec::new();
    for r in replies {
        match step {
            Step::Send(b) | Step::StartTls(b) => sent.push(b),
            Step::Done(d) => return (d, sent),
            Step::Wait => {}
        }
        step = si.feed(r);
    }
    match step {
        Step::Done(d) => (d, sent),
        other => panic!("the sign-in did not end: {other:?}"),
    }
}

/// The client's requests, byte for byte, as ldap3 2.9.1's pyasn1 encoder writes the same RFC 4511 messages
/// (`tests/ldapbed/capture.py`), an encoder this client shares no code with.
#[test]
fn requests_are_rfc_4511_ber() {
    assert_eq!(
        bind_request(1, "cn=search,dc=example,dc=com", "pw"),
        hex("30290201016024020103041b636e3d7365617263682c64633d6578616d706c652c64633d636f6d80027077")
    );
    assert_eq!(
        search_request(2, "dc=x", "uid", "a*b"),
        hex("302d0201026328040464633d780a01020a010002010202010a010100a30a04037569640403612a6230050403756964")
    );
    assert_eq!(unbind_request(4), hex("30050201044200"));
    assert_eq!(starttls_request(1), hex("301d02010177188016312e332e362e312e342e312e313436362e3230303337"));
    // A DN over 127 bytes takes a long-form length.
    assert_eq!(&bind_request(300, &"a".repeat(200), "")[..10], &hex("3081d70202012c6081d0")[..]);
}

/// The client reads what a real directory sends: GLAuth 2.5.5's replies on loopback to ldap3's requests
/// (`tests/ldapbed/capture.py`), waits for a message split mid-way until it is whole, and takes a long-form length.
#[test]
fn replies_parse_and_wait_for_whole_messages() {
    let mut b = hex("300c02010161070a010004000400");
    assert_eq!(take_message(&mut b).unwrap(), Some((1, Response::Bind(0))));
    assert!(b.is_empty());
    // A search's entry and its done in one read.
    let mut r = hex(
        "30460201026441042d636e3d616c6963652c6f753d70656f706c652c6f753d75736572732c64633d6578616d706c652c64633d636f6d\
         3010300e040375696431070405616c696365300c02010265070a010004000400",
    );
    let Some((2, Response::Entry { dn, attrs })) = take_message(&mut r).unwrap() else { panic!() };
    assert_eq!(dn, b"cn=alice,ou=people,ou=users,dc=example,dc=com");
    assert_eq!(attrs, vec![(b"uid".to_vec(), vec![b"alice".to_vec()])]);
    assert_eq!(take_message(&mut r).unwrap(), Some((2, Response::Done(0))));
    // A wrong password: invalidCredentials (49).
    assert_eq!(take_message(&mut hex("300c02010361070a013104000400")).unwrap(), Some((3, Response::Bind(49))));
    let e = entry(2, "cn=alice,ou=people,dc=example,dc=com", "alice");
    let mut part = e[..e.len() - 3].to_vec();
    assert_eq!(take_message(&mut part).unwrap(), None, "a part message waits");
    part.extend_from_slice(&e[e.len() - 3..]);
    let Some((2, Response::Entry { dn, attrs })) = take_message(&mut part).unwrap() else { panic!() };
    assert_eq!(dn, b"cn=alice,ou=people,dc=example,dc=com");
    assert_eq!(attrs, vec![(b"uid".to_vec(), vec![b"alice".to_vec()])]);
    // A long-form length (0x81) as some servers send for short bodies too.
    let mut long = hex("30 81 0c 02 01 03 65 07 0a 01 20 04 00 04 00");
    assert_eq!(take_message(&mut long).unwrap(), Some((3, Response::Done(32))));
    // An indefinite length, a 5-byte length, and an oversized message are the directory's protocol errors.
    for bad in ["30 80 00 00", "30 85 01 00 00 00 00", "30 83 01 00 01"] {
        assert!(matches!(take_message(&mut hex(bad)), Err(LdapFail::Protocol(_))), "{bad}");
    }
}

/// One entry over two bases signs in as it, with the user's bind as its DN and the password; the whole
/// conversation's message IDs rise by one.
#[test]
fn one_entry_signs_in_as_its_dn() {
    let dn = "cn=alice,ou=people,dc=example,dc=com";
    let (r, sent) = run(
        settings(LdapEncryption::Ldaps, &["ou=staff,dc=example,dc=com", "ou=people,dc=example,dc=com"]),
        "alice",
        "alice's directory pass",
        &[result(0x61, 1, 0), result(0x65, 2, 0), entry(3, dn, "Alice"), result(0x65, 3, 0), result(0x61, 4, 0)],
    );
    assert_eq!(r, Ok(LdapUser { dn: dn.into(), uid: "Alice".into() }));
    assert_eq!(sent[0], bind_request(1, "cn=search,dc=example,dc=com", "search pass"));
    assert_eq!(sent[1], search_request(2, "ou=staff,dc=example,dc=com", "uid", "alice"));
    assert_eq!(sent[2], search_request(3, "ou=people,dc=example,dc=com", "uid", "alice"));
    assert_eq!(sent[3], bind_request(4, dn, "alice's directory pass"));
}

/// StartTLS goes first and the service bind follows the upgrade.
#[test]
fn starttls_upgrades_before_any_bind() {
    let (mut si, step) = SignIn::start(settings(LdapEncryption::StartTls, &["dc=x"]), "a", "p").unwrap();
    assert_eq!(step, Step::Send(starttls_request(1)));
    let ok = msg(1, tlv(0x78, &[tlv(0x0a, &[0]), tlv(0x04, b""), tlv(0x04, b"")].concat()));
    assert_eq!(si.feed(&ok), Step::StartTls(bind_request(2, "cn=search,dc=example,dc=com", "search pass")));
    let (mut si, _) = SignIn::start(settings(LdapEncryption::StartTls, &["dc=x"]), "a", "p").unwrap();
    let refused = msg(1, tlv(0x78, &[tlv(0x0a, &[2]), tlv(0x04, b""), tlv(0x04, b"")].concat()));
    assert_eq!(si.feed(&refused), Step::Done(Err(LdapFail::StartTls(2))), "no bind goes over plain text");
}

/// Every user-side failure, and the directory's own ones told apart from them.
#[test]
fn refusals() {
    let s = || settings(LdapEncryption::Plain, &["dc=x"]);
    let dn = "cn=a,dc=x";
    // An empty password never reaches a bind: RFC 4513's unauthenticated bind may answer success.
    assert_eq!(run(s(), "alice", "", &[]).0, Err(LdapFail::EmptyPassword));
    assert_eq!(run(s(), "", "p", &[]).0, Err(LdapFail::EmptyLogin));
    assert_eq!(run(s(), "alice", "p", &[result(0x61, 1, 0), result(0x65, 2, 0)]).0, Err(LdapFail::NoEntry));
    let two = [result(0x61, 1, 0), entry(2, dn, "alice"), entry(2, "cn=b,dc=x", "Alice")];
    assert_eq!(run(s(), "alice", "p", &two).0, Err(LdapFail::TwoEntries));
    // An entry whose uid is not the login typed is not the user, even when the directory returned it (a pattern match).
    let widened = [result(0x61, 1, 0), entry(2, "cn=ldapnew,dc=x", "ldapnew"), result(0x65, 2, 0)];
    assert_eq!(run(s(), "ldapne*", "p", &widened).0, Err(LdapFail::NoEntry));
    assert_eq!(run(s(), "a", "p", &[result(0x61, 1, 0), result(0x65, 2, 4)]).0, Err(LdapFail::TwoEntries));
    let wrong = [result(0x61, 1, 0), entry(2, dn, "a"), result(0x65, 2, 0), result(0x61, 3, 49)];
    assert_eq!(run(s(), "a", "p", &wrong).0, Err(LdapFail::UserBind(49)));
    for f in [LdapFail::EmptyPassword, LdapFail::NoEntry, LdapFail::TwoEntries, LdapFail::UserBind(49)] {
        assert!(f.is_user(), "{f:?}");
    }
    let svc = run(s(), "a", "p", &[result(0x61, 1, 49)]).0.unwrap_err();
    assert_eq!(svc, LdapFail::ServiceBind(49));
    assert!(!svc.is_user(), "a wrong search password is the directory's error, not the user's");
    // A reply to another message ID, or a bind reply where a search reply is due, ends the sign-in.
    assert!(matches!(run(s(), "a", "p", &[result(0x61, 7, 0)]).0, Err(LdapFail::Protocol(_))));
    assert!(matches!(run(s(), "a", "p", &[result(0x61, 1, 0), result(0x61, 2, 0)]).0, Err(LdapFail::Protocol(_))));
    // The same entry from two overlapping bases is one user.
    let overlap = [
        result(0x61, 1, 0),
        entry(2, dn, "a"),
        result(0x65, 2, 0),
        entry(3, "CN=a,DC=x", "a"),
        result(0x65, 3, 0),
        result(0x61, 4, 0),
    ];
    assert!(run(settings(LdapEncryption::Plain, &["dc=x", "dc=x"]), "a", "p", &overlap).0.is_ok());
}

/// A login shaped as an RFC 4515 filter injection is one octet string inside the `equalityMatch`: the request has
/// exactly one filter element, and its value is the login byte for byte.
#[test]
fn an_injection_shaped_login_is_one_value() {
    let login = "*)(uid=*))(|(uid=*";
    let req = search_request(2, "dc=x", "uid", login);
    let at = req.windows(2).position(|w| w == [0xa3, (5 + 2 + login.len()) as u8]).expect("one equalityMatch");
    assert_eq!(&req[at + 2..at + 7], &hex("04 03 75 69 64")[..]);
    assert_eq!(req[at + 7], 0x04);
    assert_eq!(&req[at + 9..at + 9 + login.len()], login.as_bytes());
    assert!(!req.contains(&0xa0) && !req.contains(&0xa1) && !req.contains(&0x87), "no and, or, or present filter");
}

/// Arbitrary bytes from the directory never panic and never sign anyone in: 20,000 inputs from a fixed xorshift,
/// half of them valid replies with bytes flipped, at every phase.
#[test]
fn fuzzed_replies_never_panic_or_sign_in() {
    let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut next = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    let good = [result(0x61, 1, 0), entry(2, "cn=a,dc=x", "a"), result(0x65, 2, 0)];
    for i in 0..20_000 {
        let (mut si, _) = SignIn::start(settings(LdapEncryption::Plain, &["dc=x"]), "a", "p").unwrap();
        let prefix = (i % 3) as usize;
        for g in &good[..prefix] {
            let _ = si.feed(g);
        }
        let mut bytes: Vec<u8> =
            if i % 2 == 0 { (0..next() % 64).map(|_| next() as u8).collect() } else { good[prefix].clone() };
        if !bytes.is_empty() {
            for _ in 0..1 + next() % 3 {
                let at = (next() as usize) % bytes.len();
                bytes[at] ^= 1 << (next() % 8);
            }
        }
        if let Step::Done(Ok(u)) = si.feed(&bytes) {
            panic!("fuzzed bytes signed in {u:?}");
        }
    }
}

// ---- `LdapSignIn` on real members ----

fn refused<O: std::fmt::Debug, E: std::fmt::Debug>(r: Result<graftyard_raft::Acked<O>, CommitError<E>>) -> E {
    match r {
        Err(CommitError::Refused { err, .. }) => err,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

fn as_user(u: AccountId) -> CredentialShard {
    CredentialShard { account: Some(u), key: None }
}

/// The install's org with `admin` as its site admin, and `users`' `Account` rows and `Identity` chains.
fn install(w: &mut World, admin: AccountId, users: &[(AccountId, &str)]) -> AccountId {
    let install = install_account();
    w.authz_cmd(install, AuthzCmd { cred: OPS, op: AuthzOp::Open { kind: AccountKind::Org, enterprise: None } })
        .unwrap();
    let g = w.authz(install);
    let l = g.leader().unwrap();
    g.id_block(l, IdBlock::whole(0, 40).unwrap()).unwrap();
    g.settle(&mut |c| panic!("{c}"));
    let op = AuthzOp::SetMember { user: UserId(admin), role: Some(OrgRole::Admin) };
    w.authz_cmd(install, AuthzCmd { cred: OPS, op }).unwrap();
    for (u, login) in [(admin, "sadmin")].iter().chain(users) {
        let row = NamesOp::PutAccount { id: *u, suspended: false, sessions_not_before: Timestamp(0) };
        w.names_cmd(ChainId::Names(account_shard(*u)), NamesCmd { cred: OPS, op: row }).unwrap();
        let c = AccountCapture { login: Login::parse(login).unwrap(), kind: AccountKind::User, created: Timestamp(1) };
        w.identity_cmd(*u, IdentityCmd { cred: OPS, op: IdentityOp::Create(c) }).unwrap();
    }
    install
}

fn ldap_config() -> InstanceAuth {
    InstanceAuth::LdapWith(Box::new(LdapWithConfig {
        host: "ldap.example".into(),
        port: 636,
        encryption: LdapEncryption::Ldaps,
        bind_dn: "cn=search,dc=example,dc=com".into(),
        bind_password: None,
        bases: vec!["dc=example,dc=com".into()],
        uid_attr: "uid".into(),
    }))
}

/// The first LDAP sign-in binds the account to its entry's DN; the same DN signs in again with no new binding, and
/// another DN (a second entry whose uid normalizes to the same login) is `OtherSubject`. Only the edge sends it, only
/// under `LdapWith`, a password sign-in is then the wrong method, an account with a second factor is `NeedFactor`, a
/// suspended one `Suspended`, and the whole history verifies again on a fresh follower.
#[test]
fn ldap_sign_in_binds_the_first_dn_and_refuses_another() {
    let mut w = World::default();
    let (admin, alice) = (acct(0, 2, 1), acct(0, 2, 7));
    let install = install(&mut w, admin, &[(alice, "alice")]);
    let sid = |n: u8| WebSessionId(Ulid::new(Timestamp(9_000), [n; 10]));
    let ours = Digest(subject_digest("cn=alice,dc=example,dc=com"));
    let theirs = Digest(subject_digest("cn=alice,ou=contractors,dc=example,dc=com"));
    assert_eq!(ours, Digest(subject_digest("CN=Alice,DC=Example,DC=com")), "a DN's case is not a new subject");
    let ldap =
        |n: u8, subject: Digest| IdentityCmd { cred: OPS, op: IdentityOp::LdapSignIn { id: sid(n), install, subject } };
    assert_eq!(ldap(0, ours).format(), graftyard_identity::IDENTITY_FORMAT_V11);
    assert_eq!(refused(w.identity_cmd(alice, ldap(1, ours))), IdentityErr::WrongMethod, "Builtin takes no LDAP");

    let set = AuthzCmd { cred: as_user(admin), op: AuthzOp::SetInstanceAuth(ldap_config()) };
    assert_eq!(set.format(), graftyard_identity::AUTHZ_FORMAT_V26);
    w.authz_cmd(install, set).unwrap();
    let mine = IdentityCmd { cred: as_user(alice), op: ldap(2, ours).op };
    assert_eq!(refused(w.identity_cmd(alice, mine)), IdentityErr::Forbidden, "only the edge signs in by LDAP");
    let first = w.identity_cmd(alice, ldap(3, ours)).unwrap();
    let g = w.identity(alice);
    let e = g.m(g.leader().unwrap()).entry_at(first.index).unwrap();
    let EntryBody::Events(evs) = &e.body else { panic!("no events") };
    assert_eq!(
        evs.as_slice(),
        [
            IdentityEvent::Sso(SsoEvent::Linked { org: OrgId(install), subject: ours }),
            IdentityEvent::Session(SessionEvent::Started { id: sid(3), method: SignInMethod::Ldap }),
        ]
    );
    w.identity_cmd(alice, ldap(4, ours)).unwrap();
    assert_eq!(refused(w.identity_cmd(alice, ldap(5, theirs))), IdentityErr::OtherSubject);
    let f: IdentityFold = w.identity(alice).fresh_leader();
    assert_eq!(f.sso.get(&OrgId(install)), Some(&ours));
    assert_eq!(f.sessions.get(&sid(4)), Some(&SignInMethod::Ldap));
    assert!(!f.sessions.contains_key(&sid(5)));
    let graftyard_identity::finish::Step::Identity(_, pw) =
        graftyard_identity::edge::sign_in(alice, sid(6), SignInMethod::Password, install)
    else {
        unreachable!()
    };
    assert_eq!(refused(w.identity_cmd(alice, pw)), IdentityErr::WrongMethod, "LDAP replaces the password");
    // An account with a second factor does not sign in by LDAP: `UseFactor` finishes password sign-ins only.
    let codes = (0..RECOVERY_CODES as u8).map(|i| recovery_hash(&recovery_text([i, 1, 2, 3, 4]))).collect();
    let totp = FactorKind::Totp { seed: b"12345678901234567890".to_vec().into_boxed_slice().into() };
    let add = IdentityOp::AddFactor { kind: totp, recovery: Some(codes), proof: None };
    w.identity_cmd(alice, IdentityCmd { cred: as_user(alice), op: add }).unwrap();
    assert_eq!(refused(w.identity_cmd(alice, ldap(7, ours))), IdentityErr::NeedFactor);
    let put = NamesOp::PutAccount { id: alice, suspended: true, sessions_not_before: Timestamp(0) };
    w.names_cmd(ChainId::Names(account_shard(alice)), NamesCmd { cred: OPS, op: put }).unwrap();
    assert_eq!(refused(w.identity_cmd(alice, ldap(8, ours))), IdentityErr::Suspended);

    // Every entry verifies on a fresh follower that replays the log from its start.
    let g = w.identity(alice);
    let m = g.m(g.leader().unwrap());
    let reads = g.reads.clone();
    let mut fold = graftyard_raft::GroupFold::new(IdentityFold::new(alice));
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
    let leader: IdentityFold = w.identity(alice).fresh_leader();
    assert_eq!(fold.fold, leader);
}

/// GHES's SCIM "cannot mix" with LDAP: with SCIM on, the switch to LDAP is refused.
#[test]
fn ldap_and_scim_do_not_mix() {
    let mut w = World::default();
    let admin = acct(0, 2, 1);
    let install = install(&mut w, admin, &[]);
    let saml = InstanceAuth::SamlWith {
        config: SamlConfig {
            sso_url: Url("https://idp.example/sso".into()),
            issuer: "idp".into(),
            certificate: vec![1].into(),
        },
        username_attribute: None,
    };
    w.authz_cmd(install, AuthzCmd { cred: as_user(admin), op: AuthzOp::SetInstanceAuth(saml) }).unwrap();
    w.authz_cmd(install, AuthzCmd { cred: as_user(admin), op: AuthzOp::SetScim { on: true } }).unwrap();
    let to_ldap = || AuthzCmd { cred: as_user(admin), op: AuthzOp::SetInstanceAuth(ldap_config()) };
    assert_eq!(refused(w.authz_cmd(install, to_ldap())), AuthzErr::ScimNeedsSaml);
    w.authz_cmd(install, AuthzCmd { cred: as_user(admin), op: AuthzOp::SetScim { on: false } }).unwrap();
    w.authz_cmd(install, to_ldap()).unwrap();
}
