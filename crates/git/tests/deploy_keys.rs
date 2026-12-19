//! G32's deploy keys (`graftyard_git::deploy_keys`; `decisions/DECISIONS.md`, "`deploy-keys`") on three real
//! repository members: who may add and delete one, and what a push under one may do. Every case ends with the members
//! agreeing.

mod common;
use common::*;

use graftyard_git::deploy_keys::{REPO_FORMAT_DEPLOY_KEYS, deploy_key, deploy_keys};
use graftyard_git::repo::{Push, PushErr};
use graftyard_identity::{CredentialRefusal, Fingerprint, key_fingerprint};

/// An Ed25519 public key whose blob is 32 bytes of `n`, and its fingerprint.
fn key(n: u8) -> (Box<str>, Fingerprint) {
    let mut blob = Vec::new();
    for part in [&b"ssh-ed25519"[..], &[n; 32][..]] {
        blob.extend_from_slice(&(part.len() as u32).to_be_bytes());
        blob.extend_from_slice(part);
    }
    let text = format!("ssh-ed25519 {}", graftyard_git::pack::b64::encode(&blob));
    let fp = key_fingerprint(&text).expect("an Ed25519 key");
    (text.into(), fp)
}

/// The fingerprint's `Tokens` row, as the edge's `AddSshKey` commits it before `AddDeployKey`.
fn claim(w: &mut World, fp: Fingerprint, adder: i64, repo: RepoId) {
    w.ident.tokens.apply(&TokensEvent::SshKey { fingerprint: fp, account: AccountId(DbId(adder)), repo: Some(repo) });
}

fn add(w: &mut World, who: Principal, n: u8, read_only: bool) -> Result<IssueOut, IssueErr> {
    let (key, fingerprint) = key(n);
    out(w, who, IssueOp::AddDeployKey { fingerprint, key, title: "deploy".into(), read_only })
}

fn out(w: &mut World, who: Principal, op: IssueOp<graftyard_git::blob::BlobRef>) -> Result<IssueOut, IssueErr> {
    match w.commit(issue(who, op)) {
        Ok(RepoOut::Issue(c)) => Ok(c.out),
        Err(RepoErr::Issue { err, .. }) => Err(err),
        o => panic!("{o:?}"),
    }
}

/// A push under the deploy key `fp` of `repo`, added by `adder`.
fn by_key(adder: i64, fp: Fingerprint, repo: RepoId, r: &str, n: u32) -> Push {
    let who = Principal { credential: Credential::DeployKey { fingerprint: fp, repo }, ..user(adder) };
    push(who, vec![up(r, None, Some(oid(n)))], &[])
}

fn pushed(o: &Result<RepoOut, RepoErr>) -> bool {
    matches!(o, Ok(RepoOut::Push(p)) if p.refs.iter().all(|(_, r)| *r == RefOutcome::Ok))
}

/// Members agree on both tiers' digests.
fn agree(w: &mut World) {
    use graftyard_fold::fold_digest;
    use graftyard_types::Tier;
    w.settle();
    let d: Vec<_> = w
        .repo
        .members
        .iter()
        .map(|m| {
            let f = &m.group_fold().fold;
            (fold_digest(&*f.core, Tier::Core), fold_digest(&*f.meta, Tier::Metadata))
        })
        .collect();
    assert!(d.windows(2).all(|x| x[0] == x[1]), "{d:?}");
}

