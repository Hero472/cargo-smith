//! The app's own data in tokens.

use async_trait::async_trait;
use serde::Serialize;
use serde_json::Value;

use crate::stores::UserRecord;
use crate::{Accounts, AuthError, CurrentUser};

/// Tokens travel with every request, and servers limit the size of headers.
const LARGE_BYTES: usize = 1000;

/// Adds your own data to tokens, so that handlers have it without asking the
/// database. They read it with [`CurrentUser::read_data`].
///
/// ```
/// use serde::{Deserialize, Serialize};
/// use smith_auth::{AuthError, CurrentUser, TokenData, UserRecord};
///
/// #[derive(Serialize, Deserialize)]
/// struct MyData {
///     company_id: String,
/// }
///
/// struct Companies; // with your database
///
/// #[async_trait::async_trait]
/// impl TokenData for Companies {
///     type Data = MyData;
///
///     async fn load(&self, user: &UserRecord) -> Result<MyData, AuthError> {
///         // Find the company of `user.id`
///         Ok(MyData { company_id: "42".into() })
///     }
/// }
///
/// async fn invoices(user: CurrentUser) -> Result<String, AuthError> {
///     let my: MyData = user.read_data()?;
///     Ok(format!("invoices of company {}", my.company_id))
/// }
/// ```
///
/// Suited for a few small things that most requests need. Whoever holds a token can
/// read it, although not change it, so it is no place for secrets.
///
/// With JWTs the data is as old as the access token, up to 15 minutes by default. After
/// changing it, let the client refresh its tokens. Ask the database for anything that
/// must be exact. With cookie sessions, `load` runs on every request instead.
#[async_trait]
pub trait TokenData: Send + Sync + 'static {
    type Data: Serialize + Send;

    /// Runs when a user logs in, and whenever their tokens are refreshed.
    ///
    /// # Errors
    /// They end the login or the refresh. If a user may lack the data, return a
    /// default instead.
    async fn load(&self, user: &UserRecord) -> Result<Self::Data, AuthError>;
}

/// [`TokenData`] for any type of data.
#[async_trait]
pub(in crate::accounts) trait LoadJson: Send + Sync {
    async fn load_json(&self, user: &UserRecord) -> Result<Value, AuthError>;
}

#[async_trait]
impl<T: TokenData> LoadJson for T {
    async fn load_json(&self, user: &UserRecord) -> Result<Value, AuthError> {
        serde_json::to_value(self.load(user).await?)
            .map_err(|e| AuthError::Internal(format!("token data: {e}")))
    }
}

impl Accounts {
    /// `None` without [`with_token_data`](crate::AccountsBuilder::with_token_data).
    pub(in crate::accounts) async fn load_token_data(
        &self,
        user: &UserRecord,
    ) -> Result<Option<Value>, AuthError> {
        match &self.token_data {
            Some(source) => source.load_json(user).await.map(Some),
            None => Ok(None),
        }
    }
}

pub(in crate::accounts) fn warn_if_large(data: &Value) {
    let bytes = data.to_string().len();
    if bytes > LARGE_BYTES {
        tracing::warn!(
            bytes,
            "token data is sent with every request, keep it small"
        );
    }
}

