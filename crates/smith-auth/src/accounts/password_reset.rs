//! Lets users who forgot their password choose a new one, with a link.
//!
//! There is no code as for verifying an email. Someone could request one for many
//! accounts and try a few on each, until one is right.

use std::net::IpAddr;
use std::time::SystemTime;

use super::events::Event;
use super::mailer::Message;
use super::messages::in_background;
use super::{Accounts, validation};
use crate::AuthError;
use crate::stores::{Purpose, UserChange, UserRecord};

const REJECTED: AuthError = AuthError::Invalid("this link was used already, or is too old");

impl Accounts {
    /// Emails a link to choose a new password. Call it from a request handler.
    ///
    /// It answers before looking for the account, so neither the result nor the time
    /// tells whether there is one. An address gets at most one link a minute, and 3 that
    /// still work. [Invited](crate::AsSystem::invite) users get none before they accept.
    ///
    /// # Errors
    /// [`AuthError::Invalid`] if it is not an email address, and
    /// [`AuthError::TooManyAttempts`] after many requests from the same IP address.
    pub async fn request_password_reset(
        &self,
        email: &str,
        ip: Option<IpAddr>,
    ) -> Result<(), AuthError> {
        self.email_sender()?;
        let email = validation::normalize(email);
        validation::check_email(&email)?;
        self.limit_requests(ip)?;
        let accounts = self.clone();
        in_background(async move {
            let sender = accounts.email_sender()?;
            let user = accounts.inner.users.find_by_email(&email).await?;
            // Otherwise an invitation would work for longer than it says.
            let Some(user) = user.filter(|user| !user.is_invited()) else {
                return Ok(());
            };
            let token = accounts.create_link(&user, &email, Purpose::ResetPassword, None);
            let token = token.await?;
            let message = Message::ResetPassword { token };
            sender.send(&user, &email, message).await
        });
        Ok(())
    }

    /// Sets a new password with the token from the link, and ends all logins of the
    /// user. The link works once, for an [hour](crate::Times::reset_link).
    ///
    /// It also disconnects all [providers](crate::AccountsBuilder::with_providers), as one may belong to
    /// whoever had access to the account. The user can connect theirs again.
    ///
    /// [Two-factor login](crate::AccountsBuilder::with_two_factor) stays on. Otherwise, access to the email
    /// would be enough to get in.
    ///
    /// It also verifies the email, since the user received the link there. This is
    /// how to recover an email that someone else registered with, so it also turns off
    /// two-factor login if the email was not verified before. A blocked user stays
    /// blocked.
    ///
    /// # Errors
    /// [`AuthError::Invalid`] if the token is wrong or expired, and
    /// [`AuthError::PasswordTooShort`] or [`AuthError::Invalid`] if the password is
    /// not acceptable, which does not use up the link.
    pub async fn reset_password(&self, token: &str, new: &str) -> Result<(), AuthError> {
        validation::check_password(new, self.inner.config.min_password_length)?;
        let verifications = &self.email_sender()?.verifications;
        let users = &self.inner.users;

        // 1. Check the link
        let found = self.find_link(token, Purpose::ResetPassword, REJECTED);
        let (link, user) = found.await?;

        // 2. Use it up, and change the password
        let hash = self.inner.passwords.hash(new).await?;
        if !verifications.take(&link.token_hash).await? {
            return Err(REJECTED);
        }
        // Before too, so that nobody stays logged in if this stops halfway.
        self.shut_out(&user.id).await?;
        if !users.update(&user.id, UserChange::Password(hash)).await? {
            return Err(REJECTED);
        }
        if user.email_verified_at.is_none() {
            // Whoever turned it on never showed that the email is theirs.
            if let Some(two_factor) = &self.two_factor {
                two_factor.store.delete(&user.id).await?;
            }
            let change = UserChange::VerifyEmail {
                address: link.email.clone(),
                at: SystemTime::now(),
            };
            users.update(&user.id, change).await?;
        }

        // 3. Shut out whoever used the old password in between, and let the user in
        self.shut_out(&user.id).await?;
        self.discard_links(&link.email, Purpose::VerifyEmail)
            .await?;
        for name in user.username.iter().chain([&link.email]) {
            self.inner.limiter.reset(name);
        }
        self.password_changed(&user).await?;
        self.tell_about(&user.id, Event::PasswordChanged).await;
        Ok(())
    }

