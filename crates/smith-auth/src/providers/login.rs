//! Logging in with a provider, from the first click to the user.

use std::net::IpAddr;
use std::time::{Duration, SystemTime};

use actix_web::HttpRequest;
use actix_web::cookie::{Cookie, SameSite, time};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::provider::{ProviderSettings, is_https};
use super::{LoginRequest, Provider, ProviderKind, ProviderUser};
use crate::stores::{Identity, LoginAttempt, NewUser, StoreError, UserRecord};
use crate::{Accounts, AuthError, AuthService, Event, LoggedIn, Login, Role, generate_secret};

const MAX_ID_BYTES: usize = 255;
/// A registration that is not finished after this will never be.
const UNFINISHED_AFTER: Duration = Duration::from_secs(5 * 60);
const REJECTED: AuthError =
    AuthError::Invalid("this login expired or was started in another browser, try again");

/// Sends a user to a provider. Not printable with `{:?}`, because it contains secrets.
pub struct ProviderStart {
    /// Redirect the user to it.
    pub url: String,
    /// Add it to the same response.
    pub cookie: Cookie<'static>,
}

/// What the provider adds to the return address. Take it as a `web::Query`, or as a
/// `web::Json` if a page of your frontend receives it and passes it on.
#[derive(Deserialize)]
pub struct ProviderAnswer {
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub state: Option<String>,
    /// Set instead of `code`, for example if the user cancelled.
    #[serde(default)]
    pub error: Option<String>,
}

/// A user who came back from a provider.
pub struct ProviderLogin {
    /// As from [`Accounts::login`]: users with two-factor login need a code here too.
    pub login: Login,
    pub outcome: ProviderOutcome,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderOutcome {
    /// Has an account now. They have no password, and no username yet.
    Registered,
    LoggedIn,
    /// Was logged in already, and [connected](Accounts::start_connecting) the provider.
    Connected,
}

impl Accounts {
    /// Starts a login with a provider. Answer with a redirect to the `url`, and the
    /// `cookie`.
    ///
    /// Pass the client's address, as in [`login`](Self::login), to limit requests.
    pub async fn start_provider_login(
        &self,
        kind: ProviderKind,
        ip: Option<IpAddr>,
    ) -> Result<ProviderStart, AuthError> {
        let settings = self.provider_settings()?;
        let provider = settings.get(kind)?;
        self.limit_requests(ip)?;
        start(settings, provider, None, self.times().provider_login).await
    }

    /// Finishes a login with a provider, when the user comes back. Then continue with
    /// [`issue_tokens`](Self::issue_tokens) or [`start_session`](Self::start_session).
    ///
    /// New users are registered with [`Role::USER`], without a password or a username,
    /// even if [`username_required`](crate::AccountsConfig::username_required) is set.
    /// Ask for one and use [`change_username`](Self::change_username).
    ///
    /// The same function finishes [`start_connecting`](Self::start_connecting).
    ///
    /// # Errors
    /// * [`AuthError::AccountExists`] if there is an account with the same email. The
    ///   user has to log in to it and connect the provider. If nobody can, because the
    ///   registration with a provider stopped halfway, it is finished after 5 minutes.
    /// * [`AuthError::Invalid`] if the user cancelled, took more than 10 minutes, or
    ///   started in another browser, and without a verified email if
    ///   [`email_required`](crate::AccountsConfig::email_required) is set.
    /// * [`AuthError::RegistrationClosed`] and [`AuthError::EmailNotAllowed`] for new
    ///   users, if the [`AccountsConfig`](crate::AccountsConfig) says so.
    /// * [`AuthError::Blocked`], and [`AuthError::Provider`] if the provider failed.
    pub async fn finish_provider_login(
        &self,
        kind: ProviderKind,
        answer: &ProviderAnswer,
        req: &HttpRequest,
    ) -> Result<ProviderLogin, AuthError> {
        let settings = self.provider_settings()?;
        let provider = settings.get(kind)?;

        // 1. Check that this browser started it. The attempt is used up in any case.
        let state = answer.state.as_deref().ok_or(REJECTED)?;
        let state_hash = AuthService::hash(state);
        let attempt = settings.store.take_attempt(&state_hash).await?;
        let attempt = attempt.ok_or(REJECTED)?;
        let cookie = req.cookie(cookie_name(provider)).ok_or(REJECTED)?;
        let verifier = cookie.value();
        if attempt.browser_hash != AuthService::hash(verifier)
            || attempt.provider != kind.as_str()
            || attempt.expires_at <= SystemTime::now()
        {
            return Err(REJECTED);
        }
        if answer.error.is_some() {
            return Err(AuthError::Invalid("the login was cancelled"));
        }
        let code = answer.code.as_deref().ok_or(REJECTED)?;

        // 2. Ask the provider who it is
        let found = provider.fetch_user(code, verifier).await?;
        if found.id.is_empty() || found.id.len() > MAX_ID_BYTES {
            return Err(AuthError::Internal(format!("{}: bad ID", kind.as_str())));
        }

        // 3. Find, register or connect the user
        match attempt.session_id {
            Some(session) => {
                self.finish_connecting(settings, kind, found, &session)
                    .await
            }
            None => self.log_in(settings, kind, found).await,
        }
    }

