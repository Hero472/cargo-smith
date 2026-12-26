//! Giving roles to users, and keeping at least one super admin.

use std::time::SystemTime;

use super::Accounts;
use crate::roles::RoleSet;
use crate::stores::{Session, UserChange, UserRecord};
use crate::{AuthError, CurrentUser, Permission, Role};

impl Accounts {
    /// Registers your own roles. Without it, there are only the built-in ones.
    ///
    /// # Panics
    /// If two roles have the same name, or one is [`Role::LEADER`].
    pub fn with_roles(mut self, roles: &[Role]) -> Self {
        self.roles = RoleSet::new(roles);
        self
    }

    /// Finds a role by its name, for example from a request.
    ///
    /// # Errors
    /// [`AuthError::Invalid`] if there is no such role.
    pub fn find_role(&self, name: &str) -> Result<Role, AuthError> {
        self.roles
            .find(name)
            .ok_or(AuthError::Invalid("unknown role"))
    }

    /// Like [`CurrentUser::require`], but asks the database instead of trusting the
    /// token. For actions where 15 minutes with an old role would be too long, such as
    /// payments.
    ///
    /// It also stops users who were blocked or logged out in the meantime. Tokens
    /// without a login, from [`AuthService::stateless_token_pair`](crate::AuthService::stateless_token_pair),
    /// have none to check.
    ///
    /// ```
    /// # use smith_auth::{Accounts, AuthError, CurrentUser, Permission};
    /// const REFUND: Permission = Permission::new("refund");
    ///
    /// async fn refund(accounts: &Accounts, user: CurrentUser) -> Result<(), AuthError> {
    ///     accounts.require_now(&user, REFUND).await?;
    ///     // ...
    ///     Ok(())
    /// }
    /// ```
    ///
    /// # Errors
    /// [`AuthError::Unauthorized`] if the login or the user no longer exists,
    /// [`AuthError::Blocked`], [`AuthError::Forbidden`] without the permission, and
    /// [`AuthError::TwoFactorNeeded`] if their role
    /// [requires it](Self::require_two_factor_for).
    pub async fn require_now(
        &self,
        user: &CurrentUser,
        permission: Permission,
    ) -> Result<(), AuthError> {
        self.current_role_with(user, permission).await.map(|_| ())
    }

    /// Like [`require_now`](Self::require_now), and returns the role.
    pub(super) async fn current_role_with(
        &self,
        user: &CurrentUser,
        permission: Permission,
    ) -> Result<String, AuthError> {
        let role = self.current_role(user).await?;
        self.check_permission(&role, permission)?;
        Ok(role)
    }

    /// The role in the database, if the login is still open and the user not blocked. It
    /// counts only once they have the two-factor login that it may need.
    pub(crate) async fn current_role(&self, user: &CurrentUser) -> Result<String, AuthError> {
        let (user, _) = self.current_login(user).await?;
        if self.two_factor_needed(&user).await? {
            return Err(AuthError::TwoFactorNeeded);
        }
        Ok(user.role)
    }

    /// The user in the database and their login, if it is still open and they are not
    /// blocked. Stateless tokens have none.
    pub(crate) async fn current_login(
        &self,
        user: &CurrentUser,
    ) -> Result<(UserRecord, Option<Session>), AuthError> {
        const ENDED: AuthError = AuthError::Unauthorized("this login has ended");

        let mut session = None;
        if let Some(id) = &user.session_id {
            let found = self.inner.sessions.find(id).await?.ok_or(ENDED)?;
            if found.user_id != user.id || found.expires_at <= SystemTime::now() {
                return Err(ENDED);
            }
            session = Some(found);
        }
        let user = self.inner.users.find_by_id(&user.id).await?;
        let user = user.ok_or(AuthError::Unauthorized("user no longer exists"))?;
        if user.is_blocked() {
            return Err(AuthError::Blocked);
        }
        Ok((user, session))
    }

    pub(super) fn check_permission(
        &self,
        role: &str,
        permission: Permission,
    ) -> Result<(), AuthError> {
        if self.roles.can(role, permission) {
            Ok(())
        } else {
            Err(AuthError::missing(permission))
        }
    }

    /// The user as handlers see them when they log in, with what they still have to do.
    pub(crate) async fn login_user(&self, user: &UserRecord) -> Result<CurrentUser, AuthError> {
        Ok(CurrentUser {
            two_factor_needed: self.two_factor_needed(user).await?,
            profile_needed: self.profile_needed(user).await?,
            ..self.current_user(user)
        })
    }

    /// The user as handlers see them, with the permissions of their role. It does not ask the
    /// database, so [`two_factor_needed`](CurrentUser::two_factor_needed) and
    /// [`profile_needed`](CurrentUser::profile_needed) are always `false`.
    pub fn current_user(&self, user: &UserRecord) -> CurrentUser {
        let role = self.roles.find(&user.role);
        if role.is_none() {
            tracing::warn!(user_id = %user.id, role = %user.role, "unknown role, is it in with_roles?");
        }
        CurrentUser {
            id: user.id.clone(),
            username: user.username.clone(),
            role: Some(user.role.clone()),
            permissions: role.map_or_else(Vec::new, |role| role.permission_names()),
            session_id: None,
            email_unverified: user.email_unverified(),
            two_factor_needed: false,
            profile_needed: false,
            data: serde_json::Value::Null,
        }
    }

