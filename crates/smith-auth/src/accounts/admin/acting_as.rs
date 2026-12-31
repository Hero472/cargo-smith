//! Actions on other users, by someone who may not be allowed to.

use std::time::SystemTime;

use crate::stores::UserRecord;
use crate::{Accounts, AuthError, CurrentUser, InTeam, Permission, Registration, Role};

/// Does something to another user if this one may. From [`Accounts::acting_as`].
///
/// Each action needs its [`Permission`], and power over the other user:
///
/// * [`Role::SUPER_ADMIN`] has it over everyone.
/// * [`Role::ADMIN`] has it over everyone but admins and super admins.
/// * Your own roles have it over [`Role::USER`] and the roles they
///   [manage](Role::manages).
///
/// Everything is checked in the database every time, as in
/// [`Accounts::require_now`]. The token of someone who was demoted, blocked or logged
/// out has no power.
///
/// # Errors
/// All actions return [`AuthError::Forbidden`] if they are not allowed.
#[derive(Clone, Copy)]
pub struct ActingAs<'a> {
    pub(crate) accounts: &'a Accounts,
    pub(crate) user: &'a CurrentUser,
}

impl Accounts {
    /// For actions on other users that someone asked for:
    ///
    /// ```
    /// # use smith_auth::{Accounts, AuthError, CurrentUser};
    /// async fn block(accounts: &Accounts, user: CurrentUser, id: &str) -> Result<bool, AuthError> {
    ///     accounts.acting_as(&user).block(id, None, Some("spam")).await
    /// }
    /// ```
    ///
    /// For what the app does by itself, there is [`as_system`](Self::as_system).
    pub fn acting_as<'a>(&'a self, user: &'a CurrentUser) -> ActingAs<'a> {
        ActingAs {
            accounts: self,
            user,
        }
    }
}

