//! Finds out whether a login is still open. Nothing else decides it.

use std::time::SystemTime;

use super::Accounts;
use crate::stores::{Session, UserRecord};
use crate::{AuthError, CurrentUser};

pub(crate) const ENDED: AuthError = AuthError::Unauthorized("this login has ended");

impl Session {
    pub(crate) fn is_open(&self) -> bool {
        self.expires_at > SystemTime::now()
    }
}

impl Accounts {
    /// The user in the database and their login, if it is still open and they are not
    /// blocked. Stateless tokens have none.
    pub(crate) async fn current_login(
        &self,
        user: &CurrentUser,
    ) -> Result<(UserRecord, Option<Session>), AuthError> {
        let (record, session) = match &user.session_id {
            Some(id) => {
                let (record, session) = self.find_login(id).await?.ok_or(ENDED)?;
                (record, Some(session))
            }
            None => {
                let record = self.find_user_by_id(&user.id).await?;
                let record = record.ok_or(AuthError::Unauthorized("user no longer exists"))?;
                (record, None)
            }
        };
        if record.id != user.id {
            return Err(ENDED);
        }
        if record.is_blocked() {
            return Err(AuthError::Blocked);
        }
        Ok((record, session))
    }

    /// Like [`current_login`](Self::current_login), but rejects stateless tokens, which
    /// cannot be ended.
    pub(crate) async fn open_login(
        &self,
        user: &CurrentUser,
    ) -> Result<(UserRecord, Session), AuthError> {
        let (user, session) = self.current_login(user).await?;
        Ok((user, session.ok_or(ENDED)?))
    }

    /// A login of any kind by its ID, if it is still open and the user not blocked.
    pub(crate) async fn login_by_id(
        &self,
        id: &str,
    ) -> Result<Option<(UserRecord, Session)>, AuthError> {
        let found = self.find_login(id).await?;
        Ok(found.filter(|(user, _)| !user.is_blocked()))
    }

    /// Does not look at blocks, because not every caller answers them in the same way.
    async fn find_login(&self, id: &str) -> Result<Option<(UserRecord, Session)>, AuthError> {
        let session = self.inner.sessions.find(id).await?;
        let Some(session) = session.filter(Session::is_open) else {
            return Ok(None);
        };
        let user = self.find_user_by_id(&session.user_id).await?;
        Ok(user.map(|user| (user, session)))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::accounts::test_utils::{PASSWORD, accounts, registration, session, stored_user};

    #[actix_web::test]
    async fn only_open_logins_count() {
        let accounts = accounts();
        let system = accounts.as_system();
        let user = stored_user(&accounts).await;
        let ana = session(&accounts, &user).await;
        let id = ana.session_id.clone().unwrap();
        assert!(accounts.open_login(&ana).await.is_ok());
        assert!(accounts.login_by_id(&id).await.unwrap().is_some());

        // The login of someone else
        let bob = accounts.register(registration("bob", PASSWORD), None).await;
        let bob = CurrentUser {
            id: bob.unwrap().unwrap().id,
            ..ana.clone()
        };
        let ended = |result| matches!(result, Err(AuthError::Unauthorized(_)));
        assert!(ended(accounts.open_login(&bob).await));

        // Tokens without a login
        let stateless = CurrentUser {
            session_id: None,
            ..ana.clone()
        };
        assert!(accounts.current_login(&stateless).await.is_ok());
        assert!(ended(accounts.open_login(&stateless).await));

        // `block` ends logins, so this one started at the same moment.
        system.block(&user.id, None, None).await.unwrap();
        let late = Session {
            id: "late".into(),
            user_id: user.id.clone(),
            refresh_id: None,
            previous_refresh_id: None,
            rotated_at: None,
            created_at: SystemTime::now(),
            expires_at: SystemTime::now() + Duration::from_secs(60),
        };
        accounts.store_session(late.clone()).await.unwrap();
        let ana = CurrentUser {
            session_id: Some(late.id.clone()),
            ..ana
        };
        let blocked = accounts.open_login(&ana).await;
        assert!(matches!(blocked, Err(AuthError::Blocked)));
        assert!(accounts.login_by_id(&late.id).await.unwrap().is_none());

        // Too old
        system.unblock(&user.id).await.unwrap();
        assert!(accounts.open_login(&ana).await.is_ok());
        let old = Session {
            id: "old".into(),
            expires_at: SystemTime::now(),
            ..late
        };
        accounts.store_session(old).await.unwrap();
        let ana = CurrentUser {
            session_id: Some("old".into()),
            ..ana
        };
        assert!(ended(accounts.open_login(&ana).await));
        assert!(accounts.login_by_id("old").await.unwrap().is_none());
    }
}
