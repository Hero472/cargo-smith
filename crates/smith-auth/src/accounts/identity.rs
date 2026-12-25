//! Asks users who are logged in to show again that it is them.

use std::time::{Duration, SystemTime};

use super::Accounts;
use crate::stores::{Session, UserRecord};
use crate::{AuthError, CurrentUser};

/// How long ago users without a password may have logged in.
pub(crate) const RECENT: Duration = Duration::from_secs(10 * 60);

impl Accounts {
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
