//! Gives people an account, for which they choose the password themselves.

use std::time::SystemTime;

use super::events::Event;
use super::mailer::Message;
use super::{Accounts, validation};
use crate::auth::password;
use crate::stores::{NewUser, Purpose, StoreError, UserChange, UserRecord};
use crate::{ActingAs, AsSystem, AuthError, AuthService, Role};

const REJECTED: AuthError = AuthError::Invalid("this invitation was used already, or is too old");

impl AsSystem<'_> {
    /// Creates a user and emails them a link to choose their password. Until then they
    /// cannot log in. For example for the first admin of an app with
    /// [closed registration](crate::AccountsConfig::registration_open).
    ///
    /// Invite them again to send another link. To take an invitation back, delete the user.
    ///
    /// It waits for the email, so you know if it could not be sent.
    ///
    /// # Errors
    /// [`AuthError::EmailTaken`], [`AuthError::Invalid`] if the email is not acceptable or
    /// was invited with another role, [`AuthError::TooManyAttempts`] within a minute of the
    /// last link or after 5 that still work, and [`AuthError::EmailNotConfigured`] without
    /// [`with_email`](Accounts::with_email).
    pub async fn invite(self, email: &str, role: Role) -> Result<UserRecord, AuthError> {
        let accounts = self.0;
        accounts.email_sender()?;
        accounts.find_role(role.as_str())?;
        let email = validation::normalize(email);
        validation::check_email(&email)?;

        let users = &accounts.inner.users;
        match users.find_by_email(&email).await? {
            Some(user) if !user.is_invited() => Err(AuthError::EmailTaken),
            Some(user) if user.role != role.as_str() => Err(AuthError::Invalid(
                "invited already with another role, change that one instead",
            )),
            Some(user) => {
                accounts.send_invitation(&user, &email).await?;
                Ok(user)
            }
            None => {
                let user = NewUser {
                    username: None,
                    email: Some(email.clone()),
                    email_verified_at: None,
                    password_hash: None,
                    role: role.as_str().to_string(),
                };
                let user = users.create(user).await.map_err(|err| match err {
                    StoreError::DuplicateEmail => AuthError::EmailTaken,
                    err => err.into(),
                })?;
                if let Err(err) = accounts.send_invitation(&user, &email).await {
                    accounts.remove_user(&user.id).await?;
                    return Err(err);
                }
                Ok(user)
            }
        }
    }
}

impl ActingAs<'_> {
    /// Like [`AsSystem::invite`](crate::AsSystem::invite), with the same permissions as
    /// [`create_user`](Self::create_user).
    pub async fn invite(self, email: &str, role: Role) -> Result<UserRecord, AuthError> {
        self.check_may_create(role).await?;
        self.accounts.as_system().invite(email, role).await
    }
}

impl Accounts {
    async fn send_invitation(&self, user: &UserRecord, email: &str) -> Result<(), AuthError> {
        let sender = self.email_sender()?;
        let token = self.create_link(user, email, Purpose::Invitation, None);
        let token = token.await?;
        let hash = AuthService::hash(&token);
        let sent = sender.send(user, email, Message::Invited { token }).await;
        if sent.is_err() {
            // So that they can try again at once.
            sender.verifications.take(&hash).await?;
        }
        sent
    }

    /// Sets the first password of an invited user, with the token from the link. Then they
    /// can log in. The link works once.
    ///
    /// It also verifies the email, since the user received the link there.
    ///
    /// # Errors
    /// [`AuthError::Invalid`] if the token is wrong or expired, and
    /// [`AuthError::PasswordTooShort`] or [`AuthError::Invalid`] if the password is not
    /// acceptable, which does not use up the link.
    pub async fn accept_invitation(&self, token: &str, password: &str) -> Result<(), AuthError> {
        validation::check_password(password, self.inner.config.min_password_length)?;
        let (link, user) = self.find_link(token, Purpose::Invitation, REJECTED).await?;
        if !user.is_invited() {
            return Err(REJECTED);
        }

        let hash = password::hash_async(password).await?;
        if !self
            .email_sender()?
            .verifications
            .take(&link.token_hash)
            .await?
        {
            return Err(REJECTED);
        }
        let users = &self.inner.users;
        if !users.update(&user.id, UserChange::Password(hash)).await? {
            return Err(REJECTED);
        }
        let change = UserChange::VerifyEmail {
            address: link.email.clone(),
            at: SystemTime::now(),
        };
        users.update(&user.id, change).await?;
        self.discard_links(&link.email, Purpose::Invitation).await?;
        self.tell_about(&user.id, Event::Registered).await;
        Ok(())
    }
}
