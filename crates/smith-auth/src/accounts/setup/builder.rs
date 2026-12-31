//! Setting up [`Accounts`], and finding mistakes before the app starts.

use std::sync::Arc;

use super::config::AccountsConfig;
use crate::accounts::Inner;
use crate::accounts::events::Events;
use crate::accounts::login::token_data::{LoadJson, TokenData};
use crate::accounts::messages::links::EmailSender;
use crate::accounts::messages::mailer::Mailer;
use crate::accounts::registration::user_data::{JsonProfiles, UserData};
use crate::providers::{Provider, ProviderSettings};
use crate::roles::RoleSet;
use crate::stores::{
    IdentityStore, SessionStore, TeamStore, TwoFactorStore, UserStore, VerificationStore,
};
use crate::teams::TeamSettings;
use crate::two_factor::TwoFactorSettings;
use crate::{Accounts, AuthError, Role};

/// Turns on what an app needs. From [`Accounts::builder`].
///
/// ```
/// use smith_auth::{Accounts, AuthError, MemorySessions, MemoryTeams, MemoryUsers, Role};
///
/// const EDITOR: Role = Role::new("editor");
///
/// # fn main() -> Result<(), AuthError> {
/// let accounts = Accounts::builder(MemoryUsers::default(), MemorySessions::default())
///     .with_teams(MemoryTeams::default(), &[EDITOR])
///     .build()?;
/// # Ok(())
/// # }
/// ```
///
/// The order does not matter: everything is checked together in [`build`](Self::build).
#[must_use = "call `build` to get the accounts"]
pub struct AccountsBuilder {
    users: Box<dyn UserStore>,
    sessions: Box<dyn SessionStore>,
    config: AccountsConfig,
    email: Option<EmailSender>,
    token_data: Option<Arc<dyn LoadJson>>,
    user_data: Option<Arc<dyn JsonProfiles>>,
    events: Option<Arc<dyn Events>>,
    // Mistakes in these wait for `build`.
    roles: Result<RoleSet, AuthError>,
    teams: Option<Result<TeamSettings, AuthError>>,
    providers: Option<Result<ProviderSettings, AuthError>>,
    two_factor: Option<Result<TwoFactorSettings, AuthError>>,
    two_factor_roles: Vec<Role>,
}

impl AccountsBuilder {
    pub(in crate::accounts) fn new(users: impl UserStore, sessions: impl SessionStore) -> Self {
        Self {
            users: Box::new(users),
            sessions: Box::new(sessions),
            config: AccountsConfig::default(),
            email: None,
            token_data: None,
            user_data: None,
            events: None,
            roles: RoleSet::new(&[]),
            teams: None,
            providers: None,
            two_factor: None,
            two_factor_roles: Vec::new(),
        }
    }

    /// Changes the settings. Without it, they are the default [`AccountsConfig`].
    pub fn with_config(mut self, config: AccountsConfig) -> Self {
        self.config = config;
        self
    }

    /// Lets users verify their email and reset a forgotten password, with links sent
    /// through `mailer`.
    pub fn with_email(
        mut self,
        verifications: impl VerificationStore,
        mailer: impl Mailer,
    ) -> Self {
        self.email = Some(EmailSender::new(verifications, mailer));
        self
    }

    /// Adds your own data to the tokens of each user. See [`TokenData`].
    pub fn with_token_data(mut self, source: impl TokenData) -> Self {
        self.token_data = Some(Arc::new(source));
        self
    }

    /// Asks users for your own data, such as their company. See [`UserData`].
    pub fn with_user_data(mut self, source: impl UserData) -> Self {
        self.user_data = Some(Arc::new(source));
        self
    }

    /// Tells you when someone registers, logs in and more. See [`Events`].
    pub fn with_events(mut self, events: impl Events) -> Self {
        self.events = Some(Arc::new(events));
        self
    }

    /// Registers your own roles. Without it, there are only the built-in ones.
    ///
    /// Two cannot have the same name, and [`Role::LEADER`] is only for teams.
    pub fn with_roles(mut self, roles: &[Role]) -> Self {
        self.roles = RoleSet::new(roles);
        self
    }

    /// Lets users form [`teams`](Accounts::teams), in which each has one of these roles or
    /// [`Role::LEADER`].
    ///
    /// They are apart from the roles of the app, given to
    /// [`with_roles`](Self::with_roles). Two cannot have the same name, and none can be
    /// built in for the app.
    pub fn with_teams(mut self, store: impl TeamStore, roles: &[Role]) -> Self {
        self.teams = Some(TeamSettings::new(store, roles));
        self
    }

