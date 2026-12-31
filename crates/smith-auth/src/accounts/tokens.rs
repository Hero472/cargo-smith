//! JWT logins, renewed with single-use refresh tokens.

use std::time::{Duration, SystemTime};

use super::Accounts;
use super::logged_in::LoggedIn;
use super::token_data::warn_if_large;
use crate::stores::Session;
use crate::{AuthError, AuthService, TokenPair, generate_secret};

/// How long the previous refresh token still works after a refresh.
const RETRY_GRACE: Duration = Duration::from_secs(30);

impl Accounts {
    /// Issues JWTs for a user who has logged in. By default 15 minutes of access,
    /// renewable with [`refresh_tokens`](Self::refresh_tokens) for 7 days after each use.
    pub async fn issue_tokens(
        &self,
        auth: &AuthService,
        user: &LoggedIn,
    ) -> Result<TokenPair, AuthError> {
        let session = Session {
            id: generate_secret(),
            user_id: user.id.clone(),
            refresh_id: Some(generate_secret()),
            previous_refresh_id: None,
            rotated_at: None,
            created_at: SystemTime::now(),
            expires_at: SystemTime::now() + self.inner.config.refresh_ttl,
        };
        let data = self.load_token_data(user).await?;
        data.iter().for_each(warn_if_large);
        let current = self.login_user(user).await?;
        let pair = auth.session_pair(&current, data, &session, &self.inner.config)?;
        self.inner.sessions.create(session).await?;
        self.logged_in(user).await;
        Ok(pair)
    }

    /// Exchanges a refresh token for a new pair, with the user's current role
    /// and [`TokenData`](crate::TokenData).
    ///
    /// Each refresh token works once. If it is used again it was probably
    /// stolen, so that login is ended for everyone holding its tokens.
    ///
    /// The exception is a client that lost the reply and retries within 30
    /// seconds: it gets the refresh token it missed, so there is still only one.
    pub async fn refresh_tokens(
        &self,
        auth: &AuthService,
        refresh_token: &str,
    ) -> Result<TokenPair, AuthError> {
        const REJECTED: AuthError = AuthError::Unauthorized("invalid refresh token");

        let claims = auth.verify_refresh_token(refresh_token)?;
        let (Some(id), Some(used)) = (claims.sid, claims.jti) else {
            return Err(REJECTED);
        };
        let Some(user) = self.inner.users.find_by_id(&claims.sub).await? else {
            return Err(REJECTED);
        };
        if user.is_blocked() {
            return Err(AuthError::Blocked);
        }

        // Before using up the token, in case it fails.
        let data = self.load_token_data(&user).await?;
        let current = self.login_user(&user).await?;
        let next = generate_secret();
        let expires_at = SystemTime::now() + self.inner.config.refresh_ttl;
        let sessions = &self.inner.sessions;
        let rotated = sessions.rotate(&id, &used, &next, expires_at).await?;

        let Some(session) = sessions.find(&id).await? else {
            return Err(REJECTED);
        };
        if rotated || is_retry(&session, &used) {
            return auth.session_pair(&current, data, &session, &self.inner.config);
        }
        tracing::warn!(user_id = %user.id, "refresh token used twice, ending that login");
        sessions.delete(&id).await?;
        self.tell_logged_out(&user.id, Some(&id)).await;
        Err(REJECTED)
    }
}

/// Whether `used` was replaced only moments ago.
fn is_retry(session: &Session, used: &str) -> bool {
    let now = SystemTime::now();
    session.previous_refresh_id.as_deref() == Some(used)
        && session.rotated_at.is_some_and(|at| at + RETRY_GRACE > now)
        && session.expires_at > now
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Role;
    use crate::accounts::test_utils::{accounts, stored_user};

    fn jwt() -> AuthService {
        AuthService::new(generate_secret()).unwrap()
    }

    #[actix_web::test]
    async fn reused_refresh_tokens_end_the_login() {
        let (accounts, auth) = (accounts(), jwt());
        let user = stored_user(&accounts).await;
        let refresh = async |token: &str| accounts.refresh_tokens(&auth, token).await;

        let stolen = accounts
            .issue_tokens(&auth, &user.logged_in())
            .await
            .unwrap();
        let other_device = accounts
            .issue_tokens(&auth, &user.logged_in())
            .await
            .unwrap();
        let second = refresh(&stolen.refresh_token).await.unwrap();
        let third = refresh(&second.refresh_token).await.unwrap();
        assert!(refresh(&stolen.refresh_token).await.is_err());
        assert!(refresh(&third.refresh_token).await.is_err());
        assert!(refresh(&other_device.refresh_token).await.is_ok());

        // These tokens must not get around the check through the stateless API.
        assert!(auth.refresh_stateless(&other_device.refresh_token).is_err());
        let stateless = auth.stateless_token_pair(&user.id, "ana", Role::USER);
        assert!(refresh(&stateless.unwrap().refresh_token).await.is_err());
    }

    #[actix_web::test]
    async fn lost_replies_can_be_retried_for_a_moment() {
        let (accounts, auth) = (accounts(), jwt());
        let user = stored_user(&accounts).await;
        let refresh = async |token: &str| accounts.refresh_tokens(&auth, token).await;
        let refresh_id = |token: &str| auth.verify_refresh_token(token).unwrap().jti;

        let first = accounts
            .issue_tokens(&auth, &user.logged_in())
            .await
            .unwrap();
        let lost = refresh(&first.refresh_token).await.unwrap();
        let retried = refresh(&first.refresh_token).await.unwrap();
        // The same refresh token again, not a second one.
        assert_eq!(
            refresh_id(&lost.refresh_token),
            refresh_id(&retried.refresh_token)
        );

        // Pretend that refresh happened longer ago.
        let sessions = &accounts.inner.sessions;
        let id = auth.verify_refresh_token(&first.refresh_token).unwrap().sid;
        let mut session = sessions.find(&id.unwrap()).await.unwrap().unwrap();
        session.rotated_at = Some(SystemTime::now() - RETRY_GRACE);
        sessions.create(session).await.unwrap();
        assert!(refresh(&first.refresh_token).await.is_err());
        assert!(refresh(&retried.refresh_token).await.is_err());
    }

    #[actix_web::test]
    async fn logout_ends_one_or_all_logins() {
        let (accounts, auth) = (accounts(), jwt());
        let user = stored_user(&accounts).await;
        let one = accounts
            .issue_tokens(&auth, &user.logged_in())
            .await
            .unwrap();
        let two = accounts
            .issue_tokens(&auth, &user.logged_in())
            .await
            .unwrap();

        let claims = auth.verify_access_token(&one.access_token).unwrap();
        accounts.logout(&claims.into()).await.unwrap();
        assert!(
            accounts
                .refresh_tokens(&auth, &one.refresh_token)
                .await
                .is_err()
        );
        let two = accounts
            .refresh_tokens(&auth, &two.refresh_token)
            .await
            .unwrap();
        accounts.logout_everywhere(&user.id).await.unwrap();
        assert!(
            accounts
                .refresh_tokens(&auth, &two.refresh_token)
                .await
                .is_err()
        );
    }
}
