//! Registration, login and logout.

pub mod admin;
pub mod events;
pub mod login;
pub mod messages;
pub mod passwords;
pub mod registration;
pub mod setup;
#[cfg(test)]
pub(crate) mod test_utils;
mod validation;

use std::net::IpAddr;
use std::sync::Arc;

use crate::AuthError;
use crate::auth::password::Passwords;
use crate::common::limiter::{Limiter, LoginLimiter};
use crate::providers::ProviderSettings;
use crate::roles::RoleSet;
use crate::stores::{NewUser, SessionStore, StoreError, UserRecord, UserStore};
use crate::teams::TeamSettings;
use crate::two_factor::TwoFactorSettings;
use events::Events;
use login::token_data::LoadJson;
use messages::links::EmailSender;
use registration::user_data::JsonProfiles;
pub use setup::builder::AccountsBuilder;
use setup::config::AccountsConfig;
use setup::times::Times;

/// Registration, login and logout, on top of a [`UserStore`] and a [`SessionStore`].
///
/// After [`login`](Self::login), either issue JWTs with
/// [`issue_tokens`](Self::issue_tokens) or start a cookie session with
/// [`start_session`](Self::start_session). Both can be ended early.
///
/// Usernames and emails are case-insensitive and stored in lowercase. Cloning is cheap.
#[derive(Clone)]
pub struct Accounts {
    inner: Arc<Inner>,
    email: Option<Arc<EmailSender>>,
    token_data: Option<Arc<dyn LoadJson>>,
    user_data: Option<Arc<dyn JsonProfiles>>,
    events: Option<Arc<dyn Events>>,
    pub(crate) roles: RoleSet,
    pub(crate) teams: Option<Arc<TeamSettings>>,
    pub(crate) providers: Option<Arc<ProviderSettings>>,
    pub(crate) two_factor: Option<Arc<TwoFactorSettings>>,
    /// Roles that cannot do anything without two-factor login.
    pub(crate) two_factor_roles: Vec<&'static str>,
}

struct Inner {
    users: Box<dyn UserStore>,
    sessions: Box<dyn SessionStore>,
    config: AccountsConfig,
    limiter: LoginLimiter,
    passwords: Passwords,
    requests: Limiter,
}

impl Inner {
    fn new(
        users: Box<dyn UserStore>,
        sessions: Box<dyn SessionStore>,
        config: AccountsConfig,
    ) -> Self {
        Self {
            users,
            sessions,
            limiter: LoginLimiter::new(config.login_limits),
            passwords: Passwords::new(config.passwords_at_once),
            requests: Limiter::new(config.request_limits.window),
            config,
        }
    }
}

impl Accounts {
    /// Starts setting up the accounts of an app, with the stores that every app needs. Turn
    /// on the rest, and then call [`build`](AccountsBuilder::build).
    pub fn builder(users: impl UserStore, sessions: impl SessionStore) -> AccountsBuilder {
        AccountsBuilder::new(users, sessions)
    }

    pub(crate) fn times(&self) -> &Times {
        &self.inner.config.times
    }

    pub(crate) fn verified_email_required(&self) -> bool {
        self.inner.config.verified_email_required
    }

    pub(crate) fn sends_emails(&self) -> bool {
        self.email.is_some()
    }

    /// Whether users can do nothing before they verify their email.
    pub(crate) fn verified_email_only(&self) -> bool {
        let config = &self.inner.config;
        let only = config.verified_email_only || !config.allowed_email_domains.is_empty();
        only && self.email.is_some()
    }

    pub(crate) fn login_limiter(&self) -> &LoginLimiter {
        &self.inner.limiter
    }

    pub(crate) fn admins_enter_teams(&self) -> bool {
        self.inner.config.admins_enter_teams
    }

    /// Counts a request that anyone can make, without being logged in.
    pub(crate) fn limit_requests(&self, ip: Option<IpAddr>) -> Result<(), AuthError> {
        let limit = self.inner.config.request_limits.per_ip;
        self.inner.requests.attempt_ip(ip, limit)
    }

    /// An email in the form it is stored in, or `None` if it is not acceptable.
    pub(crate) fn usable_email(&self, email: &str) -> Option<String> {
        let email = validation::normalize(email);
        validation::check_email(&email).is_ok().then_some(email)
    }

    pub(crate) async fn create_new_user(&self, user: NewUser) -> Result<UserRecord, StoreError> {
        self.inner.users.create(user).await
    }

    /// Finds a user by ID, for example to show the members of a team.
    pub async fn find_user_by_id(&self, user_id: &str) -> Result<Option<UserRecord>, AuthError> {
        Ok(self.inner.users.find_by_id(user_id).await?)
    }

    /// Finds a user by username or email.
    pub async fn find_user(&self, name: &str) -> Result<Option<UserRecord>, AuthError> {
        let name = validation::normalize(name);
        // Usernames cannot contain an `@`.
        Ok(if name.contains('@') {
            self.inner.users.find_by_email(&name).await?
        } else {
            self.inner.users.find_by_username(&name).await?
        })
    }
}
