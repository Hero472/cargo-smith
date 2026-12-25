//! Connecting providers to an account that exists already.

use std::time::{Duration, SystemTime};

use super::login::start;
use super::provider::ProviderSettings;
use super::{ProviderKind, ProviderLogin, ProviderOutcome, ProviderStart, ProviderUser};
use crate::stores::{Identity, Session, UserRecord};
use crate::{Accounts, AuthError, CurrentUser, Message};

/// How long ago users without a password may have logged in.
const RECENT: Duration = Duration::from_secs(10 * 60);
const ENDED: AuthError = AuthError::Unauthorized("this login has ended");

impl Accounts {
    /// Lets a user who is logged in also log in with a provider from now on. Continue as
    /// with [`start_provider_login`](Self::start_provider_login).
    ///
    /// It asks for the password again, so that an unlocked computer is not enough. Users
    /// without one must have logged in within the last 10 minutes.
    ///
    /// # Errors
    /// [`AuthError::Forbidden`] if the password is wrong or missing, or the login too old,
    /// and [`AuthError::TooManyAttempts`] after wrong passwords.
    pub async fn start_connecting(
        &self,
        kind: ProviderKind,
        user: &CurrentUser,
        password: Option<&str>,
    ) -> Result<ProviderStart, AuthError> {
        let settings = self.provider_settings()?;
        let provider = settings.get(kind)?;
        let (_, session) = self.confirm_identity(user, password).await?;
        start(settings, provider, Some(session.id)).await
    }

    /// Removes a provider from an account. Returns `false` if it was not connected.
    ///
    /// Asks for the password as [`start_connecting`](Self::start_connecting) does.
    ///
    /// # Errors
    /// [`AuthError::Forbidden`] too if the user could not log in any more.
    pub async fn disconnect_provider(
        &self,
        kind: ProviderKind,
        user: &CurrentUser,
        password: Option<&str>,
    ) -> Result<bool, AuthError> {
        let settings = self.provider_settings()?;
        let (user, _) = self.confirm_identity(user, password).await?;
        let connected = settings.store.find_for_user(&user.id).await?;
        let mut connected = connected.into_iter();
        let Some(identity) = connected.find(|i| i.provider == kind.as_str()) else {
            return Ok(false);
        };
        let removed = settings.store.disconnect(&user.id, kind.as_str()).await?;
        // Checked afterwards, as two may be removed at the same moment.
        if user.password_hash.is_none() && self.connected_providers(&user.id).await?.is_empty() {
            settings.store.connect(identity).await?;
            return Err(AuthError::Forbidden(
                "this is your only way to log in, set a password first".into(),
            ));
        }
        Ok(removed)
    }

    /// The providers that a user can log in with.
    pub async fn connected_providers(&self, user_id: &str) -> Result<Vec<ProviderKind>, AuthError> {
        let settings = self.provider_settings()?;
        let connected = settings.store.find_for_user(user_id).await?;
        let kinds = connected.iter().filter_map(|i| settings.find(&i.provider));
        Ok(kinds.map(|provider| provider.kind()).collect())
    }

    pub(super) async fn finish_connecting(
        &self,
        settings: &ProviderSettings,
        kind: ProviderKind,
        found: ProviderUser,
        session_id: &str,
    ) -> Result<ProviderLogin, AuthError> {
        let user = self.user_of_session(session_id).await?.ok_or(ENDED)?;
        let provider = kind.as_str();
        let identity = Identity {
            provider: provider.to_string(),
            subject: found.id.clone(),
            user_id: user.id.clone(),
            connected_at: SystemTime::now(),
        };
        if settings.store.connect(identity).await? {
            // The user may have logged out everywhere, to stop whoever is doing this.
            if self.user_of_session(session_id).await?.is_none() {
                settings.store.disconnect(&user.id, provider).await?;
                return Err(ENDED);
            }
            self.notify_in_background(&user, Message::ProviderConnected { provider: kind });
        } else {
            let owner = settings.store.find(provider, &found.id).await?;
            if owner.is_none_or(|identity| identity.user_id != user.id) {
                return Err(AuthError::ProviderInUse);
            }
        }
        Ok(ProviderLogin {
            user,
            outcome: ProviderOutcome::Connected,
        })
    }