/// Only an admin adds or deletes a deploy key, and only after its `Tokens` row names this repository and the adder;
/// text that does not hash to the fingerprint is refused; an agent is refused; a retry answers the row it left.
#[test]
fn only_an_admin_adds_and_deletes_a_deploy_key_and_only_once_its_tokens_row_names_the_repository() {
    let mut w = World::new();
    let (_, fp) = key(1);
    // No `Tokens` row yet: the commit point has not happened.
    assert!(matches!(add(&mut w, user(OWNER), 1, false), Err(IssueErr::Invalid(_))));
    // A row for another repository, or added by someone else, is not this key's commit point.
    claim(&mut w, fp, OWNER, RepoId(DbId(8)));
    assert!(matches!(add(&mut w, user(OWNER), 1, false), Err(IssueErr::Invalid(_))));
    claim(&mut w, fp, WRITER, REPO);
    assert!(matches!(add(&mut w, user(OWNER), 1, false), Err(IssueErr::Invalid(_))));
    claim(&mut w, fp, OWNER, REPO);
    // A writer is not an admin.
    assert_eq!(add(&mut w, user(WRITER), 1, false), Err(IssueErr::Forbidden));
    // Text that is not the fingerprint's key.
    let (other, _) = key(2);
    let op = IssueOp::AddDeployKey { fingerprint: fp, key: other, title: "x".into(), read_only: false };
    assert!(matches!(out(&mut w, user(OWNER), op), Err(IssueErr::Invalid(_))));
    // An agent may not edit deploy keys (DESIGN's agent rules).
    assert!(matches!(add(&mut w, app(CLAUDE), 1, false), Err(IssueErr::Agent(_)) | Err(IssueErr::Forbidden)));
    assert_eq!(add(&mut w, user(OWNER), 1, true), Ok(IssueOut::Created));
    // A retry after the row committed changes nothing.
    assert_eq!(add(&mut w, user(OWNER), 1, false), Ok(IssueOut::Created));
    let f = w.fold();
    let rec = deploy_key(&*f.core, &fp).expect("the row");
    assert!(rec.read_only, "the first add's level stands");
    assert_eq!(rec.added_by, AccountId(DbId(OWNER)));
    assert_eq!(deploy_keys(&*f.core).len(), 1);
    let del = |fingerprint| IssueOp::DeleteDeployKey { fingerprint };
    assert_eq!(out(&mut w, user(WRITER), del(fp)), Err(IssueErr::Forbidden));
    assert_eq!(out(&mut w, user(OWNER), del(fp)), Ok(IssueOut::Done));
    assert_eq!(out(&mut w, user(OWNER), del(fp)), Err(IssueErr::NotFound));
    assert!(deploy_keys(&*w.fold().core).is_empty());
    agree(&mut w);
}

/// A write key pushes to its own repository even though its adder only reads there; a read-only key does not push; a
/// key pushes to no other repository, not even one its adder may write; a key whose `Tokens` row names another
/// repository, or is gone, is refused 401; the push names the adder as its actor.
#[test]
fn a_deploy_key_pushes_only_to_its_own_repository_at_its_rows_level() {
    let mut w = World::new();
    let (rw, ro) = (key(1).1, key(2).1);
    // READER only reads `repo:7`, and adds keys as the owner would (`AddDeployKey` checks the adder is an admin; here
    // the rows are set directly, as the edge's two commits would leave them for a key the owner added for READER).
    for (fp, read_only) in [(rw, false), (ro, true)] {
        claim(&mut w, fp, OWNER, REPO);
        let n = if read_only { 2 } else { 1 };
        assert_eq!(add(&mut w, user(OWNER), n, read_only), Ok(IssueOut::Created));
    }
    // The owner's write key pushes, under the 32.69 form, and the push names the owner.
    let p = by_key(OWNER, rw, REPO, "refs/heads/k", 10);
    assert_eq!(graftyard_raft::Command::format(&p), REPO_FORMAT_DEPLOY_KEYS);
    assert_eq!(Push::from_wire(&p.to_wire()), Ok(p.clone()));
    let o = w.commit(RepoCmd::Push(p));
    assert!(pushed(&o), "{o:?}");
    let f = w.fold();
    assert_eq!(tiers::get_rec::<ObjectId>(&*f.core, "ref", &[tiers::ref_key(&name("refs/heads/k"))]), Some(oid(10)));
    // The read-only key does not.
    let o = w.commit(RepoCmd::Push(by_key(OWNER, ro, REPO, "refs/heads/r", 11)));
    assert!(matches!(o, Err(RepoErr::Push(PushErr::Forbidden))), "{o:?}");
    // The write key on another repository's push: refused 401 there, since its row names `repo:7`.
    let o = w.commit(RepoCmd::Push(by_key(OWNER, rw, RepoId(DbId(8)), "refs/heads/o", 12)));
    assert!(matches!(o, Err(RepoErr::Push(PushErr::Unauthorized(CredentialRefusal::WrongAccount)))), "{o:?}");
    // The key re-homed to `repo:8` while `repo:7`'s row was left behind (a delete whose second step did not land): its
    // credential names `repo:8`, so `repo:7`'s stale row grants it nothing here.
    claim(&mut w, rw, OWNER, RepoId(DbId(8)));
    let o = w.commit(RepoCmd::Push(by_key(OWNER, rw, RepoId(DbId(8)), "refs/heads/h", 14)));
    assert!(matches!(o, Err(RepoErr::Push(PushErr::Forbidden))), "{o:?}");
    claim(&mut w, rw, OWNER, REPO);
    // Its row removed (the edge's `DELETE` removes the `Tokens` row first): refused 401.
    w.ident.tokens.apply(&TokensEvent::SshKeyRemoved { fingerprint: rw });
    let o = w.commit(RepoCmd::Push(by_key(OWNER, rw, REPO, "refs/heads/g", 13)));
    assert!(matches!(o, Err(RepoErr::Push(PushErr::Unauthorized(CredentialRefusal::NoToken)))), "{o:?}");
    agree(&mut w);
}

