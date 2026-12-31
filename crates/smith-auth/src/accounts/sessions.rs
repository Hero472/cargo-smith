//! Cookie logins.

use std::time::{Duration, SystemTime};

use serde_json::{Value, json};

use super::Accounts;
use super::logged_in::LoggedIn;
use crate::stores::{Session, UserRecord};
use crate::{AuthError, AuthService, CurrentUser, generate_secret};

impl Accounts {
    /// Starts a cookie session and returns the secret to put in the cookie.
    ///
    /// `ttl` is usually the one of your [`SessionConfig`](crate::SessionConfig). A shorter one
    /// is not renewed when the user comes back.
    pub async fn start_session(&self, user: &LoggedIn, ttl: Duration) -> Result<String, AuthError> {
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
        self.logged_in(user).await;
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
        Ok(self.open_session(token).await?.map(|(user, _)| user))
    }

    /// Like [`session_user`](Self::session_user), and starts the time of the session again if
    /// some of it has passed. Then the cookie needs its time renewed too, and this is `true`.
    pub(crate) async fn use_session(
        &self,
        token: &str,
        ttl: Duration,
    ) -> Result<Option<(CurrentUser, bool)>, AuthError> {
        let Some((user, session)) = self.open_session(token).await? else {
            return Ok(None);
        };
        if !needs_renewal(&session, ttl) {
            return Ok(Some((user, false)));
        }
        let expires_at = SystemTime::now() + ttl;
        let renewed = self.inner.sessions.extend(&session.id, expires_at).await;
        // The session still works, so this is no reason to refuse the request.
        let renewed = renewed.unwrap_or_else(|err| {
            tracing::warn!("could not renew a session: {err}");
            false
        });
        Ok(Some((user, renewed)))
    }

    async fn open_session(&self, token: &str) -> Result<Option<(CurrentUser, Session)>, AuthError> {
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
        let user = CurrentUser {
            session_id: Some(session.id.clone()),
            data: data.map_or(Value::Null, |data| json!({ CurrentUser::APP_DATA: data })),
            ..self.login_user(&user).await?
        };
        Ok(Some((user, session)))
    }
}

/// Whether a day, or a tenth of a shorter `ttl`, has passed. More often would only cost time.
fn needs_renewal(session: &Session, ttl: Duration) -> bool {
    let step = (ttl / 10).min(Duration::from_secs(24 * 60 * 60));
    let at_most = ttl.saturating_sub(step);
    let length = session.expires_at.duration_since(session.created_at);
    let left = session.expires_at.duration_since(SystemTime::now());
    // Sessions that were started with a shorter time keep it.
    length.is_ok_and(|length| length >= at_most) && left.is_ok_and(|left| left < at_most)
}

/// Only the hash is stored, so a leaked database contains no usable cookies.
fn session_id(token: &str) -> String {
    AuthService::hash(token)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sessions_are_renewed_once_a_day() {
        const HOUR: Duration = Duration::from_secs(60 * 60);
        let ttl = HOUR * 24 * 30;
        let renews = |age: Duration, length: Duration| {
            let created_at = SystemTime::now() - age;
            let session = Session {
                id: String::new(),
                user_id: String::new(),
                refresh_id: None,
                previous_refresh_id: None,
                rotated_at: None,
                created_at,
                expires_at: created_at + length,
            };
            needs_renewal(&session, ttl)
        };
        assert!(!renews(HOUR * 23, ttl));
        assert!(renews(HOUR * 25, ttl));
        // Renewed before, a year after the login
        assert!(!renews(HOUR * 24 * 365, HOUR * 24 * 365 + ttl));
        assert!(renews(HOUR * 24 * 365, HOUR * 24 * 363 + ttl));
        // Started with an hour only
        assert!(!renews(HOUR / 2, HOUR));
    }

    use crate::accounts::test_utils::{accounts, stored_user};

    #[actix_web::test]
    async fn sessions_expire_and_are_stored_hashed() {
        let accounts = accounts();
        let user = stored_user(&accounts).await;
        let expired = accounts
            .start_session(&user.logged_in(), Duration::ZERO)
            .await
            .unwrap();
        assert!(accounts.session_user(&expired).await.unwrap().is_none());

        let ttl = Duration::from_secs(60);
        let token = accounts
            .start_session(&user.logged_in(), ttl)
            .await
            .unwrap();
        let current = accounts.session_user(&token).await.unwrap().unwrap();
        assert_eq!(current.username.as_deref(), Some("ana"));
        let id = current.session_id.unwrap();
        assert!(accounts.session_user(&id).await.unwrap().is_none());
    }
}
