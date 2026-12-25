//! Logging in when a code may be needed too.

use std::net::IpAddr;
use std::time::{Duration, SystemTime};

use crate::stores::{PendingLogin, UserRecord};
use crate::{Accounts, AuthError, AuthService, generate_secret};

/// How long a user can take to type the code.
const LOGIN_TTL: Duration = Duration::from_secs(5 * 60);
const EXPIRED: AuthError = AuthError::Unauthorized("this login expired, log in again");

/// Whether a user is logged in, or has to type a code first.
///
/// ```
/// # use smith_auth::{Accounts, AuthError, Login};
/// # async fn example(accounts: &Accounts, password: &str) -> Result<(), AuthError> {
/// match accounts.login("ana", password, None).await? {
///     Login::Done(user) => { /* `issue_tokens` or `start_session` */ }
///     Login::CodeNeeded(token) => { /* ask for the code, then `finish_login` */ }
/// }
/// # Ok(())
/// # }
/// ```
///
/// Not printable with `{:?}`, because it contains secrets.
#[must_use = "the user may still have to type a code"]
pub enum Login {
    Done(UserRecord),
    /// The user turned on two-factor login, and is **not logged in yet**. Send the token to
    /// them, and pass it to [`finish_login`](Accounts::finish_login) with their code. It
    /// works for 5 minutes and for nothing else.
    CodeNeeded(String),
}

impl Login {
    /// The user, for apps without [`with_two_factor`](Accounts::with_two_factor).
    ///
    /// # Errors
    /// [`AuthError::Forbidden`] if a code is needed. Nobody gets in without it.
    pub fn into_user(self) -> Result<UserRecord, AuthError> {
        match self {
            Self::Done(user) => Ok(user),
            Self::CodeNeeded(_) => Err(AuthError::Forbidden("a code is needed too".into())),
        }
    }
}

impl Accounts {
    /// Finishes a login that needed a code, with the token of [`Login::CodeNeeded`]. Takes
    /// the six digits of the app or a recovery code. Then continue as after
    /// [`login`](Self::login).
    ///
    /// Pass the client's address, as in `login`, to limit guesses for many users from one
    /// address.
    ///
    /// # Errors
    /// * [`AuthError::Forbidden`] (403) if the code is wrong. The user can try again with the
    ///   same token.
    /// * [`AuthError::Unauthorized`] (401) if the token is wrong, used or older than 5
    ///   minutes, or the user logged out everywhere. They have to log in again.
    /// * [`AuthError::TooManyAttempts`] after 5 wrong codes in 15 minutes, and
    ///   [`AuthError::Blocked`].
    pub async fn finish_login(
        &self,
        token: &str,
        code: &str,
        ip: Option<IpAddr>,
    ) -> Result<UserRecord, AuthError> {
        let settings = self.two_factor_settings()?;
        let token_hash = AuthService::hash(token);

        // 1. Who is it? They have shown the password already.
        let login = settings.store.find_login(&token_hash).await?;
        let login = login
            .filter(|login| login.expires_at > SystemTime::now())
            .ok_or(EXPIRED)?;
        let stored = settings.enabled(&login.user_id).await?.ok_or(EXPIRED)?;

        // 2. Check the code
        let attempts = format!("two-factor: {}", login.user_id);
        self.login_limiter().attempt(&attempts, ip)?;
        settings.use_code(&stored, code).await?;
        self.login_limiter().succeeded(&attempts, ip);

        // 3. Use up the token, and let the user in as they are now
        if !settings.store.take_login(&token_hash).await? {
            return Err(EXPIRED);
        }
        let user = self.find_user_by_id(&login.user_id).await?.ok_or(EXPIRED)?;
        if user.is_blocked() {
            return Err(AuthError::Blocked);
        }
        Ok(user)
    }

    /// The last step of every kind of login: asks for a code if the user wants that.
    pub(crate) async fn ask_for_code(&self, user: UserRecord) -> Result<Login, AuthError> {
        let Some(settings) = &self.two_factor else {
            return Ok(Login::Done(user));
        };
        if settings.enabled(&user.id).await?.is_none() {
            return Ok(Login::Done(user));
        }
        let token = generate_secret();
        let login = PendingLogin {
            token_hash: AuthService::hash(&token),
            user_id: user.id,
            expires_at: SystemTime::now() + LOGIN_TTL,
        };
        settings.store.create_login(login).await?;
        Ok(Login::CodeNeeded(token))
    }
}
