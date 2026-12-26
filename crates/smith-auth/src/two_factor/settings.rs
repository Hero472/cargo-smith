use std::sync::Arc;
use std::time::Duration;

use super::codes::{self, Code};
use crate::accounts::limiter::{Key, Limiter};
use crate::auth::encryption::Encryptor;
use crate::stores::{TwoFactor, TwoFactorStore};
use crate::{Accounts, AuthError, Role};

const MIN_KEY_BYTES: usize = 32;
/// Per user, so that logging in again gives no extra guesses.
const MAX_WRONG_CODES: u32 = 5;
const WINDOW: Duration = Duration::from_secs(15 * 60);

pub(crate) struct TwoFactorSettings {
    pub(crate) store: Box<dyn TwoFactorStore>,
    pub(super) app_name: String,
    encryptor: Encryptor,
    attempts: Limiter,
}

impl Accounts {
    /// Lets users protect their account with codes from an app, such as Google
    /// Authenticator. It is off until they turn it on with
    /// [`start_two_factor`](Self::start_two_factor).
    ///
    /// The app shows `app_name`. The `key` encrypts what the codes are made from, so a copy
    /// of the database is not enough to make them. Create it once with
    /// [`generate_secret`](crate::generate_secret), and keep it out of the database.
    /// **If it changes, only recovery codes still work.**
    ///
    /// ```
    /// use smith_auth::{Accounts, MemorySessions, MemoryTwoFactor, MemoryUsers};
    /// # fn example(key: &str) -> Result<(), smith_auth::AuthError> {
    /// let accounts = Accounts::new(MemoryUsers::default(), MemorySessions::default())
    ///     .with_two_factor(MemoryTwoFactor::default(), "My App", key)?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    /// [`AuthError::Internal`] if the key has less than 32 bytes, or the name is empty or
    /// contains a `:`.
    pub fn with_two_factor(
        mut self,
        store: impl TwoFactorStore,
        app_name: &str,
        key: &str,
    ) -> Result<Self, AuthError> {
        let problem = |text: &str| Err(AuthError::Internal(format!("two-factor login: {text}")));
        if key.len() < MIN_KEY_BYTES {
            return problem("the key must be at least 32 bytes long");
        }
        if app_name.trim().is_empty() || app_name.contains(':') {
            return problem("the name of the app must not be empty or contain `:`");
        }
        self.two_factor = Some(Arc::new(TwoFactorSettings {
            store: Box::new(store),
            app_name: app_name.trim().to_string(),
            encryptor: Encryptor::new(key),
            attempts: Limiter::new(WINDOW),
        }));
        Ok(self)
    }

    /// Users with one of these roles must use two-factor login. Until they turn it on they
    /// can log in, but have no permissions, and
    /// [`login_required`](crate::AuthRoutes::login_required) stops them.
    ///
    /// ```
    /// use smith_auth::{Accounts, AuthError, MemoryTwoFactor, Role};
    /// # fn example(accounts: Accounts, key: &str) -> Result<(), AuthError> {
    /// let accounts = accounts
    ///     .with_two_factor(MemoryTwoFactor::default(), "My App", key)?
    ///     .require_two_factor_for(&[Role::SUPER_ADMIN, Role::ADMIN])?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// Someone with their password could turn it on before they do, so new admins should do
    /// it right away. Not for the roles of [teams](crate::Teams).
    ///
    /// # Errors
    /// [`AuthError::TwoFactorNotConfigured`] before [`with_two_factor`](Self::with_two_factor).
    pub fn require_two_factor_for(mut self, roles: &[Role]) -> Result<Self, AuthError> {
        self.two_factor_settings()?;
        self.two_factor_roles = roles.iter().map(|role| role.as_str()).collect();
        Ok(self)
    }

    pub(crate) fn two_factor_settings(&self) -> Result<&TwoFactorSettings, AuthError> {
        self.two_factor
            .as_deref()
            .ok_or(AuthError::TwoFactorNotConfigured)
    }
}

impl TwoFactorSettings {
    /// What is stored for a user who has turned it on.
    pub(super) async fn enabled(&self, user_id: &str) -> Result<Option<TwoFactor>, AuthError> {
        let found = self.store.find(user_id).await?;
        Ok(found.filter(|two_factor| two_factor.enabled_at.is_some()))
    }

    pub(super) fn encrypt(&self, secret: &[u8]) -> Result<String, AuthError> {
        self.encryptor.encrypt(&hex::encode(secret))
    }

    pub(crate) fn decrypt(&self, secret: &str) -> Result<Vec<u8>, AuthError> {
        let secret = self.encryptor.decrypt(secret)?;
        hex::decode(secret).map_err(|_| AuthError::Encryption("invalid two-factor secret"))
    }

    /// Checks a code and uses it up. The right one works once.
    pub(super) async fn use_code(&self, stored: &TwoFactor, code: &str) -> Result<(), AuthError> {
        self.count_attempt(&stored.user_id)?;
        let used = match Code::parse(code) {
            Code::App(code) => {
                let secret = self.decrypt(&stored.secret)?;
                match codes::matching_step(&secret, code, stored.last_step) {
                    Some(step) => self.store.use_step(&stored.user_id, step).await?,
                    None => false,
                }
            }
            Code::Recovery(hash) => self.store.use_recovery_code(&stored.user_id, &hash).await?,
        };
        if !used {
            return Err(wrong_code());
        }
        self.clear_attempts(&stored.user_id);
        Ok(())
    }

    /// Counted before checking, so parallel guesses cannot exceed the limit.
    pub(super) fn count_attempt(&self, user_id: &str) -> Result<(), AuthError> {
        let key = Key::Name(user_id.to_string());
        self.attempts.attempt(&[(key, MAX_WRONG_CODES)])
    }

    pub(super) fn clear_attempts(&self, user_id: &str) {
        self.attempts.clear(&Key::Name(user_id.to_string()));
    }
}

pub(super) fn wrong_code() -> AuthError {
    AuthError::Forbidden("wrong code, or used already. Wait for the next one".into())
}