    async fn log_in(
        &self,
        settings: &ProviderSettings,
        kind: ProviderKind,
        found: ProviderUser,
    ) -> Result<ProviderLogin, AuthError> {
        let provider = kind.as_str();
        if let Some(identity) = settings.store.find(provider, &found.id).await? {
            if let Some(user) = self.find_user_by_id(&identity.user_id).await? {
                return self.let_in(user).await;
            }
            // The user was deleted at the same moment as it was connected.
            let store = &settings.store;
            store.disconnect(&identity.user_id, provider).await?;
        }

        let identity = |user: &UserRecord| Identity {
            provider: provider.to_string(),
            subject: found.id.clone(),
            user_id: user.id.clone(),
            connected_at: SystemTime::now(),
        };
        let email = found.verified_email.as_deref();
        if let Some(user) = self.find_unfinished(settings, email).await? {
            // Unlike below, the user is not new, so they are never removed.
            if !settings.store.connect(identity(&user)).await? {
                return Err(AuthError::AccountExists);
            }
            return self.let_in(user).await;
        }

        let user = self.register_from_provider(found.verified_email).await?;
        let connected = settings.store.connect(identity(&user)).await;
        if matches!(connected, Ok(true)) {
            self.tell(Event::Registered(user.clone())).await;
            return Ok(ProviderLogin {
                login: Login::Done(LoggedIn::new(user)),
                outcome: ProviderOutcome::Registered,
            });
        }
        // Another request registered the same person, or the store failed.
        self.remove_user(&user.id).await?;
        connected?;
        let identity = settings.store.find(provider, &found.id).await?;
        let user = match identity {
            Some(identity) => self.find_user_by_id(&identity.user_id).await?,
            None => None,
        };
        self.let_in(user.ok_or(REJECTED)?).await
    }

    /// Finds an account that nobody can log in to, because it was stored but never connected
    /// to its provider. Whoever has its verified email may have it.
    async fn find_unfinished(
        &self,
        settings: &ProviderSettings,
        verified_email: Option<&str>,
    ) -> Result<Option<UserRecord>, AuthError> {
        let Some(email) = verified_email.and_then(|email| self.usable_email(email)) else {
            return Ok(None);
        };
        let user = self.find_user(&email).await?.filter(|user| {
            user.password_hash.is_none()
                && user.email_verified_at.is_some()
                && !user.is_blocked()
                // Another request may still be registering a newer one.
                && user.created_at + UNFINISHED_AFTER <= SystemTime::now()
        });
        let Some(user) = user else { return Ok(None) };
        let connected = settings.store.find_for_user(&user.id).await?;
        Ok(connected.is_empty().then_some(user))
    }