    async fn confirm_identity(
        &self,
        user: &CurrentUser,
        password: Option<&str>,
    ) -> Result<(UserRecord, Session), AuthError> {
        let (user, session) = self.current_login(user).await?;
        // Stateless tokens cannot be ended, so they are not enough.
        let session = session.ok_or(ENDED)?;
        if user.password_hash.is_some() {
            let password = password.ok_or(AuthError::Forbidden("password required".into()))?;
            self.check_own_password(&user, password).await?;
        } else if session.created_at + RECENT <= SystemTime::now() {
            return Err(AuthError::Forbidden("log in again to do this".into()));
        }
        Ok((user, session))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::test_utils::{EMAIL, Inbox, PASSWORD, registration};
    use crate::providers::test_utils::{Browser, setup};
    use crate::{AuthService, MemoryVerifications, generate_secret};
    use ProviderKind::{GitHub, Google};

    fn forbidden<T>(result: Result<T, AuthError>) -> bool {
        matches!(result, Err(AuthError::Forbidden(_)))
    }

    fn ended<T>(result: Result<T, AuthError>) -> bool {
        matches!(result, Err(AuthError::Unauthorized(_)))
    }

    async fn session(accounts: &Accounts, user: &UserRecord) -> CurrentUser {
        let ttl = Duration::from_secs(60 * 60);
        let cookie = accounts.start_session(user, ttl).await.unwrap();
        accounts.session_user(&cookie).await.unwrap().unwrap()
    }

    /// Ana has a password and is logged in.
    async fn ana() -> (Accounts, Inbox, CurrentUser) {
        let inbox = Inbox::default();
        let accounts = setup().with_email(MemoryVerifications::default(), inbox.clone());
        let ana = registration("ana", PASSWORD);
        let ana = accounts
            .as_system()
            .create_user(ana, crate::Role::USER)
            .await;
        let ana = session(&accounts, &ana.unwrap()).await;
        (accounts, inbox, ana)
    }

    async fn connect(
        accounts: &Accounts,
        kind: ProviderKind,
        user: &CurrentUser,
        password: Option<&str>,
        profile: &str,
    ) -> Result<ProviderLogin, AuthError> {
        let start = accounts.start_connecting(kind, user, password).await?;
        Browser::from(start).finish(accounts, kind, profile).await
    }

    #[actix_web::test]
    async fn connects_with_the_password_and_tells_the_user() {
        let (accounts, inbox, ana) = ana().await;
        for password in [None, Some("wrong")] {
            assert!(forbidden(
                accounts.start_connecting(Google, &ana, password).await
            ));
        }
        let taken = Browser::log_in(&accounts, Google, &format!("1:{EMAIL}")).await;
        assert!(matches!(taken, Err(AuthError::AccountExists)));

        for _ in 0..2 {
            let done = connect(&accounts, Google, &ana, Some(PASSWORD), "1:x@example.com");
            let done = done.await.unwrap();
            assert_eq!(
                (done.outcome, &done.user.id),
                (ProviderOutcome::Connected, &ana.id)
            );
        }
        let notice = inbox.wait_for(1).await.message;
        let google = |m| matches!(m, Message::ProviderConnected { provider: Google });
        assert!(google(notice));
        let login = Browser::log_in(&accounts, Google, &format!("1:{EMAIL}")).await;
        assert_eq!(login.unwrap().user.id, ana.id);

        // Neither a second one, nor that of someone else
        let second = connect(&accounts, Google, &ana, Some(PASSWORD), "2:").await;
        assert!(matches!(second, Err(AuthError::ProviderInUse)));
        let bob = Browser::log_in(&accounts, GitHub, "5:bob@example.com").await;
        let bob = session(&accounts, &bob.unwrap().user).await;
        let stolen = connect(&accounts, Google, &bob, None, "1:").await;
        assert!(matches!(stolen, Err(AuthError::ProviderInUse)));
        assert_eq!(
            accounts.connected_providers(&ana.id).await.unwrap(),
            [Google]
        );
        assert_eq!(
            accounts.connected_providers(&bob.id).await.unwrap(),
            [GitHub]
        );
    }

    #[actix_web::test]
    async fn a_thief_does_not_stay() {
        let (accounts, inbox, ana) = ana().await;
        // Logging out everywhere stops one who is connecting.
        let start = accounts
            .start_connecting(Google, &ana, Some(PASSWORD))
            .await;
        accounts.logout_everywhere(&ana.id).await.unwrap();
        let thief = Browser::from(start.unwrap());
        assert!(ended(thief.finish(&accounts, Google, "6:").await));
        assert!(ended(
            accounts
                .start_connecting(Google, &ana, Some(PASSWORD))
                .await
        ));

        // Resetting the password removes one who has connected.
        let user = accounts.login("ana", PASSWORD, None).await.unwrap();
        let again = session(&accounts, &user).await;
        let thief = connect(
            &accounts,
            Google,
            &again,
            Some(PASSWORD),
            "6:evil@example.com",
        );
        thief.await.unwrap();
        inbox.wait_for(1).await;
        accounts.request_password_reset(EMAIL, None).await.unwrap();
        let Message::ResetPassword { token } = inbox.wait_for(2).await.message else {
            panic!("not a reset");
        };
        accounts
            .reset_password(&token, "battery staple")
            .await
            .unwrap();
        assert!(
            accounts
                .connected_providers(&ana.id)
                .await
                .unwrap()
                .is_empty()
        );
        let back = Browser::log_in(&accounts, Google, "6:evil@example.com").await;
        assert_ne!(back.unwrap().user.id, ana.id);
    }

    #[actix_web::test]
    async fn without_a_password_the_login_must_be_recent() {
        let accounts = setup();
        let user = Browser::log_in(&accounts, Google, "1:ana@example.com").await;
        let user = user.unwrap().user;
        let recent = session(&accounts, &user).await;
        connect(&accounts, GitHub, &recent, None, "9:")
            .await
            .unwrap();

        let old = Session {
            id: generate_secret(),
            user_id: user.id.clone(),
            refresh_id: None,
            previous_refresh_id: None,
            rotated_at: None,
            created_at: SystemTime::now() - RECENT,
            expires_at: SystemTime::now() + RECENT,
        };
        let mut old_user = recent.clone();
        old_user.session_id = Some(old.id.clone());
        accounts.store_session(old).await.unwrap();
        assert!(forbidden(
            accounts.start_connecting(GitHub, &old_user, None).await
        ));
        assert!(forbidden(
            accounts.disconnect_provider(GitHub, &old_user, None).await
        ));

        // Refreshing does not make a login recent, and stateless tokens never are.
        let mut stateless = recent.clone();
        stateless.session_id = None;
        assert!(ended(
            accounts.start_connecting(GitHub, &stateless, None).await
        ));
        let auth = AuthService::new(generate_secret()).unwrap();
        let tokens = accounts.issue_tokens(&auth, &user).await.unwrap();
        let claims = auth.verify_access_token(&tokens.access_token).unwrap();
        assert!(
            accounts
                .start_connecting(GitHub, &claims.into(), None)
                .await
                .is_ok()
        );
    }

    #[actix_web::test]
    async fn keeps_one_way_to_log_in() {
        let accounts = setup();
        let user = Browser::log_in(&accounts, Google, "1:ana@example.com").await;
        let ana = session(&accounts, &user.unwrap().user).await;
        assert!(forbidden(
            accounts.disconnect_provider(Google, &ana, None).await
        ));
        assert!(Browser::log_in(&accounts, Google, "1:").await.is_ok());

        connect(&accounts, GitHub, &ana, None, "9:").await.unwrap();
        assert!(
            accounts
                .disconnect_provider(Google, &ana, None)
                .await
                .unwrap()
        );
        assert!(
            !accounts
                .disconnect_provider(Google, &ana, None)
                .await
                .unwrap()
        );
        assert!(forbidden(
            accounts.disconnect_provider(GitHub, &ana, None).await
        ));

        // With a password, all can go.
        let (accounts, _, ana) = self::ana().await;
        connect(&accounts, Google, &ana, Some(PASSWORD), "1:")
            .await
            .unwrap();
        assert!(forbidden(
            accounts.disconnect_provider(Google, &ana, None).await
        ));
        let gone = accounts.disconnect_provider(Google, &ana, Some(PASSWORD));
        assert!(gone.await.unwrap());
    }
}
