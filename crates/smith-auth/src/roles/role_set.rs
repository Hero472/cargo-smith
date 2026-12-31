//! The rules about who has power over whom.

use std::sync::Arc;

use super::{Permission, Role};
use crate::AuthError;

/// The roles of an app, the built-in ones included.
///
/// Users are stored with the name of their role. A name that is not known, such as
/// that of a role you removed, has no permissions, and only admins have power over it.
#[derive(Clone)]
pub struct RoleSet(Arc<[Role]>);

impl RoleSet {
    /// # Errors
    /// If two roles have the same name, or one is [`Role::LEADER`].
    pub fn new(custom: &[Role]) -> Result<Self, AuthError> {
        let mut roles = vec![Role::SUPER_ADMIN, Role::ADMIN, Role::USER];
        for role in custom {
            if *role == Role::LEADER {
                return Err(AuthError::setup("`leader` is a role of teams"));
            }
            if roles.contains(role) {
                let name = role.as_str();
                return Err(AuthError::setup(format!(
                    "the role `{name}` is defined twice"
                )));
            }
            roles.push(*role);
        }
        Ok(Self(roles.into()))
    }

    pub fn find(&self, name: &str) -> Option<Role> {
        self.0.iter().find(|role| role.as_str() == name).copied()
    }

    pub fn can(&self, role: &str, permission: Permission) -> bool {
        is_admin(role) || self.find(role).is_some_and(|role| role.has(permission))
    }

    /// Whether `role` has power over users with the role `other`.
    pub fn has_power_over(&self, role: &str, other: &str) -> bool {
        if role == Role::SUPER_ADMIN.as_str() {
            true
        } else if is_admin(other) {
            false
        } else if role == Role::ADMIN.as_str() {
            true
        } else {
            self.find(role)
                .is_some_and(|role| other == Role::USER.as_str() || role.is_above(other))
        }
    }

    /// Whether `role` may give someone the role `new`.
    ///
    /// Not if `new` can do more, or they could get around their limits with the help
    /// of a second account.
    pub fn may_give(&self, role: &str, new: Role) -> bool {
        self.has_power_over(role, new.as_str())
            && (is_admin(role) || self.find(role).is_some_and(|role| role.covers(new)))
    }
}

/// Whether it is the name of a role that can do everything.
pub fn is_admin(role: &str) -> bool {
    [Role::SUPER_ADMIN, Role::ADMIN]
        .iter()
        .any(|admin| admin.as_str() == role)
}

#[cfg(test)]
mod tests {
    use super::*;

    const EDIT: Permission = Permission::new("edit");
    const DEPLOY: Permission = Permission::new("deploy");
    const EDITOR: Role = Role::new("editor").can(&[EDIT]);
    const DEVELOPER: Role = Role::new("developer").can(&[DEPLOY]);
    /// Manages both, but cannot deploy.
    const LEAD: Role =
        Role::new("lead")
            .can(&[EDIT])
            .manages(&[EDITOR, DEVELOPER, HELPER, Role::ADMIN]);
    /// Can do nothing, but has power that a lead does not.
    const HELPER: Role = Role::new("helper").manages(&[OTHER]);
    const OTHER: Role = Role::new("other");

    fn roles() -> RoleSet {
        RoleSet::new(&[EDITOR, DEVELOPER, LEAD, HELPER, OTHER]).unwrap()
    }

    #[test]
    fn roles_have_their_own_permissions() {
        let roles = roles();
        assert!(roles.can("editor", EDIT) && !roles.can("editor", DEPLOY));
        assert!(!roles.can("developer", EDIT) && roles.can("developer", DEPLOY));
        for admin in ["admin", "super_admin"] {
            assert!(roles.can(admin, EDIT) && roles.can(admin, DEPLOY));
        }
        for nobody in ["user", "removed", ""] {
            assert!(!roles.can(nobody, EDIT), "{nobody}");
        }
    }

    #[test]
    fn power_follows_the_hierarchy() {
        // Each role, and all it has power over
        let expected: [(&str, &[&str]); 8] = [
            (
                "super_admin",
                &[
                    "super_admin",
                    "admin",
                    "lead",
                    "editor",
                    "developer",
                    "user",
                    "removed",
                ],
            ),
            ("admin", &["lead", "editor", "developer", "user", "removed"]),
            ("lead", &["editor", "developer", "user"]),
            ("editor", &["user"]),
            ("developer", &["user"]),
            ("user", &["user"]),
            ("removed", &[]),
            ("", &[]),
        ];
        let roles = roles();
        for (role, below) in expected {
            for (other, _) in &expected[..7] {
                assert_eq!(
                    roles.has_power_over(role, other),
                    below.contains(other),
                    "{role} over {other}"
                );
            }
        }
    }

    #[test]
    fn nobody_gives_more_than_they_have() {
        let roles = roles();
        assert!(roles.may_give("lead", EDITOR));
        assert!(roles.may_give("lead", Role::USER));
        for too_much in [DEVELOPER, HELPER, LEAD, Role::ADMIN, Role::SUPER_ADMIN] {
            assert!(!roles.may_give("lead", too_much), "{too_much:?}");
        }
        assert!(!roles.may_give("editor", EDITOR));
        assert!(roles.may_give("admin", LEAD));
        assert!(!roles.may_give("admin", Role::ADMIN));
        assert!(roles.may_give("super_admin", Role::SUPER_ADMIN));
    }

    #[test]
    fn names_are_unique() {
        let twice = RoleSet::new(&[EDITOR, Role::new("editor")]).err().unwrap();
        assert!(twice.to_string().contains("defined twice"), "{twice}");
    }
}
