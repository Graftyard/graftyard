//! Who may use a repository's actions and reusable workflows (`decisions/DECISIONS.md`, "`actions-access`"): GHES
//! 3.22's rule over the two repositories' settings and the source's Actions access level
//! (`graftyard_git::actions_access`). The launch service and both reusable-workflow planners apply it, once repository
//! format 32.70 is enabled, to a source an anonymous caller may not read.

use graftyard_git::actions_access::AccessLevel;
use graftyard_git::issues::RepoSettings;
use graftyard_identity::stateless::{ACTIONS_APP, Grant, actions_installation};
use graftyard_identity::{Access, PermissionSet, RepoScope, Visibility};
use graftyard_types::RepoId;

/// A repository as `may_use` reads it: its id, its `settings` row, and its Actions access level.
#[derive(Clone, Debug)]
pub struct Side {
    pub id: RepoId,
    pub settings: RepoSettings,
    pub level: AccessLevel,
}

impl Side {
    /// The side `core` holds, `None` without a `settings` row.
    pub fn of(id: RepoId, core: &(impl graftyard_fold::Read + ?Sized)) -> Option<Side> {
        let settings = graftyard_git::tiers::get_rec(core, "settings", &[])?;
        Some(Side { id, settings, level: graftyard_git::actions_access::level(core) })
    }
}

/// Whether a workflow in `caller` may use an action or reusable workflow in `source`. A public source, or the
/// caller's own repository, always. Otherwise an internal source only from a private or internal caller and a private
/// source only from a private caller ("Actions and reusable workflows stored in internal repositories cannot be used in
/// public repositories and actions and reusable workflows stored in private repositories cannot be used in public or
/// internal repositories"), and only when the source's level reaches the caller: `user` and `organization` the same
/// owner, `enterprise` the same owner or both owners in the same enterprise.
pub fn may_use(caller: &Side, source: &Side) -> bool {
    use Visibility::{Internal, Private, Public};
    let (c, s) = (&caller.settings, &source.settings);
    if s.visibility == Public || caller.id == source.id {
        return true;
    }
    let visible = match s.visibility {
        Internal => matches!(c.visibility, Private | Internal),
        _ => c.visibility == Private,
    };
    let same_owner = c.owner == s.owner;
    let reaches = match source.level {
        AccessLevel::None => false,
        AccessLevel::User | AccessLevel::Organization => same_owner,
        AccessLevel::Enterprise => same_owner || (s.enterprise.is_some() && c.enterprise == s.enterprise),
    };
    visible && reaches
}

/// The grant behind a shared action's download token (the launch reply's `authentication`): the Actions App's
/// installation on the source's owner, the source alone, `contents` and `metadata` read, for the installation token's
/// usual hour, GHES's bound for it ("a scoped installation token ... automatically expires after one hour").
pub fn download_grant(source: &Side) -> Grant {
    let permissions =
        PermissionSet([("contents".into(), Access::Read), ("metadata".into(), Access::Read)].into_iter().collect());
    Grant {
        app: ACTIONS_APP,
        installation: actions_installation(source.settings.owner),
        repos: RepoScope::Selected(smallvec::smallvec![source.id]),
        permissions,
        task: None,
        lifetime_ms: None,
        jti: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use AccessLevel as L;
    use Visibility::{Internal, Private, Public};
    use graftyard_git::refs::RefName;
    use graftyard_types::{AccountId, DbId};

    fn side(id: i64, owner: i64, enterprise: Option<i64>, visibility: Visibility, level: AccessLevel) -> Side {
        Side {
            id: RepoId(DbId(id)),
            level,
            settings: RepoSettings {
                owner: AccountId(DbId(owner)),
                enterprise: enterprise.map(|e| AccountId(DbId(e))),
                visibility,
                default_branch: RefName::parse(b"refs/heads/main").unwrap(),
                archived: false,
                description: None,
                homepage: None,
                topics: Default::default(),
                has_issues: true,
                has_wiki: false,
                has_projects: false,
                merge_methods: Default::default(),
                delete_branch_on_merge: false,
                allow_auto_merge: false,
                allow_update_branch: false,
                check_retention_days: 90,
            },
        }
    }

    /// Every caller visibility against every source visibility and level, all under one owner: the table GHES's
    /// documentation gives, worked out by hand.
    #[test]
    fn the_source_level_and_both_visibilities_decide_under_one_owner() {
        // (source visibility, caller visibility) -> may use, at any level but `none`.
        let allowed = [
            ((Public, Public), true),
            ((Public, Internal), true),
            ((Public, Private), true),
            ((Internal, Public), false),
            ((Internal, Internal), true),
            ((Internal, Private), true),
            ((Private, Public), false),
            ((Private, Internal), false),
            ((Private, Private), true),
        ];
        for ((sv, cv), want) in allowed {
            for level in [L::User, L::Organization, L::Enterprise] {
                let got = may_use(&side(1, 7, None, cv, L::None), &side(2, 7, None, sv, level));
                assert_eq!(got, want, "source {sv:?} {level:?}, caller {cv:?}");
            }
            // `none` shares nothing outside the repository but a public source.
            let none = may_use(&side(1, 7, None, cv, L::None), &side(2, 7, None, sv, L::None));
            assert_eq!(none, sv == Public, "source {sv:?} none, caller {cv:?}");
        }
    }

    /// A repository always uses its own actions, at `none` and as a private repository.
    #[test]
    fn a_repository_uses_its_own_actions_at_none() {
        let s = side(2, 7, None, Private, L::None);
        assert!(may_use(&s, &s));
    }

    /// Another owner: `user` and `organization` refuse it, `enterprise` allows it only when both owners are in the
    /// same enterprise; a source in no enterprise reaches no other owner, even a caller in no enterprise.
    #[test]
    fn another_owner_is_reached_only_through_a_shared_enterprise() {
        let caller = |e| side(1, 8, e, Private, L::None);
        let source = |e, l| side(2, 7, e, Private, l);
        assert!(!may_use(&caller(Some(50)), &source(Some(50), L::Organization)));
        assert!(!may_use(&caller(Some(50)), &source(Some(50), L::User)));
        assert!(may_use(&caller(Some(50)), &source(Some(50), L::Enterprise)));
        assert!(!may_use(&caller(Some(51)), &source(Some(50), L::Enterprise)), "another enterprise");
        assert!(!may_use(&caller(None), &source(None, L::Enterprise)), "no enterprise is not a shared one");
        // Same enterprise, but a public caller of an internal source: the visibility rule still refuses.
        let public = side(1, 8, Some(50), Public, L::None);
        assert!(!may_use(&public, &side(2, 7, Some(50), Internal, L::Enterprise)));
    }

    /// The download token reads the source alone, `contents` and `metadata` read, from the Actions App installed on the
    /// source's owner, for the installation default of one hour.
    #[test]
    fn the_download_grant_names_the_source_alone_for_reads() {
        let g = download_grant(&side(2, 7, None, Private, L::User));
        assert_eq!(g.installation, actions_installation(AccountId(DbId(7))));
        assert_eq!(g.repos, RepoScope::Selected(smallvec::smallvec![RepoId(DbId(2))]));
        assert_eq!(g.permissions.0.len(), 2);
        assert!(g.permissions.0.values().all(|a| *a == Access::Read));
        assert_eq!((g.lifetime_ms, g.jti), (None, None));
    }
}
