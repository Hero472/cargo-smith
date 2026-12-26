//! Cookie logins.

use std::time::{Duration, SystemTime};

use serde_json::{Value, json};

use super::Accounts;
use super::events::Event;
use crate::stores::{Session, UserRecord};
use crate::{AuthError, AuthService, CurrentUser, generate_secret};

impl Accounts {
    /// Starts a cookie session and returns the secret to put in the cookie.
    pub async fn start_session(
        &self,
        user: &UserRecord,
        ttl: Duration,
    ) -> Result<String, AuthError> {
        // Otherwise the login would seem to work, and every request after it fail.
        self.load_token_data(user).await?;
        let token = generate_secret();
        let session = Session {
            id: session_id(&token),
            user_id: user.id.clone(),
            refresh_id: None,
            previous_refresh_id: None,
            rotated_at: None,
            created_at: SystemTime::now(),
            expires_at: SystemTime::now() + ttl,
        };
        self.inner.sessions.create(session).await?;
        self.tell(Event::LoggedIn(user.clone())).await;
        Ok(token)
    }

    /// The user of a login of any kind, if it is still open and they are not blocked.
    pub(crate) async fn user_of_session(&self, id: &str) -> Result<Option<UserRecord>, AuthError> {
        let session = self.inner.sessions.find(id).await?;
        let Some(session) = session.filter(|s| s.expires_at > SystemTime::now()) else {
            return Ok(None);
        };
        let user = self.inner.users.find_by_id(&session.user_id).await?;
        Ok(user.filter(|user| !user.is_blocked()))
    }

    #[cfg(test)]
    pub(crate) async fn store_session(&self, session: Session) -> Result<(), AuthError> {
        Ok(self.inner.sessions.create(session).await?)
    }

    /// Returns the user a session cookie belongs to, or `None` if it is not valid.
    pub async fn session_user(&self, token: &str) -> Result<Option<CurrentUser>, AuthError> {
        let Some(session) = self.inner.sessions.find(&session_id(token)).await? else {
            return Ok(None);
        };
        // Sessions with a refresh ID belong to JWT logins.
        if session.refresh_id.is_some() || session.expires_at <= SystemTime::now() {
            return Ok(None);
        }
        let user = self.inner.users.find_by_id(&session.user_id).await?;
        let Some(user) = user.filter(|user| !user.is_blocked()) else {
            return Ok(None);
        };
        let data = self.load_token_data(&user).await?;
        Ok(Some(CurrentUser {
            session_id: Some(session.id),
            data: data.map_or(Value::Null, |data| json!({ CurrentUser::APP_DATA: data })),
            ..self.login_user(&user).await?
        }))
    }
}

/// Only the hash is stored, so a leaked database contains no usable cookies.
fn session_id(token: &str) -> String {
    AuthService::hash(token)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::test_utils::{accounts, stored_user};

    #[actix_web::test]
    async fn sessions_expire_and_are_stored_hashed() {
        let accounts = accounts();
        let user = stored_user(&accounts).await;
        let expired = accounts.start_session(&user, Duration::ZERO).await.unwrap();
        assert!(accounts.session_user(&expired).await.unwrap().is_none());

        let ttl = Duration::from_secs(60);
        let token = accounts.start_session(&user, ttl).await.unwrap();
        let current = accounts.session_user(&token).await.unwrap().unwrap();
        assert_eq!(current.username.as_deref(), Some("ana"));
        let id = current.session_id.unwrap();
        assert!(accounts.session_user(&id).await.unwrap().is_none());
    }
}
