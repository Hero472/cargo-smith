//! Giving roles to users, and keeping at least one super admin.

use std::time::SystemTime;

use super::Accounts;
use crate::roles::RoleSet;
use crate::stores::{Session, UserChange, UserRecord};
use crate::{AuthError, CurrentUser, Permission, Registration, Role};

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
    /// [`AuthError::Blocked`], and [`AuthError::Forbidden`] without the permission.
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

    /// The role in the database, if the login is still open and the user not blocked.
    pub(crate) async fn current_role(&self, user: &CurrentUser) -> Result<String, AuthError> {
        Ok(self.current_login(user).await?.0.role)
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

    /// The user as handlers see them, with the permissions of their role.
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
            data: serde_json::Value::Null,
        }
    }

    /// Creates a user with [`Role::SUPER_ADMIN`], unless there is one already. Call it
    /// when the app starts.
    pub async fn create_first_admin(
        &self,
        registration: Registration,
    ) -> Result<Option<UserRecord>, AuthError> {
        if self.has_super_admin().await? {
            return Ok(None);
        }
        let created = self
            .as_system()
            .create_user(registration, Role::SUPER_ADMIN);
        match created.await {
            // Another server that started at the same time was faster.
            Err(AuthError::UsernameTaken | AuthError::EmailTaken)
                if self.has_super_admin().await? =>
            {
                Ok(None)
            }
            result => result.map(Some),
        }
    }

    async fn has_super_admin(&self) -> Result<bool, AuthError> {
        let admins = self.inner.users.find_by_role(Role::SUPER_ADMIN.as_str());
        Ok(!admins.await?.is_empty())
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
        if user.role != Role::SUPER_ADMIN.as_str() || user.is_blocked() {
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
        Ok(admins.iter().filter(|user| !user.is_blocked()).count())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::test_utils::{PASSWORD, accounts, registration, user_with_role};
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
    async fn the_first_admin_is_created_once() {
        let accounts = accounts();
        let create = async |name| {
            let created = accounts.create_first_admin(registration(name, PASSWORD));
            created.await.unwrap()
        };
        let admin = create("admin").await.unwrap();
        assert_eq!(admin.role, "super_admin");
        // Not even after a new name, or with another one in the settings.
        let renamed = accounts.change_username(&admin.id, Some("ana"));
        assert!(renamed.await.unwrap());
        assert!(create("admin").await.is_none());
        assert!(create("other").await.is_none());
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
