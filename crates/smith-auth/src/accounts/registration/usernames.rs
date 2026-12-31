//! Changing usernames.

use crate::accounts::Inner;
use crate::accounts::validation;
use crate::stores::{StoreError, UserChange};
use crate::{Accounts, AsSystem, AuthError, CurrentUser};

impl Accounts {
    /// Changes the username of a user who is logged in, or removes it with `None`.
    ///
    /// The old one is free for others at once, so refer to users by their ID. Access
    /// tokens already issued keep the old one until they expire. To rename someone else,
    /// there is [`AsSystem::change_username`](crate::AsSystem::change_username).
    ///
    /// # Errors
    /// [`AuthError::Unauthorized`] if the login has ended, [`AuthError::UsernameTaken`],
    /// [`AuthError::UsernameLength`], and [`AuthError::Invalid`] if it is not acceptable or
    /// reserved, or is removed although it is
    /// [required](crate::AccountsConfig::username_required) or the user has no email.
    pub async fn change_username(
        &self,
        user: &CurrentUser,
        username: Option<&str>,
    ) -> Result<(), AuthError> {
        let (user, _) = self.open_login(user).await?;
        if let Some(username) = username {
            let username = validation::normalize(username);
            validation::check_reserved(&username, &self.inner.config)?;
        }
        if self.as_system().change_username(&user.id, username).await? {
            Ok(())
        } else {
            Err(AuthError::Unauthorized("user no longer exists"))
        }
    }
}

impl AsSystem<'_> {
    /// Changes a username, or removes it with `None`. Returns `false` if there is no such
    /// user. Reserved names are allowed.
    ///
    /// # Errors
    /// Like [`Accounts::change_username`], which is for users who rename themselves.
    pub async fn change_username(
        self,
        user_id: &str,
        username: Option<&str>,
    ) -> Result<bool, AuthError> {
        let Inner { users, config, .. } = &*self.0.inner;
        let username = username.map(validation::normalize);
        if let Some(username) = &username {
            validation::check_username(username, config)?;
        } else {
            if config.username_required {
                return Err(AuthError::Invalid("username is required"));
            }
            match users.find_by_id(user_id).await? {
                Some(user) if user.email.is_none() => {
                    return Err(AuthError::Invalid("username or email is required"));
                }
                Some(_) => {}
                None => return Ok(false),
            }
        }
        let changed = users.update(user_id, UserChange::Username(username)).await;
        changed.map_err(|e| match e {
            StoreError::DuplicateUsername => AuthError::UsernameTaken,
            other => other.into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::test_utils::{
        PASSWORD, accounts, builder, registration, session, stored_user, without_username,
    };
    use crate::{AccountsConfig, AuthService, generate_secret};

    #[actix_web::test]
    async fn usernames_can_change() {
        let config = AccountsConfig {
            username_required: false,
            ..Default::default()
        };
        let optional = builder().with_config(config).build().unwrap();
        let ana = optional.register(without_username("ana"), None).await;
        let ana = session(&optional, &ana.unwrap().unwrap()).await;
        let bob = registration("bob", PASSWORD);
        optional.register(bob, None).await.unwrap();

        assert!(matches!(
            optional.change_username(&ana, Some("BOB")).await,
            Err(AuthError::UsernameTaken)
        ));
        assert!(optional.change_username(&ana, Some("a b")).await.is_err());
        optional.change_username(&ana, Some("Ana")).await.unwrap();
        assert!(optional.login("ana", PASSWORD, None).await.is_ok());
        optional.change_username(&ana, None).await.unwrap();
        assert!(optional.login("ana", PASSWORD, None).await.is_err());
        let system = optional.as_system();
        for name in [Some("eva"), None] {
            assert!(!system.change_username("nobody", name).await.unwrap());
        }

        // Nobody may end up without any name to log in with.
        let user = session(&optional, &stored_user(&optional).await).await;
        assert!(optional.change_username(&user, None).await.is_err());
        assert!(system.change_username(&user.id, None).await.is_err());
        let required = accounts();
        let user = required.register(registration("ana", PASSWORD), None).await;
        let user = session(&required, &user.unwrap().unwrap()).await;
        assert!(required.change_username(&user, None).await.is_err());
    }

    /// An access token still works for some minutes after a logout or a block.
    #[actix_web::test]
    async fn old_tokens_cannot_change_a_username() {
        let config = AccountsConfig {
            reserved_usernames: vec!["Support"],
            ..Default::default()
        };
        let accounts = builder().with_config(config).build().unwrap();
        let auth = AuthService::new(generate_secret()).unwrap();
        let user = stored_user(&accounts).await;
        let login = async || {
            let tokens = accounts
                .issue_tokens(&auth, &user.logged_in())
                .await
                .unwrap();
            CurrentUser::from(auth.verify_access_token(&tokens.access_token).unwrap())
        };
        let system = accounts.as_system();

        let ana = login().await;
        accounts.change_username(&ana, Some("eva")).await.unwrap();
        accounts.logout(&ana).await.unwrap();
        let ended = accounts.change_username(&ana, Some("ana")).await;
        assert!(matches!(ended, Err(AuthError::Unauthorized(_))));

        let ana = login().await;
        system.block(&ana.id, None, None).await.unwrap();
        assert!(accounts.change_username(&ana, Some("ana")).await.is_err());
        system.unblock(&ana.id).await.unwrap();
        let name = accounts.find_user_by_id(&ana.id).await.unwrap().unwrap();
        assert_eq!(name.username.as_deref(), Some("eva"));

        // Only the app itself gives a reserved name.
        let ana = login().await;
        let reserved = accounts.change_username(&ana, Some(" SUPPORT ")).await;
        assert!(matches!(reserved, Err(AuthError::Invalid(_))));
        assert!(
            system
                .change_username(&ana.id, Some("support"))
                .await
                .unwrap()
        );
    }
}
