//! F229's network world on the real members of `common`: a root `repo:7` and its fork `repo:70`, each its own three
//! `Member<RepoCmd>`, with GC started on both and the network chain listing the fork. Shared by `network_gc.rs` and
//! the site's own test of the network dep (`workers/site/src/family.rs`), which routes every dep through the site's
//! codec (`Ident::wire`).

use super::*;
use graftyard_git::gc::{self, GcCmd, GcEvent, NetworkStep, REPO_FORMAT_GC};
use graftyard_git::{PackId, Promoted};
use graftyard_identity::NetworkRows;
use graftyard_types::{Index, NetworkId};

pub const FORK: RepoId = RepoId(DbId(70));
pub const DAY: u64 = 86_400_000;

pub fn stored(n: u128) -> PackRef {
    PackRef::Stored {
        id: PackId(Ulid(n)),
        checksum: graftyard_types::Digest([n as u8; 32]),
        bytes: 100,
        sites: graftyard_types::SiteSet(7),
    }
}

pub fn leader_index(w: &World) -> Index {
    let l = w.repo.leader();
    w.repo.members[l.0 as usize].state().applied
}

/// Root and fork with GC started on both, a stored promotion on each, and the network chain listing the fork.
pub fn net_world() -> World {
    let mut w = World::new();
    let grant = AuthzEvent::Grant {
        repo: FORK,
        grantee: UserId(AccountId(DbId(WRITER))),
        permission: Some(graftyard_identity::RepoPermission::Write),
    };
    w.ident.owner.apply(&grant);
    w.record_in(REPO_FORMAT_GC, vec![RepoEvent::Gc(GcEvent::Start)]);
    promote(&mut w, 1);
    w.add_repo(FORK);
    w.switch(FORK);
    let genesis = RepoEvent::Genesis {
        owner: AccountId(DbId(OWNER)),
        network: NetworkId::of_root(REPO),
        name: graftyard_identity::RepoName::parse("r").unwrap(),
        fork_of: Some((REPO, Index(3))),
    };
    w.record_in(graftyard_git::issue_ops::call::REPO_FORMAT_FORKS, vec![genesis]);
    w.record_in(REPO_FORMAT_GC, vec![RepoEvent::Gc(GcEvent::Start)]);
    promote(&mut w, 2);
    w.switch(REPO);
    let mut forks = std::collections::BTreeMap::new();
    forks.insert(FORK, REPO);
    w.ident.networks = vec![NetworkRows { network: Some(NetworkId::of_root(REPO)), forks }];
    refresh(&mut w);
    w
}

pub fn promote(w: &mut World, n: u128) {
    let from = w.fold().promoted().map_or(Index(1), |p| Index(p.to.0 + 1));
    let to = leader_index(w);
    w.record_in(REPO_FORMAT_GC, vec![RepoEvent::Promoted(Promoted { from, to, pack: stored(n) })]);
}

/// Both chains' dep answers as their leaders read them now.
pub fn refresh(w: &mut World) {
    let was = w.current;
    let mut rows = Vec::new();
    for r in [REPO, FORK] {
        w.switch(r);
        rows.push(graftyard_git::repo::base_rows(&w.fold()).expect("a repository"));
    }
    w.ident.bases = rows;
    w.switch(was);
}

pub fn on<T>(w: &mut World, r: RepoId, f: impl FnOnce(&mut World) -> T) -> T {
    let was = w.current;
    w.switch(r);
    let t = f(w);
    w.switch(was);
    t
}

pub fn member(w: &mut World, r: RepoId) -> gc::MemberRoots {
    on(w, r, |w| {
        let f = w.fold();
        let at = leader_index(w);
        gc::MemberRoots::read(&*f.core, r, at, f.refs().into_iter().map(|(_, o)| o))
    })
}

/// The root's next network step, read as the leader reads it, with `expire` asked for.
pub fn step(w: &mut World, expire: Vec<Index>) -> NetworkStep {
    let m = member(w, FORK);
    let f = w.fold();
    let at = leader_index(w);
    let root = gc::RunInputs::read(&*f.core, at, f.refs().into_iter().map(|(_, o)| o), expire);
    gc::network_step(&*f.core, root, &[m])
}

/// A network run committed through `GcCmd::Collect` on the root, `live` and `cruft` standing in for the shard's
/// packs. Its outcome.
pub fn run(w: &mut World, s: NetworkStep, live: u128, cruft: Option<u128>) -> RepoOutcome {
    let NetworkStep::Run { inputs, members, confirms } = s else { panic!("not a run: {s:?}") };
    refresh(w);
    let net = inputs.network(stored(live), cruft.map(stored), members, confirms);
    let request = w.rid();
    w.commit(RepoCmd::Gc(GcCmd::Collect { run: Box::new(net), forks: vec![FORK], request }))
}

/// `step` then `run`.
pub fn go(w: &mut World, expire: Vec<Index>, live: u128, cruft: Option<u128>) -> RepoOutcome {
    let s = step(w, expire);
    run(w, s, live, cruft)
}

pub fn seen(w: &mut World) -> RepoOutcome {
    refresh(w);
    let request = w.rid();
    on(w, FORK, |w| w.commit(RepoCmd::Gc(GcCmd::Seen { root: REPO, request })))
}

/// Two network runs 40 days apart past both chains' `RESTORE_WINDOW`: the first writes a cruft generation, the
/// second expires it. The expiring run's index.
pub fn expire(w: &mut World) -> Index {
    assert!(matches!(go(w, Vec::new(), 10, Some(11)), Ok(RepoOut::Gc)));
    let first = gc::cruft(&*w.fold().core)[0].0;
    w.now = Timestamp(w.now.0 + 40 * DAY);
    let o = go(w, vec![first], 12, None);
    assert!(matches!(o, Ok(RepoOut::Gc)), "{o:?}");
    let e = gc::net_expired(&*w.fold().core).expect("an expiring network run");
    assert_eq!(e, leader_index(w));
    e
}