/// A write key's level is the row's, not its adder's: READER, who only reads `repo:7`, cannot push with a token, but a
/// write deploy key whose row names READER as the adder pushes; and the key's principal is malformed outside its own
/// form. (A user's SSH key whose row names a repository stays no user: `push.rs`, bf52.)
#[test]
fn a_write_key_acts_at_its_rows_level_not_its_adders_and_rides_only_32_69() {
    let mut w = World::new();
    let (_, fp) = key(3);
    claim(&mut w, fp, OWNER, REPO);
    assert_eq!(add(&mut w, user(OWNER), 3, false), Ok(IssueOut::Created));
    // Rewrite the adder in the `Tokens` row and the core row to READER, as if READER (then an admin) had added it.
    claim(&mut w, fp, READER, REPO);
    let o = w.commit(RepoCmd::Push(by_key(READER, fp, REPO, "refs/heads/k", 20)));
    assert!(pushed(&o), "{o:?}");
    // READER with a token cannot push.
    let o = w.commit(RepoCmd::Push(push(user(READER), vec![up("refs/heads/t", None, Some(oid(21)))], &[])));
    assert!(matches!(o, Err(RepoErr::Push(PushErr::Forbidden))), "{o:?}");
    // A deploy key's principal is malformed under 32.26 and outside a push.
    let p = by_key(READER, fp, REPO, "refs/heads/m", 23);
    let mut forged = p.to_wire();
    forged[2..4].copy_from_slice(&graftyard_git::repo::REPO_FORMAT_SSH.version.to_be_bytes());
    assert!(Push::from_wire(&forged).is_err());
    let b = graftyard_git::repo::principal_bytes(&p.actor);
    assert!(graftyard_git::repo::principal_from_bytes(&b).is_err());
    agree(&mut w);
}

/// F90's Actions access level (`graftyard_git::actions_access`, 32.70), beside the deploy keys as another admin-only
/// repository setting: only an admin sets it, an agent is refused, a public repository refuses it as GHES does, and the
/// row reads back on every member.
#[test]
fn only_an_admin_sets_a_private_repositorys_actions_access_level() {
    use graftyard_git::actions_access::{AccessLevel, REPO_FORMAT_ACTIONS_ACCESS, level};
    let mut w = World::new();
    let set = |l| IssueOp::SetActionsAccess(l);
    assert_eq!(level(&*w.fold().core), AccessLevel::None, "no row reads as none");
    let call = issue(user(OWNER), set(AccessLevel::Organization));
    assert_eq!(graftyard_raft::Command::format(&call), REPO_FORMAT_ACTIONS_ACCESS);
    assert_eq!(out(&mut w, user(WRITER), set(AccessLevel::Organization)), Err(IssueErr::Forbidden));
    w.flag(claude_row());
    let agent = out(&mut w, app(CLAUDE), set(AccessLevel::Organization));
    assert!(matches!(agent, Err(IssueErr::Agent(_))), "{agent:?}");
    assert_eq!(out(&mut w, user(OWNER), set(AccessLevel::Organization)), Ok(IssueOut::Done));
    assert_eq!(level(&*w.fold().core), AccessLevel::Organization);
    // A public repository has no access level to set.
    let public =
        graftyard_git::issues::RepoSettings { visibility: graftyard_identity::Visibility::Public, ..settings() };
    assert_eq!(out(&mut w, user(OWNER), IssueOp::Settings(public)), Ok(IssueOut::Done));
    assert!(matches!(out(&mut w, user(OWNER), set(AccessLevel::User)), Err(IssueErr::Invalid(_))));
    assert_eq!(level(&*w.fold().core), AccessLevel::Organization);
    agree(&mut w);
}

