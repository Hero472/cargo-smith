//! The proof that someone logged in.

use std::ops::Deref;

use crate::AuthError;
use crate::accounts::admin::as_system::AsSystem;
use crate::stores::UserRecord;

/// A user who has finished logging in, with a code if they need one.
///
/// [`issue_tokens`](crate::Accounts::issue_tokens) and
/// [`start_session`](crate::Accounts::start_session) ask for it, so a user who was only looked
/// up cannot be logged in by accident. It comes from [`Login::Done`](crate::Login::Done),
/// [`finish_login`](crate::Accounts::finish_login) and [`AsSystem::log_in`].
///
/// Use it like the [`UserRecord`] inside, as in `user.id`:
///
/// ```compile_fail,E0308
/// # use smith_auth::{Accounts, AuthError, AuthService};
/// # async fn example(accounts: &Accounts, auth: &AuthService) -> Result<(), AuthError> {
/// let user = accounts.find_user("ana").await?.unwrap();
/// accounts.issue_tokens(auth, &user).await?; // Does not compile: nobody logged in.
/// # Ok(())
/// # }
/// ```
///
/// Not printable with `{:?}`, because it contains secrets.
#[derive(Clone)]
pub struct LoggedIn(UserRecord);

impl LoggedIn {
    /// Only for code that has checked everything that a login needs.
    pub(crate) fn new(user: UserRecord) -> Self {
        Self(user)
    }

    /// The user, to keep. It no longer shows that they logged in.
    pub fn into_record(self) -> UserRecord {
        self.0
    }
}

impl Deref for LoggedIn {
    type Target = UserRecord;

    fn deref(&self) -> &UserRecord {
        &self.0
    }
}

impl AsSystem<'_> {
    /// Logs a user in **without a password or a code**, for example right after they
    /// registered, or if your app has its own way to find out who they are.
    ///
    /// It does not check whether their email is verified.
    ///
    /// # Errors
    /// [`AuthError::NotFound`] if there is no such user, and [`AuthError::Blocked`].
    pub async fn log_in(self, user_id: &str) -> Result<LoggedIn, AuthError> {
        let user = self.0.find_user_by_id(user_id).await?;
        let user = user.ok_or(AuthError::NotFound("no such user"))?;
        if user.is_blocked() {
            return Err(AuthError::Blocked);
        }
        Ok(LoggedIn(user))
    }
}

#[cfg(test)]
impl UserRecord {
    /// Skips the login in tests about what comes after it.
    pub(crate) fn logged_in(&self) -> LoggedIn {
        LoggedIn(self.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::test_utils::{accounts, stored_user};

    #[actix_web::test]
    async fn the_app_can_log_in_everyone_who_is_not_blocked() {
        let accounts = accounts();
        let system = accounts.as_system();
        let user = stored_user(&accounts).await;
        assert_eq!(system.log_in(&user.id).await.unwrap().id, user.id);
        system.block(&user.id, None, None).await.unwrap();
        let blocked = system.log_in(&user.id).await;
        assert!(matches!(blocked, Err(AuthError::Blocked)));
        let nobody = system.log_in("nobody").await;
        assert!(matches!(nobody, Err(AuthError::NotFound(_))));
    }
}
