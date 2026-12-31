//! Turning two-factor login on and off.

use std::time::SystemTime;

use super::codes::{self, Code};
use super::settings::wrong_code;
use crate::accounts::admin::acting_as::ActingAs;
use crate::accounts::admin::as_system::AsSystem;
use crate::stores::{TwoFactor, UserRecord};
use crate::{Accounts, AuthError, CurrentUser, Message};

const ALREADY_ON: AuthError =
    AuthError::Invalid("two-factor login is on already, turn it off first");

impl Accounts {
    /// Starts to turn on two-factor login, and returns the `otpauth://` address to show as a
    /// QR code. Nothing changes until [`confirm_two_factor`](Self::confirm_two_factor).
    ///
    /// The address is secret: draw the QR code in your app or page, never with an online
    /// service. For users who cannot scan it, show the `secret` inside to type it in.
    ///
    /// It asks for the password again, so that an unlocked computer is not enough. Users
    /// without one must have logged in within the last 10 minutes.
    ///
    /// # Errors
    /// [`AuthError::Forbidden`] if the password is wrong or missing, or the login too old,
    /// [`AuthError::TooManyAttempts`] after wrong passwords, [`AuthError::Invalid`] if it
    /// is on already, and [`AuthError::EmailNotVerified`] after
    /// [`with_email`](crate::AccountsBuilder::with_email), because the email may belong to someone else.
    pub async fn start_two_factor(
        &self,
        user: &CurrentUser,
        password: Option<&str>,
    ) -> Result<String, AuthError> {
        let settings = self.two_factor_settings()?;
        let (user, _) = self.confirm_identity(user, password).await?;
        self.needs_verified_email(&user)?;
        let secret = codes::new_secret();
        let two_factor = TwoFactor {
            user_id: user.id.clone(),
            secret: settings.encrypt(&secret)?,
            started_at: SystemTime::now(),
            enabled_at: None,
            last_step: None,
            recovery_hashes: Vec::new(),
        };
        if !settings.store.start(two_factor).await? {
            return Err(ALREADY_ON);
        }
        let account = user.username.or(user.email).unwrap_or(user.id);
        Ok(codes::setup_url(&settings.app_name, &account, &secret))
    }

    /// Turns on two-factor login with the first code of the app, within 10 minutes. Returns
    /// 10 recovery codes, for when the phone is lost.
    ///
    /// **Show them now and ask the user to save them.** Only hashes are stored, so they
    /// cannot be shown again. Devices that are logged in stay so.
    ///
    /// After [`with_email`](crate::AccountsBuilder::with_email), it also tells the user by email.
    ///
    /// # Errors
    /// [`AuthError::Forbidden`] if the code is wrong, [`AuthError::Invalid`] if it was not
    /// started, took too long or is on already, and [`AuthError::TooManyAttempts`].
    pub async fn confirm_two_factor(
        &self,
        user: &CurrentUser,
        code: &str,
    ) -> Result<Vec<String>, AuthError> {
        const NOT_STARTED: AuthError =
            AuthError::Invalid("this took too long, start again with a new QR code");

        let settings = self.two_factor_settings()?;
        let user = self.open_login(user).await?.0;
        self.needs_verified_email(&user)?;
        let started = settings.store.find(&user.id).await?.ok_or(NOT_STARTED)?;
        if started.enabled_at.is_some() {
            return Err(ALREADY_ON);
        }
        if started.started_at + self.times().two_factor_setup <= SystemTime::now() {
            return Err(NOT_STARTED);
        }

        settings.count_attempt(&user.id)?;
        let Code::App(code) = Code::parse(code) else {
            return Err(wrong_code());
        };
        let secret = settings.decrypt(&started.secret)?;
        let step = codes::matching_step(&secret, code, None).ok_or_else(wrong_code)?;
        let (recovery_codes, recovery_hashes) = codes::new_recovery_codes();
        let enabled = TwoFactor {
            enabled_at: Some(SystemTime::now()),
            last_step: Some(step),
            recovery_hashes,
            ..started
        };
        if !settings.store.enable(enabled).await? {
            return Err(NOT_STARTED);
        }
        settings.clear_attempts(&user.id);
        self.notify_in_background(&user, Message::TwoFactorEnabled);
        Ok(recovery_codes)
    }