impl CurrentUser {
    /// Reads the data that your [`TokenData`] added.
    ///
    /// # Errors
    /// [`AuthError::Unauthorized`] if it is missing or does not fit `T`. This happens
    /// after you change the type, and makes clients refresh their old tokens.
    pub fn read_data<T: serde::de::DeserializeOwned>(&self) -> Result<T, AuthError> {
        T::deserialize(&self.data[Self::APP_DATA]).map_err(|e| {
            tracing::warn!(error = %e, "the token data does not fit, is TokenData set up?");
            AuthError::Unauthorized("outdated token")
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::Duration;

    use serde::Deserialize;

    use super::*;
    use crate::accounts::test_utils::{accounts, builder, stored_user};
    use crate::{AuthService, generate_secret};

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Visits {
        count: u32,
        role: String,
    }

    /// Counts how often it is asked, and fails at 0.
    struct Counter(Arc<AtomicU32>);

    #[async_trait]
    impl TokenData for Counter {
        type Data = Visits;

        async fn load(&self, _: &UserRecord) -> Result<Visits, AuthError> {
            match self.0.load(Ordering::SeqCst) {
                0 => Err(AuthError::Forbidden("no company".into())),
                count => {
                    self.0.store(count + 1, Ordering::SeqCst);
                    let role = "admin".into();
                    Ok(Visits { count, role })
                }
            }
        }
    }

    fn counting() -> (Accounts, Arc<AtomicU32>) {
        let count = Arc::new(AtomicU32::new(1));
        let accounts = builder().with_token_data(Counter(count.clone()));
        (accounts.build().unwrap(), count)
    }

    fn count(user: &CurrentUser) -> u32 {
        user.read_data::<Visits>().unwrap().count
    }

    #[actix_web::test]
    async fn is_loaded_at_login_and_refresh() {
        let (accounts, counter) = counting();
        let auth = AuthService::new(generate_secret()).unwrap();
        let user = stored_user(&accounts).await;
        let current = |token: &str| CurrentUser::from(auth.verify_access_token(token).unwrap());

        let first = accounts
            .issue_tokens(&auth, &user.logged_in())
            .await
            .unwrap();
        let ana = current(&first.access_token);
        assert_eq!((count(&ana), count(&ana)), (1, 1));
        // It cannot replace what the crate puts into tokens.
        assert_eq!((&ana.id, ana.role.as_deref()), (&user.id, Some("user")));
        let refresh = auth.verify_refresh_token(&first.refresh_token).unwrap();
        assert!(CurrentUser::from(refresh).read_data::<Visits>().is_err());

        let second = accounts.refresh_tokens(&auth, &first.refresh_token).await;
        let second = second.unwrap();
        assert_eq!(count(&current(&second.access_token)), 2);

        // A failure does not use up the refresh token.
        counter.store(0, Ordering::SeqCst);
        for _ in 0..2 {
            let failed = accounts.refresh_tokens(&auth, &second.refresh_token).await;
            assert!(matches!(failed, Err(AuthError::Forbidden(_))));
        }
        assert!(
            accounts
                .issue_tokens(&auth, &user.logged_in())
                .await
                .is_err()
        );
        counter.store(7, Ordering::SeqCst);
        let third = accounts.refresh_tokens(&auth, &second.refresh_token).await;
        assert_eq!(count(&current(&third.unwrap().access_token)), 7);
    }

    #[actix_web::test]
    async fn is_fresh_on_every_request_with_cookies() {
        let (accounts, counter) = counting();
        let user = stored_user(&accounts).await;
        let ttl = Duration::from_secs(60);
        let cookie = accounts
            .start_session(&user.logged_in(), ttl)
            .await
            .unwrap();
        for value in [5, 9] {
            counter.store(value, Ordering::SeqCst);
            let current = accounts.session_user(&cookie).await.unwrap().unwrap();
            assert_eq!(count(&current), value);
        }
        counter.store(0, Ordering::SeqCst);
        assert!(accounts.session_user(&cookie).await.is_err());
        assert!(
            accounts
                .start_session(&user.logged_in(), ttl)
                .await
                .is_err()
        );
    }

    #[actix_web::test]
    async fn outdated_tokens_must_be_refreshed() {
        let accounts = accounts();
        let auth = AuthService::new(generate_secret()).unwrap();
        let user = stored_user(&accounts).await;
        let tokens = accounts
            .issue_tokens(&auth, &user.logged_in())
            .await
            .unwrap();
        let claims = auth.verify_access_token(&tokens.access_token).unwrap();
        assert!(matches!(
            CurrentUser::from(claims).read_data::<Visits>(),
            Err(AuthError::Unauthorized(_))
        ));
    }
}