    /// Lets users log in with other providers. Without one, there is nothing to set up.
    ///
    /// ```
    /// # #[cfg(feature = "oauth")]
    /// # fn example(accounts: smith_auth::AccountsBuilder, secret: &str) -> Result<(), smith_auth::AuthError> {
    /// use smith_auth::{GitHub, Google, MemoryIdentities};
    ///
    /// let google = Google::new("id", secret, "https://api.example.com/auth/google/callback")?;
    /// let github = GitHub::new("id", secret, "https://api.example.com/auth/github/callback")?;
    /// let accounts = accounts.with_providers(
    ///     MemoryIdentities::default(),
    ///     vec![Box::new(google), Box::new(github)],
    /// );
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// Each needs its own name and return address, which must use HTTPS. Only `localhost`
    /// may do without.
    pub fn with_providers(
        mut self,
        store: impl IdentityStore,
        providers: Vec<Box<dyn Provider>>,
    ) -> Self {
        self.providers = Some(ProviderSettings::new(store, providers));
        self
    }

    /// Lets users protect their account with codes from an app, such as Google
    /// Authenticator. It is off until they turn it on with
    /// [`start_two_factor`](Accounts::start_two_factor).
    ///
    /// The app shows `app_name`, which cannot be empty or contain a `:`. The `key` encrypts
    /// what the codes are made from, so a copy of the database is not enough to make them. It
    /// has at least 32 bytes. Create it once with [`generate_secret`](crate::generate_secret),
    /// and keep it out of the database. **If it changes, only recovery codes still work.**
    ///
    /// ```
    /// use smith_auth::{Accounts, MemorySessions, MemoryTwoFactor, MemoryUsers};
    /// # fn example(key: &str) -> Result<(), smith_auth::AuthError> {
    /// let accounts = Accounts::builder(MemoryUsers::default(), MemorySessions::default())
    ///     .with_two_factor(MemoryTwoFactor::default(), "My App", key)
    ///     .build()?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn with_two_factor(
        mut self,
        store: impl TwoFactorStore,
        app_name: &str,
        key: &str,
    ) -> Self {
        self.two_factor = Some(TwoFactorSettings::new(store, app_name, key));
        self
    }

    /// Users with one of these roles must use two-factor login. Until they turn it on they
    /// can log in, but have no permissions, and
    /// [`login_required`](crate::AuthRoutes::login_required) stops them. It needs
    /// [`with_two_factor`](Self::with_two_factor).
    ///
    /// ```
    /// use smith_auth::{AccountsBuilder, MemoryTwoFactor, Role};
    /// # fn example(accounts: AccountsBuilder, key: &str) -> AccountsBuilder {
    /// accounts
    ///     .with_two_factor(MemoryTwoFactor::default(), "My App", key)
    ///     .require_two_factor_for(&[Role::SUPER_ADMIN, Role::ADMIN])
    /// # }
    /// ```
    ///
    /// Someone with their password could turn it on before they do, so new admins should do
    /// it right away. Not for the roles of [teams](crate::Teams).
    pub fn require_two_factor_for(mut self, roles: &[Role]) -> Self {
        self.two_factor_roles = roles.to_vec();
        self
    }

    /// Checks that everything fits together. Do it when the app starts, so that a mistake
    /// stops it there.
    ///
    /// # Errors
    /// [`AuthError::Setup`], which says what to change.
    pub fn build(self) -> Result<Accounts, AuthError> {
        self.config.check()?;
        let roles = self.roles?;
        let teams = self.teams.transpose()?;
        let providers = self.providers.transpose()?;
        let two_factor = self.two_factor.transpose()?;

        if !self.config.allowed_email_domains.is_empty() && self.email.is_none() {
            return Err(AuthError::setup(
                "allowed_email_domains needs with_email, or anyone can make up an address",
            ));
        }
        if !self.two_factor_roles.is_empty() && two_factor.is_none() {
            return Err(AuthError::setup(
                "require_two_factor_for needs with_two_factor",
            ));
        }
        for role in &self.two_factor_roles {
            // Otherwise nobody would be asked for a code, and nobody would notice.
            if roles.find(role.as_str()).is_none() {
                return Err(AuthError::setup(format!(
                    "require_two_factor_for: `{}` is not a role of the app, is it in with_roles?",
                    role.as_str()
                )));
            }
        }

        Ok(Accounts {
            inner: Arc::new(Inner::new(self.users, self.sessions, self.config)),
            email: self.email.map(Arc::new),
            token_data: self.token_data,
            user_data: self.user_data,
            events: self.events,
            roles,
            teams: teams.map(Arc::new),
            providers: providers.map(Arc::new),
            two_factor: two_factor.map(Arc::new),
            two_factor_roles: self.two_factor_roles.iter().map(Role::as_str).collect(),
        })
    }
}
