//! Asks users who are logged in to show again that it is them.

use std::time::{Duration, SystemTime};

use super::Accounts;
use crate::stores::{Session, UserRecord};
use crate::{AuthError, CurrentUser};

/// How long ago users without a password may have logged in.
pub(crate) const RECENT: Duration = Duration::from_secs(10 * 60);

impl Accounts {
    /// Asks a user who is logged in for their password again, before something important
    /// such as deleting their account. So an unlocked computer is not enough.
    ///
    /// Users without a password must have logged in within the last 10 minutes.
    ///
    /// # Errors
    /// [`AuthError::Forbidden`] if the password is wrong or missing, or the login too old,
    /// and [`AuthError::TooManyAttempts`] after wrong passwords.
    pub async fn check_password(
        &self,
        user: &CurrentUser,
        password: Option<&str>,
    ) -> Result<(), AuthError> {
        self.confirm_identity(user, password).await.map(drop)
    }

    /// Before adding another way to log in, or a code that is needed for it.
    ///
    /// Otherwise someone could register with the email of another person, add their own
    /// phone, and lock out the owner of the email even after a password reset.
    pub(crate) fn needs_verified_email(&self, user: &UserRecord) -> Result<(), AuthError> {
        if self.email.is_some() && user.email_unverified() {
            Err(AuthError::EmailNotVerified)
        } else {
            Ok(())
        }
    }

    /// Before changes to how a user logs in. Asks for the password, or for a recent login if
    /// they have none, so that an unlocked computer is not enough.
    pub(crate) async fn confirm_identity(
        &self,
        user: &CurrentUser,
        password: Option<&str>,
    ) -> Result<(UserRecord, Session), AuthError> {
        let (user, session) = self.open_login(user).await?;
        if user.password_hash.is_some() {
            let password = password.ok_or(AuthError::Forbidden("password required".into()))?;
            self.check_own_password(&user, password).await?;
        } else if session.created_at + RECENT <= SystemTime::now() {
            return Err(AuthError::Forbidden("log in again to do this".into()));
        }
        Ok((user, session))
    }

    /// Like [`current_login`](Self::current_login), but rejects stateless tokens, which
    /// cannot be ended.
    pub(crate) async fn open_login(
        &self,
        user: &CurrentUser,
    ) -> Result<(UserRecord, Session), AuthError> {
        let (user, session) = self.current_login(user).await?;
        let session = session.ok_or(AuthError::Unauthorized("this login has ended"))?;
        Ok((user, session))
    }
}