/// F385: a restore's `RestoreAccess` (32.71), the operator's only, removes an outside collaborator and lowers another
/// as the source's rows past the cutoff did, deletes a deploy key, never raises a permission, writes nothing for a row
/// already gone or a rerun, and is refused under a user's credential; the entries verify in 32.71 alone.
#[test]
fn a_restore_removes_collaborators_and_deploy_keys_again() {
    use graftyard_git::issue_ops::collaborator;
    use graftyard_git::restore_access::{REPO_FORMAT_RESTORE_ACCESS, RestoreAccess, RestoreAccessCmd};
    use graftyard_identity::RepoPermission::{Admin, Read, Write};
    let mut w = World::new();
    let (who, ann, bob, cyd) = (|n| AccountId(DbId(n)), 201, 202, 203);
    w.record_in(
        REPO_FORMAT_DEPLOY_KEYS,
        vec![
            RepoEvent::Collaborator { who: who(ann), permission: Some(Admin) },
            RepoEvent::Collaborator { who: who(bob), permission: Some(Admin) },
            RepoEvent::Collaborator { who: who(cyd), permission: Some(Read) },
        ],
    );
    let (k, fp) = key(9);
    claim(&mut w, fp, OWNER, REPO);
    assert_eq!(
        out(
            &mut w,
            user(OWNER),
            IssueOp::AddDeployKey { fingerprint: fp, key: k, title: "d".into(), read_only: false }
        ),
        Ok(IssueOut::Created)
    );
    let ops = vec![
        RestoreAccess::DeployKey { fingerprint: fp },
        RestoreAccess::Collaborator { who: who(ann), to: None },
        RestoreAccess::Collaborator { who: who(bob), to: Some(Write) },
        // Raised past the cutoff: the restored Read stays Read.
        RestoreAccess::Collaborator { who: who(cyd), to: Some(Admin) },
        // Added past the cutoff: no row, nothing to remove.
        RestoreAccess::Collaborator { who: who(204), to: Some(Write) },
    ];
    let own = CredentialShard { account: Some(AccountId(DbId(OWNER))), key: None };
    let as_user = RestoreAccessCmd { cred: own, ops: ops.clone() };
    assert!(matches!(w.commit(RepoCmd::RestoreAccess(as_user)), Err(RepoErr::RestoreAccess(_))), "the owner's own");
    let cmd = RepoCmd::RestoreAccess(RestoreAccessCmd { cred: CredentialShard::NONE, ops });
    assert_eq!(w.commit(cmd.clone()), Ok(RepoOut::RestoreAccess(3)));
    let f = w.fold();
    assert_eq!(collaborator(&*f.core, who(ann)), None);
    assert_eq!(collaborator(&*f.core, who(bob)), Some(Write));
    assert_eq!(collaborator(&*f.core, who(cyd)), Some(Read));
    assert_eq!(collaborator(&*f.core, who(204)), None);
    assert!(deploy_keys(&*f.core).is_empty());
    assert_eq!(w.commit(cmd), Ok(RepoOut::RestoreAccess(0)), "a rerun writes nothing");
    let l = w.repo.leader();
    let last = w.repo.members[l.0 as usize]
        .log()
        .iter()
        .rev()
        .find(|e| matches!(e.body, graftyard_raft::EntryBody::Events(_)));
    assert_eq!(last.map(|e| e.format), Some(REPO_FORMAT_RESTORE_ACCESS));
    agree(&mut w);
}
