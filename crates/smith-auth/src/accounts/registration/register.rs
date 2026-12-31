//! Letting new users in.

use std::net::IpAddr;

use serde::Deserialize;
use serde_json::Value;

use crate::accounts::Inner;
use crate::accounts::events::Event;
use crate::accounts::validation;
use crate::stores::{NewUser, StoreError, UserRecord};
use crate::{Accounts, AuthError, Role};

/// What someone provides to get an account.
///
/// It has no role, so a request body can safely be read into it. Not printable
/// with `{:?}`, because it holds the password.
#[derive(Clone, Default, Deserialize)]
pub struct Registration {
    /// Can be left out if [`username_required`](crate::AccountsConfig::username_required)
    /// is off.
    pub username: Option<String>,
    /// Can be left out if [`email_required`](crate::AccountsConfig::email_required)
    /// is off.
    pub email: Option<String>,
    pub password: String,
    /// What your [`UserData`](crate::UserData) asks for. Ignored without it.
    pub profile: Option<Value>,
}

impl Accounts {
    pub(crate) fn registration_open(&self) -> bool {
        self.inner.config.registration_open
    }

    /// Whether a new user may come in by themselves.
    pub(crate) fn check_may_register(&self, email: Option<&str>) -> Result<(), AuthError> {
        if !self.registration_open() {
            return Err(AuthError::RegistrationClosed);
        }
        if email.is_some_and(|email| !self.inner.config.allows_email(email)) {
            return Err(AuthError::EmailNotAllowed);
        }
        Ok(())
    }

    /// Whether everyone needs an email: also to see if it is of an allowed domain.
    pub(crate) fn email_required(&self) -> bool {
        let config = &self.inner.config;
        config.email_required || !config.allowed_email_domains.is_empty()
    }

    /// Registers a user with [`Role::USER`], and saves their profile if you have
    /// [`UserData`](crate::UserData). Call it from a request handler.
    ///
    /// After [`with_email`](crate::AccountsBuilder::with_email), it also sends the message to verify
    /// the email, without waiting for it.
    ///
    /// If [`verified_email_required`](crate::AccountsConfig::verified_email_required) is
    /// set too, an email that is taken is not an error. The result is `None`, and the
    /// owner of the email is told instead. **Answer the same in both cases**, or
    /// strangers can find out who has an account. For the same reason the profile is saved
    /// in the background then. If that fails it is logged, and the user is asked again
    /// after they log in.
    ///
    /// Pass the client's address, as in [`login`](Self::login), to limit
    /// registrations.
    ///
    /// # Errors
    /// [`AuthError::Invalid`] or [`AuthError::PasswordTooShort`] if something is not
    /// acceptable, [`AuthError::UsernameTaken`], [`AuthError::EmailTaken`] unless it
    /// is hidden as described, and [`AuthError::TooManyAttempts`]. Also
    /// [`AuthError::RegistrationClosed`] and [`AuthError::EmailNotAllowed`] if the
    /// [`AccountsConfig`](crate::AccountsConfig) says so, and what your
    /// [`UserData`](crate::UserData) returns.
    pub async fn register(
        &self,
        registration: Registration,
        ip: Option<IpAddr>,
    ) -> Result<Option<UserRecord>, AuthError> {
        if !self.registration_open() {
            return Err(AuthError::RegistrationClosed);
        }
        if self.inner.config.username_required && registration.username.is_none() {
            return Err(AuthError::Invalid("username is required"));
        }
        if self.email_required() && registration.email.is_none() {
            return Err(AuthError::Invalid("email is required"));
        }
        let mut registration = self.inner.validate(registration)?;
        self.check_may_register(registration.email.as_deref())?;
        if let Some(username) = &registration.username {
            validation::check_reserved(username, &self.inner.config)?;
        }
        let mut profile = registration.profile.take();
        if let Some(profiles) = &self.user_data {
            if profile.is_none() && profiles.required() {
                // Its message names what is missing.
                profile = Some(serde_json::json!({}));
            }
            profile.iter().try_for_each(|form| profiles.read(form))?;
        }
        self.limit_requests(ip)?;
        // Before looking at the email, so the answer never depends on it.
        self.check_profile(profile.as_ref()).await?;
        // Checked first, so the answer for a taken username never depends on the email.
        if let Some(username) = &registration.username
            && self.inner.users.find_by_username(username).await?.is_some()
        {
            return Err(AuthError::UsernameTaken);
        }

        let email = registration.email.clone();
        let hide_taken = self.inner.config.verified_email_required && self.email.is_some();
        match (self.inner.store(registration, Role::USER).await, email) {
            (Err(AuthError::EmailTaken), Some(email)) if hide_taken => {
                self.tell_owner_in_background(email);
                Ok(None)
            }
            (Ok(user), Some(_)) if hide_taken => {
                self.finish_registration_in_background(user.clone(), profile);
                Ok(Some(user))
            }
            (Ok(user), email) => {
                self.save_profile_or_undo(&user, profile.as_ref()).await?;
                if email.is_some() && self.email.is_some() {
                    self.verify_in_background(user.clone());
                }
                self.tell(Event::Registered(user.clone())).await;
                Ok(Some(user))
            }
            (Err(err), _) => Err(err),
        }
    }