    /// Ends all logins of a user and disconnects their providers.
    async fn shut_out(&self, user_id: &str) -> Result<(), AuthError> {
        // Logins first: whoever connects a provider needs one that is still open.
        self.logout_everywhere(user_id).await?;
        if let Some(providers) = &self.providers {
            providers.store.disconnect_all(user_id).await?;
        }
        Ok(())
    }

    /// Cancels pending resets and tells the user, in case it was someone else.
    pub(super) async fn password_changed(&self, user: &UserRecord) -> Result<(), AuthError> {
        let (Some(_), Some(address)) = (&self.email, user.email.clone()) else {
            return Ok(());
        };
        self.discard_links(&address, Purpose::ResetPassword).await?;
        let (accounts, user) = (self.clone(), user.clone());
        in_background(async move {
            let sender = accounts.email_sender()?;
            sender.send(&user, &address, Message::PasswordChanged).await
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::Ordering;
    use std::time::Duration;

    use actix_web::rt;

    use super::*;
    use crate::accounts::messages::{RESEND_AFTER, max_links};
    use crate::accounts::test_utils::{
        EMAIL, Inbox, PASSWORD, TestUsers, builder, registration, session,
    };
    use crate::{
        AccountsConfig, LoginLimits, MemorySessions, MemoryVerifications, Role, Verification,
    };

    const NEW: &str = "battery staple";

    /// Ana exists, with an unverified email. No message was sent.
    async fn setup() -> (Accounts, Inbox, UserRecord) {
        let inbox = Inbox::default();
        let config = AccountsConfig {
            verified_email_required: true,
            login_limits: LoginLimits {
                per_account_and_ip: 2,
                ..Default::default()
            },
            ..Default::default()
        };
        let accounts = builder()
            .with_config(config)
            .with_email(MemoryVerifications::default(), inbox.clone())
            .build()
            .unwrap();
        let ana = registration("ana", PASSWORD);
        let user = accounts.as_system().create_user(ana, Role::USER).await;
        (accounts, inbox, user.unwrap())
    }

    /// Requests a reset and returns the token, which arrives as message `count`.
    async fn request(accounts: &Accounts, inbox: &Inbox, count: usize) -> String {
        accounts.request_password_reset(EMAIL, None).await.unwrap();
        match inbox.wait_for(count).await.message {
            Message::ResetPassword { token } => token,
            _ => panic!("message {count} does not reset a password"),
        }
    }

    /// Changes the links, for example to pretend that time passed.
    async fn edit(accounts: &Accounts, change: impl Fn(&mut Verification)) {
        let store = &accounts.email_sender().unwrap().verifications;
        let links = store.find_by_email(EMAIL, Purpose::ResetPassword).await;
        for mut link in links.unwrap() {
            store.take(&link.token_hash).await.unwrap();
            change(&mut link);
            store.create(link).await.unwrap();
        }
    }

    #[actix_web::test]
    async fn resets_once_and_ends_logins() {
        let (accounts, inbox, user) = setup().await;
        let ttl = Duration::from_secs(60);
        let cookie = accounts
            .start_session(&user.logged_in(), ttl)
            .await
            .unwrap();
        // Locked out by failed logins, with both names.
        for name in ["ana", "ana", EMAIL, EMAIL] {
            assert!(accounts.login(name, "wrong", None).await.is_err());
        }

        let token = request(&accounts, &inbox, 1).await;
        assert!(accounts.reset_password("wrong", NEW).await.is_err());
        // An unacceptable password does not use up the link.
        assert!(accounts.reset_password(&token, "short").await.is_err());
        accounts.reset_password(&token, NEW).await.unwrap();
        assert!(accounts.reset_password(&token, PASSWORD).await.is_err());

        assert!(accounts.session_user(&cookie).await.unwrap().is_none());
        for name in ["ana", EMAIL] {
            assert!(accounts.login(name, NEW, None).await.is_ok());
        }
        assert!(accounts.login("ana", PASSWORD, None).await.is_err());
        let notice = inbox.wait_for(2).await.message;
        assert!(matches!(notice, Message::PasswordChanged));
    }

    #[actix_web::test]
    async fn nobody_stays_logged_in_if_it_stops_halfway() {
        let (users, inbox) = (Arc::new(TestUsers::default()), Inbox::default());
        let accounts = Accounts::builder(users.clone(), MemorySessions::default())
            .with_email(MemoryVerifications::default(), inbox.clone())
            .build()
            .unwrap();
        let ana = registration("ana", PASSWORD);
        let user = accounts.as_system().create_user(ana, Role::USER).await;
        let ttl = Duration::from_secs(60);
        let cookie = accounts
            .start_session(&user.unwrap().logged_in(), ttl)
            .await
            .unwrap();

        let token = request(&accounts, &inbox, 1).await;
        users.broken.store(true, Ordering::Relaxed);
        assert!(accounts.reset_password(&token, NEW).await.is_err());
        assert!(accounts.session_user(&cookie).await.unwrap().is_none());

        // Another link does the rest.
        users.broken.store(false, Ordering::Relaxed);
        let token = request(&accounts, &inbox, 2).await;
        accounts.reset_password(&token, NEW).await.unwrap();
        assert!(accounts.login("ana", NEW, None).await.is_ok());
    }

    /// Someone registered with Ana's email. She takes it over.
    #[actix_web::test]
    async fn recovers_a_taken_email() {
        let (accounts, inbox, user) = setup().await;
        accounts.send_verification(&user.id).await.unwrap();
        let (verification, _) = inbox.secrets(1).await;
        let token = request(&accounts, &inbox, 2).await;
        accounts.reset_password(&token, NEW).await.unwrap();
        let user = accounts.login(EMAIL, NEW, None).await.unwrap();
        let user = user.into_user().unwrap();
        assert!(user.email_verified_at.is_some());
        let old = accounts.verify_email(&verification, NEW, None).await;
        assert!(old.is_err());
    }

    #[actix_web::test]
    async fn links_are_only_for_their_purpose() {
        let (accounts, inbox, user) = setup().await;
        accounts.send_verification(&user.id).await.unwrap();
        let (verification, _) = inbox.secrets(1).await;
        let reset = request(&accounts, &inbox, 2).await;
        assert!(accounts.reset_password(&verification, NEW).await.is_err());
        let verified = accounts.verify_email(&reset, PASSWORD, None).await;
        assert!(verified.is_err());
    }

    #[actix_web::test]
    async fn links_stop_working() {
        let (accounts, inbox, user) = setup().await;
        // After an hour
        let token = request(&accounts, &inbox, 1).await;
        let ttl = accounts.times().reset_link;
        edit(&accounts, |link| link.expires_at -= ttl).await;
        assert!(accounts.reset_password(&token, NEW).await.is_err());

        // After changing the password
        let token = request(&accounts, &inbox, 2).await;
        let ana = session(&accounts, &user).await;
        let change = accounts.change_password(&ana, PASSWORD, "another password");
        change.await.unwrap();
        assert!(accounts.reset_password(&token, NEW).await.is_err());
        let notice = inbox.wait_for(3).await.message;
        assert!(matches!(notice, Message::PasswordChanged));

        // After changing the email
        let token = request(&accounts, &inbox, 4).await;
        let change = UserChange::Email {
            address: "new@example.com".into(),
            verified_at: None,
        };
        accounts.inner.users.update(&user.id, change).await.unwrap();
        assert!(accounts.reset_password(&token, NEW).await.is_err());
    }

    #[actix_web::test]
    async fn blocked_users_stay_blocked() {
        let (accounts, inbox, user) = setup().await;
        accounts
            .as_system()
            .block(&user.id, None, None)
            .await
            .unwrap();
        let token = request(&accounts, &inbox, 1).await;
        accounts.reset_password(&token, NEW).await.unwrap();
        let login = accounts.login("ana", NEW, None).await;
        assert!(matches!(login, Err(AuthError::Blocked)));
    }

    #[actix_web::test]
    async fn limits_links_without_telling() {
        let (accounts, inbox, _) = setup().await;
        let first = request(&accounts, &inbox, 1).await;
        let max = max_links(Purpose::ResetPassword);
        for count in 2..=max {
            edit(&accounts, |link| link.sent_at -= RESEND_AFTER).await;
            request(&accounts, &inbox, count).await;
        }
        edit(&accounts, |link| link.sent_at -= RESEND_AFTER).await;
        for email in [EMAIL, "nobody@example.com"] {
            accounts.request_password_reset(email, None).await.unwrap();
        }
        rt::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(inbox.count(), max);
        // The user is never left without a link.
        accounts.reset_password(&first, NEW).await.unwrap();
    }
}
