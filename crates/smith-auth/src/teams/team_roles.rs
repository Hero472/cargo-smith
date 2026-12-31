//! The rules about who has power over whom inside a team.

use std::sync::Arc;

use crate::{AuthError, Permission, Role};

/// Why someone may change a team.
pub enum Authority {
    /// Manages all teams of the app, from the outside.
    Outside,
    /// Is a member with this role.
    Member(String),
}

/// The roles that teams can use, the leader included.
#[derive(Clone)]
pub struct TeamRoles(Arc<[Role]>);

impl TeamRoles {
    /// # Errors
    /// If two roles have the same name, or one is a built-in role of the app.
    pub fn new(custom: &[Role]) -> Result<Self, AuthError> {
        let mut roles = vec![Role::LEADER];
        for role in custom {
            let name = role.as_str();
            if [Role::SUPER_ADMIN, Role::ADMIN, Role::USER].contains(role) {
                return Err(AuthError::setup(format!(
                    "`{name}` is a role of the app and not of a team"
                )));
            }
            if roles.contains(role) {
                return Err(AuthError::setup(format!(
                    "the team role `{name}` is defined twice"
                )));
            }
            roles.push(*role);
        }
        Ok(Self(roles.into()))
    }

    pub fn find(&self, name: &str) -> Option<Role> {
        self.0.iter().find(|role| role.as_str() == name).copied()
    }

    pub fn can(&self, authority: &Authority, permission: Permission) -> bool {
        match authority {
            Authority::Outside => true,
            Authority::Member(role) if is_leader(role) => true,
            Authority::Member(role) => self.find(role).is_some_and(|role| role.has(permission)),
        }
    }

    /// Whether someone has power over members with the role `other`.
    ///
    /// Leaders have none over each other, so a new one cannot take the team away from
    /// whoever trusted them.
    pub fn has_power_over(&self, authority: &Authority, other: &str) -> bool {
        match authority {
            Authority::Outside => true,
            Authority::Member(_) if is_leader(other) => false,
            Authority::Member(role) if is_leader(role) => true,
            Authority::Member(role) => self.find(role).is_some_and(|role| role.is_above(other)),
        }
    }

    /// Whether someone may give a member the role `new`.
    pub fn may_give(&self, authority: &Authority, new: Role) -> bool {
        match authority {
            Authority::Outside => true,
            Authority::Member(role) if is_leader(role) => true,
            Authority::Member(role) => {
                self.has_power_over(authority, new.as_str())
                    && self.find(role).is_some_and(|role| role.covers(new))
            }
        }
    }
}

pub fn is_leader(role: &str) -> bool {
    role == Role::LEADER.as_str()
}

#[cfg(test)]
mod tests {
    use super::*;

    const EDIT: Permission = Permission::new("edit");
    const DESIGN: Permission = Permission::new("design");
    const EDITOR: Role = Role::new("editor").can(&[EDIT]);
    const DESIGNER: Role = Role::new("designer").can(&[DESIGN]);
    const DEPUTY: Role = Role::new("deputy")
        .can(&[EDIT, Permission::MANAGE_MEMBERS])
        .manages(&[EDITOR, DESIGNER, Role::LEADER]);

    #[test]
    fn power_follows_the_hierarchy() {
        let roles = TeamRoles::new(&[EDITOR, DESIGNER, DEPUTY]).unwrap();
        let member = |role: &str| Authority::Member(role.into());
        // Each role, all it has power over, and all it can give
        let expected: [(_, &[&str], &[Role]); 5] = [
            (
                Authority::Outside,
                &["leader", "deputy", "editor", "designer", "removed"],
                &[Role::LEADER, DEPUTY, EDITOR, DESIGNER],
            ),
            (
                member("leader"),
                &["deputy", "editor", "designer", "removed"],
                &[Role::LEADER, DEPUTY, EDITOR, DESIGNER],
            ),
            (member("deputy"), &["editor", "designer"], &[EDITOR]),
            (member("editor"), &[], &[]),
            (member("removed"), &[], &[]),
        ];
        for (who, below, gives) in &expected {
            for other in ["leader", "deputy", "editor", "designer", "removed"] {
                let has = roles.has_power_over(who, other);
                assert_eq!(has, below.contains(&other), "{other}");
            }
            for role in [Role::LEADER, DEPUTY, EDITOR, DESIGNER] {
                assert_eq!(roles.may_give(who, role), gives.contains(&role), "{role:?}");
            }
        }
        assert!(roles.can(&member("leader"), DESIGN) && !roles.can(&member("deputy"), DESIGN));
        assert!(!roles.can(&member("admin"), EDIT) && !roles.can(&member("removed"), EDIT));
    }

    #[test]
    fn app_roles_are_not_team_roles() {
        let admin = TeamRoles::new(&[Role::ADMIN]).err().unwrap();
        assert!(admin.to_string().contains("role of the app"), "{admin}");
    }
}