    /// Saves the profile of a new user, or removes them again.
    pub(in crate::accounts) async fn save_profile_or_undo(
        &self,
        user: &UserRecord,
        form: Option<&Value>,
    ) -> Result<(), AuthError> {
        let saved = self.save_profile(user, form).await;
        if saved.is_err() {
            self.remove_user(&user.id).await?;
        }
        saved
    }
}

impl Inner {
    pub(in crate::accounts) fn validate(
        &self,
        registration: Registration,
    ) -> Result<Registration, AuthError> {
        let username = registration.username.as_deref();
        let username = username.map(validation::normalize);
        let email = registration.email.as_deref().map(validation::normalize);
        if username.is_none() && email.is_none() {
            return Err(AuthError::Invalid("username or email is required"));
        }
        if let Some(username) = &username {
            validation::check_username(username, &self.config)?;
        }
        if let Some(email) = &email {
            validation::check_email(email)?;
        }
        self.check_new_password(&registration.password)?;
        Ok(Registration {
            username,
            email,
            password: registration.password,
            profile: registration.profile,
        })
    }

    pub(in crate::accounts) async fn store(
        &self,
        valid: Registration,
        role: Role,
    ) -> Result<UserRecord, AuthError> {
        let user = NewUser {
            username: valid.username,
            email: valid.email,
            email_verified_at: None,
            password_hash: Some(self.passwords.hash(&valid.password).await?),
            role: role.as_str().to_string(),
        };
        self.create_user(user).await
    }

    pub(in crate::accounts) async fn create_user(
        &self,
        user: NewUser,
    ) -> Result<UserRecord, AuthError> {
        self.users.create(user).await.map_err(|e| match e {
            StoreError::DuplicateUsername => AuthError::UsernameTaken,
            StoreError::DuplicateEmail => AuthError::EmailTaken,
            other => other.into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::test_utils::{
        PASSWORD, accounts, builder, registration, without_username,
    };
    use crate::{AccountsConfig, AuthService, CurrentUser, generate_secret};

    #[actix_web::test]
    async fn usernames_and_emails_are_unique() {
        let accounts = accounts();
        let ana = registration("ana", PASSWORD);
        accounts.register(ana.clone(), None).await.unwrap();
        assert!(matches!(
            accounts.register(ana.clone(), None).await,
            Err(AuthError::UsernameTaken)
        ));
        let same_email = Registration {
            username: Some("other".into()),
            ..ana
        };
        assert!(matches!(
            accounts.register(same_email, None).await,
            Err(AuthError::EmailTaken)
        ));
    }

    #[actix_web::test]
    async fn rejects_bad_registrations() {
        let accounts = accounts();
        let long = "x".repeat(73);
        for (name, password) in [
            ("ab", PASSWORD),
            ("аna", PASSWORD), // Cyrillic а
            ("a b c", PASSWORD),
            ("ana@example.com", PASSWORD),
            ("ana", "short"),
            ("ana", &long),
        ] {
            let result = accounts.register(registration(name, password), None).await;
            assert!(result.is_err(), "{name}");
        }

        let no_email = Registration {
            email: None,
            ..registration("ana", PASSWORD)
        };
        assert!(accounts.register(no_email.clone(), None).await.is_err());
        let admin = accounts
            .as_system()
            .create_user(no_email, Role::ADMIN)
            .await;
        assert_eq!(admin.unwrap().role, "admin");
    }

    #[actix_web::test]
    async fn usernames_can_be_optional() {
        let required = accounts();
        assert!(matches!(
            required.register(without_username("ana"), None).await,
            Err(AuthError::Invalid("username is required"))
        ));

        let config = AccountsConfig {
            username_required: false,
            email_required: false,
            ..Default::default()
        };
        let accounts = builder().with_config(config).build().unwrap();
        let auth = AuthService::new(generate_secret()).unwrap();
        for name in ["ana", "bob"] {
            let user = accounts.register(without_username(name), None).await;
            assert!(user.unwrap().unwrap().username.is_none());
            let email = format!("{name}@example.com");
            let user = accounts.login(&email, PASSWORD, None).await;
            let user = user.unwrap().into_user().unwrap();
            let tokens = accounts
                .issue_tokens(&auth, &user.logged_in())
                .await
                .unwrap();
            let claims = auth.verify_access_token(&tokens.access_token).unwrap();
            assert!(CurrentUser::from(claims).username.is_none());
        }

        let neither = Registration {
            email: None,
            ..without_username("eva")
        };
        assert!(accounts.register(neither.clone(), None).await.is_err());
        let created = accounts.as_system().create_user(neither, Role::USER).await;
        assert!(created.is_err());
    }
}
