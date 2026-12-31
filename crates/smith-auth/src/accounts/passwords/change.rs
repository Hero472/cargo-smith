//! Checking and changing passwords. Without the current one, see `password_reset`.

use crate::accounts::Inner;
use crate::accounts::events::Event;
use crate::accounts::messages::mailer::Message;
use crate::accounts::validation;
use crate::stores::{Purpose, UserChange, UserRecord};
use crate::{Accounts, AuthError, CurrentUser};

impl Accounts {
    /// Changes a password and ends all logins of the user, including the current one.
    /// After [`with_email`](crate::AccountsBuilder::with_email), it also tells the user by email.
    ///
    /// Wrong current passwords are limited like failed logins. Users without a password,
    /// who log in with a [provider](crate::AccountsBuilder::with_providers), create their first one with
    /// [`request_password_reset`](Self::request_password_reset).
    ///
    /// # Errors
    /// [`AuthError::Unauthorized`] if the login has ended, [`AuthError::Forbidden`] if the
    /// current password is wrong or there is none, [`AuthError::TooManyAttempts`], and
    /// [`AuthError::PasswordTooShort`] or [`AuthError::Invalid`] if the new one is not
    /// acceptable.
    pub async fn change_password(
        &self,
        user: &CurrentUser,
        current: &str,
        new: &str,
    ) -> Result<(), AuthError> {
        let (user, _) = self.open_login(user).await?;
        self.inner.check_new_password(new)?;
        self.inner.check_own_password(&user, current).await?;

        let hash = self.inner.passwords.hash(new).await?;
        let logout = async || self.logout_everywhere(&user.id).await;
        if !self.replace_password(&user, hash, logout).await? {
            return Err(AuthError::Unauthorized("user no longer exists"));
        }
        self.password_changed(&user).await
    }

    /// Stores a new password, and shuts out whoever used the old one. Returns `false` if
    /// there is no such user any more.
    pub(in crate::accounts) async fn replace_password(
        &self,
        user: &UserRecord,
        hash: String,
        shut_out: impl AsyncFn() -> Result<(), AuthError>,
    ) -> Result<bool, AuthError> {
        // Before too, so that no old login stays open if this stops halfway.
        shut_out().await?;
        let change = UserChange::Password(hash);
        if !self.inner.users.update(&user.id, change).await? {
            return Ok(false);
        }
        // Again, for a login with the old password in between.
        shut_out().await?;
        Ok(true)
    }

    /// Cancels pending resets, and tells the app and the user, in case it was someone else.
    pub(in crate::accounts) async fn password_changed(
        &self,
        user: &UserRecord,
    ) -> Result<(), AuthError> {
        if let (Some(_), Some(address)) = (&self.email, &user.email) {
            self.discard_links(address, Purpose::ResetPassword).await?;
        }
        self.notify_in_background(user, Message::PasswordChanged);
        self.tell_about(&user.id, Event::PasswordChanged).await;
        Ok(())
    }
}

impl Inner {
    /// Whether a password is long enough, and not too long.
    pub(in crate::accounts) fn check_new_password(&self, password: &str) -> Result<(), AuthError> {
        validation::check_password(password, self.config.min_password_length)
    }

    /// Asks a user who is logged in for their password again.
    pub(in crate::accounts) async fn check_own_password(
        &self,
        user: &UserRecord,
        password: &str,
    ) -> Result<(), AuthError> {
        if user.password_hash.is_none() {
            return Err(AuthError::Forbidden(
                "you have no password yet, create one with a password reset".into(),
            ));
        }
        // Apart from logins, so strangers have no effect here.
        let attempts = format!("own password: {}", user.id);
        self.limiter.attempt(&attempts, None)?;
        let hash = user.password_hash.as_deref();
        if !self.passwords.verify(password, hash).await? {
            return Err(AuthError::Forbidden("wrong current password".into()));
        }
        self.limiter.succeeded(&attempts, None);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::accounts::test_utils::{PASSWORD, accounts, registration, session, stored_user};

    #[actix_web::test]
    async fn users_without_a_password_cannot_change_it() {
        let accounts = accounts();
        let user = stored_user(&accounts).await;
        let ana = session(&accounts, &user).await;
        let change = accounts.change_password(&ana, "", "a new password");
        let Err(AuthError::Forbidden(text)) = change.await else {
            panic!("changed a password that does not exist");
        };
        assert!(text.contains("no password yet"), "{text}");
    }

    #[actix_web::test]
    async fn changing_the_password_ends_all_logins() {
        let accounts = accounts();
        let user = accounts.register(registration("ana", PASSWORD), None).await;
        let user = user.unwrap().unwrap();
        let token = accounts
            .start_session(&user.logged_in(), Duration::from_secs(60))
            .await
            .unwrap();
        let ana = session(&accounts, &user).await;
        let change = async |current, new| accounts.change_password(&ana, current, new).await;

        assert!(matches!(
            change("wrong", "new password").await,
            Err(AuthError::Forbidden(_))
        ));
        assert!(accounts.session_user(&token).await.unwrap().is_some());
        change(PASSWORD, "new password").await.unwrap();
        assert!(accounts.session_user(&token).await.unwrap().is_none());
        assert!(accounts.login("ana", PASSWORD, None).await.is_err());
        assert!(accounts.login("ana", "new password", None).await.is_ok());
        // The login that did it has ended too.
        assert!(matches!(
            change("new password", PASSWORD).await,
            Err(AuthError::Unauthorized(_))
        ));
    }
}