    /// The same conditions as for a login with a password.
    async fn let_in(&self, user: UserRecord) -> Result<ProviderLogin, AuthError> {
        if user.is_blocked() {
            return Err(AuthError::Blocked);
        }
        if self.verified_email_required() && user.email_unverified() {
            return Err(AuthError::Unauthorized("the email is not verified yet"));
        }
        Ok(ProviderLogin {
            login: self.ask_for_code(user).await?,
            outcome: ProviderOutcome::LoggedIn,
        })
    }

    async fn register_from_provider(
        &self,
        verified_email: Option<String>,
    ) -> Result<UserRecord, AuthError> {
        let email = verified_email.and_then(|email| self.usable_email(&email));
        if email.is_none() && self.email_required() {
            return Err(AuthError::Invalid(
                "the provider has no verified email of yours, verify it there first",
            ));
        }
        // Never joined with the account that has this email: someone else may have
        // registered it, or be the owner of the address now.
        if let Some(email) = &email
            && self.find_user(email).await?.is_some()
        {
            return Err(AuthError::AccountExists);
        }
        self.check_may_register(email.as_deref())?;
        let user = NewUser {
            username: None,
            email_verified_at: email.as_ref().map(|_| SystemTime::now()),
            email,
            password_hash: None,
            role: Role::USER.as_str().to_string(),
        };
        self.create_new_user(user).await.map_err(|err| match err {
            StoreError::DuplicateEmail => AuthError::AccountExists,
            err => err.into(),
        })
    }
}

pub(super) async fn start(
    settings: &ProviderSettings,
    provider: &dyn Provider,
    session_id: Option<String>,
    // How long the user can take to log in there.
    ttl: Duration,
) -> Result<ProviderStart, AuthError> {
    let state = generate_secret();
    // Also the PKCE verifier, so nothing else has to be stored.
    let secret = generate_secret();
    let attempt = LoginAttempt {
        state_hash: AuthService::hash(&state),
        browser_hash: AuthService::hash(&secret),
        provider: provider.kind().as_str().to_string(),
        session_id,
        expires_at: SystemTime::now() + ttl,
    };
    settings.store.create_attempt(attempt).await?;
    let url = provider.login_url(&LoginRequest {
        state: &state,
        code_challenge: &code_challenge(&secret),
    });
    let seconds = i64::try_from(ttl.as_secs()).unwrap_or(i64::MAX);
    let cookie = Cookie::build(cookie_name(provider), secret)
        .path("/")
        .http_only(true)
        .secure(is_https(provider.return_url()))
        // Sent when the provider links back, but not with requests of other sites.
        .same_site(SameSite::Lax)
        .max_age(time::Duration::seconds(seconds))
        .finish();
    Ok(ProviderStart { url, cookie })
}

/// `__Host-` keeps other subdomains from setting it. It needs HTTPS.
fn cookie_name(provider: &dyn Provider) -> &'static str {
    if is_https(provider.return_url()) {
        "__Host-provider_login"
    } else {
        "provider_login"
    }
}