    /// Applies a change that takes the power from a super admin, unless nobody else
    /// has it. For other users it just applies the change.
    pub(super) async fn change_unless_last_admin(
        &self,
        user: &UserRecord,
        change: UserChange,
        undo: UserChange,
    ) -> Result<bool, AuthError> {
        const LAST: &str = "the last super admin cannot be removed";

        let users = &self.inner.users;
        if user.role != Role::SUPER_ADMIN.as_str() || !can_log_in(user) {
            return Ok(users.update(&user.id, change).await?);
        }
        if self.active_super_admins().await? <= 1 {
            return Err(AuthError::Forbidden(LAST.into()));
        }
        let changed = users.update(&user.id, change).await?;
        // Two super admins may remove each other at the same moment.
        if self.active_super_admins().await? == 0 {
            users.update(&user.id, undo).await?;
            return Err(AuthError::Forbidden(LAST.into()));
        }
        Ok(changed)
    }

    async fn active_super_admins(&self) -> Result<usize, AuthError> {
        let admins = self.inner.users.find_by_role(Role::SUPER_ADMIN.as_str());
        let admins = admins.await?;
        Ok(admins.iter().filter(|user| can_log_in(user)).count())
    }
}

/// Someone who has not accepted their invitation may never do so.
fn can_log_in(user: &UserRecord) -> bool {
    !user.is_blocked() && !user.is_invited()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::test_utils::{accounts, user_with_role};
    use crate::{AuthService, generate_secret};

    const EDIT: Permission = Permission::new("edit");
    const EDITOR: Role = Role::new("editor").can(&[EDIT]);

    #[actix_web::test]
    async fn new_roles_arrive_with_the_next_refresh() {
        let accounts = accounts().with_roles(&[EDITOR]);
        let auth = AuthService::new(generate_secret()).unwrap();
        let user = user_with_role(&accounts, "ana", Role::USER).await;
        let current = |token: &str| CurrentUser::from(auth.verify_access_token(token).unwrap());

        let tokens = accounts.issue_tokens(&auth, &user).await.unwrap();
        assert!(!current(&tokens.access_token).can(EDIT));
        assert!(
            accounts
                .as_system()
                .change_role(&user.id, EDITOR)
                .await
                .unwrap()
        );
        let tokens = accounts.refresh_tokens(&auth, &tokens.refresh_token).await;
        let ana = current(&tokens.unwrap().access_token);
        assert!(ana.can(EDIT) && ana.has_role(EDITOR) && !ana.is_admin());
        assert!(!ana.can(Permission::BLOCK_USERS));

        assert!(
            !accounts
                .as_system()
                .change_role("nobody", EDITOR)
                .await
                .unwrap()
        );
        assert!(accounts.find_role("editor").is_ok());
        for unknown in [Role::new("typo"), Role::new("Editor")] {
            assert!(accounts.find_role(unknown.as_str()).is_err());
            assert!(
                accounts
                    .as_system()
                    .change_role(&user.id, unknown)
                    .await
                    .is_err()
            );
        }
    }

    #[actix_web::test]
    async fn require_now_does_not_trust_old_tokens() {
        let accounts = accounts().with_roles(&[EDITOR]);
        let auth = AuthService::new(generate_secret()).unwrap();
        let user = user_with_role(&accounts, "ana", EDITOR).await;
        let login = async || {
            let tokens = accounts.issue_tokens(&auth, &user).await.unwrap();
            CurrentUser::from(auth.verify_access_token(&tokens.access_token).unwrap())
        };
        let now = async |ana: &CurrentUser| accounts.require_now(ana, EDIT).await;
        let system = accounts.as_system();

        // The token still works for `require` each time, but not for `require_now`.
        let ana = login().await;
        now(&ana).await.unwrap();
        system.change_role(&user.id, Role::USER).await.unwrap();
        assert!(ana.require(EDIT).is_ok());
        assert!(matches!(now(&ana).await, Err(AuthError::Forbidden(_))));
        system.change_role(&user.id, EDITOR).await.unwrap();
        now(&ana).await.unwrap();

        accounts.logout(&ana).await.unwrap();
        assert!(ana.require(EDIT).is_ok());
        assert!(matches!(now(&ana).await, Err(AuthError::Unauthorized(_))));

        // Logins of someone else do not count.
        let bob = user_with_role(&accounts, "bob", EDITOR).await.id;
        let mixed = CurrentUser {
            id: bob,
            ..login().await
        };
        assert!(matches!(now(&mixed).await, Err(AuthError::Unauthorized(_))));

        let ana = login().await;
        system.block(&user.id, None, None).await.unwrap();
        assert!(now(&ana).await.is_err());
        let ana = CurrentUser {
            session_id: None,
            ..ana
        };
        assert!(matches!(now(&ana).await, Err(AuthError::Blocked)));
    }

    #[actix_web::test]
    async fn the_last_super_admin_stays() {
        let accounts = accounts();
        let ana = user_with_role(&accounts, "ana", Role::SUPER_ADMIN).await.id;
        let bob = user_with_role(&accounts, "bob", Role::SUPER_ADMIN).await.id;
        let refused = |result| matches!(result, Err(AuthError::Forbidden(_)));

        assert!(accounts.as_system().block(&bob, None, None).await.unwrap());
        assert!(refused(
            accounts.as_system().change_role(&ana, Role::ADMIN).await
        ));
        assert!(refused(accounts.as_system().block(&ana, None, None).await));
        assert!(refused(accounts.as_system().delete_user(&ana).await));
        let same = accounts
            .as_system()
            .change_role(&ana, Role::SUPER_ADMIN)
            .await;
        assert!(same.unwrap());

        assert!(accounts.as_system().unblock(&bob).await.unwrap());
        assert!(accounts.as_system().delete_user(&ana).await.unwrap());
        assert!(refused(accounts.as_system().delete_user(&bob).await));
    }
}