    /// Turns off two-factor login. Needs the password, as in
    /// [`start_two_factor`](Self::start_two_factor), **and** a code or a recovery code.
    /// Returns `false` if it was not on.
    ///
    /// After [`with_email`](crate::AccountsBuilder::with_email), it also tells the user by email.
    ///
    /// For users who lost both, there is
    /// [`ActingAs::disable_two_factor`](crate::ActingAs::disable_two_factor).
    ///
    /// # Errors
    /// [`AuthError::Forbidden`] if one of them is wrong, and [`AuthError::TooManyAttempts`].
    pub async fn disable_two_factor(
        &self,
        user: &CurrentUser,
        password: Option<&str>,
        code: &str,
    ) -> Result<bool, AuthError> {
        let settings = self.two_factor_settings()?;
        let (user, _) = self.confirm_identity(user, password).await?;
        let Some(stored) = settings.enabled(&user.id).await? else {
            return Ok(false);
        };
        settings.use_code(&stored, code).await?;
        self.remove_two_factor(&user).await
    }

    /// Whether a user has turned on two-factor login, for example for a settings page.
    pub async fn has_two_factor(&self, user_id: &str) -> Result<bool, AuthError> {
        let settings = self.two_factor_settings()?;
        Ok(settings.enabled(user_id).await?.is_some())
    }

    /// Whether the role of the user requires two-factor login, and they do not have it.
    pub(crate) async fn two_factor_needed(&self, user: &UserRecord) -> Result<bool, AuthError> {
        let required = self.two_factor_roles.contains(&user.role.as_str());
        Ok(required && !self.has_two_factor(&user.id).await?)
    }

    async fn remove_two_factor(&self, user: &UserRecord) -> Result<bool, AuthError> {
        let removed = self.two_factor_settings()?.store.delete(&user.id).await?;
        if removed {
            self.notify_in_background(user, Message::TwoFactorDisabled);
        }
        Ok(removed)
    }
}

impl AsSystem<'_> {
    /// Turns off two-factor login for a user who lost their phone and recovery codes, ends
    /// all their logins, and tells them by email. Returns `false` if it was not on.
    ///
    /// **Make sure that it is really them first.** From then on the password is enough.
    pub async fn disable_two_factor(self, user_id: &str) -> Result<bool, AuthError> {
        let accounts = self.0;
        let Some(user) = accounts.find_user_by_id(user_id).await? else {
            return Ok(false);
        };
        if !accounts.has_two_factor(user_id).await? {
            return Ok(false);
        }
        accounts.logout_everywhere(user_id).await?;
        accounts.remove_two_factor(&user).await
    }
}

impl ActingAs<'_> {
    /// Like [`AsSystem::disable_two_factor`](crate::AsSystem::disable_two_factor). Needs
    /// [`Permission::DISABLE_TWO_FACTOR`](crate::Permission::DISABLE_TWO_FACTOR).
    ///
    /// Nobody can use it for themselves, because it asks for neither the password nor a code.
    pub async fn disable_two_factor(self, user_id: &str) -> Result<bool, AuthError> {
        let role = self
            .role_with(crate::Permission::DISABLE_TWO_FACTOR)
            .await?;
        if user_id == self.user.id {
            return Err(AuthError::Forbidden(
                "turn off your own with your password and a code".into(),
            ));
        }
        Ok(self.has_power_over(&role, user_id).await?
            && self
                .accounts
                .as_system()
                .disable_two_factor(user_id)
                .await?)
    }
}
