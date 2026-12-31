//! Deleting everything about a user. Each feature knows what it stored about them.

use std::time::SystemTime;

use super::Accounts;
use crate::AuthError;
use crate::stores::UserChange;

impl Accounts {
    /// Deletes everything about a user. Returns `false` if there is no such user.
    ///
    /// If it stops halfway, the user stays blocked, and calling it again does the rest.
    pub(crate) async fn remove_user(&self, user_id: &str) -> Result<bool, AuthError> {
        // Otherwise they could still log in halfway, without their two-factor login.
        let block = UserChange::Block {
            at: SystemTime::now(),
            until: None,
            reason: Some("being deleted".to_string()),
        };
        self.inner.users.update(user_id, block).await?;
        self.logout_everywhere(user_id).await?;

        // Before the user, in case the table of the app refers to them.
        if let Some(profiles) = &self.user_data {
            profiles.delete(user_id).await?;
        }
        if let Some(teams) = &self.teams {
            teams.forget_user(user_id).await?;
        }
        if let Some(providers) = &self.providers {
            providers.forget_user(user_id).await?;
        }
        if let Some(two_factor) = &self.two_factor {
            two_factor.forget_user(user_id).await?;
        }
        if let Some(email) = &self.email {
            email.forget_user(user_id).await?;
        }
        // Last, so that a second try still finds them.
        let found = self.inner.users.delete(user_id).await?;
        // Again, for a login that started before the block.
        self.logout_everywhere(user_id).await?;
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::Ordering;
    use std::time::Duration;

    use super::*;
    use crate::MemorySessions;
    use crate::accounts::test_utils::{
        PASSWORD, TestUsers, accounts, registration, session, stored_user,
    };

    #[actix_web::test]
    async fn deleted_users_are_gone() {
        let accounts = accounts();
        let user = stored_user(&accounts).await;
        let ttl = Duration::from_secs(60);
        let cookie = accounts
            .start_session(&user.logged_in(), ttl)
            .await
            .unwrap();
        assert!(accounts.as_system().delete_user(&user.id).await.unwrap());
        assert!(accounts.session_user(&cookie).await.unwrap().is_none());
        assert!(accounts.find_user("ana").await.unwrap().is_none());
        assert!(!accounts.as_system().delete_user(&user.id).await.unwrap());
    }

    #[actix_web::test]
    async fn nobody_stays_logged_in_if_something_stops_halfway() {
        let users = Arc::new(TestUsers::default());
        let accounts = Accounts::builder(users.clone(), MemorySessions::default());
        let accounts = accounts.build().unwrap();
        let user = accounts.register(registration("ana", PASSWORD), None).await;
        let user = user.unwrap().unwrap();
        let ttl = Duration::from_secs(60);
        let system = accounts.as_system();

        // Changing the password
        let cookie = accounts
            .start_session(&user.logged_in(), ttl)
            .await
            .unwrap();
        let ana = session(&accounts, &user).await;
        users.broken.store(true, Ordering::Relaxed);
        let change = accounts.change_password(&ana, PASSWORD, "battery staple");
        assert!(change.await.is_err());
        assert!(accounts.session_user(&cookie).await.unwrap().is_none());
        assert!(accounts.login("ana", PASSWORD, None).await.is_ok());

        // Deleting the user, which a second try finishes
        assert!(system.delete_user(&user.id).await.is_err());
        let login = accounts.login("ana", PASSWORD, None).await;
        assert!(matches!(login, Err(AuthError::Blocked)));
        users.broken.store(false, Ordering::Relaxed);
        assert!(system.delete_user(&user.id).await.unwrap());
        assert!(accounts.find_user("ana").await.unwrap().is_none());
    }
}