pub(super) fn code_challenge(verifier: &str) -> String {
    BASE64_URL_SAFE_NO_PAD.encode(Sha256::digest(verifier))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::accounts::test_utils::{TestUsers, builder};
    use crate::providers::test_utils::{Browser, setup, setup_users, setup_with};
    use crate::{AccountsConfig, MemoryIdentities, Registration};
    use ProviderKind::{GitHub, Google};

    fn rejected<T>(result: Result<T, AuthError>) -> bool {
        matches!(result, Err(AuthError::Invalid(_)))
    }

    #[test]
    fn challenge_matches_the_standard() {
        // The example of RFC 7636, appendix B
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let challenge = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
        assert_eq!(code_challenge(verifier), challenge);
    }

    #[actix_web::test]
    async fn registers_once_and_then_logs_in() {
        let accounts = setup();
        let first = Browser::log_in(&accounts, Google, "1:ana@example.com").await;
        let first = first.unwrap();
        assert_eq!(first.outcome, ProviderOutcome::Registered);
        let user = first.login.into_user().unwrap().into_record();
        assert_eq!(user.email.as_deref(), Some("ana@example.com"));
        assert!(user.email_verified_at.is_some() && user.password_hash.is_none());
        assert_eq!((user.username, &*user.role), (None, "user"));

        // Recognized by the ID, whatever the email is now
        for profile in ["1:ana@example.com", "1:new@example.com", "1:"] {
            let again = Browser::log_in(&accounts, Google, profile).await.unwrap();
            assert_eq!(again.outcome, ProviderOutcome::LoggedIn);
            assert_eq!(again.login.into_user().unwrap().id, user.id);
        }
        // The same ID at another provider is someone else.
        let other = Browser::log_in(&accounts, GitHub, "1:bob@example.com").await;
        assert_ne!(other.unwrap().login.into_user().unwrap().id, user.id);
        // Nobody can log in with a password that does not exist.
        assert!(accounts.login("ana@example.com", "", None).await.is_err());

        accounts
            .as_system()
            .block(&user.id, None, None)
            .await
            .unwrap();
        let blocked = Browser::log_in(&accounts, Google, "1:ana@example.com").await;
        assert!(matches!(blocked, Err(AuthError::Blocked)));

        // Deleted users can start again.
        accounts.as_system().delete_user(&user.id).await.unwrap();
        let new = Browser::log_in(&accounts, Google, "1:ana@example.com").await;
        assert_eq!(new.unwrap().outcome, ProviderOutcome::Registered);
    }

    #[actix_web::test]
    async fn never_takes_over_an_account() {
        let accounts = setup();
        let registration = Registration {
            username: Some("ana".into()),
            email: Some("ana@example.com".into()),
            password: "correct horse".into(),
            profile: None,
        };
        accounts.register(registration, None).await.unwrap();
        for profile in ["1:ana@example.com", "1:ANA@example.com"] {
            let login = Browser::log_in(&accounts, Google, profile).await;
            assert!(matches!(login, Err(AuthError::AccountExists)));
        }
    }

    #[actix_web::test]
    async fn finishes_registrations_that_stopped_halfway() {
        const PROFILE: &str = "1:ana@example.com";
        let ana = |verified: bool, password: Option<&str>| NewUser {
            username: None,
            email: Some("ana@example.com".into()),
            email_verified_at: verified.then(SystemTime::now),
            password_hash: password.map(str::to_string),
            role: Role::USER.as_str().into(),
        };
        let with_age = |age| {
            let users = TestUsers {
                age,
                ..Default::default()
            };
            setup_users(Arc::new(users), AccountsConfig::default())
        };

        // Stored, but never connected
        let accounts = with_age(UNFINISHED_AFTER);
        let user = accounts.create_new_user(ana(true, None)).await.unwrap();
        for _ in 0..2 {
            let login = Browser::log_in(&accounts, Google, PROFILE).await.unwrap();
            assert_eq!(login.login.into_user().unwrap().id, user.id);
        }
        // Now it has an owner.
        let other = Browser::log_in(&accounts, GitHub, "2:ana@example.com").await;
        assert!(matches!(other, Err(AuthError::AccountExists)));

        // Maybe not finished yet, invited, or with a password
        for (age, user) in [
            (Duration::ZERO, ana(true, None)),
            (UNFINISHED_AFTER, ana(false, None)),
            (UNFINISHED_AFTER, ana(true, Some("hash"))),
        ] {
            let accounts = with_age(age);
            accounts.create_new_user(user).await.unwrap();
            let login = Browser::log_in(&accounts, Google, PROFILE).await;
            assert!(matches!(login, Err(AuthError::AccountExists)));
        }
    }

    #[actix_web::test]
    async fn needs_a_verified_email_if_the_app_does() {
        let accounts = setup();
        assert!(rejected(Browser::log_in(&accounts, Google, "1:").await));
        let accounts = setup_with(AccountsConfig {
            email_required: false,
            ..Default::default()
        });
        let login = Browser::log_in(&accounts, Google, "1:").await.unwrap();
        assert!(login.login.into_user().unwrap().email.is_none());
    }

    #[actix_web::test]
    async fn answers_work_once_and_only_where_they_were_requested() {
        let accounts = setup();
        let profile = "1:ana@example.com";
        let ana = Browser::start(&accounts, Google).await;
        assert!(ana.finish(&accounts, Google, profile).await.is_ok());
        assert!(rejected(ana.finish(&accounts, Google, profile).await));

        // A link with the answer of an attacker, opened by Ana
        let attacker = Browser::start(&accounts, Google).await;
        let mut ana = Browser::start(&accounts, Google).await;
        let own_state = std::mem::replace(&mut ana.state, attacker.state.clone());
        assert!(rejected(
            ana.finish(&accounts, Google, "6:evil@example.com").await
        ));
        // Without a login of her own
        let mut other = Browser::start(&accounts, Google).await;
        other.cookie = None;
        assert!(rejected(other.finish(&accounts, Google, profile).await));
        // Her own attempt is still fine.
        ana.state = own_state;
        assert!(ana.finish(&accounts, Google, profile).await.is_ok());

        // The answer of another provider
        let ana = Browser::start(&accounts, Google).await;
        assert!(rejected(ana.finish(&accounts, GitHub, profile).await));
        for state in ["", "made up"] {
            let mut ana = Browser::start(&accounts, Google).await;
            ana.state = state.into();
            assert!(rejected(ana.finish(&accounts, Google, profile).await));
        }
    }

    #[actix_web::test]
    async fn cancelled_and_rejected_logins_fail() {
        let accounts = setup();
        let ana = Browser::start(&accounts, Google).await;
        let answer = ProviderAnswer {
            code: Some("1:ana@example.com".into()),
            state: Some(ana.state.clone()),
            error: Some("access_denied".into()),
        };
        let req = ana.request();
        let result = accounts.finish_provider_login(Google, &answer, &req);
        assert!(rejected(result.await));
        let bad_code = Browser::log_in(&accounts, Google, "bad").await;
        assert!(matches!(bad_code, Err(AuthError::Provider(_))));
        let no_id = Browser::log_in(&accounts, Google, ":ana@example.com").await;
        assert!(matches!(no_id, Err(AuthError::Internal(_))));
    }

    #[actix_web::test]
    async fn attempts_expire() {
        let accounts = setup();
        let settings = accounts.provider_settings().unwrap();
        let ana = Browser::start(&accounts, Google).await;
        let hash = AuthService::hash(&ana.state);
        let mut attempt = settings.store.take_attempt(&hash).await.unwrap().unwrap();
        attempt.expires_at -= accounts.times().provider_login;
        settings.store.create_attempt(attempt).await.unwrap();
        assert!(rejected(
            ana.finish(&accounts, Google, "1:ana@example.com").await
        ));
    }

    #[actix_web::test]
    async fn simultaneous_registrations_make_one_user() {
        let accounts = setup_with(AccountsConfig {
            email_required: false,
            ..Default::default()
        });
        let logins = (0..10).map(|_| Browser::log_in(&accounts, Google, "1:"));
        let mut ids = Vec::new();
        for login in futures_util::future::join_all(logins).await {
            ids.push(login.unwrap().login.into_user().unwrap().id.clone());
        }
        ids.dedup();
        assert_eq!(ids.len(), 1);
    }

    #[actix_web::test]
    async fn cookies_are_protected() {
        let accounts = setup();
        let start = accounts.start_provider_login(Google, None).await.unwrap();
        let cookie = start.cookie.to_string();
        for part in [
            "__Host-provider_login=",
            "HttpOnly",
            "Secure",
            "SameSite=Lax",
            "Path=/",
            "Max-Age=600",
        ] {
            assert!(cookie.contains(part), "{cookie}");
        }
        assert!(!start.url.contains(start.cookie.value()));
        let unknown = accounts.start_provider_login(ProviderKind::Discord, None);
        assert!(matches!(unknown.await, Err(AuthError::NotFound(_))));
        assert_eq!(accounts.find_provider("google").unwrap(), Google);
        assert!(accounts.find_provider("gogle").is_err());
        let none = builder().with_providers(MemoryIdentities::default(), vec![]);
        assert!(none.build().unwrap().find_provider("google").is_err());
    }
}