impl<'a> ActingAs<'a> {
    /// For changes to a team and its members. See [`InTeam`].
    pub fn in_team(self, team_id: &'a str) -> InTeam<'a> {
        InTeam {
            accounts: self.accounts,
            user: self.user,
            team_id,
        }
    }

    /// Like [`AsSystem::block`](crate::AsSystem::block). Needs [`Permission::BLOCK_USERS`].
    pub async fn block(
        self,
        user_id: &str,
        until: Option<SystemTime>,
        reason: Option<&str>,
    ) -> Result<bool, AuthError> {
        let role = self.role_with(Permission::BLOCK_USERS).await?;
        Ok(self.has_power_over(&role, user_id).await?
            && self
                .accounts
                .as_system()
                .block(user_id, until, reason)
                .await?)
    }

    /// Like [`AsSystem::unblock`](crate::AsSystem::unblock). Needs [`Permission::BLOCK_USERS`].
    pub async fn unblock(self, user_id: &str) -> Result<bool, AuthError> {
        let role = self.role_with(Permission::BLOCK_USERS).await?;
        Ok(self.has_power_over(&role, user_id).await?
            && self.accounts.as_system().unblock(user_id).await?)
    }

    /// Like [`AsSystem::delete_user`](crate::AsSystem::delete_user). Needs [`Permission::DELETE_USERS`].
    pub async fn delete_user(self, user_id: &str) -> Result<bool, AuthError> {
        let role = self.role_with(Permission::DELETE_USERS).await?;
        Ok(self.has_power_over(&role, user_id).await?
            && self.accounts.as_system().delete_user(user_id).await?)
    }

    /// Like [`AsSystem::change_role`](crate::AsSystem::change_role). Needs [`Permission::CHANGE_ROLES`].
    ///
    /// The new role must be one they have power over too, and cannot have permissions
    /// that they lack.
    pub async fn change_role(self, user_id: &str, new: Role) -> Result<bool, AuthError> {
        let role = self.role_with(Permission::CHANGE_ROLES).await?;
        self.check_may_give(&role, new)?;
        Ok(self.has_power_over(&role, user_id).await?
            && self.accounts.as_system().change_role(user_id, new).await?)
    }

    /// Like [`AsSystem::create_user`](crate::AsSystem::create_user). Needs [`Permission::CREATE_USERS`], and for a
    /// role other than [`Role::USER`] also what [`change_role`](Self::change_role) does.
    pub async fn create_user(
        self,
        registration: Registration,
        role: Role,
    ) -> Result<UserRecord, AuthError> {
        self.check_may_create(role).await?;
        self.accounts
            .as_system()
            .create_user(registration, role)
            .await
    }

    /// Whether they can give someone new an account with a role.
    pub(in crate::accounts) async fn check_may_create(self, role: Role) -> Result<(), AuthError> {
        let own = self.role_with(Permission::CREATE_USERS).await?;
        if role != Role::USER {
            self.accounts
                .check_permission(&own, Permission::CHANGE_ROLES)?;
            self.check_may_give(&own, role)?;
        }
        Ok(())
    }

    pub(crate) async fn role_with(self, permission: Permission) -> Result<String, AuthError> {
        self.accounts.current_role_with(self.user, permission).await
    }

    fn check_may_give(self, role: &str, new: Role) -> Result<(), AuthError> {
        // The registered one, in case someone made up another with the same name.
        let new = self.accounts.find_role(new.as_str())?;
        if self.accounts.roles.may_give(role, new) {
            Ok(())
        } else {
            Err(AuthError::Forbidden("you cannot give this role".into()))
        }
    }

    /// Returns `false` if there is no such user, and an error without power over them.
    pub(crate) async fn has_power_over(self, role: &str, user_id: &str) -> Result<bool, AuthError> {
        match self.accounts.inner.users.find_by_id(user_id).await? {
            None => Ok(false),
            Some(user) if self.accounts.roles.has_power_over(role, &user.role) => Ok(true),
            Some(_) => Err(AuthError::Forbidden(
                "you have no power over this user".into(),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::test_utils::{PASSWORD, builder, registration, user_with_role};
    use crate::{AuthService, generate_secret};

    const EDITOR: Role = Role::new("editor").can(&[Permission::BLOCK_USERS]);
    const DEVELOPER: Role = Role::new("developer");
    const LEAD: Role = Role::new("lead")
        .can(&[
            Permission::BLOCK_USERS,
            Permission::CHANGE_ROLES,
            Permission::CREATE_USERS,
        ])
        .manages(&[EDITOR, DEVELOPER]);

    /// Accounts and one user of each role, named after it.
    async fn team() -> (Accounts, impl AsyncFn(&str) -> CurrentUser) {
        let accounts = builder()
            .with_roles(&[EDITOR, DEVELOPER, LEAD])
            .build()
            .unwrap();
        let built_in = [Role::SUPER_ADMIN, Role::ADMIN, Role::USER];
        for role in [EDITOR, DEVELOPER, LEAD].into_iter().chain(built_in) {
            user_with_role(&accounts, role.as_str(), role).await;
        }
        let find = {
            let accounts = accounts.clone();
            async move |name: &str| {
                let user = accounts.find_user(name).await.unwrap().unwrap();
                accounts.current_user(&user)
            }
        };
        (accounts, find)
    }

    #[actix_web::test]
    async fn blocking_needs_permission_and_power() {
        let (accounts, find) = team().await;
        for (who, whom, allowed) in [
            ("editor", "user", true),
            ("editor", "developer", false),
            ("editor", "editor", false),
            ("editor", "admin", false),
            ("developer", "user", false), // no permission
            ("lead", "editor", true),
            ("lead", "lead", false),
            ("lead", "admin", false),
            ("admin", "lead", true),
            ("admin", "admin", false),
            ("admin", "super_admin", false),
            ("super_admin", "admin", true),
        ] {
            let (who_user, id) = (find(who).await, find(whom).await.id);
            let acting = accounts.acting_as(&who_user);
            let blocked = acting.block(&id, None, None).await;
            if allowed {
                assert!(blocked.unwrap(), "{who} blocks {whom}");
                assert!(acting.unblock(&id).await.unwrap());
            } else {
                assert!(
                    matches!(blocked, Err(AuthError::Forbidden(_))),
                    "{who} blocks {whom}"
                );
                let user = accounts.find_user(whom).await.unwrap().unwrap();
                assert!(!user.is_blocked());
            }
        }
        let lead = find("lead").await;
        let missing = accounts.acting_as(&lead).block("nobody", None, None).await;
        assert!(!missing.unwrap());
    }

    #[actix_web::test]
    async fn nobody_can_promote_themselves() {
        let (accounts, find) = team().await;
        let (lead, user) = (find("lead").await, find("user").await);
        let acting = accounts.acting_as(&lead);
        assert!(acting.change_role(&lead.id, Role::ADMIN).await.is_err());
        assert!(acting.change_role(&user.id, Role::ADMIN).await.is_err());
        assert!(acting.change_role(&user.id, LEAD).await.is_err());
        // Same name, but not the same role
        let fake = Role::new("lead");
        assert!(acting.change_role(&user.id, fake).await.is_err());
        assert!(acting.change_role(&user.id, EDITOR).await.unwrap());
        assert!(acting.change_role(&user.id, Role::USER).await.unwrap());

        let editor = find("editor").await;
        let acting = accounts.acting_as(&editor);
        assert!(acting.change_role(&user.id, EDITOR).await.is_err());
    }

    #[actix_web::test]
    async fn creating_users_follows_the_same_rules() {
        let (accounts, find) = team().await;
        let (lead, editor) = (find("lead").await, find("editor").await);
        let new = |name| registration(name, PASSWORD);
        let acting = accounts.acting_as(&lead);
        assert!(acting.create_user(new("eva"), Role::ADMIN).await.is_err());
        let eva = acting.create_user(new("eva"), EDITOR).await.unwrap();
        assert_eq!(eva.role, "editor");
        let refused = accounts.acting_as(&editor);
        assert!(refused.create_user(new("bob"), Role::USER).await.is_err());
    }

    #[actix_web::test]
    async fn stolen_tokens_stop_at_logout() {
        let (accounts, find) = team().await;
        let user = find("user").await.id;
        let auth = AuthService::new(generate_secret()).unwrap();
        let admin = accounts.find_user("admin").await.unwrap().unwrap();
        let tokens = accounts
            .issue_tokens(&auth, &admin.logged_in())
            .await
            .unwrap();
        let admin = CurrentUser::from(auth.verify_access_token(&tokens.access_token).unwrap());

        let acting = accounts.acting_as(&admin);
        assert!(acting.block(&user, None, None).await.unwrap());
        accounts.logout(&admin).await.unwrap();
        let refused = acting.delete_user(&user).await;
        assert!(matches!(refused, Err(AuthError::Unauthorized(_))));
    }

    #[actix_web::test]
    async fn old_tokens_have_no_power() {
        let (accounts, find) = team().await;
        let (editor, admin) = (find("editor").await, find("admin").await);
        let user = find("user").await.id;
        let delete = async |who| accounts.acting_as(who).delete_user(&user).await;

        accounts
            .as_system()
            .change_role(&admin.id, Role::USER)
            .await
            .unwrap();
        assert!(matches!(delete(&admin).await, Err(AuthError::Forbidden(_))));
        accounts
            .as_system()
            .block(&editor.id, None, None)
            .await
            .unwrap();
        let blocked = accounts.acting_as(&editor).block(&user, None, None).await;
        assert!(matches!(blocked, Err(AuthError::Blocked)));
        assert!(delete(&find("super_admin").await).await.unwrap());
    }
}
